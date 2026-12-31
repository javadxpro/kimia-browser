//! C ABI surface of the KIMIA core, for the Android JNI bridge.
//!
//! Phase 1 exposes pure functions (URL parsing/host extraction,
//! HTML text/title extraction, site-trust decisions). Strings
//! returned as `*mut c_char` are heap allocated and must be
//! released with `kimia_free_string`. A null return signals bad
//! input. All entry points are panic-safe (`catch_unwind`): a
//! panic inside the core becomes a null/deny result instead of
//! unwinding across the FFI boundary.

use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};

use kimia_dom::Document;
use kimia_security::{Decision, SiteTrustPolicy};
use kimia_url::{Host, Url};

fn c_in(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    // SAFETY: callers pass NUL-terminated strings valid for the call.
    unsafe { CStr::from_ptr(ptr) }.to_str().ok().map(|s| s.to_string())
}

fn c_out(s: String) -> *mut c_char {
    match CString::new(s) {
        Ok(cs) => cs.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Core version string (static storage; do not free).
#[no_mangle]
pub extern "C" fn kimia_core_version() -> *const c_char {
    static VERSION: &[u8] = b"kimia-core 0.1.0\0";
    VERSION.as_ptr() as *const c_char
}

/// Frees a string previously returned by this library.
/// Null is a no-op. Do NOT pass `kimia_core_version()` here.
#[no_mangle]
pub unsafe extern "C" fn kimia_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        // SAFETY: ptr came from CString::into_raw in this library.
        let _ = CString::from_raw(ptr);
    }
}

/// Parses and re-serializes an absolute URL (WHATWG rules).
/// Returns null on parse failure or null input.
#[no_mangle]
pub extern "C" fn kimia_url_normalize(input: *const c_char) -> *mut c_char {
    let run = AssertUnwindSafe(|| {
        let s = c_in(input)?;
        let url = Url::parse(&s).ok()?;
        Some(c_out(url.serialize()))
    });
    catch_unwind(run).unwrap_or(None).unwrap_or(std::ptr::null_mut())
}

/// Host of an absolute URL as text (domain, dotted IPv4, or
/// colon-joined IPv6 groups). Empty string for empty hosts.
#[no_mangle]
pub extern "C" fn kimia_url_host(input: *const c_char) -> *mut c_char {
    let run = AssertUnwindSafe(|| {
        let s = c_in(input)?;
        let url = Url::parse(&s).ok()?;
        let host = match &url.host {
            Host::Domain(d) | Host::Opaque(d) => d.clone(),
            Host::Ipv4(o) => o.iter().map(|b| b.to_string()).collect::<Vec<_>>().join("."),
            Host::Ipv6(g) => g.iter().map(|x| format!("{x:x}")).collect::<Vec<_>>().join(":"),
            Host::Empty => String::new(),
        };
        Some(c_out(host))
    });
    catch_unwind(run).unwrap_or(None).unwrap_or(std::ptr::null_mut())
}

/// Visible text content of an HTML document (DOM textContent of
/// the root; comments excluded).
#[no_mangle]
pub extern "C" fn kimia_html_text(html: *const c_char) -> *mut c_char {
    let run = AssertUnwindSafe(|| {
        let s = c_in(html)?;
        let doc = Document::parse(&s);
        Some(c_out(doc.text_content(doc.root)))
    });
    catch_unwind(run).unwrap_or(None).unwrap_or(std::ptr::null_mut())
}

/// Text of the first `<title>` element, or an empty string.
#[no_mangle]
pub extern "C" fn kimia_html_title(html: *const c_char) -> *mut c_char {
    let run = AssertUnwindSafe(|| {
        let s = c_in(html)?;
        let doc = Document::parse(&s);
        Some(c_out(doc.title().unwrap_or_default()))
    });
    catch_unwind(run).unwrap_or(None).unwrap_or(std::ptr::null_mut())
}

/// Site-trust decision for a navigation target URL:
/// 0 = allow, 1 = ask the user, 2 = deny. Unparseable input
/// and null deny (fail closed).
#[no_mangle]
pub extern "C" fn kimia_trust_decision(url: *const c_char) -> i32 {
    let run = AssertUnwindSafe(|| {
        let s = c_in(url)?;
        let parsed = Url::parse(&s).ok()?;
        let policy = SiteTrustPolicy::new();
        Some(match policy.evaluate(&parsed) {
            Decision::Allow => 0,
            Decision::Ask(_) => 1,
            Decision::Deny(_) => 2,
        })
    });
    catch_unwind(run).unwrap_or(None).unwrap_or(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call1(f: extern "C" fn(*const c_char) -> *mut c_char, input: &str) -> Option<String> {
        let cs = CString::new(input).unwrap();
        let out = f(cs.as_ptr());
        if out.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(out) }.to_str().unwrap().to_string();
        unsafe { kimia_free_string(out) };
        Some(s)
    }

    #[test]
    fn version_string() {
        let v = unsafe { CStr::from_ptr(kimia_core_version()) }.to_str().unwrap();
        assert!(v.starts_with("kimia-core "));
    }

    #[test]
    fn normalize_and_host() {
        assert_eq!(
            call1(kimia_url_normalize, "HTTP://Example.COM:80/a/../b?x=1").as_deref(),
            Some("http://example.com/b?x=1")
        );
        assert_eq!(
            call1(kimia_url_host, "https://Sub.Example.ORG:8443/p").as_deref(),
            Some("sub.example.org")
        );
        assert_eq!(
            call1(kimia_url_host, "http://127.0.0.1:8080/").as_deref(),
            Some("127.0.0.1")
        );
        assert_eq!(call1(kimia_url_normalize, "://not a url"), None);
        assert!(kimia_url_normalize(std::ptr::null()).is_null());
    }

    #[test]
    fn html_text_and_title() {
        let html = "<html><head><title>My Page</title></head><body><p>Hello <b>World</b></p><!-- hidden --></body></html>";
        let text = call1(kimia_html_text, html).unwrap();
        assert!(text.contains("Hello"), "text: {text}");
        assert!(text.contains("World"), "text: {text}");
        assert!(!text.contains("hidden"), "comment leaked: {text}");
        assert_eq!(call1(kimia_html_title, html).as_deref(), Some("My Page"));
    }

    #[test]
    fn trust_decisions() {
        let cs = CString::new("https://google.com/").unwrap();
        assert_eq!(kimia_trust_decision(cs.as_ptr()), 0, "trusted https allows");
        let cs = CString::new("https://unknown-example-site-xyz.com/").unwrap();
        assert_eq!(kimia_trust_decision(cs.as_ptr()), 1, "unknown asks");
        let cs = CString::new("https://user:pass@example.com/").unwrap();
        assert_eq!(kimia_trust_decision(cs.as_ptr()), 2, "credentials deny");
        assert_eq!(kimia_trust_decision(std::ptr::null()), 2, "null denies");
    }
}
