//! Brotli decompression, implemented from RFC 7932.
//!
//! Covers the full format: stream header (window size), meta-block
//! headers (including empty/metadata and uncompressed meta-blocks),
//! simple and complex prefix codes, context modeling with literal
//! and distance context maps, block switching for all three block
//! categories, and static-dictionary references with word
//! transforms. Static tables live in `brotli_tables.rs` and
//! `brotli_tables.rs` (RFC 7932 section 7.1, section 8 and
//! Appendices A/B; verified against the check values printed in
//! the RFC).
//!
//! Invalid streams are rejected with
//! [`NetError::MalformedResponse`]; output is capped at
//! `max_output` bytes.

#[path = "brotli_tables.rs"]
mod tables;

use crate::NetError;
use tables::{DICTIONARY, DOFFSET, LUT0, LUT1, LUT2, NDBITS, TRANSFORMS};

static DICT: &[u8] = &DICTIONARY;

type R<T> = Result<T, NetError>;

fn bad<T>(msg: &str) -> R<T> {
    Err(NetError::MalformedResponse(format!("brotli: {msg}")))
}

// ---------------------------------------------------------------------------
// Bit reader: bits are consumed least-significant-bit first within
// each byte (RFC 7932 sections 1.5.1 and 9).

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_buf: u64,
    bit_cnt: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> BitReader<'a> {
        BitReader {
            data,
            byte_pos: 0,
            bit_buf: 0,
            bit_cnt: 0,
        }
    }

    fn fill(&mut self) {
        while self.bit_cnt <= 56 && self.byte_pos < self.data.len() {
            self.bit_buf |= (self.data[self.byte_pos] as u64) << self.bit_cnt;
            self.byte_pos += 1;
            self.bit_cnt += 8;
        }
    }

    fn read_bits(&mut self, n: u32) -> R<u32> {
        if n == 0 {
            return Ok(0);
        }
        self.fill();
        if self.bit_cnt < n {
            return bad("unexpected end of stream");
        }
        let v = (self.bit_buf as u32) & ((1u32 << n) - 1);
        self.bit_buf >>= n;
        self.bit_cnt -= n;
        Ok(v)
    }

    fn read_bit(&mut self) -> R<u32> {
        self.read_bits(1)
    }

    /// Drops bits up to the next byte boundary, requiring them to
    /// be zero (padding in uncompressed/metadata meta-blocks and
    /// at the end of the stream).
    fn align_to_byte(&mut self) -> R<()> {
        let drop = self.bit_cnt % 8;
        if drop > 0 {
            if self.bit_buf & ((1u64 << drop) - 1) != 0 {
                return bad("non-zero padding bits");
            }
            self.bit_buf >>= drop;
            self.bit_cnt -= drop;
        }
        Ok(())
    }

    fn take_bytes(&mut self, n: usize, out: &mut Vec<u8>) -> R<()> {
        let mut remaining = n;
        while remaining > 0 && self.bit_cnt >= 8 {
            out.push((self.bit_buf & 0xff) as u8);
            self.bit_buf >>= 8;
            self.bit_cnt -= 8;
            remaining -= 1;
        }
        if remaining > 0 {
            if self.byte_pos + remaining > self.data.len() {
                return bad("unexpected end of stream");
            }
            out.extend_from_slice(&self.data[self.byte_pos..self.byte_pos + remaining]);
            self.byte_pos += remaining;
        }
        Ok(())
    }

    fn skip_bytes(&mut self, n: usize) -> R<()> {
        let mut remaining = n;
        while remaining > 0 && self.bit_cnt >= 8 {
            self.bit_buf >>= 8;
            self.bit_cnt -= 8;
            remaining -= 1;
        }
        if remaining > 0 {
            if self.byte_pos + remaining > self.data.len() {
                return bad("unexpected end of stream");
            }
            self.byte_pos += remaining;
        }
        Ok(())
    }

    /// After the final meta-block: padding bits in the last byte
    /// must be zero and no input bytes may remain unconsumed.
    fn finish(&mut self) -> R<()> {
        self.fill();
        let padding = self.bit_cnt % 8;
        if padding > 0 && (self.bit_buf & ((1u64 << padding) - 1)) != 0 {
            return bad("non-zero padding bits at end of stream");
        }
        let consumed = self.byte_pos - (self.bit_cnt / 8) as usize;
        if consumed != self.data.len() {
            return bad("trailing bytes after end of stream");
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Canonical prefix codes (RFC 7932 sections 3.2-3.5).

struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
    single: Option<u16>,
}

impl Huffman {
    fn build(lengths: &[u8]) -> R<Huffman> {
        let mut counts = [0u16; 16];
        let mut nonzero: Vec<(u8, u16)> = Vec::new();
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 15 {
                return bad("prefix code length exceeds 15");
            }
            if len != 0 {
                counts[len as usize] += 1;
                nonzero.push((len, sym as u16));
            }
        }
        if nonzero.is_empty() {
            return bad("prefix code with no symbols");
        }
        if nonzero.len() == 1 {
            return Ok(Huffman {
                counts,
                symbols: Vec::new(),
                single: Some(nonzero[0].1),
            });
        }
        // Kraft equality in units of 1/32768.
        let kraft: u32 = lengths
            .iter()
            .filter(|&&l| l != 0)
            .map(|&l| 32768u32 >> l)
            .sum();
        if kraft != 32768 {
            return bad("prefix code lengths do not form a complete code");
        }
        nonzero.sort();
        let symbols = nonzero.into_iter().map(|(_, s)| s).collect();
        Ok(Huffman {
            counts,
            symbols,
            single: None,
        })
    }

    fn decode(&self, br: &mut BitReader) -> R<u16> {
        if let Some(sym) = self.single {
            return Ok(sym);
        }
        let mut code: u32 = 0;
        let mut first: u32 = 0;
        let mut index: usize = 0;
        for len in 1..16 {
            code = (code << 1) | br.read_bit()?;
            let cnt = self.counts[len] as u32;
            if code < first + cnt {
                return Ok(self.symbols[index + (code - first) as usize]);
            }
            index += cnt as usize;
            first = (first + cnt) << 1;
        }
        bad("invalid prefix code in stream")
    }
}

fn alphabet_bits(alphabet_size: usize) -> u32 {
    if alphabet_size <= 1 {
        0
    } else {
        32 - (alphabet_size as u32 - 1).leading_zeros()
    }
}

/// Reads one prefix code (simple or complex) for an alphabet of
/// the given size (RFC 7932 sections 3.4 and 3.5).
fn read_huffman_code(br: &mut BitReader, alphabet_size: usize) -> R<Huffman> {
    let kind = br.read_bits(2)?;
    if kind == 1 {
        // Simple prefix code.
        let nsym = br.read_bits(2)? as usize + 1;
        let abits = alphabet_bits(alphabet_size);
        let mut syms: Vec<usize> = Vec::with_capacity(nsym);
        for _ in 0..nsym {
            let s = br.read_bits(abits)? as usize;
            if s >= alphabet_size || syms.contains(&s) {
                return bad("invalid symbol in simple prefix code");
            }
            syms.push(s);
        }
        if nsym == 1 {
            // Single-symbol code: the symbol is returned without
            // consuming any bits (RFC 7932 section 3.4).
            return Ok(Huffman {
                counts: [0; 16],
                symbols: Vec::new(),
                single: Some(syms[0] as u16),
            });
        }
        let mut lengths = vec![0u8; alphabet_size];
        let pattern: &[u8] = match nsym {
            1 => &[0],
            2 => &[1, 1],
            3 => &[1, 2, 2],
            _ => {
                if br.read_bit()? == 0 {
                    &[2, 2, 2, 2]
                } else {
                    &[1, 2, 3, 3]
                }
            }
        };
        for (i, &sym) in syms.iter().enumerate() {
            lengths[sym] = pattern[i];
        }
        Huffman::build(&lengths)
    } else {
        // Complex prefix code; `kind` is HSKIP (0, 2 or 3).
        let hskip = kind as usize;
        const ORDER: [usize; 18] = [1, 2, 3, 4, 0, 5, 17, 6, 16, 7, 8, 9, 10, 11, 12, 13, 14, 15];
        let mut cl_lengths = [0u8; 18];
        let mut space: i32 = 32;
        let mut nonzero = 0usize;
        for &sym in ORDER.iter().skip(hskip) {
            let len = read_code_length_code_len(br)?;
            cl_lengths[sym] = len;
            if len != 0 {
                nonzero += 1;
                space -= 1i32 << (5 - len);
                if space < 0 {
                    return bad("code length code is over-subscribed");
                }
                if space == 0 && nonzero >= 2 {
                    break;
                }
            }
        }
        if nonzero == 0 {
            return bad("empty code length code");
        }
        let cl_code = Huffman::build(&cl_lengths)?;
        let lengths = read_symbol_lengths(br, &cl_code, alphabet_size)?;
        Huffman::build(&lengths)
    }
}

/// The variable-length code for code-length-code lengths
/// (RFC 7932 section 3.5): 0=00, 3=01, 4=10, 2=110, 1=1110, 5=1111
/// in stream reading order.
fn read_code_length_code_len(br: &mut BitReader) -> R<u8> {
    if br.read_bit()? == 0 {
        if br.read_bit()? == 0 {
            Ok(0)
        } else {
            Ok(3)
        }
    } else if br.read_bit()? == 0 {
        Ok(4)
    } else if br.read_bit()? == 0 {
        Ok(2)
    } else if br.read_bit()? == 0 {
        Ok(1)
    } else {
        Ok(5)
    }
}

/// Emits `count` copies of a code length, charging them against
/// the remaining Kraft space (32768 units).
fn emit_lengths(
    lengths: &mut Vec<u8>,
    value: u8,
    count: usize,
    space: &mut i32,
    alphabet_size: usize,
) -> R<()> {
    if lengths.len() + count > alphabet_size {
        return bad("code length repeat exceeds alphabet size");
    }
    if value != 0 {
        *space -= count as i32 * (32768i32 >> value);
        if *space < 0 {
            return bad("code lengths over-subscribe the code space");
        }
    }
    for _ in 0..count {
        lengths.push(value);
    }
    Ok(())
}

fn flush_pending(
    lengths: &mut Vec<u8>,
    pending: &mut Option<(u16, usize)>,
    last_nonzero: u8,
    space: &mut i32,
    alphabet_size: usize,
) -> R<()> {
    if let Some((kind, count)) = pending.take() {
        let value = if kind == 16 {
            if last_nonzero != 0 {
                last_nonzero
            } else {
                8
            }
        } else {
            0
        };
        emit_lengths(lengths, value, count, space, alphabet_size)
    } else {
        Ok(())
    }
}

/// Decodes the code-length sequence of an alphabet using the
/// code-length prefix code, expanding repeat codes 16 and 17
/// (RFC 7932 section 3.5). Reading stops as soon as the emitted
/// non-zero lengths complete the code (Kraft space exhausted);
/// any remaining lengths are zero, matching the encoder rule
/// that trailing zero lengths are omitted from the stream.
fn read_symbol_lengths(br: &mut BitReader, code: &Huffman, alphabet_size: usize) -> R<Vec<u8>> {
    let mut lengths: Vec<u8> = Vec::with_capacity(alphabet_size);
    let mut last_nonzero: u8 = 0;
    let mut pending: Option<(u16, usize)> = None;
    let mut space: i32 = 32768;
    while lengths.len() < alphabet_size && space > 0 {
        let sym = code.decode(br)?;
        match sym {
            0..=15 => {
                flush_pending(
                    &mut lengths,
                    &mut pending,
                    last_nonzero,
                    &mut space,
                    alphabet_size,
                )?;
                if space == 0 {
                    break;
                }
                emit_lengths(&mut lengths, sym as u8, 1, &mut space, alphabet_size)?;
                if sym != 0 {
                    last_nonzero = sym as u8;
                }
            }
            16 => {
                let extra = br.read_bits(2)? as usize + 3;
                match pending {
                    Some((16, c)) => pending = Some((16, 4 * (c - 2) + extra)),
                    _ => {
                        flush_pending(
                            &mut lengths,
                            &mut pending,
                            last_nonzero,
                            &mut space,
                            alphabet_size,
                        )?;
                        if space == 0 {
                            break;
                        }
                        pending = Some((16, extra));
                    }
                }
                let count = pending.unwrap().1;
                if lengths.len() + count > alphabet_size {
                    return bad("code length repeat exceeds alphabet size");
                }
                // A repeat of the previous non-zero length: if it
                // exactly completes the code, the stream omits
                // everything after it, so stop here.
                let value = if last_nonzero != 0 { last_nonzero } else { 8 };
                let contrib = (32768i32 >> value) as usize;
                if count * contrib > space as usize {
                    return bad("code length repeat exceeds code space");
                }
                if count * contrib == space as usize {
                    flush_pending(
                        &mut lengths,
                        &mut pending,
                        last_nonzero,
                        &mut space,
                        alphabet_size,
                    )?;
                    break;
                }
            }
            17 => {
                let extra = br.read_bits(3)? as usize + 3;
                match pending {
                    Some((17, c)) => pending = Some((17, 8 * (c - 2) + extra)),
                    _ => {
                        flush_pending(
                            &mut lengths,
                            &mut pending,
                            last_nonzero,
                            &mut space,
                            alphabet_size,
                        )?;
                        if space == 0 {
                            break;
                        }
                        pending = Some((17, extra));
                    }
                }
                if lengths.len() + pending.unwrap().1 > alphabet_size {
                    return bad("code length repeat exceeds alphabet size");
                }
            }
            _ => return bad("invalid code length symbol"),
        }
    }
    if space == 0 {
        while lengths.len() < alphabet_size {
            lengths.push(0);
        }
    } else {
        flush_pending(
            &mut lengths,
            &mut pending,
            last_nonzero,
            &mut space,
            alphabet_size,
        )?;
        if lengths.len() != alphabet_size {
            return bad("code length sequence has wrong size");
        }
    }
    Ok(lengths)
}

// ---------------------------------------------------------------------------
// Variable-length integer codes (RFC 7932 sections 9.1 and 9.2).
// The bit patterns in the RFC are written with the first-read bit
// on the right; the trees below follow that reading order.

fn read_window_bits(br: &mut BitReader) -> R<usize> {
    if br.read_bit()? == 0 {
        return Ok(16);
    }
    if br.read_bit()? == 1 {
        let v = br.read_bits(2)? as usize;
        return Ok(18 + 2 * v);
    }
    if br.read_bit()? == 1 {
        let b4 = br.read_bit()?;
        return Ok(if b4 == 0 { 19 } else { 23 });
    }
    if br.read_bit()? == 1 {
        return Ok(21);
    }
    match br.read_bits(3)? {
        0 => Ok(17),
        1 => bad("invalid WBITS pattern"),
        v => Ok(8 + v as usize),
    }
}

/// Reads a block-type count (also used for NTREES), values 1..=256
/// (RFC 7932 section 9.2).
fn read_block_type_count(br: &mut BitReader) -> R<usize> {
    if br.read_bit()? == 0 {
        return Ok(1);
    }
    if br.read_bit()? == 0 {
        if br.read_bit()? == 0 {
            if br.read_bit()? == 0 {
                return Ok(2);
            }
            return Ok(17 + br.read_bits(4)? as usize);
        }
        if br.read_bit()? == 0 {
            return Ok(5 + br.read_bits(2)? as usize);
        }
        return Ok(65 + br.read_bits(6)? as usize);
    }
    if br.read_bit()? == 0 {
        if br.read_bit()? == 0 {
            return Ok(3 + br.read_bits(1)? as usize);
        }
        return Ok(33 + br.read_bits(5)? as usize);
    }
    if br.read_bit()? == 0 {
        return Ok(9 + br.read_bits(3)? as usize);
    }
    Ok(129 + br.read_bits(7)? as usize)
}

// Block count code table (RFC 7932 section 6): range base and
// number of extra bits per code.
const BLOCK_COUNT_OFFSET: [usize; 26] = [
    1, 5, 9, 13, 17, 25, 33, 41, 49, 65, 81, 97, 113, 145, 177, 209, 241, 305, 369, 497, 753,
    1265, 2289, 4337, 8433, 16625,
];
const BLOCK_COUNT_BITS: [u32; 26] = [
    2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 6, 6, 7, 8, 9, 10, 11, 12, 13, 24,
];

fn read_block_count(br: &mut BitReader, code: &Huffman) -> R<usize> {
    let sym = code.decode(br)? as usize;
    Ok(BLOCK_COUNT_OFFSET[sym] + br.read_bits(BLOCK_COUNT_BITS[sym])? as usize)
}

// Insert length code table (RFC 7932 section 5).
const INS_OFFSET: [usize; 24] = [
    0, 1, 2, 3, 4, 5, 6, 8, 10, 14, 18, 26, 34, 50, 66, 98, 130, 194, 322, 578, 1090, 2114,
    6210, 22594,
];
const INS_BITS: [u32; 24] = [
    0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 7, 8, 9, 10, 12, 14, 24,
];
// Copy length code table (RFC 7932 section 5).
const COPY_OFFSET: [usize; 24] = [
    2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 14, 18, 22, 30, 38, 54, 70, 102, 134, 198, 326, 582, 1094,
    2118,
];
const COPY_BITS: [u32; 24] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 7, 8, 9, 10, 24,
];

/// Decodes an insert-and-copy length symbol into (insert length,
/// copy length, distance-is-implicit-zero) (RFC 7932 section 5).
fn command_lengths(br: &mut BitReader, sym: u16) -> R<(usize, usize, bool)> {
    let (ins_hi, copy_hi, implicit): (usize, usize, bool) = match sym >> 6 {
        0 => (0, 0, true),
        1 => (0, 1, true),
        2 => (0, 0, false),
        3 => (0, 1, false),
        4 => (1, 0, false),
        5 => (1, 1, false),
        6 => (0, 2, false),
        7 => (2, 0, false),
        8 => (1, 2, false),
        9 => (2, 1, false),
        10 => (2, 2, false),
        _ => return bad("invalid insert-and-copy length code"),
    };
    let ins_code = ins_hi * 8 + ((sym >> 3) & 7) as usize;
    let copy_code = copy_hi * 8 + (sym & 7) as usize;
    let ilen = INS_OFFSET[ins_code] + br.read_bits(INS_BITS[ins_code])? as usize;
    let clen = COPY_OFFSET[copy_code] + br.read_bits(COPY_BITS[copy_code])? as usize;
    Ok((ilen, clen, implicit))
}

// ---------------------------------------------------------------------------
// Block categories and context maps (RFC 7932 sections 6, 7.3, 9.2).

struct BlockCat {
    ntypes: usize,
    btype: usize,
    prev_btype: usize,
    blen: usize,
    btype_code: Option<Huffman>,
    blen_code: Option<Huffman>,
}

impl BlockCat {
    fn read_header(br: &mut BitReader) -> R<BlockCat> {
        let ntypes = read_block_type_count(br)?;
        if ntypes >= 2 {
            let btype_code = read_huffman_code(br, ntypes + 2)?;
            let blen_code = read_huffman_code(br, 26)?;
            let blen = read_block_count(br, &blen_code)?;
            Ok(BlockCat {
                ntypes,
                btype: 0,
                prev_btype: 1,
                blen,
                btype_code: Some(btype_code),
                blen_code: Some(blen_code),
            })
        } else {
            Ok(BlockCat {
                ntypes,
                btype: 0,
                prev_btype: 1,
                blen: 1 << 24,
                btype_code: None,
                blen_code: None,
            })
        }
    }

    fn switch(&mut self, br: &mut BitReader) -> R<()> {
        let code = self.btype_code.as_ref().unwrap();
        let sym = code.decode(br)? as usize;
        let new_btype = match sym {
            0 => self.prev_btype,
            1 => {
                if self.btype + 1 >= self.ntypes {
                    0
                } else {
                    self.btype + 1
                }
            }
            s => s - 2,
        };
        if new_btype >= self.ntypes {
            return bad("block type out of range");
        }
        self.prev_btype = self.btype;
        self.btype = new_btype;
        let bcode = self.blen_code.as_ref().unwrap();
        self.blen = read_block_count(br, bcode)?;
        Ok(())
    }
}

fn inverse_move_to_front(v: &mut [u8]) {
    let mut mtf = [0u8; 256];
    for (i, m) in mtf.iter_mut().enumerate() {
        *m = i as u8;
    }
    for slot in v.iter_mut() {
        let index = *slot as usize;
        let value = mtf[index];
        *slot = value;
        let mut i = index;
        while i > 0 {
            mtf[i] = mtf[i - 1];
            i -= 1;
        }
        mtf[0] = value;
    }
}

fn read_context_map(br: &mut BitReader, ntrees: usize, map_size: usize) -> R<Vec<u8>> {
    if ntrees < 2 {
        return Ok(vec![0; map_size]);
    }
    let rlemax = if br.read_bit()? == 0 {
        0
    } else {
        br.read_bits(4)? as usize + 1
    };
    let code = read_huffman_code(br, ntrees + rlemax)?;
    let mut map: Vec<u8> = Vec::with_capacity(map_size);
    while map.len() < map_size {
        let sym = code.decode(br)? as usize;
        if sym == 0 {
            map.push(0);
        } else if sym <= rlemax {
            let extra = br.read_bits(sym as u32)? as usize;
            let count = (1usize << sym) + extra;
            if map.len() + count > map_size {
                return bad("context map run exceeds map size");
            }
            for _ in 0..count {
                map.push(0);
            }
        } else {
            let v = sym - rlemax;
            if v >= ntrees {
                return bad("context map value out of range");
            }
            map.push(v as u8);
        }
    }
    if br.read_bit()? == 1 {
        inverse_move_to_front(&mut map);
    }
    Ok(map)
}

fn literal_context_id(mode: u8, p1: u8, p2: u8) -> usize {
    match mode {
        0 => (p1 & 0x3f) as usize,
        1 => (p1 >> 2) as usize,
        2 => (LUT0[p1 as usize] | LUT1[p2 as usize]) as usize,
        _ => ((LUT2[p1 as usize] << 3) | LUT2[p2 as usize]) as usize,
    }
}

// ---------------------------------------------------------------------------
// Distances (RFC 7932 section 4) and the static dictionary (section 8).

fn compute_distance(
    br: &mut BitReader,
    dcode: u32,
    ring: &[i64; 4],
    ndirect: usize,
    npostfix: usize,
) -> R<i64> {
    if dcode < 16 {
        let dist = match dcode {
            0 => ring[0],
            1 => ring[1],
            2 => ring[2],
            3 => ring[3],
            4 => ring[0] - 1,
            5 => ring[0] + 1,
            6 => ring[0] - 2,
            7 => ring[0] + 2,
            8 => ring[0] - 3,
            9 => ring[0] + 3,
            10 => ring[1] - 1,
            11 => ring[1] + 1,
            12 => ring[1] - 2,
            13 => ring[1] + 2,
            14 => ring[1] - 3,
            _ => ring[1] + 3,
        };
        if dist <= 0 {
            return bad("distance resolves to a non-positive value");
        }
        return Ok(dist);
    }
    let dcode = dcode as usize;
    if dcode < 16 + ndirect {
        return Ok((dcode - 15) as i64);
    }
    let d = dcode - ndirect - 16;
    let ndistbits = 1 + (d >> (npostfix + 1));
    let dextra = br.read_bits(ndistbits as u32)? as i64;
    let hcode = d >> npostfix;
    let lcode = (d & ((1usize << npostfix) - 1)) as i64;
    let offset = ((2 + (hcode & 1)) as i64) << ndistbits;
    Ok(((offset - 4 + dextra) << npostfix) + lcode + ndirect as i64 + 1)
}

fn ferment(word: &mut [u8], pos: usize) -> usize {
    if word[pos] < 192 {
        if (97..=122).contains(&word[pos]) {
            word[pos] ^= 32;
        }
        1
    } else if word[pos] < 224 {
        if pos + 1 < word.len() {
            word[pos + 1] ^= 32;
        }
        2
    } else {
        if pos + 2 < word.len() {
            word[pos + 2] ^= 5;
        }
        3
    }
}

fn apply_transform(base: &[u8], elem: u8) -> Vec<u8> {
    let mut body: Vec<u8> = Vec::with_capacity(base.len());
    match elem {
        0 => body.extend_from_slice(base),
        1 => {
            let mut w = base.to_vec();
            if !w.is_empty() {
                ferment(&mut w, 0);
            }
            body = w;
        }
        2 => {
            let mut w = base.to_vec();
            let mut i = 0;
            while i < w.len() {
                i += ferment(&mut w, i);
            }
            body = w;
        }
        3..=11 => {
            let k = (elem - 2) as usize;
            if base.len() > k {
                body.extend_from_slice(&base[k..]);
            }
        }
        _ => {
            let k = (elem - 11) as usize;
            if base.len() > k {
                body.extend_from_slice(&base[..base.len() - k]);
            }
        }
    }
    body
}

fn dictionary_word(len: usize, dist: usize, max_allowed: usize) -> R<Vec<u8>> {
    if !(4..=24).contains(&len) {
        return bad("static dictionary reference with invalid word length");
    }
    let word_id = dist - max_allowed - 1;
    let nbits = NDBITS[len] as u32;
    let nwords = 1usize << nbits;
    let index = word_id % nwords;
    let transform_id = word_id >> nbits;
    if transform_id > 120 {
        return bad("static dictionary transform id out of range");
    }
    let off = DOFFSET[len] as usize + index * len;
    let base = &DICT[off..off + len];
    let (prefix, elem, suffix) = TRANSFORMS[transform_id];
    let mut word = Vec::with_capacity(prefix.len() + len + suffix.len());
    word.extend_from_slice(prefix);
    word.extend_from_slice(&apply_transform(base, elem));
    word.extend_from_slice(suffix);
    Ok(word)
}

// ---------------------------------------------------------------------------
// Stream decoding (RFC 7932 sections 9 and 10).

/// Decompresses a complete Brotli stream. `max_output` caps the
/// decompressed size; exceeding it is an error.
pub fn brotli_decompress(data: &[u8], max_output: usize) -> Result<Vec<u8>, NetError> {
    if data.is_empty() {
        return bad("empty brotli stream");
    }
    let mut br = BitReader::new(data);
    let wbits = read_window_bits(&mut br)?;
    let window_size = (1usize << wbits) - 16;
    let mut out: Vec<u8> = Vec::new();
    // Ring buffer of the four last distances; index 0 is the last.
    // Initialized at the start of the stream (RFC 7932 section 4).
    let mut ring: [i64; 4] = [4, 11, 15, 16];

    'metablocks: loop {
        let is_last = br.read_bit()? == 1;
        if is_last && br.read_bit()? == 1 {
            break 'metablocks; // ISLASTEMPTY: stream ends here
        }
        let mnibbles_v = br.read_bits(2)?;
        let mnibbles = if mnibbles_v == 3 { 0 } else { mnibbles_v as usize + 4 };
        if mnibbles == 0 {
            // Empty (metadata) meta-block.
            if br.read_bit()? != 0 {
                return bad("reserved bit set in metadata meta-block");
            }
            let mskipbytes = br.read_bits(2)? as usize;
            let mut mskiplen: usize = 0;
            if mskipbytes > 0 {
                let mut last_byte = 0u32;
                for i in 0..mskipbytes {
                    let b = br.read_bits(8)?;
                    last_byte = b;
                    mskiplen |= (b as usize) << (8 * i);
                }
                if mskipbytes > 1 && last_byte == 0 {
                    return bad("non-canonical MSKIPLEN encoding");
                }
                mskiplen += 1;
            }
            br.align_to_byte()?;
            br.skip_bytes(mskiplen)?;
            continue 'metablocks;
        }
        let mut mlen_minus1: usize = 0;
        let mut top_nibble = 0u32;
        for i in 0..mnibbles {
            let nib = br.read_bits(4)?;
            top_nibble = nib;
            mlen_minus1 |= (nib as usize) << (4 * i);
        }
        if mnibbles > 4 && top_nibble == 0 {
            return bad("non-canonical MLEN encoding");
        }
        let mlen = mlen_minus1 + 1;
        if out.len() + mlen > max_output {
            return bad("brotli output exceeds size limit");
        }
        if !is_last && br.read_bit()? == 1 {
            // Uncompressed meta-block.
            br.align_to_byte()?;
            br.take_bytes(mlen, &mut out)?;
            continue 'metablocks;
        }

        let mut cat_l = BlockCat::read_header(&mut br)?;
        let mut cat_i = BlockCat::read_header(&mut br)?;
        let mut cat_d = BlockCat::read_header(&mut br)?;
        let npostfix = br.read_bits(2)? as usize;
        let ndirect = (br.read_bits(4)? as usize) << npostfix;
        let mut modes = vec![0u8; cat_l.ntypes];
        for m in modes.iter_mut() {
            *m = br.read_bits(2)? as u8;
        }
        let ntreesl = read_block_type_count(&mut br)?;
        let cmap_l = read_context_map(&mut br, ntreesl, 64 * cat_l.ntypes)?;
        let ntreesd = read_block_type_count(&mut br)?;
        let cmap_d = read_context_map(&mut br, ntreesd, 4 * cat_d.ntypes)?;
        let mut htree_l: Vec<Huffman> = Vec::with_capacity(ntreesl);
        for _ in 0..ntreesl {
            htree_l.push(read_huffman_code(&mut br, 256)?);
        }
        let mut htree_i: Vec<Huffman> = Vec::with_capacity(cat_i.ntypes);
        for _ in 0..cat_i.ntypes {
            htree_i.push(read_huffman_code(&mut br, 704)?);
        }
        let dist_alphabet = 16 + ndirect + (48 << npostfix);
        let mut htree_d: Vec<Huffman> = Vec::with_capacity(ntreesd);
        for _ in 0..ntreesd {
            htree_d.push(read_huffman_code(&mut br, dist_alphabet)?);
        }

        let mb_start = out.len();
        loop {
            if cat_i.blen == 0 {
                cat_i.switch(&mut br)?;
            }
            cat_i.blen -= 1;
            let sym = htree_i[cat_i.btype].decode(&mut br)?;
            let (ilen, clen, implicit) = command_lengths(&mut br, sym)?;
            for _ in 0..ilen {
                if cat_l.blen == 0 {
                    cat_l.switch(&mut br)?;
                }
                cat_l.blen -= 1;
                let p1 = *out.last().unwrap_or(&0);
                let p2 = if out.len() >= 2 { out[out.len() - 2] } else { 0 };
                let cid = literal_context_id(modes[cat_l.btype], p1, p2);
                let li = cmap_l[64 * cat_l.btype + cid] as usize;
                let lit = htree_l[li].decode(&mut br)? as u8;
                out.push(lit);
                if out.len() - mb_start > mlen {
                    return bad("meta-block produces more than MLEN bytes");
                }
            }
            if out.len() - mb_start == mlen {
                break;
            }
            let dist: i64;
            if implicit {
                dist = ring[0];
            } else {
                if cat_d.blen == 0 {
                    cat_d.switch(&mut br)?;
                }
                cat_d.blen -= 1;
                let cidd = match clen {
                    2 => 0,
                    3 => 1,
                    4 => 2,
                    _ => 3,
                };
                let di = cmap_d[4 * cat_d.btype + cidd] as usize;
                let dcode = htree_d[di].decode(&mut br)? as u32;
                dist = compute_distance(&mut br, dcode, &ring, ndirect, npostfix)?;
                let max_allowed_now = window_size.min(out.len()) as i64;
                if dcode != 0 && dist <= max_allowed_now {
                    ring = [dist, ring[0], ring[1], ring[2]];
                }
            }
            if dist <= 0 {
                return bad("non-positive backward distance");
            }
            let max_allowed = window_size.min(out.len());
            if (dist as usize) <= max_allowed {
                if out.len() - mb_start + clen > mlen {
                    return bad("copy exceeds meta-block length");
                }
                let d = dist as usize;
                let start = out.len() - d;
                for i in 0..clen {
                    let b = out[start + i];
                    out.push(b);
                }
            } else {
                // The transformed dictionary word is copied in
                // full; its length may differ from the copy
                // length that selected the base word (RFC 7932
                // sections 8 and 9.3).
                let word = dictionary_word(clen, dist as usize, max_allowed)?;
                if out.len() - mb_start + word.len() > mlen {
                    return bad("dictionary word exceeds meta-block length");
                }
                out.extend_from_slice(&word);
            }
            if out.len() - mb_start == mlen {
                break;
            }
        }
        if is_last {
            break 'metablocks;
        }
    }

    br.finish()?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    }

    const EMPTY_COMP: &str = "3b";
    const EMPTY_RAW: &str = "";
    const HELLO_Q5_COMP: &str = "1b1f0000c46d6c5dfddee5130421820d3870c84a27bc9b89f2f074b0099c6fdf7409";
    const HELLO_Q5_RAW: &str = "68656c6c6f20776f726c642c2068656c6c6f2062726f746c6920776f726c6421";
    const HELLO_Q11_COMP: &str = "8b0f8068656c6c6f20776f726c642c2068656c6c6f2062726f746c6920776f726c642103";
    const HELLO_Q11_RAW: &str = "68656c6c6f20776f726c642c2068656c6c6f2062726f746c6920776f726c6421";
    const JSON_Q11_COMP: &str = "1ba300708cc374a33d7f84726c3619c8e6525f686a8b261183c8115ecf9345a72b25d128b12279f188484c9f0e907b8b5c281b3b94d76f";
    const JSON_Q11_RAW: &str = "7b226e616d65223a226b696d6961222c22636f7265223a5b312c322c335d2c226f6b223a747275657d7b226e616d65223a226b696d6961222c22636f7265223a5b312c322c335d2c226f6b223a747275657d7b226e616d65223a226b696d6961222c22636f7265223a5b312c322c335d2c226f6b223a747275657d7b226e616d65223a226b696d6961222c22636f7265223a5b312c322c335d2c226f6b223a747275657d";
    const PATTERN_Q11_COMP: &str = "1bff02e82f0eec58195843aa078e1a366eed400c6cdbde64b50ece0bb9ef1407e7959c471c840ac70879af2c43184da42026d8c4b17b7f4717408409655c48a58d753ec4944b6d7dccb5cf7d1f00211841319c20299a61395e1025595135dd302ddb713d3f08a33849b3bc28abba69bb7e18a77959b7fd38affb79bfdf1f4030826238415234c372bc204ab2a26aba615ab6e37a7e104671926679515675d376fd304ef3b26efb715ef7f37e3f800813cab8904a1beb7c104671926679515675d376fd304ef3b26efb715ef7f37e3f8845cd23ab67efa3";
    const PATTERN_Q11_RAW: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff";
    const ZEROS_Q5_COMP: &str = "1be703002400a2b1404203";
    const ZEROS_Q5_RAW: &str = "00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000";
    const RAND_Q5_COMP: &str = "1bf301008cd4484d73bb9171b57e25cba103d283a5831a98e7a0434810428a6f0097ea01c7a2c11151000c3fb224974ca728be7eb4e178a4a9add33ddfafc8ee5e9c44217521737d954675e5fcdd439130d64a8f6f35ded2acbefc74247ba7f10e82a8ae7efb0b8132bca3de2f6e6207a6c32915cd0b2f260b064e185b3b5cb3dd9264fa64c7f3c9333be747615095dfbfba4822da52eef62e8f1baac587972a656e549ebf5aa2ad5d7f03801467aff50943e89e61f70733b2fc93c13f05c50dcdc773ba5d105d1dac582e7162e378cbf5cad2db6707414099dbbb3c8bc39a62f6e6268be92b85fba73269aa979f3e1a82b5557bfdebc98e6ef30302d3dc83ce376a60fac6fd3fc2cc09ce46339a8d1f599203";
    const RAND_Q5_RAW: &str = "0b30557a9fc4e90e33587da2c7ec11365b80a5caef14395e83a8cdf2173c6186abd0f51a3f6489aed3f81d42678cb1d6fb20456a8fb4d9fe23486d92b7dc01264b7095badf04294e7398bde2072c51769bc0e50a2f54799ec3e80d32577ca1c6eb10355a7fa4c9ee13385d82a7ccf1163b6085aacff4193e6388add2f71c41668bb0d5fa1f44698eb3d8fd22476c91b6db00254a6f94b9de03284d7297bce1062b50759abfe4092e53789dc2e70c31567ba0c5ea0f34597ea3c8ed12375c81a6cbf0153a5f84a9cef3183d6287acd1f61b40658aafd4f91e43688db2d7fc21466b90b5daff24496e93b8dd02274c7196bbe0052a4f7499bee3082d52779cc1e60b30557a9fc4e90e33587da2c7ec11365b80a5caef14395e83a8cdf2173c6186abd0f51a3f6489aed3f81d42678cb1d6fb20456a8fb4d9fe23486d92b7dc01264b7095badf04294e7398bde2072c51769bc0e50a2f54799ec3e80d32577ca1c6eb10355a7fa4c9ee13385d82a7ccf1163b6085aacff4193e6388add2f71c41668bb0d5fa1f44698eb3d8fd22476c91b6db00254a6f94b9de03284d7297bce1062b50759abfe4092e53789dc2e70c31567ba0c5ea0f34597ea3c8ed12375c81a6cbf0153a5f84a9cef3183d6287acd1f61b40658aafd4f91e43688db2d7fc21466b90b5daff24496e93b8dd02274c7196bbe0052a";
    const TEXT_Q11_COMP: &str = "1b95036004a29ad3c7a81d9f44782661084bf725755bc87dff2f1ccc268b6249475093f1b51b72d6b9793da20b925843a8deae1380e489da7cff41a208109a56f5cd785f4c92288b2c36a1a39a6610cc00c06a1d3ae87dfd16651229169a491a0a62ed850eb7c8747846e11686ec98719c06becf9360bfeeeadc8e6e356455fd4efd133b711bc55223f2425b79d2e47f84a7bce92c11b9e19458fcd1f5e7ff4be97c0f9a64";
    const TEXT_Q11_RAW: &str = "54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a";
    const HTML_Q11_COMP: &str = "1b5b04003c146f0cb3fa333bb854e5881181a9bc2f4b9faaa6c5d420322b349ba7270c4fbf84a1c149b19fb2f4e989491e97a54c82714b119fbd0a6a82c81db0dfef171595bc27df16f897b440299740dd7c8e21ac623311e9aa08cdfa03cc56336be5cb030bd18a259d1974cbf424f04edb1c29d13ae1d9ec93c4c073ae65928bf74659a914135a5ae10e23306f86b185bd8fd333b115e3eaffdfd100";
    const HTML_Q11_RAW: &str = "3c21646f63747970652068746d6c3e3c68746d6c206c616e673d22656e223e3c686561643e3c6d65746120636861727365743d227574662d38223e3c7469746c653e4b494d4941207465737420706167653c2f7469746c653e3c7374796c653e626f64797b6d617267696e3a307d3c2f7374796c653e3c2f686561643e3c626f64793e3c68313e48656c6c6f3c2f68313e3c703e536f6d65203c623e626f6c643c2f623e207465787420616e642061203c6120687265663d2268747470733a2f2f6578616d706c652e636f6d2f3f613d3126616d703b623d32223e6c696e6b3c2f613e2e3c2f703e3c7363726970743e7661722078203d203430202b20323b3c2f7363726970743e3c2f626f64793e3c2f68746d6c3e0a3c21646f63747970652068746d6c3e3c68746d6c206c616e673d22656e223e3c686561643e3c6d65746120636861727365743d227574662d38223e3c7469746c653e4b494d4941207465737420706167653c2f7469746c653e3c7374796c653e626f64797b6d617267696e3a307d3c2f7374796c653e3c2f686561643e3c626f64793e3c68313e48656c6c6f3c2f68313e3c703e536f6d65203c623e626f6c643c2f623e207465787420616e642061203c6120687265663d2268747470733a2f2f6578616d706c652e636f6d2f3f613d3126616d703b623d32223e6c696e6b3c2f613e2e3c2f703e3c7363726970743e7661722078203d203430202b20323b3c2f7363726970743e3c2f626f64793e3c2f68746d6c3e0a3c21646f63747970652068746d6c3e3c68746d6c206c616e673d22656e223e3c686561643e3c6d65746120636861727365743d227574662d38223e3c7469746c653e4b494d4941207465737420706167653c2f7469746c653e3c7374796c653e626f64797b6d617267696e3a307d3c2f7374796c653e3c2f686561643e3c626f64793e3c68313e48656c6c6f3c2f68313e3c703e536f6d65203c623e626f6c643c2f623e207465787420616e642061203c6120687265663d2268747470733a2f2f6578616d706c652e636f6d2f3f613d3126616d703b623d32223e6c696e6b3c2f613e2e3c2f703e3c7363726970743e7661722078203d203430202b20323b3c2f7363726970743e3c2f626f64793e3c2f68746d6c3e0a3c21646f63747970652068746d6c3e3c68746d6c206c616e673d22656e223e3c686561643e3c6d65746120636861727365743d227574662d38223e3c7469746c653e4b494d4941207465737420706167653c2f7469746c653e3c7374796c653e626f64797b6d617267696e3a307d3c2f7374796c653e3c2f686561643e3c626f64793e3c68313e48656c6c6f3c2f68313e3c703e536f6d65203c623e626f6c643c2f623e207465787420616e642061203c6120687265663d2268747470733a2f2f6578616d706c652e636f6d2f3f613d3126616d703b623d32223e6c696e6b3c2f613e2e3c2f703e3c7363726970743e7661722078203d203430202b20323b3c2f7363726970743e3c2f626f64793e3c2f68746d6c3e0a";
    const RAND_Q0_COMP: &str = "8bc3090080aaaaaaea7f5dd7edffaefaf7dc5bdd33aacbdb18ee8a170b0b0b1b1bab7a99511d7cf8f06330188ce34c56d56030180c068339d419918ad2281c16da49f69ee00f09c0fdde6c4f6d56b487a586381b290ac8f3d1e240635ebc8fad8e34172506c4fbd9ea486b517290a3813c1f3d0eccf7d5f64467597a98ab89b2103301c2ffddfe4c6f557694a785ba183b092ae8d3f1c260437e9caf8dae14370526e4dbf9ca684b7152a083a11c3f0d2eecd7f5c66447795ab88ba992301321e2dffdde6c4f7556b487a59a381b290ad0f3d1e2407d5ebc8fad36f5936f18e06820cf478b03f37db539d159961ee26aa22cc44880f07fb77327df10f8e97861b02e3fced7465b8a9b0213fced7c65b4a93829d041ef4ebe41a88ba992300321e2dffdce6c4f7556a487a59a380b290ad0f3c19d7c03b0f7b3d591e6a2e400473d793e5a1ca8efabcd89f6b2f41057a33bf9da084f0b7531561254e0a7c385c1bafc185f1b6d298ebbf4b5d05fd71b936de569a12ec64ac20c84f07ff73bb35d77e96b627d6cb5a4392831c0de4f56479a8b12031cf5e479eed2d7c0fddfedce74576547789aa98bb19220033f1d2ef4ddc937385d196d2a4e0874d097e3a5c185febadc986c2b4f0975315612b8936f60ae26ce428a04f47cb0d8579f17eb63ad25cd418906f67eb23a7427dff06273a2bd2c35c4d54859809100eeff6677a6bb2a33c2d34c5de44ebea195b61427053af8dbe9ca70537142a09dbe1c2f0d36f4d7e5c6d89d7ccdedce6c577546a487b99a280b2912d0e3c1625f7dce5dfa1a7b3d791e5a2ca8ef8bcdb1f6b2d4106723650146bcbbf4b50f870bfd75b931be56da129c14e8e02fa72bc34d0577e96b9d8c950419f0e1ff6e77a6bbaa3322ddccd5445988eee41b487250a281bd9eac0e35172406d8ebc9f2d062417d5e6c8eb597dcc9379ceaaeca8c70375317612542067e389cebafcb8df1b6d296e024bb936f28c34b830dfd71b931de569a12ea64ac20c8800fff73bb33dd557127df60beaf3e27d6cb5a4b92831c0decf56479a8b920d1cf5e4f9687ea4ebe81a200231edcefcdee5477456684bb99aa082b1132e0c3e15c7fcd9d7cedd270536182bf9dbe0c2f1536f4c7e5da785b694ad05dfa5a155116622480c783f9beda9c582f6b0d490e723490bbf435eb63ed25a941ce468a02f47870bf37db53dd15996177e96b342538c9d0415f4e97861b0a13fced746578a9b021eee41bd2e1c3ffdc6e4d77556684bb99ab88321123013ceecdf7d5e644ddc937682c48f4b3d791e5a1c682f8bc581f6b2d490d72365014a0c783b9936fc04c840cf8b03fd75f931be56da529c14e860efa72bc34dc50187727dfb0a53425d8c95041900e1ff6e7766bbaa33223dccd5445948918e14ebe968d1c0de4f56879a8b120decf5e47968b1a0be2f3ec2e7d4d67456698bb89aa08331122e0c3fe5c6f4d6e94b7c55dfa1a6e2a6cc88ff3b5f196d2a4602743057e3a7cd89fabbbf4b53db539d15e961a926ce42820af47cb038d05f17e3677f20d92839c0d14f9e8f1607eafb6a73a2bd2c3dc4d548598891001efeee41ba082be1c2f0d3614c6f9dbe8ca705361427e9caf8db69426053bdcc9374c0b7733551166224600b8df9befa9cd8af6b2d4106723470179ba936f8801f179b63ed25a921ce468a0c8478f03f37bb53dd159911ee67227df203bcadb42538c9d0c15f4e97869b0213fcedf46578a9b0a13f2ed4ebe0017f6e77a6bb2a3322ddcc5544598891001a044529ffa27f3e2fd6c75a4b9a83120decfd6474ae4d8a7fe690244c0bbfd99de9aec284f0b4d3176921219fbd43f539c14ec6028c74f870bfb75bd35d95122074ddd7bd4d74fa8eb15e736f5e50ceeadbde2dca6be7ac5e923eaeba7d1f58a739bfaea15e736f5d52b4e6f555faf7013f7b3c5f58a739bfaea15e736f5d52bce6deaab579c7ea9be7e1a5daf38b7a9af5e716e535fbde2dca6be7ac5f933437df58a739bfaea15e736f5d52bce6deaab579c3f99eaab579cee5bf37a45af38335f1b5dcdebc55e71c6bf7bcdebe5beceb7ade6f5d3acbe56ea7cab35af953adf6acdabaff36dab79fd34abaf953a9f7fd4bc2eafd4f9bcb3e675b9aff36dab79f575be6d35af9f1af5b552e75bad79add4f9566b5e2b75bed59a575fe7f3f49ad72b7e9ad5d74a9d6fb5e6b552e7f3bd9ad7e5beceb7ade6d5d7f9b6d5bc1e5b7d0d";
    const RAND_Q0_RAW: &str = "0077ef66de56cd45bc34ac239b128a0279f168e058cf47be36ae259d148c047bf36ae25ad149c138b0279f178e067df56de45cd34bc33ab229a11990087ff76fe65ed54dc53cb42ba31b920a82f971e860d84fc73eb62ea51d940c84fb73ea62da51c940b830a71f960e86fd75ec64dc53cb43ba32a921991088ff77ef66de55cd45bc34ab239b128a0179f168e057cf47be36ad259d148c047bf36ae25ad149c038b0279f168e067df56ce45cd34bc23ab229a11890087ff76ee65ed54dc53cb42ba31b920a81f971e860d74fc73eb62da51d940c83fb73ea62d951c940b82fa71f960e86fd75ec64dc53cb42ba32a921981088ff77ee66de55cd44bc34ab239a128a0179f068e057cf47be36ad259d148c037bf36ae259d149c038af279f168e057df56ce45bd34bc23ab129a11890087ff76ee65ed54dc43cb42ba31a920a81f970e860d74fc63eb62da51c940c83fb73ea62d951c940b82fa71f960e85fd75ec64db53cb42ba31a921981087ff77ee66dd55cd44bc34ab239a128a0179f068e057cf46be36ad259c148c037bf26ae259d148c038af279e168e057df56ce45bd34bc23ab129a11890077ff76ee65dd54dc43cb32ba31a920981f970e85fd74fc63eb62da51c940c83fb72ea62d951c840b82fa71e960e85fd74ec64db53ca42ba31a920981087ff77ee66dd55cd44bc33ab239a12890179f068df57cf46be35ad259c148b037bf26ae159d148c038af279e168e057df46ce45bd34ac23ab129a01890077ff66ee65dd54cc43cb32ba21a920981f970e85fd74fc63eb52da51c940b83fb72ea61d951c840b72fa71e960d85fd74ec63db53ca42ba31a920981087ff76ee66dd55cc44bc33ab229a12890178f068df57ce46be35ad259c148b037bf26ae159d148c037af279e168d057df46ce35bd34ac239b129a0188f077ff66ee65dd54cc43cb32ba21a920981f870e85fd74ec63eb52da41c940b83fa72ea61d950c840b72fa71e960d85fd74ec63db53ca42b931a920980f87ff76ee65dd55cc44bb33ab229a11890178f068df57ce46be35ad249c148b037af26ae159d048c037af269e168d057cf46ce35bd24ac239b129a0188f077ff66ee55dd54cc43bb32ba21a910981f870e75fd74ec63db52da41c930b83fa72ea61d950c840b72fa61e960d85fc74ec63db52ca42b931a820980f87fe76ee65dd54cc44bb33ab229a11890178f067df57ce46bd35ad249c138b037af269e159d048bf37af269e158d057cf46ce35bd24ac239b128a0188f077ef66ee55dd44cc43bb32aa21a910980f870e75fd64ec63db52da41c930b83fa72e961d950c83fb72fa61e950d85fc74eb63db52ca41b931a820980f87fe76ee65dd54cc44bb33aa229a11890078f067df56ce46bd35ac249c138b027af269e159d048bf37af269e158d057cf46be35bd24ac139b128a0178f077ef66de55dd44cc33bb32aa21a910980f870e75fd64ec63db52ca41c930b82fa72e961d850c83fb72ea61e950d84fc74eb63db52ca41b931a820970f87fe76ed65dd54cc43bb33aa229911890078ef67df56ce45bd35ac249c138b027af269e158d048bf37ae269e158d047cf46be35ad24ac139b028a0178f067ef66de55dd44cc33bb32aa219910980f86fe75fd64ec53db52ca41b930b82fa71e961d850c73fb72ea61e950d84fc74eb63da52ca41b930a820970f86fe76ed65dc54cc43bb32aa229911880078ef67df56ce45bd35ac249b138b027af169e158d047bf37ae269d158d047cf36be35ad24ac139b028a0178f067ef66de55cd44cc33bb22aa219910880f86fe75ed64ec53db42ca41b930b82fa71e961d850c73fb72ea61d950d84fc73eb63da52c941b930a81f970f86fe75ed65dc54cc43bb32aa229911880078ef67de56ce45bd34ac249b138a027af169e058d047bf36ae269d158d047cf36be35ad249c139b0289f178f067ef56de55cd44bc33bb22aa119910880f76fe75ed64ec53db42ca41b930a82fa71e960d850c73fb62ea61d950c84fc73eb62da52c941b830a81f970f86fe75ed65dc54cb43bb32aa219911880077ef67de56cd45bd34ac239b138a0279f169e058d047bf36ae269d158c047cf36be25ad249c138b0289f178e067ef56de45cd44bc33ab22aa119910880f76fe75ed64dc53db42ca31b930a82f971e960d84fc73fb62ea51d950c84fb73eb62da52c941b830a81f970e86fe75ed64dc54cb43ba32aa219910880077ef66de56cd45bd34ac239b138a0279f169e058cf47bf36ae259d158c047bf36be25ad149c138b0279f178e067ef56de45cd44bc33ab22aa119900880f76fe65ed64dc53cb42ca31b920a82f971e860d84fc73fb62ea51d950c84fb73eb62da51c941b830a71f970e86fd75ed64dc53cb43ba32a9219910880077ef66de56cd45bc34ac239b128a0279f168e058cf47be36ae259d148c047bf36ae25ad149c138b0279f178e067df56de45cd34bc33ab229a11990087ff76fe65ed54dc53cb42ba31b920a82f971e860d84fc73eb62ea51d940c84fb73ea62da51c940b830a71f960e86fd75ec64dc53cb43ba32a921991088ff77ef66de55cd45bc34ab239b128a0179f168e057cf47be36ad259d148c047bf36ae25ad149c038b0279f168e067df56ce45cd34bc23ab229a11890087ff76fe65ed54dc53cb42ba31b920a81f971e860d74fc73eb62da51d940c83fb73ea62d951c940b830a71f960e86fd75ec64dc53cb42ba32a921981088ff77ee66de55cd44bc34ab239a128a0179f168e057cf47be36ad259d148c037bf36ae259d149c038af279f168e057df56ce45bd34bc23ab229a11890087ff76ee65ed54dc43cb42ba31a920a81f970e860d74fc63eb62da51c940c83fb73ea62d951c940b82fa71f960e85fd75ec64db53cb42ba31a921981087ff77ee66dd55cd44bc34ab239a128a0179f068e057cf46be36ad259c148c037bf26ae259d148c038af279e168e057df56ce45bd34bc23ab129a11890077ff76ee65dd54dc43cb32ba31a920981f970e85fd74fc63eb62da51c940c83fb72ea62d951c840b82fa71e960e85fd74ec64db53ca42ba31a921981087ff77ee66dd55cd44bc33ab239a12890179f068df57cf46be35ad259c148b037bf26ae259d148c038af279e168e057df46ce45bd34ac23ab129a01890077ff66ee65dd54cc43cb32ba31a920981f970e85fd74fc63eb52da51c940b83fb72ea61d951c840b72fa71e960d85fd74ec64db53ca42ba31a920981087ff76ee66dd55cc44bc33ab229a12890178f068df57ce46be35ad259c148b037bf26ae159d148c037af279e168d057df46ce35bd34ac239b129a0188f077ff66ee65dd54cc43cb32ba21a920981f870e85fd74ec63eb52da41c940b83fa72ea61d950c840b72fa71e960d85fd74ec63db53ca42b931a920980f87ff76ee65dd55cc44bb33ab229a11890178f068df57ce46be35ad249c148b037af26ae159d048c037af269e168d057cf46ce35bd24ac239b129a0188f077ff66ee55dd54cc43bb32ba21a910981f870e75fd74ec63db52da41c940b83fa72ea61d950c840b72fa61e960d85fc74ec63db52ca42b931a820980f87fe76ee65dd55cc44bb33ab229a11890178f067df57ce46bd35ad249c138b037af269e159d048bf37af269e168d057cf46ce35bd24ac239b128a0188f077ef66ee55dd44cc43bb32aa21a910980f870e75fd74ec63db52da41c930b83fa72e961d950c83fb72fa61e950d85fc74eb63db52ca41b931a820980f87fe76ee65dd54cc44bb33aa229a11890078f067df56ce46bd35ac249c138b027af269e159d048bf37af269e158d057cf46be35bd24ac139b128a0178f077ef66de55dd44cc33bb32aa21a910980f870e75fd64ec63db52ca41c930b82fa72e961d850c83fb72ea61e950d84fc74eb63db52ca41b931a820970f87fe76ed65dd54cc43bb33aa229911890078ef67df56ce46bd35ac249c138b027af269e158d048bf37ae269e158d047cf46be35ad24ac139b028a0178f077ef66de55dd44cc33bb32aa219910980f86fe75fd64ec53db52ca41b930b82fa71e961d850c83fb72ea61e950d84fc74eb63da52ca41b930a820970f86fe76ed65dc54cc43bb32aa229911890078ef67df56ce45bd35ac249b138b027af169e158d047bf37ae269d158d047cf36be35ad24ac139b028a0178f067ef66de55cd44cc33bb22aa219910880f86fe75ed64ec53db42ca41b930b82fa71e961d850c73fb72ea61d950d84fc73eb63da52c941b930a81f970f86fe75ed65dc54cc43bb32aa229911880078ef67de56ce45bd34ac249b138a027af169e058d047bf36ae269d158d047cf36be35ad249c139b0289f178f067ef56de55cd44bc33bb22aa119910880f76fe75ed64ec53db42ca41b930a82fa71e960d850c73fb62ea61d950c84fc73eb62da52c941b930a81f970f86fe75ed65dc54cb43bb32aa219911880077ef67de56cd45bd34ac239b138a027af169e058d047bf36ae269d158c047cf36be25ad249c138b0289f178e067ef56de45cd44bc33bb22aa119910880f76fe75ed64dc53db42ca31b930a82f971e960d84fc73fb62ea51d950c84fc73eb62da52c941b830a81f970e86fe75ed64dc54cb43ba32aa219910880077ef66de56cd45bd34ac239b138a0279f169e058cf47bf36ae259d158c047bf36be25ad149c138b0279f178e067ef56de45cd44bc33ab22aa119900880f76fe65ed64dc53cb42ca31b920a82f971e860d84fc73fb62ea51d950c84fb73eb62da51c941b830a71f970e86fd75ed64dc53cb43ba32a9219910880077ef66de56cd45bc34ac239b128a0279f168e058cf47be36ae259d148c047bf36be25ad149c138b0279f178e067df56de45cd34bc33ab229a11990087ff76fe65ed54dc53cb42ca31b920a82f971e860d84fc73eb62ea51d940c84fb73ea62da51c940b830a71f960e86fd75ed64dc53cb43ba32a921991088ff77ef66de55cd45bc34ab239b128a0179f168e057cf47be36ae259d148c047bf36ae25ad149c038b0279f168e067df56ce45cd34bc23ab229a11890087ff76fe65ed54dc53cb42ba31b920a81f971e860d74fc73eb62da51d940c83fb73ea62d951c940b830a71f960e86fd75ec64dc53cb42ba32a921981088ff77ee66de55cd44bc34ab239a128a0179f168e057cf47be36ad259d148c037bf36ae259d149c038af279f168e057df56ce45bd34bc23ab229a11890087ff76ee65ed54dc43cb42ba31a920a81f970e860d74fc63eb62da51c940c83fb73ea62d951c940b82fa71f960e85fd75ec64db53cb42ba31a921981087ff77ee66de55cd44bc34ab239a128a0179f068e057cf46be36ad259c148c037bf26ae259d148c038af279f168e057df56ce45bd34bc23ab129a11890077ff76ee65dd54dc43cb32ba31a920981f970e860d74fc63eb62da51c940c83fb72ea62d951c840b82fa71e960e85fd74ec64db53ca42ba31a921981087ff77ee66dd55cd44bc33ab239a12890179f068df57cf46be35ad259c148b037bf26ae259d148c038af279e168e057df46ce45bd34ac23ab129a01890077ff66ee65dd54cc43cb32ba31a920981f970e85fd74fc63eb52da51c940b83fb72ea61d951c840b72fa71e960d85fd74ec64db53ca42ba31a920981087ff76ee66dd55cc44bc33ab229a12890178f068df57ce46be35ad259c148b037bf26ae159d148c037af279e168d057df46ce35bd34ac239b129a01890077ff66ee65dd54cc43cb32ba21a920981f870e85fd74ec63eb52da41c940b83fa72ea61d951c840b72fa71e960d85fd74ec63db53ca42b931a920980f87ff76ee65dd55cc44bb33ab229a12890178f068df57ce46be35ad249c148b037af26ae159d048c037af269e168d057cf46ce35bd34ac239b129a0188f077ff66ee55dd54cc43bb32ba21a910981f870e75fd74ec63db52da41c940b83fa72ea61d950c840b72fa61e960d85fc74ec63db52ca42b931a820980f87fe76ee65dd55cc44bb33ab229a11890178f067df57ce46bd35ad249c138b037af269e159d048bf37af269e168d057cf46ce35bd24ac239b128a0188f077ef66ee55dd44cc43bb32aa21a910980f870e75fd74ec63db52da41c930b83fa72e961d950c83fb72fa61e950d85fc74eb63db52ca42b931a820980f87fe76ee65dd54cc44bb33aa229a11890078f067df56ce46bd35ac249c138b037af269e159d048bf37af269e158d057cf46be35bd24ac139b128a0178f077ef66de55dd44cc43bb32aa21a910980f870e75fd64ec63db52ca41c930b82fa72e961d850c83fb72ea61e950d85fc74eb63db52ca41b931a820970f87fe76ed65dd54cc43bb33aa229911890078ef67df56ce46bd35ac249c138b027af269e158d048bf37ae269e158d047cf46be35ad24ac139b028a0178f077ef66de55dd44cc33bb32aa219910980f86fe75fd64ec53db52ca41b930b82fa71e961d850c83fb72ea61e950d84fc74eb63da52ca41b930a820970f86fe76ed65dc54cc43bb32aa229911890078ef67df56ce45bd35ac249b138b027af169e158d047bf37ae269d158d047cf36be35ad24ac139b028a0178f067ef66de55cd44cc33bb22aa219910880f86fe75ed64ec53db52ca41b930b82fa71e961d850c73fb72ea61d950d84fc73eb63da52c941b930a81f970f86fe76ed65dc54cc43bb32aa229911880078ef67de56ce45bd34ac249b138a027af169e058d047bf37ae269d158d047cf36be35ad249c139b0289f178f067ef56de55cd44bc33bb22aa119910880f86fe75ed64ec53db42ca41b930a82fa71e960d850c73fb62ea61d950c84fc73eb62da52c941b930a81f970f86fe75ed65dc54cb43bb32aa219911880077ef67de56cd45bd34ac239b138a027af169e058d047bf36ae269d158c047cf36be25ad249c138b0289f178e067ef56de45cd44bc33bb22aa119910880f76fe75ed64dc53db42ca31b93";
    const TEXT_LGWIN10_COMP: &str = "a1784c002310d59c3e46edf824c233094358ba2fa9db42eefb7fe1603659144b3a829a8cafddd083cecdeb115d90c41a42f5769d00244fd4e6fb0f124580d0b4aa6fc6fb6292445964b1091dd5348360060056ebd041efebb7289348b1d04cd250106b2f74b845a6c3330ab73064c78ce334f07d9e04fb7557e77674ab21abea77ea9fd889db28961a9117daca9326ff233ce54d6789c80da7c4e28fae3fff5f4ae7630000689201";
    const TEXT_LGWIN10_RAW: &str = "54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a";
    const BIG_Q9_COMP: &str = "1bb7470004829cd3cfa83fdf45f83108937011d71d30f7efd476e8d696544bd26f811e2f1a58e2b1e416949eb10c42f3576cc5b77fb0c47c8b6acab1c09513499f572de5601b0f8c77995c664ce905b7cbe3b2216e91141b48b1ae5cc1c1b5b50db80d2fbdad71c1b76fbb3fa2e25a4b2d44244238cc32f6af47f4209d6f49846dbd1a4e6375992b0e4d6f9bb2cb62409d5a1aab6d3cd80bfdfb6815d24b2bf01ce734698af060b61a4882107412034426588ecba28f882b3a3b75f0dfa4ca66fce57f201f00b1a206";
    const BIG_Q9_RAW: &str = "54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a";
    const MIXED_Q11_COMP: &str = "1b6316602e8ec7f5b72486f20917862eb6d929e9af03a1bb4f1411db7cd8b6b5896abf83f342ee3bc5c17925e71107a1c23142de2b2d77c0dcffffb5bd04595bd45a40794561ea0163e4906ef3393b3a0423b6a98342be23f37106e036f03bba0a0000224c28e3422a6dacf321a65c6aeb63ae7deefb0892a21996e30551921555d30dd3b21d77b73f1c4fe7cbf576f7fc208ce224cdf2a2aceaa6edfa619ce665dd1ecfd7fbf3fdfd0104232886132445332cc70ba2242baaa61ba6653baee7076114276996176555376dd70fe3342febb61fe7753feff7038830a18c0ba9b4b1ce076114276996176555376dd70fe3342febb61fe7753feff78358d43cb27af63e00d14edb8d332992e266d5308741610cb7fa57089b04875f500402b2013c31b7610487028c44b52e3a6834731a4683f80c34dbe0868c514fdaa2d09a82ca9ccf01bab028637686d1c047b7d2917d3396997413264bf312f94f6c2765540346cb5ce804cffac99f649e7c87ca32e0da449508f85a3dbfdcbe94d363232103";
    const MIXED_Q11_RAW: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a54686520717569636b2062726f776e20666f78206a756d7073206f76657220746865206c617a7920646f672e204b494d4941206973206120636c65616e2d726f6f6d2062726f7773657220636f7265207772697474656e20696e20527573742e204974207061727365732048544d4c2c206275696c6473206120444f4d2c20636865636b732063657274696669636174657320616e64206465636f6d707265737365732042726f746c692073747265616d732072656365697665642066726f6d2077656220736572766572732e205374617469632064696374696f6e61727920776f72647320737563682061732074686520616e64206f6620746865206d616b6520636f6d7072657373696f6e206f6620456e676c6973682074657874206e6f7469636561626c7920736d616c6c65722e0a";

    #[test]
    fn brotli_vectors() {
        assert_eq!(brotli_decompress(&unhex(EMPTY_COMP), 1 << 20).unwrap(), unhex(EMPTY_RAW), "EMPTY");
        assert_eq!(brotli_decompress(&unhex(HELLO_Q5_COMP), 1 << 20).unwrap(), unhex(HELLO_Q5_RAW), "HELLO_Q5");
        assert_eq!(brotli_decompress(&unhex(HELLO_Q11_COMP), 1 << 20).unwrap(), unhex(HELLO_Q11_RAW), "HELLO_Q11");
        assert_eq!(brotli_decompress(&unhex(JSON_Q11_COMP), 1 << 20).unwrap(), unhex(JSON_Q11_RAW), "JSON_Q11");
        assert_eq!(brotli_decompress(&unhex(PATTERN_Q11_COMP), 1 << 20).unwrap(), unhex(PATTERN_Q11_RAW), "PATTERN_Q11");
        assert_eq!(brotli_decompress(&unhex(ZEROS_Q5_COMP), 1 << 20).unwrap(), unhex(ZEROS_Q5_RAW), "ZEROS_Q5");
        assert_eq!(brotli_decompress(&unhex(RAND_Q5_COMP), 1 << 20).unwrap(), unhex(RAND_Q5_RAW), "RAND_Q5");
        assert_eq!(brotli_decompress(&unhex(TEXT_Q11_COMP), 1 << 20).unwrap(), unhex(TEXT_Q11_RAW), "TEXT_Q11");
        assert_eq!(brotli_decompress(&unhex(HTML_Q11_COMP), 1 << 20).unwrap(), unhex(HTML_Q11_RAW), "HTML_Q11");
        assert_eq!(brotli_decompress(&unhex(RAND_Q0_COMP), 1 << 20).unwrap(), unhex(RAND_Q0_RAW), "RAND_Q0");
        assert_eq!(brotli_decompress(&unhex(TEXT_LGWIN10_COMP), 1 << 20).unwrap(), unhex(TEXT_LGWIN10_RAW), "TEXT_LGWIN10");
        assert_eq!(brotli_decompress(&unhex(BIG_Q9_COMP), 1 << 20).unwrap(), unhex(BIG_Q9_RAW), "BIG_Q9");
        assert_eq!(brotli_decompress(&unhex(MIXED_Q11_COMP), 1 << 20).unwrap(), unhex(MIXED_Q11_RAW), "MIXED_Q11");
    }

    #[test]
    fn invalid_inputs() {
        assert!(brotli_decompress(&[], 1 << 20).is_err());
        // WBITS pattern 0010001 is reserved (RFC 7932 section 9.1):
        // bits read LSB-first are 1,0,0,0,1,0,0 -> invalid.
        assert!(brotli_decompress(&[0x11, 0xff, 0xff], 1 << 20).is_err());
        assert!(brotli_decompress(&[0xff; 32], 1 << 20).is_err());
        // Output cap is enforced.
        assert!(brotli_decompress(&unhex(HELLO_Q11_COMP), 4).is_err());
    }

    #[test]
    fn truncated_and_corrupt_streams_do_not_panic() {
        let comp = unhex(TEXT_Q11_COMP);
        for i in 0..comp.len() {
            let _ = brotli_decompress(&comp[..i], 1 << 20);
        }
        let mut state = 0x1234_5678u32;
        for _ in 0..200 {
            let mut v = comp.clone();
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            let pos = (state % v.len() as u32) as usize;
            v[pos] ^= (state >> 16) as u8;
            let _ = brotli_decompress(&v, 1 << 20);
        }
    }

    #[test]
    fn parse_response_decodes_br() {
        let comp = unhex(HELLO_Q11_COMP);
        let mut raw = format!(
            "HTTP/1.1 200 OK\r\nContent-Encoding: br\r\nContent-Length: {}\r\n\r\n",
            comp.len()
        )
        .into_bytes();
        raw.extend_from_slice(&comp);
        let (_status, _headers, body) = crate::parse_response(&raw).unwrap();
        assert_eq!(body, b"hello world, hello brotli world!");
    }
}

