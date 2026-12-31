package org.kimia.browser.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test

import org.kimia.browser.core.url.UrlUtils

/**
 * Host JVM test for the JNI bridge. Runs only when the host
 * build of `libkimia_ffi.so` is present on java.library.path
 * (CI places it under app/build/kimia-native); local builds
 * without it skip via [Assume].
 */
class KimiaCoreTest {
    @Test
    fun nativeCoreFunctions() {
        assumeTrue(
            "libkimia_ffi not on java.library.path (local build)",
            KimiaCore.isAvailable,
        )
        assertTrue(KimiaCore.coreVersion()!!.startsWith("kimia-core"))
        assertEquals(
            "http://example.com/b",
            KimiaCore.urlNormalize("HTTP://Example.COM:80/a/../b"),
        )
        assertEquals(
            "sub.example.org",
            KimiaCore.urlHost("https://Sub.Example.ORG:8443/p"),
        )
        assertEquals(0, KimiaCore.trustDecision("https://google.com/"))
        assertEquals(1, KimiaCore.trustDecision("https://unknown-example-site-xyz.com/"))
        assertEquals(2, KimiaCore.trustDecision("https://user:pass@example.com/"))
        val text = KimiaCore.htmlText("<p>Hello <b>World</b></p>")!!
        assertTrue(text.contains("Hello"))
        assertTrue(text.contains("World"))
        assertEquals(
            "My Page",
            KimiaCore.htmlTitle("<title>My Page</title><p>x</p>"),
        )
        // App-path adoption: UrlUtils.normalize prefers the native
        // WHATWG parser when the library is loaded.
        assertEquals(
            "http://example.com/b",
            UrlUtils.normalize("HTTP://Example.COM:80/a/../b"),
        )
    }
}
