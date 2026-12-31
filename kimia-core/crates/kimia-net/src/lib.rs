//! KIMIA HTTP client with the browser's security policy built in.
//!
//! Written from scratch against RFC 9110 (HTTP semantics) using only
//! the Rust standard library. Every request — the initial one and
//! every redirect hop — is checked against the `kimia-security`
//! site-trust policy before anything touches the network:
//!
//!  - only `http`/`https` URLs are fetched;
//!  - a `Deny` decision fails the fetch immediately;
//!  - an `Ask` decision fails with [`NetError::AskRequired`], so the
//!    embedding shell can prompt the user and, after approval, retry
//!    with the host added to the policy's allow list — unknown sites
//!    never load silently (the anti-scam/anti-popup stance of the
//!    browser);
//!  - redirect hops are evaluated as gesture-less navigations, so an
//!    anonymous cross-domain redirect asks, per policy;
//!  - an `https` → `http` redirect is always refused
//!    ([`NetError::DowngradeBlocked`]): no silent TLS downgrades, ever.
//!
//! The byte-level exchange is abstracted behind [`Transport`]:
//! [`TcpTransport`] provides plain HTTP over `std` TCP and, when
//! trust anchors are configured via
//! [`TcpTransport::with_tls_roots`], HTTPS over the from-scratch
//! TLS 1.3 client in the [`tls`] module (zero external
//! dependencies, certificate chains verified before any byte of
//! request data is sent). With no anchors configured, `https`
//! requests fail loudly with [`NetError::TlsUnavailable`] instead
//! of falling back to cleartext.
//!
//! Deliberate gaps (see kimia-core/README.md): HTTP/2, connection
//! reuse/keep-alive (`Connection: close` is always sent), and
//! Brotli content coding. Cookies are handled by a built-in jar
//! (RFC 6265 subset, see the `cookies` module). `gzip` and `deflate`
//! response bodies are decompressed by the from-scratch decoder in
//! the `inflate` module.

use std::cell::RefCell;
use std::fmt;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use kimia_security::{Decision, Reason, SiteTrustPolicy};
use kimia_url::{default_port, Host, ParseError, Url};

mod certs;
mod cookies;
mod crypto;
mod inflate;
pub mod tls;

pub use cookies::{Cookie, CookieJar};
pub use tls::{TlsConfig, TlsStream};

/// User-Agent advertised by this client. Deliberately minimal: it
/// claims no other engine's identity.
pub const USER_AGENT: &str = "KIMIA/0.1";

/// Errors a fetch can fail with.
#[derive(Debug)]
pub enum NetError {
    /// The URL (or a redirect target) could not be parsed.
    Url(ParseError),
    /// Scheme is not `http`/`https`.
    UnsupportedScheme(String),
    /// The URL has no usable host.
    MissingHost,
    /// The site-trust policy wants the user to be asked first. The
    /// shell should show the host and reason, and on approval add the
    /// host via `SiteTrustPolicy::approve` and retry the fetch.
    AskRequired { host: String, reason: Reason },
    /// The site-trust policy denied the request outright.
    DeniedByPolicy { host: String, reason: Reason },
    /// An `https` origin tried to redirect to cleartext `http`.
    DowngradeBlocked { from: String, to: String },
    /// Redirect chain exceeded the configured limit.
    TooManyRedirects,
    /// Response body exceeded the configured size limit.
    BodyTooLarge { limit: usize },
    /// The transport cannot do TLS yet (fails loud, never downgrades).
    TlsUnavailable,
    /// Transport-level failure (DNS, connect, read, write, timeout).
    Transport(String),
    /// The server used a content coding we do not implement
    /// (identity, gzip and deflate are supported).
    UnsupportedContentEncoding(String),
    /// The peer's response was not well-formed HTTP.
    MalformedResponse(String),
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NetError::Url(e) => write!(f, "invalid URL: {e:?}"),
            NetError::UnsupportedScheme(s) => write!(f, "unsupported scheme: {s}"),
            NetError::MissingHost => write!(f, "URL has no host"),
            NetError::AskRequired { host, reason } => {
                write!(f, "user approval required for {host} ({reason:?})")
            }
            NetError::DeniedByPolicy { host, reason } => {
                write!(f, "request to {host} denied by policy ({reason:?})")
            }
            NetError::DowngradeBlocked { from, to } => {
                write!(f, "refused TLS downgrade from {from} to {to}")
            }
            NetError::TooManyRedirects => write!(f, "too many redirects"),
            NetError::BodyTooLarge { limit } => {
                write!(f, "response body exceeds {limit} bytes")
            }
            NetError::TlsUnavailable => write!(f, "TLS unavailable (no trust anchors configured)"),
            NetError::Transport(m) => write!(f, "transport error: {m}"),
            NetError::UnsupportedContentEncoding(c) => {
                write!(f, "unsupported content encoding: {c}")
            }
            NetError::MalformedResponse(m) => write!(f, "malformed HTTP response: {m}"),
        }
    }
}

impl std::error::Error for NetError {}

impl From<ParseError> for NetError {
    fn from(e: ParseError) -> Self {
        NetError::Url(e)
    }
}

/// A single HTTP request to perform.
#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    pub url: Url,
    /// Extra headers. `Host` and `Content-Length` here are ignored —
    /// both are managed by the client.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn new(method: &str, url: Url) -> Self {
        Request {
            method: method.to_ascii_uppercase(),
            url,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    pub fn get(url: Url) -> Self {
        Request::new("GET", url)
    }

    pub fn with_body(mut self, body: Vec<u8>) -> Self {
        self.body = body;
        self
    }

    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }
}

/// The result of a completed fetch.
#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    /// Header names are lowercased; order is preserved.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// URL of the final hop, after redirects.
    pub final_url: Url,
    /// How many redirects were followed to get here.
    pub redirects: usize,
}

impl Response {
    /// First value of a header (case-insensitive), if present.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// Fetch policy: the site-trust engine plus client-side limits.
#[derive(Debug, Clone)]
pub struct Policy {
    /// Site-trust rules, consulted before every hop.
    pub site: SiteTrustPolicy,
    /// When false (default), cleartext HTTP that the site policy
    /// would merely *ask* about still asks; when true, such requests
    /// proceed without prompting. Loopback and explicitly approved
    /// hosts are unaffected either way, and TLS downgrades on
    /// redirects are always blocked regardless of this flag.
    pub allow_http: bool,
    /// Maximum number of redirects followed per fetch.
    pub max_redirects: usize,
    /// Maximum accepted response body size in bytes.
    pub max_body_bytes: usize,
    /// Whether the built-in cookie jar stores and sends cookies.
    pub cookies: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Policy {
            site: SiteTrustPolicy::new(),
            allow_http: false,
            max_redirects: 10,
            max_body_bytes: 10 * 1024 * 1024,
            cookies: true,
        }
    }
}

impl Policy {
    pub fn new() -> Self {
        Policy::default()
    }

    pub fn with_site_policy(mut self, site: SiteTrustPolicy) -> Self {
        self.site = site;
        self
    }

    pub fn with_allow_http(mut self, allow: bool) -> Self {
        self.allow_http = allow;
        self
    }

    pub fn with_max_redirects(mut self, max: usize) -> Self {
        self.max_redirects = max;
        self
    }

    pub fn with_cookies(mut self, enabled: bool) -> Self {
        self.cookies = enabled;
        self
    }

    pub fn with_max_body_bytes(mut self, max: usize) -> Self {
        self.max_body_bytes = max;
        self
    }
}

/// Byte-level request/response exchange. Implementations perform one
/// round-trip on a fresh connection (this client always sends
/// `Connection: close`).
pub trait Transport {
    /// Sends `request` to `host`:`port` and returns the raw response
    /// bytes. `host` is the serialized host (IPv6 literals keep their
    /// brackets); `use_tls` asks for a TLS connection.
    fn exchange(
        &self,
        host: &str,
        port: u16,
        use_tls: bool,
        request: &[u8],
    ) -> Result<Vec<u8>, NetError>;
}

/// Plain-HTTP transport over `std` TCP, with the built-in TLS 1.3
/// client for HTTPS when trust anchors are supplied. Without
/// anchors, TLS requests fail with [`NetError::TlsUnavailable`] —
/// loudly, never by silently falling back to cleartext.
pub struct TcpTransport {
    pub timeout: Duration,
    /// DER-encoded trust anchors for TLS certificate validation.
    /// Empty (default) disables HTTPS entirely.
    pub tls_roots: Vec<Vec<u8>>,
}

impl Default for TcpTransport {
    fn default() -> Self {
        TcpTransport {
            timeout: Duration::from_secs(30),
            tls_roots: Vec::new(),
        }
    }
}

impl TcpTransport {
    /// Enables HTTPS using the given DER trust anchors.
    pub fn with_tls_roots(mut self, roots: Vec<Vec<u8>>) -> Self {
        self.tls_roots = roots;
        self
    }
}

impl Transport for TcpTransport {
    fn exchange(
        &self,
        host: &str,
        port: u16,
        use_tls: bool,
        request: &[u8],
    ) -> Result<Vec<u8>, NetError> {
        let host = host.trim_start_matches('[').trim_end_matches(']');
        if use_tls && self.tls_roots.is_empty() {
            return Err(NetError::TlsUnavailable);
        }
        let stream = TcpStream::connect((host, port))
            .map_err(|e| NetError::Transport(e.to_string()))?;
        stream
            .set_read_timeout(Some(self.timeout))
            .map_err(|e| NetError::Transport(e.to_string()))?;
        stream
            .set_write_timeout(Some(self.timeout))
            .map_err(|e| NetError::Transport(e.to_string()))?;
        if use_tls {
            let config = TlsConfig {
                roots: self.tls_roots.clone(),
                server_name: host.to_string(),
                now_unix: tls::now_unix(),
            };
            let mut tls_stream = TlsStream::connect(stream, &config)
                .map_err(|e| NetError::Transport(e.to_string()))?;
            tls_stream
                .write_all(request)
                .map_err(|e| NetError::Transport(e.to_string()))?;
            let mut buf = Vec::new();
            tls_stream
                .read_to_end(&mut buf)
                .map_err(|e| NetError::Transport(e.to_string()))?;
            Ok(buf)
        } else {
            let mut stream = stream;
            stream
                .write_all(request)
                .map_err(|e| NetError::Transport(e.to_string()))?;
            let mut buf = Vec::new();
            stream
                .read_to_end(&mut buf)
                .map_err(|e| NetError::Transport(e.to_string()))?;
            Ok(buf)
        }
    }
}

/// HTTP client bound to a transport and a policy.
pub struct Client<T: Transport> {
    transport: T,
    policy: Policy,
    jar: RefCell<CookieJar>,
}

impl<T: Transport> Client<T> {
    pub fn new(transport: T, policy: Policy) -> Self {
        Client {
            transport,
            policy,
            jar: RefCell::new(CookieJar::new()),
        }
    }

    /// The cookie jar (inspect or seed cookies made by the client).
    pub fn cookie_jar(&self) -> std::cell::Ref<'_, CookieJar> {
        self.jar.borrow()
    }

    pub fn cookie_jar_mut(&self) -> std::cell::RefMut<'_, CookieJar> {
        self.jar.borrow_mut()
    }

    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    pub fn policy_mut(&mut self) -> &mut Policy {
        &mut self.policy
    }

    /// Performs the request, following redirects under policy checks.
    pub fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let mut url = request.url.clone();
        let mut method = request.method.clone();
        let mut body = request.body.clone();
        let mut previous: Option<Url> = None;
        let mut redirects = 0usize;

        loop {
            if !matches!(url.scheme.as_str(), "http" | "https") {
                return Err(NetError::UnsupportedScheme(url.scheme.clone()));
            }
            if matches!(url.host, Host::Empty | Host::Opaque(_)) {
                return Err(NetError::MissingHost);
            }

            // Site-trust gate: the initial hop carries the user's
            // gesture; redirect hops do not, so anonymous cross-domain
            // redirects ask, per policy.
            let decision = self
                .policy
                .site
                .evaluate_navigation(previous.as_ref(), &url, previous.is_none(), false);
            match decision {
                Decision::Allow => {}
                Decision::Ask(Reason::InsecureTransport) if self.policy.allow_http => {}
                Decision::Ask(reason) => {
                    return Err(NetError::AskRequired {
                        host: url.host.serialize(),
                        reason,
                    });
                }
                Decision::Deny(reason) => {
                    return Err(NetError::DeniedByPolicy {
                        host: url.host.serialize(),
                        reason,
                    });
                }
            }

            // No silent TLS downgrades, even to an approved host.
            if let Some(prev) = &previous {
                if prev.scheme == "https" && url.scheme == "http" {
                    return Err(NetError::DowngradeBlocked {
                        from: prev.serialize(),
                        to: url.serialize(),
                    });
                }
            }

            let use_tls = url.scheme == "https";
            let port = url
                .port
                .or_else(|| default_port(&url.scheme))
                .ok_or_else(|| NetError::Transport("no port for scheme".to_string()))?;
            let jar_header = if self.policy.cookies {
                self.jar.borrow_mut().header_for(&url)
            } else {
                None
            };
            let wire = build_request(
                &method,
                &url,
                &request.headers,
                &body,
                jar_header.as_deref(),
            );
            let raw = self
                .transport
                .exchange(&url.host.serialize(), port, use_tls, &wire)?;
            let (status, headers, resp_body) = parse_response(&raw)?;
            if self.policy.cookies {
                let set_cookies: Vec<&str> = headers
                    .iter()
                    .filter(|(n, _)| n == "set-cookie")
                    .map(|(_, v)| v.as_str())
                    .collect();
                if !set_cookies.is_empty() {
                    self.jar.borrow_mut().store_from(&url, &set_cookies);
                }
            }

            if is_redirect(status) {
                let location = headers
                    .iter()
                    .find(|(n, _)| n == "location")
                    .map(|(_, v)| v.clone());
                if let Some(location) = location {
                    if redirects >= self.policy.max_redirects {
                        return Err(NetError::TooManyRedirects);
                    }
                    let next = Url::parse_with_base(&location, Some(&url))?;
                    // Method rewriting: 303 always drops to GET
                    // (except HEAD); 301/302 turn POST into GET;
                    // 307/308 preserve method and body.
                    let rewrite = match status {
                        303 => method != "HEAD",
                        301 | 302 => method == "POST",
                        _ => false,
                    };
                    if rewrite {
                        method = "GET".to_string();
                        body.clear();
                    }
                    previous = Some(url);
                    url = next;
                    redirects += 1;
                    continue;
                }
            }

            if resp_body.len() > self.policy.max_body_bytes {
                return Err(NetError::BodyTooLarge {
                    limit: self.policy.max_body_bytes,
                });
            }
            return Ok(Response {
                status,
                headers,
                body: resp_body,
                final_url: url,
                redirects,
            });
        }
    }
}

fn is_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

fn authority(url: &Url) -> String {
    let mut s = url.host.serialize();
    if let Some(port) = url.port {
        s.push(':');
        s.push_str(&port.to_string());
    }
    s
}

/// Origin-form request target (`/path?query`), fragment excluded.
fn request_target(url: &Url) -> String {
    let mut clean = url.clone();
    clean.fragment = None;
    let serialized = clean.serialize();
    match serialized.find("://") {
        Some(pos) => match serialized[pos + 3..].find('/') {
            Some(off) => serialized[pos + 3 + off..].to_string(),
            None => "/".to_string(),
        },
        None => "/".to_string(),
    }
}

fn build_request(
    method: &str,
    url: &Url,
    headers: &[(String, String)],
    body: &[u8],
    cookie_header: Option<&str>,
) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(format!("{method} {} HTTP/1.1\r\n", request_target(url)).as_bytes());
    out.extend_from_slice(format!("Host: {}\r\n", authority(url)).as_bytes());
    out.extend_from_slice(format!("User-Agent: {USER_AGENT}\r\n").as_bytes());
    out.extend_from_slice(b"Accept: */*\r\n");
    out.extend_from_slice(b"Accept-Encoding: gzip, deflate\r\n");
    // Jar cookies are sent unless the caller set their own Cookie
    // header, which always wins.
    let user_cookie = headers
        .iter()
        .any(|(n, _)| n.eq_ignore_ascii_case("cookie"));
    if !user_cookie {
        if let Some(value) = cookie_header {
            out.extend_from_slice(format!("Cookie: {value}\r\n").as_bytes());
        }
    }
    out.extend_from_slice(b"Connection: close\r\n");
    let has_body_method = matches!(method, "POST" | "PUT" | "PATCH");
    if !body.is_empty() || has_body_method {
        out.extend_from_slice(format!("Content-Length: {}\r\n", body.len()).as_bytes());
    }
    for (name, value) in headers {
        if name.eq_ignore_ascii_case("host") || name.eq_ignore_ascii_case("content-length") {
            continue;
        }
        out.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
    }
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(body);
    out
}

/// Parses a raw HTTP response into status, headers (names lowercased)
/// and the decoded body (chunked transfer coding and Content-Length
/// are applied).
pub fn parse_response(raw: &[u8]) -> Result<(u16, Vec<(String, String)>, Vec<u8>), NetError> {
    let (head_end, body_start) = find_double_crlf(raw)
        .ok_or_else(|| NetError::MalformedResponse("no header terminator".to_string()))?;
    let head = String::from_utf8_lossy(&raw[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let mut parts = status_line.split_whitespace();
    let _version = parts.next();
    let status: u16 = parts
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| NetError::MalformedResponse("bad status line".to_string()))?;

    let mut headers: Vec<(String, String)> = Vec::new();
    for line in lines {
        if line.starts_with(' ') || line.starts_with('\t') {
            // Obsolete line folding: append to the previous value.
            if let Some(last) = headers.last_mut() {
                last.1.push(' ');
                last.1.push_str(line.trim());
            }
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((
                name.trim().to_ascii_lowercase(),
                value.trim().to_string(),
            ));
        }
        // Header lines without a colon are tolerated and skipped.
    }

    let mut body = raw[body_start..].to_vec();
    let is_chunked = headers.iter().any(|(n, v)| {
        n == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked")
    });
    if is_chunked {
        body = decode_chunked(&body)?;
    } else if let Some(len) = headers
        .iter()
        .find(|(n, _)| n == "content-length")
        .and_then(|(_, v)| v.parse::<usize>().ok())
    {
        body.truncate(len);
    }
    if let Some(enc) = headers
        .iter()
        .find(|(n, _)| n == "content-encoding")
        .map(|(_, v)| v.clone())
    {
        let tokens: Vec<String> = enc
            .split(',')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        // Codings are listed in the order they were applied, so
        // decode in reverse.
        for token in tokens.iter().rev() {
            body = match token.as_str() {
                "gzip" | "x-gzip" => inflate::gzip_decode(&body, inflate::MAX_DECODED_BYTES)?,
                "deflate" => inflate::zlib_decode(&body, inflate::MAX_DECODED_BYTES)?,
                "identity" => body,
                other => {
                    return Err(NetError::UnsupportedContentEncoding(other.to_string()));
                }
            };
        }
    }
    Ok((status, headers, body))
}

fn find_double_crlf(raw: &[u8]) -> Option<(usize, usize)> {
    raw.windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| (i, i + 4))
}

fn decode_chunked(data: &[u8]) -> Result<Vec<u8>, NetError> {
    let malformed = |m: &str| NetError::MalformedResponse(m.to_string());
    let mut out = Vec::new();
    let mut pos = 0usize;
    loop {
        // Find end of the size line.
        let line_end = data[pos..]
            .windows(2)
            .position(|w| w == b"\r\n")
            .map(|i| pos + i)
            .ok_or_else(|| malformed("unterminated chunk size"))?;
        let line = String::from_utf8_lossy(&data[pos..line_end]).into_owned();
        let size_str = line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_str, 16)
            .map_err(|_| malformed("invalid chunk size"))?;
        pos = line_end + 2;
        if size == 0 {
            break; // trailers ignored
        }
        if pos + size > data.len() {
            return Err(malformed("chunk overruns body"));
        }
        out.extend_from_slice(&data[pos..pos + size]);
        pos += size;
        // Skip the CRLF after the chunk data.
        if data.get(pos..pos + 2) == Some(b"\r\n") {
            pos += 2;
        } else if data.get(pos) == Some(&b'\n') {
            pos += 1;
        } else {
            return Err(malformed("missing chunk CRLF"));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;

    struct FakeTransport {
        responses: RefCell<VecDeque<Result<Vec<u8>, NetError>>>,
        requests: RefCell<Vec<(String, u16, bool, Vec<u8>)>>,
    }

    impl FakeTransport {
        fn new(responses: Vec<Vec<u8>>) -> Self {
            FakeTransport {
                responses: RefCell::new(
                    responses
                        .into_iter()
                        .map(Ok)
                        .collect::<VecDeque<_>>(),
                ),
                requests: RefCell::new(Vec::new()),
            }
        }

        fn request_lines(&self) -> Vec<String> {
            self.requests
                .borrow()
                .iter()
                .map(|(_, _, _, bytes)| {
                    String::from_utf8_lossy(bytes)
                        .lines()
                        .next()
                        .unwrap_or("")
                        .to_string()
                })
                .collect()
        }

        fn requests(&self) -> Vec<(String, u16, bool, Vec<u8>)> {
            self.requests.borrow().clone()
        }
    }

    impl Transport for FakeTransport {
        fn exchange(
            &self,
            host: &str,
            port: u16,
            use_tls: bool,
            request: &[u8],
        ) -> Result<Vec<u8>, NetError> {
            self.requests
                .borrow_mut()
                .push((host.to_string(), port, use_tls, request.to_vec()));
            self.responses
                .borrow_mut()
                .pop_front()
                .unwrap_or_else(|| Err(NetError::Transport("no scripted response".into())))
        }
    }

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    fn raw(status_line: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
        let mut out = format!("HTTP/1.1 {status_line}\r\n").into_bytes();
        for (n, v) in headers {
            out.extend_from_slice(format!("{n}: {v}\r\n").as_bytes());
        }
        out.extend_from_slice(b"\r\n");
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn simple_get_to_trusted_site() {
        let transport = FakeTransport::new(vec![raw(
            "200 OK",
            &[("Content-Type", "text/plain"), ("Content-Length", "5")],
            b"helloEXTRA",
        )]);
        let client = Client::new(transport, Policy::new());
        let resp = client
            .fetch(&Request::get(url("https://www.wikipedia.org/wiki/KIMIA")))
            .unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, b"hello"); // Content-Length applied
        assert_eq!(resp.header("content-type"), Some("text/plain"));
        assert_eq!(resp.redirects, 0);
        let reqs = client.transport.requests();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].0, "www.wikipedia.org");
        assert_eq!(reqs[0].1, 443);
        assert!(reqs[0].2, "https must request TLS");
        let wire = String::from_utf8_lossy(&reqs[0].3).into_owned();
        assert!(wire.starts_with("GET /wiki/KIMIA HTTP/1.1\r\n"), "{wire}");
        assert!(wire.contains("Host: www.wikipedia.org\r\n"), "{wire}");
        assert!(wire.contains(&format!("User-Agent: {USER_AGENT}\r\n")), "{wire}");
    }

    #[test]
    fn unknown_site_asks_and_never_loads() {
        let transport = FakeTransport::new(vec![raw("200 OK", &[], b"ok")]);
        let client = Client::new(transport, Policy::new());
        match client.fetch(&Request::get(url("https://example.com/"))) {
            Err(NetError::AskRequired { host, reason }) => {
                assert_eq!(host, "example.com");
                assert_eq!(reason, Reason::UnknownSite);
            }
            other => panic!("expected AskRequired, got {other:?}"),
        }
        assert!(client.transport.requests().is_empty());
    }

    #[test]
    fn user_blocked_site_is_denied() {
        let mut site = SiteTrustPolicy::new();
        site.block("example.com");
        let transport = FakeTransport::new(vec![raw("200 OK", &[], b"ok")]);
        let client = Client::new(transport, Policy::new().with_site_policy(site));
        match client.fetch(&Request::get(url("https://example.com/"))) {
            Err(NetError::DeniedByPolicy { reason, .. }) => {
                assert_eq!(reason, Reason::UserBlocked);
            }
            other => panic!("expected DeniedByPolicy, got {other:?}"),
        }
    }

    #[test]
    fn approved_site_loads_after_prompt() {
        let mut site = SiteTrustPolicy::new();
        site.approve("example.com");
        let transport = FakeTransport::new(vec![raw("200 OK", &[], b"ok")]);
        let client = Client::new(transport, Policy::new().with_site_policy(site));
        let resp = client.fetch(&Request::get(url("https://example.com/"))).unwrap();
        assert_eq!(resp.body, b"ok");
    }

    #[test]
    fn cleartext_http_asks_unless_allowed() {
        // Trusted domain over plain HTTP asks (InsecureTransport).
        let transport = FakeTransport::new(vec![raw("200 OK", &[], b"ok")]);
        let client = Client::new(transport, Policy::new());
        match client.fetch(&Request::get(url("http://www.wikipedia.org/"))) {
            Err(NetError::AskRequired { reason, .. }) => {
                assert_eq!(reason, Reason::InsecureTransport);
            }
            other => panic!("expected AskRequired, got {other:?}"),
        }
        // With allow_http the same request proceeds (over cleartext).
        let transport = FakeTransport::new(vec![raw("200 OK", &[], b"ok")]);
        let client = Client::new(transport, Policy::new().with_allow_http(true));
        let resp = client
            .fetch(&Request::get(url("http://www.wikipedia.org/")))
            .unwrap();
        assert_eq!(resp.body, b"ok");
        assert!(!client.transport.requests()[0].2, "http must not use TLS");
    }

    #[test]
    fn relative_redirect_followed_within_site() {
        let transport = FakeTransport::new(vec![
            raw("302 Found", &[("Location", "/wiki/Other")], b""),
            raw("200 OK", &[("Content-Length", "2")], b"ok"),
        ]);
        let client = Client::new(transport, Policy::new());
        let resp = client
            .fetch(&Request::get(url("https://www.wikipedia.org/wiki/KIMIA")))
            .unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.redirects, 1);
        assert_eq!(
            resp.final_url.serialize(),
            "https://www.wikipedia.org/wiki/Other"
        );
        assert_eq!(
            client.transport.request_lines(),
            vec![
                "GET /wiki/KIMIA HTTP/1.1".to_string(),
                "GET /wiki/Other HTTP/1.1".to_string()
            ]
        );
    }

    #[test]
    fn cross_domain_redirect_asks() {
        // wikipedia.org (trusted) redirects to unknown example.com:
        // gesture-less cross-domain hop must ask before loading.
        let transport = FakeTransport::new(vec![raw(
            "302 Found",
            &[("Location", "https://example.com/landing")],
            b"",
        )]);
        let client = Client::new(transport, Policy::new());
        match client.fetch(&Request::get(url("https://www.wikipedia.org/"))) {
            Err(NetError::AskRequired { host, .. }) => assert_eq!(host, "example.com"),
            other => panic!("expected AskRequired, got {other:?}"),
        }
        assert_eq!(client.transport.requests().len(), 1);
    }

    #[test]
    fn https_to_http_redirect_is_blocked() {
        let transport = FakeTransport::new(vec![raw(
            "302 Found",
            &[("Location", "http://www.wikipedia.org/insecure")],
            b"",
        )]);
        // Even with allow_http on, the downgrade itself is refused.
        let client = Client::new(transport, Policy::new().with_allow_http(true));
        match client.fetch(&Request::get(url("https://www.wikipedia.org/"))) {
            Err(NetError::DowngradeBlocked { .. }) => {}
            other => panic!("expected DowngradeBlocked, got {other:?}"),
        }
        assert_eq!(client.transport.requests().len(), 1);
    }

    #[test]
    fn redirect_limit_enforced() {
        let mut responses = Vec::new();
        for _ in 0..4 {
            responses.push(raw("302 Found", &[("Location", "/loop")], b""));
        }
        let transport = FakeTransport::new(responses);
        let client = Client::new(
            transport,
            Policy::new().with_max_redirects(2),
        );
        match client.fetch(&Request::get(url("https://www.wikipedia.org/"))) {
            Err(NetError::TooManyRedirects) => {}
            other => panic!("expected TooManyRedirects, got {other:?}"),
        }
    }

    #[test]
    fn post_303_rewrites_to_get() {
        let transport = FakeTransport::new(vec![
            raw("303 See Other", &[("Location", "/done")], b""),
            raw("200 OK", &[], b"ok"),
        ]);
        let client = Client::new(transport, Policy::new());
        let req = Request::new("POST", url("https://www.wikipedia.org/submit"))
            .with_body(b"field=value".to_vec());
        client.fetch(&req).unwrap();
        assert_eq!(
            client.transport.request_lines(),
            vec![
                "POST /submit HTTP/1.1".to_string(),
                "GET /done HTTP/1.1".to_string()
            ]
        );
        let second = client.transport.requests()[1].3.clone();
        assert!(!String::from_utf8_lossy(&second).contains("Content-Length"));
    }

    #[test]
    fn post_307_preserves_method_and_body() {
        let transport = FakeTransport::new(vec![
            raw("307 Temporary Redirect", &[("Location", "/again")], b""),
            raw("200 OK", &[], b"ok"),
        ]);
        let client = Client::new(transport, Policy::new());
        let req = Request::new("POST", url("https://www.wikipedia.org/submit"))
            .with_body(b"field=value".to_vec());
        client.fetch(&req).unwrap();
        let second = client.transport.requests()[1].3.clone();
        let wire = String::from_utf8_lossy(&second).into_owned();
        assert!(wire.starts_with("POST /again HTTP/1.1"), "{wire}");
        assert!(wire.ends_with("field=value"), "{wire}");
    }

    #[test]
    fn chunked_body_decoded() {
        let mut resp = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
        resp.extend_from_slice(b"5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n");
        let transport = FakeTransport::new(vec![resp]);
        let client = Client::new(transport, Policy::new());
        let resp = client
            .fetch(&Request::get(url("https://www.wikipedia.org/")))
            .unwrap();
        assert_eq!(resp.body, b"hello world");
    }

    #[test]
    fn malformed_response_is_an_error() {
        let transport = FakeTransport::new(vec![b"this is not HTTP".to_vec()]);
        let client = Client::new(transport, Policy::new());
        match client.fetch(&Request::get(url("https://www.wikipedia.org/"))) {
            Err(NetError::MalformedResponse(_)) => {}
            other => panic!("expected MalformedResponse, got {other:?}"),
        }
        let transport = FakeTransport::new(vec![raw("OK", &[], b"")]);
        let client = Client::new(transport, Policy::new());
        assert!(matches!(
            client.fetch(&Request::get(url("https://www.wikipedia.org/"))),
            Err(NetError::MalformedResponse(_))
        ));
    }

    #[test]
    fn unsupported_scheme_rejected() {
        let transport = FakeTransport::new(vec![]);
        let client = Client::new(transport, Policy::new());
        match client.fetch(&Request::get(url("ftp://www.wikipedia.org/file"))) {
            Err(NetError::UnsupportedScheme(s)) => assert_eq!(s, "ftp"),
            other => panic!("expected UnsupportedScheme, got {other:?}"),
        }
    }

    #[test]
    fn body_size_limit_enforced() {
        let transport = FakeTransport::new(vec![raw("200 OK", &[], b"0123456789")]);
        let client = Client::new(transport, Policy::new().with_max_body_bytes(4));
        match client.fetch(&Request::get(url("https://www.wikipedia.org/"))) {
            Err(NetError::BodyTooLarge { limit }) => assert_eq!(limit, 4),
            other => panic!("expected BodyTooLarge, got {other:?}"),
        }
    }

    #[test]
    fn custom_headers_pass_and_host_is_managed() {
        let transport = FakeTransport::new(vec![raw("200 OK", &[], b"ok")]);
        let client = Client::new(transport, Policy::new());
        let req = Request::get(url("https://www.wikipedia.org/"))
            .with_header("X-Test", "yes")
            .with_header("Host", "spoofed.example");
        client.fetch(&req).unwrap();
        let wire =
            String::from_utf8_lossy(&client.transport.requests()[0].3).into_owned();
        assert!(wire.contains("X-Test: yes\r\n"), "{wire}");
        assert!(wire.contains("Host: www.wikipedia.org\r\n"), "{wire}");
        assert!(!wire.contains("spoofed"), "{wire}");
    }

    #[test]
    fn tcp_transport_refuses_tls_loudly() {
        let transport = TcpTransport::default();
        match transport.exchange("www.wikipedia.org", 443, true, b"GET / HTTP/1.1\r\n\r\n") {
            Err(NetError::TlsUnavailable) => {}
            other => panic!("expected TlsUnavailable, got {other:?}"),
        }

    fn t1() -> Vec<u8> {
        b"Hello, KIMIA! ".repeat(40)
    }

    fn t2() -> Vec<u8> {
        (0u8..=255).cycle().take(1024).collect()
    }

    fn t3() -> Vec<u8> {
        b"The quick brown fox jumps over the lazy dog. Pack my box with five dozen liquor jugs. "
            .repeat(12)
    }

    const T1_GZ: &[u8] = &[31,139,8,0,0,0,0,0,2,3,243,72,205,201,201,215,81,240,246,244,245,116,84,84,240,24,229,141,242,240,242,0,178,200,99,171,48,2,0,0];
    const T1_RAW: &[u8] = &[243,72,205,201,201,215,81,240,246,244,245,116,84,84,240,24,229,141,242,240,242,0];
    const T1_ZLIB: &[u8] = &[120,218,243,72,205,201,201,215,81,240,246,244,245,116,84,84,240,24,229,141,242,240,242,0,135,68,156,225];
    const T2_GZ: &[u8] = &[31,139,8,0,0,0,0,0,2,3,99,96,100,98,102,97,101,99,231,224,228,226,230,225,229,227,23,16,20,18,22,17,21,19,151,144,148,146,150,145,149,147,87,80,84,82,86,81,85,83,215,208,212,210,214,209,213,211,55,48,52,50,54,49,53,51,183,176,180,178,182,177,181,179,119,112,116,114,118,113,117,115,247,240,244,242,246,241,245,243,15,8,12,10,14,9,13,11,143,136,140,138,142,137,141,139,79,72,76,74,78,73,77,75,207,200,204,202,206,201,205,203,47,40,44,42,46,41,45,43,175,168,172,170,174,169,173,171,111,104,108,106,110,105,109,107,239,232,236,234,238,233,237,235,159,48,113,210,228,41,83,167,77,159,49,115,214,236,57,115,231,205,95,176,112,209,226,37,75,151,45,95,177,114,213,234,53,107,215,173,223,176,113,211,230,45,91,183,109,223,177,115,215,238,61,123,247,237,63,112,240,208,225,35,71,143,29,63,113,242,212,233,51,103,207,157,191,112,241,210,229,43,87,175,93,191,113,243,214,237,59,119,239,221,127,240,240,209,227,39,79,159,61,127,241,242,213,235,55,111,223,189,255,240,241,211,231,47,95,191,125,255,241,243,215,239,63,127,255,253,103,24,245,255,168,255,71,176,255,1,38,76,11,183,0,4,0,0];
    const T2_RAW: &[u8] = &[99,96,100,98,102,97,101,99,231,224,228,226,230,225,229,227,23,16,20,18,22,17,21,19,151,144,148,146,150,145,149,147,87,80,84,82,86,81,85,83,215,208,212,210,214,209,213,211,55,48,52,50,54,49,53,51,183,176,180,178,182,177,181,179,119,112,116,114,118,113,117,115,247,240,244,242,246,241,245,243,15,8,12,10,14,9,13,11,143,136,140,138,142,137,141,139,79,72,76,74,78,73,77,75,207,200,204,202,206,201,205,203,47,40,44,42,46,41,45,43,175,168,172,170,174,169,173,171,111,104,108,106,110,105,109,107,239,232,236,234,238,233,237,235,159,48,113,210,228,41,83,167,77,159,49,115,214,236,57,115,231,205,95,176,112,209,226,37,75,151,45,95,177,114,213,234,53,107,215,173,223,176,113,211,230,45,91,183,109,223,177,115,215,238,61,123,247,237,63,112,240,208,225,35,71,143,29,63,113,242,212,233,51,103,207,157,191,112,241,210,229,43,87,175,93,191,113,243,214,237,59,119,239,221,127,240,240,209,227,39,79,159,61,127,241,242,213,235,55,111,223,189,255,240,241,211,231,47,95,191,125,255,241,243,215,239,63,127,255,253,103,24,245,255,168,255,71,176,255,1];
    const T2_ZLIB: &[u8] = &[120,218,99,96,100,98,102,97,101,99,231,224,228,226,230,225,229,227,23,16,20,18,22,17,21,19,151,144,148,146,150,145,149,147,87,80,84,82,86,81,85,83,215,208,212,210,214,209,213,211,55,48,52,50,54,49,53,51,183,176,180,178,182,177,181,179,119,112,116,114,118,113,117,115,247,240,244,242,246,241,245,243,15,8,12,10,14,9,13,11,143,136,140,138,142,137,141,139,79,72,76,74,78,73,77,75,207,200,204,202,206,201,205,203,47,40,44,42,46,41,45,43,175,168,172,170,174,169,173,171,111,104,108,106,110,105,109,107,239,232,236,234,238,233,237,235,159,48,113,210,228,41,83,167,77,159,49,115,214,236,57,115,231,205,95,176,112,209,226,37,75,151,45,95,177,114,213,234,53,107,215,173,223,176,113,211,230,45,91,183,109,223,177,115,215,238,61,123,247,237,63,112,240,208,225,35,71,143,29,63,113,242,212,233,51,103,207,157,191,112,241,210,229,43,87,175,93,191,113,243,214,237,59,119,239,221,127,240,240,209,227,39,79,159,61,127,241,242,213,235,55,111,223,189,255,240,241,211,231,47,95,191,125,255,241,243,215,239,63,127,255,253,103,24,245,255,168,255,71,176,255,1,228,201,254,16];
    const T3_GZ: &[u8] = &[31,139,8,0,0,0,0,0,2,3,237,204,203,21,128,32,12,68,209,86,166,2,107,113,65,3,168,65,162,66,4,5,63,213,155,54,60,135,245,188,185,198,19,82,225,113,197,144,229,138,112,114,99,41,97,63,32,149,50,78,157,55,251,62,152,100,238,208,91,237,194,131,65,163,139,79,15,199,149,116,122,41,98,227,84,36,235,119,62,58,152,166,54,181,169,63,82,63,220,48,188,15,8,4,0,0];
    const T3_RAW: &[u8] = &[237,204,203,21,128,32,12,68,209,86,166,2,107,113,65,3,168,65,162,66,4,5,63,213,155,54,60,135,245,188,185,198,19,82,225,113,197,144,229,138,112,114,99,41,97,63,32,149,50,78,157,55,251,62,152,100,238,208,91,237,194,131,65,163,139,79,15,199,149,116,122,41,98,227,84,36,235,119,62,58,152,166,54,181,169,63,82,63];
    const T3_ZLIB: &[u8] = &[120,218,237,204,203,21,128,32,12,68,209,86,166,2,107,113,65,3,168,65,162,66,4,5,63,213,155,54,60,135,245,188,185,198,19,82,225,113,197,144,229,138,112,114,99,41,97,63,32,149,50,78,157,55,251,62,152,100,238,208,91,237,194,131,65,163,139,79,15,199,149,116,122,41,98,227,84,36,235,119,62,58,152,166,54,181,169,63,82,63,236,157,114,120];
    const T3_STORED: &[u8] = &[1,8,4,247,251,84,104,101,32,113,117,105,99,107,32,98,114,111,119,110,32,102,111,120,32,106,117,109,112,115,32,111,118,101,114,32,116,104,101,32,108,97,122,121,32,100,111,103,46,32,80,97,99,107,32,109,121,32,98,111,120,32,119,105,116,104,32,102,105,118,101,32,100,111,122,101,110,32,108,105,113,117,111,114,32,106,117,103,115,46,32,84,104,101,32,113,117,105,99,107,32,98,114,111,119,110,32,102,111,120,32,106,117,109,112,115,32,111,118,101,114,32,116,104,101,32,108,97,122,121,32,100,111,103,46,32,80,97,99,107,32,109,121,32,98,111,120,32,119,105,116,104,32,102,105,118,101,32,100,111,122,101,110,32,108,105,113,117,111,114,32,106,117,103,115,46,32,84,104,101,32,113,117,105,99,107,32,98,114,111,119,110,32,102,111,120,32,106,117,109,112,115,32,111,118,101,114,32,116,104,101,32,108,97,122,121,32,100,111,103,46,32,80,97,99,107,32,109,121,32,98,111,120,32,119,105,116,104,32,102,105,118,101,32,100,111,122,101,110,32,108,105,113,117,111,114,32,106,117,103,115,46,32,84,104,101,32,113,117,105,99,107,32,98,114,111,119,110,32,102,111,120,32,106,117,109,112,115,32,111,118,101,114,32,116,104,101,32,108,97,122,121,32,100,111,103,46,32,80,97,99,107,32,109,121,32,98,111,120,32,119,105,116,104,32,102,105,118,101,32,100,111,122,101,110,32,108,105,113,117,111,114,32,106,117,103,115,46,32,84,104,101,32,113,117,105,99,107,32,98,114,111,119,110,32,102,111,120,32,106,117,109,112,115,32,111,118,101,114,32,116,104,101,32,108,97,122,121,32,100,111,103,46,32,80,97,99,107,32,109,121,32,98,111,120,32,119,105,116,104,32,102,105,118,101,32,100,111,122,101,110,32,108,105,113,117,111,114,32,106,117,103,115,46,32,84,104,101,32,113,117,105,99,107,32,98,114,111,119,110,32,102,111,120,32,106,117,109,112,115,32,111,118,101,114,32,116,104,101,32,108,97,122,121,32,100,111,103,46,32,80,97,99,107,32,109,121,32,98,111,120,32,119,105,116,104,32,102,105,118,101,32,100,111,122,101,110,32,108,105,113,117,111,114,32,106,117,103,115,46,32,84,104,101,32,113,117,105,99,107,32,98,114,111,119,110,32,102,111,120,32,106,117,109,112,115,32,111,118,101,114,32,116,104,101,32,108,97,122,121,32,100,111,103,46,32,80,97,99,107,32,109,121,32,98,111,120,32,119,105,116,104,32,102,105,118,101,32,100,111,122,101,110,32,108,105,113,117,111,114,32,106,117,103,115,46,32,84,104,101,32,113,117,105,99,107,32,98,114,111,119,110,32,102,111,120,32,106,117,109,112,115,32,111,118,101,114,32,116,104,101,32,108,97,122,121,32,100,111,103,46,32,80,97,99,107,32,109,121,32,98,111,120,32,119,105,116,104,32,102,105,118,101,32,100,111,122,101,110,32,108,105,113,117,111,114,32,106,117,103,115,46,32,84,104,101,32,113,117,105,99,107,32,98,114,111,119,110,32,102,111,120,32,106,117,109,112,115,32,111,118,101,114,32,116,104,101,32,108,97,122,121,32,100,111,103,46,32,80,97,99,107,32,109,121,32,98,111,120,32,119,105,116,104,32,102,105,118,101,32,100,111,122,101,110,32,108,105,113,117,111,114,32,106,117,103,115,46,32,84,104,101,32,113,117,105,99,107,32,98,114,111,119,110,32,102,111,120,32,106,117,109,112,115,32,111,118,101,114,32,116,104,101,32,108,97,122,121,32,100,111,103,46,32,80,97,99,107,32,109,121,32,98,111,120,32,119,105,116,104,32,102,105,118,101,32,100,111,122,101,110,32,108,105,113,117,111,114,32,106,117,103,115,46,32,84,104,101,32,113,117,105,99,107,32,98,114,111,119,110,32,102,111,120,32,106,117,109,112,115,32,111,118,101,114,32,116,104,101,32,108,97,122,121,32,100,111,103,46,32,80,97,99,107,32,109,121,32,98,111,120,32,119,105,116,104,32,102,105,118,101,32,100,111,122,101,110,32,108,105,113,117,111,114,32,106,117,103,115,46,32,84,104,101,32,113,117,105,99,107,32,98,114,111,119,110,32,102,111,120,32,106,117,109,112,115,32,111,118,101,114,32,116,104,101,32,108,97,122,121,32,100,111,103,46,32,80,97,99,107,32,109,121,32,98,111,120,32,119,105,116,104,32,102,105,118,101,32,100,111,122,101,110,32,108,105,113,117,111,114,32,106,117,103,115,46,32];
    #[test]
    fn inflate_raw_streams() {
        assert_eq!(inflate::inflate_raw(T1_RAW, 1 << 20).unwrap().0, t1());
        assert_eq!(inflate::inflate_raw(T2_RAW, 1 << 20).unwrap().0, t2());
        assert_eq!(inflate::inflate_raw(T3_RAW, 1 << 20).unwrap().0, t3());
        // Stored (uncompressed) blocks.
        assert_eq!(inflate::inflate_raw(T3_STORED, 1 << 20).unwrap().0, t3());
    }

    #[test]
    fn inflate_gzip_and_zlib() {
        assert_eq!(inflate::gzip_decode(T1_GZ, 1 << 20).unwrap(), t1());
        assert_eq!(inflate::gzip_decode(T2_GZ, 1 << 20).unwrap(), t2());
        assert_eq!(inflate::gzip_decode(T3_GZ, 1 << 20).unwrap(), t3());
        assert_eq!(inflate::zlib_decode(T1_ZLIB, 1 << 20).unwrap(), t1());
        assert_eq!(inflate::zlib_decode(T2_ZLIB, 1 << 20).unwrap(), t2());
        assert_eq!(inflate::zlib_decode(T3_ZLIB, 1 << 20).unwrap(), t3());
    }

    #[test]
    fn inflate_rejects_corruption() {
        // Truncated stream.
        assert!(inflate::inflate_raw(&T1_RAW[..T1_RAW.len() / 2], 1 << 20).is_err());
        // Corrupted gzip CRC trailer (last bytes are CRC+ISIZE).
        let mut bad = T1_GZ.to_vec();
        let last = bad.len() - 1;
        bad[last - 5] ^= 0xFF;
        assert!(matches!(
            inflate::gzip_decode(&bad, 1 << 20),
            Err(NetError::MalformedResponse(_))
        ));
        // Corrupted zlib Adler-32.
        let mut bad = T3_ZLIB.to_vec();
        let last = bad.len() - 1;
        bad[last] ^= 0xFF;
        assert!(inflate::zlib_decode(&bad, 1 << 20).is_err());
        // Output cap trips before unbounded growth.
        assert!(matches!(
            inflate::inflate_raw(T1_RAW, 16),
            Err(NetError::BodyTooLarge { .. })
        ));
    }

    #[test]
    fn gzip_content_encoding_decoded_over_fetch() {
        let transport = FakeTransport::new(vec![raw(
            "200 OK",
            &[("Content-Encoding", "gzip"), ("Content-Length", "9999")],
            T3_GZ,
        )]);
        let client = Client::new(transport, Policy::new());
        let resp = client
            .fetch(&Request::get(url("https://www.wikipedia.org/")))
            .unwrap();
        assert_eq!(resp.body, t3());
        let wire =
            String::from_utf8_lossy(&client.transport.requests()[0].3).into_owned();
        assert!(wire.contains("Accept-Encoding: gzip, deflate\r\n"), "{wire}");
    }

    #[test]
    fn unsupported_content_encoding_is_an_error() {
        let transport = FakeTransport::new(vec![raw(
            "200 OK",
            &[("Content-Encoding", "br")],
            b"whatever",
        )]);
        let client = Client::new(transport, Policy::new());
        assert!(matches!(
            client.fetch(&Request::get(url("https://www.wikipedia.org/"))),
            Err(NetError::UnsupportedContentEncoding(_))
        ));
    }


    fn jar_from(url_str: &str, set_cookies: &[&str]) -> CookieJar {
        let mut jar = CookieJar::new();
        jar.store_from(&url(url_str), set_cookies);
        jar
    }

    #[test]
    fn cookie_host_only_not_sent_to_subdomain() {
        let mut jar = jar_from("https://www.wikipedia.org/", &["a=1"]);
        assert_eq!(
            jar.header_for(&url("https://www.wikipedia.org/wiki/X")).as_deref(),
            Some("a=1")
        );
        assert_eq!(jar.header_for(&url("https://en.wikipedia.org/")), None);
    }

    #[test]
    fn cookie_domain_attribute_matching() {
        let mut jar = jar_from(
            "https://www.wikipedia.org/",
            &["b=2; Domain=wikipedia.org"],
        );
        assert_eq!(jar.len(), 1);
        assert_eq!(
            jar.header_for(&url("https://en.wikipedia.org/")).as_deref(),
            Some("b=2")
        );
        assert_eq!(
            jar.header_for(&url("https://www.wikipedia.org/")).as_deref(),
            Some("b=2")
        );
    }

    #[test]
    fn cookie_domain_mismatch_rejected() {
        let jar = jar_from(
            "https://www.wikipedia.org/",
            &["c=3; Domain=google.com", "d=4; Domain=ampedia.org"],
        );
        assert!(jar.is_empty());
    }

    #[test]
    fn cookie_secure_only_over_https() {
        let mut jar = jar_from("https://www.wikipedia.org/", &["s=1; Secure", "p=2"]);
        assert_eq!(
            jar.header_for(&url("https://www.wikipedia.org/")).as_deref(),
            Some("s=1; p=2")
        );
        assert_eq!(
            jar.header_for(&url("http://www.wikipedia.org/")).as_deref(),
            Some("p=2")
        );
    }

    #[test]
    fn cookie_path_rules() {
        // Default path = request directory (/wiki).
        let mut jar = jar_from("https://www.wikipedia.org/wiki/KIMIA", &["d=1"]);
        assert_eq!(
            jar.header_for(&url("https://www.wikipedia.org/wiki/Other")).as_deref(),
            Some("d=1")
        );
        assert_eq!(jar.header_for(&url("https://www.wikipedia.org/Main")), None);
        // Explicit Path: prefix must end at a '/' boundary.
        let mut jar = jar_from("https://www.wikipedia.org/", &["p=1; Path=/wiki"]);
        assert!(jar.header_for(&url("https://www.wikipedia.org/wiki")).is_some());
        assert!(jar.header_for(&url("https://www.wikipedia.org/wiki/K")).is_some());
        assert_eq!(jar.header_for(&url("https://www.wikipedia.org/wikimedia")), None);
    }

    #[test]
    fn cookie_expiry_and_deletion() {
        let mut jar = jar_from(
            "https://www.wikipedia.org/",
            &["gone=1; Expires=Wed, 21 Oct 2015 07:28:00 GMT"],
        );
        assert!(jar.is_empty(), "already-expired cookie must not be stored");
        let mut jar = jar_from(
            "https://www.wikipedia.org/",
            &["keep=1; Expires=Fri, 01 Jan 2049 00:00:00 GMT"],
        );
        assert_eq!(jar.len(), 1);
        jar.store_from(&url("https://www.wikipedia.org/"), &["keep=; Max-Age=0"]);
        assert!(jar.is_empty(), "Max-Age=0 must delete the cookie");
        assert_eq!(jar.header_for(&url("https://www.wikipedia.org/")), None);
    }

    #[test]
    fn cookie_ordering_and_replacement() {
        let mut jar = jar_from("https://www.wikipedia.org/wiki/K", &[
            "root=1; Path=/",
            "deep=2; Path=/wiki",
        ]);
        assert_eq!(
            jar.header_for(&url("https://www.wikipedia.org/wiki/K")).as_deref(),
            Some("deep=2; root=1")
        );
        jar.store_from(&url("https://www.wikipedia.org/wiki/K"), &["deep=3; Path=/wiki"]);
        assert_eq!(jar.len(), 2);
        assert_eq!(
            jar.header_for(&url("https://www.wikipedia.org/wiki/K")).as_deref(),
            Some("deep=3; root=1")
        );
    }

    #[test]
    fn fetch_sends_cookies_across_redirect() {
        let transport = FakeTransport::new(vec![
            raw(
                "302 Found",
                &[("Location", "/next"), ("Set-Cookie", "sid=abc; Path=/")],
                b"",
            ),
            raw("200 OK", &[], b"ok"),
        ]);
        let client = Client::new(transport, Policy::new());
        client
            .fetch(&Request::get(url("https://www.wikipedia.org/")))
            .unwrap();
        let second = String::from_utf8_lossy(&client.transport.requests()[1].3).into_owned();
        assert!(second.contains("Cookie: sid=abc\r\n"), "{second}");
        assert_eq!(client.cookie_jar().len(), 1);
    }

    #[test]
    fn fetch_cookies_can_be_disabled() {
        let transport = FakeTransport::new(vec![
            raw(
                "302 Found",
                &[("Location", "/next"), ("Set-Cookie", "sid=abc; Path=/")],
                b"",
            ),
            raw("200 OK", &[], b"ok"),
        ]);
        let client = Client::new(transport, Policy::new().with_cookies(false));
        client
            .fetch(&Request::get(url("https://www.wikipedia.org/")))
            .unwrap();
        let second = String::from_utf8_lossy(&client.transport.requests()[1].3).into_owned();
        assert!(!second.contains("Cookie:"), "{second}");
        assert!(client.cookie_jar().is_empty());
    }

    #[test]
    fn manual_cookie_header_wins_over_jar() {
        let transport = FakeTransport::new(vec![raw("200 OK", &[], b"ok")]);
        let client = Client::new(transport, Policy::new());
        client
            .cookie_jar_mut()
            .store_from(&url("https://www.wikipedia.org/"), &["jar=1; Path=/"]);
        let req = Request::get(url("https://www.wikipedia.org/")).with_header("Cookie", "manual=9");
        client.fetch(&req).unwrap();
        let wire = String::from_utf8_lossy(&client.transport.requests()[0].3).into_owned();
        assert!(wire.contains("Cookie: manual=9\r\n"), "{wire}");
        assert!(!wire.contains("jar=1"), "{wire}");
    }

    }
}
