//! UTS #46 domain-to-ASCII processing (Unicode Technical
//! Standard #46, on top of IDNA2008), as invoked by the URL
//! Standard's host parser with these parameters:
//! transitional processing off, STD3 ASCII rules off,
//! hyphen checks off, bidi checks on, joiner/context checks
//! on, DNS-length verification handled by the caller.
//!
//! Pipeline: Map (IdnaMappingTable) -> Normalize (NFC) ->
//! Break (already split on '.' after mapping) -> per-label
//! validity (RFC 5891/5892/5893 criteria) -> Convert
//! (punycode A-labels, with ToUnicode validation of existing
//! A-labels).

use crate::punycode;
use crate::uts46_tables::*;

/// Converts a Unicode domain name to its ASCII (A-label) form.
/// `Err(())` means the domain is invalid under UTS #46.
pub fn domain_to_ascii(domain: &str) -> Result<String, ()> {
    if domain.is_empty() {
        return Err(());
    }
    let mapped = map_domain(domain)?;
    let normalized = normalize_nfc(&mapped);
    if normalized.is_empty() {
        return Err(());
    }

    let mut labels: Vec<&str> = normalized.split('.').collect();
    let trailing_dot = labels.last() == Some(&"");
    if trailing_dot {
        labels.pop();
    }
    if labels.is_empty() || labels.iter().any(|l| l.is_empty()) {
        return Err(());
    }

    let mut ulabels: Vec<String> = Vec::with_capacity(labels.len());
    let mut alabels: Vec<String> = Vec::with_capacity(labels.len());
    for label in &labels {
        if label.is_ascii() && label.starts_with("xn--") {
            // ToUnicode: decode, then run the U-label through
            // Map + Normalize + validity and require the
            // re-encoded A-label to match.
            let decoded = punycode::decode(&label[4..]).map_err(|_| ())?;
            if decoded.is_empty() || decoded.is_ascii() || decoded.contains('.') {
                return Err(());
            }
            let ulabel = normalize_nfc(&map_domain(&decoded)?);
            if ulabel.is_empty() || ulabel.starts_with("xn--") {
                return Err(());
            }
            validate_ulabel(&ulabel)?;
            let reencoded = to_ascii_label(&ulabel)?;
            if !reencoded.eq_ignore_ascii_case(label) {
                return Err(());
            }
            ulabels.push(ulabel);
            alabels.push((*label).to_string());
        } else {
            validate_ulabel(label)?;
            ulabels.push((*label).to_string());
            alabels.push(to_ascii_label(label)?);
        }
    }

    check_bidi_domain(&ulabels)?;

    let mut out = alabels.join(".");
    if out.len() > 253 {
        return Err(());
    }
    if trailing_dot {
        out.push('.');
    }
    Ok(out)
}

/// Map step: apply the IdnaMappingTable per codepoint, then
/// the result is NFC-normalized by the caller. Disallowed
/// codepoints are an error; deviation codepoints are kept
/// (non-transitional processing).
fn map_domain(domain: &str) -> Result<String, ()> {
    let mut out = String::with_capacity(domain.len());
    for c in domain.chars() {
        let cp = c as u32;
        let idx = match MAPPING_STARTS.binary_search(&cp) {
            Ok(i) => i,
            Err(i) => i - 1,
        };
        match MAPPING_STATUSES[idx] {
            b'V' | b'D' => out.push(c),
            b'M' => out.push_str(MAPPING_REPLACEMENTS[idx]),
            b'I' => {}
            _ => return Err(()),
        }
    }
    Ok(out)
}

fn mapping_status(cp: u32) -> u8 {
    let idx = match MAPPING_STARTS.binary_search(&cp) {
        Ok(i) => i,
        Err(i) => i - 1,
    };
    MAPPING_STATUSES[idx]
}

fn to_ascii_label(label: &str) -> Result<String, ()> {
    if label.is_ascii() {
        if label.len() > 63 {
            return Err(());
        }
        return Ok(label.to_string());
    }
    let encoded = punycode::encode(label).map_err(|_| ())?;
    let alabel = format!("xn--{encoded}");
    if alabel.len() > 63 {
        return Err(());
    }
    Ok(alabel)
}

/// Per-U-label validity: leading-mark prohibition, charac­ter
/// validity by mapping status, and CONTEXTJ/CONTEXTO rules.
fn validate_ulabel(label: &str) -> Result<(), ()> {
    let chars: Vec<char> = label.chars().collect();
    if chars.is_empty() {
        return Err(());
    }
    if in_ranges(MARK_RANGES, chars[0] as u32) {
        return Err(());
    }
    for &c in &chars {
        match mapping_status(c as u32) {
            b'V' | b'D' => {}
            _ => return Err(()),
        }
    }
    check_contexts(&chars)
}

fn check_contexts(chars: &[char]) -> Result<(), ()> {
    let n = chars.len();
    for (pos, &c) in chars.iter().enumerate() {
        match c {
            '\u{200C}' => {
                if !valid_zwnj(chars, pos) {
                    return Err(());
                }
            }
            '\u{200D}' => {
                if !(pos > 0 && combining_class(chars[pos - 1]) == 9) {
                    return Err(());
                }
            }
            '\u{00B7}' => {
                if !(pos > 0
                    && pos + 1 < n
                    && chars[pos - 1] == 'l'
                    && chars[pos + 1] == 'l')
                {
                    return Err(());
                }
            }
            '\u{0375}' => {
                if !(pos + 1 < n && in_script(SCRIPT_GREEK, chars[pos + 1] as u32)) {
                    return Err(());
                }
            }
            '\u{05F3}' | '\u{05F4}' => {
                if !(pos > 0 && in_script(SCRIPT_HEBREW, chars[pos - 1] as u32)) {
                    return Err(());
                }
            }
            '\u{30FB}' => {
                let ok = chars.iter().any(|&x| {
                    x != '\u{30FB}'
                        && (in_script(SCRIPT_HIRAGANA, x as u32)
                            || in_script(SCRIPT_KATAKANA, x as u32)
                            || in_script(SCRIPT_HAN, x as u32))
                });
                if !ok {
                    return Err(());
                }
            }
            '\u{0660}'..='\u{0669}' => {
                if chars
                    .iter()
                    .any(|&x| ('\u{06F0}'..='\u{06F9}').contains(&x))
                {
                    return Err(());
                }
            }
            '\u{06F0}'..='\u{06F9}' => {
                if chars
                    .iter()
                    .any(|&x| ('\u{0660}'..='\u{0669}').contains(&x))
                {
                    return Err(());
                }
            }
            _ => {}
        }
    }
    Ok(())
}

const JT_TRANSPARENT: u8 = 0;
const JT_LEFT: u8 = 1;
const JT_RIGHT: u8 = 2;
const JT_DUAL: u8 = 3;
const JT_DEFAULT: u8 = 5; // 'U' (non-joining) for unlisted codepoints

fn joining_type(cp: u32) -> u8 {
    range3_lookup(JOINING_TYPES, cp).unwrap_or(JT_DEFAULT)
}

fn valid_zwnj(chars: &[char], pos: usize) -> bool {
    // A.1 second alternative: preceding char is a virama.
    if pos > 0 && combining_class(chars[pos - 1]) == 9 {
        return true;
    }
    // Backward: first non-transparent joining type must be L or D.
    let mut ok = false;
    let mut i = pos;
    while i > 0 {
        i -= 1;
        let jt = joining_type(chars[i] as u32);
        if jt == JT_TRANSPARENT {
            continue;
        }
        ok = jt == JT_LEFT || jt == JT_DUAL;
        break;
    }
    if !ok {
        return false;
    }
    // Forward: first non-transparent joining type must be R or D.
    for &c in &chars[pos + 1..] {
        let jt = joining_type(c as u32);
        if jt == JT_TRANSPARENT {
            continue;
        }
        return jt == JT_RIGHT || jt == JT_DUAL;
    }
    false
}

// ---------------- Bidi (RFC 5893) ----------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum BidiClass {
    L,
    R,
    AL,
    EN,
    AN,
    ES,
    CS,
    ET,
    ON,
    NSM,
    BN,
    Other,
}

fn bidi_class(c: char) -> BidiClass {
    use BidiClass::*;
    match range3_lookup(BIDI_RANGES, c as u32).unwrap_or(0) {
        1 => R,
        2 => AL,
        3 => EN,
        4 => AN,
        5 => ES,
        6 => CS,
        7 => ET,
        8 => ON,
        9 => NSM,
        10 => BN,
        11 => Other,
        _ => L,
    }
}

fn check_bidi_domain(ulabels: &[String]) -> Result<(), ()> {
    let any_rtl = ulabels.iter().any(|label| {
        !label.is_ascii()
            && label
                .chars()
                .any(|c| matches!(bidi_class(c), BidiClass::R | BidiClass::AL | BidiClass::AN))
    });
    for label in ulabels {
        check_bidi_label(label, any_rtl)?;
    }
    Ok(())
}

fn check_bidi_label(label: &str, check_ltr: bool) -> Result<(), ()> {
    use BidiClass::*;
    let chars: Vec<char> = label.chars().collect();
    if chars.is_empty() {
        return Ok(());
    }
    if !check_ltr
        && !chars
            .iter()
            .any(|&c| matches!(bidi_class(c), R | AL | AN))
    {
        return Ok(());
    }
    // Rule 1: first character determines label direction.
    let rtl = match bidi_class(chars[0]) {
        R | AL => true,
        L => false,
        _ => return Err(()),
    };
    if rtl {
        // Rules 2 and 4.
        let mut number_type: Option<BidiClass> = None;
        for &c in &chars {
            let d = bidi_class(c);
            if !matches!(d, R | AL | AN | EN | ES | CS | ET | ON | BN | NSM) {
                return Err(());
            }
            if matches!(d, AN | EN) {
                match number_type {
                    None => number_type = Some(d),
                    Some(prev) if prev != d => return Err(()),
                    _ => {}
                }
            }
        }
        // Rule 3: last non-NSM must be R, AL, EN or AN.
        match chars.iter().rev().find(|&&c| bidi_class(c) != NSM) {
            Some(&c) if matches!(bidi_class(c), R | AL | EN | AN) => Ok(()),
            _ => Err(()),
        }
    } else {
        // Rules 5 and 6.
        for &c in &chars {
            let d = bidi_class(c);
            if !matches!(d, L | EN | ES | CS | ET | ON | BN | NSM) {
                return Err(());
            }
        }
        match chars.iter().rev().find(|&&c| bidi_class(c) != NSM) {
            Some(&c) if matches!(bidi_class(c), L | EN) => Ok(()),
            _ => Err(()),
        }
    }
}

// ---------------- NFC normalization ----------------

const HANGUL_S_BASE: u32 = 0xAC00;
const HANGUL_L_BASE: u32 = 0x1100;
const HANGUL_V_BASE: u32 = 0x1161;
const HANGUL_T_BASE: u32 = 0x11A7;
const HANGUL_L_COUNT: u32 = 19;
const HANGUL_V_COUNT: u32 = 21;
const HANGUL_T_COUNT: u32 = 28;
const HANGUL_N_COUNT: u32 = HANGUL_V_COUNT * HANGUL_T_COUNT;
const HANGUL_S_COUNT: u32 = HANGUL_L_COUNT * HANGUL_N_COUNT;

pub(crate) fn combining_class(c: char) -> u8 {
    range3_lookup(CCC_RANGES, c as u32).unwrap_or(0)
}

fn in_ranges(ranges: &[(u32, u32)], cp: u32) -> bool {
    match ranges.binary_search_by(|&(start, _)| start.cmp(&cp)) {
        Ok(i) => cp < ranges[i].1,
        Err(0) => false,
        Err(i) => cp < ranges[i - 1].1,
    }
}

fn in_script(ranges: &[(u32, u32)], cp: u32) -> bool {
    in_ranges(ranges, cp)
}

fn range3_lookup(ranges: &[(u32, u32, u8)], cp: u32) -> Option<u8> {
    match ranges.binary_search_by(|&(start, _, _)| start.cmp(&cp)) {
        Ok(i) => {
            let (_, end, v) = ranges[i];
            if cp < end {
                Some(v)
            } else {
                None
            }
        }
        Err(0) => None,
        Err(i) => {
            let (_, end, v) = ranges[i - 1];
            if cp < end {
                Some(v)
            } else {
                None
            }
        }
    }
}

fn canonical_decomp(cp: u32) -> Option<&'static [u32]> {
    match CANONICAL_DECOMP.binary_search_by(|&(c, _)| c.cmp(&cp)) {
        Ok(i) => Some(CANONICAL_DECOMP[i].1),
        Err(_) => None,
    }
}

fn decompose_char(cp: u32, out: &mut Vec<char>) {
    if (HANGUL_S_BASE..HANGUL_S_BASE + HANGUL_S_COUNT).contains(&cp) {
        let s_index = cp - HANGUL_S_BASE;
        let l = HANGUL_L_BASE + s_index / HANGUL_N_COUNT;
        let v = HANGUL_V_BASE + (s_index % HANGUL_N_COUNT) / HANGUL_T_COUNT;
        let t = HANGUL_T_BASE + (s_index % HANGUL_T_COUNT);
        for x in [l, v] {
            out.push(char::from_u32(x).unwrap_or('\u{FFFD}'));
        }
        if t != HANGUL_T_BASE {
            out.push(char::from_u32(t).unwrap_or('\u{FFFD}'));
        }
        return;
    }
    match canonical_decomp(cp) {
        Some(seq) => {
            for &d in seq {
                decompose_char(d, out);
            }
        }
        None => {
            if let Some(c) = char::from_u32(cp) {
                out.push(c);
            }
        }
    }
}

fn compose_pair(a: char, b: char) -> Option<char> {
    let (a, b) = (a as u32, b as u32);
    // Hangul: L + V, then syllable + T.
    if (HANGUL_L_BASE..HANGUL_L_BASE + HANGUL_L_COUNT).contains(&a)
        && (HANGUL_V_BASE..HANGUL_V_BASE + HANGUL_V_COUNT).contains(&b)
    {
        let s = HANGUL_S_BASE
            + ((a - HANGUL_L_BASE) * HANGUL_V_COUNT + (b - HANGUL_V_BASE)) * HANGUL_T_COUNT;
        return char::from_u32(s);
    }
    if (HANGUL_S_BASE..HANGUL_S_BASE + HANGUL_S_COUNT).contains(&a)
        && (a - HANGUL_S_BASE) % HANGUL_T_COUNT == 0
        && (HANGUL_T_BASE + 1..HANGUL_T_BASE + HANGUL_T_COUNT).contains(&b)
    {
        return char::from_u32(a + (b - HANGUL_T_BASE));
    }
    match COMPOSE_PAIRS.binary_search_by(|&(x, y, _)| (x, y).cmp(&(a, b))) {
        Ok(i) => char::from_u32(COMPOSE_PAIRS[i].2),
        Err(_) => None,
    }
}

pub(crate) fn normalize_nfc(input: &str) -> String {
    // Canonical decomposition.
    let mut decomposed: Vec<char> = Vec::with_capacity(input.len());
    for c in input.chars() {
        decompose_char(c as u32, &mut decomposed);
    }
    // Canonical ordering: stable bubble of combining marks by
    // combining class (starters, class 0, act as barriers).
    for i in 1..decomposed.len() {
        let cc = combining_class(decomposed[i]);
        if cc == 0 {
            continue;
        }
        let mut j = i;
        while j > 0 {
            let prev_cc = combining_class(decomposed[j - 1]);
            if prev_cc == 0 || prev_cc <= cc {
                break;
            }
            decomposed.swap(j - 1, j);
            j -= 1;
        }
    }
    // Canonical composition.
    let mut out: Vec<char> = Vec::with_capacity(decomposed.len());
    let mut starter: Option<usize> = None;
    let mut last_cc: u8 = 0;
    for ch in decomposed {
        let cc = combining_class(ch);
        let mut composed = false;
        if let Some(si) = starter {
            if last_cc == 0 || cc > last_cc {
                if let Some(c) = compose_pair(out[si], ch) {
                    out[si] = c;
                    composed = true;
                }
            }
        }
        if !composed {
            if cc == 0 {
                starter = Some(out.len());
            }
            out.push(ch);
            last_cc = cc;
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(domain: &str) -> String {
        domain_to_ascii(domain).expect("should convert")
    }

    #[test]
    fn uts46_core_cases() {
        assert_eq!(ok("bücher.example"), "xn--bcher-kva.example");
        assert_eq!(ok("BÜCHER.example"), "xn--bcher-kva.example");
        assert_eq!(ok("münchen.example"), "xn--mnchen-3ya.example");
        assert_eq!(ok("日本語.example"), "xn--wgv71a119e.example");
        assert_eq!(ok("faß.de"), "xn--fa-hia.de");
        assert_eq!(ok("ＡＢＣ.example"), "abc.example");
        assert_eq!(ok("ＦＡＳＳ．ｄｅ"), "fass.de");
        assert_eq!(ok("example。com"), "example.com");
        assert_eq!(ok("ﬀ.example"), "ff.example");
        assert_eq!(ok("xn--bcher-kva.example"), "xn--bcher-kva.example");
    }

    #[test]
    fn uts46_nfc_and_case() {
        // Decomposed and precomposed forms agree.
        assert_eq!(ok("e\u{301}.example"), "xn--9ca.example");
        assert_eq!(ok("é.example"), "xn--9ca.example");
        assert_eq!(ok("cafe\u{301}.example"), "xn--caf-dma.example");
        assert_eq!(ok("café.example"), "xn--caf-dma.example");
        // U+0130 maps to i + combining dot above.
        assert_eq!(ok("İstanbul.example"), "xn--istanbul-o0e.example");
        // Greek sigma mapping is context-free (no final form).
        assert_eq!(ok("ΣΣΣ.example"), "xn--4xaaa.example");
        assert_eq!(ok("οδοσ.example"), "xn--pxavbq.example");
        assert_eq!(ok("οδός.example"), "xn--pxavk3b.example");
    }

    #[test]
    fn uts46_bidi_and_context() {
        assert_eq!(ok("مثال.example"), "xn--mgbh0fb.example");
        assert_eq!(ok("שלום.example"), "xn--9dbne9b.example");
        assert_eq!(ok("مرحبا123.example"), "xn--123-nzee3a1a3n.example");
        assert_eq!(ok("l\u{b7}l.example"), "xn--ll-0ea.example");
        assert_eq!(
            ok("क्\u{200d}ष.example"),
            "xn--11b2ezcw70k.example"
        );
        assert!(domain_to_ascii("abcשלום.example").is_err());
        assert!(domain_to_ascii("مثال١2.example").is_err());
        assert!(domain_to_ascii("123مرحبا.example").is_err());
        assert!(domain_to_ascii("a\u{b7}b.example").is_err());
        assert!(domain_to_ascii("क\u{200d}ष.example").is_err());
        assert!(domain_to_ascii("a\u{200c}b.example").is_err());
    }

    #[test]
    fn uts46_rejections_and_lenient_cases() {
        // Emoji have IdnaMappingTable status "valid"; the URL
        // Standard's non-strict profile punycodes them (the
        // full IDNA2008 property check that would reject them
        // is not part of browser processing).
        assert_eq!(ok("😀.example"), "xn--e28h.example");
        assert!(domain_to_ascii("\u{301}abc.example").is_err()); // leading mark
        assert!(domain_to_ascii("xn--.example").is_err());
        assert!(domain_to_ascii("xn--bcher-kva_.example").is_err());
        assert!(domain_to_ascii("a..b").is_err()); // empty interior label
        assert!(domain_to_ascii("").is_err());
        // WHATWG settings (STD3 off, hyphen checks off) accept
        // these; strict IDNA profiles reject them.
        assert_eq!(ok("a_b.example"), "a_b.example");
        assert_eq!(ok("-bad.example"), "-bad.example");
        // Trailing root dot preserved.
        assert_eq!(ok("bücher.example."), "xn--bcher-kva.example.");
    }

    #[test]
    fn nfc_normalization() {
        assert_eq!(normalize_nfc("e\u{301}"), "é");
        assert_eq!(normalize_nfc("é"), "é");
        // Angstrom sign decomposes canonically to Å.
        assert_eq!(normalize_nfc("\u{212b}"), "\u{00c5}");
        // Hangul algorithmic composition/decomposition.
        assert_eq!(normalize_nfc("\u{1100}\u{1161}"), "\u{AC00}");
        assert_eq!(normalize_nfc("\u{AC00}"), "\u{AC00}");
        assert_eq!(normalize_nfc("\u{1100}\u{1161}\u{11a8}"), "\u{AC01}");
        // Reordering by combining class: c with cedilla (202)
        // and acute (230) in wrong order composes as U+00E7́.
        assert_eq!(
            normalize_nfc("c\u{301}\u{327}"),
            normalize_nfc("c\u{327}\u{301}")
        );
    }
}
