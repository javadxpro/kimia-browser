# KIMIA Core — Provenance and Clean-Room Policy

KIMIA's core (`crates/kimia-*`) is written **clean-room, from scratch**.
Not one line is copied, ported, or adapted from any existing browser
engine's source code — including Chromium/Blink, Gecko, WebKit, Servo,
or any other rendering engine. This is a hard project rule, enforced in
CI (see below), not a guideline.

## What "clean-room" means here

- **Allowed inputs:** public, implementation-neutral specifications and
  standards — the WHATWG URL and HTML Standards, IETF RFCs (HTTP, TLS,
  DNS), Unicode data files, and general language/library documentation.
- **Forbidden inputs:** the source code of any browser engine; reading
  engine code to guide an implementation; copied snippets, identifiers,
  comments, or file layouts from engine codebases; "porting" patches.
- **Method:** for each feature, read the relevant standard's algorithm,
  then implement it independently in our own structure and naming.
  Tests are derived from the standard's own examples plus our own cases.

## Enforcement

CI (`Build KIMIA Core` workflow) runs a scan over this whole directory
(except this file, which has to name the forbidden engines to ban them):

```sh
grep -rinE "chromium|blink|webkit|gecko|servo" kimia-core
```

Any hit fails the build. The scan covers sources, manifests, comments,
and docs, so the rule cannot silently regress. (The Android app package
name `org.kimia.browser` and the platform's own `android.webkit.*` API
package are outside this directory and outside this policy's scope:
they are the host platform's public API names, not engine code. No
engine code — from any project — is vendored anywhere in this
repository; the app currently calls the operating system's WebView as
an external runtime library until the KIMIA core replaces it.)

## Dependencies

`kimia-core` has **zero external dependencies** by design: everything is
Rust `std` only, so there is no third-party code to audit and the whole
core stays reviewable line by line.

## License

Original work, dual-licensed MIT OR Apache-2.0 (see workspace
manifests).
