package org.kimia.browser.web

import android.net.Uri
import org.kimia.browser.core.KimiaCore
import org.kimia.browser.core.url.UrlUtils

/** Verdict for a main-frame http/https navigation under the site-trust policy. */
enum class TrustVerdict { ALLOW, ASK, DENY }

/** How the user answered a site-trust prompt. */
enum class TrustChoice { ALLOW_ONCE, ALLOW_ALWAYS, BLOCK }

/**
 * Site-trust policy for main-frame navigations.
 *
 * Mirrors the KIMIA core `kimia-security` policy (and defers to it
 * when the native library is loaded): well-known sites over
 * HTTPS and loopback origins load directly; previously approved hosts
 * load; everything else (unknown sites, cleartext, bare IP hosts,
 * punycode lookalikes, non-standard ports) asks the user first, and
 * credentialed URLs are denied outright as a phishing shape. Only
 * http/https navigations are gated; other schemes keep their existing
 * handling elsewhere.
 */
object SiteTrust {

    /** Curated well-known registrable domains (HTTPS only). */
    val TRUSTED_DOMAINS: Set<String> = setOf(
        "google.com", "youtube.com", "github.com", "githubusercontent.com",
        "gitlab.com", "bitbucket.org", "wikipedia.org", "wikimedia.org",
        "archive.org", "microsoft.com", "apple.com", "icloud.com",
        "mozilla.org", "amazon.com", "amazon.co.uk", "bbc.com", "bbc.co.uk",
        "duckduckgo.com", "bing.com", "yahoo.com", "linkedin.com",
        "facebook.com", "instagram.com", "meta.com", "x.com", "twitter.com",
        "reddit.com", "stackoverflow.com", "netflix.com", "spotify.com",
        "telegram.org", "whatsapp.com", "signal.org", "npmjs.com",
        "pypi.org", "rust-lang.org", "gnu.org", "kernel.org", "debian.org",
        "archlinux.org", "ubuntu.com", "digikala.com", "aparat.com",
        "varzesh3.com", "zoomit.ir", "snapp.ir", "torob.com", "divar.ir"
    )

    fun registrableDomain(host: String): String =
        UrlUtils.registrableDomain(host) ?: host.lowercase()

    fun evaluate(url: String, allowedHosts: Set<String>, deniedHosts: Set<String>): TrustVerdict {
        val uri = runCatching { Uri.parse(url) }.getOrNull() ?: return TrustVerdict.ALLOW
        val scheme = uri.scheme?.lowercase() ?: return TrustVerdict.ALLOW
        if (scheme != "http" && scheme != "https") return TrustVerdict.ALLOW
        val host = UrlUtils.hostOf(url)?.lowercase() ?: return TrustVerdict.DENY
        val registrable = registrableDomain(host)
        if (host in deniedHosts || registrable in deniedHosts) return TrustVerdict.DENY
        // Credentialed URLs are a phishing shape; deny even for
        // trusted or previously approved hosts.
        if (!uri.userInfo.isNullOrEmpty()) return TrustVerdict.DENY
        if (host in allowedHosts) return TrustVerdict.ALLOW
        // Default policy (curated trust, loopback/IP/punycode/port
        // shapes) is decided by the Rust `kimia-security` policy
        // when the native core is loaded; the Kotlin rules below
        // mirror it as the fallback for lib-less builds. User
        // lists and the credentialed-URL denial above always win.
        if (KimiaCore.isAvailable) {
            return when (KimiaCore.trustDecision(url)) {
                0 -> TrustVerdict.ALLOW
                1 -> TrustVerdict.ASK
                else -> TrustVerdict.DENY
            }
        }
        if (host == "localhost" || host == "127.0.0.1" || host == "::1") return TrustVerdict.ALLOW
        if (isIpLiteral(host)) return TrustVerdict.ASK
        if (host.split('.').any { it.startsWith("xn--") }) return TrustVerdict.ASK
        val port = uri.port
        if (port != -1 && !((scheme == "https" && port == 443) || (scheme == "http" && port == 80))) {
            return TrustVerdict.ASK
        }
        if (scheme == "https" && registrable in TRUSTED_DOMAINS) return TrustVerdict.ALLOW
        return TrustVerdict.ASK
    }

    private fun isIpLiteral(host: String): Boolean {
        if (host.contains(':')) return true // IPv6 literal (hostOf strips the brackets)
        val parts = host.split('.')
        return parts.size in 1..4 && parts.all { it.isNotEmpty() && it.all(Char::isDigit) }
    }
}
