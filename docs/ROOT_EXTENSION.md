# KIMIA Browser — Advanced Root Extension

The Root Extension adds optional, modular Android root capabilities to KIMIA
Browser under **Settings → Advanced → Root Extensions**. It is designed so
that the browser is fully functional with no root at all: every feature is
off by default, every module is authorized individually, and unsupported
capabilities are reported accurately instead of failing silently.

## Architecture

```
┌──────────────────────────────────────────────────────────────┐
│ UI (Compose)  ui/root/RootScreens*.kt, RootViewModel          │
│   12 pages: Dashboard, Network, Privacy, Certificates,        │
│   Downloads, Backup, Permissions, Process, System,            │
│   Automation, Diagnostics, History                            │
├──────────────────────────────────────────────────────────────┤
│ RootEngine (root/RootEngine.kt)                               │
│   - authorization gates (master switch + per-module)          │
│   - operation logging, rollback records, module operations    │
├──────────────────────────────────────────────────────────────┤
│ RootShell (root/RootShell.kt)                                 │
│   - the only place that spawns processes; timeout + bounded   │
│     output; su discovery; always reaps processes              │
├──────────────────────────────────────────────────────────────┤
│ Pure-Kotlin core (core/root/) — unit-testable on JVM          │
│   RootValidator · RootCommands (registry) · HostsEngine       │
│   NetworkRules · CertificateCore · RootBackupCore             │
│   AutomationCore · CompatibilityCore · RootConfig             │
└──────────────────────────────────────────────────────────────┘
```

### Security boundary

- **No free-form shell.** Commands exist only as registry entries in
  `RootCommands`. There is no API anywhere in the app that executes an
  arbitrary string under `su`.
- **Validated arguments.** Every interpolated value passes `RootValidator`
  (domains, IPs, ports, properties, paths, hashes, …). Validators reject
  shell metacharacters (`; & | $ \` \n ' " …`), quotes and traversal, so a
  validated argument cannot change a command's structure. Path arguments are
  additionally single-quoted (safe because `'` itself is forbidden).
- **No WebView access.** The extension registers no JavaScript bridge and no
  exported components accept commands. The only entry points are explicit
  taps in Settings, plus the boot/alarm receivers which take no input and
  re-run the same gated operations.
- **Authorization in layers.** Master enable switch → per-module
  authorization → root grant from the su manager. Destructive operations ask
  for confirmation (configurable). Revoking a module blocks it immediately.
- **Scripts are hash-pinned.** A script can only run if the user picked it,
  it was copied into `/data/local/tmp/kimia/scripts`, its SHA-256 was
  recorded, and the hash still matches at execution time. Downloaded or
  web-suggested scripts are never executed.
- **TLS is never weakened.** Certificate installation requires viewing the
  fingerprint + trust warning and confirming; the extension never disables
  TLS validation and never bypasses pinning.
- **Auditable.** Every operation is appended to a local JSON-lines log
  (Operation History screen). Reversible changes push rollback records that
  appear on the Dashboard.

### Modules

| Module | What it really does | Needs root? |
|---|---|---|
| Dashboard | Live capability snapshot, rollback list | No (status only) |
| Network Engine | System `/etc/hosts` blocking (backup → install → verify, marker-aware regeneration), firewall IP/domain rules (`iptables`/`ip6tables` by address family), DNS properties, system proxy, connection counts, list import/export | Yes (hosts/firewall/DNS/proxy); read-only parts no |
| Privacy Engine | File-level cleanup of KIMIA-owned cache/WebView/download-temp dirs, secure-delete (overwrite+unlink) restricted to KIMIA files, system CA store status. WebView cookies/history use the existing WebView APIs | Cleanup works without root for own files; root widens coverage |
| Certificate Manager | Parse PEM/DER, show subject/issuer/validity/SHA-1+SHA-256, install to `/system/etc/security/cacerts/<hash>.0` (with remount + trust warning), remove, back up | Yes |
| Download Engine | SHA-256 verify, `chmod 644`, controlled copy into `Download/KIMIA`, stale `.part` cleanup (existing download manager untouched) | Mostly no; root path for protected locations |
| Backup & Restore | ZIP backups with signed manifest (per-file SHA-256 + manifest digest), optional AES-256-GCM encryption with a device Keystore key, selective restore with integrity verification and mandatory overwrite confirmation. Browser sections reuse the existing `BackupManager` import | Database copy uses root when granted; JSON sections always work |
| Permission Manager | Master switch, `su -c id` request (only on tap), per-module authorization, logging/encryption/confirmation toggles | — |
| Process Manager | Own-process and child-process snapshots (`/proc`), performance profiles (renice + optional `taskset` affinity) applied **only to KIMIA's own pid**, controlled browser restart | Yes for renice/taskset/restart |
| System Manager | `getprop` inspection, allowlisted `setprop` (`net.dns1/2`, `debug.layout`, `debug.network`, `persist.sys.timezone`) with rollback, SELinux/kernel/service inspection (read-only, never weakened), hash-pinned script execution, Magisk `service.d` boot task | Read-only no; changes yes |
| Automation Engine | Independent rules (hosts update, cleanup, backup, network sync, diagnostics) with boot/daily/weekly schedules, root/Wi-Fi conditions, execution history. Inexact `AlarmManager` + boot receiver; no service, no polling | Per-rule |
| Diagnostics | One-screen capability report (implementation, versions, SELinux, per-module support + reasons), copyable | No |
| Operation History | Local audit log of every gated operation | No |

### Capability detection

`RootCapabilityManager` probes passively first (su binary locations,
Magisk/SuperSU/Lineage packages, tool availability, `/proc/version`,
`getenforce`, CA store readability) and only runs `su -c id` when the user
taps **Request root** or an authorized operation needs it. `CompatibilityCore`
maps the facts to a per-module report: `SUPPORTED`, `UNSUPPORTED`,
`PERMISSION_REQUIRED`, `PARTIAL` or `ERROR`, each with a human-readable
reason shown in the UI.

Supported root implementations: Magisk (app or `su` binary), LineageOS su,
SuperSU/legacy `su`, and generic `su` binaries in the standard locations.
Firewall support is detected per binary (`iptables`, `ip6tables`, `nft`
presence) — the extension never assumes a mechanism exists.

## Configuration & data

- Root config, automation rules, network state (hosts backup path, applied
  firewall rules, previous DNS/proxy values) and rollback records live in a
  separate DataStore (`kimia_root`), independent of browser settings.
- Operation log: `files/root_operations.jsonl` (local only, clearable).
- Backups: `files/root_backups/kimia-root-backup-<stamp>.zip|.enc`.
- Encrypted backups use AES-256-GCM with a non-exportable Android Keystore
  key (`kimia_root_backup_key`): they can only be restored on the same
  device, by design.

## Android compatibility

- Min SDK 26 (Android 8.0) — same as the browser. SELinux status is read,
  never changed. `/system` remounts are always paired with a return to
  read-only. On devices where `/system` cannot be remounted (most modern
  AVB devices), system-certificate installation reports *unsupported*
  honestly and suggests a Magisk trust module instead.
- No additional permissions beyond `RECEIVE_BOOT_COMPLETED` (automation).
  No foreground service is added; the existing download service is untouched.

## Known limitations

- Firewall domain blocking resolves IPs at apply time; CDNs/rotating IPs
  need periodic re-application (use the *Network sync* automation rule).
- CDNs that serve from the same IP as legitimate content cannot be split by
  IP firewalling; prefer hosts blocking for those.
- System CA installation needs a writable/remountable `/system` or a Magisk
  module environment; on locked AVB devices it reports unsupported.
- Database restore replaces `kimia.db` atomically and applies on next app
  start (Room holds the live file); the UI says so before confirming.
- Encrypted backups are device-bound (Keystore key never leaves hardware).

## Testing

- **Standalone JVM (no SDK):** `tests/run-core-tests.sh` compiles the pure
  core plus `tests/CoreTests.kt` (browser) and `tests/RootCoreTests.kt`
  (root: validator, registry injection resistance, hosts engine, network
  planning, certificate parsing against a real PEM, backup manifest
  integrity/tamper detection, automation due-logic, compatibility matrix,
  config round-trips).
- **Gradle:** `app/src/test/.../RootCoreUnitTest.kt` mirrors the critical
  checks; CI runs `./gradlew testDebugUnitTest assembleDebug`.
- **On-device (manual):** the Diagnostics screen is the smoke test — with
  no root it must report `UNSUPPORTED` per module while the browser keeps
  working; with Magisk it must report support per the matrix above. Denied/
  revoked grants must surface `PERMISSION_REQUIRED`, never a crash.

## Rollback coverage

Hosts install (restore backup), firewall rules (delete rule), DNS (restore
previous property), proxy (restore previous), certificate install
(remove + remount read-only), `setprop` (restore old value), boot task
(remove file), performance profile (neutral renice/affinity). Rollback
records are capped at 20, listed on the Dashboard, and executed through the
same validated registry.
