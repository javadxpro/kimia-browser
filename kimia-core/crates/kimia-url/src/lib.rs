//! KIMIA URL parser.
//!
//! A from-scratch implementation of the WHATWG URL Standard, built up
//! incrementally. This first milestone covers scheme/authority/host/port
//! parsing (domain, IPv4, IPv6, opaque hosts), dot-segment path
//! normalization, serialization and relative resolution against a base
//! URL — the foundation every later layer (resource loading, navigation)
//! needs.
//!
//! Domain-to-ASCII follows UTS #46 (see `uts46.rs`) with the URL
//! Standard's parameters: non-transitional processing, STD3 ASCII
//! rules and hyphen checks off, bidi/context checks on.

mod punycode;
mod uts46;
pub(crate) mod uts46_tables;

/// Host component of a parsed URL.
#[derive(Debug, Clone, PartialEq)]
pub enum Host {
    /// A domain name (percent-decoded and lowercased).
    Domain(String),
    Ipv4([u8; 4]),
    Ipv6([u16; 8]),
    /// Empty host (e.g. `file:///path`).
    Empty,
    /// Opaque host for non-special schemes.
    Opaque(String),
}

/// Display (Unicode) form of an ASCII domain: `xn--` labels
/// are punycode-decoded back to their Unicode spelling.
/// Labels that fail to decode pass through unchanged.
pub fn domain_to_unicode(domain: &str) -> String {
    let mut out = String::with_capacity(domain.len());
    for (i, label) in domain.split('.').enumerate() {
        if i > 0 {
            out.push('.');
        }
        let b = label.as_bytes();
        let decoded = if b.len() > 4
            && b[0].eq_ignore_ascii_case(&b'x')
            && b[1].eq_ignore_ascii_case(&b'n')
            && &b[2..4] == b"--"
        {
            punycode::decode(&label[4..]).ok()
        } else {
            None
        };
        match decoded {
            Some(u) => out.push_str(&u),
            None => out.push_str(label),
        }
    }
    out
}

impl Host {
    /// Unicode display form of this host (domain labels
    /// decoded; IP forms serialize as usual).
    pub fn to_unicode(&self) -> String {
        match self {
            Host::Domain(d) => domain_to_unicode(d),
            other => other.serialize(),
        }
    }

    pub fn serialize(&self) -> String {
        match self {
            Host::Domain(d) => d.clone(),
            Host::Opaque(d) => percent_encode(d, EncodeSet::OpaqueHost),
            Host::Empty => String::new(),
            Host::Ipv4(a) => format!("{}.{}.{}.{}", a[0], a[1], a[2], a[3]),
            Host::Ipv6(a) => format!("[{}]", serialize_ipv6(a)),
        }
    }
}

/// A parsed URL.
#[derive(Debug, Clone, PartialEq)]
pub struct Url {
    pub scheme: String,
    pub username: String,
    pub password: Option<String>,
    pub host: Host,
    pub port: Option<u16>,
    pub path: Vec<String>,
    pub query: Option<String>,
    pub fragment: Option<String>,
    /// True when the path is opaque (e.g. `mailto:user@example.com`) and
    /// relative resolution against it is not possible.
    pub cannot_be_a_base: bool,
}

impl Url {
    /// Parses `input` as an absolute URL.
    pub fn parse(input: &str) -> Result<Url, ParseError> {
        parse_with_base(input, None)
    }

    /// Parses `input`, resolving it against `base` if it is relative.
    pub fn parse_with_base(input: &str, base: Option<&Url>) -> Result<Url, ParseError> {
        parse_with_base(input, base)
    }

    pub fn serialize(&self) -> String {
        let mut out = String::new();
        out.push_str(&self.scheme);
        out.push(':');
        if self.cannot_be_a_base {
            if let Some(first) = self.path.first() {
                out.push_str(&percent_encode(first, EncodeSet::C0));
            }
        } else {
            out.push_str("//");
            if !self.username.is_empty() || self.password.is_some() {
                out.push_str(&percent_encode(&self.username, EncodeSet::Userinfo));
                if let Some(p) = &self.password {
                    out.push(':');
                    out.push_str(&percent_encode(p, EncodeSet::Userinfo));
                }
                out.push('@');
            }
            out.push_str(&self.host.serialize());
            if let Some(port) = self.port {
                out.push(':');
                out.push_str(&port.to_string());
            }
            out.push('/');
            let encoded_path: Vec<String> = self
                .path
                .iter()
                .map(|segment| percent_encode(segment, EncodeSet::Path))
                .collect();
            out.push_str(&encoded_path.join("/"));
            if self.scheme == "file"
                && self.path.len() == 1
                && is_windows_drive_letter(&self.path[0])
            {
                out.push('/');
            }
        }
        if let Some(q) = &self.query {
            out.push('?');
            let set = if is_special_scheme(&self.scheme) {
                EncodeSet::SpecialQuery
            } else {
                EncodeSet::Query
            };
            out.push_str(&percent_encode(q, set));
        }
        if let Some(f) = &self.fragment {
            out.push('#');
            out.push_str(&percent_encode(f, EncodeSet::Fragment));
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ParseError {
    EmptyInput,
    NoScheme,
    InvalidScheme,
    InvalidHost,
    InvalidPort,
    InvalidIpv4,
    InvalidIpv6,
    MissingHost,
    CannotBeBaseRelative,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let msg = match self {
            ParseError::EmptyInput => "empty input",
            ParseError::NoScheme => "no scheme and no base",
            ParseError::InvalidScheme => "invalid scheme",
            ParseError::InvalidHost => "invalid host",
            ParseError::InvalidPort => "invalid port",
            ParseError::InvalidIpv4 => "invalid IPv4 address",
            ParseError::InvalidIpv6 => "invalid IPv6 address",
            ParseError::MissingHost => "missing host",
            ParseError::CannotBeBaseRelative => "cannot-be-a-base URL used as base",
        };
        write!(f, "{}", msg)
    }
}

impl std::error::Error for ParseError {}

pub fn is_special_scheme(scheme: &str) -> bool {
    matches!(scheme, "http" | "https" | "ws" | "wss" | "ftp" | "file")
}

/// Resolves [href] against an absolute [base] URL and
/// serializes the result (WHATWG relative resolution).
/// None when either side fails to parse as required.
pub fn resolve_url(base: &str, href: &str) -> Option<String> {
    let b = Url::parse(base).ok()?;
    Url::parse_with_base(href, Some(&b)).ok().map(|u| u.serialize())
}

/// Unicode display host of an absolute URL (punycode labels
/// decoded). None on parse failure or when the URL has no host.
pub fn unicode_host(input: &str) -> Option<String> {
    let url = Url::parse(input).ok()?;
    match &url.host {
        Host::Empty => None,
        h => Some(h.to_unicode()),
    }
}

pub fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        "ftp" => Some(21),
        _ => None,
    }
}

pub fn parse_with_base(input: &str, base: Option<&Url>) -> Result<Url, ParseError> {
    let cleaned = clean(input);
    if cleaned.is_empty() {
        return match base {
            Some(b) => {
                let mut u = b.clone();
                u.fragment = None;
                Ok(u)
            }
            None => Err(ParseError::EmptyInput),
        };
    }
    if let Some((scheme, rest)) = split_scheme(&cleaned) {
        return parse_absolute(&scheme, rest);
    }
    let base = base.ok_or(ParseError::NoScheme)?;
    resolve_relative(&cleaned, base)
}

/// WHATWG input preprocessing: trim leading/trailing C0 controls or space,
/// then remove all ASCII tab and newline characters.
fn clean(input: &str) -> String {
    let trimmed = input.trim_matches(|c: char| c <= ' ');
    trimmed
        .chars()
        .filter(|c| *c != '\t' && *c != '\n' && *c != '\r')
        .collect()
}

/// Splits `scheme:` off the front of `s`, returning (lowercased scheme, rest).
fn split_scheme(s: &str) -> Option<(String, &str)> {
    let mut chars = s.char_indices();
    let (_, first) = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    for (i, c) in chars {
        if c == ':' {
            return Some((s[..i].to_ascii_lowercase(), &s[i + 1..]));
        }
        if !(c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') {
            return None;
        }
    }
    None
}

fn split_query_fragment(s: &str) -> (String, Option<String>, Option<String>) {
    let (before_frag, fragment) = match s.find('#') {
        Some(i) => (s[..i].to_string(), Some(s[i + 1..].to_string())),
        None => (s.to_string(), None),
    };
    match before_frag.find('?') {
        Some(i) => (
            before_frag[..i].to_string(),
            Some(before_frag[i + 1..].to_string()),
            fragment,
        ),
        None => (before_frag, None, fragment),
    }
}

fn parse_absolute(scheme: &str, rest: &str) -> Result<Url, ParseError> {
    let special = is_special_scheme(scheme);
    let (main, query, fragment) = split_query_fragment(rest);
    if scheme == "file" {
        return parse_file_url(main, query, fragment);
    }
    let mut url = Url {
        scheme: scheme.to_string(),
        username: String::new(),
        password: None,
        host: Host::Empty,
        port: None,
        path: Vec::new(),
        query,
        fragment,
        cannot_be_a_base: false,
    };

    if special {
        // Special schemes ignore any number of leading '/' and '\'.
        let trimmed = main.trim_start_matches(['/', '\\']);
        let (authority, path_str) = split_authority_path(trimmed, true);
        let (user, pass, host, port) = parse_authority(&authority, scheme)?;
        if scheme != "file" && matches!(host, Host::Empty) {
            return Err(ParseError::MissingHost);
        }
        url.username = user;
        url.password = pass;
        url.host = host;
        url.port = port;
        url.path = parse_path(&path_str, true, &[], false);
        return Ok(url);
    }

    if let Some(after) = main.strip_prefix("//") {
        let (authority, path_str) = split_authority_path(after, false);
        let (user, pass, host, port) = parse_authority(&authority, scheme)?;
        url.username = user;
        url.password = pass;
        url.host = host;
        url.port = port;
        url.path = parse_path(&path_str, false, &[], false);
        return Ok(url);
    }

    // Opaque path (cannot-be-a-base), e.g. `mailto:user@example.com`.
    url.cannot_be_a_base = true;
    url.path = vec![main];
    Ok(url)
}

fn resolve_relative(input: &str, base: &Url) -> Result<Url, ParseError> {
    if let Some(frag) = input.strip_prefix('#') {
        let mut u = base.clone();
        u.fragment = Some(frag.to_string());
        return Ok(u);
    }
    let special = is_special_scheme(&base.scheme);
    let (main, query, fragment) = split_query_fragment(input);
    if main.is_empty() {
        // Query-only reference: keep everything except query/fragment.
        let mut u = base.clone();
        u.query = query;
        u.fragment = fragment;
        return Ok(u);
    }
    let is_netpath = main.starts_with("//")
        || (special
            && (main.starts_with("/\\") || main.starts_with("\\/") || main.starts_with("\\\\")));
    if is_netpath {
        return parse_absolute(&base.scheme, &main);
    }
    if base.cannot_be_a_base {
        return Err(ParseError::CannotBeBaseRelative);
    }
    let mut url = base.clone();
    url.query = query;
    url.fragment = fragment;
    let file_base = base.scheme == "file";
    if file_base {
        // A drive-letter path replaces the whole path (the host is
        // inherited from the base).
        let bs = char::from(92u8);
        let trimmed = main.trim_start_matches(['/', bs]);
        let first_seg_end = trimmed.find(['/', bs]).unwrap_or(trimmed.len());
        if is_windows_drive_letter(&trimmed[..first_seg_end]) {
            url.path = parse_path(trimmed, true, &[], true);
            return Ok(url);
        }
    }
    let starts_abs = main.starts_with('/') || (special && main.starts_with('\\'));
    if starts_abs {
        url.path = parse_path(&main, special, &[], file_base);
    } else {
        let mut initial = base.path.clone();
        initial.pop(); // drop the last ("file") segment before merging
        url.path = parse_path(&main, special, &initial, file_base);
    }
    Ok(url)
}

fn split_authority_path(s: &str, special: bool) -> (String, String) {
    let mut end = s.len();
    for (i, c) in s.char_indices() {
        if c == '/' || (special && c == '\\') {
            end = i;
            break;
        }
    }
    (s[..end].to_string(), s[end..].to_string())
}

fn parse_authority(
    auth: &str,
    scheme: &str,
) -> Result<(String, Option<String>, Host, Option<u16>), ParseError> {
    let (userinfo, hostport) = match auth.rfind('@') {
        Some(i) => (Some(&auth[..i]), &auth[i + 1..]),
        None => (None, auth),
    };
    let (username, password) = match userinfo {
        None => (String::new(), None),
        Some(ui) => match ui.find(':') {
            Some(i) => (ui[..i].to_string(), Some(ui[i + 1..].to_string())),
            None => (ui.to_string(), None),
        },
    };

    let (host_str, port_str): (String, Option<String>) = if hostport.starts_with('[') {
        match hostport.find(']') {
            Some(end) => {
                let after = &hostport[end + 1..];
                if after.is_empty() {
                    (hostport[..=end].to_string(), None)
                } else if let Some(p) = after.strip_prefix(':') {
                    (hostport[..=end].to_string(), Some(p.to_string()))
                } else {
                    return Err(ParseError::InvalidHost);
                }
            }
            None => return Err(ParseError::InvalidIpv6),
        }
    } else {
        match hostport.find(':') {
            Some(i) => (hostport[..i].to_string(), Some(hostport[i + 1..].to_string())),
            None => (hostport.to_string(), None),
        }
    };

    let host = parse_host(&host_str, is_special_scheme(scheme))?;
    let port = match port_str {
        None => None,
        Some(p) if p.is_empty() => None,
        Some(p) => {
            if !p.chars().all(|c| c.is_ascii_digit()) {
                return Err(ParseError::InvalidPort);
            }
            let v: u64 = p.parse().map_err(|_| ParseError::InvalidPort)?;
            if v > 65535 {
                return Err(ParseError::InvalidPort);
            }
            let v16 = v as u16;
            if Some(v16) == default_port(scheme) {
                None
            } else {
                Some(v16)
            }
        }
    };
    Ok((username, password, host, port))
}

/// WHATWG percent-encode sets used during serialization.
#[derive(Clone, Copy)]
enum EncodeSet {
    /// C0 controls and everything above U+007E.
    C0,
    Fragment,
    Query,
    SpecialQuery,
    Path,
    Userinfo,
    OpaqueHost,
}

fn should_percent_encode(byte: u8, set: EncodeSet) -> bool {
    if byte <= 0x1F || byte > 0x7E {
        return true;
    }
    match set {
        EncodeSet::C0 => false,
        EncodeSet::Fragment => matches!(byte, b' ' | b'"' | b'<' | b'>' | b'`'),
        EncodeSet::Query => matches!(byte, b' ' | b'"' | b'#' | b'<' | b'>'),
        EncodeSet::SpecialQuery => matches!(byte, b' ' | b'"' | b'#' | b'<' | b'>' | b'\\'),
        EncodeSet::Path => matches!(
            byte,
            b' ' | b'"' | b'#' | b'<' | b'>' | b'?' | b'`' | b'{' | b'}'
        ),
        EncodeSet::Userinfo => matches!(
            byte,
            b' '
                | b'"'
                | b'#'
                | b'<'
                | b'>'
                | b'?'
                | b'`'
                | b'{'
                | b'}'
                | b'/'
                | b':'
                | b';'
                | b'='
                | b'@'
                | b'['
                | b'\\'
                | b']'
                | b'^'
                | b'|'
        ),
        EncodeSet::OpaqueHost => matches!(
            byte,
            b' ' | b'#' | b'/' | b':' | b'<' | b'>' | b'?' | b'@' | b'[' | b'\\' | b']' | b'^'
                | b'|'
        ),
    }
}

fn percent_encode(input: &str, set: EncodeSet) -> String {
    let mut out = String::with_capacity(input.len());
    for &byte in input.as_bytes() {
        if should_percent_encode(byte, set) {
            out.push('%');
            out.push_str(&format!("{:02X}", byte));
        } else {
            out.push(byte as char);
        }
    }
    out
}

fn parse_host(input: &str, special: bool) -> Result<Host, ParseError> {
    if input.starts_with('[') {
        let inner = input
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .ok_or(ParseError::InvalidIpv6)?;
        return parse_ipv6(inner).map(Host::Ipv6);
    }
    if special {
        if input.is_empty() {
            return Ok(Host::Empty);
        }
        let decoded = percent_decode(input);
        for c in decoded.chars() {
            if is_forbidden_host_code_point(c) {
                return Err(ParseError::InvalidHost);
            }
        }
        let lowered = decoded.to_lowercase();
        if ends_in_a_number(&lowered) {
            return parse_ipv4(&lowered).map(Host::Ipv4);
        }
        // UTS-46 mapping subsumes the lowercasing above
        // (uppercase letters map to lowercase), so the
        // percent-decoded input goes straight to the mapper.
        return uts46::domain_to_ascii(&decoded)
            .map_err(|_| ParseError::InvalidHost)
            .map(Host::Domain);
    }
    if input.is_empty() {
        return Ok(Host::Empty);
    }
    for c in input.chars() {
        if is_forbidden_opaque_host_code_point(c) {
            return Err(ParseError::InvalidHost);
        }
    }
    Ok(Host::Opaque(input.to_string()))
}

fn is_forbidden_host_code_point(c: char) -> bool {
    matches!(
        c,
        '\u{0}'..='\u{1f}'
            | ' '
            | '#'
            | '%'
            | '/'
            | ':'
            | '<'
            | '>'
            | '?'
            | '@'
            | '['
            | '\\'
            | ']'
            | '^'
            | '|'
    )
}

fn is_forbidden_opaque_host_code_point(c: char) -> bool {
    matches!(
        c,
        '\u{0}'..='\u{1f}'
            | ' '
            | '#'
            | '/'
            | ':'
            | '<'
            | '>'
            | '?'
            | '@'
            | '['
            | '\\'
            | ']'
            | '^'
            | '|'
    )
}

fn ends_in_a_number(input: &str) -> bool {
    let mut parts: Vec<&str> = input.split('.').collect();
    if parts.last().map(|s| s.is_empty()).unwrap_or(false) {
        parts.pop();
    }
    match parts.last() {
        None => false,
        Some(last) => {
            if !last.is_empty() && last.chars().all(|c| c.is_ascii_digit()) {
                return true;
            }
            parse_ipv4_number(last).is_some()
        }
    }
}

/// Parses one IPv4 part: decimal, octal (leading 0) or hex (0x).
fn parse_ipv4_number(input: &str) -> Option<u64> {
    if input.is_empty() {
        return Some(0);
    }
    let (digits, radix) = if let Some(hex) = input
        .strip_prefix("0x")
        .or_else(|| input.strip_prefix("0X"))
    {
        (hex, 16)
    } else if input.len() >= 2 && input.starts_with('0') {
        (&input[1..], 8)
    } else {
        (input, 10)
    };
    if digits.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(digits, radix).ok()
}

fn parse_ipv4(input: &str) -> Result<[u8; 4], ParseError> {
    let mut parts: Vec<&str> = input.split('.').collect();
    if parts.last().map(|s| s.is_empty()).unwrap_or(false) {
        parts.pop();
    }
    if parts.is_empty() || parts.len() > 4 {
        return Err(ParseError::InvalidIpv4);
    }
    let mut numbers: Vec<u64> = Vec::new();
    for part in &parts {
        numbers.push(parse_ipv4_number(part).ok_or(ParseError::InvalidIpv4)?);
    }
    for n in &numbers[..numbers.len() - 1] {
        if *n > 255 {
            return Err(ParseError::InvalidIpv4);
        }
    }
    let last_max = 256u64.pow((5 - numbers.len()) as u32);
    if *numbers.last().unwrap() >= last_max {
        return Err(ParseError::InvalidIpv4);
    }
    let mut out = [0u8; 4];
    let n = numbers.len();
    for i in 0..n - 1 {
        out[i] = numbers[i] as u8;
    }
    let mut last = *numbers.last().unwrap();
    for i in (n - 1..4).rev() {
        out[i] = (last % 256) as u8;
        last /= 256;
    }
    Ok(out)
}

fn parse_ipv6(input: &str) -> Result<[u16; 8], ParseError> {
    let chars: Vec<char> = input.chars().collect();
    let mut address = [0u16; 8];
    let mut piece_index: usize = 0;
    let mut compress: Option<usize> = None;
    let mut i: usize = 0;

    if i < chars.len() && chars[i] == ':' {
        if i + 1 >= chars.len() || chars[i + 1] != ':' {
            return Err(ParseError::InvalidIpv6);
        }
        i += 2;
        piece_index += 1;
        compress = Some(piece_index);
    }

    while i < chars.len() {
        if piece_index == 8 {
            return Err(ParseError::InvalidIpv6);
        }
        if chars[i] == ':' {
            if compress.is_some() {
                return Err(ParseError::InvalidIpv6);
            }
            i += 1;
            piece_index += 1;
            compress = Some(piece_index);
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i].is_ascii_hexdigit() {
            i += 1;
        }
        if i < chars.len() && chars[i] == '.' {
            // IPv4 tail (e.g. ::ffff:192.168.0.1): reparse from `start`.
            if piece_index > 6 {
                return Err(ParseError::InvalidIpv6);
            }
            let tail: String = chars[start..].iter().collect();
            let v4 = parse_ipv4_strict(&tail)?;
            address[piece_index] = ((v4[0] as u16) << 8) | v4[1] as u16;
            address[piece_index + 1] = ((v4[2] as u16) << 8) | v4[3] as u16;
            piece_index += 2;
            break;
        }
        if start == i || i - start > 4 {
            return Err(ParseError::InvalidIpv6);
        }
        let piece: String = chars[start..i].iter().collect();
        let value = u16::from_str_radix(&piece, 16).map_err(|_| ParseError::InvalidIpv6)?;
        address[piece_index] = value;
        piece_index += 1;
        if i >= chars.len() {
            break;
        }
        if chars[i] == ':' {
            i += 1;
            if i >= chars.len() {
                return Err(ParseError::InvalidIpv6);
            }
        } else {
            return Err(ParseError::InvalidIpv6);
        }
    }

    match compress {
        None => {
            if piece_index != 8 {
                return Err(ParseError::InvalidIpv6);
            }
        }
        Some(comp) => {
            let mut swaps = piece_index as i32 - comp as i32;
            let mut idx = 7i32;
            while idx > 0 && swaps > 0 {
                let a = idx as usize;
                let b = (comp as i32 + swaps - 1) as usize;
                address.swap(a, b);
                idx -= 1;
                swaps -= 1;
            }
        }
    }
    Ok(address)
}

fn parse_ipv4_strict(input: &str) -> Result<[u8; 4], ParseError> {
    let parts: Vec<&str> = input.split('.').collect();
    if parts.len() != 4 {
        return Err(ParseError::InvalidIpv6);
    }
    let mut out = [0u8; 4];
    for (idx, p) in parts.iter().enumerate() {
        if p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()) {
            return Err(ParseError::InvalidIpv6);
        }
        let v: u32 = p.parse().map_err(|_| ParseError::InvalidIpv6)?;
        if v > 255 {
            return Err(ParseError::InvalidIpv6);
        }
        out[idx] = v as u8;
    }
    Ok(out)
}

fn serialize_ipv6(addr: &[u16; 8]) -> String {
    // Longest run of two or more zero pieces collapses to "::" (first wins).
    let (mut best_start, mut best_len) = (usize::MAX, 0usize);
    let (mut cur_start, mut cur_len) = (usize::MAX, 0usize);
    for (i, &piece) in addr.iter().enumerate() {
        if piece == 0 {
            if cur_start == usize::MAX {
                cur_start = i;
                cur_len = 1;
            } else {
                cur_len += 1;
            }
            if cur_len > best_len {
                best_start = cur_start;
                best_len = cur_len;
            }
        } else {
            cur_start = usize::MAX;
            cur_len = 0;
        }
    }
    let mut out = String::new();
    let mut i = 0;
    while i < 8 {
        if best_len >= 2 && i == best_start {
            out.push_str("::");
            i += best_len;
            continue;
        }
        if i > 0 && !out.ends_with(':') {
            out.push(':');
        }
        out.push_str(&format!("{:x}", addr[i]));
        i += 1;
    }
    if out.is_empty() {
        out.push_str("::");
    }
    out
}

fn is_single_dot(s: &str) -> bool {
    s == "." || s.eq_ignore_ascii_case("%2e")
}

fn is_double_dot(s: &str) -> bool {
    s == ".."
        || s.eq_ignore_ascii_case("%2e.")
        || s.eq_ignore_ascii_case(".%2e")
        || s.eq_ignore_ascii_case("%2e%2e")
}

fn process_segments(out: &mut Vec<String>, input: &[String], protect_drive: bool) {
    for (idx, seg) in input.iter().enumerate() {
        let last = idx + 1 == input.len();
        if is_double_dot(seg) {
            // A `file:` path may never pop above its drive letter.
            let at_drive_root = protect_drive
                && out.len() == 1
                && is_windows_drive_letter(&out[0]);
            if !at_drive_root {
                out.pop();
            }
            if last {
                out.push(String::new());
            }
        } else if is_single_dot(seg) {
            if last {
                out.push(String::new());
            }
        } else {
            out.push(seg.clone());
        }
    }
}

/// Parses a path string (already stripped of query/fragment), continuing
/// dot-segment normalization from `initial` segments.
fn parse_path(path_str: &str, special: bool, initial: &[String], is_file: bool) -> Vec<String> {
    let mut out: Vec<String> = initial.to_vec();
    if path_str.is_empty() {
        if out.is_empty() {
            out.push(String::new());
        }
        return out;
    }
    let mut segments: Vec<String> = if special {
        path_str
            .split(['/', '\\'])
            .map(|s| s.to_string())
            .collect()
    } else {
        path_str.split('/').map(|s| s.to_string()).collect()
    };
    let starts_with_delim =
        path_str.starts_with('/') || (special && path_str.starts_with('\\'));
    if starts_with_delim && segments.first().map(|s| s.is_empty()).unwrap_or(false) {
        segments.remove(0);
    }
    process_segments(&mut out, &segments, is_file);
    if is_file {
        if let Some(first) = out.first_mut() {
            if is_windows_drive_letter(first) {
                *first = normalize_drive_letter(first);
            }
        }
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

/// A Windows drive letter segment: ASCII letter + ':' or '|'.
fn is_windows_drive_letter(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 2 && b[0].is_ascii_alphabetic() && (b[1] == b':' || b[1] == b'|')
}

fn normalize_drive_letter(s: &str) -> String {
    format!("{}:", &s[..1])
}

/// Parses a `file:` URL (WHATWG file scheme state, subset): an
/// optional host (`localhost` normalizes to empty), and paths that
/// may begin with a Windows drive letter.
fn parse_file_url(
    main: String,
    query: Option<String>,
    fragment: Option<String>,
) -> Result<Url, ParseError> {
    let mut url = Url {
        scheme: "file".to_string(),
        username: String::new(),
        password: None,
        host: Host::Empty,
        port: None,
        path: Vec::new(),
        query,
        fragment,
        cannot_be_a_base: false,
    };
    let bs = char::from(92u8);
    let trimmed = main.trim_start_matches(['/', bs]);
    let first_seg_end = trimmed.find(['/', bs]).unwrap_or(trimmed.len());
    if is_windows_drive_letter(&trimmed[..first_seg_end]) {
        url.path = parse_path(trimmed, true, &[], true);
        return Ok(url);
    }
    let first_two: Vec<char> = main.chars().take(2).collect();
    let has_authority = first_two.len() == 2
        && (first_two[0] == '/' || first_two[0] == bs)
        && (first_two[1] == '/' || first_two[1] == bs);
    if has_authority {
        let (authority, path_str) = split_authority_path(&main[2..], true);
        url.host = parse_file_host(&authority)?;
        url.path = parse_path(&path_str, true, &[], true);
        return Ok(url);
    }
    url.path = parse_path(trimmed, true, &[], true);
    Ok(url)
}

fn parse_file_host(authority: &str) -> Result<Host, ParseError> {
    if authority.is_empty() || authority.eq_ignore_ascii_case("localhost") {
        return Ok(Host::Empty);
    }
    match parse_host(authority, true)? {
        Host::Domain(domain) => Ok(Host::Domain(domain)),
        Host::Empty => Ok(Host::Empty),
        _ => Err(ParseError::InvalidHost),
    }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ser(input: &str) -> String {
        Url::parse(input).unwrap().serialize()
    }

    #[test]
    fn unicode_host_display_form() {
        assert_eq!(unicode_host("https://bücher.example/x"), Some("bücher.example".to_string()));
        assert_eq!(unicode_host("https://xn--bcher-kva.example/"), Some("bücher.example".to_string()));
        assert_eq!(unicode_host("https://faß.de/"), Some("faß.de".to_string()));
        assert_eq!(unicode_host("https://example.com/"), Some("example.com".to_string()));
        assert_eq!(unicode_host("http://127.0.0.1:8080/"), Some("127.0.0.1".to_string()));
        assert_eq!(unicode_host("https://[2001:db8::1]/"), Some("[2001:db8::1]".to_string()));
        assert_eq!(unicode_host("not a url"), None);
        assert_eq!(unicode_host("https://😀.example/"), Some("😀.example".to_string()));
    }

    #[test]
    fn basic_https() {
        let u = Url::parse("https://Example.COM/Path?Q=1#Frag").unwrap();
        assert_eq!(u.scheme, "https");
        assert_eq!(u.host, Host::Domain("example.com".to_string()));
        assert_eq!(u.path, vec!["Path".to_string()]);
        assert_eq!(u.query.as_deref(), Some("Q=1"));
        assert_eq!(u.fragment.as_deref(), Some("Frag"));
        assert_eq!(u.serialize(), "https://example.com/Path?Q=1#Frag");
    }

    #[test]
    fn default_port_elided() {
        assert_eq!(ser("https://example.com:443/"), "https://example.com/");
        assert_eq!(ser("http://example.com:80/a"), "http://example.com/a");
        assert_eq!(ser("http://example.com:8080/a"), "http://example.com:8080/a");
    }

    #[test]
    fn dot_segments() {
        assert_eq!(ser("https://ex.com/a/b/../c/./d"), "https://ex.com/a/c/d");
        assert_eq!(ser("https://ex.com/a/."), "https://ex.com/a/");
        assert_eq!(ser("https://ex.com/.."), "https://ex.com/");
        assert_eq!(ser("https://ex.com/a/%2e%2e/b"), "https://ex.com/b");
    }

    #[test]
    fn ipv4_forms() {
        assert_eq!(ser("http://127.1/"), "http://127.0.0.1/");
        assert_eq!(ser("http://0x7f.1/"), "http://127.0.0.1/");
        assert_eq!(ser("http://0300.0250.0001.0001/"), "http://192.168.1.1/");
        assert_eq!(ser("http://192.168.1.1./"), "http://192.168.1.1/");
    }

    #[test]
    fn ipv6_forms() {
        assert_eq!(ser("http://[::1]/"), "http://[::1]/");
        assert_eq!(ser("http://[2001:db8::1]/"), "http://[2001:db8::1]/");
        assert_eq!(ser("http://[::]/"), "http://[::]/");
        assert_eq!(
            ser("http://[1:2:3:4:5:6:7:8]/"),
            "http://[1:2:3:4:5:6:7:8]/"
        );
        assert_eq!(
            ser("http://[::ffff:192.168.0.1]/"),
            "http://[::ffff:c0a8:1]/"
        );
    }

    #[test]
    fn userinfo() {
        let u = Url::parse("https://user:pass@example.com/").unwrap();
        assert_eq!(u.username, "user");
        assert_eq!(u.password.as_deref(), Some("pass"));
        assert_eq!(u.serialize(), "https://user:pass@example.com/");
    }

    #[test]
    fn relative_resolution() {
        let base = Url::parse("https://ex.com/a/b/c?q=1#f").unwrap();
        let r = |s: &str| Url::parse_with_base(s, Some(&base)).unwrap().serialize();
        assert_eq!(r("d"), "https://ex.com/a/b/d");
        assert_eq!(r("/x"), "https://ex.com/x");
        assert_eq!(r("?y=2"), "https://ex.com/a/b/c?y=2");
        assert_eq!(r("#g"), "https://ex.com/a/b/c?q=1#g");
        assert_eq!(r("//cdn.ex.com/lib.js"), "https://cdn.ex.com/lib.js");
        assert_eq!(r("../up"), "https://ex.com/a/up");
        assert_eq!(r(""), "https://ex.com/a/b/c?q=1");
    }

    #[test]
    fn opaque_scheme() {
        let u = Url::parse("mailto:user@example.com").unwrap();
        assert!(u.cannot_be_a_base);
        assert_eq!(u.serialize(), "mailto:user@example.com");
    }

    #[test]
    fn preprocessing_and_backslash() {
        assert_eq!(ser("  https://ex.com/a\tb\n"), "https://ex.com/ab");
        assert_eq!(ser("https:\\\\ex.com\\a\\b"), "https://ex.com/a/b");
    }

    #[test]
    fn errors() {
        assert_eq!(Url::parse(""), Err(ParseError::EmptyInput));
        assert_eq!(Url::parse("://noscheme"), Err(ParseError::NoScheme));
        assert_eq!(Url::parse("example.com/path"), Err(ParseError::NoScheme));
        assert_eq!(Url::parse("http://"), Err(ParseError::MissingHost));
        assert_eq!(
            Url::parse("https://ex.com:99999/"),
            Err(ParseError::InvalidPort)
        );
        assert_eq!(
            Url::parse("https://ex.com:abc/"),
            Err(ParseError::InvalidPort)
        );
        assert_eq!(Url::parse("http://[::1"), Err(ParseError::InvalidIpv6));
        assert_eq!(Url::parse("http://256.256.256.256/"), Err(ParseError::InvalidIpv4));

    #[test]
    fn idna_domain_to_ascii() {
        assert_eq!(ser("https://bücher.example/"), "https://xn--bcher-kva.example/");
        assert_eq!(ser("https://münchen.example/"), "https://xn--mnchen-3ya.example/");
        assert_eq!(ser("https://日本語.example/"), "https://xn--wgv71a119e.example/");
        assert_eq!(ser("https://BÜCHER.example/"), "https://xn--bcher-kva.example/");
        // Already-encoded valid A-labels pass through unchanged.
        assert_eq!(
            ser("https://xn--bcher-kva.example/"),
            "https://xn--bcher-kva.example/"
        );
        // Bogus A-labels are rejected.
        assert_eq!(Url::parse("https://xn--.example/"), Err(ParseError::InvalidHost));
        assert_eq!(
            Url::parse("https://xn--bcher-kva_.example/"),
            Err(ParseError::InvalidHost)
        );
    }

    #[test]
    fn percent_encoding_on_serialize() {
        assert_eq!(ser("https://ex.com/a b"), "https://ex.com/a%20b");
        assert_eq!(ser("https://ex.com/ü"), "https://ex.com/%C3%BC");
        assert_eq!(ser("https://ex.com/?a=b c"), "https://ex.com/?a=b%20c");
        assert_eq!(ser("https://ex.com/#a b"), "https://ex.com/#a%20b");
        assert_eq!(
            ser("https://user name@example.com/"),
            "https://user%20name@example.com/"
        );
        // Existing escapes are preserved, not double-encoded.
        assert_eq!(ser("https://ex.com/a%20b"), "https://ex.com/a%20b");
        // Opaque hosts percent-encode non-ASCII.
        assert_eq!(ser("custom://exämple.com/"), "custom://ex%C3%A4mple.com/");
    }


    #[test]
    fn file_scheme_drive_letters() {
        assert_eq!(ser("file:///C:/Users/test.txt"), "file:///C:/Users/test.txt");
        assert_eq!(ser("file:///c|/x"), "file:///c:/x");
        assert_eq!(ser("file:C:/x"), "file:///C:/x");
        assert_eq!(ser("file:/C:/x"), "file:///C:/x");
        assert_eq!(ser("file://localhost/C:/x"), "file:///C:/x");
        assert_eq!(ser("file://server/share/f.txt"), "file://server/share/f.txt");
        assert_eq!(ser("file:///C:/a/../b"), "file:///C:/b");
        // ".." may never pop above the drive letter.
        assert_eq!(ser("file:///C:/../b"), "file:///C:/b");
        assert_eq!(ser("file:///C:"), "file:///C:/");
        assert_eq!(ser("file:///etc/hosts"), "file:///etc/hosts");
    }

    #[test]
    fn file_scheme_relative_resolution() {
        let base = Url::parse("file:///C:/a/b.txt").unwrap();
        assert_eq!(
            Url::parse_with_base("D:/x/y", Some(&base)).unwrap().serialize(),
            "file:///D:/x/y"
        );
        assert_eq!(
            Url::parse_with_base("/D:/x", Some(&base)).unwrap().serialize(),
            "file:///D:/x"
        );
        assert_eq!(
            Url::parse_with_base("sub/f.txt", Some(&base)).unwrap().serialize(),
            "file:///C:/a/sub/f.txt"
        );
        assert_eq!(
            Url::parse_with_base("../up.txt", Some(&base)).unwrap().serialize(),
            "file:///C:/up.txt"
        );
    }

    }
}
