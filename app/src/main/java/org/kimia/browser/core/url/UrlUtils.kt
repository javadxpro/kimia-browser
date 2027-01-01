package org.kimia.browser.core.url

import org.kimia.browser.core.KimiaCore

/**
 * URL parsing, normalization and safety helpers.
 *
 * Pure Kotlin (no android.net.Uri dependency) so the logic is unit-testable on
 * the JVM. The Android layer maps these results onto WebView calls.
 */
object UrlUtils {

    /** Schemes that are safe to load inside the browser itself. */
    private val SAFE_BROWSER_SCHEMES = setOf("http", "https", "about", "data", "blob", "file")

    /** Schemes that must never be navigated to inside a WebView; they are handed to other apps or blocked. */
    private val EXTERNAL_SCHEMES = setOf(
        "intent", "tel", "sms", "smsto", "mailto", "market", "geo", "magnet",
        "javascript", "vbscript", "ftp", "ftps", "ssh", "sftp", "sip", "sips",
        "facetime", "callto", "skype", "whatsapp", "tg", "fb", "twitter", "spotify"
    )

    private val DOMAIN_REGEX = Regex(
        """^(?:[a-zA-Z0-9\u0600-\u06FF\u0750-\u077F\u08A0-\u08FF\uFB50-\uFDFF\uFE70-\uFEFF-]+\.)+[a-zA-Z\u0600-\u06FF\u0750-\u077F\u08A0-\u08FF\uFB50-\uFDFF\uFE70-\uFEFF]{2,}(?::\d{1,5})?(?:[/?#].*)?$"""
    )

    private val IPV4_REGEX = Regex("""^\d{1,3}(?:\.\d{1,3}){3}(?::\d{1,5})?(?:[/?#].*)?$""")
    private val IPV6_REGEX = Regex("""^\[[0-9a-fA-F:]+\](?::\d{1,5})?(?:[/?#].*)?$""")
    private val LOCALHOST_REGEX = Regex("""^localhost(?::\d{1,5})?(?:[/?#].*)?$""", RegexOption.IGNORE_CASE)

    /** Result of interpreting raw omnibox input. */
    sealed interface InputInterpretation {
        data class Url(val url: String) : InputInterpretation
        data class Search(val query: String) : InputInterpretation
        data class Unsafe(val scheme: String) : InputInterpretation
        object Empty : InputInterpretation
    }

    /**
     * Interprets omnibox input: decides whether it is a URL, a search query or
     * an unsafe scheme. [upgradeToHttps] rewrites http:// to https:// when the
     * "HTTPS preference" setting is on.
     */
    fun interpretInput(raw: String, upgradeToHttps: Boolean = false): InputInterpretation {
        val input = raw.trim()
        if (input.isEmpty()) return InputInterpretation.Empty

        val scheme = schemeOf(input)
        if (scheme != null) {
            val lower = scheme.lowercase()
            if (lower in EXTERNAL_SCHEMES || lower !in SAFE_BROWSER_SCHEMES) {
                return InputInterpretation.Unsafe(lower)
            }
            val normalized = normalize(input)
            return InputInterpretation.Url(if (upgradeToHttps) upgrade(normalized) else normalized)
        }

        if (looksLikeDomain(input)) {
            val withScheme = "https://$input"
            return InputInterpretation.Url(withScheme)
        }

        return InputInterpretation.Search(input)
    }

    /** Extracts the scheme of a URL, or null when there is none. */
    fun schemeOf(url: String): String? {
        val trimmed = url.trim()
        val colon = trimmed.indexOf(':')
        if (colon <= 0) return null
        val candidate = trimmed.substring(0, colon)
        if (!candidate.matches(Regex("""^[a-zA-Z][a-zA-Z0-9+.-]*$"""))) return null
        // "example.com:8080/path" has a colon but is not a scheme.
        if (candidate.contains('.') && !candidate.contains('+') && !candidate.contains('-')) {
            // Could still be a real scheme with a dot (rare); treat dotted
            // prefixes followed by digits as host:port instead.
            val after = trimmed.substring(colon + 1)
            if (after.firstOrNull()?.isDigit() == true) return null
        }
        return candidate
    }

    fun isSafeBrowserScheme(url: String): Boolean {
        val scheme = schemeOf(url)?.lowercase() ?: return false
        return scheme in SAFE_BROWSER_SCHEMES
    }

    fun isExternalScheme(url: String): Boolean {
        val scheme = schemeOf(url)?.lowercase() ?: return false
        return scheme in EXTERNAL_SCHEMES || scheme !in SAFE_BROWSER_SCHEMES
    }

    fun looksLikeDomain(input: String): Boolean {
        val trimmed = input.trim()
        if (trimmed.contains(' ')) return false
        return DOMAIN_REGEX.matches(trimmed) || IPV4_REGEX.matches(trimmed) ||
            IPV6_REGEX.matches(trimmed) || LOCALHOST_REGEX.matches(trimmed)
    }

    /**
     * Normalizes a URL. When the native KIMIA core is loaded, the
     * full WHATWG parser in Rust (`kimia-url`) canonicalizes the
     * URL (scheme/host casing, dot segments, percent-encoding,
     * IDNA); any input it rejects — including scheme-less text —
     * falls back to the lightweight Kotlin rules below.
     */
    fun normalize(url: String): String {
        val native = KimiaCore.urlNormalize(url.trim())
        if (!native.isNullOrBlank()) return native
        var u = url.trim()
        val scheme = schemeOf(u)
        if (scheme != null) {
            val rest = u.substring(scheme.length + 1)
            u = scheme.lowercase() + ":" + rest
        }
        // Encode literal spaces (common when pasting) but leave existing %XX alone.
        u = u.replace(" ", "%20")
        return u
    }

    /**
     * Resolves [href] against [base] (RFC 3986): absolute hrefs
     * pass through [normalize]; relative ones join with the base
     * path. Null when the href is blank or unresolvable.
     */
    fun resolve(base: String?, href: String): String? {
        val h = href.trim()
        if (h.isEmpty()) return null
        // Native WHATWG resolution first (handles backslashes,
        // non-special schemes and dot segments the RFC parser
        // in java.net.URI misses); Kotlin URI fallback below.
        if (!base.isNullOrBlank()) {
            val native = KimiaCore.urlResolve(base, h)
            if (!native.isNullOrBlank()) return native
        }
        if (schemeOf(h) != null) return normalize(h)
        if (base.isNullOrBlank()) return h
        return try {
            java.net.URI(base).resolve(h).toString()
        } catch (e: Exception) {
            null
        }
    }

    /**
     * Canonical storage key for history/bookmarks: normalized,
     * scheme and authority lowercased, trailing slashes trimmed.
     * Path case and query are preserved. Two URLs that differ
     * only cosmetically (host case, trailing slash, default
     * port via normalization) map to the same key.
     */
    /**
     * Storage key form: native-normalized URL with scheme and
     * host lowercased (userinfo/port untouched) and trailing
     * slashes removed from the path only — query and fragment
     * keep their exact form. History keys additionally strip
     * the fragment (see Repositories.historyKey).
     */
    fun canonical(url: String): String {
        var s = normalize(url).trim()
        val schemeEnd = s.indexOf("://")
        if (schemeEnd < 0) return s
        val authStart = schemeEnd + 3
        var authEnd = s.length
        for (i in authStart until s.length) {
            val c = s[i]
            if (c == '/' || c == '?' || c == '#') {
                authEnd = i
                break
            }
        }
        val auth = s.substring(authStart, authEnd)
        val at = auth.lastIndexOf('@')
        val userinfo = if (at >= 0) auth.substring(0, at + 1) else ""
        val hostPort = if (at >= 0) auth.substring(at + 1) else auth
        val hostEnd = if (hostPort.startsWith("[")) {
            val close = hostPort.indexOf(']')
            if (close >= 0) close + 1 else hostPort.length
        } else {
            val colon = hostPort.indexOf(':')
            if (colon >= 0) colon else hostPort.length
        }
        val host = hostPort.substring(0, hostEnd).lowercase()
        val port = hostPort.substring(hostEnd)
        s = s.substring(0, schemeEnd).lowercase() + "://" + userinfo + host + port +
            s.substring(authEnd)
        // Strip trailing slashes from the path component only
        // (down to the end of the authority), leaving any
        // query/fragment untouched.
        val qStart = s.indexOfFirst { it == '?' || it == '#' }
            .let { if (it >= 0) it else s.length }
        var end = qStart
        while (end > authEnd && s[end - 1] == '/') end--
        return s.substring(0, end) + s.substring(qStart)
    }

    fun upgrade(url: String): String =
        if (url.startsWith("http://", ignoreCase = true)) "https://" + url.substring(7) else url

    fun downgrade(url: String): String =
        if (url.startsWith("https://", ignoreCase = true)) "http://" + url.substring(8) else url

    fun isHttps(url: String): Boolean = url.startsWith("https://", ignoreCase = true)
    fun isHttp(url: String): Boolean = url.startsWith("http://", ignoreCase = true)

    /** Host part of a URL, without port, lowercased. Null when not parseable. */
    fun hostOf(url: String): String? {
        // Native WHATWG host extraction first (IDNA, percent-
        // decoded host, IPv6 canonicalization); the hand-rolled
        // parser below covers scheme-less input the native
        // parser rejects.
        KimiaCore.urlHost(url.trim())?.takeIf { it.isNotEmpty() }?.let { return it }
        var u = url.trim()
        val scheme = schemeOf(u)
        if (scheme != null) u = u.substring(scheme.length + 1)
        if (u.startsWith("//")) u = u.substring(2)
        // Strip userinfo.
        val at = u.lastIndexOf('@')
        if (at >= 0) u = u.substring(at + 1)
        // IPv6 literal.
        if (u.startsWith("[")) {
            val end = u.indexOf(']')
            if (end > 0) return u.substring(1, end).lowercase()
            return null
        }
        val host = u.substringBefore('/').substringBefore('?').substringBefore('#').substringBefore(':')
        return host.ifBlank { null }?.lowercase()
    }

    /** eTLD+1 style registrable domain (approximation: last two labels, or three for known multi-level suffixes). */
    fun registrableDomain(urlOrHost: String): String? {
        val host = hostOf(urlOrHost) ?: urlOrHost.lowercase().trim()
        if (host.isBlank()) return null
        if (IPV4_REGEX.matches(host) || host.contains(':')) return host
        val labels = host.split('.')
        if (labels.size <= 2) return host
        val lastTwo = labels.takeLast(2).joinToString(".")
        val multiLevel = setOf("co.uk", "org.uk", "ac.uk", "com.au", "co.jp", "com.br", "co.in", "com.tr", "co.il", "com.cn", "co.kr", "com.mx", "com.ar", "com.pl", "com.tr", "co.za", "com.sg", "com.hk", "co.nz", "com.ua", "com.ru", "com.sa", "com.ae", "com.eg", "co.ir", "org.ir", "ac.ir", "com.ir", "net.ir")
        return if (lastTwo in multiLevel && labels.size >= 3) labels.takeLast(3).joinToString(".") else lastTwo
    }

    /** True when [a] and [b] belong to the same registrable domain (used for third-party cookie checks). */
    fun isSameSite(a: String, b: String): Boolean {
        val da = registrableDomain(a) ?: return false
        val db = registrableDomain(b) ?: return false
        return da == db
    }

    /** Favicon URL for a page URL (Google's favicon service, with a same-origin fallback path). */
    fun faviconUrl(url: String, size: Int = 64): String? {
        val host = hostOf(url) ?: return null
        return "https://www.google.com/s2/favicons?domain=$host&sz=$size"
    }

    /** Origin (scheme://host[:port]) of a URL. */
    fun originOf(url: String): String? {
        val scheme = schemeOf(url)?.lowercase() ?: return null
        val host = hostOf(url) ?: return null
        val port = portOf(url)
        val defaultPort = if (scheme == "https") 443 else if (scheme == "http") 80 else -1
        return if (port != null && port != defaultPort) "$scheme://$host:$port" else "$scheme://$host"
    }

    fun portOf(url: String): Int? {
        var u = url.trim()
        val scheme = schemeOf(u)
        if (scheme != null) u = u.substring(scheme.length + 1)
        if (u.startsWith("//")) u = u.substring(2)
        val at = u.lastIndexOf('@')
        if (at >= 0) u = u.substring(at + 1)
        if (u.startsWith("[")) {
            val end = u.indexOf(']')
            if (end > 0 && end + 1 < u.length && u[end + 1] == ':') {
                return u.substring(end + 2).substringBefore('/').substringBefore('?').substringBefore('#').toIntOrNull()
            }
            return null
        }
        val authority = u.substringBefore('/').substringBefore('?').substringBefore('#')
        val colon = authority.lastIndexOf(':')
        if (colon < 0) return null
        return authority.substring(colon + 1).toIntOrNull()
    }

    /** Human readable host for display in the omnibox / tab UI. */
    /**
     * Host for display: Unicode form (punycode decoded via the
     * native core, e.g. `bücher.example`) when available, else
     * the extracted ASCII host, else the URL itself.
     */
    fun displayHost(url: String): String =
        KimiaCore.urlUnicodeHost(url)?.takeIf { it.isNotEmpty() } ?: hostOf(url) ?: url

    /** Strips tracking query parameters commonly appended by share sheets. */
    fun stripTrackingParams(url: String): String {
        val qIndex = url.indexOf('?')
        if (qIndex < 0) return url
        val hashIndex = url.indexOf('#', qIndex)
        val base = url.substring(0, qIndex)
        val query = url.substring(qIndex + 1, if (hashIndex >= 0) hashIndex else url.length)
        val fragment = if (hashIndex >= 0) url.substring(hashIndex) else ""
        val tracking = setOf("utm_source", "utm_medium", "utm_campaign", "utm_term", "utm_content", "gclid", "fbclid", "msclkid", "mc_cid", "mc_eid", "igshid", "yclid", "dclid")
        val kept = query.split('&').filter { it.isNotEmpty() && it.substringBefore('=').lowercase() !in tracking }
        return if (kept.isEmpty()) base + fragment else base + "?" + kept.joinToString("&") + fragment
    }
}
