# KIMIA Browser

A powerful, modern, independent Android web browser built with **Kotlin**,
**Jetpack Compose**, **Android WebView**, **Room**, **DataStore** and
**Android Keystore**. No accounts, no cloud sync, no telemetry infrastructure,
and no dependency on any external VPN application.

> KIMIA Browser is fully independent. It does not integrate BPAK VPN, VPN
> services, Domain Split Tunneling, or external VPN management of any kind.

## Features

- **Modern browser UI** — customizable homepage (frequent/recent/bookmarks/
  downloads, optional background image), omnibox with history/bookmark/search
  suggestions and engine suggestions, top or bottom toolbar, configurable
  toolbar buttons, light/dark/system themes with 8 accent colors, pull-to-
  refresh, full-screen & immersive modes, responsive layouts.
- **Advanced tabs** — unlimited logical tabs (WebView budget enforced),
  groups (create/rename/delete/move), pin, duplicate, reopen closed,
  close all/others, tab search, previews, private tabs, session restore,
  automatic suspension of idle tabs, background-loading policies.
- **Privacy Center** — private browsing, clear history/cookies/cache/form
  data/download & search history (by time range), per-site permission
  management (camera, microphone, location), pop-up blocking, third-party
  cookie controls, Do Not Track, HTTPS-Only mode, secure-connection
  indicators, and strict SSL handling: **certificate errors are never
  bypassed** (there is no "proceed anyway" button).
- **Website & content controls** — per-site and global JavaScript, cookies,
  images, autoplay, pop-ups, desktop/mobile mode, custom user-agent, zoom,
  font size, WebRTC and clipboard policies, file uploads, external-app link
  handling (ask/always/block). Site settings override global settings.
- **Download manager** — queue with progress, pause/resume (HTTP Range),
  cancel, retry, notifications via a foreground service, duplicate-filename
  handling, storage pre-flight checks, open/share/delete, custom SAF folder.
- **Bookmarks** — folders (nested), move between folders, search, sort,
  HTML import/export (NETSCAPE format), backup/restore.
- **History** — grouped by day, search, statistics (visits, unique sites),
  multi-select delete, clear by time range, recently-closed list.
- **Reader mode** — article extraction (heuristic, see Limitations),
  font size/line spacing, light/dark/sepia themes, save for offline reading.
- **Translation** — provider-independent design (MyMemory + self-hostable
  LibreTranslate), source-language detection (incl. Persian/Arabic-script
  disambiguation), history, copy results. Requires internet (documented in-app).
- **QR tools** — scanner (camera permission requested only when scanning),
  QR generation for URLs/text/Wi-Fi, share/copy/open actions per payload type.
- **Content blocking** — built-in ad/tracker hosts, custom domain/token
  rules, EasyList-style list updates from configurable URLs, per-site
  allowlist, statistics. Uses WebView's `shouldInterceptRequest` only.
- **Search** — 7 built-in engines (Google, DuckDuckGo, Brave, Bing, Yandex,
  Startpage, Mojeek) plus unlimited custom `{query}` templates, suggestions,
  search history, search-by-image via engine links.
- **Backup** — local JSON export/import (settings, bookmarks, history,
  engines, tab groups) with optional **device-key encryption** (Android
  Keystore AES-GCM), database integrity check, storage usage.
- **Accessibility** — TalkBack labels, scalable text, high contrast, large
  touch targets, reduced animations, external-keyboard shortcuts
  (Ctrl+T/W/L/R, Alt+arrows), full **RTL** support, **English + Persian (فارسی)**.
- **Performance** — one WebView per active tab with a configurable budget,
  idle-tab suspension, thumbnail capture, lazy lists, flow-based repositories.

All 14 settings sections (General, Appearance, Search, Tabs, Privacy,
Security, Website Settings, Downloads, Reading, Translation, Content
Protection, Accessibility, Storage, About) are fully wired to behavior —
there are no decorative settings. A reset-to-defaults option is provided.

- **Advanced Root Extension (optional)** — Settings → Advanced → Root
  Extensions: capability detection (Magisk/generic su, SELinux, kernel,
  firewall), system-wide hosts blocking, firewall IP rules, DNS/proxy
  control, certificate manager, root-assisted encrypted backups, process
  profiles, system inspection and per-rule automation. Root is off until
  you enable it, every module is authorized separately, commands exist only
  as a validated registry (no free-form shell, no WebView access), changes
  are logged and reversible, and the browser works normally without root.
  Details: [`docs/ROOT_EXTENSION.md`](docs/ROOT_EXTENSION.md).

## Building

Requirements: JDK 17, Android SDK 35, Gradle 8.7 (wrapper included).

```bash
./gradlew assembleDebug
# APK: app/build/outputs/apk/debug/app-debug.apk
```

Open the project in Android Studio ( Ladybug or newer ) and run the `app`
configuration to develop on a device/emulator.

## Architecture

```
app/src/main/java/org/kimia/browser/
├── core/            Pure-Kotlin engine (no Android types — JVM-testable)
│   ├── json/        Dependency-free JSON parser/writer
│   ├── url/         URL parsing, normalization, safety, omnibox logic
│   ├── search/      Engine profiles + suggestion parsers
│   ├── tabs/        TabManager state machine + session serialization
│   ├── model/       Room entities
│   ├── bookmarks/   Tree + NETSCAPE HTML import/export
│   ├── history/     Grouping/statistics/time ranges
│   ├── blocker/     Ad/tracker engine (WebView interception)
│   ├── reader/      Article extraction
│   ├── translate/   Language detection + provider request/response logic
│   ├── settings/    Typed BrowserSettings model (JSON round-trip)
│   ├── backup/      Versioned backup format
│   ├── qr/          Payload classification/generation helpers
│   └── download/    Filename/MIME/progress domain logic
├── data/
│   ├── db/          Room database + DAOs
│   ├── prefs/       DataStore settings store
│   └── repo/        Repository layer (Flows)
├── web/             WebHost, WebViewClient/ChromeClient, permissions
├── download/        DownloadEngine + foreground DownloadService
├── ui/              Compose screens (browser, tabs, settings, …)
│   └── browser/     BrowserViewModel — central state holder
├── util/            Intents, Keystore-backed SecureStore
├── MainActivity.kt  Single activity, intents, locale, PiP
└── KimiaApplication.kt  DI-light app object
```

## Platform limitations (honest list)

- **Content blocking** uses `WebViewClient.shouldInterceptRequest`. It is
  not equivalent to a full browser-grade network filter (no cosmetic
  filtering/scriptlets, no effect on other apps, no VPN/proxy interception).
  Encrypted traffic is never intercepted outside WebView APIs.
- **Reader mode** is heuristic. Pages that render text as images/canvas, or
  require interaction, may not extract. The UI says so instead of failing silently.
- **Translation** requires an internet connection and an external provider.
  No translation model is bundled. LibreTranslate can be self-hosted.
- **Private tabs**: stock WebView cannot fully isolate every storage type
  per-tab. KIMIA disables DOM storage/database for private tabs, never
  persists them to history/session, and discards temporary data — but the
  platform limitation is documented in the Privacy Center.
- **Third-party cookies**: WebView exposes one global switch; KIMIA combines
  it with the setting (allow/block-all/block-third-party).
- **WebRTC/clipboard policies** have no WebView API, so they are enforced
  with page-level JavaScript shims.
- **Site notifications**: stock WebView has no permission-prompt API for the
  Web Notifications API; the per-site preference is stored and informational.
- **Downloads**: pause/resume relies on HTTP Range support; servers that
  ignore ranges cause a restart of that file. DRM-protected media is never
  extracted or downloaded.
- **Picture-in-picture / background audio** depend on the website and
  Android version.

## Testing

- Pure-Kotlin core tests (89 browser assertions + 186 root-extension
  assertions): `tests/CoreTests.kt`, `tests/RootCoreTests.kt`
  ```bash
  ./tests/run-core-tests.sh   # requires kotlinc on PATH
  ```
- JUnit unit tests mirroring the core suites: `app/src/test/.../CoreUnitTest.kt`,
  `app/src/test/.../RootCoreUnitTest.kt`
  ```bash
  ./gradlew testDebugUnitTest
  ```
- Instrumented smoke test: `app/src/androidTest/.../MainActivityTest.kt`
  ```bash
  ./gradlew connectedDebugAndroidTest
  ```

## Privacy design

- No accounts, no sync, no analytics endpoints in the app.
- Search suggestions (when enabled) go directly to the chosen search engine.
- Encrypted backups use an AES-256-GCM key held in the Android Keystore;
  such backups can only be restored on the same device.
- Auto-backup rules exclude WebView storage and caches.

- Root operations (when the optional Root Extension is enabled) are
  validated against a strict registry, never reachable from web content,
  and written to a local audit log that never leaves the device.

## KIMIA Core (Rust)

A clean-room rendering/network core written from scratch in Rust lives in
`kimia-core/` (zero external dependencies; see `kimia-core/PROVENANCE.md`).
It ships as a native library (`libkimia_ffi.so`) built in CI and loaded
guardedly by `org.kimia.browser.core.KimiaCore`; the JNI bridge is being
wired in behind the existing engine seam, next to WebView.

## License

AndroidX / Jetpack Compose / Room / DataStore / Coroutines under Apache-2.0;
ZXing under Apache-2.0. See `app/src/main/java` package headers and upstream
project pages for component licenses.
