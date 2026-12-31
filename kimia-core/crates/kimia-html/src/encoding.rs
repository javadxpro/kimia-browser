//! Document encoding sniffing (HTML Standard "determine the
//! encoding" subset): a byte-order mark wins, otherwise the first
//! 1024 bytes are prescanned for a `<meta charset>` (or the
//! `http-equiv="content-type"` equivalent), otherwise UTF-8.
//!
//! Supported decodings: UTF-8 (lossy), UTF-16LE/BE (BOM-driven,
//! with surrogate-pair handling), and windows-1252 (which, per the
//! Encoding Standard, also serves the iso-8859-1/ascii label family).
//! Other labels are recognized by the prescan but fall back to
//! UTF-8 — a documented subset gap, since full support needs the
//! remaining Encoding Standard indexes. Note the classic quirk: a
//! meta-declared UTF-16 encoding is treated as UTF-8.

/// Encodings this sniffer can produce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    Windows1252,
}

/// Determines a document's encoding from its first bytes: BOM first,
/// then the meta prescan, then UTF-8.
pub fn sniff_encoding(bytes: &[u8]) -> Encoding {
    if let Some(enc) = bom_encoding(bytes) {
        return enc;
    }
    match prescan_meta_charset(bytes).and_then(|label| encoding_from_label(&label)) {
        // The meta quirk: UTF-16 declared in-band means UTF-8.
        Some(Encoding::Utf16Le) | Some(Encoding::Utf16Be) | None => Encoding::Utf8,
        Some(enc) => enc,
    }
}

fn bom_encoding(bytes: &[u8]) -> Option<Encoding> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        Some(Encoding::Utf8)
    } else if bytes.starts_with(&[0xFF, 0xFE]) {
        Some(Encoding::Utf16Le)
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        Some(Encoding::Utf16Be)
    } else {
        None
    }
}

/// Maps an encoding label (ASCII case-insensitive, surrounding
/// whitespace ignored) to a supported encoding.
pub fn encoding_from_label(label: &str) -> Option<Encoding> {
    let normalized: String = label
        .trim()
        .chars()
        .map(|c| c.to_ascii_lowercase())
        .collect();
    match normalized.as_str() {
        "unicode-1-1-utf-8" | "unicode11utf8" | "unicode20utf8" | "utf-8" | "utf8"
        | "x-unicode20utf8" => Some(Encoding::Utf8),
        "csunicode" | "iso-10646-ucs-2" | "ucs-2" | "unicode" | "unicodefeff"
        | "utf-16le" => Some(Encoding::Utf16Le),
        "unicodefffe" | "utf-16be" => Some(Encoding::Utf16Be),
        "ansi_x3.4-1968" | "ascii" | "cp819" | "cp1252" | "csascii" | "iso-8859-1"
        | "iso-ir-100" | "iso8859-1" | "iso88591" | "iso_8859-1" | "iso_8859-1:1987"
        | "l1" | "latin1" | "us-ascii" | "windows-1252" | "x-cp1252" => {
            Some(Encoding::Windows1252)
        }
        _ => None,
    }
}

/// Decodes a whole document byte stream to text using the sniffed
/// encoding (BOM stripped when present).
pub fn decode_document(bytes: &[u8]) -> String {
    let encoding = sniff_encoding(bytes);
    let body = strip_bom(bytes, encoding);
    match encoding {
        Encoding::Utf8 => String::from_utf8_lossy(body).into_owned(),
        Encoding::Windows1252 => body.iter().map(|&b| decode_windows1252_byte(b)).collect(),
        Encoding::Utf16Le => decode_utf16(body, true),
        Encoding::Utf16Be => decode_utf16(body, false),
    }
}

fn strip_bom(bytes: &[u8], encoding: Encoding) -> &[u8] {
    match encoding {
        Encoding::Utf8 if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) => &bytes[3..],
        Encoding::Utf16Le | Encoding::Utf16Be if bytes.len() >= 2 => &bytes[2..],
        _ => bytes,
    }
}

fn decode_windows1252_byte(b: u8) -> char {
    match b {
        0x80..=0x9F => crate::windows_1252(b as u32).unwrap_or('\u{FFFD}'),
        _ => b as char,
    }
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let unit = |i: usize| -> u16 {
        if little_endian {
            u16::from_le_bytes([bytes[i], bytes[i + 1]])
        } else {
            u16::from_be_bytes([bytes[i], bytes[i + 1]])
        }
    };
    let mut out = String::new();
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        let u = unit(i);
        i += 2;
        if (0xD800..0xDC00).contains(&u) {
            // High surrogate: try to pair with a following low one.
            if i + 1 < bytes.len() {
                let u2 = unit(i);
                if (0xDC00..0xE000).contains(&u2) {
                    let cp = 0x10000 + (((u as u32 - 0xD800) << 10) | (u2 as u32 - 0xDC00));
                    out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                    i += 2;
                    continue;
                }
            }
            out.push('\u{FFFD}');
        } else if (0xDC00..0xE000).contains(&u) {
            out.push('\u{FFFD}'); // lone low surrogate
        } else {
            out.push(char::from_u32(u as u32).unwrap_or('\u{FFFD}'));
        }
    }
    if i < bytes.len() {
        out.push('\u{FFFD}'); // trailing half-unit
    }
    out
}

fn starts_with_ascii_case_insensitive(bytes: &[u8], prefix: &str) -> bool {
    !bytes.is_empty()
        && bytes.len() >= prefix.len()
        && bytes[..prefix.len()]
            .iter()
            .zip(prefix.bytes())
            .all(|(a, b)| a.eq_ignore_ascii_case(&b))
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|w| w == needle)
}

/// Prescans the first 1024 bytes for a meta charset declaration,
/// following the HTML "prescan a byte stream" algorithm (subset:
/// comments and other tags are skipped coarsely).
pub fn prescan_meta_charset(bytes: &[u8]) -> Option<String> {
    let limit = bytes.len().min(1024);
    let data = &bytes[..limit];
    let mut pos = 0usize;
    while pos < limit {
        if starts_with_ascii_case_insensitive(&data[pos..], b"<!--") {
            match find_subslice(&data[pos + 4..], b"-->") {
                Some(end) => pos += 4 + end + 3,
                None => break,
            }
            continue;
        }
        let is_meta = starts_with_ascii_case_insensitive(&data[pos..], b"<meta")
            && data
                .get(pos + 5)
                .map(|c| matches!(c, b' ' | b'\t' | b'\n' | 0x0C | b'\r' | b'/' | b'>'))
                .unwrap_or(false);
        if is_meta {
            let (charset, next_pos) = parse_meta_tag_attributes(data, pos + 5);
            if let Some(label) = charset {
                return Some(label);
            }
            pos = next_pos;
            continue;
        }
        if data[pos] == b'<' {
            // Skip other tags coarsely: advance past the next '>'.
            match data[pos..].iter().position(|&c| c == b'>') {
                Some(gt) => pos += gt + 1,
                None => break,
            }
            continue;
        }
        pos += 1;
    }
    None
}

/// Parses attributes in a `<meta ...>` tag starting just after
/// `<meta`. Returns the charset label (direct `charset=` attr, or
/// extracted from `content=` when `http-equiv` is content-type) and
/// the position just past the tag.
fn parse_meta_tag_attributes(data: &[u8], start: usize) -> (Option<String>, usize) {
    let mut pos = start;
    let mut charset_attr: Option<String> = None;
    let mut http_equiv: Option<String> = None;
    let mut content_attr: Option<String> = None;
    loop {
        // Skip whitespace and stray '/' (e.g. XHTML-style "/>").
        while pos < data.len() && (data[pos] as char).is_whitespace() {
            pos += 1;
        }
        if pos >= data.len() {
            break;
        }
        if data[pos] == b'>' {
            pos += 1;
            break;
        }
        if data[pos] == b'/' {
            pos += 1;
            continue;
        }
        // Attribute name.
        let name_start = pos;
        while pos < data.len()
            && !(data[pos] as char).is_whitespace()
            && data[pos] != b'='
            && data[pos] != b'>'
            && data[pos] != b'/'
        {
            pos += 1;
        }
        let name = String::from_utf8_lossy(&data[name_start..pos]).to_ascii_lowercase();
        // Optional '=value'.
        while pos < data.len() && (data[pos] as char).is_whitespace() {
            pos += 1;
        }
        let mut value = String::new();
        if pos < data.len() && data[pos] == b'=' {
            pos += 1;
            while pos < data.len() && (data[pos] as char).is_whitespace() {
                pos += 1;
            }
            if pos < data.len() && (data[pos] == b'"' || data[pos] == b'\'') {
                let quote = data[pos];
                pos += 1;
                let value_start = pos;
                while pos < data.len() && data[pos] != quote {
                    pos += 1;
                }
                value = String::from_utf8_lossy(&data[value_start..pos]).into_owned();
                if pos < data.len() {
                    pos += 1;
                }
            } else {
                let value_start = pos;
                while pos < data.len()
                    && !(data[pos] as char).is_whitespace()
                    && data[pos] != b'>'
                {
                    pos += 1;
                }
                value = String::from_utf8_lossy(&data[value_start..pos]).into_owned();
            }
        }
        match name.as_str() {
            "charset" => charset_attr = Some(value),
            "http-equiv" => http_equiv = Some(value),
            "content" => content_attr = Some(value),
            _ => {}
        }
    }
    if let Some(cs) = charset_attr {
        return (Some(cs), pos);
    }
    if let Some(equiv) = http_equiv {
        if equiv.trim().eq_ignore_ascii_case("content-type") {
            if let Some(content) = content_attr {
                if let Some(label) = extract_charset_from_content(&content) {
                    return (Some(label), pos);
                }
            }
        }
    }
    (None, pos)
}

/// Extracts `charset=...` from a content-type meta `content` value.
fn extract_charset_from_content(content: &str) -> Option<String> {
    let lower = content.to_ascii_lowercase();
    let idx = lower.find("charset")?;
    let after = &content[idx + "charset".len()..];
    let after = after.trim_start();
    let after = after.strip_prefix('=')?.trim_start();
    let end = after
        .find(|c: char| c == ';' || c.is_whitespace())
        .unwrap_or(after.len());
    let label = after[..end].trim().trim_matches(|c| c == '"' || c == '\'');
    if label.is_empty() {
        None
    } else {
        Some(label.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bom_wins_and_is_stripped() {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice("héllo".as_bytes());
        assert_eq!(sniff_encoding(&bytes), Encoding::Utf8);
        assert_eq!(decode_document(&bytes), "héllo");

        // UTF-16LE with a surrogate pair (U+1D11E musical symbol).
        let mut le = vec![0xFF, 0xFE];
        for unit in [0x0048u16, 0x0069, 0xD834, 0xDD1E] {
            le.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(sniff_encoding(&le), Encoding::Utf16Le);
        assert_eq!(decode_document(&le), "Hi\u{1D11E}");

        // UTF-16BE.
        let mut be = vec![0xFE, 0xFF];
        for unit in [0x0048u16, 0x0069] {
            be.extend_from_slice(&unit.to_be_bytes());
        }
        assert_eq!(sniff_encoding(&be), Encoding::Utf16Be);
        assert_eq!(decode_document(&be), "Hi");
    }

    #[test]
    fn meta_charset_windows1252() {
        // 0xE9 is é in windows-1252, 0x93/0x94 are curly quotes.
        let mut bytes = b"<meta charset=windows-1252><p>caf\xE9 \x93hi\x94</p>".to_vec();
        assert_eq!(sniff_encoding(&bytes), Encoding::Windows1252);
        let text = decode_document(&bytes);
        assert!(text.contains("café \u{201C}hi\u{201D}"), "{text}");
        // The iso-8859-1 label family maps to windows-1252 too.
        bytes = b"<meta charset=ISO-8859-1><p>\x93</p>".to_vec();
        assert_eq!(sniff_encoding(&bytes), Encoding::Windows1252);
    }

    #[test]
    fn meta_http_equiv_form() {
        let bytes =
            b"<meta http-equiv=\"Content-Type\" content=\"text/html; charset=UTF-8\"><p>ok</p>"
                .to_vec();
        assert_eq!(sniff_encoding(&bytes), Encoding::Utf8);
        assert_eq!(
            prescan_meta_charset(&bytes).as_deref(),
            Some("UTF-8")
        );
    }

    #[test]
    fn meta_utf16_label_means_utf8_quirk() {
        let bytes = "<meta charset=utf-16le><p>héllo</p>".as_bytes().to_vec();
        assert_eq!(sniff_encoding(&bytes), Encoding::Utf8);
        assert!(decode_document(&bytes).contains("héllo"));
    }

    #[test]
    fn prescan_scope_and_comment_skipping() {
        // A meta tag inside a comment is skipped; the real one wins.
        let bytes = b"<!-- <meta charset=windows-1252> --><meta charset=utf-8><p>x</p>".to_vec();
        assert_eq!(prescan_meta_charset(&bytes).as_deref(), Some("utf-8"));
        // Beyond the 1024-byte prescan window: ignored, UTF-8 fallback.
        let mut bytes = vec![b' '; 1100];
        bytes.extend_from_slice(b"<meta charset=windows-1252>");
        assert_eq!(sniff_encoding(&bytes), Encoding::Utf8);
        assert_eq!(prescan_meta_charset(&bytes), None);
    }

    #[test]
    fn unknown_label_falls_back_to_utf8() {
        let bytes = b"<meta charset=shift_jis><p>ok</p>".to_vec();
        assert_eq!(sniff_encoding(&bytes), Encoding::Utf8);
        assert_eq!(decode_document(&bytes), "<meta charset=shift_jis><p>ok</p>");
    }

    #[test]
    fn label_lookup_details() {
        assert_eq!(encoding_from_label(" UTF-8 "), Some(Encoding::Utf8));
        assert_eq!(encoding_from_label("utf8"), Some(Encoding::Utf8));
        assert_eq!(encoding_from_label("latin1"), Some(Encoding::Windows1252));
        assert_eq!(encoding_from_label("utf-16"), None);
    }
}
