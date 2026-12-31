//! KIMIA site-trust policy engine.
//!
//! The security model is strict by design: a site may load/execute only
//! when it is (a) a well-known site from the curated trusted list over
//! HTTPS, (b) a loopback development origin, or (c) a host the user has
//! explicitly approved before. Everything else requires asking the
//! user, and some shapes (credentialed URLs, popups without a user
//! gesture) are denied outright. This keeps scam pages, sudden ad
//! popups, and inappropriate content from appearing uninvited: they
//! cannot even start loading until a human says yes.
//!
//! The host application owns persistence and UI: it stores the
//! allowed/denied host sets (see [`SiteTrustPolicy::with_lists`]),
//! shows the ask dialog when a decision is [`Decision::Ask`], and
//! records the answer with [`SiteTrustPolicy::approve`] /
//! [`SiteTrustPolicy::block`]. The policy itself is pure logic over
//! already-parsed [`kimia_url::Url`] values.

use kimia_url::{Host, Url};
use std::collections::HashSet;

/// Why a decision was reached. Surfaced to the user in prompts so the
/// reason for asking/blocking is always explainable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// Host is not trusted, not approved, and never asked about.
    UnknownSite,
    /// Cleartext HTTP to a non-loopback origin.
    InsecureTransport,
    /// Host is a bare IP literal (no domain to recognize).
    IpAddressHost,
    /// Host contains a punycode (`xn--`) label: possible lookalike.
    PunycodeHost,
    /// URL carries username/password: a classic phishing shape.
    CredentialsInUrl,
    /// Explicit non-default port.
    NonStandardPort,
    /// Navigation to a `file:` origin.
    LocalFileAccess,
    /// Host is on the user's block list.
    UserBlocked,
    /// Scheme is never navigable (script/data/intent-style URLs).
    UnsupportedScheme,
    /// URL has no host where one is required.
    MissingHost,
    /// Cross-domain redirect without a user gesture.
    CrossDomainRedirect,
    /// Popup opened without a user gesture.
    PopupWithoutGesture,
}

/// Outcome of a policy evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// May load/execute now.
    Allow,
    /// Must ask the user first (show the host and the reason).
    Ask(Reason),
    /// Must not load; do not prompt again for this shape.
    Deny(Reason),
}

/// Curated well-known registrable domains that may load over HTTPS
/// without prompting. Kept deliberately small and recognizable; users
/// extend it by approving sites ("always allow"), which is stored in
/// the user list, not in this constant.
pub const TRUSTED_DOMAINS: &[&str] = &[
    "google.com",
    "youtube.com",
    "github.com",
    "githubusercontent.com",
    "gitlab.com",
    "bitbucket.org",
    "wikipedia.org",
    "wikimedia.org",
    "archive.org",
    "microsoft.com",
    "apple.com",
    "icloud.com",
    "mozilla.org",
    "amazon.com",
    "amazon.co.uk",
    "bbc.com",
    "bbc.co.uk",
    "duckduckgo.com",
    "bing.com",
    "yahoo.com",
    "linkedin.com",
    "facebook.com",
    "instagram.com",
    "meta.com",
    "x.com",
    "twitter.com",
    "reddit.com",
    "stackoverflow.com",
    "netflix.com",
    "spotify.com",
    "telegram.org",
    "whatsapp.com",
    "signal.org",
    "npmjs.com",
    "pypi.org",
    "rust-lang.org",
    "gnu.org",
    "kernel.org",
    "debian.org",
    "archlinux.org",
    "ubuntu.com",
    "digikala.com",
    "aparat.com",
    "varzesh3.com",
    "zoomit.ir",
    "snapp.ir",
    "torob.com",
    "divar.ir",
];

/// Common two-label public suffixes where the registrable domain is
/// three labels deep (e.g. `example.co.uk`). This is a small heuristic
/// list, not the full public-suffix database.
const MULTI_LABEL_SUFFIXES: &[&str] = &[
    "co.uk", "org.uk", "ac.uk", "gov.uk", "com.au", "net.au", "org.au", "co.jp", "or.jp", "ac.jp",
    "com.br", "com.cn", "com.tw", "co.kr", "co.nz", "com.sg", "com.hk", "co.in", "com.mx",
    "co.za", "com.pl", "com.tr", "co.il",
];

fn normalize_host(host: &str) -> String {
    host.trim().trim_end_matches('.').to_ascii_lowercase()
}

/// Registrable domain of a host: the last two labels, or three when
/// the last two form a known multi-label suffix (`example.co.uk`).
pub fn registrable_domain(host: &str) -> String {
    let host = normalize_host(host);
    let labels: Vec<&str> = host.split('.').filter(|s| !s.is_empty()).collect();
    if labels.len() <= 2 {
        return host;
    }
    let last_two = format!("{}.{}", labels[labels.len() - 2], labels[labels.len() - 1]);
    if MULTI_LABEL_SUFFIXES.contains(&last_two.as_str()) {
        labels[labels.len() - 3..].join(".")
    } else {
        last_two
    }
}

fn is_punycode_host(host: &str) -> bool {
    host.split('.').any(|label| label.starts_with("xn--"))
}

fn is_loopback_host_name(host: &str) -> bool {
    matches!(host, "localhost")
}

/// The site-trust policy: curated trusted domains plus the user's own
/// allowed/blocked host sets.
#[derive(Debug, Clone)]
pub struct SiteTrustPolicy {
    trusted: HashSet<String>,
    allowed: HashSet<String>,
    denied: HashSet<String>,
}

impl Default for SiteTrustPolicy {
    fn default() -> Self {
        Self::new()
    }
}

impl SiteTrustPolicy {
    pub fn new() -> Self {
        SiteTrustPolicy {
            trusted: TRUSTED_DOMAINS.iter().map(|d| d.to_string()).collect(),
            allowed: HashSet::new(),
            denied: HashSet::new(),
        }
    }

    /// Builds a policy with the user's persisted lists (exact host
    /// names, any case; they are normalized on the way in).
    pub fn with_lists(allowed: impl IntoIterator<Item = String>, denied: impl IntoIterator<Item = String>) -> Self {
        let mut policy = Self::new();
        policy.allowed = allowed.into_iter().map(|h| normalize_host(&h)).collect();
        policy.denied = denied.into_iter().map(|h| normalize_host(&h)).collect();
        policy
    }

    /// Records the user's "always allow" answer for an exact host.
    pub fn approve(&mut self, host: &str) {
        let host = normalize_host(host);
        self.denied.remove(&host);
        self.allowed.insert(host);
    }

    /// Records the user's "block" answer for an exact host.
    pub fn block(&mut self, host: &str) {
        let host = normalize_host(host);
        self.allowed.remove(&host);
        self.denied.insert(host);
    }

    /// Removes a host from both user lists (back to "ask").
    pub fn forget(&mut self, host: &str) {
        let host = normalize_host(host);
        self.allowed.remove(&host);
        self.denied.remove(&host);
    }

    pub fn allowed_hosts(&self) -> &HashSet<String> {
        &self.allowed
    }

    pub fn denied_hosts(&self) -> &HashSet<String> {
        &self.denied
    }

    /// Evaluates a single URL on its own merits.
    pub fn evaluate(&self, url: &Url) -> Decision {
        match url.scheme.as_str() {
            "about" => return Decision::Allow,
            "file" => return Decision::Ask(Reason::LocalFileAccess),
            "http" | "https" => {}
            _ => return Decision::Deny(Reason::UnsupportedScheme),
        }
        let https = url.scheme == "https";
        match &url.host {
            Host::Empty => Decision::Deny(Reason::MissingHost),
            Host::Ipv4(a) => {
                let host = Host::Ipv4(*a).serialize();
                if *a == [127, 0, 0, 1] {
                    Decision::Allow // loopback development origin
                } else if self.denied.contains(&host) {
                    Decision::Deny(Reason::UserBlocked)
                } else if self.allowed.contains(&host) {
                    Decision::Allow
                } else {
                    Decision::Ask(Reason::IpAddressHost)
                }
            }
            Host::Ipv6(a) => {
                let host = Host::Ipv6(*a).serialize();
                if *a == [0, 0, 0, 0, 0, 0, 0, 1] {
                    Decision::Allow // loopback development origin
                } else if self.denied.contains(&host) {
                    Decision::Deny(Reason::UserBlocked)
                } else if self.allowed.contains(&host) {
                    Decision::Allow
                } else {
                    Decision::Ask(Reason::IpAddressHost)
                }
            }
            Host::Domain(domain) => {
                let host = normalize_host(domain);
                let registrable = registrable_domain(&host);
                if self.denied.contains(&host) || self.denied.contains(&registrable) {
                    return Decision::Deny(Reason::UserBlocked);
                }
                // Credentialed URLs are a phishing shape; they are
                // denied even for trusted or approved hosts.
                if !url.username.is_empty() || url.password.is_some() {
                    return Decision::Deny(Reason::CredentialsInUrl);
                }
                if self.allowed.contains(&host) {
                    return Decision::Allow;
                }
                if is_loopback_host_name(&host) {
                    return Decision::Allow;
                }
                if is_punycode_host(&host) {
                    return Decision::Ask(Reason::PunycodeHost);
                }
                // The URL parser elides default ports, so a present
                // port is always a non-standard one worth asking about.
                if url.port.is_some() {
                    return Decision::Ask(Reason::NonStandardPort);
                }
                if self.trusted.contains(&registrable) {
                    if https {
                        Decision::Allow
                    } else {
                        Decision::Ask(Reason::InsecureTransport)
                    }
                } else if https {
                    Decision::Ask(Reason::UnknownSite)
                } else {
                    Decision::Ask(Reason::InsecureTransport)
                }
            }
            Host::Opaque(_) => Decision::Deny(Reason::MissingHost),
        }
    }

    /// Evaluates a navigation, including the redirect/popup rules:
    /// popups need a user gesture, and a cross-domain hop without a
    /// gesture must ask even when the target itself would be allowed.
    pub fn evaluate_navigation(
        &self,
        current: Option<&Url>,
        target: &Url,
        user_gesture: bool,
        is_popup: bool,
    ) -> Decision {
        if is_popup && !user_gesture {
            return Decision::Deny(Reason::PopupWithoutGesture);
        }
        let base = self.evaluate(target);
        if base != Decision::Allow {
            return base;
        }
        if let Some(current) = current {
            if !user_gesture {
                let from = registrable_domain_of(current);
                let to = registrable_domain_of(target);
                if !from.is_empty() && !to.is_empty() && from != to {
                    return Decision::Ask(Reason::CrossDomainRedirect);
                }
            }
        }
        Decision::Allow
    }
}

fn registrable_domain_of(url: &Url) -> String {
    match &url.host {
        Host::Domain(domain) => registrable_domain(domain),
        Host::Ipv4(_) | Host::Ipv6(_) => url.host.serialize(),
        Host::Opaque(host) => normalize_host(host),
        Host::Empty => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn trusted_https_allowed() {
        let p = SiteTrustPolicy::new();
        assert_eq!(p.evaluate(&url("https://www.google.com/search")), Decision::Allow);
        assert_eq!(p.evaluate(&url("https://mail.google.com/inbox")), Decision::Allow);
        assert_eq!(p.evaluate(&url("https://github.com/flutter/flutter")), Decision::Allow);
        assert_eq!(p.evaluate(&url("https://www.bbc.co.uk/news")), Decision::Allow);
    }

    #[test]
    fn unknown_site_asks() {
        let p = SiteTrustPolicy::new();
        assert_eq!(
            p.evaluate(&url("https://totally-random-shop.example/")),
            Decision::Ask(Reason::UnknownSite)
        );
        assert_eq!(
            p.evaluate(&url("http://totally-random-shop.example/")),
            Decision::Ask(Reason::InsecureTransport)
        );
    }

    #[test]
    fn trusted_http_still_asks() {
        let p = SiteTrustPolicy::new();
        assert_eq!(
            p.evaluate(&url("http://www.google.com/")),
            Decision::Ask(Reason::InsecureTransport)
        );
    }

    #[test]
    fn user_lists_win() {
        let mut p = SiteTrustPolicy::new();
        p.approve("example.com");
        assert_eq!(p.evaluate(&url("https://example.com/")), Decision::Allow);
        assert_eq!(p.evaluate(&url("http://example.com/")), Decision::Allow);
        // Approvals are for the exact host, not its subdomains.
        assert_eq!(
            p.evaluate(&url("https://sub.example.com/")),
            Decision::Ask(Reason::UnknownSite)
        );

        p.block("example.com");
        assert_eq!(
            p.evaluate(&url("https://example.com/")),
            Decision::Deny(Reason::UserBlocked)
        );
        // Blocking a registrable domain blocks its subdomains too.
        assert_eq!(
            p.evaluate(&url("https://sub.example.com/")),
            Decision::Deny(Reason::UserBlocked)
        );

        p.forget("example.com");
        assert_eq!(
            p.evaluate(&url("https://example.com/")),
            Decision::Ask(Reason::UnknownSite)
        );
    }

    #[test]
    fn risky_shapes() {
        let p = SiteTrustPolicy::new();
        // Bare IP literal: nothing recognizable to trust.
        assert_eq!(
            p.evaluate(&url("https://203.0.113.7/login")),
            Decision::Ask(Reason::IpAddressHost)
        );
        // Punycode lookalike labels always ask.
        assert_eq!(
            p.evaluate(&url("https://xn--80ak6aa92e.com/")),
            Decision::Ask(Reason::PunycodeHost)
        );
        // Non-standard port asks even on a trusted domain.
        assert_eq!(
            p.evaluate(&url("https://www.google.com:8443/")),
            Decision::Ask(Reason::NonStandardPort)
        );
        // Credentials in the URL: denied even on a trusted domain.
        assert_eq!(
            p.evaluate(&url("https://user:pass@www.google.com/")),
            Decision::Deny(Reason::CredentialsInUrl)
        );
        // Local files ask; script/data schemes never navigate.
        assert_eq!(
            p.evaluate(&url("file:///etc/hosts")),
            Decision::Ask(Reason::LocalFileAccess)
        );
        assert_eq!(
            p.evaluate(&url("javascript:alert(1)")),
            Decision::Deny(Reason::UnsupportedScheme)
        );
        assert_eq!(
            p.evaluate(&url("data:text/html,<h1>x</h1>")),
            Decision::Deny(Reason::UnsupportedScheme)
        );
        // An http(s) URL with an empty host is denied. (The parser
        // rejects those at parse time; construct one directly here.)
        let hostless = Url {
            scheme: "https".to_string(),
            username: String::new(),
            password: None,
            host: Host::Empty,
            port: None,
            path: vec![String::new()],
            query: None,
            fragment: None,
            cannot_be_a_base: false,
        };
        assert_eq!(p.evaluate(&hostless), Decision::Deny(Reason::MissingHost));
    }

    #[test]
    fn loopback_allowed_for_development() {
        let p = SiteTrustPolicy::new();
        assert_eq!(p.evaluate(&url("http://localhost:3000/app")), Decision::Allow);
        assert_eq!(p.evaluate(&url("http://127.0.0.1:8080/")), Decision::Allow);
        assert_eq!(p.evaluate(&url("http://[::1]:5173/")), Decision::Allow);
        assert_eq!(p.evaluate(&url("about:blank")), Decision::Allow);
    }

    #[test]
    fn popups_and_redirects() {
        let p = SiteTrustPolicy::new();
        let google = url("https://www.google.com/");
        let youtube = url("https://www.youtube.com/watch?v=1");
        let unknown = url("https://random-ads.example/pop");

        // Popup without a gesture: denied even for a trusted target.
        assert_eq!(
            p.evaluate_navigation(Some(&google), &youtube, false, true),
            Decision::Deny(Reason::PopupWithoutGesture)
        );
        // Popup with a gesture to a trusted site: fine.
        assert_eq!(
            p.evaluate_navigation(Some(&google), &youtube, true, true),
            Decision::Allow
        );
        // Popup with a gesture to an unknown site: ask.
        assert_eq!(
            p.evaluate_navigation(Some(&google), &unknown, true, true),
            Decision::Ask(Reason::UnknownSite)
        );
        // Cross-domain redirect without a gesture asks even when the
        // target is trusted; with a gesture it is allowed.
        assert_eq!(
            p.evaluate_navigation(Some(&google), &youtube, false, false),
            Decision::Ask(Reason::CrossDomainRedirect)
        );
        assert_eq!(
            p.evaluate_navigation(Some(&google), &youtube, true, false),
            Decision::Allow
        );
        // Same-domain redirect without a gesture is fine.
        let google2 = url("https://www.google.com/other");
        assert_eq!(
            p.evaluate_navigation(Some(&google), &google2, false, false),
            Decision::Allow
        );
        // Redirect to an unknown site asks with the site reason.
        assert_eq!(
            p.evaluate_navigation(Some(&google), &unknown, false, false),
            Decision::Ask(Reason::UnknownSite)
        );
    }

    #[test]
    fn registrable_domain_heuristic() {
        assert_eq!(registrable_domain("www.example.com"), "example.com");
        assert_eq!(registrable_domain("example.com"), "example.com");
        assert_eq!(registrable_domain("a.b.example.co.uk"), "example.co.uk");
        assert_eq!(registrable_domain("localhost"), "localhost");
        assert_eq!(registrable_domain("EXAMPLE.COM."), "example.com");
    }
}
