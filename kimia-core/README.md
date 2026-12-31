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
kimia-net?    (later: HTTP client, TLS policy, caching)
kimia-dom     (later: tree construction over the tokenizer)
kimia-html    ← tokenizer (this milestone)
kimia-url     ← WHATWG URL parser (this milestone)
```

Rust for the core: memory safety without GC pauses (important on the
low-end devices KIMIA targets), zero-cost FFI to Kotlin via JNI when the
time comes, and no runtime on the parsing hot paths.

## Layout

| Crate | Contents |
|---|---|
| `crates/kimia-url` | WHATWG URL Standard parser: scheme/authority/host/port, domain/IPv4/IPv6/opaque hosts, dot-segment normalization, serialization, relative resolution |
| `crates/kimia-html` | WHATWG HTML tokenizer (subset): data/tag/attribute states, comments, doctype, character references |

## Current gaps (next milestones, in order)

1. `kimia-url`: full IDNA, path/query percent-encode sets, `file:` drive letters.
2. `kimia-html`: RAWTEXT/RCDATA/script-data states, CDATA, full named-reference table (~2200 entries).
3. `crates/kimia-dom`: tree construction (in-body insertion modes), producing a DOM tree.
4. Layout/paint: a first block layout pass (no JS engine — scripting is a
   much later, separate decision; KIMIA renders static content safely first).
5. `kimia-net`: HTTP/1.1 client with the browser's security policy
   (no silent TLS downgrade, certificate errors are hard failures).
6. JNI bridge into the Kotlin shell behind the existing `BrowserEngine`
   seam, as an optional engine next to WebView.

## Build & test

```sh
cd kimia-core
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

No external dependencies by design — everything here is `std`-only, so the
core stays auditable and builds anywhere a Rust toolchain does.
