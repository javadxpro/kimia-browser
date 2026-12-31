//! A cookie jar implementing the RFC 6265 storage model (subset):
//! `Set-Cookie` parsing (Domain, Path, Secure, HttpOnly, Max-Age,
//! Expires), host-only vs domain cookies, default-path computation,
//! path/domain matching on send, expiry, and replacement.
//!
//! Deliberate subset gaps: the public-suffix check (a cookie may set
//! Domain for a public suffix), the 4096-byte/cookie and per-domain
//! capacity limits, two-digit-year and asctime date formats, and
//! `__Secure`/`__Host` prefixes.

use std::time::{Duration, SystemTime};

use kimia_url::{Host, Url};

#[derive(Debug, Clone)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// Lowercased domain the cookie belongs to.
    pub domain: String,
    pub host_only: bool,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub expires_at: Option<SystemTime>,
    /// Monotonic creation sequence (send-order tiebreaker).
    created: u64,
}

#[derive(Debug, Clone, Default)]
pub struct CookieJar {
    cookies: Vec<Cookie>,
    seq: u64,
}

fn request_host(url: &Url) -> String {
    url.host.serialize().to_ascii_lowercase()
}

fn is_ip_host(url: &Url) -> bool {
    matches!(url.host, Host::Ipv4(_) | Host::Ipv6(_))
}

fn domain_matches(host: &str, cookie: &Cookie, ip_literal: bool) -> bool {
    if cookie.host_only || ip_literal {
        host == cookie.domain
    } else {
        host == cookie.domain
            || host
                .strip_suffix(&cookie.domain)
                .is_some_and(|prefix| prefix.ends_with('.'))
    }
}

fn canonical_request_path(url: &Url) -> String {
    let mut path = String::from("/");
    for (i, seg) in url.path.iter().enumerate() {
        if i > 0 {
            path.push('/');
        }
        path.push_str(seg);
    }
    if path.is_empty() {
        path.push('/');
    }
    path
}

fn default_path(request_path: &str) -> String {
    if !request_path.starts_with('/') {
        return "/".to_string();
    }
    match request_path.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(idx) => request_path[..idx].to_string(),
    }
}

fn path_matches(request_path: &str, cookie_path: &str) -> bool {
    if request_path == cookie_path {
        return true;
    }
    if let Some(rest) = request_path.strip_prefix(cookie_path) {
        cookie_path.ends_with('/')
            || rest.starts_with('/')
    } else {
        false
    }
}

/// Parses an IMF-fixdate (`Sun, 06 Nov 1994 08:49:37 GMT`) into a
/// `SystemTime`. Returns `None` for anything unrecognized.
fn parse_http_date(value: &str) -> Option<SystemTime> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let cleaned: String = value.chars().filter(|c| *c != ',').collect();
    let tokens: Vec<&str> = cleaned.split_whitespace().collect();
    // [weekday] day month year hh:mm:ss [GMT]
    let (day_s, mon_s, year_s, time_s) = match tokens.len() {
        6 | 5 => (tokens[1], tokens[2], tokens[3], tokens[4]),
        4 => (tokens[0], tokens[1], tokens[2], tokens[3]),
        _ => return None,
    };
    let day: u32 = day_s.parse().ok()?;
    let month = MONTHS.iter().position(|m| *m == mon_s)? as u32 + 1;
    let year: i64 = year_s.parse().ok()?;
    let mut time_parts = time_s.split(':');
    let hour: i64 = time_parts.next()?.parse().ok()?;
    let minute: i64 = time_parts.next()?.parse().ok()?;
    let second: i64 = time_parts.next()?.parse().ok()?;
    if !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let secs = days * 86_400 + hour * 3_600 + minute * 60 + second;
    if secs < 0 {
        return Some(SystemTime::UNIX_EPOCH);
    }
    Some(
        SystemTime::UNIX_EPOCH
            .checked_add(Duration::from_secs(secs as u64))
            .unwrap_or(SystemTime::UNIX_EPOCH),
    )
}

/// Days from civil date (Howard Hinnant's algorithm), relative to
/// 1970-01-01.
fn days_from_civil(y_in: i64, m: u32, d: u32) -> i64 {
    let mut y = y_in;
    if m <= 2 {
        y -= 1;
    }
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

impl CookieJar {
    pub fn new() -> Self {
        CookieJar {
            cookies: Vec::new(),
            seq: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.cookies.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cookies.is_empty()
    }

    pub fn clear(&mut self) {
        self.cookies.clear();
    }

    /// Stores every cookie from the given `Set-Cookie` header values
    /// received in response to a request for `url`.
    pub fn store_from(&mut self, url: &Url, set_cookie_values: &[&str]) {
        let host = request_host(url);
        let ip_literal = is_ip_host(url);
        let req_path = canonical_request_path(url);
        for raw in set_cookie_values {
            self.store_one(raw, &host, ip_literal, &req_path);
        }
    }

    fn store_one(&mut self, raw: &str, host: &str, ip_literal: bool, req_path: &str) {
        let mut segments = raw.split(';');
        let first = segments.next().unwrap_or("").trim();
        let (name, value) = match first.split_once('=') {
            Some((n, v)) => (
                n.trim().to_string(),
                v.trim().trim_matches('"').to_string(),
            ),
            None => (first.to_string(), String::new()),
        };
        if name.is_empty() {
            return;
        }

        let mut domain_attr: Option<String> = None;
        let mut path_attr: Option<String> = None;
        let mut secure = false;
        let mut http_only = false;
        let mut max_age: Option<i64> = None;
        let mut expires: Option<SystemTime> = None;

        for segment in segments {
            let segment = segment.trim();
            if segment.is_empty() {
                continue;
            }
            match segment.split_once('=') {
                Some((k, v)) => {
                    let key = k.trim().to_ascii_lowercase();
                    let v = v.trim();
                    match key.as_str() {
                        "domain" => {
                            domain_attr = Some(
                                v.trim_start_matches('.').to_ascii_lowercase(),
                            );
                        }
                        "path" => {
                            if v.starts_with('/') {
                                path_attr = Some(v.to_string());
                            }
                        }
                        "max-age" => {
                            if let Ok(n) = v.parse::<i64>() {
                                max_age = Some(n);
                            }
                        }
                        "expires" => {
                            expires = parse_http_date(v);
                        }
                        _ => {}
                    }
                }
                None => match segment.to_ascii_lowercase().as_str() {
                    "secure" => secure = true,
                    "httponly" => http_only = true,
                    _ => {}
                },
            }
        }

        let (domain, host_only) = match &domain_attr {
            Some(attr_domain) => {
                // The attribute must domain-match the request host,
                // otherwise the cookie is ignored entirely.
                let matches = if ip_literal {
                    host == attr_domain
                } else {
                    host == attr_domain
                        || host
                            .strip_suffix(attr_domain.as_str())
                            .is_some_and(|prefix| prefix.ends_with('.'))
                };
                if !matches || attr_domain.is_empty() {
                    return;
                }
                (attr_domain.clone(), false)
            }
            None => (host.to_string(), true),
        };
        let path = path_attr.unwrap_or_else(|| default_path(req_path));

        let expires_at = match max_age {
            Some(n) if n <= 0 => Some(SystemTime::UNIX_EPOCH),
            Some(n) => SystemTime::now()
                .checked_add(Duration::from_secs(n as u64))
                .or(expires),
            None => expires,
        };
        let already_expired = expires_at
            .map(|t| t <= SystemTime::now())
            .unwrap_or(false);

        // Replacement keeps the original creation order.
        if let Some(existing) = self
            .cookies
            .iter_mut()
            .find(|c| c.name == name && c.domain == domain && c.path == path)
        {
            if already_expired {
                existing.expires_at = Some(SystemTime::UNIX_EPOCH);
            } else {
                existing.value = value;
                existing.secure = secure;
                existing.http_only = http_only;
                existing.expires_at = expires_at;
                existing.host_only = host_only;
            }
            return;
        }
        if already_expired {
            return;
        }
        self.seq += 1;
        self.cookies.push(Cookie {
            name,
            value,
            domain,
            host_only,
            path,
            secure,
            http_only,
            expires_at,
            created: self.seq,
        });
    }

    /// The `Cookie` header value for a request to `url`, if any
    /// stored cookie matches. Expired cookies are purged.
    pub fn header_for(&mut self, url: &Url) -> Option<String> {
        let now = SystemTime::now();
        let host = request_host(url);
        let ip_literal = is_ip_host(url);
        let req_path = canonical_request_path(url);
        let https = url.scheme == "https";

        self.cookies
            .retain(|c| c.expires_at.map(|t| t > now).unwrap_or(true));

        let mut matching: Vec<&Cookie> = self
            .cookies
            .iter()
            .filter(|c| {
                domain_matches(&host, c, ip_literal)
                    && path_matches(&req_path, &c.path)
                    && (!c.secure || https)
            })
            .collect();
        // Longer paths first, then earlier creation (RFC 6265 §5.4).
        matching.sort_by(|a, b| {
            b.path
                .len()
                .cmp(&a.path.len())
                .then_with(|| a.created.cmp(&b.created))
        });
        if matching.is_empty() {
            return None;
        }
        Some(
            matching
                .iter()
                .map(|c| format!("{}={}", c.name, c.value))
                .collect::<Vec<_>>()
                .join("; "),
        )
    }
}
