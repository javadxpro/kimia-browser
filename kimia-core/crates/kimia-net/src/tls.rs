//! TLS 1.3 client (RFC 8446 subset) written from scratch on top of
//! the primitives in [`crate::crypto`] and the certificate
//! validation in [`crate::certs`]. Supported: the
//! TLS_CHACHA20_POLY1305_SHA256 cipher suite with X25519 key
//! exchange, RSA/ECDSA certificate signatures (PKCS#1 v1.5, PSS,
//! ECDSA P-256 with SHA-256/SHA-384), SNI, ALPN `http/1.1`, and one
//! HelloRetryRequest round. Deliberate gaps: AES cipher suites,
//! PSK/resumption, client certificates, and post-handshake messages
//! other than close_notify.

use std::fmt;
use std::io::{Read, Write};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::certs::{
    CurveId,
    ecdsa_verify, parse_certificate, rsa_pkcs1_verify, rsa_pss_verify, verify_certificate_chain,
    BigUint, CertError, HashAlg, PublicKey,
};
use crate::crypto::{
    chacha20_poly1305_decrypt, chacha20_poly1305_encrypt, hkdf_expand_label, hkdf_extract, hmac_sha256,
    sha256, x25519, x25519_base,
};

/// Current unix time in seconds (for certificate validity checks).
pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn fill_random(buf: &mut [u8]) {
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        if f.read_exact(buf).is_ok() {
            return;
        }
    }
    // Last-resort fallback (should not happen on supported
    // platforms): mix time and pid through an xorshift PRNG.
    let mut state = now_unix() as u64
        ^ (std::process::id() as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    if state == 0 {
        state = 0x1234_5678_9abc_def0;
    }
    for b in buf.iter_mut() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        *b = (state >> 32) as u8;
    }
}

#[derive(Debug)]
pub enum TlsError {
    Io(std::io::Error),
    Protocol(&'static str),
    ProtocolDetail(String),
    Certificate(CertError),
    Alert(u8),
}

impl fmt::Display for TlsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TlsError::Io(e) => write!(f, "tls io: {e}"),
            TlsError::Protocol(m) => write!(f, "tls protocol: {m}"),
            TlsError::ProtocolDetail(m) => write!(f, "tls protocol: {m}"),
            TlsError::Certificate(e) => write!(f, "tls certificate: {e:?}"),
            TlsError::Alert(code) => write!(f, "tls alert {code}"),
        }
    }
}

impl std::error::Error for TlsError {}

impl From<std::io::Error> for TlsError {
    fn from(e: std::io::Error) -> TlsError {
        TlsError::Io(e)
    }
}

/// Configuration for one TLS connection.
pub struct TlsConfig {
    /// DER-encoded trust anchors for chain validation.
    pub roots: Vec<Vec<u8>>,
    /// Server name (SNI + hostname verification). IP literals skip
    /// SNI but are still verified against the certificate.
    pub server_name: String,
    /// Seconds since the Unix epoch for validity-window checks.
    pub now_unix: i64,
}

const CT_CHANGE_CIPHER: u8 = 20;
const CT_ALERT: u8 = 21;
const CT_HANDSHAKE: u8 = 22;
const CT_APPLICATION: u8 = 23;
const MAX_RECORD: usize = 18_432;
const MAX_APP_CHUNK: usize = 16_384;

type Key32 = [u8; 32];
type Iv12 = [u8; 12];

fn traffic_keys(secret: &[u8; 32]) -> (Key32, Iv12) {
    let key_out = hkdf_expand_label(secret, "key", &[], 32);
    let iv_out = hkdf_expand_label(secret, "iv", &[], 12);
    let mut key = [0u8; 32];
    let mut iv = [0u8; 12];
    key.copy_from_slice(&key_out);
    iv.copy_from_slice(&iv_out);
    (key, iv)
}

fn nonce_for(iv: &Iv12, seq: u64) -> [u8; 12] {
    let mut nonce = *iv;
    let seq_bytes = seq.to_be_bytes();
    for i in 0..8 {
        nonce[4 + i] ^= seq_bytes[i];
    }
    nonce
}

pub struct TlsStream<S: Read + Write> {
    inner: S,
    read_key: Key32,
    read_iv: Iv12,
    read_seq: u64,
    hs_read_key: Key32,
    hs_read_iv: Iv12,
    hs_read_seq: u64,
    hs_fallback: bool,
    hs_consumed: u64,
    alt_read_key: Key32,
    alt_read_iv: Iv12,
    dbg_final_hash: [u8; 32],
    dbg_transcript_len: usize,
    write_key: Key32,
    write_iv: Iv12,
    write_seq: u64,
    encrypted_read: bool,
    hs_buf: Vec<u8>,
    plain_buf: Vec<u8>,
    plain_pos: usize,
    saw_close_notify: bool,
}

impl<S: Read + Write> TlsStream<S> {
    /// Runs the client handshake over `stream`, verifying the
    /// server certificate against `config` before returning.
    pub fn connect(stream: S, config: &TlsConfig) -> Result<TlsStream<S>, TlsError> {
        let mut tls = TlsStream {
            inner: stream,
            read_key: [0; 32],
            read_iv: [0; 12],
            read_seq: 0,
            hs_read_key: [0; 32],
            hs_read_iv: [0; 12],
            hs_read_seq: 0,
            hs_fallback: false,
            hs_consumed: 0,
            alt_read_key: [0; 32],
            alt_read_iv: [0; 12],
            dbg_final_hash: [0; 32],
            dbg_transcript_len: 0,
            write_key: [0; 32],
            write_iv: [0; 12],
            write_seq: 0,
            encrypted_read: false,
            hs_buf: Vec::new(),
            plain_buf: Vec::new(),
            plain_pos: 0,
            saw_close_notify: false,
        };
        tls.handshake(config)?;
        Ok(tls)
    }

    fn handshake(&mut self, config: &TlsConfig) -> Result<(), TlsError> {
        // Ephemeral X25519 key pair and client random.
        let mut ec_private = [0u8; 32];
        fill_random(&mut ec_private);
        let ec_public = x25519_base(&ec_private);
        let mut client_random = [0u8; 32];
        fill_random(&mut client_random);
        let mut session_id = [0u8; 32];
        fill_random(&mut session_id);

        let client_hello = build_client_hello(config, &client_random, &session_id, &ec_public);
        self.send_record(CT_HANDSHAKE, &client_hello, None)?;
        let mut transcript: Vec<u8> = client_hello.clone();

        // ServerHello (possibly after one HelloRetryRequest).
        let server_pub = self.read_server_hello(&mut transcript, &client_hello)?;
        let shared = x25519(&ec_private, &server_pub);
        let empty_hash = sha256(b"");
        // RFC 8446 section 7.1: Early Secret = Extract(0, PSK=0);
        // Handshake Secret = Extract(Derive-Secret(early, "derived"), ECDHE).
        let early_secret = hkdf_extract(&[0u8; 32], &[0u8; 32]);
        let derived = hkdf_expand_label(&early_secret, "derived", &empty_hash, 32);
        let mut derived_arr = [0u8; 32];
        derived_arr.copy_from_slice(&derived);
        let handshake_secret = hkdf_extract(&derived_arr, &shared);

        let transcript_hash = sha256(&transcript);
        let server_hs_secret = hkdf_expand_label(&handshake_secret, "s hs traffic", &transcript_hash, 32);
        let client_hs_secret = hkdf_expand_label(&handshake_secret, "c hs traffic", &transcript_hash, 32);
        let mut server_hs = [0u8; 32];
        server_hs.copy_from_slice(&server_hs_secret);
        let mut client_hs = [0u8; 32];
        client_hs.copy_from_slice(&client_hs_secret);

        let (rk, riv) = traffic_keys(&server_hs);
        self.read_key = rk;
        self.read_iv = riv;
        self.read_seq = 0;
        self.encrypted_read = true;
        let (wk, wiv) = traffic_keys(&client_hs);
        self.write_key = wk;
        self.write_iv = wiv;
        self.write_seq = 0;

        // EncryptedExtensions, Certificate, CertificateVerify, Finished.
        let mut cert_chain: Vec<Vec<u8>> = Vec::new();
        let mut leaf_key: Option<PublicKey> = None;
        let mut verified = false;
        loop {
            let (msg_type, body, raw) = self.next_hs_message()?;
            match msg_type {
                8 => {
                    // EncryptedExtensions: nothing required.
                }
                11 => {
                    cert_chain = parse_certificate_message(&body)?;
                    if let Some(first) = cert_chain.first() {
                        let leaf = parse_certificate(first).ok_or(TlsError::Protocol("bad leaf cert"))?;
                        leaf_key = Some(leaf.public_key.clone());
                    }
                }
                15 => {
                    let key = leaf_key
                        .as_ref()
                        .ok_or(TlsError::Protocol("CertificateVerify before Certificate"))?;
                    let signed = certificate_verify_input(&transcript);
                    verify_certificate_verify(key, &signed, &body)?;
                    verified = true;
                }
                20 => {
                    // Finished: verify, then stop.
                    let finished_key = hkdf_expand_label(&server_hs, "finished", &[], 32);
                    let mut fk = [0u8; 32];
                    fk.copy_from_slice(&finished_key);
                    let expected = hmac_sha256(&fk, &sha256(&transcript));
                    if body.len() != 32 || body.as_slice() != expected.as_slice() {
                        return Err(TlsError::Protocol("server Finished mismatch"));
                    }
                    transcript.extend_from_slice(&raw);
                    if !verified {
                        return Err(TlsError::Protocol("missing CertificateVerify"));
                    }
                    break;
                }
                _ => {
                    return Err(TlsError::Protocol("unexpected handshake message"));
                }
            }
            transcript.extend_from_slice(&raw);
        }

        if cert_chain.is_empty() {
            return Err(TlsError::Protocol("no certificate presented"));
        }
        verify_certificate_chain(&cert_chain, &config.roots, &config.server_name, config.now_unix)
            .map_err(TlsError::Certificate)?;

        // Client Finished.
        let client_finished_key = hkdf_expand_label(&client_hs, "finished", &[], 32);
        let mut cfk = [0u8; 32];
        cfk.copy_from_slice(&client_finished_key);
        let verify_data = hmac_sha256(&cfk, &sha256(&transcript));
        let mut finished_body = vec![20u8];
        finished_body.extend_from_slice(&32u32.to_be_bytes()[1..]);
        finished_body.extend_from_slice(&verify_data);
        let pre_cfin_hash = sha256(&transcript);
        self.send_record(CT_HANDSHAKE, &finished_body, Some((self.write_key, self.write_iv)))?;
        transcript.extend_from_slice(&finished_body);

        // Application traffic secrets.
        let derived2 = hkdf_expand_label(&handshake_secret, "derived", &empty_hash, 32);
        let mut derived2_arr = [0u8; 32];
        derived2_arr.copy_from_slice(&derived2);
        let master_secret = hkdf_extract(&derived2_arr, &[0u8; 32]);
        let final_hash = sha256(&transcript);
        self.dbg_final_hash = final_hash;
        self.dbg_transcript_len = transcript.len();
        // TEMP diagnostic keys: app secrets over pre-Finished transcript.
        let alt_server_app = hkdf_expand_label(&master_secret, "s ap traffic", &pre_cfin_hash, 32);
        let mut alt_arr = [0u8; 32];
        alt_arr.copy_from_slice(&alt_server_app);
        let (ak, aiv) = traffic_keys(&alt_arr);
        self.alt_read_key = ak;
        self.alt_read_iv = aiv;
        let server_app = hkdf_expand_label(&master_secret, "s ap traffic", &final_hash, 32);
        let client_app = hkdf_expand_label(&master_secret, "c ap traffic", &final_hash, 32);
        let mut server_app_arr = [0u8; 32];
        server_app_arr.copy_from_slice(&server_app);
        let mut client_app_arr = [0u8; 32];
        client_app_arr.copy_from_slice(&client_app);
        // Keep the handshake read keys: servers may pipeline
        // NewSessionTicket records right after their Finished,
        // still protected by handshake keys (application secrets
        // need the full transcript incl. our Finished).
        self.hs_read_key = self.read_key;
        self.hs_read_iv = self.read_iv;
        self.hs_read_seq = self.read_seq;
        self.hs_fallback = true;
        let (rk, riv) = traffic_keys(&server_app_arr);
        self.read_key = rk;
        self.read_iv = riv;
        self.read_seq = 0;
        let (wk, wiv) = traffic_keys(&client_app_arr);
        self.write_key = wk;
        self.write_iv = wiv;
        self.write_seq = 0;
        Ok(())
    }

    /// Reads ServerHello (handling one HelloRetryRequest). On
    /// success, appends the ServerHello to the transcript and
    /// returns the server's X25519 public key.
    fn read_server_hello(
        &mut self,
        transcript: &mut Vec<u8>,
        client_hello: &[u8],
    ) -> Result<[u8; 32], TlsError> {
        for attempt in 0..2 {
            let (msg_type, body, raw) = self.next_hs_message()?;
            if msg_type != 2 {
                return Err(TlsError::Protocol("expected ServerHello"));
            }
            let (server_random, server_pub) = parse_server_hello(&body)?;
            transcript.extend_from_slice(&raw);
            let hrr_random = sha256(b"HelloRetryRequest");
            if server_random.as_slice() == hrr_random.as_slice() {
                if attempt > 0 {
                    return Err(TlsError::Protocol("repeated HelloRetryRequest"));
                }
                // RFC 8446 section 4.1.2: transcript becomes
                // Hash(CH1) || CH2. We resend an identical CH2.
                let first_hash = sha256(client_hello);
                *transcript = first_hash.to_vec();
                self.send_record(CT_HANDSHAKE, client_hello, None)?;
                transcript.extend_from_slice(client_hello);
                continue;
            }
            return Ok(server_pub);
        }
        Err(TlsError::Protocol("unreachable"))
    }

    /// Sends one record. When `keys` is Some, the payload is
    /// encrypted as inner content type `record_type` and framed as
    /// an application_data record.
    fn send_record(
        &mut self,
        record_type: u8,
        payload: &[u8],
        keys: Option<(Key32, Iv12)>,
    ) -> Result<(), TlsError> {
        let mut offset = 0;
        while offset < payload.len() || (offset == 0 && payload.is_empty()) {
            let end = (offset + MAX_APP_CHUNK).min(payload.len());
            let chunk = &payload[offset..end];
            match keys {
                None => {
                    let mut header = [0u8; 5];
                    header[0] = record_type;
                    header[1] = 0x03;
                    header[2] = 0x03;
                    header[3..5].copy_from_slice(&(chunk.len() as u16).to_be_bytes());
                    self.inner.write_all(&header)?;
                    self.inner.write_all(chunk)?;
                }
                Some((key, iv)) => {
                    let seq = self.write_seq;
                    self.write_seq += 1;
                    let mut inner_plain = chunk.to_vec();
                    inner_plain.push(record_type);
                    let mut header = [0u8; 5];
                    header[0] = CT_APPLICATION;
                    header[1] = 0x03;
                    header[2] = 0x03;
                    let cipher_len = inner_plain.len() + 16;
                    header[3..5].copy_from_slice(&(cipher_len as u16).to_be_bytes());
                    let nonce = nonce_for(&iv, seq);
                    let ciphertext = chacha20_poly1305_encrypt(&key, &nonce, &header, &inner_plain);
                    self.inner.write_all(&header)?;
                    self.inner.write_all(&ciphertext)?;
                }
            }
            offset = end;
            if end == payload.len() {
                break;
            }
        }
        self.inner.flush()?;
        Ok(())
    }

    /// Reads one raw TLS record from the inner stream.
    /// Returns (content_type, header_bytes, body).
    fn read_raw_record(&mut self) -> Result<(u8, [u8; 5], Vec<u8>), TlsError> {
        let mut header = [0u8; 5];
        self.inner.read_exact(&mut header)?;
        let len = u16::from_be_bytes([header[3], header[4]]) as usize;
        if len == 0 || len > MAX_RECORD {
            return Err(TlsError::Protocol("record length out of range"));
        }
        let mut body = vec![0u8; len];
        self.inner.read_exact(&mut body)?;
        // Legacy version must be 0x0303 for our records; tolerate
        // 0x0301 too. Anything else is suspicious but the type byte
        // and length were already sanity-checked.
        Ok((header[0], header, body))
    }

    /// Decrypts one protected record body with the read keys.
    /// Returns (inner_payload_without_type, inner_content_type).
    fn try_decrypt(
        key: &Key32,
        iv: &Iv12,
        seq: u64,
        header: &[u8; 5],
        body: &[u8],
    ) -> Option<(Vec<u8>, u8)> {
        let nonce = nonce_for(iv, seq);
        let plain = chacha20_poly1305_decrypt(key, &nonce, header, body)?;
        // Strip padding zeros, then the inner content type.
        let mut end = plain.len();
        while end > 0 && plain[end - 1] == 0 {
            end -= 1;
        }
        if end == 0 {
            return None;
        }
        let inner_type = plain[end - 1];
        Some((plain[..end - 1].to_vec(), inner_type))
    }

    fn decrypt_record(&mut self, header: &[u8; 5], body: &[u8]) -> Result<(Vec<u8>, u8), TlsError> {
        let seq = self.read_seq;
        self.read_seq += 1;
        Self::try_decrypt(&self.read_key, &self.read_iv, seq, header, body)
            .ok_or(TlsError::Protocol("record decrypt/MAC failure"))
    }

    /// Pulls more decrypted (or plaintext) handshake bytes into
    /// `hs_buf`.
    fn fill_handshake(&mut self) -> Result<(), TlsError> {
        let (content_type, header, body) = self.read_raw_record()?;
        if !self.encrypted_read {
            if content_type == CT_ALERT {
                return Err(alert_from_body(&body));
            }
            if content_type == CT_CHANGE_CIPHER {
                // Compatibility CCS: ignore.
                return Ok(());
            }
            if content_type != CT_HANDSHAKE {
                return Err(TlsError::Protocol("expected handshake record"));
            }
            self.hs_buf.extend_from_slice(&body);
            return Ok(());
        }
        if content_type == CT_CHANGE_CIPHER {
            // Compat-mode CCS may arrive at any point (RFC 8446
            // section 5); it carries no meaning in TLS 1.3.
            return Ok(());
        }
        if content_type != CT_APPLICATION {
            return Err(TlsError::Protocol("expected protected record"));
        }
        let (plain, inner_type) = self.decrypt_record(&header, &body)?;
        match inner_type {
            CT_HANDSHAKE => self.hs_buf.extend_from_slice(&plain),
            CT_ALERT => return Err(alert_from_body(&plain)),
            CT_APPLICATION => {
                self.plain_buf.extend_from_slice(&plain);
            }
            _ => return Err(TlsError::Protocol("unknown inner content type")),
        }
        Ok(())
    }

    /// Returns the next handshake message as (type, body, raw).
    fn next_hs_message(&mut self) -> Result<(u8, Vec<u8>, Vec<u8>), TlsError> {
        loop {
            if self.hs_buf.len() >= 4 {
                let len = ((self.hs_buf[1] as usize) << 16)
                    | ((self.hs_buf[2] as usize) << 8)
                    | self.hs_buf[3] as usize;
                if self.hs_buf.len() >= 4 + len {
                    let raw: Vec<u8> = self.hs_buf.drain(..4 + len).collect();
                    return Ok((raw[0], raw[4..].to_vec(), raw));
                }
            }
            self.fill_handshake()?;
        }
    }

    /// Reads decrypted application data into `plain_buf`.
    fn fill_application(&mut self) -> Result<(), TlsError> {
        let (content_type, header, body) = self.read_raw_record()?;
        if content_type == CT_CHANGE_CIPHER {
            return Ok(());
        }
        if content_type != CT_APPLICATION {
            return Err(TlsError::Protocol("expected application record"));
        }
        let (plain, inner_type) = match Self::try_decrypt(
            &self.read_key,
            &self.read_iv,
            self.read_seq,
            &header,
            &body,
        ) {
            Some(v) => {
                self.read_seq += 1;
                self.hs_fallback = false;
                v
            }
            None if self.hs_fallback => {
                match Self::try_decrypt(
                    &self.hs_read_key,
                    &self.hs_read_iv,
                    self.hs_read_seq,
                    &header,
                    &body,
                ) {
                    Some(v) => {
                        self.hs_read_seq += 1;
                        self.hs_consumed += 1;
                        v
                    }
                    None => {
                        // TEMP diagnostic: search nearby seq/key combos.
                        for (name, k, iv) in [
                            ("appR", &self.read_key, &self.read_iv),
                            ("appW", &self.write_key, &self.write_iv),
                            ("hsR", &self.hs_read_key, &self.hs_read_iv),
                            ("altApp", &self.alt_read_key, &self.alt_read_iv),
                        ] {
                            for seq in 0..16u64 {
                                if let Some((plain, inner)) = Self::try_decrypt(k, iv, seq, &header, &body) {
                                    return Err(TlsError::ProtocolDetail(format!(
                                        "mac search hit key={name} seq={seq} inner={inner} first={}",
                                        plain.iter().take(12).map(|b| format!("{b:02x}")).collect::<String>()
                                    )));
                                }
                            }
                        }
                        return Err(TlsError::ProtocolDetail(format!(
                            "app mac fail len={} seq={} hs_seq={} fb={} hs_used={} thash={} tlen={}",
                            body.len(),
                            self.read_seq,
                            self.hs_read_seq,
                            self.hs_fallback,
                            self.hs_consumed,
                            self.dbg_final_hash.iter().take(8).map(|b| format!("{b:02x}")).collect::<String>(),
                            self.dbg_transcript_len
                        )));
                    }
                }
            }
            None => {
                return Err(TlsError::ProtocolDetail(format!(
                    "app mac fail len={} seq={} hs_seq={} fb={} hs_used={}",
                    body.len(),
                    self.read_seq,
                    self.hs_read_seq,
                    self.hs_fallback,
                    self.hs_consumed
                )));
            }
        };
        match inner_type {
            CT_APPLICATION => self.plain_buf.extend_from_slice(&plain),
            CT_HANDSHAKE => {
                // Post-handshake handshake messages are ignored
                // (no NewSessionTicket handling in this subset),
                // but keep them out of the application stream.
                self.hs_buf.extend_from_slice(&plain);
            }
            CT_ALERT => {
                let (level, desc) = if plain.len() >= 2 {
                    (plain[0], plain[1])
                } else {
                    (2, 0)
                };
                if desc == 0 {
                    self.saw_close_notify = true;
                } else if level == 2 {
                    return Err(TlsError::Alert(desc));
                }
            }
            _ => return Err(TlsError::Protocol("unknown inner content type")),
        }
        Ok(())
    }
}

fn alert_from_body(body: &[u8]) -> TlsError {
    if body.len() >= 2 {
        TlsError::Alert(body[1])
    } else {
        TlsError::Protocol("malformed alert")
    }
}

impl<S: Read + Write> Read for TlsStream<S> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if self.plain_pos < self.plain_buf.len() {
                let n = (self.plain_buf.len() - self.plain_pos).min(out.len());
                out[..n].copy_from_slice(&self.plain_buf[self.plain_pos..self.plain_pos + n]);
                self.plain_pos += n;
                if self.plain_pos == self.plain_buf.len() {
                    self.plain_buf.clear();
                    self.plain_pos = 0;
                }
                return Ok(n);
            }
            if self.saw_close_notify {
                return Ok(0);
            }
            match self.fill_application() {
                Ok(()) => {}
                Err(TlsError::Io(e)) => {
                    if e.kind() == std::io::ErrorKind::UnexpectedEof {
                        return Ok(0);
                    }
                    return Err(e);
                }
                Err(e) => {
                    return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()));
                }
            }
        }
    }
}

impl<S: Read + Write> Write for TlsStream<S> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        self.send_record(CT_APPLICATION, data, Some((self.write_key, self.write_iv)))
            .map_err(|e| match e {
                TlsError::Io(io) => io,
                other => std::io::Error::new(std::io::ErrorKind::InvalidData, other.to_string()),
            })?;
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

// ---------- Message construction / parsing ----------

fn is_ip_literal(name: &str) -> bool {
    name.parse::<std::net::IpAddr>().is_ok() || name.starts_with('[')
}

fn build_client_hello(
    config: &TlsConfig,
    random: &[u8; 32],
    session_id: &[u8; 32],
    ec_public: &[u8; 32],
) -> Vec<u8> {
    let mut body: Vec<u8> = Vec::new();
    body.extend_from_slice(&[0x03, 0x03]); // legacy_version
    body.extend_from_slice(random);
    body.push(32);
    body.extend_from_slice(session_id);
    body.extend_from_slice(&[0x00, 0x02, 0x13, 0x03]); // suites len + CHACHA20
    body.extend_from_slice(&[0x01, 0x00]); // compression methods

    let mut exts: Vec<u8> = Vec::new();
    let mut ext = |exts: &mut Vec<u8>, etype: u16, data: &[u8]| {
        exts.extend_from_slice(&etype.to_be_bytes());
        exts.extend_from_slice(&(data.len() as u16).to_be_bytes());
        exts.extend_from_slice(data);
    };
    // server_name
    if !is_ip_literal(&config.server_name) && !config.server_name.is_empty() {
        let name = config.server_name.as_bytes();
        let mut entry: Vec<u8> = Vec::new();
        entry.extend_from_slice(&[0x00]); // host_name
        entry.extend_from_slice(&(name.len() as u16).to_be_bytes());
        entry.extend_from_slice(name);
        let mut list: Vec<u8> = Vec::new();
        list.extend_from_slice(&(entry.len() as u16).to_be_bytes());
        list.extend_from_slice(&entry);
        ext(&mut exts, 0, &list);
    }
    // supported_groups: x25519
    ext(&mut exts, 10, &[0x00, 0x02, 0x00, 0x1d]);
    // signature_algorithms
    ext(
        &mut exts,
        13,
        &[
            0x00, 0x0e, 0x04, 0x03, 0x08, 0x04, 0x04, 0x01, 0x05, 0x03, 0x05, 0x04, 0x08, 0x05,
            0x05, 0x01,
        ],
    );
    // supported_versions: TLS 1.3
    ext(&mut exts, 43, &[0x02, 0x03, 0x04]);
    // key_share
    let mut share: Vec<u8> = Vec::new();
    share.extend_from_slice(&0x001du16.to_be_bytes());
    share.extend_from_slice(&32u16.to_be_bytes());
    share.extend_from_slice(ec_public);
    let mut share_list: Vec<u8> = Vec::new();
    share_list.extend_from_slice(&(share.len() as u16).to_be_bytes());
    share_list.extend_from_slice(&share);
    ext(&mut exts, 51, &share_list);
    // psk_key_exchange_modes: psk_dhe_ke
    ext(&mut exts, 45, &[0x01, 0x01]);
    // alpn: http/1.1
    let mut alpn: Vec<u8> = Vec::new();
    alpn.push(8);
    alpn.extend_from_slice(b"http/1.1");
    let mut alpn_list: Vec<u8> = Vec::new();
    alpn_list.extend_from_slice(&(alpn.len() as u16).to_be_bytes());
    alpn_list.extend_from_slice(&alpn);
    ext(&mut exts, 16, &alpn_list);

    body.extend_from_slice(&(exts.len() as u16).to_be_bytes());
    body.extend_from_slice(&exts);

    let mut msg: Vec<u8> = Vec::with_capacity(body.len() + 4);
    msg.push(1); // client_hello
    msg.extend_from_slice(&[0, 0, 0]);
    msg[1..4].copy_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
    msg.extend_from_slice(&body);
    msg
}

fn parse_server_hello(body: &[u8]) -> Result<([u8; 32], [u8; 32]), TlsError> {
    let mut pos = 0;
    let take = |pos: &mut usize, n: usize| -> Result<&[u8], TlsError> {
        if *pos + n > body.len() {
            return Err(TlsError::Protocol("truncated ServerHello"));
        }
        let s = &body[*pos..*pos + n];
        *pos += n;
        Ok(s)
    };
    let _legacy_version = take(&mut pos, 2)?;
    let random_bytes = take(&mut pos, 32)?;
    let mut random = [0u8; 32];
    random.copy_from_slice(random_bytes);
    let sid_len = take(&mut pos, 1)?[0] as usize;
    let _ = take(&mut pos, sid_len)?;
    let suite = take(&mut pos, 2)?;
    if suite != [0x13u8, 0x03u8] {
        return Err(TlsError::Protocol("unsupported cipher suite"));
    }
    let _compression = take(&mut pos, 1)?;
    let mut server_pub: Option<[u8; 32]> = None;
    let mut negotiated_13 = false;
    if pos < body.len() {
        let ext_len_bytes = take(&mut pos, 2)?;
        let ext_len = u16::from_be_bytes([ext_len_bytes[0], ext_len_bytes[1]]) as usize;
        let ext_end = (pos + ext_len).min(body.len());
        while pos + 4 <= ext_end {
            let etype = u16::from_be_bytes([body[pos], body[pos + 1]]);
            let elen = u16::from_be_bytes([body[pos + 2], body[pos + 3]]) as usize;
            pos += 4;
            if pos + elen > body.len() {
                return Err(TlsError::Protocol("truncated extension"));
            }
            let data = &body[pos..pos + elen];
            match etype {
                43 => {
                    if data.len() >= 2 && data[0..2] == [0x03, 0x04] {
                        negotiated_13 = true;
                    }
                }
                51 => {
                    // server key_share: group(2) len(2) key(32)
                    if data.len() >= 36
                        && data[0..2] == [0x00, 0x1d]
                        && u16::from_be_bytes([data[2], data[3]]) == 32
                    {
                        let mut pub_key = [0u8; 32];
                        pub_key.copy_from_slice(&data[4..36]);
                        server_pub = Some(pub_key);
                    }
                }
                _ => {}
            }
            pos += elen;
        }
    }
    if !negotiated_13 {
        return Err(TlsError::Protocol("TLS 1.3 not negotiated"));
    }
    match server_pub {
        Some(pk) => Ok((random, pk)),
        None => Err(TlsError::Protocol("missing server key_share")),
    }
}

fn parse_certificate_message(body: &[u8]) -> Result<Vec<Vec<u8>>, TlsError> {
    let mut pos = 0;
    let take = |pos: &mut usize, n: usize| -> Result<&[u8], TlsError> {
        if *pos + n > body.len() {
            return Err(TlsError::Protocol("truncated Certificate"));
        }
        let s = &body[*pos..*pos + n];
        *pos += n;
        Ok(s)
    };
    let ctx_len = take(&mut pos, 1)?[0] as usize;
    let _ = take(&mut pos, ctx_len)?;
    let list_bytes = take(&mut pos, 3)?;
    let list_len = ((list_bytes[0] as usize) << 16)
        | ((list_bytes[1] as usize) << 8)
        | list_bytes[2] as usize;
    let list_end = (pos + list_len).min(body.len());
    let mut chain = Vec::new();
    while pos + 3 <= list_end {
        let cert_len = ((body[pos] as usize) << 16)
            | ((body[pos + 1] as usize) << 8)
            | body[pos + 2] as usize;
        pos += 3;
        if pos + cert_len + 2 > body.len() {
            return Err(TlsError::Protocol("truncated certificate entry"));
        }
        chain.push(body[pos..pos + cert_len].to_vec());
        pos += cert_len;
        let ext_len = u16::from_be_bytes([body[pos], body[pos + 1]]) as usize;
        pos += 2 + ext_len;
    }
    Ok(chain)
}

fn certificate_verify_input(transcript: &[u8]) -> Vec<u8> {
    let mut input: Vec<u8> = Vec::with_capacity(64 + 34 + 32);
    input.resize(64, 0x20);
    input.extend_from_slice(b"TLS 1.3, server CertificateVerify");
    input.push(0x00);
    input.extend_from_slice(&sha256(transcript));
    input
}

fn verify_certificate_verify(key: &PublicKey, signed: &[u8], body: &[u8]) -> Result<(), TlsError> {
    if body.len() < 4 {
        return Err(TlsError::Protocol("short CertificateVerify"));
    }
    let alg = u16::from_be_bytes([body[0], body[1]]);
    let sig_len = u16::from_be_bytes([body[2], body[3]]) as usize;
    if body.len() < 4 + sig_len {
        return Err(TlsError::Protocol("truncated CertificateVerify signature"));
    }
    let signature = &body[4..4 + sig_len];
    let ok = match alg {
        0x0403 => ecdsa_verify(key, HashAlg::Sha256, signed, signature, true),
        0x0503 => ecdsa_verify(key, HashAlg::Sha384, signed, signature, true),
        0x0504 => ecdsa_verify(key, HashAlg::Sha384, signed, signature, true),
        0x0401 => rsa_pkcs1_verify(key, HashAlg::Sha256, signed, signature),
        0x0501 => rsa_pkcs1_verify(key, HashAlg::Sha384, signed, signature),
        0x0804 => rsa_pss_verify(key, HashAlg::Sha256, signed, signature),
        0x0805 => rsa_pss_verify(key, HashAlg::Sha384, signed, signature),
        _ => return Err(TlsError::Protocol("unsupported CertificateVerify algorithm")),
    };
    if ok {
        Ok(())
    } else {
        let key_kind = match key {
            PublicKey::Rsa { .. } => "rsa",
            PublicKey::Ec { curve, .. } => match curve {
                CurveId::P256 => "ec-p256",
                CurveId::P384 => "ec-p384",
            },
        };
        Err(TlsError::ProtocolDetail(format!(
            "CV invalid alg=0x{alg:04x} key={key_kind} siglen={}",
            signature.len()
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::net::TcpStream;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn protected_record_roundtrip() {
        let key = [7u8; 32];
        let iv = [3u8; 12];
        // Build a protected application-data record by hand (seq 0).
        let mut inner_plain = b"hello tls".to_vec();
        inner_plain.push(CT_APPLICATION);
        let mut header = [0u8; 5];
        header[0] = CT_APPLICATION;
        header[1] = 0x03;
        header[2] = 0x03;
        header[3..5].copy_from_slice(&((inner_plain.len() + 16) as u16).to_be_bytes());
        let nonce = nonce_for(&iv, 0);
        let ciphertext = chacha20_poly1305_encrypt(&key, &nonce, &header, &inner_plain);
        let mut record_bytes = header.to_vec();
        record_bytes.extend_from_slice(&ciphertext);

        let stream = Cursor::new(record_bytes);
        let mut tls = TlsStream {
            inner: stream,
            read_key: key,
            read_iv: iv,
            read_seq: 0,
            hs_read_key: [0; 32],
            hs_read_iv: [0; 12],
            hs_read_seq: 0,
            hs_fallback: false,
            hs_consumed: 0,
            alt_read_key: [0; 32],
            alt_read_iv: [0; 12],
            dbg_final_hash: [0; 32],
            dbg_transcript_len: 0,
            write_key: [0; 32],
            write_iv: [0; 12],
            write_seq: 0,
            encrypted_read: true,
            hs_buf: Vec::new(),
            plain_buf: Vec::new(),
            plain_pos: 0,
            saw_close_notify: false,
        };
        let (ctype, rheader, body) = tls.read_raw_record().unwrap();
        assert_eq!(ctype, CT_APPLICATION);
        let (plain, inner_type) = tls.decrypt_record(&rheader, &body).unwrap();
        assert_eq!(plain, b"hello tls".to_vec());
        assert_eq!(inner_type, CT_APPLICATION);
    }

    #[test]
    fn client_hello_shape() {
        let config = TlsConfig {
            roots: vec![],
            server_name: "example.com".to_string(),
            now_unix: 0,
        };
        let ch = build_client_hello(&config, &[1u8; 32], &[2u8; 32], &[9u8; 32]);
        assert_eq!(ch[0], 1);
        let declared = ((ch[1] as usize) << 16) | ((ch[2] as usize) << 8) | ch[3] as usize;
        assert_eq!(declared, ch.len() - 4);
        assert_eq!(&ch[4..6], &[0x03u8, 0x03u8][..]);
    }


    #[test]
    fn cv_schemes_verify() {
        let transcript = b"fake-transcript-for-cv-test".repeat(3);
        let signed = certificate_verify_input(&transcript);
        // RSA-PSS-SHA256 (salt 32)
        let rsa_key = PublicKey::Rsa {
            modulus: BigUint::from_be_bytes(&unhex("972f91ec80e6fe58cab514423309607055207a68efe996369dfa2eaf8c0691ae3201932a1a2cd238ed226ede8843c38366e9008e6d0e6b769086e508910a1b2d60cae76643bfbf68cbb2e86706ec9de97b3bb5c2bc51a486dd076f954fdaca31258fe6d87b4d0ffb5030d0bf6f765d8c58d2fe53a3e1d8dc07be5d71abefb967e6439f1de83a588557704af1ed630c9788a1c632585a5e7d4aa7fa2d362a284359a6722a09e796ecb466789375bdb5961897a26e6429e9dba7ad2a0e0dadaa1b0c5a6d4612e73f43c7219ac1d958f14a43d3a3af8f5162d0a6bbf54c2e8a1a016844adcf9613009bf5c449f857cd2bfbfb5ec2e0da0941ac9a3b475cccc62589")),
            exponent: BigUint::from_u64(65537),
        };
        let mut body = vec![0x08u8, 0x04];
        body.extend_from_slice(&256u16.to_be_bytes());
        body.extend_from_slice(&unhex("49569db76b6b00338f2c7681f8cf58dea90900abb697f3f5462517ab1b96866913a5cdd86890407696ce8a0aae01c7db735808783c54554f0412940146ba4bd8d78abf4150f1b8245e94e7cee5b98bccd5edd268b3673cfe7e528a529fd4fb3c5fa5580f350a1a0ab15b4e54165c2f4082c06003f3b668cab8ea2fcc0c6ba99bc5ec43d739055791d0b82ae6033e0f28e74b89f3e18ee955c6e08fe39086ae9fa4e84740d1aff13531b0a2aa3f3afe313120170bda81188ecc8ae3f253be363ddd9363673de2dfec395b5138dbdde29fc41f0dd9e5b393a58a62f3e8876d224f92b32ab7c3b3be88a9cd8fb9103eeebb072bf6b8210d98839f4da2d08031c49a"));
        verify_certificate_verify(&rsa_key, &signed, &body).expect("rsa-pss cv");
        // ECDSA P-256 raw
        let p256_key = PublicKey::Ec {
            curve: CurveId::P256,
            x: BigUint::from_be_bytes(&unhex("ac565cbce7b2571f4c6c242cfc6f459b4e45ac7ead5ccc67f6bbe39c51ec9049")),
            y: BigUint::from_be_bytes(&unhex("cf5c288bd80e6abe0da2ecffd7d73e4ad1ac0e8a304c61deeee3e84b6e68b0a6")),
        };
        let mut body = vec![0x04u8, 0x03];
        body.extend_from_slice(&71u16.to_be_bytes());
        body.extend_from_slice(&unhex("3045022100c11f7b40effa33777452bfb498c858fad273e0c1d8e81c516bdca95666ee648602203d812d6da65d73471b874b98732e9d30bb1dbeec61c3789a6121e1da8dad4d06"));
        verify_certificate_verify(&p256_key, &signed, &body).expect("p256 cv");
        // ECDSA P-384 raw (SHA384)
        let p384_key = PublicKey::Ec {
            curve: CurveId::P384,
            x: BigUint::from_be_bytes(&unhex("3c73047d3ecbc49705cad4c791cd67ca6a991ad3d42031e1215c174b6d37a71c5f88a85c8ceccd3e8f55da8b99c332c2")),
            y: BigUint::from_be_bytes(&unhex("73c06919994657819ccbf843b53b1b6c9aec5e96ec6847d860025e92b7c8676c47ee41150a61fc164c5b4b74ac2a0e5c")),
        };
        let mut body = vec![0x05u8, 0x03];
        body.extend_from_slice(&104u16.to_be_bytes());
        body.extend_from_slice(&unhex("3066023100b46b31ffa6521466073af0362c439a4713f3b14a0fac47f77318cc4da7599103cf35f6507011d61fe353c68b56eb38e40231008794b95802119cda2c0f0ba70d43e238a15afce476c0d04420757795ca4ce2ae15e83518cb2435cdcfac327d3c9cb9b8"));
        verify_certificate_verify(&p384_key, &signed, &body).expect("p384 cv");
    }


    #[test]
    fn app_secret_composition() {
        let mut hs_secret = [0u8; 32];
        for i in 0..32 { hs_secret[i] = 32 + i as u8; }
        let transcript = b"transcript-test-data".repeat(10);
        let empty_hash = sha256(b"");
        let derived = hkdf_expand_label(&hs_secret, "derived", &empty_hash, 32);
        let mut derived_arr = [0u8; 32];
        derived_arr.copy_from_slice(&derived);
        let master = hkdf_extract(&derived_arr, &[0u8; 32]);
        assert_eq!(hex(&master), "989a6f0a3c6e6db3b29e67881575f5df56b98926406b33ee24f729c6024768df", "master");
        let final_hash = sha256(&transcript);
        let server_app = hkdf_expand_label(&master, "s ap traffic", &final_hash, 32);
        assert_eq!(hex(&server_app), "c1f169060db653524e4d8f968eeaf266160576c506c55660cd6b14ced46fbdfa", "server_app");
        let client_app = hkdf_expand_label(&master, "c ap traffic", &final_hash, 32);
        assert_eq!(hex(&client_app), "37cf9d71b9feddc10b45e2a7fd17512ac9e0017819b2c095ab96aece4a84e328", "client_app");
    }

    /// Live end-to-end check against github.com. Skipped silently
    /// when the environment cannot reach the host (offline CI);
    /// when reachable, the full handshake + certificate chain
    /// validation must succeed and an HTTP response must come back.
    #[test]
    fn live_github_tls() {
        let stream = match TcpStream::connect("github.com:443") {
            Ok(s) => s,
            Err(_) => return,
        };
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(15)))
            .unwrap();
        stream
            .set_write_timeout(Some(std::time::Duration::from_secs(15)))
            .unwrap();
        let roots: Vec<Vec<u8>> = vec![
        unhex("3082056b30820353a0030201020211008210cfb0d240e3594463e0bb63828b00300d06092a864886f70d01010b0500304f310b300906035504061302555331293027060355040a1320496e7465726e65742053656375726974792052657365617263682047726f7570311530130603550403130c4953524720526f6f74205831301e170d3135303630343131303433385a170d3335303630343131303433385a304f310b300906035504061302555331293027060355040a1320496e7465726e65742053656375726974792052657365617263682047726f7570311530130603550403130c4953524720526f6f7420583130820222300d06092a864886f70d01010105000382020f003082020a0282020100ade82473f41437f39b9e2b57281c87bedcb7df38908c6e3ce657a078f775c2a2fef56a6ef6004f28dbde68866c4493b6b163fd14126bbf1fd2ea319b217ed1333cba48f5dd79dfb3b8ff12f1219a4bc18a8671694a66666c8f7e3c70bfad292206f3e4c0e680aee24b8fb7997e94039fd347977c99482353e838ae4f0a6f832ed149578c8074b6da2fd0388d7b0370211b75f2303cfa8faeddda63abeb164fc28e114b7ecf0be8ffb5772ef4b27b4ae04c12250c708d0329a0e15324ec13d9ee19bf10b34a8c3f89a36151deac870794f46371ec2ee26f5b9881e1895c34796c76ef3b906279e6dba49a2f26c5d010e10eded9108e16fbb7f7a8f7c7e50207988f360895e7e237960d36759efb0e72b11d9bbc03f94905d881dd05b42ad641e9ac0176950a0fd8dfd5bd121f352f28176cd298c1a80964776e4737baceac595e689d7f72d689c50641293e593edd26f524c911a75aa34c401f46a199b5a73a516e863b9e7d72a712057859ed3e5178150b038f8dd02f05b23e7b4a1c4b730512fcc6eae050137c439374b3ca74e78e1f0108d030d45b7136b407bac130305c48b7823b98a67d608aa2a32982ccbabd83041ba2830341a1d605f11bc2b6f0a87c863b46a8482a88dc769a76bf1f6aa53d198feb38f364dec82b0d0a28fff7dbe21542d422d0275de179fe18e77088ad4ee6d98b3ac6dd27516effbc64f533434f0203010001a3423040300e0603551d0f0101ff040403020106300f0603551d130101ff040530030101ff301d0603551d0e0416041479b459e67bb6e5e40173800888c81a58f6e99b6e300d06092a864886f70d01010b05000382020100551f58a9bcb2a850d00cb1d81a6920272908ac61755c8a6ef882e5692fd5f6564bb9b8731059d321977ee74c71fbb2d260ad39a80bea17215685f1500e59ebcee059e9bac915ef869d8f8480f6e4e99190dc179b621b45f06695d27c6fc2ea3bef1fcfcbd6ae27f1a9b0c8aefd7d7e9afa2204ebffd97fea912b22b1170e8ff28a345b58d8fc01c954b9b826cc8a8833894c2d843c82dfee965705ba2cbbf7c4b7c74e3b82be31c822737392d1c280a43939103323824c3c9f86b255981dbe29868c229b9ee26b3b573a82704ddc09c789cb0a074d6ce85d8ec9efceabc7bbb52b4e45d64ad026cce572ca086aa595e315a1f7a4edc92c5fa5fbffac28022ebed77bbbe3717b9016d3075e46537c3707428cd3c4969cd599b52ae0951a8048ae4c3907cecc47a452952bbab8fbadd233537de51d4d6dd5a1b1c7426fe64027355ca328b7078de78d3390e7239ffb509c796c46d5b415b3966e7e9b0c963ab8522d3fd65be1fb08c284fe24a8a389daac6ae1182ab1a843615bd31fdc3b8d76f22de88d75df17336c3d53fb7bcb415fffdca2d06138e196b8ac5d8b37d775d533c09911ae9d41c1727584be0241425f67244894d19b27be073fb9b84f817451e17ab7ed9d23e2bee0d52804133c31039edd7a6c8fc60718c67fde478e3f289e0406cfa5543477bdec899be91743df5bdb5ffe8e1e57a2cd409d7e6222dade1827"),
        unhex("308203af30820297a0030201020210083be056904246b1a1756ac95991c74a300d06092a864886f70d01010505003061310b300906035504061302555331153013060355040a130c446967694365727420496e6331193017060355040b13107777772e64696769636572742e636f6d3120301e06035504031317446967694365727420476c6f62616c20526f6f74204341301e170d3036313131303030303030305a170d3331313131303030303030305a3061310b300906035504061302555331153013060355040a130c446967694365727420496e6331193017060355040b13107777772e64696769636572742e636f6d3120301e06035504031317446967694365727420476c6f62616c20526f6f7420434130820122300d06092a864886f70d01010105000382010f003082010a0282010100e23be11172dea8a4d3a357aa50a28f0b7790c9a2a5ee12ce965b010920cc0193a74e30b753f743c46900579de28d22dd870640008109cece1b83bfdfcd3b7146e2d666c705b37627168f7b9e1e957deeb748a308dad6af7a0c3906657f4a5d1fbc17f8abbeee28d7747f7a78995985686e5c23324bbf4ec0e85a6de370bf7710bffc01f685d9a844105832a97518d5d1a2be47e2276af49a33f84908608bd45fb43a84bfa1aa4a4c7d3ecf4f5f6c765ea04b37919edc22e66dce141a8e6acbfecdb3146417c75b299e32bff2eefad30b42d4abb74132da0cd4eff881d5bb8d583fb51be84928a270da3104ddf7b216f24c0a4e07a8ed4a3d5eb57fa390c3af270203010001a3633061300e0603551d0f0101ff040403020186300f0603551d130101ff040530030101ff301d0603551d0e0416041403de503556d14cbb66f0a3e21b1bc397b23dd155301f0603551d2304183016801403de503556d14cbb66f0a3e21b1bc397b23dd155300d06092a864886f70d01010505000382010100cb9c37aa4813120afadd449c4f52b0f4dfae04f5797908a32418fc4b2b84c02db9d5c7fef4c11f58cbb86d9c7a74e79829ab11b5e370a0a1cd4c8899938c9170e2ab0f1cbe93a9ff63d5e40760d3a3bf9d5b09f1d58ee353f48e63fa3fa7dbb466df6266d6d16e418df22db5ea774a9f9d58e22b59c04023ed2d2882453e7954922698e08048a837eff0d6796016deace80ecd6eac4417382f49dae1453e2ab93653cf3a5006f72ee8c457496c612118d504ad783c2c3a806ba7ebaf1514e9d889c1b9386ce2916c8aff64b977255730c01b24a3e1dce9df477cb5b424080530ec2dbd0bbf45bf50b9a9f3eb980112adc888c698345f8d0a3cc6e9d595956dde"),
        unhex("3082038e30820276a0030201020210033af1e6a711a9a0bb2864b11d09fae5300d06092a864886f70d01010b05003061310b300906035504061302555331153013060355040a130c446967694365727420496e6331193017060355040b13107777772e64696769636572742e636f6d3120301e06035504031317446967694365727420476c6f62616c20526f6f74204732301e170d3133303830313132303030305a170d3338303131353132303030305a3061310b300906035504061302555331153013060355040a130c446967694365727420496e6331193017060355040b13107777772e64696769636572742e636f6d3120301e06035504031317446967694365727420476c6f62616c20526f6f7420473230820122300d06092a864886f70d01010105000382010f003082010a0282010100bb37cd34dc7b6bc9b26890ad4a75ff46ba210a088df51954c9fb88dbf3aef23a89913c7ae6ab061a6bcfac2de85e092444ba629a7ed6a3a87ee054752005ac50b79c631a6c30dcda1f19b1d71edefdd7e0cb948337aeec1f434edd7b2cd2bd2ea52fe4a9b8ad3ad499a4b625e99b6b00609260ff4f214918f76790ab61069c8ff2bae9b4e992326bb5f357e85d1bcd8c1dab95049549f3352d96e3496ddd77e3fb494bb4ac5507a98f95b3b423bb4c6d45f0f6a9b29530b4fd4c558c274a57147c829dcd7392d3164a060c8c50d18f1e09be17a1e621cafd83e510bc83a50ac46728f67314143d4676c387148921344daf0f450ca649a1babb9cc5b1338329850203010001a3423040300f0603551d130101ff040530030101ff300e0603551d0f0101ff040403020186301d0603551d0e041604144e2254201895e6e36ee60ffafab912ed06178f39300d06092a864886f70d01010b05000382010100606728946f0e4863eb31ddea6718d5897d3cc58b4a7fe9bedb2b17dfb05f73772a3213398167428423f2456735ec88bff88fb0610c34a4ae204c84c6dbf835e176d9dfa642bbc74408867f3674245ada6c0d145935bdf249ddb61fc9b30d472a3d992fbb5cbbb5d420e1995f534615db689bf0f330d53e31e28d849ee38adada963e3513a55ff0f970507047411157194ec08fae06c49513172f1b259f75f2b18e99a16f13b14171fe882ac84f102055d7f31445e5e044f4ea879532930efe5346fa2c9dff8b22b94bd90945a4dea4b89a58dd1b7d529f8e59438881a49e26d56faddd0dc6377ded03921be5775f76ee3c8dc45d565ba2d9666eb33537e532b6"),
        unhex("3082023f308201c5a0030201020210055556bcf25ea43535c3a40fd5ab4572300a06082a8648ce3d0403033061310b300906035504061302555331153013060355040a130c446967694365727420496e6331193017060355040b13107777772e64696769636572742e636f6d3120301e06035504031317446967694365727420476c6f62616c20526f6f74204733301e170d3133303830313132303030305a170d3338303131353132303030305a3061310b300906035504061302555331153013060355040a130c446967694365727420496e6331193017060355040b13107777772e64696769636572742e636f6d3120301e06035504031317446967694365727420476c6f62616c20526f6f742047333076301006072a8648ce3d020106052b8104002203620004dda7d9bb8ab80bfb0b7f21d2f0bebe73f3335d1abc34eadec69bbcd095f6f0ccd00bba615b51467e9e2d9fee8e630c17ec0770f5cf842e40839ce83f416d3badd3a4145936789d0343ee10136c72deae88a7a16bb543ce67dc23ff031ca3e23ea3423040300f0603551d130101ff040530030101ff300e0603551d0f0101ff040403020186301d0603551d0e04160414b3db48a4f9a1c5d8ae3641cc1163696229bc4bc6300a06082a8648ce3d0403030368003065023100adbcf26c3f124ad12d39c30a099773f488368c8827bbe6888d5085a763f99e32de66930ff1ccb1098fdd6cabfa6b7fa0023039665bc2648db89e50dca8d549a2edc7dcd1497f1701b8c8868f4e8c882ba89aa98ac5d100bdf854e29ae55b7cb32717"),
        unhex("308202193082019fa003020102021009e09365acf7d9c8b93e1c0b042a2ef3300a06082a8648ce3d040303304e310b300906035504061302555331173015060355040a130e44696769436572742c20496e632e312630240603550403131d446967694365727420544c5320454343205033383420526f6f74204735301e170d3231303131353030303030305a170d3436303131343233353935395a304e310b300906035504061302555331173015060355040a130e44696769436572742c20496e632e312630240603550403131d446967694365727420544c5320454343205033383420526f6f742047353076301006072a8648ce3d020106052b8104002203620004c144a1cf1197509ade23823507cdd0cb189dd2f17f77354f3bdd947252edc23bf8ecfa7b6b5820ec99aec9fc68b375b9db09ecc813f54ec60a1d66304cbb1f470a3c611042297ca5080ee022e9d33568ce9b639f84b5994d58a08ef554e795c9a3423040301d0603551d0e04160414c151455059ab3ee72c5afa2022120780887c116a300e0603551d0f0101ff040403020186300f0603551d130101ff040530030101ff300a06082a8648ce3d0403030368003065023100896a8d47e7ecfc6e5503d9676c264e83c6fdc9fb2b13bcb77a8cb465d269696313633b26502e01a17906919d48bfc2be023047c3157bb1a091994993a83c7ce846068b2cf23100949d62c889bd198414e9a5fb01b80d76438c2e53cb7cdf0c179650"),
        unhex("308205663082034ea003020102021008f9b478a8fa7eda6a333789de7ccf8a300d06092a864886f70d01010c0500304d310b300906035504061302555331173015060355040a130e44696769436572742c20496e632e312530230603550403131c446967694365727420544c53205253413430393620526f6f74204735301e170d3231303131353030303030305a170d3436303131343233353935395a304d310b300906035504061302555331173015060355040a130e44696769436572742c20496e632e312530230603550403131c446967694365727420544c53205253413430393620526f6f7420473530820222300d06092a864886f70d01010105000382020f003082020a0282020100b3d0f4c979119dfdfc6681e7ccd5e4bcec813e6a358e2eb7e7deaff9074dcf309dea090b99bd6c57da184ab878ac3a39a8a648ac2e72e5bdebf11acde7a403a93f11b4d82f8916fb94013dbb2ff81305a1781c8e28e045e083f4591b95b3ae7e0345e5bec242feeef23cb6851398329d16a829c20b1c38dc9f31775cbf27a3fc27acb72bbd749b172df281da5db0e123173e884a1223d0eacf9dde0317b1424aa0164ca46d93e93f3aee3a7c9d589df44e8ffc3b23c86db8e205daccebecc331f4d7a7295480cf445b4c6f309ef3ccdd1f94439d4d7f70700dd43ad137f06c9d9bc0149358efcd413875bc1303957c7fe35ce9d50dd5e27c1062aa6bf03d76f33fa3e8b0c1fdefaa574dac86a718b429c12c0ebf64be298cd8022dcd5c2ff27fef15f40c15ac0ab0f1d30d4f6a4d779701a0f166b7b7ceefceececa575caace3e163f7b8a104c8bc7b3f5d2d162256ed4849fea72f7930259bba6b2d3f9d3bc417e71d2efbf2cfa6fce3142c9698218cb491e9196083f2302b067350d5983b06e9c78a0c608c28f8529b6ee1f64dbb06249bd72b263ffd2a2f71f5d624be7f319e0f6de88f4f4da33fff35eadf495e418f86f9f177794b1bb4a35e2ffb4602d066135e5e854fced870887bce01b59697d7cd7dfd82f8c224c1ca01394f8da2c114401f9c66d50c0946d6f2d0d14876563a43cbb60a1139ba8c136c06b59ecfeb0203010001a3423040301d0603551d0e0416041451331ced3640af17d325cd6968f2af4e233eb341300e0603551d0f0101ff040403020186300f0603551d130101ff040530030101ff300d06092a864886f70d01010c0500038202010060a6af5b5f57da89db4b50a9c4233521ffd061308491b73f10cf258ec9bf4634d9c121261c7019721ea3c987fea94364963ac853040ab641bbc44700d99f18183bb20ef334ea24f7ddaf2060ae92285f36e75de4dec73cdb5039adbb3d284d967c76c65bf4c1db14a5ab19620718405f9791dc9cc7abb5510de6695355cc397ddac5115572c53b8b89f8342da417e517e6997d30882137cd30173db8f2bca875a043dc3e894b90ae6d03e01ca3a09609bb7da3b72a10444b46073463ed31b904eea39b9aaee63178f4ea24613bab5864ffbb8727622581dfdca12ff6eda7ff7a8f512e30f8a401d285395f0199966f5a5b701946fe86603ead801009dd39252f587fbbd274f0f7461f46394ad853d0f32e3b71a5d46ffcf367e4078fdd2619e18d5bfaa393119be9c83ac355689a92e1527638e8e1babdfb4fd5efb3e7488331f08221e3b6bea7ab6fef9fdf4ccf01b8626a233de7094d801b7b30a4c3dd077f34bea426b2f641e8091de32098aa374ffff7f1e2297031473f74d01416fa218a02d58a0994772ef259288b7c50920a6678388375c4b55aa811c6e5c19d6655cf53c4afd77585a9421356ec217781935a0cea96d949caa108f2973b6d9b041824448e7c01f2dc25d85e869ab139dbf591326ad1a6708aa2f7dea4458526a81e8c5d295bc84bd89a6a035e70f2854f6c4b682fca54f68cda32fec36b833f38c67e")
        ];
        let config = TlsConfig {
            roots,
            server_name: "github.com".to_string(),
            now_unix: now_unix(),
        };
        let mut tls = match TlsStream::connect(stream, &config) {
            Ok(s) => s,
            Err(e) => panic!("live: handshake failed: {e}"),
        };
        tls.write_all(
            b"GET /robots.txt HTTP/1.1\r\nHost: github.com\r\nConnection: close\r\nUser-Agent: KIMIA-test\r\n\r\n",
        )
        .unwrap_or_else(|e| panic!("live: write failed: {e}"));
        let mut buf = Vec::new();
        tls.read_to_end(&mut buf)
            .unwrap_or_else(|e| panic!("live: read failed: {e}"));
        let text = String::from_utf8_lossy(&buf);
        assert!(
            text.starts_with("HTTP/"),
            "expected an HTTP response, got: {}",
            &text[..text.len().min(80)]
        );
    }
}
