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

    external fun urlUnicodeHostNative(input: String): String?

    external fun urlResolveNative(base: String, href: String): String?

    @JvmStatic
    external fun htmlTextNative(html: String): String?

    @JvmStatic
    external fun htmlTitleNative(html: String): String?

    @JvmStatic
    external fun trustDecisionNative(url: String): Int

    @JvmStatic
    external fun layoutPaintListNative(html: String, viewportWidth: Double): String?

    @JvmStatic
    external fun layoutPaintListFragNative(
        html: String,
        viewportWidth: Double,
        fragment: String,
    ): String?

    external fun layoutAnchorYNative(html: String, viewportWidth: Double, fragment: String): Double

    // ---- Safe wrappers (never throw; null/deny on any failure) ----

    fun coreVersion(): String? =
        if (!isAvailable) null else try { coreVersionNative() } catch (t: Throwable) { null }

    fun urlNormalize(input: String): String? =
        if (!isAvailable) null else try { urlNormalizeNative(input) } catch (t: Throwable) { null }

    fun urlHost(input: String): String? =
        if (!isAvailable) null else try { urlHostNative(input) } catch (t: Throwable) { null }

    /** Unicode display host (punycode decoded), or null. */
    fun urlUnicodeHost(input: String): String? =
        if (!isAvailable) null else try { urlUnicodeHostNative(input) } catch (t: Throwable) { null }

    /** WHATWG resolution of [href] against [base], or null. */
    fun urlResolve(base: String, href: String): String? =
        if (!isAvailable) null else try { urlResolveNative(base, href) } catch (t: Throwable) { null }

    fun htmlText(html: String): String? =
        if (!isAvailable) null else try { htmlTextNative(html) } catch (t: Throwable) { null }

    fun htmlTitle(html: String): String? =
        if (!isAvailable) null else try { htmlTitleNative(html) } catch (t: Throwable) { null }

    /**
     * Lays out [html] with the Rust engine at [viewportWidth]
     * CSS px and returns the encoded paint list (one op per
     * line: `F x y w h RRGGBB` / `T x y font RRGGBB text`), or
     * null when the native core is unavailable.
     */
    fun layoutPaintList(
        html: String,
        viewportWidth: Double,
        fragment: String? = null,
    ): String? {
        if (!isAvailable) return null
        if (!fragment.isNullOrEmpty()) {
            try {
                return layoutPaintListFragNative(html, viewportWidth, fragment)
            } catch (t: Throwable) {
                // Older core without the fragment entry point:
                // fall through to the plain paint list.
            }
        }
        return try { layoutPaintListNative(html, viewportWidth) } catch (t: Throwable) { null }
    }

    /**
     * CSS-px Y of the element matching [fragment] (with or
     * without `#`), or null when missing/unavailable.
     */
    fun layoutAnchorY(html: String, viewportWidth: Double, fragment: String): Double? {
        if (!isAvailable) return null
        return try {
            val y = layoutAnchorYNative(html, viewportWidth, fragment)
            if (y >= 0.0) y else null
        } catch (t: Throwable) {
            null
        }
    }

    /** 0 = allow, 1 = ask the user, 2 = deny (fail closed). */
    fun trustDecision(url: String): Int =
        if (!isAvailable) 2 else try { trustDecisionNative(url) } catch (t: Throwable) { 2 }
}
