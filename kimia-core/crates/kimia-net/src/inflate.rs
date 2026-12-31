//! DEFLATE (RFC 1951) decompression with gzip (RFC 1952) and zlib
//! (RFC 1950) wrappers, written from scratch from the specifications.
//!
//! Used to decode `Content-Encoding: gzip` / `deflate` response
//! bodies. Errors are reported as [`NetError::MalformedResponse`],
//! except the output-size cap, which is a [`NetError::BodyTooLarge`]
//! (a decompression bomb must not exhaust memory).

use super::NetError;

/// Hard cap on decompressed output per coding layer.
pub const MAX_DECODED_BYTES: usize = 64 * 1024 * 1024;

fn malformed(msg: &str) -> NetError {
    NetError::MalformedResponse(format!("deflate: {msg}"))
}

/// LSB-first bit reader over a byte slice. `bit_pos` counts bits from
/// the start of the slice, so the current byte offset after decoding
/// is `(bit_pos + 7) / 8` — exactly what the gzip trailer needs.
struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        BitReader { data, bit_pos: 0 }
    }

    fn bits(&mut self, count: u32) -> Result<u32, NetError> {
        let mut value: u32 = 0;
        for i in 0..count {
            let byte = self.bit_pos / 8;
            if byte >= self.data.len() {
                return Err(malformed("unexpected end of stream"));
            }
            let bit = (self.data[byte] >> (self.bit_pos % 8)) & 1;
            value |= (bit as u32) << i;
            self.bit_pos += 1;
        }
        Ok(value)
    }

    fn align_to_byte(&mut self) {
        self.bit_pos = (self.bit_pos + 7) / 8 * 8;
    }

    fn byte_pos(&self) -> usize {
        (self.bit_pos + 7) / 8
    }
}

/// A canonical Huffman code built from code lengths (puff-style
/// decoding: accumulate bits and compare against per-length ranges).
struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Result<Huffman, NetError> {
        let mut counts = [0u16; 16];
        for &len in lengths {
            if len > 15 {
                return Err(malformed("code length above 15"));
            }
            counts[len as usize] += 1;
        }
        counts[0] = 0;
        // Reject oversubscribed codes (incomplete codes are legal in
        // DEFLATE, notably for distance alphabets with a single code).
        let mut left: i32 = 1;
        for len in 1..16 {
            left <<= 1;
            left -= counts[len] as i32;
            if left < 0 {
                return Err(malformed("oversubscribed Huffman code"));
            }
        }
        let mut offsets = [0u16; 16];
        for len in 1..15 {
            offsets[len + 1] = offsets[len] + counts[len];
        }
        let mut symbols = vec![0u16; lengths.iter().filter(|&&l| l > 0).count()];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                symbols[offsets[len as usize] as usize] = sym as u16;
                offsets[len as usize] += 1;
            }
        }
        Ok(Huffman { counts, symbols })
    }

    fn decode(&self, reader: &mut BitReader) -> Result<u16, NetError> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..16 {
            code |= reader.bits(1)? as i32;
            let count = self.counts[len] as i32;
            if code - count < first {
                let at = (index + (code - first)) as usize;
                return self
                    .symbols
                    .get(at)
                    .copied()
                    .ok_or_else(|| malformed("invalid Huffman code"));
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(malformed("invalid Huffman code"))
    }
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CODE_LENGTH_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

fn push_byte(out: &mut Vec<u8>, byte: u8, max_out: usize) -> Result<(), NetError> {
    if out.len() >= max_out {
        return Err(NetError::BodyTooLarge { limit: max_out });
    }
    out.push(byte);
    Ok(())
}

fn inflate_block_data(
    reader: &mut BitReader,
    lit: &Huffman,
    dist: &Huffman,
    out: &mut Vec<u8>,
    max_out: usize,
) -> Result<(), NetError> {
    loop {
        let sym = lit.decode(reader)?;
        match sym {
            0..=255 => push_byte(out, sym as u8, max_out)?,
            256 => return Ok(()),
            257..=285 => {
                let li = (sym - 257) as usize;
                let len = LENGTH_BASE[li] as usize
                    + reader.bits(LENGTH_EXTRA[li])? as usize;
                let dsym = dist.decode(reader)? as usize;
                if dsym >= 30 {
                    return Err(malformed("distance symbol above 29"));
                }
                let distance = DIST_BASE[dsym] as usize
                    + reader.bits(DIST_EXTRA[dsym])? as usize;
                if distance > out.len() {
                    return Err(malformed("distance beyond output"));
                }
                let start = out.len() - distance;
                for i in 0..len {
                    let b = out[start + i];
                    push_byte(out, b, max_out)?;
                }
            }
            _ => return Err(malformed("literal/length symbol above 285")),
        }
    }
}

fn inflate_dynamic_block(
    reader: &mut BitReader,
    out: &mut Vec<u8>,
    max_out: usize,
) -> Result<(), NetError> {
    let hlit = reader.bits(5)? as usize + 257;
    let hdist = reader.bits(5)? as usize + 1;
    let hclen = reader.bits(4)? as usize + 4;
    let mut code_lengths = [0u8; 19];
    for &idx in CODE_LENGTH_ORDER.iter().take(hclen) {
        code_lengths[idx] = reader.bits(3)? as u8;
    }
    let code_huff = Huffman::new(&code_lengths)?;
    let total = hlit + hdist;
    let mut lengths = vec![0u8; total];
    let mut i = 0usize;
    while i < total {
        let sym = code_huff.decode(reader)?;
        match sym {
            0..=15 => {
                lengths[i] = sym as u8;
                i += 1;
            }
            16 => {
                if i == 0 {
                    return Err(malformed("repeat with no previous length"));
                }
                let prev = lengths[i - 1];
                let repeat = 3 + reader.bits(2)? as usize;
                if i + repeat > total {
                    return Err(malformed("code length repeat overruns table"));
                }
                for _ in 0..repeat {
                    lengths[i] = prev;
                    i += 1;
                }
            }
            17 => {
                let repeat = 3 + reader.bits(3)? as usize;
                if i + repeat > total {
                    return Err(malformed("zero repeat overruns table"));
                }
                i += repeat;
            }
            18 => {
                let repeat = 11 + reader.bits(7)? as usize;
                if i + repeat > total {
                    return Err(malformed("zero repeat overruns table"));
                }
                i += repeat;
            }
            _ => return Err(malformed("code length symbol above 18")),
        }
    }
    if lengths[256] == 0 {
        return Err(malformed("end-of-block code missing"));
    }
    let lit = Huffman::new(&lengths[..hlit])?;
    let dist = Huffman::new(&lengths[hlit..])?;
    inflate_block_data(reader, &lit, &dist, out, max_out)
}

fn inflate_fixed_block(
    reader: &mut BitReader,
    out: &mut Vec<u8>,
    max_out: usize,
) -> Result<(), NetError> {
    let mut lit_lengths = [8u8; 288];
    for (i, len) in lit_lengths.iter_mut().enumerate().take(288) {
        *len = match i {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    let dist_lengths = [5u8; 32];
    let lit = Huffman::new(&lit_lengths)?;
    let dist = Huffman::new(&dist_lengths)?;
    inflate_block_data(reader, &lit, &dist, out, max_out)
}

fn inflate_stored_block(
    reader: &mut BitReader,
    out: &mut Vec<u8>,
    max_out: usize,
) -> Result<(), NetError> {
    reader.align_to_byte();
    let start = reader.byte_pos();
    if start + 4 > reader.data.len() {
        return Err(malformed("truncated stored block header"));
    }
    let len = u16::from_le_bytes([reader.data[start], reader.data[start + 1]]) as usize;
    let nlen = u16::from_le_bytes([reader.data[start + 2], reader.data[start + 3]]);
    if nlen != !(len as u16) {
        return Err(malformed("stored block LEN/NLEN mismatch"));
    }
    let body_start = start + 4;
    if body_start + len > reader.data.len() {
        return Err(malformed("truncated stored block body"));
    }
    if out.len() + len > max_out {
        return Err(NetError::BodyTooLarge { limit: max_out });
    }
    out.extend_from_slice(&reader.data[body_start..body_start + len]);
    reader.bit_pos = (body_start + len) * 8;
    Ok(())
}

/// Inflates a raw DEFLATE stream. Returns the output and the number
/// of input bytes consumed (rounded up to a byte boundary), which
/// wrapper formats need to locate their trailers.
pub fn inflate_raw(data: &[u8], max_out: usize) -> Result<(Vec<u8>, usize), NetError> {
    let mut reader = BitReader::new(data);
    let mut out = Vec::new();
    loop {
        let bfinal = reader.bits(1)?;
        let btype = reader.bits(2)?;
        match btype {
            0 => inflate_stored_block(&mut reader, &mut out, max_out)?,
            1 => inflate_fixed_block(&mut reader, &mut out, max_out)?,
            2 => inflate_dynamic_block(&mut reader, &mut out, max_out)?,
            _ => return Err(malformed("reserved block type 3")),
        }
        if bfinal == 1 {
            break;
        }
    }
    Ok((out, reader.byte_pos()))
}

fn crc32(data: &[u8]) -> u32 {
    // Build the table per call (256 entries; negligible cost).
    let mut table = [0u32; 256];
    for (n, entry) in table.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *entry = c;
    }
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in data {
        crc = table[((crc ^ byte as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

fn adler32(data: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// Decodes a gzip stream (RFC 1952), possibly multi-member,
/// verifying each member's CRC32 and input size.
pub fn gzip_decode(data: &[u8], max_out: usize) -> Result<Vec<u8>, NetError> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    // At least one member is required.
    loop {
        if pos + 10 > data.len() || data[pos] != 0x1F || data[pos + 1] != 0x8B {
            return Err(malformed("bad gzip magic"));
        }
        if data[pos + 2] != 8 {
            return Err(malformed("gzip compression method is not deflate"));
        }
        let flg = data[pos + 3];
        let mut p = pos + 10;
        if flg & 0x04 != 0 {
            // FEXTRA
            if p + 2 > data.len() {
                return Err(malformed("truncated gzip extra field"));
            }
            let xlen = u16::from_le_bytes([data[p], data[p + 1]]) as usize;
            p += 2 + xlen;
        }
        if flg & 0x08 != 0 || flg & 0x10 != 0 {
            // FNAME / FCOMMENT: zero-terminated strings.
            let flags = [0x08u8, 0x10u8];
            for flag in flags {
                if flg & flag != 0 {
                    while p < data.len() && data[p] != 0 {
                        p += 1;
                    }
                    p += 1; // the terminator (may run past end; checked below)
                }
            }
        }
        if flg & 0x02 != 0 {
            p += 2; // FHCRC (not verified)
        }
        if p > data.len() {
            return Err(malformed("truncated gzip header"));
        }
        let member_start = out.len();
        let (member, consumed) = inflate_raw(&data[p..], max_out)?;
        out.extend_from_slice(&member);
        let trailer = p + consumed;
        if trailer + 8 > data.len() {
            return Err(malformed("truncated gzip trailer"));
        }
        let expected_crc =
            u32::from_le_bytes([data[trailer], data[trailer + 1], data[trailer + 2], data[trailer + 3]]);
        let expected_size = u32::from_le_bytes([
            data[trailer + 4],
            data[trailer + 5],
            data[trailer + 6],
            data[trailer + 7],
        ]);
        if crc32(&out[member_start..]) != expected_crc {
            return Err(malformed("gzip CRC32 mismatch"));
        }
        if (member.len() as u32) != expected_size {
            return Err(malformed("gzip ISIZE mismatch"));
        }
        pos = trailer + 8;
        if pos >= data.len() {
            break;
        }
        // Another member follows.
    }
    Ok(out)
}

/// Decodes a zlib stream (RFC 1950), verifying the Adler-32 trailer.
pub fn zlib_decode(data: &[u8], max_out: usize) -> Result<Vec<u8>, NetError> {
    if data.len() < 6 {
        return Err(malformed("truncated zlib stream"));
    }
    let cmf = data[0] as u32;
    let flg = data[1] as u32;
    if cmf & 0x0F != 8 {
        return Err(malformed("zlib compression method is not deflate"));
    }
    if (cmf * 256 + flg) % 31 != 0 {
        return Err(malformed("zlib header check bits fail"));
    }
    if flg & 0x20 != 0 {
        return Err(malformed("zlib preset dictionary unsupported"));
    }
    let (out, consumed) = inflate_raw(&data[2..], max_out)?;
    let trailer = 2 + consumed;
    if trailer + 4 > data.len() {
        return Err(malformed("truncated zlib trailer"));
    }
    let expected = u32::from_be_bytes([
        data[trailer],
        data[trailer + 1],
        data[trailer + 2],
        data[trailer + 3],
    ]);
    if adler32(&out) != expected {
        return Err(malformed("zlib Adler-32 mismatch"));
    }
    Ok(out)
}
