//! TLS 1.3 client (RFC 8446 subset) written from scratch on top of
//! the primitives in [`crate::crypto`] and the certificate
//! validation in [`crate::certs`]. Supported: the
//! TLS_AES_128_GCM_SHA256, TLS_AES_256_GCM_SHA384, and
//! TLS_CHACHA20_POLY1305_SHA256 cipher suites with X25519 key
//! exchange, RSA/ECDSA certificate signatures (PKCS#1 v1.5, PSS,
//! ECDSA P-256 with SHA-256/SHA-384), SNI, ALPN `http/1.1`, and one
//! HelloRetryRequest round, PSK session resumption
//! (NewSessionTicket capture and abbreviated handshakes), and
//! post-handshake NewSessionTicket handling. Deliberate gaps:
//! 0-RTT early data, client certificates, and other
//! post-handshake messages (KeyUpdate is ignored).

use std::fmt;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::certs::{
    CurveId,
    ecdsa_verify, parse_certificate, rsa_pkcs1_verify, rsa_pss_verify, verify_certificate_chain,
    BigUint, CertError, HashAlg, PublicKey,
};
use crate::crypto::{
    aes_gcm_decrypt, aes_gcm_encrypt, chacha20_poly1305_decrypt, chacha20_poly1305_encrypt,
    hkdf_expand_label_g, hkdf_extract_g, hmac_g, sha256, x25519, x25519_base,
    HashAlg as SuiteHash,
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
    /// Optional resumption-session cache. When set, tickets from
    /// NewSessionTicket messages are stored here and offered on
    /// later connections to the same server name.
    pub sessions: Option<SessionCache>,
}

const CT_CHANGE_CIPHER: u8 = 20;
const CT_ALERT: u8 = 21;
const CT_HANDSHAKE: u8 = 22;
const CT_APPLICATION: u8 = 23;
const MAX_RECORD: usize = 18_432;
const MAX_APP_CHUNK: usize = 16_384;

type Iv12 = [u8; 12];

/// Negotiated TLS 1.3 cipher suite.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Suite {
    Aes128Gcm,
    Aes256Gcm,
    ChaCha,
}

impl Suite {
    fn from_id(id: [u8; 2]) -> Option<Suite> {
        match id {
            [0x13, 0x01] => Some(Suite::Aes128Gcm),
            [0x13, 0x02] => Some(Suite::Aes256Gcm),
            [0x13, 0x03] => Some(Suite::ChaCha),
            _ => None,
        }
    }

    fn hash(self) -> SuiteHash {
        match self {
            Suite::Aes128Gcm | Suite::ChaCha => SuiteHash::Sha256,
            Suite::Aes256Gcm => SuiteHash::Sha384,
        }
    }

    fn key_len(self) -> usize {
        match self {
            Suite::Aes128Gcm => 16,
            _ => 32,
        }
    }
}

fn traffic_keys(secret: &[u8], suite: Suite) -> (Vec<u8>, Iv12) {
    let key = hkdf_expand_label_g(suite.hash(), secret, "key", &[], suite.key_len());
    let iv_out = hkdf_expand_label_g(suite.hash(), secret, "iv", &[], 12);
    let mut iv = [0u8; 12];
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

/// A resumption ticket captured from a NewSessionTicket message,
/// together with the PSK derived for it (RFC 8446 section 4.6.1).
#[derive(Clone)]
struct StoredSession {
    server_name: String,
    psk: Vec<u8>,
    ticket: Vec<u8>,
    ticket_age_add: u32,
    issued_unix: i64,
    lifetime_secs: u32,
    hash: SuiteHash,
}

impl StoredSession {
    fn is_valid(&self, now_unix: i64) -> bool {
        if self.lifetime_secs == 0 {
            return false;
        }
        let cap = self.lifetime_secs.min(604_800) as i64;
        let age = (now_unix - self.issued_unix).max(0);
        age <= cap
    }
}

/// Thread-safe cache of TLS 1.3 resumption sessions, keyed by
/// server name. Share one instance through `TlsConfig::sessions`
/// to enable ticket capture and PSK resumption across connections.
#[derive(Clone, Default)]
pub struct SessionCache {
    inner: Arc<Mutex<Vec<StoredSession>>>,
}

impl SessionCache {
    pub fn new() -> SessionCache {
        SessionCache {
            inner: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Returns the newest still-valid session for `server_name`,
    /// opportunistically dropping expired entries.
    fn lookup(&self, server_name: &str, now_unix: i64) -> Option<StoredSession> {
        let mut guard = self.inner.lock().ok()?;
        guard.retain(|s| s.is_valid(now_unix));
        guard
            .iter()
            .rev()
            .find(|s| s.server_name == server_name)
            .cloned()
    }

    /// Stores a session, replacing any identical ticket and
    /// keeping at most four tickets per server name.
    fn store(&self, session: StoredSession) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.retain(|s| {
                !(s.server_name == session.server_name && s.ticket == session.ticket)
            });
            let mut same_name = guard
                .iter()
                .filter(|s| s.server_name == session.server_name)
                .count();
            while same_name >= 4 {
                match guard
                    .iter()
                    .position(|s| s.server_name == session.server_name)
                {
                    Some(pos) => {
                        guard.remove(pos);
                        same_name -= 1;
                    }
                    None => break,
                }
            }
            guard.push(session);
        }
    }

    /// Drops a ticket once the server has accepted it (tickets
    /// are treated as single-use).
    fn consume(&self, server_name: &str, ticket: &[u8]) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.retain(|s| !(s.server_name == server_name && s.ticket == ticket));
        }
    }
}

/// ClientHello fields reused verbatim when a
/// HelloRetryRequest forces a second ClientHello.
struct ChParams<'a> {
    random: &'a [u8; 32],
    session_id: &'a [u8; 32],
    public: &'a [u8; 32],
}

/// One PSK being offered in a ClientHello, with everything
/// needed to compute its binder.
struct PskOffer {
    identity: Vec<u8>,
    obfuscated_age: u32,
    hash: SuiteHash,
    early_secret: Vec<u8>,
    /// Transcript prefix hashed before the truncated
    /// ClientHello when computing the binder: empty for the
    /// first ClientHello, or the `message_hash` construct plus
    /// HelloRetryRequest after a retry (RFC 8446 section 4.2.11.2).
    binder_prefix: Vec<u8>,
}

/// Computes a PSK binder (RFC 8446 section 4.2.11.2): an HMAC,
/// keyed like a Finished MAC from the resumption binder key,
/// over the transcript hash of the partial ClientHello.
fn psk_binder(hash: SuiteHash, early_secret: &[u8], partial_transcript: &[u8]) -> Vec<u8> {
    let hlen = hash.output_len();
    let empty_hash = hash.digest(b"");
    let binder_key = hkdf_expand_label_g(hash, early_secret, "res binder", &empty_hash, hlen);
    let finished_key = hkdf_expand_label_g(hash, &binder_key, "finished", &[], hlen);
    hmac_g(hash, &finished_key, &hash.digest(partial_transcript))
}

/// Derives the PSK for a ticket from the resumption master
/// secret and the ticket nonce (RFC 8446 section 4.6.1).
fn derive_ticket_psk(hash: SuiteHash, resumption_secret: &[u8], ticket_nonce: &[u8]) -> Vec<u8> {
    hkdf_expand_label_g(
        hash,
        resumption_secret,
        "resumption",
        ticket_nonce,
        hash.output_len(),
    )
}

/// Parsed NewSessionTicket message (RFC 8446 section 4.6.1).
struct ParsedTicket {
    lifetime_secs: u32,
    age_add: u32,
    nonce: Vec<u8>,
    ticket: Vec<u8>,
}

fn parse_new_session_ticket(body: &[u8]) -> Option<ParsedTicket> {
    if body.len() < 9 {
        return None;
    }
    let lifetime_secs = u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
    let age_add = u32::from_be_bytes([body[4], body[5], body[6], body[7]]);
    let mut pos = 8usize;
    let nonce_len = body[pos] as usize;
    pos += 1;
    if pos + nonce_len + 2 > body.len() {
        return None;
    }
    let nonce = body[pos..pos + nonce_len].to_vec();
    pos += nonce_len;
    let ticket_len = u16::from_be_bytes([body[pos], body[pos + 1]]) as usize;
    pos += 2;
    if pos + ticket_len > body.len() {
        return None;
    }
    let ticket = body[pos..pos + ticket_len].to_vec();
    Some(ParsedTicket {
        lifetime_secs,
        age_add,
        nonce,
        ticket,
    })
}

pub struct TlsStream<S: Read + Write> {
    inner: S,
    read_key: Vec<u8>,
    read_iv: Iv12,
    read_seq: u64,
    suite: Suite,

    write_key: Vec<u8>,
    write_iv: Iv12,
    write_seq: u64,
    encrypted_read: bool,
    hs_buf: Vec<u8>,
    plain_buf: Vec<u8>,
    plain_pos: usize,
    saw_close_notify: bool,
    // Session-resumption state (RFC 8446 section 4.6.1).
    sessions: Option<SessionCache>,
    session_name: String,
    session_issued_at: i64,
    resumption_secret: Vec<u8>,
    session_hash: SuiteHash,
    psk_resumed: bool,
    alpn: Option<String>,
}

impl<S: Read + Write> TlsStream<S> {
    /// Runs the client handshake over `stream`, verifying the
    /// server certificate against `config` before returning.
    pub fn connect(stream: S, config: &TlsConfig) -> Result<TlsStream<S>, TlsError> {
        let mut tls = TlsStream {
            inner: stream,
            read_key: Vec::new(),
            read_iv: [0; 12],
            read_seq: 0,
            suite: Suite::ChaCha,

            write_key: Vec::new(),
            write_iv: [0; 12],
            write_seq: 0,
            encrypted_read: false,
            hs_buf: Vec::new(),
            plain_buf: Vec::new(),
            plain_pos: 0,
            saw_close_notify: false,
            sessions: config.sessions.clone(),
            session_name: config.server_name.clone(),
            session_issued_at: config.now_unix,
            resumption_secret: Vec::new(),
            session_hash: SuiteHash::Sha256,
            psk_resumed: false,
            alpn: None,
        };
        tls.handshake(config)?;
        Ok(tls)
    }

    /// ALPN protocol negotiated in EncryptedExtensions, if any.
    pub fn negotiated_alpn(&self) -> Option<&str> {
        self.alpn.as_deref()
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

        // Session resumption: offer a cached ticket PSK when one
        // is available for this server name (RFC 8446 sections
        // 4.2.11 and 4.6.1). 0-RTT early data is never sent.
        let mut offer: Option<PskOffer> = None;
        if let Some(cache) = &self.sessions {
            if let Some(stored) = cache.lookup(&config.server_name, config.now_unix) {
                let psk_hlen = stored.hash.output_len();
                let age_ms = ((config.now_unix - stored.issued_unix).max(0) as u64 * 1000) as u32;
                let early = hkdf_extract_g(stored.hash, &vec![0u8; psk_hlen], &stored.psk);
                offer = Some(PskOffer {
                    identity: stored.ticket.clone(),
                    obfuscated_age: stored.ticket_age_add.wrapping_add(age_ms),
                    hash: stored.hash,
                    early_secret: early,
                    binder_prefix: Vec::new(),
                });
            }
        }

        let client_hello =
            build_client_hello(config, &client_random, &session_id, &ec_public, offer.as_ref());
        self.send_record(CT_HANDSHAKE, &client_hello, false)?;
        let mut transcript: Vec<u8> = client_hello.clone();

        // ServerHello (possibly after one HelloRetryRequest).
        let ch_params = ChParams {
            random: &client_random,
            session_id: &session_id,
            public: &ec_public,
        };
        let (server_pub, suite, selected) = self.read_server_hello(
            config,
            &mut transcript,
            &client_hello,
            &offer,
            &ch_params,
        )?;
        self.suite = suite;
        let hash = suite.hash();
        let hlen = hash.output_len();

        // If the server selected our PSK, the handshake proceeds
        // without Certificate/CertificateVerify and the Early
        // Secret comes from the PSK; otherwise it is the usual
        // zero-PSK value for the negotiated suite hash (RFC 8446
        // sections 4.2.11 and 7.1).
        let psk_accepted = match selected {
            Some(idx) => {
                let off = offer
                    .as_ref()
                    .ok_or(TlsError::Protocol("server selected an unoffered PSK"))?;
                if idx != 0 {
                    return Err(TlsError::Protocol("PSK selected_identity out of range"));
                }
                if hash != off.hash {
                    return Err(TlsError::Protocol("suite hash differs from PSK hash"));
                }
                if let Some(cache) = &self.sessions {
                    cache.consume(&config.server_name, &off.identity);
                }
                self.psk_resumed = true;
                true
            }
            None => false,
        };

        let shared = x25519(&ec_private, &server_pub);
        let empty_hash = hash.digest(b"");
        // RFC 8446 section 7.1: Early Secret = Extract(0, PSK);
        // Handshake Secret = Extract(Derive-Secret(early, "derived"), ECDHE).
        let zero_salt = vec![0u8; hlen];
        let early_secret = if psk_accepted {
            offer.as_ref().expect("accepted PSK").early_secret.clone()
        } else {
            hkdf_extract_g(hash, &zero_salt, &zero_salt)
        };
        let derived = hkdf_expand_label_g(hash, &early_secret, "derived", &empty_hash, hlen);
        let handshake_secret = hkdf_extract_g(hash, &derived, &shared);

        let transcript_hash = hash.digest(&transcript);
        let server_hs =
            hkdf_expand_label_g(hash, &handshake_secret, "s hs traffic", &transcript_hash, hlen);
        let client_hs =
            hkdf_expand_label_g(hash, &handshake_secret, "c hs traffic", &transcript_hash, hlen);

        let (rk, riv) = traffic_keys(&server_hs, suite);
        self.read_key = rk;
        self.read_iv = riv;
        self.read_seq = 0;
        self.encrypted_read = true;
        let (wk, wiv) = traffic_keys(&client_hs, suite);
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
                    // EncryptedExtensions: capture ALPN.
                    self.alpn = parse_alpn_extension(&body);
                }
                11 => {
                    if psk_accepted {
                        return Err(TlsError::Protocol("Certificate in PSK handshake"));
                    }
                    cert_chain = parse_certificate_message(&body)?;
                    if let Some(first) = cert_chain.first() {
                        let leaf = parse_certificate(first).ok_or(TlsError::Protocol("bad leaf cert"))?;
                        leaf_key = Some(leaf.public_key.clone());
                    }
                }
                15 => {
                    if psk_accepted {
                        return Err(TlsError::Protocol("CertificateVerify in PSK handshake"));
                    }
                    let key = leaf_key
                        .as_ref()
                        .ok_or(TlsError::Protocol("CertificateVerify before Certificate"))?;
                    let signed = certificate_verify_input(&transcript, hash);
                    verify_certificate_verify(key, &signed, &body)?;
                    verified = true;
                }
                20 => {
                    // Finished: verify, then stop.
                    let fk = hkdf_expand_label_g(hash, &server_hs, "finished", &[], hlen);
                    let expected = hmac_g(hash, &fk, &hash.digest(&transcript));
                    if body.len() != hlen || body.as_slice() != expected.as_slice() {
                        return Err(TlsError::Protocol("server Finished mismatch"));
                    }
                    transcript.extend_from_slice(&raw);
                    if !psk_accepted && !verified {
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

        if !psk_accepted {
            if cert_chain.is_empty() {
                return Err(TlsError::Protocol("no certificate presented"));
            }
            verify_certificate_chain(
                &cert_chain,
                &config.roots,
                &config.server_name,
                config.now_unix,
            )
            .map_err(TlsError::Certificate)?;
        }

        // Client Finished.
        let cfk = hkdf_expand_label_g(hash, &client_hs, "finished", &[], hlen);
        let verify_data = hmac_g(hash, &cfk, &hash.digest(&transcript));
        let mut finished_body = vec![20u8];
        finished_body.extend_from_slice(&(hlen as u32).to_be_bytes()[1..]);
        finished_body.extend_from_slice(&verify_data);
        // Application secrets use the transcript-hash through the
        // server Finished (RFC 8446 section 7.3), so this hash is
        // taken before our own Finished is appended.
        let app_transcript_hash = hash.digest(&transcript);
        self.send_record(CT_HANDSHAKE, &finished_body, true)?;
        transcript.extend_from_slice(&finished_body);

        // Application traffic secrets.
        let derived2 = hkdf_expand_label_g(hash, &handshake_secret, "derived", &empty_hash, hlen);
        let master_secret = hkdf_extract_g(hash, &derived2, &zero_salt);
        let server_app =
            hkdf_expand_label_g(hash, &master_secret, "s ap traffic", &app_transcript_hash, hlen);
        let client_app =
            hkdf_expand_label_g(hash, &master_secret, "c ap traffic", &app_transcript_hash, hlen);
        let (rk, riv) = traffic_keys(&server_app, suite);
        self.read_key = rk;
        self.read_iv = riv;
        self.read_seq = 0;
        let (wk, wiv) = traffic_keys(&client_app, suite);
        self.write_key = wk;
        self.write_iv = wiv;
        self.write_seq = 0;

        // Resumption master secret (RFC 8446 section 7.1): PSKs
        // for future NewSessionTicket messages derive from it.
        // The transcript here runs through our Finished.
        self.resumption_secret = hkdf_expand_label_g(
            hash,
            &master_secret,
            "res master",
            &hash.digest(&transcript),
            hlen,
        );
        self.session_hash = hash;
        // Process any post-handshake messages already buffered
        // (a ticket sent right after the server Finished); later
        // ones are handled in fill_application.
        self.process_post_handshake();
        Ok(())
    }

    /// Reads ServerHello (handling one HelloRetryRequest). On
    /// success, appends the ServerHello to the transcript and
    /// returns the server's X25519 public key.
    fn read_server_hello(
        &mut self,
        config: &TlsConfig,
        transcript: &mut Vec<u8>,
        client_hello: &[u8],
        offer: &Option<PskOffer>,
        params: &ChParams,
    ) -> Result<([u8; 32], Suite, Option<u16>), TlsError> {
        for attempt in 0..2 {
            let (msg_type, body, raw) = self.next_hs_message()?;
            if msg_type != 2 {
                return Err(TlsError::Protocol("expected ServerHello"));
            }
            let (server_random, server_pub, suite, selected) = parse_server_hello(&body)?;
            let hrr_random = sha256(b"HelloRetryRequest");
            if server_random.as_slice() == hrr_random.as_slice() {
                if attempt > 0 {
                    return Err(TlsError::Protocol("repeated HelloRetryRequest"));
                }
                // RFC 8446 section 4.4.1: the transcript restarts
                // with the `message_hash` synthetic message
                // (type 254 || length || Hash(ClientHello1))
                // followed by the HelloRetryRequest itself.
                // The hash is the negotiated suite hash; with a
                // PSK offer that is the PSK hash.
                let mh_hash = match offer {
                    Some(off) => off.hash,
                    None => suite.hash(),
                };
                let mut prefix: Vec<u8> = vec![254u8, 0, 0, 0];
                let mh_len = mh_hash.output_len();
                prefix[1..4].copy_from_slice(&(mh_len as u32).to_be_bytes()[1..]);
                prefix.extend_from_slice(&mh_hash.digest(client_hello));
                prefix.extend_from_slice(&raw);
                match offer {
                    Some(off) => {
                        // The retried ClientHello carries a fresh
                        // binder over message_hash || HelloRetryRequest
                        // || Truncate(ClientHello2) (section 4.2.11.2).
                        let offer2 = PskOffer {
                            identity: off.identity.clone(),
                            obfuscated_age: off.obfuscated_age,
                            hash: off.hash,
                            early_secret: off.early_secret.clone(),
                            binder_prefix: prefix.clone(),
                        };
                        let ch2 = build_client_hello(
                            config,
                            params.random,
                            params.session_id,
                            params.public,
                            Some(&offer2),
                        );
                        *transcript = prefix;
                        self.send_record(CT_HANDSHAKE, &ch2, false)?;
                        transcript.extend_from_slice(&ch2);
                    }
                    None => {
                        *transcript = prefix;
                        self.send_record(CT_HANDSHAKE, client_hello, false)?;
                        transcript.extend_from_slice(client_hello);
                    }
                }
                continue;
            }
            transcript.extend_from_slice(&raw);
            let server_pub =
                server_pub.ok_or(TlsError::Protocol("missing server key_share"))?;
            return Ok((server_pub, suite, selected));
        }
        Err(TlsError::Protocol("unreachable"))
    }

    /// Sends one record. When `encrypt` is true, the payload is
    /// encrypted with the current write keys as inner content type
    /// `record_type` and framed as an application_data record.
    fn send_record(
        &mut self,
        record_type: u8,
        payload: &[u8],
        encrypt: bool,
    ) -> Result<(), TlsError> {
        let mut offset = 0;
        while offset < payload.len() || (offset == 0 && payload.is_empty()) {
            let end = (offset + MAX_APP_CHUNK).min(payload.len());
            let chunk = &payload[offset..end];
            match encrypt {
                false => {
                    let mut header = [0u8; 5];
                    header[0] = record_type;
                    header[1] = 0x03;
                    header[2] = 0x03;
                    header[3..5].copy_from_slice(&(chunk.len() as u16).to_be_bytes());
                    self.inner.write_all(&header)?;
                    self.inner.write_all(chunk)?;
                }
                true => {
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
                    let nonce = nonce_for(&self.write_iv, seq);
                    let ciphertext = match self.suite {
                        Suite::ChaCha => {
                            let k32: [u8; 32] = <[u8; 32]>::try_from(&self.write_key[..])
                                .map_err(|_| TlsError::Protocol("key length mismatch"))?;
                            chacha20_poly1305_encrypt(&k32, &nonce, &header, &inner_plain)
                        }
                        _ => aes_gcm_encrypt(&self.write_key, &nonce, &header, &inner_plain),
                    };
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
        suite: Suite,
        key: &[u8],
        iv: &Iv12,
        seq: u64,
        header: &[u8; 5],
        body: &[u8],
    ) -> Option<(Vec<u8>, u8)> {
        let nonce = nonce_for(iv, seq);
        let plain = match suite {
            Suite::ChaCha => {
                let k32: [u8; 32] = key.try_into().ok()?;
                chacha20_poly1305_decrypt(&k32, &nonce, header, body)?
            }
            _ => aes_gcm_decrypt(key, &nonce, header, body)?,
        };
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
        Self::try_decrypt(self.suite, &self.read_key, &self.read_iv, seq, header, body)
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
        let (plain, inner_type) = self.decrypt_record(&header, &body)?;
        match inner_type {
            CT_APPLICATION => self.plain_buf.extend_from_slice(&plain),
            CT_HANDSHAKE => {
                // Post-handshake messages (NewSessionTicket,
                // KeyUpdate) stay out of the application stream;
                // tickets are captured for resumption.
                self.hs_buf.extend_from_slice(&plain);
                self.process_post_handshake();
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

    /// Consumes any complete post-handshake messages buffered in
    /// `hs_buf`. NewSessionTicket messages are turned into cached
    /// resumption sessions; other types (e.g. KeyUpdate) are
    /// dropped. Partial messages stay buffered.
    fn process_post_handshake(&mut self) {
        loop {
            if self.hs_buf.len() < 4 {
                return;
            }
            let len = ((self.hs_buf[1] as usize) << 16)
                | ((self.hs_buf[2] as usize) << 8)
                | self.hs_buf[3] as usize;
            if self.hs_buf.len() < 4 + len {
                return;
            }
            let msg_type = self.hs_buf[0];
            let body: Vec<u8> = self.hs_buf[4..4 + len].to_vec();
            self.hs_buf.drain(..4 + len);
            if msg_type == 4 {
                self.handle_new_session_ticket(&body);
            }
        }
    }

    fn handle_new_session_ticket(&mut self, body: &[u8]) {
        let cache = match &self.sessions {
            Some(c) => c.clone(),
            None => return,
        };
        if self.resumption_secret.is_empty() {
            return;
        }
        let parsed = match parse_new_session_ticket(body) {
            Some(p) => p,
            None => return,
        };
        if parsed.lifetime_secs == 0 {
            return;
        }
        let psk = derive_ticket_psk(self.session_hash, &self.resumption_secret, &parsed.nonce);
        cache.store(StoredSession {
            server_name: self.session_name.clone(),
            psk,
            ticket: parsed.ticket,
            ticket_age_add: parsed.age_add,
            issued_unix: self.session_issued_at,
            lifetime_secs: parsed.lifetime_secs,
            hash: self.session_hash,
        });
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
        self.send_record(CT_APPLICATION, data, true)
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
    offer: Option<&PskOffer>,
) -> Vec<u8> {
    let mut body: Vec<u8> = Vec::new();
    body.extend_from_slice(&[0x03, 0x03]); // legacy_version
    body.extend_from_slice(random);
    body.push(32);
    body.extend_from_slice(session_id);
    // Cipher suites. With a PSK offer, restrict to suites whose
    // hash matches the PSK: the server must select such a suite
    // to accept the PSK, and offering others only invites it to
    // pick an incompatible one and silently decline resumption.
    let suites: &[u8] = match offer {
        Some(off) if off.hash == SuiteHash::Sha384 => &[0x00, 0x02, 0x13, 0x02],
        Some(_) => &[0x00, 0x04, 0x13, 0x01, 0x13, 0x03],
        None => &[0x00, 0x06, 0x13, 0x02, 0x13, 0x01, 0x13, 0x03],
    };
    body.extend_from_slice(suites); // suites len + selection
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
    // alpn: h2 first, then http/1.1
    let mut alpn: Vec<u8> = Vec::new();
    alpn.push(2);
    alpn.extend_from_slice(b"h2");
    alpn.push(8);
    alpn.extend_from_slice(b"http/1.1");
    let mut alpn_list: Vec<u8> = Vec::new();
    alpn_list.extend_from_slice(&(alpn.len() as u16).to_be_bytes());
    alpn_list.extend_from_slice(&alpn);
    ext(&mut exts, 16, &alpn_list);
    // pre_shared_key (must be the last extension). The binder is
    // spliced in after the message is assembled, since it covers
    // the truncated ClientHello (RFC 8446 section 4.2.11.2).
    if let Some(off) = offer {
        let binder_len = off.hash.output_len();
        let mut identities: Vec<u8> = Vec::new();
        identities.extend_from_slice(&(off.identity.len() as u16).to_be_bytes());
        identities.extend_from_slice(&off.identity);
        identities.extend_from_slice(&off.obfuscated_age.to_be_bytes());
        let mut psk_data: Vec<u8> = Vec::new();
        psk_data.extend_from_slice(&(identities.len() as u16).to_be_bytes());
        psk_data.extend_from_slice(&identities);
        let binders_len = 2 + 1 + binder_len;
        psk_data.extend_from_slice(&(binders_len as u16).to_be_bytes());
        psk_data.push(binder_len as u8);
        psk_data.extend_from_slice(&vec![0u8; binder_len]); // binder placeholder
        ext(&mut exts, 41, &psk_data);
    }

    body.extend_from_slice(&(exts.len() as u16).to_be_bytes());
    body.extend_from_slice(&exts);

    let mut msg: Vec<u8> = Vec::with_capacity(body.len() + 4);
    msg.push(1); // client_hello
    msg.extend_from_slice(&[0, 0, 0]);
    msg[1..4].copy_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
    msg.extend_from_slice(&body);

    // Replace the placeholder binder with the real one: HMAC
    // over the transcript hash of everything up to (but not
    // including) the binders list, prefixed after a
    // HelloRetryRequest (RFC 8446 section 4.2.11.2).
    if let Some(off) = offer {
        let hlen = off.hash.output_len();
        let binders_field_len = 2 + 1 + hlen;
        let truncated_end = msg.len() - binders_field_len;
        let mut partial: Vec<u8> = Vec::with_capacity(off.binder_prefix.len() + truncated_end);
        partial.extend_from_slice(&off.binder_prefix);
        partial.extend_from_slice(&msg[..truncated_end]);
        let binder = psk_binder(off.hash, &off.early_secret, &partial);
        let start = msg.len() - hlen;
        msg[start..].copy_from_slice(&binder);
    }
    msg
}

fn parse_server_hello(
    body: &[u8],
) -> Result<([u8; 32], Option<[u8; 32]>, Suite, Option<u16>), TlsError> {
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
    let suite_bytes = take(&mut pos, 2)?;
    let suite = match Suite::from_id([suite_bytes[0], suite_bytes[1]]) {
        Some(s) => s,
        None => return Err(TlsError::Protocol("unsupported cipher suite")),
    };
    let _compression = take(&mut pos, 1)?;
    let mut server_pub: Option<[u8; 32]> = None;
    let mut selected_identity: Option<u16> = None;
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
                41 => {
                    // pre_shared_key: selected_identity (uint16)
                    if data.len() >= 2 {
                        selected_identity =
                            Some(u16::from_be_bytes([data[0], data[1]]));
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
    Ok((random, server_pub, suite, selected_identity))
}

/// Extracts the negotiated protocol from an
/// EncryptedExtensions body (first ALPN entry).
fn parse_alpn_extension(body: &[u8]) -> Option<String> {
    if body.len() < 2 {
        return None;
    }
    let total = u16::from_be_bytes([body[0], body[1]]) as usize;
    let end = (2 + total).min(body.len());
    let mut pos = 2usize;
    while pos + 4 <= end {
        let etype = u16::from_be_bytes([body[pos], body[pos + 1]]);
        let elen = u16::from_be_bytes([body[pos + 2], body[pos + 3]]) as usize;
        pos += 4;
        if pos + elen > end {
            return None;
        }
        if etype == 16 && elen >= 1 {
            return parse_alpn_data(&body[pos..pos + elen]);
        }
        pos += elen;
    }
    None
}

/// Parses the selected protocol name from an ALPN extension
/// value. The canonical form is a ProtocolNameList
/// ([len][name]...); some stacks additionally frame it with a
/// leading zero byte and/or a u16 list length, so a few
/// starting offsets are tried and the name must be printable
/// ASCII consuming the rest of the value exactly.
fn parse_alpn_data(data: &[u8]) -> Option<String> {
    for off in 0..data.len().min(4) {
        let plen = data[off] as usize;
        if plen == 0 || off + 1 + plen != data.len() {
            continue;
        }
        let name = &data[off + 1..off + 1 + plen];
        if name.iter().all(|b| (32..127).contains(b)) {
            return String::from_utf8(name.to_vec()).ok();
        }
    }
    None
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

fn certificate_verify_input(transcript: &[u8], hash: SuiteHash) -> Vec<u8> {
    let digest = hash.digest(transcript);
    let mut input: Vec<u8> = Vec::with_capacity(64 + 34 + digest.len());
    input.resize(64, 0x20);
    input.extend_from_slice(b"TLS 1.3, server CertificateVerify");
    input.push(0x00);
    input.extend_from_slice(&digest);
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
            read_key: key.to_vec(),
            read_iv: iv,
            read_seq: 0,
            suite: Suite::ChaCha,

            write_key: Vec::new(),
            write_iv: [0; 12],
            write_seq: 0,
            encrypted_read: true,
            hs_buf: Vec::new(),
            plain_buf: Vec::new(),
            plain_pos: 0,
            saw_close_notify: false,
            sessions: None,
            session_name: String::new(),
            session_issued_at: 0,
            resumption_secret: Vec::new(),
            session_hash: SuiteHash::Sha256,
            psk_resumed: false,
            alpn: None,
        };
        let (ctype, rheader, body) = tls.read_raw_record().unwrap();
        assert_eq!(ctype, CT_APPLICATION);
        let (plain, inner_type) = tls.decrypt_record(&rheader, &body).unwrap();
        assert_eq!(plain, b"hello tls".to_vec());
        assert_eq!(inner_type, CT_APPLICATION);
    }

    #[test]
    fn alpn_extension_parse() {
        // EE body: extensions len + [other ext][alpn ext "h2"]
        let mut body = vec![0u8, 13];
        body.extend_from_slice(&[0, 43, 0, 2, 0x03, 0x04]); // supported_versions-ish filler
        body.extend_from_slice(&[0, 16, 0, 3, 2, b'h', b'2']);
        assert_eq!(parse_alpn_extension(&body).as_deref(), Some("h2"));
        // Observed framing: empty type-0 extension first, then
        // ALPN data 00 03 02 'h' '2'.
        let mut body3 = vec![0u8, 13];
        body3.extend_from_slice(&[0, 0, 0, 0]);
        body3.extend_from_slice(&[0, 16, 0, 5, 0, 3, 2, b'h', b'2']);
        assert_eq!(parse_alpn_extension(&body3).as_deref(), Some("h2"));
        // No ALPN ext.
        let mut body2 = vec![0u8, 6];
        body2.extend_from_slice(&[0, 43, 0, 2, 0x03, 0x04]);
        assert_eq!(parse_alpn_extension(&body2), None);
    }

    #[test]
    fn client_hello_shape() {
        let config = TlsConfig {
            roots: vec![],
            server_name: "example.com".to_string(),
            now_unix: 0,
            sessions: None,
        };
        let ch = build_client_hello(&config, &[1u8; 32], &[2u8; 32], &[9u8; 32], None);
        assert_eq!(ch[0], 1);
        let declared = ((ch[1] as usize) << 16) | ((ch[2] as usize) << 8) | ch[3] as usize;
        assert_eq!(declared, ch.len() - 4);
        assert_eq!(&ch[4..6], &[0x03u8, 0x03u8][..]);
    }


    #[test]
    fn cv_schemes_verify() {
        let transcript = b"fake-transcript-for-cv-test".repeat(3);
        let signed = certificate_verify_input(&transcript, SuiteHash::Sha256);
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
        let derived = crate::crypto::hkdf_expand_label(&hs_secret, "derived", &empty_hash, 32);
        let mut derived_arr = [0u8; 32];
        derived_arr.copy_from_slice(&derived);
        let master = crate::crypto::hkdf_extract(&derived_arr, &[0u8; 32]);
        assert_eq!(hex(&master), "989a6f0a3c6e6db3b29e67881575f5df56b98926406b33ee24f729c6024768df", "master");
        let final_hash = sha256(&transcript);
        let server_app = crate::crypto::hkdf_expand_label(&master, "s ap traffic", &final_hash, 32);
        assert_eq!(hex(&server_app), "c1f169060db653524e4d8f968eeaf266160576c506c55660cd6b14ced46fbdfa", "server_app");
        let client_app = crate::crypto::hkdf_expand_label(&master, "c ap traffic", &final_hash, 32);
        assert_eq!(hex(&client_app), "37cf9d71b9feddc10b45e2a7fd17512ac9e0017819b2c095ab96aece4a84e328", "client_app");
    }


    #[test]
    fn psk_binder_vectors() {
        // Expected values were computed independently from the
        // RFC 8446 section 7.1 / 4.2.11.2 formulas.
        let mut partial = unhex("010000420303");
        partial.extend_from_slice(&vec![0xabu8; 32]);
        partial.extend_from_slice(&unhex("002100022a030002002d000203040033002600200024"));
        partial.extend_from_slice(&vec![0xcdu8; 32]);

        let psk256 = unhex("00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff");
        let early256 = hkdf_extract_g(SuiteHash::Sha256, &[0u8; 32], &psk256);
        assert_eq!(
            hex(&early256),
            "758a58e5c64d6b286b19065b18eae76936949f51d1c21f09e943403e6ea10d8a"
        );
        let binder256 = psk_binder(SuiteHash::Sha256, &early256, &partial);
        assert_eq!(
            hex(&binder256),
            "3454623322f8a76ef828e11e1fa8ebeed5254da31527d6d00f1490826e98d48b"
        );

        let psk384 = unhex(
            "ffeeddccbbaa99887766554433221100ffeeddccbbaa99887766554433221100ffeeddccbbaa99887766554433221100",
        );
        let early384 = hkdf_extract_g(SuiteHash::Sha384, &vec![0u8; 48], &psk384);
        assert_eq!(
            hex(&early384),
            "05c1fa1116624d44a68c398283ab4fec27ba1b4b409dd0651618d9c447b077e1b12f01c7f2e7437793a0ec56eb73e400"
        );
        let binder384 = psk_binder(SuiteHash::Sha384, &early384, &partial);
        assert_eq!(
            hex(&binder384),
            "f765dc8a44aeea9d977e4490a466d520063e22aec5ba3f31b764bbf8262ca6cb2fa75934aac0a22f400c475e63b85e19"
        );
    }

    #[test]
    fn ticket_psk_vectors() {
        let psk256 = derive_ticket_psk(SuiteHash::Sha256, &vec![0x10u8; 32], &[1, 2, 3, 4]);
        assert_eq!(
            hex(&psk256),
            "6312891a9fddc6f9b8cc087269d805396eec6a234a1ae80b73685e667a45e407"
        );
        let psk384 = derive_ticket_psk(SuiteHash::Sha384, &vec![0x20u8; 48], &[5, 6, 7, 8]);
        assert_eq!(
            hex(&psk384),
            "3694ba6d7bb9278f64720f24dc71703303e41740bf5949e13626bd7657ba90f0ce0d5aaae77ee506a6567d24bc28e8f4"
        );
    }

    #[test]
    fn client_hello_psk_shape() {
        let config = TlsConfig {
            roots: vec![],
            server_name: "example.com".to_string(),
            now_unix: 0,
            sessions: None,
        };
        let psk = vec![0xaau8; 32];
        let early = hkdf_extract_g(SuiteHash::Sha256, &[0u8; 32], &psk);
        let offer = PskOffer {
            identity: b"test-ticket".to_vec(),
            obfuscated_age: 0x1234_5678,
            hash: SuiteHash::Sha256,
            early_secret: early.clone(),
            binder_prefix: Vec::new(),
        };
        let ch = build_client_hello(&config, &[1u8; 32], &[2u8; 32], &[9u8; 32], Some(&offer));
        // Walk the extension block: pre_shared_key (41) must be
        // last, and its binder must validate over the truncated
        // ClientHello.
        let body = &ch[4..];
        let mut pos = 2 + 32 + 1 + 32;
        let cs_len = u16::from_be_bytes([body[pos], body[pos + 1]]) as usize;
        pos += 2 + cs_len + 1 + 1;
        let ext_total = u16::from_be_bytes([body[pos], body[pos + 1]]) as usize;
        pos += 2;
        let ext_end = pos + ext_total;
        let mut last_type = 0u16;
        let mut psk_data: &[u8] = &[];
        while pos + 4 <= ext_end {
            let etype = u16::from_be_bytes([body[pos], body[pos + 1]]);
            let elen = u16::from_be_bytes([body[pos + 2], body[pos + 3]]) as usize;
            pos += 4;
            if etype == 41 {
                psk_data = &body[pos..pos + elen];
            }
            last_type = etype;
            pos += elen;
        }
        assert_eq!(last_type, 41, "pre_shared_key must be the last extension");
        assert!(!psk_data.is_empty());
        // identities vector: [total_len][identity_len][identity][age]
        let id_len = u16::from_be_bytes([psk_data[2], psk_data[3]]) as usize;
        assert_eq!(&psk_data[4..4 + id_len], b"test-ticket".as_slice());
        let age_pos = 4 + id_len;
        assert_eq!(
            u32::from_be_bytes([
                psk_data[age_pos],
                psk_data[age_pos + 1],
                psk_data[age_pos + 2],
                psk_data[age_pos + 3]
            ]),
            0x1234_5678
        );
        let binder_field_len = 2 + 1 + 32;
        let expected = psk_binder(SuiteHash::Sha256, &early, &ch[..ch.len() - binder_field_len]);
        assert_eq!(&ch[ch.len() - 32..], expected.as_slice());
    }

    #[test]
    fn new_session_ticket_parse() {
        let mut body = Vec::new();
        body.extend_from_slice(&3600u32.to_be_bytes());
        body.extend_from_slice(&0xdead_beefu32.to_be_bytes());
        body.push(4);
        body.extend_from_slice(&[1, 2, 3, 4]);
        body.extend_from_slice(&11u16.to_be_bytes());
        body.extend_from_slice(&b"ticket-bytes"[..11]);
        body.extend_from_slice(&[0, 0]); // no extensions
        let parsed = parse_new_session_ticket(&body).expect("ticket parses");
        assert_eq!(parsed.lifetime_secs, 3600);
        assert_eq!(parsed.age_add, 0xdead_beef);
        assert_eq!(parsed.nonce, vec![1, 2, 3, 4]);
        assert_eq!(parsed.ticket, b"ticket-bytes"[..11].to_vec());
        assert!(parse_new_session_ticket(&body[..5]).is_none());
        let mut truncated = body.clone();
        truncated.truncate(body.len() - 3);
        assert!(parse_new_session_ticket(&truncated).is_none());
    }

    #[test]
    fn session_cache_expiry() {
        let cache = SessionCache::new();
        let mk = |issued: i64, lifetime: u32| StoredSession {
            server_name: "example.com".to_string(),
            psk: vec![7u8; 32],
            ticket: vec![9u8; 8],
            ticket_age_add: 5,
            issued_unix: issued,
            lifetime_secs: lifetime,
            hash: SuiteHash::Sha256,
        };
        cache.store(mk(1000, 60));
        assert!(cache.lookup("example.com", 1030).is_some());
        assert!(cache.lookup("other.example", 1030).is_none());
        assert!(cache.lookup("example.com", 2000).is_none());
        cache.store(mk(1000, 0));
        assert!(cache.lookup("example.com", 1000).is_none());
    }


    // ----- Mock TLS 1.3 server for the resumption round-trip -----
    // Implements the server side of RFC 8446 directly on the
    // crate primitives: validates PSK binders, runs the
    // abbreviated handshake, issues a NewSessionTicket, then
    // accepts a second connection resuming with the ticket PSK.

    fn srv_read_record(stream: &mut TcpStream) -> (u8, [u8; 5], Vec<u8>) {
        let mut h = [0u8; 5];
        stream.read_exact(&mut h).unwrap();
        let len = u16::from_be_bytes([h[3], h[4]]) as usize;
        let mut b = vec![0u8; len];
        stream.read_exact(&mut b).unwrap();
        (h[0], h, b)
    }

    fn srv_write_plain_record(stream: &mut TcpStream, rtype: u8, payload: &[u8]) {
        let mut h = [0u8; 5];
        h[0] = rtype;
        h[1] = 3;
        h[2] = 3;
        h[3..5].copy_from_slice(&(payload.len() as u16).to_be_bytes());
        stream.write_all(&h).unwrap();
        stream.write_all(payload).unwrap();
        stream.flush().unwrap();
    }

    fn srv_write_encrypted(
        stream: &mut TcpStream,
        key: &[u8],
        iv: &Iv12,
        seq: u64,
        inner_type: u8,
        payload: &[u8],
    ) {
        let mut h = [0u8; 5];
        h[0] = 23;
        h[1] = 3;
        h[2] = 3;
        h[3..5].copy_from_slice(&((payload.len() + 1 + 16) as u16).to_be_bytes());
        let nonce = nonce_for(iv, seq);
        let mut plain = payload.to_vec();
        plain.push(inner_type);
        let ct = aes_gcm_encrypt(key, &nonce, &h, &plain);
        stream.write_all(&h).unwrap();
        stream.write_all(&ct).unwrap();
        stream.flush().unwrap();
    }

    fn srv_read_handshake_msg(stream: &mut TcpStream) -> Vec<u8> {
        let mut buf: Vec<u8> = Vec::new();
        loop {
            if buf.len() >= 4 {
                let len =
                    ((buf[1] as usize) << 16) | ((buf[2] as usize) << 8) | buf[3] as usize;
                if buf.len() >= 4 + len {
                    return buf[..4 + len].to_vec();
                }
            }
            let (ctype, _, body) = srv_read_record(stream);
            if ctype == 20 {
                continue; // compatibility CCS
            }
            assert_eq!(ctype, 22);
            buf.extend_from_slice(&body);
        }
    }

    struct MockCh {
        session_id: Vec<u8>,
        client_pub: [u8; 32],
        identity: Vec<u8>,
        binder: Vec<u8>,
        partial: Vec<u8>,
    }

    fn mock_parse_ch(raw: &[u8]) -> MockCh {
        assert_eq!(raw[0], 1);
        let body = &raw[4..];
        let mut pos = 2 + 32;
        let sid_len = body[pos] as usize;
        pos += 1;
        let session_id = body[pos..pos + sid_len].to_vec();
        pos += sid_len;
        let cs_len = u16::from_be_bytes([body[pos], body[pos + 1]]) as usize;
        pos += 2 + cs_len;
        let comp_len = body[pos] as usize;
        pos += 1 + comp_len;
        let ext_len = u16::from_be_bytes([body[pos], body[pos + 1]]) as usize;
        pos += 2;
        let ext_end = pos + ext_len;
        let mut client_pub = [0u8; 32];
        let mut identity = Vec::new();
        let mut binder = Vec::new();
        let mut partial_end_body: Option<usize> = None;
        while pos + 4 <= ext_end {
            let etype = u16::from_be_bytes([body[pos], body[pos + 1]]);
            let elen = u16::from_be_bytes([body[pos + 2], body[pos + 3]]) as usize;
            let data_start = pos + 4;
            let data = &body[data_start..data_start + elen];
            match etype {
                51 => {
                    // [list len][group][key len][key]
                    client_pub.copy_from_slice(&data[6..38]);
                }
                41 => {
                    let ids_total = u16::from_be_bytes([data[0], data[1]]) as usize;
                    let id_len = u16::from_be_bytes([data[2], data[3]]) as usize;
                    identity = data[4..4 + id_len].to_vec();
                    let binders_at = 2 + ids_total;
                    let entry_len = data[binders_at + 2] as usize;
                    binder = data[binders_at + 3..binders_at + 3 + entry_len].to_vec();
                    partial_end_body = Some(data_start + binders_at);
                }
                _ => {}
            }
            pos = data_start + elen;
        }
        MockCh {
            session_id,
            client_pub,
            identity,
            binder,
            partial: raw[..4 + partial_end_body.expect("pre_shared_key ext")].to_vec(),
        }
    }

    /// One abbreviated PSK handshake against the mock server.
    /// `issue_ticket` optionally sends a NewSessionTicket after
    /// the client Finished. Returns the resumption master secret.
    fn mock_server_conn(
        stream: &mut TcpStream,
        expected_psk: &[u8],
        expected_identity: &[u8],
        issue_ticket: Option<(&[u8], &[u8; 4], u32)>,
        app_reply: &[u8],
    ) -> Vec<u8> {
        let hash = SuiteHash::Sha256;
        let hlen = 32usize;
        let suite = Suite::Aes128Gcm;
        let ch_raw = srv_read_handshake_msg(stream);
        let ch = mock_parse_ch(&ch_raw);
        assert_eq!(
            ch.identity.as_slice(),
            expected_identity,
            "PSK identity mismatch"
        );
        // Validate the binder, computed here from the RFC
        // formulas (not via the client's helper).
        let early = hkdf_extract_g(hash, &vec![0u8; hlen], expected_psk);
        let binder_key =
            hkdf_expand_label_g(hash, &early, "res binder", &hash.digest(b""), hlen);
        let bk = hkdf_expand_label_g(hash, &binder_key, "finished", &[], hlen);
        let expect_binder = hmac_g(hash, &bk, &hash.digest(&ch.partial));
        assert_eq!(expect_binder, ch.binder, "PSK binder mismatch");

        // ServerHello with selected_identity 0.
        let mut srv_priv = [0u8; 32];
        fill_random(&mut srv_priv);
        let srv_pub = x25519_base(&srv_priv);
        let mut srv_random = [0u8; 32];
        fill_random(&mut srv_random);
        let mut sh_body: Vec<u8> = Vec::new();
        sh_body.extend_from_slice(&[0x03, 0x03]);
        sh_body.extend_from_slice(&srv_random);
        sh_body.push(ch.session_id.len() as u8);
        sh_body.extend_from_slice(&ch.session_id);
        sh_body.extend_from_slice(&[0x13, 0x01, 0x00]);
        let mut exts: Vec<u8> = Vec::new();
        exts.extend_from_slice(&43u16.to_be_bytes());
        exts.extend_from_slice(&2u16.to_be_bytes());
        exts.extend_from_slice(&[0x03, 0x04]);
        exts.extend_from_slice(&51u16.to_be_bytes());
        exts.extend_from_slice(&36u16.to_be_bytes());
        exts.extend_from_slice(&0x001du16.to_be_bytes());
        exts.extend_from_slice(&32u16.to_be_bytes());
        exts.extend_from_slice(&srv_pub);
        exts.extend_from_slice(&41u16.to_be_bytes());
        exts.extend_from_slice(&2u16.to_be_bytes());
        exts.extend_from_slice(&0u16.to_be_bytes());
        sh_body.extend_from_slice(&(exts.len() as u16).to_be_bytes());
        sh_body.extend_from_slice(&exts);
        let mut sh_raw: Vec<u8> = vec![2, 0, 0, 0];
        sh_raw[1..4].copy_from_slice(&(sh_body.len() as u32).to_be_bytes()[1..]);
        sh_raw.extend_from_slice(&sh_body);
        srv_write_plain_record(stream, 22, &sh_raw);

        let shared = x25519(&srv_priv, &ch.client_pub);
        let empty_hash = hash.digest(b"");
        let derived = hkdf_expand_label_g(hash, &early, "derived", &empty_hash, hlen);
        let hs_secret = hkdf_extract_g(hash, &derived, &shared);
        let mut transcript: Vec<u8> = ch_raw.clone();
        transcript.extend_from_slice(&sh_raw);
        let th = hash.digest(&transcript);
        let srv_hs = hkdf_expand_label_g(hash, &hs_secret, "s hs traffic", &th, hlen);
        let cli_hs = hkdf_expand_label_g(hash, &hs_secret, "c hs traffic", &th, hlen);
        let (srk, sriv) = traffic_keys(&srv_hs, suite);
        let (crk, criv) = traffic_keys(&cli_hs, suite);

        // EncryptedExtensions + Finished in one record.
        let ee_raw: Vec<u8> = vec![8, 0, 0, 2, 0, 0];
        transcript.extend_from_slice(&ee_raw);
        let fk = hkdf_expand_label_g(hash, &srv_hs, "finished", &[], hlen);
        let verify = hmac_g(hash, &fk, &hash.digest(&transcript));
        let mut fin_raw: Vec<u8> = vec![20, 0, 0, 0];
        fin_raw[1..4].copy_from_slice(&(hlen as u32).to_be_bytes()[1..]);
        fin_raw.extend_from_slice(&verify);
        let mut flight = ee_raw.clone();
        flight.extend_from_slice(&fin_raw);
        srv_write_encrypted(stream, &srk, &sriv, 0, 22, &flight);
        transcript.extend_from_slice(&fin_raw);
        let app_th = hash.digest(&transcript);

        // Client Finished.
        let (ctype, hdr, body) = srv_read_record(stream);
        assert_eq!(ctype, 23);
        let (plain, inner) =
            TlsStream::<Cursor<Vec<u8>>>::try_decrypt(suite, &crk, &criv, 0, &hdr, &body)
                .expect("client Finished decrypt");
        assert_eq!(inner, 22);
        assert_eq!(plain[0], 20);
        let cfk = hkdf_expand_label_g(hash, &cli_hs, "finished", &[], hlen);
        let expect_cf = hmac_g(hash, &cfk, &hash.digest(&transcript));
        assert_eq!(&plain[4..4 + hlen], expect_cf.as_slice(), "client Finished mismatch");
        transcript.extend_from_slice(&plain);

        // Master secret, application secrets, resumption master.
        let derived2 = hkdf_expand_label_g(hash, &hs_secret, "derived", &empty_hash, hlen);
        let master = hkdf_extract_g(hash, &derived2, &vec![0u8; hlen]);
        let srv_app = hkdf_expand_label_g(hash, &master, "s ap traffic", &app_th, hlen);
        let res_master = hkdf_expand_label_g(
            hash,
            &master,
            "res master",
            &hash.digest(&transcript),
            hlen,
        );
        let (ark, ariv) = traffic_keys(&srv_app, suite);

        match issue_ticket {
            Some((ticket, nonce, age_add)) => {
                let mut nst_body: Vec<u8> = Vec::new();
                nst_body.extend_from_slice(&3600u32.to_be_bytes());
                nst_body.extend_from_slice(&age_add.to_be_bytes());
                nst_body.push(nonce.len() as u8);
                nst_body.extend_from_slice(nonce);
                nst_body.extend_from_slice(&(ticket.len() as u16).to_be_bytes());
                nst_body.extend_from_slice(ticket);
                nst_body.extend_from_slice(&[0, 0]);
                let mut nst: Vec<u8> = vec![4, 0, 0, 0];
                nst[1..4].copy_from_slice(&(nst_body.len() as u32).to_be_bytes()[1..]);
                nst.extend_from_slice(&nst_body);
                srv_write_encrypted(stream, &ark, &ariv, 0, 22, &nst);
                srv_write_encrypted(stream, &ark, &ariv, 1, 23, app_reply);
            }
            None => {
                srv_write_encrypted(stream, &ark, &ariv, 0, 23, app_reply);
            }
        }
        res_master
    }

    #[test]
    fn psk_resumption_mock_roundtrip() {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seed_psk: Vec<u8> = vec![0x5au8; 32];
        let seed_ticket: Vec<u8> = b"seed-ticket".to_vec();
        let mock_ticket: Vec<u8> = b"mock-ticket-0123456789abcdef".to_vec();
        let mock_nonce: [u8; 4] = [9, 8, 7, 6];
        let cache = SessionCache::new();
        cache.store(StoredSession {
            server_name: "localhost".to_string(),
            psk: seed_psk.clone(),
            ticket: seed_ticket.clone(),
            ticket_age_add: 0x0102_0304,
            issued_unix: now_unix(),
            lifetime_secs: 3600,
            hash: SuiteHash::Sha256,
        });
        let server_seed_psk = seed_psk.clone();
        let server_seed_ticket = seed_ticket.clone();
        let server_mock_ticket = mock_ticket.clone();
        let handle = std::thread::spawn(move || {
            let (mut s1, _) = listener.accept().unwrap();
            s1.set_read_timeout(Some(std::time::Duration::from_secs(10)))
                .unwrap();
            let res1 = mock_server_conn(
                &mut s1,
                &server_seed_psk,
                &server_seed_ticket,
                Some((&server_mock_ticket, &mock_nonce, 0x1122_3344)),
                b"one",
            );
            let expected2 = derive_ticket_psk(SuiteHash::Sha256, &res1, &mock_nonce);
            let (mut s2, _) = listener.accept().unwrap();
            s2.set_read_timeout(Some(std::time::Duration::from_secs(10)))
                .unwrap();
            let _res2 =
                mock_server_conn(&mut s2, &expected2, &server_mock_ticket, None, b"two");
        });
        let config = TlsConfig {
            roots: vec![],
            server_name: "localhost".to_string(),
            now_unix: now_unix(),
            sessions: Some(cache.clone()),
        };
        let mk_client = |config: &TlsConfig| {
            let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(10)))
                .unwrap();
            stream
                .set_write_timeout(Some(std::time::Duration::from_secs(10)))
                .unwrap();
            TlsStream::connect(stream, config).expect("mock handshake")
        };
        let mut c1 = mk_client(&config);
        assert!(c1.psk_resumed, "first connection should accept the seeded PSK");
        let mut one = [0u8; 3];
        c1.read_exact(&mut one).unwrap();
        assert_eq!(&one, b"one");
        // The NewSessionTicket preceded the application data, so
        // it has been captured into the shared cache by now.
        let mut c2 = mk_client(&config);
        assert!(
            c2.psk_resumed,
            "second connection should resume with the ticket PSK"
        );
        let mut two = [0u8; 3];
        c2.read_exact(&mut two).unwrap();
        assert_eq!(&two, b"two");
        handle.join().unwrap();
    }

    /// One live GET /robots.txt round-trip; works over HTTP/1.1
    /// or HTTP/2 depending on the negotiated ALPN. Returns the
    /// HTTP status code (0 when unparseable).
    fn live_roundtrip(stream: TcpStream, config: &TlsConfig) -> (u16, String) {
        let mut tls = match TlsStream::connect(stream, config) {
            Ok(s) => s,
            Err(e) => panic!("live: handshake failed: {e}"),
        };
        let info = format!("alpn={:?}", tls.negotiated_alpn());
        if tls.negotiated_alpn() == Some("h2") {
            let mut conn = crate::h2::H2Connection::new(tls).expect("live: h2 connect");
            match conn.request(
                "GET",
                "https",
                "github.com",
                "/robots.txt",
                &[("user-agent".to_string(), "KIMIA-test".to_string())],
                &[],
            ) {
                Ok((status, _, _)) => (status, info),
                Err(e) => panic!("live: h2 request failed ({info}): {e}"),
            }
        } else {
            tls.write_all(
                b"GET /robots.txt HTTP/1.1\r\nHost: github.com\r\nConnection: close\r\nUser-Agent: KIMIA-test\r\n\r\n",
            )
            .unwrap_or_else(|e| panic!("live: write failed: {e}"));
            let mut buf = Vec::new();
            tls.read_to_end(&mut buf)
                .unwrap_or_else(|e| panic!("live: read failed: {e}"));
            let text = String::from_utf8_lossy(&buf);
            let parsed = text
                .split_whitespace()
                .nth(1)
                .and_then(|sp| sp.parse::<u16>().ok())
                .unwrap_or(0);
            (parsed, info)
        }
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
        let roots_keep = roots.clone();
        let cache = SessionCache::new();
        let config = TlsConfig {
            roots,
            server_name: "github.com".to_string(),
            now_unix: now_unix(),
            sessions: Some(cache.clone()),
        };
        let (status, info) = live_roundtrip(stream, &config);
        assert!(
            (200..300).contains(&status),
            "expected a 2xx HTTP response, got status {status} ({info})"
        );

        // If the server issued a ticket (captured while reading
        // the first response), try resuming with it. The edge may
        // legitimately decline: anycast backends do not
        // necessarily share ticket keys, so acceptance is not
        // asserted here (deterministic coverage lives in the
        // mock round-trip test). What must hold live is that
        // offering a PSK never breaks the handshake.
        if cache.lookup("github.com", now_unix()).is_some() {
            for _ in 0..3 {
                let stream2 = match TcpStream::connect("github.com:443") {
                    Ok(s) => s,
                    Err(_) => break,
                };
                stream2
                    .set_read_timeout(Some(std::time::Duration::from_secs(15)))
                    .unwrap();
                stream2
                    .set_write_timeout(Some(std::time::Duration::from_secs(15)))
                    .unwrap();
                let config2 = TlsConfig {
                    roots: roots_keep.clone(),
                    server_name: "github.com".to_string(),
                    now_unix: now_unix(),
                    sessions: Some(cache.clone()),
                };
                let (status2, info2) = live_roundtrip(stream2, &config2);
                assert!(
                    (200..300).contains(&status2),
                    "expected a 2xx HTTP response on resumption attempt, got status {status2} ({info2})"
                );
            }
        }
    }
}
