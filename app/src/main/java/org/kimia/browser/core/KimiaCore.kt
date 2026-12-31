package org.kimia.browser.core

/**
 * Loader for the KIMIA core native library (`libkimia_ffi.so`),
 * built from `kimia-core/crates/kimia-ffi` in CI and packaged
 * under `jniLibs/` (arm64-v8a + x86_64).
 *
 * Phase 2a: presence detection only — the library is loaded once
 * (guarded) and availability is reported to Settings → Advanced.
 * No JNI functions are called yet; marshaling lands in Phase 2b.
 * Any load failure (library absent in local builds without the
 * Rust toolchain) degrades quietly to "not available" and never
 * crashes the app.
 */
object KimiaCore {
    @Volatile
    private var loadTried = false

    @Volatile
    private var loaded = false

    /** Attempts the one-time library load; safe to call repeatedly. */
    @Synchronized
    fun ensureLoaded() {
        if (loadTried) return
        loadTried = true
        loaded = try {
            System.loadLibrary("kimia_ffi")
            true
        } catch (t: Throwable) {
            false
        }
    }

    /** True when the native core library loaded successfully. */
    val isAvailable: Boolean
        get() {
            ensureLoaded()
            return loaded
        }
}
