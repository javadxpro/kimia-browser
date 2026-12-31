package org.kimia.browser.core

/**
 * Bridge to the KIMIA core native library (`libkimia_ffi.so`),
 * built from `kimia-core/crates/kimia-ffi` in CI and packaged
 * under `jniLibs/` (arm64-v8a + x86_64).
 *
 * The library is loaded once (guarded); every failure degrades
 * quietly (null / deny) so local builds without the Rust
 * toolchain keep working. Wrappers never throw.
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

    // ---- JNI entry points (implemented in Rust) ----

    @JvmStatic
    external fun coreVersionNative(): String?

    @JvmStatic
    external fun urlNormalizeNative(input: String): String?

    @JvmStatic
    external fun urlHostNative(input: String): String?

    @JvmStatic
    external fun htmlTextNative(html: String): String?

    @JvmStatic
    external fun htmlTitleNative(html: String): String?

    @JvmStatic
    external fun trustDecisionNative(url: String): Int

    // ---- Safe wrappers (never throw; null/deny on any failure) ----

    fun coreVersion(): String? =
        if (!isAvailable) null else try { coreVersionNative() } catch (t: Throwable) { null }

    fun urlNormalize(input: String): String? =
        if (!isAvailable) null else try { urlNormalizeNative(input) } catch (t: Throwable) { null }

    fun urlHost(input: String): String? =
        if (!isAvailable) null else try { urlHostNative(input) } catch (t: Throwable) { null }

    fun htmlText(html: String): String? =
        if (!isAvailable) null else try { htmlTextNative(html) } catch (t: Throwable) { null }

    fun htmlTitle(html: String): String? =
        if (!isAvailable) null else try { htmlTitleNative(html) } catch (t: Throwable) { null }

    /** 0 = allow, 1 = ask the user, 2 = deny (fail closed). */
    fun trustDecision(url: String): Int =
        if (!isAvailable) 2 else try { trustDecisionNative(url) } catch (t: Throwable) { 2 }
}
