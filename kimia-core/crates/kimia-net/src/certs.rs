//! Minimal big-integer arithmetic, RSA/ECDSA signature verification
//! and X.509 certificate parsing/chain validation for the TLS 1.3
//! client. Written from the public specifications (RFC 8017,
//! FIPS 186-4, RFC 5280); no external dependencies.

use crate::crypto::{sha256, sha384};

// ---------- BigUint (little-endian limbs) ----------

#[derive(Clone, Debug, PartialEq)]
pub struct BigUint {
    limbs: Vec<u64>,
}

impl BigUint {
    pub fn zero() -> BigUint {
        BigUint { limbs: Vec::new() }
    }
    pub fn one() -> BigUint {
        BigUint { limbs: vec![1] }
    }
    pub fn from_u64(x: u64) -> BigUint {
        if x == 0 {
            BigUint::zero()
        } else {
            BigUint { limbs: vec![x] }
        }
    }
    pub fn from_be_bytes(bytes: &[u8]) -> BigUint {
        let mut limbs = Vec::new();
        let mut i = bytes.len();
        while i >= 8 {
            let mut arr = [0u8; 8];
            arr.copy_from_slice(&bytes[i - 8..i]);
            limbs.push(u64::from_be_bytes(arr));
            i -= 8;
        }
        if i > 0 {
            let mut v: u64 = 0;
            for &b in &bytes[..i] {
                v = (v << 8) | b as u64;
            }
            limbs.push(v);
        }
        let mut result = BigUint { limbs };
        result.normalize();
        result
    }
    pub fn to_be_bytes(&self, len: usize) -> Vec<u8> {
        let mut out = vec![0u8; len];
        for (i, &limb) in self.limbs.iter().enumerate() {
            let pos_from_end = i * 8;
            if pos_from_end >= len {
                break;
            }
            let be = limb.to_be_bytes();
            for j in 0..8 {
                let idx = pos_from_end + j;
                if idx < len {
                    out[len - 1 - idx] = be[7 - j];
                }
            }
        }
        out
    }
    fn normalize(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
    }
    pub fn is_zero(&self) -> bool {
        self.limbs.iter().all(|&x| x == 0)
    }
    pub fn bit_len(&self) -> usize {
        match self.limbs.last() {
            None => 0,
            Some(&top) => (self.limbs.len() - 1) * 64 + (64 - top.leading_zeros() as usize),
        }
    }
    pub fn bit(&self, i: usize) -> bool {
        let limb = i / 64;
        limb < self.limbs.len() && (self.limbs[limb] >> (i % 64)) & 1 == 1
    }
    pub fn cmp_abs(&self, other: &BigUint) -> std::cmp::Ordering {
        let a = self.bit_len();
        let b = other.bit_len();
        if a != b {
            return a.cmp(&b);
        }
        for i in (0..self.limbs.len()).rev() {
            let av = self.limbs.get(i).copied().unwrap_or(0);
            let bv = other.limbs.get(i).copied().unwrap_or(0);
            if av != bv {
                return av.cmp(&bv);
            }
        }
        std::cmp::Ordering::Equal
    }
    fn add(&self, other: &BigUint) -> BigUint {
        let n = self.limbs.len().max(other.limbs.len());
        let mut out = Vec::with_capacity(n + 1);
        let mut carry: u128 = 0;
        for i in 0..n {
            let a = self.limbs.get(i).copied().unwrap_or(0) as u128;
            let b = other.limbs.get(i).copied().unwrap_or(0) as u128;
            let v = a + b + carry;
            out.push(v as u64);
            carry = v >> 64;
        }
        if carry > 0 {
            out.push(carry as u64);
        }
        let mut r = BigUint { limbs: out };
        r.normalize();
        r
    }
    /// self - other; requires self >= other.
    fn sub(&self, other: &BigUint) -> BigUint {
        let mut out = Vec::with_capacity(self.limbs.len());
        let mut borrow: u64 = 0;
        for i in 0..self.limbs.len() {
            let a = self.limbs[i];
            let b = other.limbs.get(i).copied().unwrap_or(0);
            let (v1, b1) = a.overflowing_sub(b);
            let (v2, b2) = v1.overflowing_sub(borrow);
            out.push(v2);
            borrow = (b1 || b2) as u64;
        }
        let mut r = BigUint { limbs: out };
        r.normalize();
        r
    }
    fn mul(&self, other: &BigUint) -> BigUint {
        if self.is_zero() || other.is_zero() {
            return BigUint::zero();
        }
        let mut out = vec![0u64; self.limbs.len() + other.limbs.len()];
        for (i, &a) in self.limbs.iter().enumerate() {
            let mut carry: u128 = 0;
            for (j, &b) in other.limbs.iter().enumerate() {
                let v = a as u128 * b as u128 + out[i + j] as u128 + carry;
                out[i + j] = v as u64;
                carry = v >> 64;
            }
            out[i + other.limbs.len()] = carry as u64;
        }
        let mut r = BigUint { limbs: out };
        r.normalize();
        r
    }
    fn shl(&self, bits: usize) -> BigUint {
        if self.is_zero() {
            return BigUint::zero();
        }
        let limb_shift = bits / 64;
        let bit_shift = bits % 64;
        let mut out = vec![0u64; limb_shift];
        let mut carry: u64 = 0;
        for &limb in &self.limbs {
            out.push((limb << bit_shift) | carry);
            carry = if bit_shift == 0 {
                0
            } else {
                limb >> (64 - bit_shift)
            };
        }
        if carry > 0 {
            out.push(carry);
        }
        let mut r = BigUint { limbs: out };
        r.normalize();
        r
    }
    /// Bitwise long division (simple, plenty fast for verifies).
    fn divmod(&self, divisor: &BigUint) -> (BigUint, BigUint) {
        assert!(!divisor.is_zero());
        if self.cmp_abs(divisor) == std::cmp::Ordering::Less {
            return (BigUint::zero(), self.clone());
        }
        let mut remainder = self.clone();
        let mut quotient = BigUint::zero();
        let mut shift = self.bit_len() - divisor.bit_len();
        loop {
            let shifted = divisor.shl(shift);
            if shifted.cmp_abs(&remainder) != std::cmp::Ordering::Greater {
                remainder = remainder.sub(&shifted);
                let qbit = BigUint::one().shl(shift);
                quotient = quotient.add(&qbit);
            }
            if shift == 0 {
                break;
            }
            shift -= 1;
        }
        (quotient, remainder)
    }
    pub fn modmul(&self, other: &BigUint, modulus: &BigUint) -> BigUint {
        self.mul(other).divmod(modulus).1
    }
    pub fn modpow(&self, exp: &BigUint, modulus: &BigUint) -> BigUint {
        let mut result = BigUint::one();
        let mut base = self.divmod(modulus).1;
        for i in 0..exp.bit_len() {
            if exp.bit(i) {
                result = result.modmul(&base, modulus);
            }
            base = base.modmul(&base, modulus);
        }
        result
    }
    /// Modular inverse via Fermat's little theorem (prime modulus).
    pub fn modinv_prime(&self, prime: &BigUint) -> BigUint {
        let exp = prime.sub(&BigUint::from_u64(2));
        self.modpow(&exp, prime)
    }
    fn modadd(&self, other: &BigUint, modulus: &BigUint) -> BigUint {
        let a = self.divmod(modulus).1;
        let b = other.divmod(modulus).1;
        let s = a.add(&b);
        if s.cmp_abs(modulus) != std::cmp::Ordering::Less {
            s.sub(modulus)
        } else {
            s
        }
    }
    fn modsub(&self, other: &BigUint, modulus: &BigUint) -> BigUint {
        let a = self.divmod(modulus).1;
        let b = other.divmod(modulus).1;
        if a.cmp_abs(&b) == std::cmp::Ordering::Less {
            a.add(modulus).sub(&b)
        } else {
            a.sub(&b)
        }
    }
}

fn big_from_hex(s: &str) -> BigUint {
    let bytes: Vec<u8> = (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap_or(0))
        .collect();
    BigUint::from_be_bytes(&bytes)
}

// ---------- Signature verification ----------

#[derive(Clone, Debug)]
pub enum PublicKey {
    Rsa { modulus: BigUint, exponent: BigUint },
    Ec { curve: CurveId, x: BigUint, y: BigUint },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum HashAlg {
    Sha256,
    Sha384,
}

impl HashAlg {
    fn digest(&self, data: &[u8]) -> Vec<u8> {
        match self {
            HashAlg::Sha256 => sha256(data).to_vec(),
            HashAlg::Sha384 => sha384(data).to_vec(),
        }
    }
    fn digest_info_prefix(&self) -> &'static [u8] {
        // DER DigestInfo prefixes (RFC 8017 section 9.2 note 1).
        match self {
            HashAlg::Sha256 => &[
                0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02,
                0x01, 0x05, 0x00, 0x04, 0x20,
            ],
            HashAlg::Sha384 => &[
                0x30, 0x41, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02,
                0x02, 0x05, 0x00, 0x04, 0x30,
            ],
        }
    }
}

/// Verify an RSA PKCS#1 v1.5 signature (RFC 8017 section 8.2.2).
pub fn rsa_pkcs1_verify(
    key: &PublicKey,
    hash: HashAlg,
    message: &[u8],
    signature: &[u8],
) -> bool {
    let (n, e) = match key {
        PublicKey::Rsa { modulus, exponent } => (modulus, exponent),
        _ => return false,
    };
    let k = (n.bit_len() + 7) / 8;
    if signature.len() != k {
        return false;
    }
    let s = BigUint::from_be_bytes(signature);
    if s.cmp_abs(n) != std::cmp::Ordering::Less {
        return false;
    }
    let m = s.modpow(e, n);
    let em = m.to_be_bytes(k);
    // Expected: 00 01 FF..FF 00 || DigestInfo || H
    let digest = hash.digest(message);
    let prefix = hash.digest_info_prefix();
    if k < prefix.len() + digest.len() + 11 {
        return false;
    }
    if em[0] != 0x00 || em[1] != 0x01 {
        return false;
    }
    let sep = k - prefix.len() - digest.len() - 1;
    for &b in &em[2..sep] {
        if b != 0xff {
            return false;
        }
    }
    if em[sep] != 0x00 {
        return false;
    }
    &em[sep + 1..sep + 1 + prefix.len()] == prefix
        && &em[k - digest.len()..] == digest.as_slice()
}

/// MGF1 (RFC 8017 section B.2.1) instantiated with the given hash.
fn mgf1(hash: HashAlg, seed: &[u8], mask_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(mask_len);
    let mut counter: u32 = 0;
    while out.len() < mask_len {
        let mut input = seed.to_vec();
        input.extend_from_slice(&counter.to_be_bytes());
        out.extend_from_slice(&hash.digest(&input));
        counter += 1;
    }
    out.truncate(mask_len);
    out
}

/// Verify an RSA-PSS signature with MGF1 using the same hash, and a
/// discovered salt length (RFC 8017 section 9.1.2).
pub fn rsa_pss_verify(key: &PublicKey, hash: HashAlg, message: &[u8], signature: &[u8]) -> bool {
    let (n, e) = match key {
        PublicKey::Rsa { modulus, exponent } => (modulus, exponent),
        _ => return false,
    };
    let em_bits = n.bit_len() - 1;
    let em_len = (em_bits + 7) / 8;
    let k = (n.bit_len() + 7) / 8;
    if signature.len() != k {
        return false;
    }
    let s = BigUint::from_be_bytes(signature);
    if s.cmp_abs(n) != std::cmp::Ordering::Less {
        return false;
    }
    let m = s.modpow(e, n);
    let em = m.to_be_bytes(em_len);
    let h_len = match hash {
        HashAlg::Sha256 => 32,
        HashAlg::Sha384 => 48,
    };
    if em_len < h_len + 34 {
        return false;
    }
    if em[em_len - 1] != 0xbc {
        return false;
    }
    let db_len = em_len - h_len - 1;
    let db_masked = &em[..db_len];
    let h = &em[db_len..db_len + h_len];
    let mask = mgf1(hash, h, db_len);
    let mut db: Vec<u8> = db_masked.iter().zip(mask.iter()).map(|(a, b)| a ^ b).collect();
    // Clear the leftmost bits beyond emBits.
    let excess = em_len * 8 - em_bits;
    if excess >= 8 {
        return false;
    }
    db[0] &= 0xffu8 >> excess;
    // DB = PS(00..) || 01 || salt
    let mut idx = 0;
    while idx < db.len() && db[idx] == 0x00 {
        idx += 1;
    }
    if idx >= db.len() || db[idx] != 0x01 {
        return false;
    }
    let salt = &db[idx + 1..];
    // M' = 00*8 || mHash || salt
    let m_hash = hash.digest(message);
    let mut m_prime = vec![0u8; 8];
    m_prime.extend_from_slice(&m_hash);
    m_prime.extend_from_slice(salt);
    hash.digest(&m_prime).as_slice() == h
}

// ---------- ECDSA over NIST P-256/P-384 (FIPS 186-4) ----------

/// NIST curve identifier. Both curves have a = p - 3.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CurveId {
    P256,
    P384,
}

impl CurveId {
    fn prime(&self) -> BigUint {
        match self {
            CurveId::P256 => {
                big_from_hex("FFFFFFFF00000001000000000000000000000000FFFFFFFFFFFFFFFFFFFFFFFF")
            }
            CurveId::P384 => big_from_hex(
                "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEFFFFFFFF0000000000000000FFFFFFFF",
            ),
        }
    }
    fn b(&self) -> BigUint {
        match self {
            CurveId::P256 => {
                big_from_hex("5AC635D8AA3A93E7B3EBBD55769886BC651D06B0CC53B0F63BCE3C3E27D2604B")
            }
            CurveId::P384 => big_from_hex(
                "B3312FA7E23EE7E4988E056BE3F82D19181D9C6EFE8141120314088F5013875AC656398D8A2ED19D2A85C8EDD3EC2AEF",
            ),
        }
    }
    fn generator(&self) -> (BigUint, BigUint) {
        match self {
            CurveId::P256 => (
                big_from_hex("6B17D1F2E12C4247F8BCE6E563A440F277037D812DEB33A0F4A13945D898C296"),
                big_from_hex("4FE342E2FE1A7F9B8EE7EB4A7C0F9E162BCE33576B315ECECBB6406837BF51F5"),
            ),
            CurveId::P384 => (
                big_from_hex(
                    "AA87CA22BE8B05378EB1C71EF320AD746E1D3B628BA79B9859F741E082542A385502F25DBF55296C3A545E3872760AB7",
                ),
                big_from_hex(
                    "3617DE4A96262C6F5D9E98BF9292DC29F8F41DBD289A147CE9DA3113B5F0B8C00A60B1CE1D7E819D7A431D7C90EA0E5F",
                ),
            ),
        }
    }
    fn order(&self) -> BigUint {
        match self {
            CurveId::P256 => {
                big_from_hex("FFFFFFFF00000000FFFFFFFFFFFFFFFFBCE6FAADA7179E84F3B9CAC2FC632551")
            }
            CurveId::P384 => big_from_hex(
                "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFC7634D81F4372DDF581A0DB248B0A77AECEC196ACCC52973",
            ),
        }
    }
    fn coord_len(&self) -> usize {
        match self {
            CurveId::P256 => 32,
            CurveId::P384 => 48,
        }
    }
}

#[derive(Clone, Debug)]
struct Jacobian {
    x: BigUint,
    y: BigUint,
    z: BigUint, // z == 0 means the point at infinity
}

trait ModOps {
    fn mul_mod(&self, other: &BigUint, modulus: &BigUint) -> BigUint;
    fn sqr_mod(&self, modulus: &BigUint) -> BigUint;
}

impl ModOps for BigUint {
    fn mul_mod(&self, other: &BigUint, modulus: &BigUint) -> BigUint {
        self.modmul(other, modulus)
    }
    fn sqr_mod(&self, modulus: &BigUint) -> BigUint {
        self.modmul(self, modulus)
    }
}

impl Jacobian {
    fn infinity() -> Jacobian {
        Jacobian {
            x: BigUint::zero(),
            y: BigUint::one(),
            z: BigUint::zero(),
        }
    }
    fn from_affine(x: BigUint, y: BigUint) -> Jacobian {
        Jacobian {
            x,
            y,
            z: BigUint::one(),
        }
    }
    fn is_infinity(&self) -> bool {
        self.z.is_zero()
    }
    // Point doubling for a = -3 (optimized formula).
    fn double(&self, curve: CurveId) -> Jacobian {
        let p = curve.prime();
        if self.is_infinity() || self.y.is_zero() {
            return Jacobian::infinity();
        }
        let delta = self.z.sqr_mod(&p);
        let gamma = self.y.sqr_mod(&p);
        let beta = self.x.mul_mod(&gamma, &p);
        let alpha = {
            let t1 = self.x.add(&delta);
            let t2 = self.x.modsub(&delta, &p);
            let t3 = t1.mul_mod(&t2, &p);
            t3.mul_mod(&BigUint::from_u64(3), &p)
        };
        let x3 = alpha.sqr_mod(&p).modsub(&beta.mul_mod(&BigUint::from_u64(8), &p), &p);
        let z3 = self.y.add(&self.z).sqr_mod(&p).modsub(&gamma.add(&delta), &p);
        let y3 = {
            let t = beta.mul_mod(&BigUint::from_u64(4), &p);
            let t2 = t.modsub(&x3, &p);
            alpha.mul_mod(&t2, &p).modsub(
                &gamma.sqr_mod(&p).mul_mod(&BigUint::from_u64(8), &p),
                &p,
            )
        };
        Jacobian { x: x3, y: y3, z: z3 }
    }
    fn add(&self, other: &Jacobian, curve: CurveId) -> Jacobian {
        let p = curve.prime();
        if self.is_infinity() {
            return other.clone();
        }
        if other.is_infinity() {
            return self.clone();
        }
        let z1z1 = self.z.sqr_mod(&p);
        let z2z2 = other.z.sqr_mod(&p);
        let u1 = self.x.mul_mod(&z2z2, &p);
        let u2 = other.x.mul_mod(&z1z1, &p);
        let s1 = self.y.mul_mod(&other.z.mul_mod(&z2z2, &p), &p);
        let s2 = other.y.mul_mod(&self.z.mul_mod(&z1z1, &p), &p);
        if u1.cmp_abs(&u2) == std::cmp::Ordering::Equal {
            if s1.cmp_abs(&s2) != std::cmp::Ordering::Equal {
                return Jacobian::infinity();
            }
            return self.double(curve);
        }
        let h = u2.modsub(&u1, &p);
        let i = h.mul_mod(&BigUint::from_u64(2), &p).sqr_mod(&p);
        let j = h.mul_mod(&i, &p);
        let r = s2.modsub(&s1, &p).mul_mod(&BigUint::from_u64(2), &p);
        let v = u1.mul_mod(&i, &p);
        let x3 = r.sqr_mod(&p).modsub(&j.add(&v.mul_mod(&BigUint::from_u64(2), &p)), &p);
        let y3 = {
            let t = v.modsub(&x3, &p);
            r.mul_mod(&t, &p).modsub(&s1.mul_mod(&j, &p).mul_mod(&BigUint::from_u64(2), &p), &p)
        };
        let z3 = self
            .z
            .add(&other.z)
            .sqr_mod(&p)
            .modsub(&z1z1.add(&z2z2), &p)
            .mul_mod(&h, &p);
        Jacobian { x: x3, y: y3, z: z3 }
    }
    fn to_affine(&self, curve: CurveId) -> Option<(BigUint, BigUint)> {
        if self.is_infinity() {
            return None;
        }
        let p = curve.prime();
        let zinv = self.z.modinv_prime(&p);
        let zinv2 = zinv.sqr_mod(&p);
        let zinv3 = zinv2.mul_mod(&zinv, &p);
        Some((self.x.mul_mod(&zinv2, &p), self.y.mul_mod(&zinv3, &p)))
    }
}

fn scalar_mul(k: &BigUint, affine: &(BigUint, BigUint), curve: CurveId) -> Jacobian {
    let mut result = Jacobian::infinity();
    let base = Jacobian::from_affine(affine.0.clone(), affine.1.clone());
    for i in (0..k.bit_len()).rev() {
        result = result.double(curve);
        if k.bit(i) {
            result = result.add(&base, curve);
        }
    }
    result
}

/// Verify an ECDSA signature on the key's curve. `signature` is
/// raw `r || s` for TLS, or a DER SEQUENCE when `der` is true.
pub fn ecdsa_verify(
    key: &PublicKey,
    hash: HashAlg,
    message: &[u8],
    signature: &[u8],
    der: bool,
) -> bool {
    let (curve, qx, qy) = match key {
        PublicKey::Ec { curve, x, y } => (*curve, x.clone(), y.clone()),
        _ => return false,
    };
    let coord = curve.coord_len();
    let (r_bytes, s_bytes): (Vec<u8>, Vec<u8>) = if der {
        match parse_der_ecdsa_sig(signature) {
            Some(pair) => pair,
            None => return false,
        }
    } else {
        if signature.len() != 2 * coord {
            return false;
        }
        (signature[..coord].to_vec(), signature[coord..].to_vec())
    };
    let n = curve.order();
    let r = BigUint::from_be_bytes(&r_bytes);
    let s = BigUint::from_be_bytes(&s_bytes);
    if r.is_zero() || s.is_zero() {
        return false;
    }
    if r.cmp_abs(&n) != std::cmp::Ordering::Less || s.cmp_abs(&n) != std::cmp::Ordering::Less {
        return false;
    }
    // e = leftmost bits of H(message), truncated to len(n) bits.
    let digest = hash.digest(message);
    let mut e = BigUint::from_be_bytes(&digest);
    let n_bits = n.bit_len();
    if e.bit_len() > n_bits {
        let shift = BigUint::one().shl(e.bit_len() - n_bits);
        e = e.divmod(&shift).0;
    }
    let w = s.modinv_prime(&n);
    let u1 = e.mul_mod(&w, &n);
    let u2 = r.mul_mod(&w, &n);
    let point_g = scalar_mul(&u1, &curve.generator(), curve);
    let point_q = scalar_mul(&u2, &(qx, qy), curve);
    let point = point_g.add(&point_q, curve);
    match point.to_affine(curve) {
        Some((x, _)) => x.divmod(&n).1.cmp_abs(&r) == std::cmp::Ordering::Equal,
        None => false,
    }
}

/// On-curve check used before trusting a presented EC key.
pub fn ec_on_curve(curve: CurveId, x: &BigUint, y: &BigUint) -> bool {
    let p = curve.prime();
    if x.cmp_abs(&p) != std::cmp::Ordering::Less || y.cmp_abs(&p) != std::cmp::Ordering::Less {
        return false;
    }
    // y^2 == x^3 - 3x + b (mod p)
    let lhs = y.sqr_mod(&p);
    let a = p.sub(&BigUint::from_u64(3));
    let rhs = x
        .modmul(x, &p)
        .mul_mod(x, &p)
        .modadd(&a.mul_mod(x, &p), &p)
        .modadd(&curve.b(), &p);
    lhs.cmp_abs(&rhs) == std::cmp::Ordering::Equal
}


fn parse_der_ecdsa_sig(sig: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    // SEQUENCE { INTEGER r, INTEGER s }
    let (_, body, _) = read_tlv(sig, 0)?;
    let (r_tag, r_body, next) = read_tlv(body, 0)?;
    if r_tag != 0x02 {
        return None;
    }
    let (s_tag, s_body, _) = read_tlv(body, next)?;
    if s_tag != 0x02 {
        return None;
    }
    Some((trim_leading_zero(r_body), trim_leading_zero(s_body)))
}

fn trim_leading_zero(mut b: &[u8]) -> Vec<u8> {
    while b.len() > 1 && b[0] == 0 {
        b = &b[1..];
    }
    b.to_vec()
}

// ---------- Minimal DER / X.509 parsing (RFC 5280) ----------

/// Reads one TLV at `offset`. Returns (tag, content, next_offset).
pub fn read_tlv(data: &[u8], offset: usize) -> Option<(u8, &[u8], usize)> {
    if offset + 2 > data.len() {
        return None;
    }
    let tag = data[offset];
    let first_len = data[offset + 1];
    let (len, header) = if first_len & 0x80 == 0 {
        (first_len as usize, 2usize)
    } else {
        let n = (first_len & 0x7f) as usize;
        if n == 0 || n > 4 || offset + 2 + n > data.len() {
            return None;
        }
        let mut v: usize = 0;
        for i in 0..n {
            v = (v << 8) | data[offset + 2 + i] as usize;
        }
        (v, 2 + n)
    };
    let end = offset + header + len;
    if end > data.len() {
        return None;
    }
    Some((tag, &data[offset + header..end], end))
}

fn children(content: &[u8]) -> Vec<(u8, &[u8], usize, usize)> {
    // (tag, content, start, end) for each child TLV.
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < content.len() {
        match read_tlv(content, pos) {
            Some((tag, body, next)) => {
                out.push((tag, body, pos, next));
                pos = next;
            }
            None => break,
        }
    }
    out
}

fn oid_to_string(content: &[u8]) -> String {
    if content.is_empty() {
        return String::new();
    }
    let mut parts: Vec<u64> = vec![
        (content[0] / 40) as u64,
        (content[0] % 40) as u64,
    ];
    let mut value: u64 = 0;
    for &b in &content[1..] {
        value = (value << 7) | (b & 0x7f) as u64;
        if b & 0x80 == 0 {
            parts.push(value);
            value = 0;
        }
    }
    parts
        .iter()
        .map(|p| p.to_string())
        .collect::<Vec<_>>()
        .join(".")
}

#[derive(Clone, Debug)]
pub struct Certificate {
    pub der: Vec<u8>,
    pub tbs: Vec<u8>,
    pub issuer_der: Vec<u8>,
    pub subject_der: Vec<u8>,
    pub not_before: i64,
    pub not_after: i64,
    pub san_dns: Vec<String>,
    pub common_name: Option<String>,
    pub is_ca: Option<bool>,
    pub public_key: PublicKey,
    pub signature_oid: String,
    pub signature: Vec<u8>,
}

fn parse_time(tag: u8, content: &[u8]) -> Option<i64> {
    let text = std::str::from_utf8(content).ok()?;
    let digits: String = text.chars().take_while(|c| c.is_ascii_digit()).collect();
    let (year, rest) = if tag == 0x17 {
        // UTCTime YYMMDDHHMM[SS]
        if digits.len() < 10 {
            return None;
        }
        let yy: i64 = digits[0..2].parse().ok()?;
        let year = if yy >= 50 { 1900 + yy } else { 2000 + yy };
        (year, &digits[2..])
    } else {
        // GeneralizedTime YYYYMMDDHHMM[SS]
        if digits.len() < 12 {
            return None;
        }
        let year: i64 = digits[0..4].parse().ok()?;
        (year, &digits[4..])
    };
    if rest.len() < 8 {
        return None;
    }
    let month: i64 = rest[0..2].parse().ok()?;
    let day: i64 = rest[2..4].parse().ok()?;
    let hour: i64 = rest[4..6].parse().ok()?;
    let minute: i64 = rest[6..8].parse().ok()?;
    let second: i64 = if rest.len() >= 10 {
        rest[8..10].parse().ok()?
    } else {
        0
    };
    Some(unix_from_civil(year, month as u64, day as u64) + hour * 3600 + minute * 60 + second)
}

/// Days-from-civil algorithm (Howard Hinnant's public-domain math).
fn unix_from_civil(y_in: i64, m: u64, d: u64) -> i64 {
    let mut y = y_in;
    if m <= 2 {
        y -= 1;
    }
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146097 + doe as i64 - 719468) * 86400
}

fn parse_name_string(name_content: &[u8]) -> Option<String> {
    // Name ::= SEQUENCE OF SET OF SEQUENCE { OID, value }. Find CN
    // (2.5.4.3) anywhere in the RDNs.
    for (tag, set_body, _, _) in children(name_content) {
        if tag != 0x31 {
            continue;
        }
        for (t2, atv_body, _, _) in children(set_body) {
            if t2 != 0x30 {
                continue;
            }
            let parts = children(atv_body);
            if parts.len() < 2 {
                continue;
            }
            if parts[0].0 == 0x06 && oid_to_string(parts[0].1) == "2.5.4.3" {
                return std::str::from_utf8(parts[1].1).ok().map(|s| s.to_string());
            }
        }
    }
    None
}

pub fn parse_certificate(der: &[u8]) -> Option<Certificate> {
    let (tag, cert_body) = {
        let (t, body, _) = read_tlv(der, 0)?;
        if t != 0x30 {
            return None;
        }
        (t, body)
    };
    let _ = tag;
    let top = children(cert_body);
    if top.len() < 3 {
        return None;
    }
    // tbsCertificate (raw, for signature verification)
    let tbs_range = &cert_body[top[0].2..top[0].3];
    let tbs = tbs_range.to_vec();
    // signatureAlgorithm
    let sig_alg_parts = children(top[1].1);
    let signature_oid = if !sig_alg_parts.is_empty() && sig_alg_parts[0].0 == 0x06 {
        oid_to_string(sig_alg_parts[0].1)
    } else {
        String::new()
    };
    // signatureValue BIT STRING (first content byte = unused bits)
    let signature = if top[2].0 == 0x03 && !top[2].1.is_empty() {
        top[2].1[1..].to_vec()
    } else {
        Vec::new()
    };

    let tbs_children = children(top[0].1);
    let mut idx = 0;
    // Optional version [0] EXPLICIT
    if !tbs_children.is_empty() && tbs_children[0].0 == 0xa0 {
        idx = 1;
    }
    // serialNumber, signature, issuer, validity, subject, spki
    if tbs_children.len() < idx + 6 {
        return None;
    }
    let issuer = &tbs_children[idx + 2];
    let issuer_der = slice_child(cert_body, top[0].2, issuer.2, issuer.3)?;
    let validity = children(tbs_children[idx + 3].1);
    if validity.len() < 2 {
        return None;
    }
    let not_before = parse_time(validity[0].0, validity[0].1)?;
    let not_after = parse_time(validity[1].0, validity[1].1)?;
    let subject = &tbs_children[idx + 4];
    let subject_der = slice_child(cert_body, top[0].2, subject.2, subject.3)?;
    let common_name = parse_name_string(subject.1);
    let spki = &tbs_children[idx + 5];
    let public_key = parse_spki(spki.1)?;
    // Extensions: look for [3] EXPLICIT after spki.
    let mut san_dns: Vec<String> = Vec::new();
    let mut is_ca: Option<bool> = None;
    for child in &tbs_children[idx + 6..] {
        if child.0 != 0xa3 {
            continue;
        }
        // Inside [3] is the extensions SEQUENCE.
        let Some((seq_tag, seq_body, _)) = read_tlv(child.1, 0) else {
            continue;
        };
        if seq_tag != 0x30 {
            continue;
        }
        for ext in children(seq_body) {
            if ext.0 != 0x30 {
                continue;
            }
            let parts = children(ext.1);
            if parts.is_empty() || parts[0].0 != 0x06 {
                continue;
            }
            let oid = oid_to_string(parts[0].1);
            // Value is the last OCTET STRING part.
            let value_part = parts.iter().rfind(|p| p.0 == 0x04);
            let Some(value_part) = value_part else {
                continue;
            };
            if oid == "2.5.29.17" {
                // subjectAltName: SEQUENCE OF GeneralName; dNSName = [2]
                if let Some((t, names_body, _)) = read_tlv(value_part.1, 0) {
                    if t == 0x30 {
                        for name in children(names_body) {
                            if name.0 == 0x82 {
                                if let Ok(s) = std::str::from_utf8(name.1) {
                                    san_dns.push(s.to_string());
                                }
                            }
                        }
                    }
                }
            } else if oid == "2.5.29.19" {
                // basicConstraints: SEQUENCE { BOOLEAN cA DEFAULT FALSE, ... }
                if let Some((t, bc_body, _)) = read_tlv(value_part.1, 0) {
                    if t == 0x30 {
                        let mut ca = false;
                        for item in children(bc_body) {
                            if item.0 == 0x01 && !item.1.is_empty() {
                                ca = item.1[0] != 0;
                            }
                        }
                        is_ca = Some(ca);
                    }
                }
            }
        }
    }

    Some(Certificate {
        der: der.to_vec(),
        tbs,
        issuer_der,
        subject_der,
        not_before,
        not_after,
        san_dns,
        common_name,
        is_ca,
        public_key,
        signature_oid,
        signature,
    })
}

/// Absolute offset of the first child's content within `data`, given
/// the child's TLV start offset.
fn find_child_offset(data: &[u8], child_start: usize, _which: usize) -> Option<usize> {
    let (_, _, next) = read_tlv(data, child_start)?;
    let _ = next;
    // header length = child content start - child start; content
    // starts right after tag+length bytes.
    let first_len = *data.get(child_start + 1)?;
    let header = if first_len & 0x80 == 0 {
        2
    } else {
        2 + (first_len & 0x7f) as usize
    };
    Some(child_start + header)
}

/// Slices child `from..to` (offsets relative to the parent's content)
/// out of `data`, where `parent_start` is the parent TLV's start.
fn slice_child(data: &[u8], parent_start: usize, from: usize, to: usize) -> Option<Vec<u8>> {
    let content_start = find_child_offset(data, parent_start, 0)?;
    let s = content_start + from;
    let e = content_start + to;
    if e > data.len() || s > e {
        return None;
    }
    Some(data[s..e].to_vec())
}

fn parse_spki(spki_content: &[u8]) -> Option<PublicKey> {
    let parts = children(spki_content);
    if parts.len() < 2 {
        return None;
    }
    let alg_parts = children(parts[0].1);
    if alg_parts.is_empty() || alg_parts[0].0 != 0x06 {
        return None;
    }
    let oid = oid_to_string(alg_parts[0].1);
    let bit_string = parts[1].1;
    if bit_string.is_empty() {
        return None;
    }
    let key_bytes = &bit_string[1..]; // skip unused-bits byte
    match oid.as_str() {
        "1.2.840.113549.1.1.1" => {
            // RSAPublicKey ::= SEQUENCE { modulus INTEGER, exponent INTEGER }
            let (t, body, _) = read_tlv(key_bytes, 0)?;
            if t != 0x30 {
                return None;
            }
            let ints = children(body);
            if ints.len() < 2 {
                return None;
            }
            Some(PublicKey::Rsa {
                modulus: BigUint::from_be_bytes(ints[0].1),
                exponent: BigUint::from_be_bytes(ints[1].1),
            })
        }
        "1.2.840.10045.2.1" => {
            // EC: named-curve params (prime256v1 / secp384r1) and an
            // uncompressed point 04 || X || Y.
            if alg_parts.len() < 2 || alg_parts[1].0 != 0x06 {
                return None;
            }
            let curve = match oid_to_string(alg_parts[1].1).as_str() {
                "1.2.840.10045.3.1.7" => CurveId::P256,
                "1.3.132.0.34" => CurveId::P384,
                _ => return None,
            };
            let coord = curve.coord_len();
            if key_bytes.len() != 1 + 2 * coord || key_bytes[0] != 0x04 {
                return None;
            }
            let x = BigUint::from_be_bytes(&key_bytes[1..1 + coord]);
            let y = BigUint::from_be_bytes(&key_bytes[1 + coord..]);
            if !ec_on_curve(curve, &x, &y) {
                return None;
            }
            Some(PublicKey::Ec { curve, x, y })
        }
        _ => None,
    }
}

// ---------- Chain validation ----------

#[derive(Debug, PartialEq)]
pub enum CertError {
    Parse,
    Expired,
    NotYetValid,
    HostnameMismatch,
    UntrustedChain,
    BadSignature,
    UnsupportedSignature,
    NotCa,
    Detail(String),
}

fn verify_cert_signature(cert: &Certificate, issuer_key: &PublicKey) -> Result<(), CertError> {
    let ok = match cert.signature_oid.as_str() {
        "1.2.840.113549.1.1.11" => {
            rsa_pkcs1_verify(issuer_key, HashAlg::Sha256, &cert.tbs, &cert.signature)
        }
        "1.2.840.113549.1.1.12" => {
            rsa_pkcs1_verify(issuer_key, HashAlg::Sha384, &cert.tbs, &cert.signature)
        }
        "1.2.840.10045.4.3.2" => {
            ecdsa_verify(issuer_key, HashAlg::Sha256, &cert.tbs, &cert.signature, true)
        }
        "1.2.840.10045.4.3.3" => {
            ecdsa_verify(issuer_key, HashAlg::Sha384, &cert.tbs, &cert.signature, true)
        }
        _ => return Err(CertError::UnsupportedSignature),
    };
    if ok {
        Ok(())
    } else {
        Err(CertError::BadSignature)
    }
}

fn check_validity(cert: &Certificate, now_unix: i64) -> Result<(), CertError> {
    if now_unix < cert.not_before {
        return Err(CertError::NotYetValid);
    }
    if now_unix > cert.not_after {
        return Err(CertError::Expired);
    }
    Ok(())
}

/// Case-insensitive hostname match with single-label wildcard support.
pub fn hostname_matches(pattern: &str, hostname: &str) -> bool {
    let pattern = pattern.to_ascii_lowercase();
    let hostname = hostname.to_ascii_lowercase();
    if let Some(suffix) = pattern.strip_prefix("*.") {
        if let Some((first, rest)) = hostname.split_once('.') {
            !first.is_empty() && rest == suffix
        } else {
            false
        }
    } else {
        pattern == hostname
    }
}

fn name_prefix(der: &[u8]) -> String {
    der.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// Verifies a presented chain (leaf first) against trust anchors.
/// Returns the parsed leaf certificate on success.
pub fn verify_certificate_chain(
    presented: &[Vec<u8>],
    anchors: &[Vec<u8>],
    hostname: &str,
    now_unix: i64,
) -> Result<Certificate, CertError> {
    if presented.is_empty() {
        return Err(CertError::Parse);
    }
    let leaf = parse_certificate(&presented[0]).ok_or(CertError::Parse)?;
    check_validity(&leaf, now_unix)?;
    let names: Vec<&str> = if !leaf.san_dns.is_empty() {
        leaf.san_dns.iter().map(|s| s.as_str()).collect()
    } else if let Some(cn) = &leaf.common_name {
        vec![cn.as_str()]
    } else {
        Vec::new()
    };
    if !names.iter().any(|n| hostname_matches(n, hostname)) {
        return Err(CertError::HostnameMismatch);
    }
    let mut chain: Vec<Certificate> = Vec::new();
    for der in &presented[1..] {
        chain.push(parse_certificate(der).ok_or(CertError::Parse)?);
    }
    let anchor_certs: Vec<Certificate> = anchors
        .iter()
        .filter_map(|der| parse_certificate(der))
        .collect();

    let mut current = leaf.clone();
    for _ in 0..16 {
        // Find the issuer among presented intermediates, then anchors.
        let issuer_from_chain = chain
            .iter()
            .position(|c| c.subject_der == current.issuer_der);
        if current.subject_der == current.issuer_der {
            // Self-signed: trusted only if it is an anchor.
            verify_cert_signature(&current, &current.public_key.clone())?;
            if anchor_certs.iter().any(|a| a.der == current.der) {
                return Ok(leaf.clone());
            }
            return Err(CertError::Detail(format!(
                "self-signed not anchored sig={} subj={} parsed_anchors={}",
                current.signature_oid,
                name_prefix(&current.subject_der),
                anchor_certs.len()
            )));
        }
        if let Some(pos) = issuer_from_chain {
            let issuer = chain.remove(pos);
            if issuer.is_ca == Some(false) {
                return Err(CertError::NotCa);
            }
            check_validity(&issuer, now_unix)?;
            verify_cert_signature(&current, &issuer.public_key)?;
            current = issuer;
            continue;
        }
        if let Some(anchor) = anchor_certs
            .iter()
            .find(|a| a.subject_der == current.issuer_der)
        {
            if anchor.is_ca == Some(false) {
                return Err(CertError::NotCa);
            }
            check_validity(anchor, now_unix)?;
            verify_cert_signature(&current, &anchor.public_key)?;
            return Ok(leaf.clone());
        }
        let anchor_subjs: Vec<String> = anchor_certs
            .iter()
            .map(|a| name_prefix(&a.subject_der))
            .collect();
        return Err(CertError::Detail(format!(
            "no issuer sig={} issuer={} parsed_anchors={} subjects={:?}",
            current.signature_oid,
            name_prefix(&current.issuer_der),
            anchor_certs.len(),
            anchor_subjs
        )));
    }
    Err(CertError::UntrustedChain)
}

#[cfg(test)]
mod cert_tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap())
            .collect()
    }

    const ROOT_DER_HEX: &str = "3082019430820139a003020102021472ba2906aae22190071e70bf20dc6360f6aca3c7300a06082a8648ce3d04030230173115301306035504030c0c5465737420526f6f74204341301e170d3236313233313139333031375a170d3336313232383139333031375a30173115301306035504030c0c5465737420526f6f742043413059301306072a8648ce3d020106082a8648ce3d0301070342000490031a46c5f907bbd54027ec07add40c1b8b68330d0a324498d878f2b2246e92ebd43861df761b0feeb29610b4a05917d3167aec6783230a60028c5a39c06bb0a3633061301d0603551d0e041604141a719b636285169f121da0aa1052b0c8e7e06e7f301f0603551d230418301680141a719b636285169f121da0aa1052b0c8e7e06e7f300f0603551d130101ff040530030101ff300e0603551d0f0101ff040403020106300a06082a8648ce3d0403020349003046022100c7418a96685db45a7b7093008126de332b71df7ad6b5c8c7cb8fd9cc9e30858d022100e9323dd0e1da0d04d894c6ee5681c7d195df49e33d3c3a254efe9c53ddeb3909";
    const INT_DER_HEX: &str = "308202683082020fa00302010202140ab5e98019d820fd7015f94e50a862552ee0ba9d300a06082a8648ce3d04030230173115301306035504030c0c5465737420526f6f74204341301e170d3236313233313139333031375a170d3331313233303139333031375a301f311d301b06035504030c145465737420496e7465726d65646961746520434130820122300d06092a864886f70d01010105000382010f003082010a0282010100e1ca97d061f46fb3836340d5e9bfb22a3921d30428af3d8f502916f00a370b33ee5fef6560031506f34eeaa6d10d1ca45c9bc796c9b92b3d81b337b49da0134721b1713138a79e3e2f4578aa88f43a37fb3ada229a05d0bcaed69ae050384d3f96d20458c99c7c937e6c2248da4a45b5975138fa219742636835fbd661fd01ef68531d40ae9186057be080da4d3af00bb5a027192519bed4c909efccc97437bba1ec19baee92309b0c794cb2b69b6364f5c68e962b0956d57ab8a8605590a5cb9dbefac86b736d4a4d2087cd5f74179cdd638e017dd65fc0dd11e6e93d8e702399bbb6f3fe2d37ce15a8c98d37c625cf4f850df0ca78e26d004ea68cf49313710203010001a366306430120603551d130101ff040830060101ff020100300e0603551d0f0101ff040403020106301d0603551d0e04160414e4f994e8c378abb01290190cbc37ca55419d4002301f0603551d230418301680141a719b636285169f121da0aa1052b0c8e7e06e7f300a06082a8648ce3d040302034700304402201760ee0904b0f85394e5df0df0f2ab65459e3e7c0b2d88503518227a5613ad780220371ce024c7c8146694950bacc5a7c558eaf72bb3a1561a4afa22d2c191f00022";
    const LEAF_DER_HEX: &str = "308202723082015aa003020102021405bd511f67a85e536f167f4612af3c817e6da74d300d06092a864886f70d01010b0500301f311d301b06035504030c145465737420496e7465726d656469617465204341301e170d3236313233313139333031375a170d3237313233313139333031375a30173115301306035504030c0c6578616d706c652e746573743059301306072a8648ce3d020106082a8648ce3d0301070342000490728084c9194b7f24f1ec6e4406d293b2ac3710ad5031536ebb649b505b40c1a60886a6943d8739a3544f083f14a0c138d2e7f7a0895f36d101c0bef2b94f6ca379307730270603551d110420301e820c6578616d706c652e74657374820e2a2e6578616d706c652e74657374300c0603551d130101ff04023000301d0603551d0e041604149d811b88bfd3f912b56d16c49cd571fa9e8a1681301f0603551d23041830168014e4f994e8c378abb01290190cbc37ca55419d4002300d06092a864886f70d01010b050003820101007ca086683da8b35fdfcb8662f5eb4c9eacf4c4b45038ebd62f078aaa03da797a8479fb7c6258c1e40b3ecbb6c1ef88094a5cd980ef4ae75301be171c4ab322c7c8d99b949637bf9dbeefc4dc0145f5c312d80c47b31955c1292ebebe661f552b7a3fb8f949e031817452f9c52876b2fb8607e08896603d0697586b4ffc917b614258ede9dd5e4e28805a946c6c09c36b453d6e4acd064c67927405aeafa8370e7c603769893a12d5e79fee7a85dde1e4d91ddfd76166ec1e3ebef82ef1f3c2fcd71b1f74726fb2659a8bc10551aa49b83cefc213cacd7ef672d6b8e52ba5a80d3858397a3dbd8e68f7abd15c06dc141c0c45fee10d7be1c3670c11fb3932ccdd";

    #[test]
    fn parses_test_chain() {
        let root = parse_certificate(&unhex(ROOT_DER_HEX)).expect("root parses");
        assert_eq!(root.is_ca, Some(true));
        let leaf = parse_certificate(&unhex(LEAF_DER_HEX)).expect("leaf parses");
        assert_eq!(
            leaf.san_dns,
            vec![
                "example.test".to_string(),
                "*.example.test".to_string()
            ]
        );
        assert_eq!(leaf.is_ca, Some(false));
        assert!(leaf.not_after > leaf.not_before);
    }

    #[test]
    fn chain_stage_debug() {
        let root = parse_certificate(&unhex(ROOT_DER_HEX)).expect("root");
        let inter = parse_certificate(&unhex(INT_DER_HEX)).expect("inter");
        let leaf = parse_certificate(&unhex(LEAF_DER_HEX)).expect("leaf");
        assert!(leaf.issuer_der == inter.subject_der, "stage: leaf issuer matches inter subject");
        assert!(inter.issuer_der == root.subject_der, "stage: inter issuer matches root subject");
        assert_eq!(leaf.signature_oid, "1.2.840.113549.1.1.11", "stage: leaf sig oid");
        assert_eq!(inter.signature_oid, "1.2.840.10045.4.3.2", "stage: inter sig oid");
        assert!(
            rsa_pkcs1_verify(&inter.public_key, HashAlg::Sha256, &leaf.tbs, &leaf.signature),
            "stage: leaf RSA signature verifies"
        );
        assert!(
            ecdsa_verify(&root.public_key, HashAlg::Sha256, &inter.tbs, &inter.signature, true),
            "stage: inter ECDSA signature verifies"
        );
        assert!(leaf.not_before <= 1798761600, "stage: leaf not_before");
        assert!(leaf.not_after >= 1798761600, "stage: leaf not_after");
        assert!(inter.not_before <= 1798761600, "stage: inter not_before");
        assert!(root.not_before <= 1798761600, "stage: root not_before");
        assert_eq!(inter.is_ca, Some(true), "stage: inter is CA");
    }

    #[test]
    fn verifies_generated_chain() {
        let presented = vec![unhex(LEAF_DER_HEX), unhex(INT_DER_HEX)];
        let anchors = vec![unhex(ROOT_DER_HEX)];
        // 2027-01-01T00:00:00Z — inside the generated certs' validity.
        let leaf = verify_certificate_chain(&presented, &anchors, "example.test", 1798761600)
            .expect("chain verifies");
        assert_eq!(leaf.common_name.as_deref(), Some("example.test"));
        verify_certificate_chain(&presented, &anchors, "www.example.test", 1798761600).unwrap();
        assert_eq!(verify_certificate_chain(&presented, &anchors, "evil.test", 1798761600).err(), Some(CertError::HostnameMismatch));
        assert!(verify_certificate_chain(&presented, &[], "example.test", 1798761600).is_err());
        let mut bad = unhex(LEAF_DER_HEX);
        let last = bad.len() - 1;
        bad[last] ^= 1;
        let presented_bad = vec![bad, unhex(INT_DER_HEX)];
        assert_eq!(verify_certificate_chain(&presented_bad, &anchors, "example.test", 1798761600).err(), Some(CertError::BadSignature));
    }

    #[test]
    fn hostname_matching() {
        assert!(hostname_matches("example.com", "example.com"));
        assert!(hostname_matches("EXAMPLE.com", "example.COM"));
        assert!(hostname_matches("*.example.com", "www.example.com"));
        assert!(!hostname_matches("*.example.com", "example.com"));
        assert!(!hostname_matches("*.example.com", "a.b.example.com"));
        assert!(!hostname_matches("example.com", "badexample.com"));
    }

    #[test]
    fn rsa_pss_vector() {
        let inter = parse_certificate(&unhex(INT_DER_HEX)).expect("int parses");
        let sig = unhex("aaeb4205b9a93c2bc51920afb3845d63560cbf466466f62635e1803ea45b242e9da0094263388106847de2c3ecc5a64878caab65391825e1e78ebb54d80402d73dc264fa77f299e3d02688e70b8607753483a05d009ca4fb14cf0f5d9451f26f5a5e0aed3d450833dcdd644bfda5e07f05a7f3cad9f7fc7518219377e76b2d5b68ce71e37f44b7219be4e025c98fcd7604fb03fd9441736688fc22bd3386255e7487d61bebe1c70ef2abf3fe0531e21cc8936abd960aca11418ea27037e9af2b6b57996ac8ef36df285a73fb08d9b08ecb8a46a6647999b39d3c561f6b6b744ac3cbf1674f95e916099293b3535e7292fa3e97a7f6959e30a3e06d0aeeaaadb8");
        assert!(rsa_pss_verify(
            &inter.public_key,
            HashAlg::Sha256,
            b"TLS 1.3 CertificateVerify test message",
            &sig
        ));
        assert!(!rsa_pss_verify(
            &inter.public_key,
            HashAlg::Sha256,
            b"different message",
            &sig
        ));
    }

    #[test]
    fn bignum_basics() {
        let a = BigUint::from_be_bytes(&[0xff, 0xff]);
        let b = BigUint::from_u64(3);
        assert_eq!(
            a.modmul(&b, &BigUint::from_be_bytes(&[0x01, 0x00, 0x01]))
                .to_be_bytes(3),
            vec![0x00, 0xff, 0xfb]
        );
        let r = BigUint::from_u64(2).modpow(&BigUint::from_u64(10), &BigUint::from_u64(1000));
        assert_eq!(r.to_be_bytes(2), vec![0, 24]);
        let x = BigUint::from_be_bytes(&[1, 2, 3, 4, 5]);
        assert_eq!(x.to_be_bytes(5), vec![1, 2, 3, 4, 5]);
    }
}
