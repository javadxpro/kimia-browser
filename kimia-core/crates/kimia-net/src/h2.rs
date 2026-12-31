//! HTTP/2 client (RFC 7540) with HPACK header compression
//! (RFC 7541), implemented from scratch on `std::io`.
//!
//! Scope: sequential requests over one connection (streams
//! 1, 3, 5, ...), full HPACK decoding (indexed / incremental /
//! never-indexed literals, dynamic table, Huffman), flow-control
//! replenishment for both directions, SETTINGS/PING handling,
//! and a literal-only HPACK encoder (no dynamic-table inserts,
//! raw strings) which every HPACK decoder accepts.

use std::fmt;
use std::io::{Read, Write};

use crate::hpack_tables::{HUFFMAN_CODES, STATIC_TABLE};

/// Errors from the HTTP/2 layer.
#[derive(Debug)]
pub enum H2Error {
    Io(std::io::Error),
    Protocol(&'static str),
}

impl fmt::Display for H2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            H2Error::Io(e) => write!(f, "h2 io: {e}"),
            H2Error::Protocol(msg) => write!(f, "h2 protocol: {msg}"),
        }
    }
}

impl std::error::Error for H2Error {}

impl From<std::io::Error> for H2Error {
    fn from(e: std::io::Error) -> H2Error {
        H2Error::Io(e)
    }
}

fn proto(msg: &'static str) -> H2Error {
    H2Error::Protocol(msg)
}

type H2Result<T> = Result<T, H2Error>;

// ---------------- HPACK (RFC 7541) ----------------

const HPACK_MAX_TABLE: usize = 4096;

fn entry_size(name: &[u8], value: &[u8]) -> usize {
    name.len() + value.len() + 32
}

/// HPACK dynamic-table decoder state (RFC 7541 section 4).
pub struct HpackDecoder {
    dynamic: Vec<(Vec<u8>, Vec<u8>)>, // index 0 = newest (table index 62)
    dynamic_size: usize,
    max_size: usize,
}

impl Default for HpackDecoder {
    fn default() -> HpackDecoder {
        HpackDecoder::new()
    }
}

impl HpackDecoder {
    pub fn new() -> HpackDecoder {
        HpackDecoder {
            dynamic: Vec::new(),
            dynamic_size: 0,
            max_size: HPACK_MAX_TABLE,
        }
    }

    fn resize(&mut self, new_max: usize) -> H2Result<()> {
        if new_max > HPACK_MAX_TABLE {
            return Err(proto("dynamic table size update too large"));
        }
        self.max_size = new_max;
        self.evict_to_fit(0);
        Ok(())
    }

    fn evict_to_fit(&mut self, incoming: usize) {
        while self.dynamic_size + incoming > self.max_size {
            match self.dynamic.pop() {
                Some((n, v)) => self.dynamic_size -= entry_size(&n, &v),
                None => break,
            }
        }
    }

    fn insert(&mut self, name: Vec<u8>, value: Vec<u8>) {
        let size = entry_size(&name, &value);
        if size > self.max_size {
            self.dynamic.clear();
            self.dynamic_size = 0;
            return;
        }
        self.evict_to_fit(size);
        self.dynamic_size += size;
        self.dynamic.insert(0, (name, value));
    }

    fn entry(&self, index: usize) -> H2Result<(Vec<u8>, Vec<u8>)> {
        if index == 0 {
            return Err(proto("HPACK index 0"));
        }
        if index <= STATIC_TABLE.len() {
            let (n, v) = STATIC_TABLE[index - 1];
            return Ok((n.as_bytes().to_vec(), v.as_bytes().to_vec()));
        }
        let dyn_idx = index - STATIC_TABLE.len() - 1;
        match self.dynamic.get(dyn_idx) {
            Some((n, v)) => Ok((n.clone(), v.clone())),
            None => Err(proto("HPACK index out of range")),
        }
    }

    /// Decodes one header block fragment sequence.
    pub fn decode(&mut self, data: &[u8]) -> H2Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let mut out = Vec::new();
        let mut pos = 0usize;
        while pos < data.len() {
            let b = data[pos];
            if b & 0x80 != 0 {
                let index = hpack_decode_int(data, &mut pos, 7)
                    .ok_or_else(|| proto("truncated HPACK integer"))?
                    as usize;
                out.push(self.entry(index)?);
            } else if b & 0x40 != 0 {
                let (name, value) = self.decode_literal(data, &mut pos, 6)?;
                self.insert(name.clone(), value.clone());
                out.push((name, value));
            } else if b & 0x20 != 0 {
                let new_size = hpack_decode_int(data, &mut pos, 5)
                    .ok_or_else(|| proto("truncated HPACK integer"))? as usize;
                self.resize(new_size)?;
            } else if b & 0x10 != 0 {
                out.push(self.decode_literal(data, &mut pos, 4)?);
            } else {
                out.push(self.decode_literal(data, &mut pos, 4)?);
            }
        }
        Ok(out)
    }

    fn decode_literal(
        &self,
        data: &[u8],
        pos: &mut usize,
        prefix_bits: u8,
    ) -> H2Result<(Vec<u8>, Vec<u8>)> {
        let name_index = hpack_decode_int(data, pos, prefix_bits)
            .ok_or_else(|| proto("truncated HPACK integer"))? as usize;
        let name = if name_index == 0 {
            hpack_decode_string(data, pos).ok_or_else(|| proto("truncated HPACK string"))?
        } else {
            self.entry(name_index)?.0
        };
        let value =
            hpack_decode_string(data, pos).ok_or_else(|| proto("truncated HPACK string"))?;
        Ok((name, value))
    }
}

fn hpack_decode_int(data: &[u8], pos: &mut usize, prefix_bits: u8) -> Option<u64> {
    if *pos >= data.len() {
        return None;
    }
    let mask: u64 = (1u64 << prefix_bits) - 1;
    let mut value = (data[*pos] & mask as u8) as u64;
    *pos += 1;
    if value < mask {
        return Some(value);
    }
    let mut shift: u32 = 0;
    loop {
        if *pos >= data.len() || shift > 28 {
            return None;
        }
        let byte = data[*pos];
        *pos += 1;
        value += ((byte & 0x7f) as u64) << shift;
        shift += 7;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
}

fn hpack_decode_string(data: &[u8], pos: &mut usize) -> Option<Vec<u8>> {
    if *pos >= data.len() {
        return None;
    }
    let huffman = data[*pos] & 0x80 != 0;
    let len = hpack_decode_int(data, pos, 7)? as usize;
    if *pos + len > data.len() {
        return None;
    }
    let raw = &data[*pos..*pos + len];
    *pos += len;
    if huffman {
        huffman_decode(raw)
    } else {
        Some(raw.to_vec())
    }
}

/// Decodes an HPACK Huffman-coded string (RFC 7541 Appendix B).
fn huffman_decode(data: &[u8]) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::with_capacity(data.len());
    let mut code: u32 = 0;
    let mut len: u8 = 0;
    let total_bits = data.len() * 8;
    for i in 0..total_bits {
        let bit = (data[i / 8] >> (7 - (i % 8))) & 1;
        code = (code << 1) | bit as u32;
        len += 1;
        // Find a symbol with this (code, len). Linear scan is
        // fine at header sizes.
        let mut sym: Option<usize> = None;
        for (idx, &(c, l)) in HUFFMAN_CODES.iter().enumerate() {
            if l == len && c == code {
                sym = Some(idx);
                break;
            }
        }
        if let Some(idx) = sym {
            if idx == 256 {
                return None; // EOS must not appear in a string
            }
            out.push(idx as u8);
            code = 0;
            len = 0;
        } else if len > 30 {
            return None;
        }
    }
    // Leftover bits must be valid EOS padding: fewer than 8
    // bits, all ones (the most significant bits of EOS).
    if len > 0 {
        if len >= 8 || code != (1u32 << len) - 1 {
            return None;
        }
    }
    Some(out)
}

fn hpack_encode_int(out: &mut Vec<u8>, prefix_bits: u8, prefix_value: u8, value: u64) {
    let mask: u64 = (1u64 << prefix_bits) - 1;
    if value < mask {
        out.push(prefix_value | value as u8);
        return;
    }
    out.push(prefix_value | mask as u8);
    let mut rest = value - mask;
    while rest >= 128 {
        out.push((rest as u8 & 0x7f) | 0x80);
        rest >>= 7;
    }
    out.push(rest as u8);
}

fn hpack_encode_string(out: &mut Vec<u8>, bytes: &[u8]) {
    // H=0: raw octets (no Huffman).
    hpack_encode_int(out, 7, 0, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

/// Encodes header fields as literal-without-indexing entries
/// with raw strings — valid for any peer decoder.
pub fn hpack_encode_literal(headers: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, value) in headers {
        hpack_encode_int(&mut out, 4, 0x00, 0);
        hpack_encode_string(&mut out, name);
        hpack_encode_string(&mut out, value);
    }
    out
}

// ---------------- Frames (RFC 7540 section 6) ----------------

const FRAME_DATA: u8 = 0x0;
const FRAME_HEADERS: u8 = 0x1;
const FRAME_RST_STREAM: u8 = 0x3;
const FRAME_SETTINGS: u8 = 0x4;
const FRAME_PUSH_PROMISE: u8 = 0x5;
const FRAME_PING: u8 = 0x6;
const FRAME_GOAWAY: u8 = 0x7;
const FRAME_WINDOW_UPDATE: u8 = 0x8;
const FRAME_CONTINUATION: u8 = 0x9;

const FLAG_END_STREAM: u8 = 0x1;
const FLAG_ACK: u8 = 0x1;
const FLAG_END_HEADERS: u8 = 0x4;
const FLAG_PADDED: u8 = 0x8;
const FLAG_PRIORITY: u8 = 0x20;

const SETTINGS_ENABLE_PUSH: u16 = 0x2;
const SETTINGS_INITIAL_WINDOW_SIZE: u16 = 0x4;
const SETTINGS_MAX_FRAME_SIZE: u16 = 0x5;

const CLIENT_PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";
const DEFAULT_INITIAL_WINDOW: i64 = 65535;
const LOCAL_INITIAL_WINDOW: u32 = 1 << 20;
const MAX_BODY: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
struct Frame {
    ty: u8,
    flags: u8,
    stream_id: u32,
    payload: Vec<u8>,
}

fn write_frame<W: Write>(
    w: &mut W,
    ty: u8,
    flags: u8,
    stream_id: u32,
    payload: &[u8],
) -> H2Result<()> {
    let mut header = [0u8; 9];
    header[0] = (payload.len() >> 16) as u8;
    header[1] = (payload.len() >> 8) as u8;
    header[2] = payload.len() as u8;
    header[3] = ty;
    header[4] = flags;
    header[5] = (stream_id >> 24) as u8;
    header[6] = (stream_id >> 16) as u8;
    header[7] = (stream_id >> 8) as u8;
    header[8] = stream_id as u8;
    w.write_all(&header)?;
    w.write_all(payload)?;
    w.flush()?;
    Ok(())
}

fn read_frame<R: Read>(r: &mut R) -> H2Result<Frame> {
    let mut header = [0u8; 9];
    r.read_exact(&mut header)?;
    let len = ((header[0] as usize) << 16) | ((header[1] as usize) << 8) | header[2] as usize;
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload)?;
    let stream_id = u32::from_be_bytes([header[5] & 0x7f, header[6], header[7], header[8]]);
    Ok(Frame {
        ty: header[3],
        flags: header[4],
        stream_id,
        payload,
    })
}

/// Strips HEADERS/PUSH_PROMISE padding and priority fields,
/// returning the header-block fragment (and, for PUSH_PROMISE,
/// skipping the promised-stream identifier).
fn header_fragment(frame: &Frame, is_push: bool) -> H2Result<Vec<u8>> {
    let data = &frame.payload[..];
    let mut start = 0usize;
    let mut end = data.len();
    if frame.flags & FLAG_PADDED != 0 {
        if data.is_empty() {
            return Err(proto("empty padded frame"));
        }
        let pad = data[0] as usize;
        start = 1;
        if pad + start > end {
            return Err(proto("padding overrun"));
        }
        end -= pad;
    }
    if frame.flags & (FLAG_PRIORITY | FLAG_PADDED) != 0 && frame.ty == FRAME_HEADERS {
        if frame.flags & FLAG_PRIORITY != 0 {
            start += 5;
        }
    }
    if is_push {
        start += 4; // promised stream identifier
    }
    if start > end {
        return Err(proto("header fragment overrun"));
    }
    Ok(data[start..end].to_vec())
}

// ---------------- Connection ----------------

/// A client-side HTTP/2 connection over any `Read + Write` stream.
pub struct H2Connection<S: Read + Write> {
    stream: S,
    decoder: HpackDecoder,
    next_stream_id: u32,
    peer_initial_window: i64,
    peer_max_frame: usize,
    conn_send_window: i64,
    seen_goaway: bool,
}

impl<S: Read + Write> H2Connection<S> {
    /// Writes the client preface and initial SETTINGS.
    pub fn new(mut stream: S) -> H2Result<H2Connection<S>> {
        stream.write_all(CLIENT_PREFACE)?;
        let mut settings = Vec::new();
        settings.extend_from_slice(&SETTINGS_ENABLE_PUSH.to_be_bytes());
        settings.extend_from_slice(&0u32.to_be_bytes());
        settings.extend_from_slice(&SETTINGS_INITIAL_WINDOW_SIZE.to_be_bytes());
        settings.extend_from_slice(&LOCAL_INITIAL_WINDOW.to_be_bytes());
        write_frame(&mut stream, FRAME_SETTINGS, 0, 0, &settings)?;
        // Raise connection-level receive window to match.
        let mut upd = Vec::new();
        upd.extend_from_slice(&LOCAL_INITIAL_WINDOW.to_be_bytes());
        write_frame(&mut stream, FRAME_WINDOW_UPDATE, 0, 0, &upd)?;
        Ok(H2Connection {
            stream,
            decoder: HpackDecoder::new(),
            next_stream_id: 1,
            peer_initial_window: DEFAULT_INITIAL_WINDOW,
            peer_max_frame: 16384,
            conn_send_window: DEFAULT_INITIAL_WINDOW,
            seen_goaway: false,
        })
    }

    fn handle_settings(&mut self, frame: &Frame) -> H2Result<()> {
        if frame.flags & FLAG_ACK != 0 {
            return Ok(());
        }
        if frame.payload.len() % 6 != 0 {
            return Err(proto("SETTINGS length not multiple of 6"));
        }
        let mut new_initial: Option<i64> = None;
        let mut i = 0;
        while i + 6 <= frame.payload.len() {
            let id = u16::from_be_bytes([frame.payload[i], frame.payload[i + 1]]);
            let value =
                u32::from_be_bytes([frame.payload[i + 2], frame.payload[i + 3], frame.payload[i + 4], frame.payload[i + 5]]);
            match id {
                SETTINGS_INITIAL_WINDOW_SIZE => {
                    if value > 0x7fff_ffff {
                        return Err(proto("INITIAL_WINDOW_SIZE too large"));
                    }
                    new_initial = Some(value as i64);
                }
                SETTINGS_MAX_FRAME_SIZE => {
                    if !(16384..=(1u32 << 24) - 1).contains(&value) {
                        return Err(proto("MAX_FRAME_SIZE out of range"));
                    }
                    self.peer_max_frame = value as usize;
                }
                _ => {}
            }
            i += 6;
        }
        if let Some(v) = new_initial {
            // Adjust current stream windows by the delta; the
            // calling request() adds the delta to its own window.
            self.peer_initial_window = v;
        }
        write_frame(&mut self.stream, FRAME_SETTINGS, FLAG_ACK, 0, &[])?;
        Ok(())
    }

    /// Reads continuation frames until END_HEADERS and decodes
    /// the assembled fragment starting from `first`.
    fn read_header_block(&mut self, first: &Frame, stream_id: u32) -> H2Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let is_push = first.ty == FRAME_PUSH_PROMISE;
        let mut fragment = header_fragment(first, is_push)?;
        if first.flags & FLAG_END_HEADERS == 0 {
            loop {
                let frame = read_frame(&mut self.stream)?;
                if frame.ty != FRAME_CONTINUATION || frame.stream_id != stream_id {
                    return Err(proto("expected CONTINUATION"));
                }
                fragment.extend_from_slice(&frame.payload);
                if frame.flags & FLAG_END_HEADERS != 0 {
                    break;
                }
            }
        }
        self.decoder.decode(&fragment)
    }

    /// One request/response round-trip. `headers` excludes
    /// pseudo-headers and Host; connection-specific fields are
    /// filtered here. Returns (status, headers, body) with
    /// header names lowercased.
    pub fn request(
        &mut self,
        method: &str,
        scheme: &str,
        authority: &str,
        path: &str,
        headers: &[(String, String)],
        body: &[u8],
    ) -> H2Result<(u16, Vec<(String, String)>, Vec<u8>)> {
        if self.seen_goaway {
            return Err(proto("connection received GOAWAY"));
        }
        let stream_id = self.next_stream_id;
        self.next_stream_id += 2;

        let mut fields: Vec<(Vec<u8>, Vec<u8>)> = vec![
            (b":method".to_vec(), method.as_bytes().to_vec()),
            (b":scheme".to_vec(), scheme.as_bytes().to_vec()),
            (b":authority".to_vec(), authority.as_bytes().to_vec()),
            (b":path".to_vec(), path.as_bytes().to_vec()),
        ];
        for (name, value) in headers {
            let lower = name.to_ascii_lowercase();
            match lower.as_str() {
                "host" | "connection" | "keep-alive" | "transfer-encoding" | "upgrade"
                | "content-length" => continue,
                "te" if !value.eq_ignore_ascii_case("trailers") => continue,
                _ => {}
            }
            fields.push((lower.into_bytes(), value.as_bytes().to_vec()));
        }
        let block = hpack_encode_literal(&fields);
        let mut flags = FLAG_END_HEADERS;
        if body.is_empty() {
            flags |= FLAG_END_STREAM;
        }
        write_frame(&mut self.stream, FRAME_HEADERS, flags, stream_id, &block)?;

        let mut stream_window = self.peer_initial_window;
        let mut sent = 0usize;
        let mut status: Option<u16> = None;
        let mut resp_headers: Vec<(String, String)> = Vec::new();
        let mut resp_body: Vec<u8> = Vec::new();
        let mut saw_headers = false;

        loop {
            // Send more body while the peer's windows allow.
            while sent < body.len()
                && stream_window > 0
                && self.conn_send_window > 0
            {
                let mut n = body.len() - sent;
                n = n.min(self.peer_max_frame);
                n = n.min(stream_window.max(0) as usize);
                n = n.min(self.conn_send_window.max(0) as usize);
                if n == 0 {
                    break;
                }
                let last = sent + n == body.len();
                let dflags = if last { FLAG_END_STREAM } else { 0 };
                write_frame(
                    &mut self.stream,
                    FRAME_DATA,
                    dflags,
                    stream_id,
                    &body[sent..sent + n],
                )?;
                sent += n;
                stream_window -= n as i64;
                self.conn_send_window -= n as i64;
            }
            let frame = read_frame(&mut self.stream)?;
            match frame.ty {
                FRAME_SETTINGS => {
                    let before = self.peer_initial_window;
                    self.handle_settings(&frame)?;
                    if self.peer_initial_window != before {
                        stream_window += self.peer_initial_window - before;
                    }
                }
                FRAME_PING => {
                    if frame.flags & FLAG_ACK == 0 {
                        if frame.payload.len() != 8 {
                            return Err(proto("PING length"));
                        }
                        write_frame(&mut self.stream, FRAME_PING, FLAG_ACK, 0, &frame.payload)?;
                    }
                }
                FRAME_WINDOW_UPDATE => {
                    if frame.payload.len() != 4 {
                        return Err(proto("WINDOW_UPDATE length"));
                    }
                    let inc = u32::from_be_bytes([
                        frame.payload[0] & 0x7f,
                        frame.payload[1],
                        frame.payload[2],
                        frame.payload[3],
                    ]);
                    if inc == 0 {
                        return Err(proto("WINDOW_UPDATE increment 0"));
                    }
                    if frame.stream_id == 0 {
                        self.conn_send_window =
                            self.conn_send_window.saturating_add(inc as i64);
                    } else if frame.stream_id == stream_id {
                        stream_window = stream_window.saturating_add(inc as i64);
                    }
                }
                FRAME_HEADERS if frame.stream_id == stream_id => {
                    let decoded = self.read_header_block(&frame, stream_id)?;
                    let end_stream = frame.flags & FLAG_END_STREAM != 0;
                    if !saw_headers {
                        saw_headers = true;
                        for (n, v) in decoded {
                            let name = String::from_utf8_lossy(&n).into_owned();
                            let value = String::from_utf8_lossy(&v).into_owned();
                            if name == ":status" {
                                status = value.trim().parse::<u16>().ok();
                            } else if !name.starts_with(':') {
                                resp_headers.push((name.to_ascii_lowercase(), value));
                            }
                        }
                        if status.is_none() {
                            return Err(proto("missing :status"));
                        }
                    }
                    if end_stream {
                        break;
                    }
                }
                FRAME_DATA if frame.stream_id == stream_id => {
                    let mut start = 0usize;
                    let mut end = frame.payload.len();
                    if frame.flags & FLAG_PADDED != 0 {
                        if frame.payload.is_empty() {
                            return Err(proto("empty padded DATA"));
                        }
                        let pad = frame.payload[0] as usize;
                        start = 1;
                        if pad + start > end {
                            return Err(proto("DATA padding overrun"));
                        }
                        end -= pad;
                    }
                    let chunk = &frame.payload[start..end];
                    if resp_body.len() + chunk.len() > MAX_BODY {
                        return Err(proto("response body too large"));
                    }
                    resp_body.extend_from_slice(chunk);
                    if !chunk.is_empty() {
                        // Replenish both windows immediately.
                        let mut upd = Vec::with_capacity(4);
                        upd.extend_from_slice(&(chunk.len() as u32).to_be_bytes());
                        let _ = write_frame(&mut self.stream, FRAME_WINDOW_UPDATE, 0, stream_id, &upd);
                        let _ = write_frame(&mut self.stream, FRAME_WINDOW_UPDATE, 0, 0, &upd);
                    }
                    if frame.flags & FLAG_END_STREAM != 0 {
                        break;
                    }
                }
                FRAME_HEADERS => {
                    // Header block for an unrequested stream:
                    // decode and discard to keep HPACK in sync.
                    let sid = frame.stream_id;
                    let _ = self.read_header_block(&frame, sid);
                }
                FRAME_PUSH_PROMISE => {
                    // Decode and discard to keep HPACK state in
                    // sync (we advertised ENABLE_PUSH=0, but be
                    // liberal). Continuations are consumed inside.
                    let sid = frame.stream_id;
                    let _ = self.read_header_block(&frame, sid);
                }
                FRAME_RST_STREAM if frame.stream_id == stream_id => {
                    return Err(proto("stream reset by peer"));
                }
                FRAME_GOAWAY => {
                    self.seen_goaway = true;
                    if status.is_none() {
                        return Err(proto("GOAWAY before response"));
                    }
                }
                _ => {
                    // Unknown or other-stream frames: payload
                    // already consumed by read_frame; ignore.
                }
            }
        }

        match status {
            Some(s) => Ok((s, resp_headers, resp_body)),
            None => Err(proto("response ended without headers")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::net::{TcpListener, TcpStream};

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap())
            .collect()
    }

    fn as_pairs(v: &[(Vec<u8>, Vec<u8>)]) -> Vec<(String, String)> {
        v.iter()
            .map(|(n, val)| {
                (
                    String::from_utf8_lossy(n).into_owned(),
                    String::from_utf8_lossy(val).into_owned(),
                )
            })
            .collect()
    }

    #[test]
    fn hpack_decode_oracle_vectors() {
        // Encoded by an independent HPACK encoder (Python
        // `hpack` package defaults: Huffman strings, incremental
        // indexing); decoded here in sequence over one table.
        let mut dec = HpackDecoder::new();
        let b1 = dec
            .decode(&unhex("828785418cf1e3c2e5f23a6ba0ab90f4ff7a8a49509587316a4b015c1f"))
            .unwrap();
        assert_eq!(
            as_pairs(&b1),
            vec![
                (":method".to_string(), "GET".to_string()),
                (":scheme".to_string(), "https".to_string()),
                (":path".to_string(), "/index.html".to_string()),
                (":authority".to_string(), "www.example.com".to_string()),
                ("user-agent".to_string(), "test-agent/1.0".to_string()),
            ]
        );
        let b2 = dec
            .decode(&unhex("828744876109f541572211c0bf50879bd9abfa523b3f"))
            .unwrap();
        assert_eq!(
            as_pairs(&b2),
            vec![
                (":method".to_string(), "GET".to_string()),
                (":scheme".to_string(), "https".to_string()),
                (":path".to_string(), "/style.css".to_string()),
                (":authority".to_string(), "www.example.com".to_string()),
                ("user-agent".to_string(), "test-agent/1.0".to_string()),
                ("accept-encoding".to_string(), "gzip, br".to_string()),
            ]
        );
        let b3 = dec.decode(&unhex("885f92497ca589d34d1f6a1271d882a60b532acf7f5c82685f77891c11fda9ac699e063f778924127da9ac699e063f")).unwrap();
        assert_eq!(
            as_pairs(&b3),
            vec![
                (":status".to_string(), "200".to_string()),
                ("content-type".to_string(), "text/html; charset=utf-8".to_string()),
                ("content-length".to_string(), "42".to_string()),
                ("set-cookie".to_string(), "a=b; Path=/".to_string()),
                ("set-cookie".to_string(), "c=d; Path=/".to_string()),
            ]
        );
    }

    #[test]
    fn hpack_encode_roundtrip() {
        let fields: Vec<(Vec<u8>, Vec<u8>)> = vec![
            (b":method".to_vec(), b"GET".to_vec()),
            (b":path".to_vec(), b"/a/very/long/path?with=query&and=params".to_vec()),
            (b"x-custom".to_vec(), b"value with spaces and \xc3\xa9".to_vec()),
            (b"empty".to_vec(), Vec::new()),
        ];
        let encoded = hpack_encode_literal(&fields);
        let mut dec = HpackDecoder::new();
        let decoded = dec.decode(&encoded).unwrap();
        assert_eq!(decoded, fields);
    }

    #[test]
    fn hpack_huffman_eos_padding_rejected() {
        // A Huffman string whose bits end mid-symbol with bad
        // padding must fail: single byte 0xff decodes '?' bits
        // then leaves >7 ones... construct via raw: length 1,
        // H=1, byte 0x00 -> symbol '0' (5 bits 00000) + 3 bits
        // padding 000 which are NOT all ones -> invalid.
        let data = vec![0x81u8, 0x00u8]; // H=1 len 1, byte 0x00
        let mut pos = 0usize;
        assert!(hpack_decode_string(&data, &mut pos).is_none());
        // Valid: byte 0x07 = 00000 ('0') + padding 111.
        let data2 = vec![0x81u8, 0x07u8];
        let mut pos2 = 0usize;
        assert_eq!(hpack_decode_string(&data2, &mut pos2), Some(b"0".to_vec()));
    }

    #[test]
    fn frame_roundtrip() {
        let mut buf: Vec<u8> = Vec::new();
        write_frame(&mut buf, FRAME_HEADERS, 0x5, 1, b"payload-bytes").unwrap();
        write_frame(&mut buf, FRAME_DATA, 0x1, 3, &[]).unwrap();
        let mut cur = Cursor::new(buf);
        let f1 = read_frame(&mut cur).unwrap();
        assert_eq!(f1.ty, FRAME_HEADERS);
        assert_eq!(f1.flags, 0x5);
        assert_eq!(f1.stream_id, 1);
        assert_eq!(f1.payload, b"payload-bytes".to_vec());
        let f2 = read_frame(&mut cur).unwrap();
        assert_eq!(f2.ty, FRAME_DATA);
        assert_eq!(f2.stream_id, 3);
        assert!(f2.payload.is_empty());
    }

    #[test]
    fn h2_mock_roundtrip() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(10)))
                .unwrap();
            // Client preface.
            let mut preface = [0u8; 24];
            stream.read_exact(&mut preface).unwrap();
            assert_eq!(&preface, CLIENT_PREFACE);
            // Our SETTINGS, then read the client's frames.
            write_frame(&mut stream, FRAME_SETTINGS, 0, 0, &[]).unwrap();
            let mut decoder = HpackDecoder::new();
            let mut got_headers = false;
            let mut got_end_stream = false;
            while !got_end_stream {
                let frame = read_frame(&mut stream).unwrap();
                match frame.ty {
                    FRAME_SETTINGS => {
                        if frame.flags & FLAG_ACK == 0 {
                            write_frame(&mut stream, FRAME_SETTINGS, FLAG_ACK, 0, &[]).unwrap();
                        }
                    }
                    FRAME_WINDOW_UPDATE | FRAME_PING => {}
                    FRAME_HEADERS => {
                        let decoded = decoder.decode(&frame.payload).unwrap();
                        let pairs = as_pairs(&decoded);
                        assert!(
                            pairs.contains(&(":path".to_string(), "/hello?x=1".to_string())),
                            "unexpected path in {pairs:?}"
                        );
                        assert!(
                            pairs.contains(&(":method".to_string(), "GET".to_string())),
                            "unexpected method in {pairs:?}"
                        );
                        assert!(
                            pairs.contains(&(":authority".to_string(), "example.com".to_string())),
                            "unexpected authority in {pairs:?}"
                        );
                        assert!(
                            pairs.contains(&("x-test".to_string(), "yes".to_string())),
                            "unexpected x-test in {pairs:?}"
                        );
                        got_headers = true;
                        if frame.flags & FLAG_END_STREAM != 0 {
                            got_end_stream = true;
                        }
                    }
                    FRAME_DATA => {
                        if frame.flags & FLAG_END_STREAM != 0 {
                            got_end_stream = true;
                        }
                    }
                    _ => {}
                }
            }
            assert!(got_headers);
            let resp_fields: Vec<(Vec<u8>, Vec<u8>)> = vec![
                (b":status".to_vec(), b"200".to_vec()),
                (b"content-type".to_vec(), b"text/plain".to_vec()),
            ];
            let block = hpack_encode_literal(&resp_fields);
            write_frame(&mut stream, FRAME_HEADERS, FLAG_END_HEADERS, 1, &block).unwrap();
            write_frame(&mut stream, FRAME_DATA, FLAG_END_STREAM, 1, b"hello h2").unwrap();
            // Drain until the client closes so late client
            // frames (SETTINGS ack, WINDOW_UPDATEs) do not race
            // our socket close into a reset.
            loop {
                match read_frame(&mut stream) {
                    Ok(_) => continue,
                    Err(_) => break,
                }
            }
        });

        let tcp = TcpStream::connect(("127.0.0.1", port)).unwrap();
        tcp.set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        tcp.set_write_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        let mut conn = H2Connection::new(tcp).unwrap();
        let (status, headers, body) = conn
            .request(
                "GET",
                "https",
                "example.com",
                "/hello?x=1",
                &[
                    ("x-test".to_string(), "yes".to_string()),
                    ("host".to_string(), "ignored.example".to_string()),
                ],
                &[],
            )
            .unwrap();
        assert_eq!(status, 200);
        assert_eq!(body, b"hello h2".to_vec());
        assert!(
            headers.contains(&("content-type".to_string(), "text/plain".to_string())),
            "missing content-type in {headers:?}"
        );
        drop(conn);
        server.join().unwrap();
    }
}
