# KIMIA Core

The KIMIA rendering/navigation core, written from scratch in Rust.
This workspace is deliberately **independent of the Android app and the
Flutter module**: it builds and tests standalone in CI
(`Build KIMIA Core` workflow) and does not change the APK until a later
phase wires it in through JNI.

## Why from scratch, and why Rust

A full browser engine is a multi-thousand-engineer, multi-decade effort
and is not on the table — and borrowing from existing engines is out of
bounds by policy in any case (see PROVENANCE.md: this code is clean-room,
written directly from the public specifications). KIMIA instead grows layer by
layer from the parsing primitives — the same order a real engine is built
in — each layer only depending on the ones below it:

```
kimia-layout  ← CSS subset + block/inline layout + paint list
kimia-net     ← HTTP/1.1 + TLS 1.3 client (site-trust policy on every hop)
kimia-dom     ← tree construction (insertion modes, arena tree)
kimia-html    ← tokenizer (incl. RAWTEXT/RCDATA states)
kimia-url     ← WHATWG URL parser
kimia-security← site-trust policy (default-ask for unknown sites)
```

Rust for the core: memory safety without GC pauses (important on the
low-end devices KIMIA targets), zero-cost FFI to Kotlin via JNI when the
time comes, and no runtime on the parsing hot paths.

## Layout

| Crate | Contents |
|---|---|
| `crates/kimia-url` | WHATWG URL Standard parser: scheme/authority/host/port, domain/IPv4/IPv6/opaque hosts, UTS #46 domain-to-ASCII with the full IdnaMappingTable, NFC normalization, IDNA2008 validity incl. bidi (RFC 5893) and CONTEXTJ/CONTEXTO rules, and RFC 3492 punycode, WHATWG percent-encode sets, dot-segment normalization, serialization, relative resolution |
| `crates/kimia-html` | WHATWG HTML tokenizer (subset): data/tag/attribute states, comments, doctype, the full named character-reference table (2231 entries, longest-match) plus numeric references, RAWTEXT/RCDATA/plaintext |
| `crates/kimia-dom` | Tree construction (subset): before-html/before-head/in-head/after-head/in-body/table modes (in-table, in-caption, in-column-group, in-table-body, in-row, in-cell) with foster parenting, template contents fragments, frameset/select modes, foreign-content subset (adjusted SVG/MathML names, integration points, breakout tags), adoption-agency algorithm with active-formatting-elements reconstruction, implied elements, auto-closing rules, document queries |
| `crates/kimia-security` | Site-trust policy: curated trusted domains (HTTPS fast path), user allow/block lists, ask-by-default for unknown sites, popup and cross-domain-redirect guards |
| `crates/kimia-net` | HTTP/1.1 client with the site-trust policy enforced on every hop: asks on unknown sites, refuses TLS downgrades, follows redirects with method rewriting, chunked/Content-Length bodies, gzip/deflate decoding, RFC 6265 cookie jar; plus a from-scratch TLS 1.3 client (`tls.rs`): clean-room ChaCha20-Poly1305 cipher suite with X25519 key exchange, SHA-256/HKDF key schedule, one HelloRetryRequest, and X.509 chain validation (`certs.rs`: RSA PKCS#1/PSS, ECDSA P-256/P-384, name/CA/validity/hostname checks) against caller-provided trust anchors. `TcpTransport::with_tls_roots()` enables HTTPS; without roots it fails loudly with `TlsUnavailable` — never a silent downgrade |
| `crates/kimia-layout` | Block/inline layout (subset): CSS cascade (combinators, structural pseudo-classes, `@media`), UA defaults, margin collapsing (sibling + parent/child), floats with line shortening and `clear`, relative/absolute/fixed positioning, table grid layout, fixed-metric text wrapping, replaced-element sizing, paint-op list |

## Current gaps (next milestones, in order)

1. Harden the experimental Rust-engine rendering path (settings
   toggle, off-thread layout, scrollable; WebView still loads
   pages in the background): clickable links, image placeholders,
   scroll-position preservation across re-renders, text scaling.
   *(Done — links carry `href` paint areas including block-level
   anchors; taps resolve against the page URL in Kotlin.)*
2. Grow the native surface adopted by the Kotlin app beyond URL
   normalization, site-trust decisions and reader titles (done):
   native-first Unicode host extraction for display is done
   (punycode labels decode in `kimia-url`; `displayHost` prefers
   it). Next: history/bookmark URL canonicalization consistency,
   and eventually rendering pages with the Rust layout engine
   behind the JNI bridge.

## Build & test

```sh
cd kimia-core
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

No external dependencies by design — everything here is `std`-only, so the
core stays auditable and builds anywhere a Rust toolchain does.
