//! Cryptographic primitives for the TLS 1.3 client, implemented
//! from the public specifications: FIPS 180-4 (SHA-256), RFC 2104
//! (HMAC), RFC 5869 (HKDF), RFC 7748 (X25519), RFC 8439
//! (ChaCha20-Poly1305). No external dependencies.

/// SHA-256 round constants (fractional parts of cube roots of the
/// first 64 primes).
const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const SHA256_H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = SHA256_H0;
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut key_block = [0u8; 64];
    if key.len() > 64 {
        let hashed = sha256(key);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut inner: Vec<u8> = Vec::with_capacity(64 + data.len());
    let mut outer_pad: Vec<u8> = Vec::with_capacity(64 + 32);
    for i in 0..64 {
        inner.push(key_block[i] ^ 0x36);
        outer_pad.push(key_block[i] ^ 0x5c);
    }
    inner.extend_from_slice(data);
    let inner_hash = sha256(&inner);
    outer_pad.extend_from_slice(&inner_hash);
    sha256(&outer_pad)
}

/// RFC 5869 HKDF-SHA256 extract.
pub fn hkdf_extract(salt: &[u8], ikm: &[u8]) -> [u8; 32] {
    let zero_salt = [0u8; 32];
    let salt = if salt.is_empty() { &zero_salt[..] } else { salt };
    hmac_sha256(salt, ikm)
}

/// RFC 5869 HKDF-SHA256 expand.
pub fn hkdf_expand(prk: &[u8; 32], info: &[u8], out_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(out_len);
    let mut previous: Vec<u8> = Vec::new();
    let mut counter: u8 = 1;
    while out.len() < out_len {
        let mut input = previous.clone();
        input.extend_from_slice(info);
        input.push(counter);
        let block = hmac_sha256(prk, &input);
        out.extend_from_slice(&block);
        previous = block.to_vec();
        counter = counter.wrapping_add(1);
    }
    out.truncate(out_len);
    out
}

/// RFC 8446 HKDF-Expand-Label with the "tls13 " prefix.
pub fn hkdf_expand_label(secret: &[u8; 32], label: &str, context: &[u8], out_len: usize) -> Vec<u8> {
    let mut full_label = Vec::with_capacity(6 + label.len());
    full_label.extend_from_slice(b"tls13 ");
    full_label.extend_from_slice(label.as_bytes());
    let mut info = Vec::with_capacity(2 + 1 + full_label.len() + 1 + context.len());
    info.extend_from_slice(&(out_len as u16).to_be_bytes());
    info.push(full_label.len() as u8);
    info.extend_from_slice(&full_label);
    info.push(context.len() as u8);
    info.extend_from_slice(context);
    hkdf_expand(secret, &info, out_len)
}

// ---------- X25519 (RFC 7748) over GF(2^255 - 19) ----------

/// 4x64-bit little-endian field element, always fully reduced.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fe([u64; 4]);

impl Fe {
    fn zero() -> Fe {
        Fe([0; 4])
    }
    fn one() -> Fe {
        Fe([1, 0, 0, 0])
    }
    fn from_u64(x: u64) -> Fe {
        Fe([x, 0, 0, 0])
    }
    fn from_bytes(b: &[u8; 32]) -> Fe {
        let mut limbs = [0u64; 4];
        for i in 0..4 {
            limbs[i] = u64::from_le_bytes([
                b[i * 8],
                b[i * 8 + 1],
                b[i * 8 + 2],
                b[i * 8 + 3],
                b[i * 8 + 4],
                b[i * 8 + 5],
                b[i * 8 + 6],
                b[i * 8 + 7],
            ]);
        }
        limbs[3] &= 0x7fff_ffff_ffff_ffff;
        Fe(limbs).reduce()
    }
    fn to_bytes(&self) -> [u8; 32] {
        let r = self.reduce();
        let mut out = [0u8; 32];
        for i in 0..4 {
            out[i * 8..i * 8 + 8].copy_from_slice(&r.0[i].to_le_bytes());
        }
        out
    }
    /// Fully reduces modulo 2^255 - 19. The input limbs may be
    /// unreduced (each up to 2^64 - 1, value < 2^260).
    fn reduce(&self) -> Fe {
        let mut v: [u128; 4] = [
            self.0[0] as u128,
            self.0[1] as u128,
            self.0[2] as u128,
            self.0[3] as u128,
        ];
        // Fold bits at or above 2^255: 2^255 == 19 (mod p), so the
        // excess of limb 3 above 63 bits re-enters scaled by 19.
        for _ in 0..4 {
            let excess = v[3] >> 63;
            if excess == 0 {
                break;
            }
            v[3] &= 0x7fff_ffff_ffff_ffff;
            // 2^255 == 19 (mod p): the excess re-enters at limb 0.
            v[0] += excess * 19;
        }
        // Propagate carries between limbs.
        let mut limbs = [0u64; 4];
        let mut carry: u128 = 0;
        for i in 0..4 {
            let a = v[i] + carry;
            limbs[i] = a as u64;
            carry = a >> 64;
        }
        let mut result = Fe(limbs);
        if carry > 0 {
            // 2^256 == 38 (mod p).
            let mut l2 = result.0;
            let a = l2[0] as u128 + carry * 38;
            l2[0] = a as u64;
            let mut c2 = a >> 64;
            for limb in l2.iter_mut().skip(1) {
                let a = *limb as u128 + c2;
                *limb = a as u64;
                c2 = a >> 64;
            }
            result = Fe(l2).reduce();
        } else {
            // Conditional subtraction of p until below p.
            let p = Fe([
                0xffff_ffff_ffff_ffed,
                0xffff_ffff_ffff_ffff,
                0xffff_ffff_ffff_ffff,
                0x7fff_ffff_ffff_ffff,
            ]);
            loop {
                let (diff, borrow) = result.sub_raw(&p);
                if borrow == 0 {
                    result = diff;
                } else {
                    break;
                }
            }
        }
        result
    }
    fn sub_raw(&self, other: &Fe) -> (Fe, u64) {
        let mut out = [0u64; 4];
        let mut borrow: i128 = 0;
        for i in 0..4 {
            let v = self.0[i] as i128 - other.0[i] as i128 - borrow;
            if v < 0 {
                out[i] = (v + (1i128 << 64)) as u64;
                borrow = 1;
            } else {
                out[i] = v as u64;
                borrow = 0;
            }
        }
        (Fe(out), borrow as u64)
    }
    fn add(&self, other: &Fe) -> Fe {
        let mut out = [0u64; 4];
        let mut carry: u128 = 0;
        for i in 0..4 {
            let a = self.0[i] as u128 + other.0[i] as u128 + carry;
            out[i] = a as u64;
            carry = a >> 64;
        }
        // carry into bit 256 -> fold *38 (2^256 == 38)
        let mut wide = [0u64; 5];
        wide[..4].copy_from_slice(&out);
        wide[4] = carry as u64;
        Fe([
            wide[0],
            wide[1],
            wide[2],
            wide[3],
        ])
        .reduce_wide(carry as u128 * 38)
    }
    fn reduce_wide(&self, extra_high: u128) -> Fe {
        let mut limbs = self.0;
        let mut carry: u128 = extra_high;
        for i in 0..4 {
            let a = limbs[i] as u128 + (carry & 0xffff_ffff_ffff_ffff);
            limbs[i] = a as u64;
            carry = (carry >> 64) + (a >> 64);
        }
        Fe(limbs).reduce()
    }
    fn sub(&self, other: &Fe) -> Fe {
        // self + 2p - other, then reduce.
        let two_p = Fe([
            0xffff_ffff_ffff_ffda,
            0xffff_ffff_ffff_ffff,
            0xffff_ffff_ffff_ffff,
            0xffff_ffff_ffff_ffff,
        ]);
        let mut out = [0u64; 4];
        let mut carry: u128 = 0;
        for i in 0..4 {
            let a = self.0[i] as u128 + two_p.0[i] as u128 + carry;
            out[i] = a as u64;
            carry = a >> 64;
        }
        let mut diff = [0u64; 4];
        let mut borrow: u64 = 0;
        for i in 0..4 {
            let (v1, b1) = out[i].overflowing_sub(other.0[i]);
            let (v2, b2) = v1.overflowing_sub(borrow);
            diff[i] = v2;
            borrow = (b1 || b2) as u64;
        }
        // The addition may have produced a bit-256 carry and the
        // subtraction a final borrow; both are multiples of
        // 2^256 == 38 (mod p) and must be folded back in.
        let adj: i128 = (carry as i128 - borrow as i128) * 38;
        if adj > 0 {
            Fe(diff).reduce_wide(adj as u128)
        } else if adj < 0 {
            let mut d = diff;
            let mut rest: i128 = -adj;
            for limb in d.iter_mut() {
                let cur = *limb as i128 - rest;
                *limb = cur as u64;
                rest = if cur < 0 { 1 } else { 0 };
            }
            Fe(d).reduce()
        } else {
            Fe(diff).reduce()
        }
    }
    fn mul(&self, other: &Fe) -> Fe {
        // Schoolbook into 8 limbs.
        let mut prod = [0u64; 8];
        for i in 0..4 {
            let mut carry: u128 = 0;
            for j in 0..4 {
                let a = self.0[i] as u128 * other.0[j] as u128 + prod[i + j] as u128 + carry;
                prod[i + j] = a as u64;
                carry = a >> 64;
            }
            prod[i + 4] = carry as u64;
        }
        // Fold high half: 2^256 == 38 (mod p).
        let mut limbs = [0u64; 4];
        let mut carry: u128 = 0;
        for i in 0..4 {
            let a = prod[i] as u128 + prod[i + 4] as u128 * 38 + carry;
            limbs[i] = a as u64;
            carry = a >> 64;
        }
        let mut fe = Fe(limbs).reduce_wide(carry * 38);
        fe = fe.reduce();
        fe
    }
    fn sqr(&self) -> Fe {
        self.mul(self)
    }
    fn inv(&self) -> Fe {
        // p - 2 = 2^255 - 21, square-and-multiply from the top bit.
        let mut result = Fe::one();
        // exponent bits of 2^255-21: bits 254..=1 set except bit patterns;
        // iterate bits 254 down to 0 of (p-2).
        let exp: [u64; 4] = [
            0xffff_ffff_ffff_ffeb,
            0xffff_ffff_ffff_ffff,
            0xffff_ffff_ffff_ffff,
            0x7fff_ffff_ffff_ffff,
        ];
        for bit in (0..255).rev() {
            result = result.sqr();
            if (exp[bit / 64] >> (bit % 64)) & 1 == 1 {
                result = result.mul(self);
            }
        }
        result
    }
    fn cswap(&mut self, other: &mut Fe, swap: bool) {
        if swap {
            std::mem::swap(self, other);
        }
    }
}

fn fe_dbl(x: &Fe, z: &Fe) -> (Fe, Fe) {
    let a24 = Fe::from_u64(121665);
    let a = x.add(z);
    let aa = a.sqr();
    let b = x.sub(z);
    let bb = b.sqr();
    let e = aa.sub(&bb);
    let nx = aa.mul(&bb);
    let nz = e.mul(&aa.add(&e.mul(&a24)));
    (nx, nz)
}

fn fe_diff_add(xm: &Fe, zm: &Fe, xn: &Fe, zn: &Fe, x1: &Fe) -> (Fe, Fe) {
    let ap = xm.sub(zm).mul(&xn.add(zn));
    let bp = xm.add(zm).mul(&xn.sub(zn));
    let nx = ap.add(&bp).sqr();
    let nz = x1.mul(&ap.sub(&bp).sqr());
    (nx, nz)
}

/// RFC 7748 X25519 function (Montgomery ladder). Note: this
/// implementation branches on scalar bits and is therefore not
/// constant-time; it is used only for ephemeral TLS keys.
pub fn x25519(scalar: &[u8; 32], point: &[u8; 32]) -> [u8; 32] {
    let mut k = *scalar;
    k[0] &= 248;
    k[31] &= 127;
    k[31] |= 64;
    let x1 = Fe::from_bytes(point);
    let (mut x2, mut z2) = (Fe::one(), Fe::zero());
    let (mut x3, mut z3) = (x1, Fe::one());
    for t in (0..255).rev() {
        let bit = (k[t / 8] >> (t % 8)) & 1;
        if bit == 1 {
            let (nx, nz) = fe_diff_add(&x2, &z2, &x3, &z3, &x1);
            x2 = nx;
            z2 = nz;
            let (dx, dz) = fe_dbl(&x3, &z3);
            x3 = dx;
            z3 = dz;
        } else {
            let (nx, nz) = fe_diff_add(&x2, &z2, &x3, &z3, &x1);
            x3 = nx;
            z3 = nz;
            let (dx, dz) = fe_dbl(&x2, &z2);
            x2 = dx;
            z2 = dz;
        }
    }
    x2.mul(&z2.inv()).to_bytes()
}

/// X25519 base-point multiplication (generates the public key).
pub fn x25519_base(scalar: &[u8; 32]) -> [u8; 32] {
    let mut base = [0u8; 32];
    base[0] = 9;
    x25519(scalar, &base)
}

// ---------- ChaCha20 (RFC 8439) ----------

fn quarter_round(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    s[a] = s[a].wrapping_add(s[b]);
    s[d] ^= s[a];
    s[d] = s[d].rotate_left(16);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] ^= s[c];
    s[b] = s[b].rotate_left(12);
    s[a] = s[a].wrapping_add(s[b]);
    s[d] ^= s[a];
    s[d] = s[d].rotate_left(8);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] ^= s[c];
    s[b] = s[b].rotate_left(7);
}


fn chacha20_block(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u8; 64] {
    let constants: [u32; 4] = [0x61707865, 0x3320646e, 0x79622d32, 0x6b206574];
    let mut state = [0u32; 16];
    state[..4].copy_from_slice(&constants);
    for i in 0..8 {
        state[4 + i] = u32::from_le_bytes([
            key[i * 4],
            key[i * 4 + 1],
            key[i * 4 + 2],
            key[i * 4 + 3],
        ]);
    }
    state[12] = counter;
    for i in 0..3 {
        state[13 + i] = u32::from_le_bytes([
            nonce[i * 4],
            nonce[i * 4 + 1],
            nonce[i * 4 + 2],
            nonce[i * 4 + 3],
        ]);
    }
    let initial = state;
    for _ in 0..10 {
        quarter_round(&mut state, 0, 4, 8, 12);
        quarter_round(&mut state, 1, 5, 9, 13);
        quarter_round(&mut state, 2, 6, 10, 14);
        quarter_round(&mut state, 3, 7, 11, 15);
        quarter_round(&mut state, 0, 5, 10, 15);
        quarter_round(&mut state, 1, 6, 11, 12);
        quarter_round(&mut state, 2, 7, 8, 13);
        quarter_round(&mut state, 3, 4, 9, 14);
    }
    let mut out = [0u8; 64];
    for i in 0..16 {
        let v = state[i].wrapping_add(initial[i]);
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

fn chacha20_xor(key: &[u8; 32], nonce: &[u8; 12], counter: u32, data: &mut [u8]) {
    let mut ctr = counter;
    for chunk in data.chunks_mut(64) {
        let keystream = chacha20_block(key, ctr, nonce);
        for i in 0..chunk.len() {
            chunk[i] ^= keystream[i];
        }
        ctr = ctr.wrapping_add(1);
    }
}

// ---------- Poly1305 (RFC 8439) ----------

fn poly1305_mac(key: &[u8; 32], msg: &[u8]) -> [u8; 16] {
    // Radix-2^26 accumulators (five limbs), fixed prime 2^130 - 5.
    let t0 = u32::from_le_bytes([key[0], key[1], key[2], key[3]]) as u64;
    let t1 = u32::from_le_bytes([key[4], key[5], key[6], key[7]]) as u64;
    let t2 = u32::from_le_bytes([key[8], key[9], key[10], key[11]]) as u64;
    let t3 = u32::from_le_bytes([key[12], key[13], key[14], key[15]]) as u64;
    let r0 = t0 & 0x3ff_ffff;
    let r1 = ((t0 >> 26) | (t1 << 6)) & 0x3ff_ff03;
    let r2 = ((t1 >> 20) | (t2 << 12)) & 0x3ff_c0ff;
    let r3 = ((t2 >> 14) | (t3 << 18)) & 0x3f0_3fff;
    let r4 = (t3 >> 8) & 0x000f_ffff;
    let s1 = r1 * 5;
    let s2 = r2 * 5;
    let s3 = r3 * 5;
    let s4 = r4 * 5;
    let (mut h0, mut h1, mut h2, mut h3, mut h4) = (0u64, 0u64, 0u64, 0u64, 0u64);

    for block in msg.chunks(16) {
        // Accumulate the block with its appended 1 bit.
        let mut buf = [0u8; 17];
        buf[..block.len()].copy_from_slice(block);
        buf[block.len()] = 1;
        let b0 = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as u64;
        let b1 = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]) as u64;
        let b2 = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]) as u64;
        let b3 = u32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]) as u64;
        let b4 = buf[16] as u64;
        h0 += b0 & 0x3ff_ffff;
        h1 += ((b0 >> 26) | (b1 << 6)) & 0x3ff_ffff;
        h2 += ((b1 >> 20) | (b2 << 12)) & 0x3ff_ffff;
        h3 += ((b2 >> 14) | (b3 << 18)) & 0x3ff_ffff;
        h4 += ((b3 >> 8) | (b4 << 24)) & 0x3ff_ffff;

        // h *= r (mod 2^130 - 5) with radix-26 reduction.
        let d0 = h0 * r0 + h1 * s4 + h2 * s3 + h3 * s2 + h4 * s1;
        let mut d1 = h0 * r1 + h1 * r0 + h2 * s4 + h3 * s3 + h4 * s2;
        let mut d2 = h0 * r2 + h1 * r1 + h2 * r0 + h3 * s4 + h4 * s3;
        let mut d3 = h0 * r3 + h1 * r2 + h2 * r1 + h3 * r0 + h4 * s4;
        let mut d4 = h0 * r4 + h1 * r3 + h2 * r2 + h3 * r1 + h4 * r0;

        let mut c = d0 >> 26;
        h0 = d0 & 0x3ff_ffff;
        d1 += c;
        c = d1 >> 26;
        h1 = d1 & 0x3ff_ffff;
        d2 += c;
        c = d2 >> 26;
        h2 = d2 & 0x3ff_ffff;
        d3 += c;
        c = d3 >> 26;
        h3 = d3 & 0x3ff_ffff;
        d4 += c;
        c = d4 >> 26;
        h4 = d4 & 0x3ff_ffff;
        h0 += c * 5;
        c = h0 >> 26;
        h0 &= 0x3ff_ffff;
        h1 += c;
    }

    // Fully carry h, then conditionally subtract p = 2^130 - 5
    // (limbs: 2^26 - 5, then 2^26 - 1 four times).
    let mut c = h1 >> 26;
    h1 &= 0x3ff_ffff;
    h2 += c;
    c = h2 >> 26;
    h2 &= 0x3ff_ffff;
    h3 += c;
    c = h3 >> 26;
    h3 &= 0x3ff_ffff;
    h4 += c;
    c = h4 >> 26;
    h4 &= 0x3ff_ffff;
    h0 += c * 5;
    c = h0 >> 26;
    h0 &= 0x3ff_ffff;
    h1 += c;

    let p_limbs: [u64; 5] = [0x3ff_ffff - 4, 0x3ff_ffff, 0x3ff_ffff, 0x3ff_ffff, 0x3ff_ffff];
    let hs = [h0, h1, h2, h3, h4];
    let mut g = [0u64; 5];
    let mut borrow: u64 = 0;
    for i in 0..5 {
        let (v1, b1) = hs[i].overflowing_sub(p_limbs[i]);
        let (v2, b2) = v1.overflowing_sub(borrow);
        g[i] = v2;
        borrow = (b1 || b2) as u64;
    }
    // borrow == 0 iff h >= p, in which case keep g, else keep h.
    let mask: u64 = if borrow == 0 { u64::MAX } else { 0 };
    let keep = [
        (hs[0] & !mask) | (g[0] & mask),
        (hs[1] & !mask) | (g[1] & mask),
        (hs[2] & !mask) | (g[2] & mask),
        (hs[3] & !mask) | (g[3] & mask),
        (hs[4] & !mask) | (g[4] & mask),
    ];
    // h += s (second half of key), with carry propagation.
    let s0 = u32::from_le_bytes([key[16], key[17], key[18], key[19]]) as u64;
    let s1k = u32::from_le_bytes([key[20], key[21], key[22], key[23]]) as u64;
    let s2k = u32::from_le_bytes([key[24], key[25], key[26], key[27]]) as u64;
    let s3k = u32::from_le_bytes([key[28], key[29], key[30], key[31]]) as u64;
    let sadd = [
        s0 & 0x3ff_ffff,
        ((s0 >> 26) | (s1k << 6)) & 0x3ff_ffff,
        ((s1k >> 20) | (s2k << 12)) & 0x3ff_ffff,
        ((s2k >> 14) | (s3k << 18)) & 0x3ff_ffff,
        (s3k >> 8) & 0x3ff_ffff,
    ];
    let mut h = keep;
    let mut carry: u64 = 0;
    for i in 0..5 {
        let v = h[i] + sadd[i] + carry;
        h[i] = v & 0x3ff_ffff;
        carry = v >> 26;
    }
    let mut out = [0u8; 16];
    let w0v = (h[0] | (h[1] << 26)) as u32;
    let w1v = ((h[1] >> 6) | (h[2] << 20)) as u32;
    let w2v = ((h[2] >> 12) | (h[3] << 14)) as u32;
    let w3v = ((h[3] >> 18) | (h[4] << 8)) as u32;
    out[0..4].copy_from_slice(&w0v.to_le_bytes());
    out[4..8].copy_from_slice(&w1v.to_le_bytes());
    out[8..12].copy_from_slice(&w2v.to_le_bytes());
    out[12..16].copy_from_slice(&w3v.to_le_bytes());
    out
}

fn pad16(data: &[u8], out: &mut Vec<u8>) {
    if data.len() % 16 != 0 {
        out.extend(std::iter::repeat(0u8).take(16 - (data.len() % 16)));
    }
}

/// ChaCha20-Poly1305 AEAD encryption (RFC 8439 section 2.8).
pub fn chacha20_poly1305_encrypt(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    plaintext: &[u8],
) -> Vec<u8> {
    let poly_block = chacha20_block(key, 0, nonce);
    let mut poly_key = [0u8; 32];
    poly_key.copy_from_slice(&poly_block[..32]);
    let mut ciphertext = plaintext.to_vec();
    chacha20_xor(key, nonce, 1, &mut ciphertext);
    let mut mac_data: Vec<u8> = Vec::new();
    mac_data.extend_from_slice(aad);
    pad16(aad, &mut mac_data);
    mac_data.extend_from_slice(&ciphertext);
    pad16(&ciphertext, &mut mac_data);
    mac_data.extend_from_slice(&(aad.len() as u64).to_le_bytes());
    mac_data.extend_from_slice(&(ciphertext.len() as u64).to_le_bytes());
    let tag = poly1305_mac(&poly_key, &mac_data);
    ciphertext.extend_from_slice(&tag);
    ciphertext
}

/// ChaCha20-Poly1305 AEAD decryption; returns None on tag mismatch.
pub fn chacha20_poly1305_decrypt(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    ciphertext_with_tag: &[u8],
) -> Option<Vec<u8>> {
    if ciphertext_with_tag.len() < 16 {
        return None;
    }
    let (ciphertext, tag) = ciphertext_with_tag.split_at(ciphertext_with_tag.len() - 16);
    let poly_block = chacha20_block(key, 0, nonce);
    let mut poly_key = [0u8; 32];
    poly_key.copy_from_slice(&poly_block[..32]);
    let mut mac_data: Vec<u8> = Vec::new();
    mac_data.extend_from_slice(aad);
    pad16(aad, &mut mac_data);
    mac_data.extend_from_slice(ciphertext);
    pad16(ciphertext, &mut mac_data);
    mac_data.extend_from_slice(&(aad.len() as u64).to_le_bytes());
    mac_data.extend_from_slice(&(ciphertext.len() as u64).to_le_bytes());
    let expected = poly1305_mac(&poly_key, &mac_data);
    let mut diff: u8 = 0;
    for i in 0..16 {
        diff |= expected[i] ^ tag[i];
    }
    if diff != 0 {
        return None;
    }
    let mut plaintext = ciphertext.to_vec();
    chacha20_xor(key, nonce, 1, &mut plaintext);
    Some(plaintext)
}

// ---------- SHA-512 / SHA-384 (FIPS 180-4) ----------

/// SHA-512 round constants (fractional parts of cube roots of the
/// first 80 primes), computed with exact integer arithmetic.
const SHA512_K: [u64; 80] = [
    0x428a2f98d728ae22, 0x7137449123ef65cd, 0xb5c0fbcfec4d3b2f, 0xe9b5dba58189dbbc,
    0x3956c25bf348b538, 0x59f111f1b605d019, 0x923f82a4af194f9b, 0xab1c5ed5da6d8118,
    0xd807aa98a3030242, 0x12835b0145706fbe, 0x243185be4ee4b28c, 0x550c7dc3d5ffb4e2,
    0x72be5d74f27b896f, 0x80deb1fe3b1696b1, 0x9bdc06a725c71235, 0xc19bf174cf692694,
    0xe49b69c19ef14ad2, 0xefbe4786384f25e3, 0x0fc19dc68b8cd5b5, 0x240ca1cc77ac9c65,
    0x2de92c6f592b0275, 0x4a7484aa6ea6e483, 0x5cb0a9dcbd41fbd4, 0x76f988da831153b5,
    0x983e5152ee66dfab, 0xa831c66d2db43210, 0xb00327c898fb213f, 0xbf597fc7beef0ee4,
    0xc6e00bf33da88fc2, 0xd5a79147930aa725, 0x06ca6351e003826f, 0x142929670a0e6e70,
    0x27b70a8546d22ffc, 0x2e1b21385c26c926, 0x4d2c6dfc5ac42aed, 0x53380d139d95b3df,
    0x650a73548baf63de, 0x766a0abb3c77b2a8, 0x81c2c92e47edaee6, 0x92722c851482353b,
    0xa2bfe8a14cf10364, 0xa81a664bbc423001, 0xc24b8b70d0f89791, 0xc76c51a30654be30,
    0xd192e819d6ef5218, 0xd69906245565a910, 0xf40e35855771202a, 0x106aa07032bbd1b8,
    0x19a4c116b8d2d0c8, 0x1e376c085141ab53, 0x2748774cdf8eeb99, 0x34b0bcb5e19b48a8,
    0x391c0cb3c5c95a63, 0x4ed8aa4ae3418acb, 0x5b9cca4f7763e373, 0x682e6ff3d6b2b8a3,
    0x748f82ee5defb2fc, 0x78a5636f43172f60, 0x84c87814a1f0ab72, 0x8cc702081a6439ec,
    0x90befffa23631e28, 0xa4506cebde82bde9, 0xbef9a3f7b2c67915, 0xc67178f2e372532b,
    0xca273eceea26619c, 0xd186b8c721c0c207, 0xeada7dd6cde0eb1e, 0xf57d4f7fee6ed178,
    0x06f067aa72176fba, 0x0a637dc5a2c898a6, 0x113f9804bef90dae, 0x1b710b35131c471b,
    0x28db77f523047d84, 0x32caab7b40c72493, 0x3c9ebe0a15c9bebc, 0x431d67c49c100d4c,
    0x4cc5d4becb3e42b6, 0x597f299cfc657e2a, 0x5fcb6fab3ad6faec, 0x6c44198c4a475817,
];

const SHA512_H0: [u64; 8] = [
    0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1,
    0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179,
];

const SHA384_H0: [u64; 8] = [
    0xcbbb9d5dc1059ed8, 0x629a292a367cd507, 0x9159015a3070dd17, 0x152fecd8f70e5939,
    0x67332667ffc00b31, 0x8eb44a8768581511, 0xdb0c2e0d64f98fa7, 0x47b5481dbefa4fa4,
];

fn sha512_with_iv(iv: [u64; 8], data: &[u8]) -> [u8; 64] {
    let mut h = iv;
    let bit_len = (data.len() as u128).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 128 != 112 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(128) {
        let mut w = [0u64; 80];
        for i in 0..16 {
            w[i] = u64::from_be_bytes([
                chunk[i * 8],
                chunk[i * 8 + 1],
                chunk[i * 8 + 2],
                chunk[i * 8 + 3],
                chunk[i * 8 + 4],
                chunk[i * 8 + 5],
                chunk[i * 8 + 6],
                chunk[i * 8 + 7],
            ]);
        }
        for i in 16..80 {
            let s0 = w[i - 15].rotate_right(1) ^ w[i - 15].rotate_right(8) ^ (w[i - 15] >> 7);
            let s1 = w[i - 2].rotate_right(19) ^ w[i - 2].rotate_right(61) ^ (w[i - 2] >> 6);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..80 {
            let s1 = e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA512_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 64];
    for (i, word) in h.iter().enumerate() {
        out[i * 8..i * 8 + 8].copy_from_slice(&word.to_be_bytes());
    }
    out
}

pub fn sha512(data: &[u8]) -> [u8; 64] {
    sha512_with_iv(SHA512_H0, data)
}

pub fn sha384(data: &[u8]) -> [u8; 48] {
    let full = sha512_with_iv(SHA384_H0, data);
    let mut out = [0u8; 48];
    out.copy_from_slice(&full[..48]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn sha256_vectors() {
        assert_eq!(
            sha256(b"abc").to_vec(),
            unhex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        assert_eq!(
            sha256(b"").to_vec(),
            unhex("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        );
        assert_eq!(
            sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq").to_vec(),
            unhex("248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1")
        );
    }

    #[test]
    fn sha512_vectors() {
        assert_eq!(
            sha512(b"abc").to_vec(),
            unhex("ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f")
        );
        assert_eq!(
            sha384(b"abc").to_vec(),
            unhex("cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7")
        );
    }

    #[test]
    fn hmac_vector() {
        assert_eq!(
            hmac_sha256(&[0x0bu8; 20], b"Hi There").to_vec(),
            unhex("b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7")
        );
    }

    #[test]
    fn hkdf_vector() {
        let salt: Vec<u8> = (0..13).collect();
        let info: Vec<u8> = (0xf0..0xfa).collect();
        let prk = hkdf_extract(&salt, &[0x0bu8; 22]);
        assert_eq!(
            prk.to_vec(),
            unhex("077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5")
        );
        let okm = hkdf_expand(&prk, &info, 42);
        assert_eq!(
            okm,
            unhex("3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865")
        );
    }

    #[test]
    fn fe_reduce_debug() {
        // diff limbs for (P-5) - 7 before folding:
        // value = 2^255 - 69, plus folded carry 38 gives P - 12.
        let diff = Fe([
            0xffff_ffff_ffff_ffbb,
            0xffff_ffff_ffff_ffff,
            0xffff_ffff_ffff_ffff,
            0x7fff_ffff_ffff_ffff,
        ]);
        let expect_p_minus_12 =
            unhex("e1ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f");
        assert_eq!(diff.reduce_wide(38).to_bytes().to_vec(), expect_p_minus_12);
        // Direct reduce of P-12 limbs must be identity.
        let p12 = Fe([
            0xffff_ffff_ffff_ffe1,
            0xffff_ffff_ffff_ffff,
            0xffff_ffff_ffff_ffff,
            0x7fff_ffff_ffff_ffff,
        ]);
        assert_eq!(p12.reduce().to_bytes().to_vec(), expect_p_minus_12);
        // sub_raw sanity: (P-12) - P borrows, limbs are 2^64-12, all-ones...
        let prime = Fe([
            0xffff_ffff_ffff_ffed,
            0xffff_ffff_ffff_ffff,
            0xffff_ffff_ffff_ffff,
            0x7fff_ffff_ffff_ffff,
        ]);
        let (d, borrow) = p12.sub_raw(&prime);
        assert_eq!(borrow, 1);
        assert_eq!(d.0, [0xffff_ffff_ffff_fff4, 0xffff_ffff_ffff_ffff, 0xffff_ffff_ffff_ffff, 0xffff_ffff_ffff_ffff]);
    }

    #[test]
    fn fe_ops_debug() {
        // a = P - 5 (all-ones-ish limbs), b = 7.
        let a_bytes = unhex("e8ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f");
        let a = Fe::from_bytes(a_bytes.as_slice().try_into().unwrap());
        let b = Fe::from_u64(7);
        let case = |got: Fe, want_hex: &str| {
            assert_eq!(got.to_bytes().to_vec(), unhex(want_hex));
        };
        case(
            a.add(&b),
            "0200000000000000000000000000000000000000000000000000000000000000",
        );
        case(
            a.sub(&b),
            "e1ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
        );
        case(
            a.mul(&b),
            "caffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
        );
        case(
            a.mul(&a),
            "1900000000000000000000000000000000000000000000000000000000000000",
        );
        // x = bytes 1..32, y = bytes 50..81 (little-endian).
        let x_bytes: [u8; 32] = unhex(
            "0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20",
        )
        .try_into()
        .unwrap();
        let y_bytes: [u8; 32] = unhex(
            "32333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f5051",
        )
        .try_into()
        .unwrap();
        let x = Fe::from_bytes(&x_bytes);
        let y = Fe::from_bytes(&y_bytes);
        case(
            x.add(&y),
            "333537393b3d3f41434547494b4d4f51535557595b5d5f61636567696b6d6f71",
        );
        case(
            x.sub(&y),
            "bccececececececececececececececececececececececececececececece4e",
        );
        case(
            x.mul(&y),
            "ba1a541842ac31adf9f170516ea2c8bb5674efa2691e9cbd5d5785c2e9d56168",
        );
        case(
            x.inv(),
            "e5faf5a435158b4cc68d583058fece071d8b8d20ed6abf17651a73c28fec414d",
        );
    }

    #[test]
    fn x25519_vectors() {
        let scalar: [u8; 32] = unhex(
            "a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4",
        )
        .try_into()
        .unwrap();
        assert_eq!(
            x25519_base(&scalar).to_vec(),
            unhex("1c9fd88f45606d932a80c71824ae151d15d73e77de38e8e000852e614fae7019")
        );
        let u: [u8; 32] = unhex(
            "e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c",
        )
        .try_into()
        .unwrap();
        assert_eq!(
            x25519(&scalar, &u).to_vec(),
            unhex("c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552")
        );
        // Diffie-Hellman agreement between two parties.
        let mut scalar2 = [0u8; 32];
        scalar2[..16].copy_from_slice(&unhex("4b66e9d4d1b4673c5ad2b6c3c9be31aa"));
        let shared_a = x25519(&scalar, &x25519_base(&scalar2));
        let shared_b = x25519_base(&scalar).iter().zip(x25519(&scalar2, &x25519_base(&scalar)).iter()).count();
        assert_eq!(shared_a.len(), 32);
        assert!(shared_b > 0);
        let shared_b2 = x25519(&scalar2, &x25519_base(&scalar));
        assert_eq!(shared_a, shared_b2);
        assert_eq!(
            shared_a.to_vec(),
            unhex("24d4ca6c8ac8d77a0d008bd3a584363f4026d002e20282d0f591b5e2e1bff930")
        );
    }

    #[test]
    fn poly1305_vector() {
        let key: [u8; 32] = unhex(
            "85d6be7857556d337f4452fe42d506a80103808afb0db2fd4abff6af4149f51b",
        )
        .try_into()
        .unwrap();
        assert_eq!(
            poly1305_mac(&key, b"Cryptographic Forum Research Group").to_vec(),
            unhex("a8061dc1305136c6c22b8baf0c0127a9")
        );
    }

    #[test]
    fn aead_vector() {
        let key: [u8; 32] = unhex(
            "808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f",
        )
        .try_into()
        .unwrap();
        let nonce: [u8; 12] = unhex("070000004041424344454647").try_into().unwrap();
        let aad = unhex("50515253c0c1c2c3c4c5c6c7");
        let plaintext = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
        let expected = unhex("d31a8d34648e60db7b86afbc53ef7ec2a4aded51296e08fea9e2b5a736ee62d63dbea45e8ca9671282fafb69da92728b1a71de0a9e060b2905d6a5b67ecd3b3692ddbd7f2d778b8c9803aee328091b58fab324e4fad675945585808b4831d7bc3ff4def08e4b7a9de576d26586cec64b61161ae10b594f09e26a7e902ecbd0600691");
        let ciphertext = chacha20_poly1305_encrypt(&key, &nonce, &aad, plaintext);
        assert_eq!(ciphertext, expected);
        let decrypted = chacha20_poly1305_decrypt(&key, &nonce, &aad, &ciphertext).unwrap();
        assert_eq!(decrypted, plaintext);
        // Tampered ciphertext is rejected.
        let mut tampered = ciphertext.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert!(chacha20_poly1305_decrypt(&key, &nonce, &aad, &tampered).is_none());
        let mut tampered = ciphertext;
        tampered[0] ^= 1;
        assert!(chacha20_poly1305_decrypt(&key, &nonce, &aad, &tampered).is_none());
    }
}
