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

/// Hash algorithm selector for parameterized HKDF/HMAC (TLS 1.3
/// cipher suites). SHA-384 is the first 48 bytes of SHA-512.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HashAlg {
    Sha256,
    Sha384,
}

impl HashAlg {
    pub fn output_len(&self) -> usize {
        match self {
            HashAlg::Sha256 => 32,
            HashAlg::Sha384 => 48,
        }
    }

    pub fn digest(&self, data: &[u8]) -> Vec<u8> {
        match self {
            HashAlg::Sha256 => sha256(data).to_vec(),
            HashAlg::Sha384 => sha384(data).to_vec(),
        }
    }
}

pub fn hmac_sha384(key: &[u8], data: &[u8]) -> [u8; 48] {
    let mut key_block = [0u8; 128];
    if key.len() > 128 {
        let hashed = sha384(key);
        key_block[..48].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut inner: Vec<u8> = Vec::with_capacity(128 + data.len());
    let mut outer_pad: Vec<u8> = Vec::with_capacity(128 + 48);
    for i in 0..128 {
        inner.push(key_block[i] ^ 0x36);
        outer_pad.push(key_block[i] ^ 0x5c);
    }
    inner.extend_from_slice(data);
    let inner_hash = sha384(&inner);
    outer_pad.extend_from_slice(&inner_hash);
    sha384(&outer_pad)
}

pub fn hmac_g(alg: HashAlg, key: &[u8], data: &[u8]) -> Vec<u8> {
    match alg {
        HashAlg::Sha256 => hmac_sha256(key, data).to_vec(),
        HashAlg::Sha384 => hmac_sha384(key, data).to_vec(),
    }
}

pub fn hkdf_extract_g(alg: HashAlg, salt: &[u8], ikm: &[u8]) -> Vec<u8> {
    let zero_salt = vec![0u8; alg.output_len()];
    let salt = if salt.is_empty() { &zero_salt[..] } else { salt };
    hmac_g(alg, salt, ikm)
}

pub fn hkdf_expand_g(alg: HashAlg, prk: &[u8], info: &[u8], out_len: usize) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(out_len);
    let mut block: Vec<u8> = Vec::new();
    let mut counter: u8 = 1;
    while out.len() < out_len {
        let mut input = block.clone();
        input.extend_from_slice(info);
        input.push(counter);
        block = hmac_g(alg, prk, &input);
        out.extend_from_slice(&block);
        counter += 1;
    }
    out.truncate(out_len);
    out
}

pub fn hkdf_expand_label_g(
    alg: HashAlg,
    secret: &[u8],
    label: &str,
    context: &[u8],
    out_len: usize,
) -> Vec<u8> {
    let mut full_label = Vec::with_capacity(6 + label.len());
    full_label.extend_from_slice(b"tls13 ");
    full_label.extend_from_slice(label.as_bytes());
    let mut info = Vec::with_capacity(2 + 1 + full_label.len() + 1 + context.len());
    info.extend_from_slice(&(out_len as u16).to_be_bytes());
    info.push(full_label.len() as u8);
    info.extend_from_slice(&full_label);
    info.push(context.len() as u8);
    info.extend_from_slice(context);
    hkdf_expand_g(alg, secret, &info, out_len)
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


// ----------------------------------------------------------------
// AES (FIPS-197) block encryption + AES-GCM AEAD (SP 800-38D)
// Encryption only: GCM uses AES in CTR mode for both directions.
// ----------------------------------------------------------------

const AES_SBOX: [u8; 256] = [
    0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7, 0xab, 0x76,
    0xca, 0x82, 0xc9, 0x7d, 0xfa, 0x59, 0x47, 0xf0, 0xad, 0xd4, 0xa2, 0xaf, 0x9c, 0xa4, 0x72, 0xc0,
    0xb7, 0xfd, 0x93, 0x26, 0x36, 0x3f, 0xf7, 0xcc, 0x34, 0xa5, 0xe5, 0xf1, 0x71, 0xd8, 0x31, 0x15,
    0x04, 0xc7, 0x23, 0xc3, 0x18, 0x96, 0x05, 0x9a, 0x07, 0x12, 0x80, 0xe2, 0xeb, 0x27, 0xb2, 0x75,
    0x09, 0x83, 0x2c, 0x1a, 0x1b, 0x6e, 0x5a, 0xa0, 0x52, 0x3b, 0xd6, 0xb3, 0x29, 0xe3, 0x2f, 0x84,
    0x53, 0xd1, 0x00, 0xed, 0x20, 0xfc, 0xb1, 0x5b, 0x6a, 0xcb, 0xbe, 0x39, 0x4a, 0x4c, 0x58, 0xcf,
    0xd0, 0xef, 0xaa, 0xfb, 0x43, 0x4d, 0x33, 0x85, 0x45, 0xf9, 0x02, 0x7f, 0x50, 0x3c, 0x9f, 0xa8,
    0x51, 0xa3, 0x40, 0x8f, 0x92, 0x9d, 0x38, 0xf5, 0xbc, 0xb6, 0xda, 0x21, 0x10, 0xff, 0xf3, 0xd2,
    0xcd, 0x0c, 0x13, 0xec, 0x5f, 0x97, 0x44, 0x17, 0xc4, 0xa7, 0x7e, 0x3d, 0x64, 0x5d, 0x19, 0x73,
    0x60, 0x81, 0x4f, 0xdc, 0x22, 0x2a, 0x90, 0x88, 0x46, 0xee, 0xb8, 0x14, 0xde, 0x5e, 0x0b, 0xdb,
    0xe0, 0x32, 0x3a, 0x0a, 0x49, 0x06, 0x24, 0x5c, 0xc2, 0xd3, 0xac, 0x62, 0x91, 0x95, 0xe4, 0x79,
    0xe7, 0xc8, 0x37, 0x6d, 0x8d, 0xd5, 0x4e, 0xa9, 0x6c, 0x56, 0xf4, 0xea, 0x65, 0x7a, 0xae, 0x08,
    0xba, 0x78, 0x25, 0x2e, 0x1c, 0xa6, 0xb4, 0xc6, 0xe8, 0xdd, 0x74, 0x1f, 0x4b, 0xbd, 0x8b, 0x8a,
    0x70, 0x3e, 0xb5, 0x66, 0x48, 0x03, 0xf6, 0x0e, 0x61, 0x35, 0x57, 0xb9, 0x86, 0xc1, 0x1d, 0x9e,
    0xe1, 0xf8, 0x98, 0x11, 0x69, 0xd9, 0x8e, 0x94, 0x9b, 0x1e, 0x87, 0xe9, 0xce, 0x55, 0x28, 0xdf,
    0x8c, 0xa1, 0x89, 0x0d, 0xbf, 0xe6, 0x42, 0x68, 0x41, 0x99, 0x2d, 0x0f, 0xb0, 0x54, 0xbb, 0x16,
];

const AES_RCON: [u8; 15] = [
    0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1b, 0x36, 0x6c, 0xd8, 0xab, 0x4d, 0x9a,
];

/// Expanded AES key: round keys (Nr+1 of them) in FIPS-197
/// column-major byte order.
pub struct Aes {
    round_keys: Vec<[u8; 16]>,
}

impl Aes {
    /// Key must be 16 (AES-128), 24 (AES-192), or 32 (AES-256)
    /// bytes.
    pub fn new(key: &[u8]) -> Aes {
        let nk = key.len() / 4;
        let nr = nk + 6;
        let mut w: Vec<[u8; 4]> = Vec::with_capacity(4 * (nr + 1));
        for i in 0..nk {
            w.push([key[4 * i], key[4 * i + 1], key[4 * i + 2], key[4 * i + 3]]);
        }
        for i in nk..4 * (nr + 1) {
            let mut temp = w[i - 1];
            if i % nk == 0 {
                temp = [
                    AES_SBOX[temp[1] as usize] ^ AES_RCON[i / nk - 1],
                    AES_SBOX[temp[2] as usize],
                    AES_SBOX[temp[3] as usize],
                    AES_SBOX[temp[0] as usize],
                ];
            } else if nk > 6 && i % nk == 4 {
                temp = [
                    AES_SBOX[temp[0] as usize],
                    AES_SBOX[temp[1] as usize],
                    AES_SBOX[temp[2] as usize],
                    AES_SBOX[temp[3] as usize],
                ];
            }
            let prev = w[i - nk];
            w.push([
                prev[0] ^ temp[0],
                prev[1] ^ temp[1],
                prev[2] ^ temp[2],
                prev[3] ^ temp[3],
            ]);
        }
        let mut round_keys = Vec::with_capacity(nr + 1);
        for r in 0..=nr {
            let mut rk = [0u8; 16];
            for c in 0..4 {
                rk[4 * c..4 * c + 4].copy_from_slice(&w[4 * r + c]);
            }
            round_keys.push(rk);
        }
        Aes { round_keys }
    }

    pub fn encrypt_block(&self, block: &mut [u8; 16]) {
        let nr = self.round_keys.len() - 1;
        let mut state = *block;
        add_round_key(&mut state, &self.round_keys[0]);
        for round in 1..nr {
            sub_bytes(&mut state);
            shift_rows(&mut state);
            mix_columns(&mut state);
            add_round_key(&mut state, &self.round_keys[round]);
        }
        sub_bytes(&mut state);
        shift_rows(&mut state);
        add_round_key(&mut state, &self.round_keys[nr]);
        *block = state;
    }
}

fn add_round_key(state: &mut [u8; 16], rk: &[u8; 16]) {
    for i in 0..16 {
        state[i] ^= rk[i];
    }
}

fn sub_bytes(state: &mut [u8; 16]) {
    for b in state.iter_mut() {
        *b = AES_SBOX[*b as usize];
    }
}

fn shift_rows(state: &mut [u8; 16]) {
    let old = *state;
    for r in 0..4 {
        for c in 0..4 {
            state[r + 4 * c] = old[r + 4 * ((c + r) % 4)];
        }
    }
}

fn xtime(x: u8) -> u8 {
    (x << 1) ^ (if x & 0x80 != 0 { 0x1b } else { 0x00 })
}

fn mix_columns(state: &mut [u8; 16]) {
    for c in 0..4 {
        let i = 4 * c;
        let (a, b, cc, d) = (state[i], state[i + 1], state[i + 2], state[i + 3]);
        state[i] = xtime(a) ^ (xtime(b) ^ b) ^ cc ^ d;
        state[i + 1] = a ^ xtime(b) ^ (xtime(cc) ^ cc) ^ d;
        state[i + 2] = a ^ b ^ xtime(cc) ^ (xtime(d) ^ d);
        state[i + 3] = (xtime(a) ^ a) ^ b ^ cc ^ xtime(d);
    }
}

/// GF(2^128) multiplication for GHASH (SP 800-38D Algorithm 1).
fn gf128_mul(x: u128, y: u128) -> u128 {
    const R: u128 = 0xe100_0000_0000_0000_0000_0000_0000_0000;
    let mut z: u128 = 0;
    let mut v = y;
    for i in 0..128 {
        if (x >> (127 - i)) & 1 == 1 {
            z ^= v;
        }
        v = if v & 1 == 0 { v >> 1 } else { (v >> 1) ^ R };
    }
    z
}

fn ghash(h: u128, aad: &[u8], ciphertext: &[u8]) -> [u8; 16] {
    let mut y: u128 = 0;
    let mut blocks = |data: &[u8], y: &mut u128| {
        for chunk in data.chunks(16) {
            let mut block = [0u8; 16];
            block[..chunk.len()].copy_from_slice(chunk);
            *y = gf128_mul(*y ^ u128::from_be_bytes(block), h);
        }
    };
    blocks(aad, &mut y);
    blocks(ciphertext, &mut y);
    let lens = ((aad.len() as u128) * 8) << 64 | ((ciphertext.len() as u128) * 8);
    y = gf128_mul(y ^ lens, h);
    y.to_be_bytes()
}

fn gcm_auth_tag(aes: &Aes, h: u128, j0: u128, aad: &[u8], ciphertext: &[u8]) -> [u8; 16] {
    let mut ej0 = j0.to_be_bytes();
    aes.encrypt_block(&mut ej0);
    let s = ghash(h, aad, ciphertext);
    let mut tag = [0u8; 16];
    for i in 0..16 {
        tag[i] = ej0[i] ^ s[i];
    }
    tag
}

fn gcm_ctr(aes: &Aes, j0: u128, data: &mut [u8]) {
    let mut counter = j0;
    for chunk in data.chunks_mut(16) {
        counter = (counter & !0xffff_ffffu128) | (counter.wrapping_add(1) & 0xffff_ffffu128);
        let mut ctr_block = counter.to_be_bytes();
        aes.encrypt_block(&mut ctr_block);
        for i in 0..chunk.len() {
            chunk[i] ^= ctr_block[i];
        }
    }
}

fn gcm_params(key: &[u8], iv: &[u8; 12]) -> (Aes, u128, u128) {
    let aes = Aes::new(key);
    let mut h_block = [0u8; 16];
    aes.encrypt_block(&mut h_block);
    let h = u128::from_be_bytes(h_block);
    let mut j0_bytes = [0u8; 16];
    j0_bytes[..12].copy_from_slice(iv);
    j0_bytes[15] = 1;
    (aes, h, u128::from_be_bytes(j0_bytes))
}

/// AES-GCM encryption; returns ciphertext||tag (16-byte tag).
pub fn aes_gcm_encrypt(key: &[u8], iv: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
    let (aes, h, j0) = gcm_params(key, iv);
    let mut ct = plaintext.to_vec();
    gcm_ctr(&aes, j0, &mut ct);
    let tag = gcm_auth_tag(&aes, h, j0, aad, &ct);
    ct.extend_from_slice(&tag);
    ct
}

/// AES-GCM decryption; returns null (None) on tag mismatch.
pub fn aes_gcm_decrypt(key: &[u8], iv: &[u8; 12], aad: &[u8], ct_with_tag: &[u8]) -> Option<Vec<u8>> {
    if ct_with_tag.len() < 16 {
        return None;
    }
    let (ciphertext, tag) = ct_with_tag.split_at(ct_with_tag.len() - 16);
    let (aes, h, j0) = gcm_params(key, iv);
    let expected = gcm_auth_tag(&aes, h, j0, aad, ciphertext);
    let mut diff: u8 = 0;
    for i in 0..16 {
        diff |= expected[i] ^ tag[i];
    }
    if diff != 0 {
        return None;
    }
    let mut pt = ciphertext.to_vec();
    gcm_ctr(&aes, j0, &mut pt);
    Some(pt)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap())
            .collect()
    }
    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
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

    #[test]
    fn sha256_empty_and_long() {
        assert_eq!(hex(&sha256(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        let msg: Vec<u8> = (0..10000u32).map(|i| ((i * 7 + 3) & 0xff) as u8).collect();
        assert_eq!(hex(&sha256(&msg)), "6e97d8601cb17906a4819e0fcc8d03150d3e4331353ecaa516c0084cadad54dd");
    }

    #[test]
    fn aead_long_vector() {
        let mut key = [0u8; 32];
        for i in 0..32 { key[i] = i as u8; }
        let mut nonce = [0u8; 12];
        for i in 0..12 { nonce[i] = i as u8; }
        let aad: [u8; 5] = [0x17, 0x03, 0x03, 0x04, 0x00];
        let pt: Vec<u8> = (0..5000u32).map(|i| ((i * 13 + 5) & 0xff) as u8).collect();
        let expected = unhex("8ce9172c1051f620daf9b86739b3b5ab1c925d1b58628e89dbdd78a104be2da44932933f3ff842983a2851ec24dad44b0b0626e8549e7b4bcf522e038151b5ee3c2ae3a19c92bf4969ac8a68f99227f9cffc680e263c934e73dd67aa69c3c967a82c93ffeeff14b4fc0194c3231f2c285cad99e460ab43e85247039b2861d43e24f45c1110f50c8ca4e9786e0d125072e113e80e82f96fee8f2b70d555e5ab211a8bbea4e422e76603e4c1a4a67f34e82b56a9563e6d394585759915f6a83fa81c9580639afb1c3f0072625aac281685f77a6a80afd94ca7eb233b81ca2437a50931753c1716b6201720efb2aa168fa4c51de4a4020d290e232adc1f3423eada86831da55002e5f4f6a018d3cb5f652620e04b2a1fdf5f99262c2a08641c32ce829de6d42edb03550d6d79e1d546016b4cf5244a0470bd5eca56edc7337d4591470cd16960da023e4256ba5af62a69b27b8ea764e93e1ea41dc5d424b6658ee08d9af337605b71269c0b82efb8268caa1dc27aa7d31f8490f87d615d6d727dea72f584285a82e78feca4400b64983729ed5685af10ce1b792e9e3a0567a53c71a5e4ef239e24c0af85ec19dfaf0a66827fb711da27d77f54ca4c2d634dcf17ae9bd9ef30611abea21daf0f0c6b738e8ee52bef5356ddf64484fcd9d2c15c0f52fa257020c77cb2978c0a18f175d99a3ad21fa60b37cbd633ddf694fecf945a5e3143f2abbacb9dfe74e50474bd0b718922bad61f76a31bad47d466e836528ef2d8ddc954ff22a4779aaf720ff626aa85b028f9b97e25bad64cacbc1e280415f3e11cf9ac1a3bcf56a16c5bbaece53352a98bb31f00512595c0e8bdac87908c6a37673e43f70104a0e9a84d996c4be7ee7e277ab55969158df2846ce57e45c9d33d331026ccae8443745298f2a320875c4a26607aad005baa4f3894485eddacc8e4381b2a8f68146c8dbcc3d81f9634dff85fddbbea4c2f73e814e0e97925332b6d7e576b5146e459e765e593662cc9eab4174b427e89d99de2677796af5cb248e1049d51b2557b39dbd1d8c4ec3dc44bbdb328cb80e656c4330c607172081240502d809f0bcf4c35ce809353114dd0347fbd8c99aecef71a1d1cb1b345d3f7cd57e2fec6b5bbe56daa569770c711978cd1d74a06b4e546fe05ce7729ea884daf65e32c0443edcb0938a3a25f8c46893dce9eb8b9820fa8d5d828cf5389b7938102052b8c7595488e9eb983d66dec13c4cc34a23f28888c5ccec253173c6e468d34ccaf8f275e8316693ce241891bae057fad0a189fa6e746057fa15c641a9706594d0bc681051081eb966bbe7d4f4c4530ca17af031c4f9b9a21ec57b63f875d124611697818dfb95d8c92ed8ef5a1347a5db3517122fc12c843214d18e1ae981e4c68fefae86fded9561c75cb9a025743f59688617ffddfa696c1971366e22b43c9a949f2eccbaa043d1af76dfe369671dcd87fa498602516a5c9ea72d9ddd807d2dc16a13942400d21dbf4e285f00e97b0b27812493ae7b159a3cca98d16c8536f146c188b37e4364914126ead105d53828126a04c7558c00fdb3e3753ac788ff2f745cddcc881f253c0b0a17211ffdb07e9874b3bc4f4cddd0bf72ea04c86869fb0249bc89ad7b051177424a9ec6ead897c50a2fbeb9e6fe6a742c2168cc11a82630df3850348a0e89f1c9227d038e7b6ca7a5758fdd7e70c219e2139c75fc6eea0f7680a5c5828e82ba5ffd3db9eb8f246b40713bda51da2fe1b5295e09004400bf6a16b4400356f325af581426b8824646fa1411a64bfa92bed35e9d31e4a12101176981c48f95d118739a1ca6373998494e2a33c10a020f4462024242145339a1c8a3e3a4b1102f58e0c369325248dd3cc2e310e449959d7facc2a8a0ba966103294c860b4421eef89e04680e7256eecbbbd9aa9992072d27c8946f777d25c3b916129206910abd437bc7ab2cf3ae9d615d14d1eccaf7b097059b7a8eaa9ffad17c817b4694f7865eb03bf7c8d71c1695049040c49dfa546b30aa3f570719a5c0080d4e062d6019e451ac8bfa638140f624e73c42d601c76b1158c250c2c442958c0fcc46bcd9e8a72a4fd456fb0263e7d20ce491cbff01ced7dc7f156dc077a1ed1067d88bd50c9b1126a02141395334add99f483658d34156ac1767d6d0101a526c8f7955abe9e995bf51a6010406e0bb2422e48a910813c07711d41343edd31776424578498ae07a219ecbf8a1d543cee1b869d1a181f487009c7a28fb16d9ceab1e8e709b27bf7f13b5d5736db47c8646c5356978e1020dfa28213bf7ae6cc5fa10cac9ea8b42faddf2eefcd3ff5cce5a12e8711e25ed3c8cf638e30d39666aa493c94405bb01d1aadb6c9eedcb1fded060ae84bd956d920f341464c4cc857a72c8421ed0c211e7ca234057b4621c7f001941ec00395bcad4a2cfafb3a0d5f08b04551033d6f7590c9b99b24143974e1ccbfe5ff6c008d78e770f0e8745c72f318f17b298c2849ecf9c998f9758497100bdc6e129f134935ae2c732a5f16265f9685f186ec58fe8ddad7a5cca93da9c3f582f6babfab3eb583d5c82ccfeb8a22ea6337aaca8f1de0ba4b9c509b0daf95e6024f7f11c821a225cd645d85d9b633232057568d3d290351e16b56fbeb3bf03bd0218e9c3ef1f936622a6d73fee7ce4ed13551a50004216f0e73cf1c539c68c965bb0b87e9542ccddfcd346df7cd3005a2008b8278461835afa8dd4b071c7085280caf3d96006e47537bc61aac00c06adfadb349797a67e5d2dbe7cca00af48cbb0e09d7d9c75ed8918de9a338f7c77f989704874386ab3be041aa49b9011fc8abc695eac05c9002c68bd6cf8a9d6e702b5a32e8d72afcf0a4db0185e4f7d215390568503a55d7711006aaa22eb0e9a256a8c19c65823c7035d4e90be2f4be3d1e1a6e59352188918adc57a7a5a04cb6a5bd5a76016202e18116afeb009d934bcd6e557b3f59c09d9ab7a62eeeeb4382e628e679d582e65a50363788b9a571c079d0b62ed1a3b785bd70bb8d5b66df59cb2e799cdc1865fd8d0274a2109b2c38cfd6f8a4d41161e157a9bc34d7ba9549e4ec37197f85bd1e22e463005655862307e9e9c4cb5f364706c0e4c8d78e276d4824b895054fa9944effe081d6317f0828ec4168cc84feda294db31f3703e5ccb937f2230813ed9c097ff8d1a3a47a2c924a6f3df00bff2bfd0c2aaa191a9630665587aaeb710cca2f02fb9a4a22aa67bfe73154d82e87cdf41c386bb69acdff58543dbd70fe43bd5919d34453e3e05b97da670f9176fbc9a5a7430b7744fb3e11923e427d25ba462c11eeca44ad45b99187ebfadcb2417ba194d021be23fdb248ffbffb99f3fc266c2c49aa0fbb46057957b4369424d7fac665c1d9c589eb2bb438a2fc74b877bf3895744d1d51fe1126abaf7c9d82d038c1ded513f2e9fff3c1372a50cb9bc3b4e28268858c13c3c073c3f0b03092f2135726fdfac4d8639df13dddc7cebfbfc3a2233f1b749763cb49154459ff5ae9210d28b74b4ceea607797ddeccf3754058706393a91d5f424d290bdecf9218fd675ddf67dd8fedbba4a53dfca1c79508e70f299e99c7ab4c524e67dc16c5f14ed3917afb6849533dee5de9da8df1a22b4006cace12cc674cf33f3744e8319df50a6b244afa54714efd4d5619956c49e0d0f7f7f98dfd2337cf7613e3485a399aff232eb38864c9f2af85491af41b566268080f5d2a9befc501740b21448a3a8de6682010f4b7133b25b5a09158e61bdb5aa54a3f6a3e0c279be39be59dc83dd37abf0c0a771c2b3ad5c530180537da9842b0ef9373b6f9df26d3d4f352ff2a72933635d499633a3306a027078cedfc9b08a54304e94b250b7618a47c8c4f46d8896bdf9876f350b6480e1179df37cef075a940f3149136fd373ce1540b0e111dcdbd651ddad21f36eaec6a8e41979fce389257a54f569e6bfea1b381d6bc80b14bb5f523e5c28f4d0b95173fd5bb68149c139ab83603f40063831e11fe83a536c0270a1b1065ea59bc7f17525d741f6d24228386df3fd219ca80213e40fe860edde7385aefbab4aeb2c543cf5a84a18aa9fcaab9d050a0dfce962cdf65a955a374ee74cf8984b11fe97f93fc5d9d5577fd0668413aa4b5cb840d2268ef9a4d986a77fae36226701932eac253776bfb924afe17b4190fed84a194a85510ea35cc15bd4aac183c44aefba6cb6a6d062f88186d2bac8421decb696aa818ef87584775af443f591aa313baeb26ffcfefcf6dc4f80cd35bbd31581232919f6b53735ee6bcc8ad16e83a9ed726a4ea791373a8608cda637dae1fb66331273ddd4149224f9da42b150e9755dcf93c962c12600b226169896f308922bcea8bb2a549ed17b3fa0dc328f9581a299726fb6cc7f7193e0728d4a01e788c57d604364700c1a8acd3a56cbce6246ee58f277ed5f3a94a2b1bbc7badfef4044a110ae3da8ec0e8c7d6eab36cc849e47f340d034a93bfb619ee529a5fda1a6e12717aaa597349005099de558eb0faf6fba51227375ca662deb280243f955acf2a446922c0bb0fc599dd6f1add8e842acfc4f3c051f10e3964369d7501cb05a6aa8ca9263fe92f3d7d03af9e84332187c855ad50853fd16c9a2c21eb1c81660e1bc3cff1aca6298208a5229e938770085b23d0630ee08d33ab625b596088ae3acd9c8c2ded22fa75b7a9202b90e180cae97454f4f0b411758f4763e09bd463af501149cf361e81f9ce4f80df3d323be39d80e5acc3c7f586bc518b81179a5af5fdea7c00b2c4c43ab3421194039f3ef222b650af62123f2cb5728576dfba1ffc6fd407c17e0b8c070e5bdfd1779482ec22a6c1543992562007544c493e1b8bfb03072a40c070afbf4011ec4e3d0da1a8be5edd2fc2e40f5aedbc8cbce4133699764de7376b1c58115ad0cb923bb31ab493fb7a65812fe63768e27213758ee28b4d19c0429827ac8057987e34d968b68a0742d6a8de7df6e53a41449fd7cbb9f70220a82b823730d96dfa58a7fcae0cbb5a5d707525a15132239ca7de94cc996a52e6366f9b01346d746dd90267e7f952deb100cfd1983405f4fdce4e79720408d26cf65585e2e816ec25f5a17e0c11aa63166372394c84e7e3cf7c9c23ea4d9e417ddc822531370f2d870b7c162706e77ce0a3eb27e5612dc2d816b6f0b02ec3442b7215fd64c8f1d12bd90d5156cf6dd6fe8b3c3b17153088f36f2f9287d1b5945b85f9f5eedd31f4061874763c4f4b5de7a1bbcc8a1eb1ffbf691745888f365ba1318f63d4766f192a956c62776d726a99941744eeeb95316bc2e89fea32a26efa1191c2c95ae0a500fe4f6ccfa506e0de39f222abdec459b1347932a3e832b759368bc29b711916721d275eeb2d5f9c1baeb9408ce97e80063e03a773367b772eadcbb007c68d32db286b65080d748eed17040911395b34a8c7e0847e3ed63ab03504d219215b447cee4e4712af4903e73bd2da792c375f361d27e6c96f0144f9e026f16507dbcb92e1286128dab43022d8575830098a546f239285ccd245f5984bd32630c63fa0a513940094630dae7494a7b00bb3ae05f6178605f8abf59142b7cbf4f22dcd013b65ea8a4cd9ea43fb06bc134d27a79ce4eaa1dfca0d09f01f30baf1b22f664660ef6c56964f34556ebfc185fb97186b1c75cad23c5805d2130da40fd4794af093687bf8edb34e524c16c4b3fb09db395be2788f4530e7d4517e946d99ed70c319496930f5e7527baf08515e2c7ae8c067dfe449065f8acacd291caab86c6d4d8cedf9bdac8c78784d7e86b45f64df5ac19859c2f92af204b48eaf76316a0839e685ab517aade552d997c91a844d0f7afe01a293cd92136bba55fb370ccf0eda2edd01c6318b6d865aba6e00ace2b88fb81fea31b4ccb8de07c4d44398a9ad12e10e278d90f3778f94c8d2b9c14eb57494317eb2b0abb52900632382c56ade4b9676324d4a5b1e60ee0a21438ec116b3e9afc60301e24b1336446b30a5b74b1367697ecbf42a11216b0fc4a69c94660f468add864e8db96d6457a13dc587e7eaa3eb0a2bb9d3176dd9f3c49a99200add59c5b04d891d6316020199d0fb1645dd355693beef9bb6995a719421c081c0bd74bbd6315f019e7049820684cfc642d2e7000e24599ceab61dbfb7bb430db9f3df094a252508e4173753e442ecd7b39eab62c2fcad83cd673ce475a7481e779c25af6f1468e8c80f4a627386a448a356bbf201a9db2a5457bc6c665fa400eddad39c0c9f942aca14a1caa8fc3892cdf9b76cde8dd44b1568dd3ec2f2e1b96422742780336d4eaaee1af32e1e35faf73712f66f9a7dcdc7d045771cf6120e336a94653cf0adefccc01e5e5c2392f363ffedcdcfd0756e93506260ae6c4b3a0ce8fbaa67c20de3bf499329aa2dbb72489f6f7b90264ab2c68cbd12715e46d6a66bad455c3bfe6524111e0eb0f8bcfc3161772a4d66e0a683d6a708d3c0f3a7953fe86b3b3f0ea6870d4c802a18409b0eabb57df767ed7368906ba25a397b2f8d463946e28e046d1605dce38358851e3df49b00b2da1e23b42b479bc9b6d0a5699562a600da19fcc2b9fd16b04076ff65e20d35623f4aad7f71a9a2a1e945cf48ea88b756fa9332929308a64e1f8adefa910c15d958f03ec12039be20f1956fd9ea91cdc07013005e0acd97172908e56b215fde7b78a1d7c95aa56c6685cc8bfe1071633e7d5f145918f708a7b8664a428ccbcd5dca303d367a349ce74be3594b4d9f2572cb65a1bef8d90f9dc0690df57d5ea84b85e659ef500174a6d8d0bd7e8312129da09491292d84f56a4d73d57f748000497660e9730a3ce38d21124bfcb7dc99c1b79450ab9ca39ff5234bb2fa530dd0db227b6526783d1395e4a1d9919bf66f6c6eed075def20c33fe2529836786dea5507924e00497c8d8a8b603697c5def2c010201c64ce87d51d3cf55278402592830006b14c3959c596656e287fabdef58f9a40da2d072666611a7708291483e2aa8f8d596d87b7c9740eabc3b12d8702bf4130be997c6b54e3a565866c17632ed3d9f4afb1245f4c41b824f262aca06b307e167f7606d4cc");
        let ct = chacha20_poly1305_encrypt(&key, &nonce, &aad, &pt);
        assert_eq!(ct, expected, "aead long encrypt");
        let dec = chacha20_poly1305_decrypt(&key, &nonce, &aad, &expected).expect("aead long decrypt");
        assert_eq!(dec, pt);
    }

    #[test]
    fn x25519_high_bit_u() {
        let mut scalar = [0u8; 32];
        for i in 0..32 { scalar[i] = i as u8; }
        let mut u = [0u8; 32];
        for i in 0..32 { u[i] = (i as u32 * 3 + 1) as u8; }
        u[31] |= 0x80;
        let out = x25519(&scalar, &u);
        assert_eq!(hex(&out), "23527541d56decd113a2a9e2acdc44eef0ad75f1f6057ed26c7731e62603114b");
    }

    #[test]
    fn aes_block_vectors() {
        let pt128: [u8; 16] = unhex("00112233445566778899aabbccddeeff").try_into().unwrap();
        let mut b = pt128;
        Aes::new(&unhex("000102030405060708090a0b0c0d0e0f")).encrypt_block(&mut b);
        assert_eq!(hex(&b), "69c4e0d86a7b0430d8cdb78070b4c55a", "aes-128");
        let mut b = pt128;
        Aes::new(&unhex("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f"))
            .encrypt_block(&mut b);
        assert_eq!(hex(&b), "8ea2b7ca516745bfeafc49904b496089", "aes-256");
    }

    #[test]
    fn aes_gcm_vectors() {
        let mut iv = [0u8; 12];
        for i in 0..12 { iv[i] = i as u8; }
        let aad: Vec<u8> = (20..40u32).map(|i| i as u8).collect();
        // AES-128-GCM
        let key128: Vec<u8> = (0..16u32).map(|i| i as u8).collect();
        let pt128: Vec<u8> = (0..60u32).map(|i| ((i * 3 + 1) & 0xff) as u8).collect();
        let expected128 = unhex("9268a0c46b0be44252ce7ea8138b5b2682122ddc6eadbeb0af6dbe7f411cf932e4c0bc9d99f0c4953988766545015c1c5d0b836a992795dd87e2dd609c2a84db349703558cd733c144e3d9f3");
        assert_eq!(aes_gcm_encrypt(&key128, &iv, &aad, &pt128), expected128, "gcm128 encrypt");
        assert_eq!(
            aes_gcm_decrypt(&key128, &iv, &aad, &expected128).unwrap(),
            pt128,
            "gcm128 decrypt"
        );
        let mut tampered = expected128.clone();
        tampered[0] ^= 1;
        assert!(aes_gcm_decrypt(&key128, &iv, &aad, &tampered).is_none());
        // AES-256-GCM
        let key256: Vec<u8> = (0..32u32).map(|i| i as u8).collect();
        let pt256: Vec<u8> = (0..37u32).map(|i| ((i * 5 + 2) & 0xff) as u8).collect();
        let expected256 = unhex("4505da0ad3fee23ea76ea3b28faa3020d181db5596102f094218610c93fa982fa3b7024d19ebda6fe9a23c979ab9b73dbc65bf0da8");
        assert_eq!(aes_gcm_encrypt(&key256, &iv, &aad, &pt256), expected256, "gcm256 encrypt");
        assert_eq!(
            aes_gcm_decrypt(&key256, &iv, &aad, &expected256).unwrap(),
            pt256,
            "gcm256 decrypt"
        );
    }


}
