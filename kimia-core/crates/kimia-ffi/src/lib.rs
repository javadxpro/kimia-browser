//! C ABI + JNI surface of the KIMIA core.
//!
//! Phase 1 exposes pure functions (URL parsing/host extraction,
//! HTML text/title extraction, site-trust decisions) over a C
//! ABI. Phase 2 adds JNI exports for `org.kimia.browser.core.KimiaCore`
//! with hand-rolled string marshaling against the standard
//! `JNINativeInterface` table (no external crates; the project is
//! zero-dependency by design).
//!
//! C ABI strings returned as `*mut c_char` are heap allocated and
//! must be released with `kimia_free_string`. A null return
//! signals bad input. All entry points are panic-safe
//! (`catch_unwind`): a panic inside the core becomes a
//! null/deny result instead of unwinding across the FFI boundary.

use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};

use kimia_dom::Document;
use kimia_security::{Decision, SiteTrustPolicy};
use kimia_url::{domain_to_unicode, Host, Url};

// ----------------------------------------------------------------
// Internal pure functions (shared by the C ABI and JNI wrappers)
// ----------------------------------------------------------------

fn normalize_url(s: &str) -> Option<String> {
    Url::parse(s).ok().map(|u| u.serialize())
}

fn url_host(s: &str) -> Option<String> {
    let url = Url::parse(s).ok()?;
    Some(match &url.host {
        Host::Domain(d) | Host::Opaque(d) => d.clone(),
        Host::Ipv4(o) => o.iter().map(|b| b.to_string()).collect::<Vec<_>>().join("."),
        Host::Ipv6(g) => g.iter().map(|x| format!("{x:x}")).collect::<Vec<_>>().join(":"),
        Host::Empty => String::new(),
    })
}

/// Like `url_host`, but domain labels are punycode-decoded to
/// their Unicode display form.
fn url_unicode_host(s: &str) -> Option<String> {
    let url = Url::parse(s).ok()?;
    Some(match &url.host {
        Host::Domain(d) => domain_to_unicode(d),
        Host::Opaque(d) => d.clone(),
        Host::Ipv4(o) => o.iter().map(|b| b.to_string()).collect::<Vec<_>>().join("."),
        Host::Ipv6(g) => g.iter().map(|x| format!("{x:x}")).collect::<Vec<_>>().join(":"),
        Host::Empty => String::new(),
    })
}

fn resolve_url(base: &str, href: &str) -> Option<String> {
    kimia_url::resolve_url(base, href)
}

fn html_text(s: &str) -> Option<String> {
    let doc = Document::parse(s);
    Some(doc.text_content(doc.root))
}

fn html_title(s: &str) -> Option<String> {
    let doc = Document::parse(s);
    Some(doc.title().unwrap_or_default())
}

/// Lays out [html] at [viewport_width] CSS px and encodes the
/// paint list as lines (`F x y w h RRGGBB` fills,
/// `T x y font RRGGBB escaped-text` text; coordinates with two
/// decimals). Returns None for non-positive/huge widths.
fn layout_paint_list(html: &str, viewport_width: f64) -> Option<String> {
    layout_paint_list_fragment(html, viewport_width, None)
}

fn layout_paint_list_fragment(
    html: &str,
    viewport_width: f64,
    fragment: Option<&str>,
) -> Option<String> {
    use std::fmt::Write as _;
    if !(viewport_width > 0.0) || viewport_width > 1_000_000.0 {
        return None;
    }
    let doc = Document::parse(html);
    let root = kimia_layout::layout_document_fragment(&doc, viewport_width, fragment);
    let ops = kimia_layout::paint(&root);
    let mut out = String::new();
    for op in ops {
        match op {
            kimia_layout::PaintOp::Save => out.push_str("S\n"),
            kimia_layout::PaintOp::Restore => out.push_str("R\n"),
            kimia_layout::PaintOp::Clip(r) => {
                let _ = writeln!(out, "C {:.2} {:.2} {:.2} {:.2}", r.x, r.y, r.width, r.height);
            }
            kimia_layout::PaintOp::Fill(r, c) => {
                let _ = writeln!(
                    out,
                    "F {:.2} {:.2} {:.2} {:.2} {:02X}{:02X}{:02X}{:02X}",
                    r.x, r.y, r.width, r.height, c.r, c.g, c.b, c.a
                );
            }
            kimia_layout::PaintOp::RoundFill(r, rad, c) => {
                let _ = writeln!(
                    out,
                    "G {:.2} {:.2} {:.2} {:.2} {:.2} {:02X}{:02X}{:02X}{:02X}",
                    r.x, r.y, r.width, r.height, rad, c.r, c.g, c.b, c.a
                );
            }
            kimia_layout::PaintOp::Image(r, url, fit, pos) => {
                let mut esc = String::with_capacity(url.len());
                for ch in url.chars() {
                    match ch {
                        '\\' => esc.push_str("\\\\"),
                        '\n' => esc.push_str("\\n"),
                        '\r' => esc.push_str("\\r"),
                        '\t' => esc.push_str("\\t"),
                        _ => esc.push(ch),
                    }
                }
                let _ = writeln!(out, "I {:.2} {:.2} {:.2} {:.2} {} {} {} {}", r.x, r.y, r.width, r.height, fit, pos.0, pos.1, esc);
            }
            kimia_layout::PaintOp::RoundStroke(r, rad, w, c) => {
                let _ = writeln!(
                    out,
                    "K {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} {:02X}{:02X}{:02X}{:02X}",
                    r.x, r.y, r.width, r.height, rad, w, c.r, c.g, c.b, c.a
                );
            }
            kimia_layout::PaintOp::LinearGradient(r, angle, stops) => {
                let mut line = format!(
                    "D {:.2} {:.2} {:.2} {:.2} {:.2} {}",
                    r.x, r.y, r.width, r.height, angle,
                    stops.len()
                );
                for (pos, c) in stops {
                    let _ = write!(
                        line,
                        " {:.2} {:02X}{:02X}{:02X}{:02X}",
                        pos, c.r, c.g, c.b, c.a
                    );
                }
                out.push_str(&line);
                out.push('\n');
            }
            kimia_layout::PaintOp::Transform { cx, cy, sx, sy, deg } => {
                let _ = writeln!(
                    out,
                    "X {:.2} {:.2} {:.2} {:.2} {:.2}",
                    cx, cy, sx, sy, deg
                );
            }
            kimia_layout::PaintOp::Text {
                rect,
                text,
                color,
                font_size,
                weight,
                italic,
            } => {
                // Font field encodes size[:weight[:i]] so
                // older parsers still read the leading size.
                let font_field = if weight == 400 && !italic {
                    format!("{:.2}", font_size)
                } else if italic {
                    format!("{:.2}:{}:i", font_size, weight)
                } else {
                    format!("{:.2}:{}", font_size, weight)
                };
                let mut esc = String::with_capacity(text.len());
                for ch in text.chars() {
                    match ch {
                        '\\' => esc.push_str("\\\\"),
                        '\n' => esc.push_str("\\n"),
                        '\r' => esc.push_str("\\r"),
                        '\t' => esc.push_str("\\t"),
                        _ => esc.push(ch),
                    }
                }
                let _ = writeln!(
                    out,
                    "T {:.2} {:.2} {} {:02X}{:02X}{:02X}{:02X} {}",
                    rect.x, rect.y, font_field, color.r, color.g, color.b, color.a, esc
                );
            }
            kimia_layout::PaintOp::Link(r, url) => {
                let mut esc = String::with_capacity(url.len());
                for ch in url.chars() {
                    match ch {
                        '\\' => esc.push_str("\\\\"),
                        '\n' => esc.push_str("\\n"),
                        '\r' => esc.push_str("\\r"),
                        '\t' => esc.push_str("\\t"),
                        _ => esc.push(ch),
                    }
                }
                let _ = writeln!(
                    out,
                    "L {:.2} {:.2} {:.2} {:.2} {}",
                    r.x, r.y, r.width, r.height, esc
                );
            }
        }
    }
    Some(out)
}

/// 0 = allow, 1 = ask, 2 = deny (fail closed on parse errors).
fn trust_decision(s: &str) -> i32 {
    match Url::parse(s) {
        Ok(parsed) => match SiteTrustPolicy::new().evaluate(&parsed) {
            Decision::Allow => 0,
            Decision::Ask(_) => 1,
            Decision::Deny(_) => 2,
        },
        Err(_) => 2,
    }
}

// ----------------------------------------------------------------
// C ABI
// ----------------------------------------------------------------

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
    let run = AssertUnwindSafe(|| c_in(input).and_then(|s| normalize_url(&s)).map(c_out));
    catch_unwind(run).unwrap_or(None).unwrap_or(std::ptr::null_mut())
}

/// Host of an absolute URL as text (domain, dotted IPv4, or
/// colon-joined IPv6 groups). Empty string for empty hosts.
#[no_mangle]
pub extern "C" fn kimia_url_host(input: *const c_char) -> *mut c_char {
    let run = AssertUnwindSafe(|| c_in(input).and_then(|s| url_host(&s)).map(c_out));
    catch_unwind(run).unwrap_or(None).unwrap_or(std::ptr::null_mut())
}

/// Unicode display host of an absolute URL (punycode labels
/// decoded). Empty string for empty hosts; null on parse failure.
#[no_mangle]
pub extern "C" fn kimia_url_unicode_host(input: *const c_char) -> *mut c_char {
    let run = AssertUnwindSafe(|| c_in(input).and_then(|s| url_unicode_host(&s)).map(c_out));
    catch_unwind(run).unwrap_or(None).unwrap_or(std::ptr::null_mut())
}

/// Resolves `href` against the absolute `base` URL.
/// Returns null on parse failure or null input.
#[no_mangle]
pub extern "C" fn kimia_url_resolve(base: *const c_char, href: *const c_char) -> *mut c_char {
    let run = AssertUnwindSafe(|| {
        let b = c_in(base)?;
        let h = c_in(href)?;
        resolve_url(&b, &h).map(c_out)
    });
    catch_unwind(run).unwrap_or(None).unwrap_or(std::ptr::null_mut())
}

/// Visible text content of an HTML document (DOM textContent of
/// the root; comments excluded).
#[no_mangle]
pub extern "C" fn kimia_html_text(html: *const c_char) -> *mut c_char {
    let run = AssertUnwindSafe(|| c_in(html).and_then(|s| html_text(&s)).map(c_out));
    catch_unwind(run).unwrap_or(None).unwrap_or(std::ptr::null_mut())
}

/// Text of the first `<title>` element, or an empty string.
#[no_mangle]
pub extern "C" fn kimia_html_title(html: *const c_char) -> *mut c_char {
    let run = AssertUnwindSafe(|| c_in(html).and_then(|s| html_title(&s)).map(c_out));
    catch_unwind(run).unwrap_or(None).unwrap_or(std::ptr::null_mut())
}

/// CSS-px Y of the element matching a URL fragment
/// (`id` attribute, or `<a name>`), for in-page anchor
/// scrolling. Empty fragment targets the top (0).
fn layout_anchor_y(html: &str, viewport_width: f64, fragment: &str) -> Option<f64> {
    if !(viewport_width > 0.0) || viewport_width > 1_000_000.0 {
        return None;
    }
    let frag = fragment.trim_start_matches('#');
    if frag.is_empty() {
        return Some(0.0);
    }
    let doc = Document::parse(html);
    let mut target: Option<usize> = None;
    for id in 0..doc.nodes().len() {
        if doc.get_attribute(id, "id") == Some(frag)
            || (doc.element_name(id) == Some("a") && doc.get_attribute(id, "name") == Some(frag))
        {
            target = Some(id);
            break;
        }
    }
    let target = target?;
    let root = kimia_layout::layout_document_fragment(&doc, viewport_width, Some(frag));
    fn find(b: &kimia_layout::LayoutBox, target: usize) -> Option<f64> {
        if b.node == target {
            return Some(b.rect.y);
        }
        b.children.iter().find_map(|c| find(c, target))
    }
    find(&root, target)
}

/// Lays out HTML and returns the encoded paint list (see
/// `layout_paint_list`). Null on bad input.
#[no_mangle]
pub extern "C" fn kimia_layout_paint(html: *const c_char, viewport_width: f64) -> *mut c_char {
    let run = AssertUnwindSafe(|| {
        c_in(html).and_then(|s| layout_paint_list(&s, viewport_width)).map(c_out)
    });
    catch_unwind(run).unwrap_or(None).unwrap_or(std::ptr::null_mut())
}

/// Like `kimia_layout_paint`, with the URL fragment used for
/// `:target` matching (null/empty = no target).
#[no_mangle]
pub extern "C" fn kimia_layout_paint_frag(
    html: *const c_char,
    viewport_width: f64,
    fragment: *const c_char,
) -> *mut c_char {
    let run = AssertUnwindSafe(|| {
        let s = c_in(html)?;
        let f = c_in(fragment);
        layout_paint_list_fragment(&s, viewport_width, f.as_deref()).map(c_out)
    });
    catch_unwind(run).unwrap_or(None).unwrap_or(std::ptr::null_mut())
}

/// CSS-px Y of a fragment target, or -1 when missing.
#[no_mangle]
pub extern "C" fn kimia_layout_anchor(
    html: *const c_char,
    viewport_width: f64,
    fragment: *const c_char,
) -> f64 {
    let run = AssertUnwindSafe(|| {
        let h = c_in(html)?;
        let f = c_in(fragment)?;
        layout_anchor_y(&h, viewport_width, &f)
    });
    catch_unwind(run).unwrap_or(None).unwrap_or(-1.0)
}

/// Site-trust decision for a navigation target URL:
/// 0 = allow, 1 = ask the user, 2 = deny. Unparseable input
/// and null deny (fail closed).
#[no_mangle]
pub extern "C" fn kimia_trust_decision(url: *const c_char) -> i32 {
    let run = AssertUnwindSafe(|| c_in(url).map(|s| trust_decision(&s)));
    catch_unwind(run).unwrap_or(None).unwrap_or(2)
}

// ----------------------------------------------------------------
// JNI (org.kimia.browser.core.KimiaCore)
// ----------------------------------------------------------------

mod jni {
    use super::*;
    use std::os::raw::c_void;

    pub type JNIEnv = *mut *const c_void;
    pub type JString = *mut c_void;
    pub type JClass = *mut c_void;

    // JNINativeInterface slots (verified against OpenJDK jni.h):
    // reserved0..3 (0-3), then function pointers in declaration
    // order; NewStringUTF = 167, GetStringUTFChars = 169,
    // ReleaseStringUTFChars = 170.
    const SLOT_NEW_STRING_UTF: usize = 167;
    const SLOT_GET_STRING_UTF_CHARS: usize = 169;
    const SLOT_RELEASE_STRING_UTF_CHARS: usize = 170;

    type FnNewStringUtf = unsafe extern "C" fn(JNIEnv, *const c_char) -> JString;
    type FnGetStringUtfChars =
        unsafe extern "C" fn(JNIEnv, JString, *mut u8) -> *const c_char;
    type FnReleaseStringUtfChars =
        unsafe extern "C" fn(JNIEnv, JString, *const c_char);

    unsafe fn slot<T>(env: JNIEnv, idx: usize) -> T {
        let table = *env as *const *const c_void;
        let raw = *table.add(idx);
        std::mem::transmute_copy(&raw)
    }

    /// Reads a Java string as UTF-8 text. Null/invalid -> None.
    pub unsafe fn get_string(env: JNIEnv, s: JString) -> Option<String> {
        if env.is_null() || s.is_null() {
            return None;
        }
        let get: FnGetStringUtfChars = slot(env, SLOT_GET_STRING_UTF_CHARS);
        let ptr = get(env, s, std::ptr::null_mut());
        if ptr.is_null() {
            return None;
        }
        let out = CStr::from_ptr(ptr).to_str().ok().map(|x| x.to_string());
        let release: FnReleaseStringUtfChars = slot(env, SLOT_RELEASE_STRING_UTF_CHARS);
        release(env, s, ptr);
        out
    }

    /// Creates a Java string from Rust text (modified UTF-8 on
    /// the wire is the VM's concern via NewStringUTF).
    pub unsafe fn new_string(env: JNIEnv, s: &str) -> JString {
        if env.is_null() {
            return std::ptr::null_mut();
        }
        let cs = CString::new(s).unwrap_or_default();
        let new: FnNewStringUtf = slot(env, SLOT_NEW_STRING_UTF);
        new(env, cs.as_ptr())
    }

    fn string_fn<F>(env: JNIEnv, input: JString, f: F) -> JString
    where
        F: FnOnce(&str) -> Option<String>,
    {
        let run = AssertUnwindSafe(|| {
            let s = unsafe { get_string(env, input) }?;
            let out = f(&s)?;
            Some(unsafe { new_string(env, &out) })
        });
        catch_unwind(run).unwrap_or(None).unwrap_or(std::ptr::null_mut())
    }

    #[export_name = "Java_org_kimia_browser_core_KimiaCore_coreVersionNative"]
    pub extern "C" fn core_version(env: JNIEnv, _this: JClass) -> JString {
        let run = AssertUnwindSafe(|| {
            let v = unsafe { CStr::from_ptr(kimia_core_version()) }.to_str().unwrap_or_default();
            unsafe { new_string(env, v) }
        });
        catch_unwind(run).unwrap_or(std::ptr::null_mut())
    }

    #[export_name = "Java_org_kimia_browser_core_KimiaCore_urlNormalizeNative"]
    pub extern "C" fn url_normalize(env: JNIEnv, _this: JClass, input: JString) -> JString {
        string_fn(env, input, normalize_url)
    }

    #[export_name = "Java_org_kimia_browser_core_KimiaCore_urlHostNative"]
    pub extern "C" fn url_host(env: JNIEnv, _this: JClass, input: JString) -> JString {
        string_fn(env, input, super::url_host)
    }

    #[export_name = "Java_org_kimia_browser_core_KimiaCore_urlUnicodeHostNative"]
    pub extern "C" fn url_unicode_host(env: JNIEnv, _this: JClass, input: JString) -> JString {
        string_fn(env, input, super::url_unicode_host)
    }

    #[export_name = "Java_org_kimia_browser_core_KimiaCore_urlResolveNative"]
    pub extern "C" fn url_resolve(
        env: JNIEnv,
        _this: JClass,
        base: JString,
        href: JString,
    ) -> JString {
        let run = AssertUnwindSafe(|| {
            let b = unsafe { get_string(env, base) }?;
            let h = unsafe { get_string(env, href) }?;
            let out = super::resolve_url(&b, &h)?;
            Some(unsafe { new_string(env, &out) })
        });
        catch_unwind(run).unwrap_or(None).unwrap_or(std::ptr::null_mut())
    }

    #[export_name = "Java_org_kimia_browser_core_KimiaCore_htmlTextNative"]
    pub extern "C" fn html_text(env: JNIEnv, _this: JClass, input: JString) -> JString {
        string_fn(env, input, super::html_text)
    }

    #[export_name = "Java_org_kimia_browser_core_KimiaCore_htmlTitleNative"]
    pub extern "C" fn html_title(env: JNIEnv, _this: JClass, input: JString) -> JString {
        string_fn(env, input, super::html_title)
    }

    #[export_name = "Java_org_kimia_browser_core_KimiaCore_layoutPaintListNative"]
    pub extern "C" fn layout_paint_list(
        env: JNIEnv,
        _this: JClass,
        input: JString,
        viewport_width: f64,
    ) -> JString {
        let run = AssertUnwindSafe(|| {
            let s = unsafe { get_string(env, input) }?;
            let out = super::layout_paint_list(&s, viewport_width)?;
            Some(unsafe { new_string(env, &out) })
        });
        catch_unwind(run).unwrap_or(None).unwrap_or(std::ptr::null_mut())
    }

    #[export_name = "Java_org_kimia_browser_core_KimiaCore_layoutAnchorYNative"]
    pub extern "C" fn layout_anchor_y(
        env: JNIEnv,
        _this: JClass,
        input: JString,
        viewport_width: f64,
        fragment: JString,
    ) -> f64 {
        let run = AssertUnwindSafe(|| {
            let s = unsafe { get_string(env, input) }?;
            let f = unsafe { get_string(env, fragment) }?;
            super::layout_anchor_y(&s, viewport_width, &f)
        });
        catch_unwind(run).unwrap_or(None).unwrap_or(-1.0)
    }

    #[export_name = "Java_org_kimia_browser_core_KimiaCore_layoutPaintListFragNative"]
    pub extern "C" fn layout_paint_list_frag(
        env: JNIEnv,
        _this: JClass,
        input: JString,
        viewport_width: f64,
        fragment: JString,
    ) -> JString {
        let run = AssertUnwindSafe(|| {
            let s = unsafe { get_string(env, input) }?;
            let f = unsafe { get_string(env, fragment) };
            let out =
                super::layout_paint_list_fragment(&s, viewport_width, f.as_deref())?;
            Some(unsafe { new_string(env, &out) })
        });
        catch_unwind(run).unwrap_or(None).unwrap_or(std::ptr::null_mut())
    }

    #[export_name = "Java_org_kimia_browser_core_KimiaCore_trustDecisionNative"]
    pub extern "C" fn trust_decision(env: JNIEnv, _this: JClass, input: JString) -> i32 {
        let run = AssertUnwindSafe(|| {
            let s = unsafe { get_string(env, input) }?;
            Some(super::trust_decision(&s))
        });
        catch_unwind(run).unwrap_or(None).unwrap_or(2)
    }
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

    fn call2(
        f: extern "C" fn(*const c_char, *const c_char) -> *mut c_char,
        a: &str,
        b: &str,
    ) -> Option<String> {
        let ca = CString::new(a).unwrap();
        let cb = CString::new(b).unwrap();
        let out = f(ca.as_ptr(), cb.as_ptr());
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
        assert_eq!(
            call1(kimia_url_unicode_host, "https://xn--bcher-kva.example/").as_deref(),
            Some("bücher.example")
        );
        assert_eq!(
            call1(kimia_url_unicode_host, "https://Sub.Example.ORG/p").as_deref(),
            Some("sub.example.org")
        );
        assert_eq!(call1(kimia_url_unicode_host, "not a url"), None);
        assert_eq!(
            call2(kimia_url_resolve, "https://example.com/a/b", "next").as_deref(),
            Some("https://example.com/a/next")
        );
        assert_eq!(
            call2(kimia_url_resolve, "https://example.com/a/b", "/root").as_deref(),
            Some("https://example.com/root")
        );
        assert_eq!(
            call2(kimia_url_resolve, "https://example.com/a/b", "//other.com/x").as_deref(),
            Some("https://other.com/x")
        );
        assert_eq!(
            call2(kimia_url_resolve, "https://example.com/a/b", "#frag").as_deref(),
            Some("https://example.com/a/b#frag")
        );
        assert_eq!(call2(kimia_url_resolve, "not a base", "/x"), None);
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

    #[test]
    fn paint_frag_applies_target_styles() {
        let html = "<style>#sec:target{background:#ff0000}</style><p id=\"sec\">words</p>";
        let cs = CString::new(html).unwrap();
        let frag = CString::new("sec").unwrap();
        let out = kimia_layout_paint_frag(cs.as_ptr(), 800.0, frag.as_ptr());
        assert!(!out.is_null());
        let text = unsafe { CStr::from_ptr(out) }.to_str().unwrap().to_string();
        assert!(text.contains("FF0000FF"), ":target fill missing: {text}");
        // Without the fragment the rule does not apply.
        let plain = kimia_layout_paint(cs.as_ptr(), 800.0);
        let ptext = unsafe { CStr::from_ptr(plain) }.to_str().unwrap().to_string();
        assert!(!ptext.contains("FF0000FF"), "unexpected target fill: {ptext}");
    }

    #[test]
    fn layout_paint_encodes_fills_and_text() {
        let html = "<p style=\"background: #ff0000\">Hi <b>there</b></p>";
        let cs = CString::new(html).unwrap();
        let out = kimia_layout_paint(cs.as_ptr(), 800.0);
        assert!(!out.is_null());
        let text = unsafe { CStr::from_ptr(out) }.to_str().unwrap().to_string();
        assert!(text.contains("FF0000"), "fill color missing: {text}");
        assert!(text.lines().any(|l| l.starts_with("T ") && l.contains("Hi")), "text Hi missing: {text}");
        assert!(text.lines().any(|l| l.starts_with("T ") && l.contains("there")), "text there missing");
        let cs2 = CString::new("<img src=\"pic.png\" alt=\"x\">").unwrap();
        let img_ptr = kimia_layout_paint(cs2.as_ptr(), 800.0);
        assert!(!img_ptr.is_null());
        let img = unsafe { CStr::from_ptr(img_ptr) }.to_str().unwrap().to_string();
        assert!(
            img.lines().any(|l| l.starts_with("I ") && l.contains("pic.png")),
            "image line missing: {img}"
        );
        let bold = unsafe {
            CStr::from_ptr(kimia_layout_paint(
                CString::new("<b>heavy</b>").unwrap().as_ptr(),
                800.0,
            ))
        }
        .to_str()
        .unwrap()
        .to_string();
        assert!(
            bold.lines().any(|l| l.starts_with("T ") && l.contains(":700") && l.contains("heavy")),
            "bold encoding missing: {bold}"
        );
        // Anchor Y: element with matching id.
        let html2 = CString::new("<div style=\"height:100px\"></div><p id=\"target\">here</p>").unwrap();
        let frag = CString::new("target").unwrap();
        let y = kimia_layout_anchor(html2.as_ptr(), 800.0, frag.as_ptr());
        assert!(y > 90.0 && y < 130.0, "anchor y after 100px div: {y}");
        // Unknown fragment, empty fragment, <a name>.
        let nope = CString::new("nope").unwrap();
        assert_eq!(kimia_layout_anchor(html2.as_ptr(), 800.0, nope.as_ptr()), -1.0);
        let empty = CString::new("").unwrap();
        assert_eq!(kimia_layout_anchor(html2.as_ptr(), 800.0, empty.as_ptr()), 0.0);
        let named = CString::new("<div style=\"height:50px\"></div><a name=\"sec\">x</a>").unwrap();
        let sec = CString::new("sec").unwrap();
        let y2 = kimia_layout_anchor(named.as_ptr(), 800.0, sec.as_ptr());
        assert!(y2 > 40.0 && y2 < 80.0, "a[name] y: {y2}");
        assert!(kimia_layout_paint(cs.as_ptr(), 0.0).is_null(), "zero width must fail");
        assert!(kimia_layout_paint(std::ptr::null(), 800.0).is_null(), "null must fail");
    }
}
