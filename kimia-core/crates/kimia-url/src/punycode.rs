//! Punycode encoding and decoding (RFC 3492 Bootstring algorithm with
//! the IDNA parameter set: base 36, tmin 1, tmax 26, skew 38, damp 700,
//! initial bias 72, initial code point 128).
//!
//! Written directly from the algorithm description in RFC 3492. Used by
//! the URL parser to convert internationalized domain labels to and
//! from their `xn--` ASCII form.

const BASE: u32 = 36;
const TMIN: u32 = 1;
const TMAX: u32 = 26;
const SKEW: u32 = 38;
const DAMP: u32 = 700;
const INITIAL_BIAS: u32 = 72;
const INITIAL_N: u32 = 128;
const DELIMITER: char = '-';

/// Upper bound on decoded output, to refuse abusive inputs early.
const MAX_DECODED_CODEPOINTS: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Input is not well-formed punycode (or contains non-ASCII before
    /// the delimiter when decoding).
    InvalidInput,
    /// Arithmetic overflow while decoding.
    Overflow,
    /// Decoded value is not a valid Unicode scalar.
    InvalidCodePoint,
}

fn adapt(delta: u32, numpoints: u32, firsttime: bool) -> u32 {
    let mut delta = if firsttime { delta / DAMP } else { delta / 2 };
    delta += delta / numpoints;
    let mut k = 0;
    while delta > ((BASE - TMIN) * TMAX) / 2 {
        delta /= BASE - TMIN;
        k += BASE;
    }
    k + ((BASE - TMIN + 1) * delta) / (delta + SKEW)
}

fn digit_char(digit: u32) -> char {
    if digit < 26 {
        char::from_u32('a' as u32 + digit).unwrap_or('a')
    } else {
        char::from_u32('0' as u32 + digit - 26).unwrap_or('0')
    }
}

fn digit_value(c: char) -> Option<u32> {
    match c {
        'a'..='z' => Some(c as u32 - 'a' as u32),
        'A'..='Z' => Some(c as u32 - 'A' as u32),
        '0'..='9' => Some(c as u32 - '0' as u32 + 26),
        _ => None,
    }
}

/// Encodes a Unicode string as punycode (without any `xn--` prefix).
pub fn encode(input: &str) -> Result<String, Error> {
    let chars: Vec<char> = input.chars().collect();
    let mut output = String::new();
    // Copy the basic (ASCII) code points verbatim; when the input also
    // has non-basic code points, a delimiter separates the two parts.
    let basic_count = chars.iter().filter(|c| c.is_ascii()).count();
    for c in chars.iter().filter(|c| c.is_ascii()) {
        output.push(*c);
    }
    if basic_count > 0 {
        output.push(DELIMITER);
    }

    let mut n: u32 = INITIAL_N;
    let mut delta: u32 = 0;
    let mut bias: u32 = INITIAL_BIAS;
    let mut handled = basic_count;
    while handled < chars.len() {
        let m = chars
            .iter()
            .filter(|&&c| (c as u32) >= n)
            .map(|&c| c as u32)
            .min()
            .ok_or(Error::InvalidInput)?;
        delta = delta
            .checked_add(
                (m - n)
                    .checked_mul((handled + 1) as u32)
                    .ok_or(Error::Overflow)?,
            )
            .ok_or(Error::Overflow)?;
        n = m;
        for &c in &chars {
            let cp = c as u32;
            if cp < n {
                delta = delta.checked_add(1).ok_or(Error::Overflow)?;
            } else if cp == n {
                let mut q = delta;
                let mut k = BASE;
                loop {
                    let t = if k <= bias {
                        TMIN
                    } else if k >= bias + TMAX {
                        TMAX
                    } else {
                        k - bias
                    };
                    if q < t {
                        break;
                    }
                    output.push(digit_char(t + ((q - t) % (BASE - t))));
                    q = (q - t) / (BASE - t);
                    k += BASE;
                }
                output.push(digit_char(q));
                bias = adapt(delta, (handled + 1) as u32, handled == basic_count);
                delta = 0;
                handled += 1;
            }
        }
        delta = delta.checked_add(1).ok_or(Error::Overflow)?;
        n = n.checked_add(1).ok_or(Error::Overflow)?;
    }
    Ok(output)
}

/// Decodes punycode (without any `xn--` prefix) back to Unicode.
pub fn decode(input: &str) -> Result<String, Error> {
    let mut output: Vec<char> = Vec::new();
    let encoded: &str = match input.rfind(DELIMITER) {
        Some(pos) => {
            for c in input[..pos].chars() {
                if !c.is_ascii() {
                    return Err(Error::InvalidInput);
                }
                output.push(c);
            }
            &input[pos + 1..]
        }
        None => input,
    };

    let mut n: u32 = INITIAL_N;
    let mut i: u32 = 0;
    let mut bias: u32 = INITIAL_BIAS;
    let mut chars = encoded.chars().peekable();
    while chars.peek().is_some() {
        let oldi = i;
        let mut w: u32 = 1;
        let mut k = BASE;
        loop {
            let c = chars.next().ok_or(Error::InvalidInput)?;
            let digit = digit_value(c).ok_or(Error::InvalidInput)?;
            i = i
                .checked_add(digit.checked_mul(w).ok_or(Error::Overflow)?)
                .ok_or(Error::Overflow)?;
            let t = if k <= bias {
                TMIN
            } else if k >= bias + TMAX {
                TMAX
            } else {
                k - bias
            };
            if digit < t {
                break;
            }
            w = w.checked_mul(BASE - t).ok_or(Error::Overflow)?;
            k += BASE;
        }
        let out_len = (output.len() + 1) as u32;
        let delta = i.checked_sub(oldi).ok_or(Error::Overflow)?;
        bias = adapt(delta, out_len, oldi == 0);
        n = n
            .checked_add(i / out_len)
            .ok_or(Error::Overflow)?;
        i %= out_len;
        let ch = char::from_u32(n).ok_or(Error::InvalidCodePoint)?;
        if output.len() >= MAX_DECODED_CODEPOINTS {
            return Err(Error::Overflow);
        }
        output.insert(i as usize, ch);
        i += 1;
    }
    Ok(output.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3492_vectors() {
        // Vectors from RFC 3492 section 8 and well-known IDNA examples.
        let cases: &[(&str, &str)] = &[
            ("bücher", "bcher-kva"),
            ("münchen", "mnchen-3ya"),
            ("日本語", "wgv71a119e"),
            ("", ""),
            ("abc", "abc-"),
            ("☃", "n3h"),
        ];
        for (unicode, ascii) in cases {
            assert_eq!(encode(unicode).unwrap(), *ascii, "encode {unicode}");
            assert_eq!(decode(ascii).unwrap(), *unicode, "decode {ascii}");
        }
    }

    #[test]
    fn roundtrips() {
        for s in [
            "Hello, 世界",
            "☃-⌘",
            "παράδειγμα",
            "año",
            "한국어",
            "simple-ascii",
            "mixed123-üñïçødé",
        ] {
            let encoded = encode(s).unwrap();
            assert_eq!(decode(&encoded).unwrap(), s, "roundtrip {s} via {encoded}");
        }
    }

    #[test]
    fn decode_rejects_garbage() {
        // Invalid digit characters.
        assert!(decode("bcher-kva!").is_err());
        // Non-ASCII before the delimiter.
        assert!(decode("bücher-kva").is_err());
        // Absurd delta overflows the code point range quickly.
        assert!(decode("9999999999999999").is_err());
    }
}
