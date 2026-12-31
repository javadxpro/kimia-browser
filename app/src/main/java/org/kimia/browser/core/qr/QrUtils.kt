package org.kimia.browser.core.qr

import org.kimia.browser.core.search.SearchEngines
import org.kimia.browser.core.url.UrlUtils

/**
 * QR payload classification and share-text helpers (pure Kotlin).
 *
 * Decoding/encoding of the QR image itself is delegated to a platform-neutral
 * codec interface ([QrCodec]) so the app can plug in ML Kit or a bundled
 * decoder without changing this logic. Camera permission is requested only
 * when the scanner opens.
 */
object QrUtils {

    sealed interface Payload {
        data class Url(val url: String) : Payload
        data class Text(val text: String) : Payload
        data class Phone(val number: String) : Payload
        data class Sms(val number: String, val body: String) : Payload
        data class Email(val address: String, val subject: String? = null, val body: String? = null) : Payload
        data class Wifi(val ssid: String, val security: String, val password: String?, val hidden: Boolean) : Payload
        data class Geo(val latitude: Double, val longitude: Double, val query: String?) : Payload
    }

    fun classify(raw: String): Payload {
        val text = raw.trim()
        if (text.isEmpty()) return Payload.Text(text)
        val lower = text.lowercase()
        return when {
            lower.startsWith("wifi:") -> parseWifi(text) ?: Payload.Text(text)
            lower.startsWith("tel:") -> Payload.Phone(text.substring(4).trim())
            lower.startsWith("sms:") || lower.startsWith("smsto:") -> parseSms(text)
            lower.startsWith("mailto:") -> parseMailto(text)
            lower.startsWith("geo:") -> parseGeo(text) ?: Payload.Text(text)
            UrlUtils.isSafeBrowserScheme(text) || UrlUtils.looksLikeDomain(text) -> {
                val url = if (UrlUtils.schemeOf(text) == null) "https://$text" else UrlUtils.normalize(text)
                Payload.Url(url)
            }
            else -> Payload.Text(text)
        }
    }

    private fun parseWifi(text: String): Payload.Wifi? {
        // Format: WIFI:T:WPA;S:ssid;P:password;H:true;;
        val body = text.substring(5)
        val fields = splitEscaped(body, ';')
        var ssid: String? = null
        var security = ""
        var password: String? = null
        var hidden = false
        for (field in fields) {
            val idx = field.indexOf(':')
            if (idx <= 0) continue
            val key = field.substring(0, idx).uppercase()
            val value = field.substring(idx + 1).replace("\\;", ";").replace("\\,", ",").replace("\\:", ":")
            when (key) {
                "S" -> ssid = value
                "T" -> security = value
                "P" -> password = value
                "H" -> hidden = value.equals("true", ignoreCase = true)
            }
        }
        val name = ssid ?: return null
        return Payload.Wifi(name, security.ifBlank { "nopass" }, password, hidden)
    }

    private fun splitEscaped(s: String, delimiter: Char): List<String> {
        val out = mutableListOf<String>()
        val current = StringBuilder()
        var escaped = false
        for (c in s) {
            if (escaped) { current.append(c); escaped = false }
            else if (c == '\\') escaped = true
            else if (c == delimiter) { out.add(current.toString()); current.clear() }
            else current.append(c)
        }
        if (current.isNotEmpty()) out.add(current.toString())
        return out
    }

    private fun parseSms(text: String): Payload.Sms {
        // sms:number?body=... or SMSTO:number:message
        val lower = text.lowercase()
        if (lower.startsWith("smsto:")) {
            val rest = text.substring(6)
            val colon = rest.indexOf(':')
            if (colon >= 0) return Payload.Sms(rest.substring(0, colon), rest.substring(colon + 1))
            return Payload.Sms(rest, "")
        }
        val rest = text.substring(4)
        val q = rest.indexOf('?')
        if (q < 0) return Payload.Sms(rest, "")
        val number = rest.substring(0, q)
        val params = rest.substring(q + 1).split('&')
            .mapNotNull { p -> val i = p.indexOf('='); if (i > 0) p.substring(0, i) to p.substring(i + 1) else null }
            .toMap()
        return Payload.Sms(number, params["body"]?.let { urlDecode(it) } ?: "")
    }

    private fun parseMailto(text: String): Payload.Email {
        val rest = text.substring(7)
        val q = rest.indexOf('?')
        val address = if (q >= 0) rest.substring(0, q) else rest
        if (q < 0) return Payload.Email(address)
        val params = rest.substring(q + 1).split('&')
            .mapNotNull { p -> val i = p.indexOf('='); if (i > 0) p.substring(0, i).lowercase() to urlDecode(p.substring(i + 1)) else null }
            .toMap()
        return Payload.Email(address, params["subject"], params["body"])
    }

    private fun parseGeo(text: String): Payload.Geo? {
        // geo:lat,lng?query or geo:lat,lng,alt
        val rest = text.substring(4)
        val coords = rest.substringBefore('?')
        val parts = coords.split(',')
        if (parts.size < 2) return null
        val lat = parts[0].trim().toDoubleOrNull() ?: return null
        val lng = parts[1].trim().toDoubleOrNull() ?: return null
        val query = if (rest.contains('?')) urlDecode(rest.substringAfter('?')) else null
        return Payload.Geo(lat, lng, query)
    }

    fun urlDecode(s: String): String {
        val sb = StringBuilder()
        var i = 0
        while (i < s.length) {
            val c = s[i]
            if (c == '+' ) { sb.append(' '); i++ }
            else if (c == '%' && i + 2 < s.length) {
                val hex = s.substring(i + 1, i + 3)
                val v = hex.toIntOrNull(16)
                if (v != null) { sb.append(v.toChar()); i += 3 } else { sb.append(c); i++ }
            } else { sb.append(c); i++ }
        }
        return sb.toString()
    }

    // ------------------------------------------------------------ generation

    /** Builds QR content for a URL (generation). Null when the URL is unsafe/invalid. */
    fun qrContentForUrl(url: String): String? {
        val trimmed = url.trim()
        if (trimmed.isEmpty()) return null
        val interpretation = UrlUtils.interpretInput(trimmed)
        return when (interpretation) {
            is UrlUtils.InputInterpretation.Url -> interpretation.url
            else -> null
        }
    }

    fun qrContentForText(text: String): String? = text.trim().takeIf { it.isNotEmpty() }

    fun qrContentForWifi(ssid: String, security: String, password: String?, hidden: Boolean = false): String? {
        if (ssid.isBlank()) return null
        fun esc(s: String) = s.replace("\\", "\\\\").replace(";", "\\;").replace(",", "\\,").replace(":", "\\:")
        val sb = StringBuilder("WIFI:T:").append(security.ifBlank { "nopass" })
            .append(";S:").append(esc(ssid))
        if (!password.isNullOrEmpty()) sb.append(";P:").append(esc(password))
        if (hidden) sb.append(";H:true")
        sb.append(";;")
        return sb.toString()
    }

    // -------------------------------------------------------------- sharing

    /** Share sheet text for a webpage. */
    fun shareTextForPage(title: String, url: String): String {
        val cleanTitle = title.trim()
        return if (cleanTitle.isBlank() || cleanTitle == url) url else "$cleanTitle\n$url"
    }

    /** Search URL for selected text using the given engine template. */
    fun searchForText(text: String, searchTemplate: String): String? =
        if (text.isBlank() || !searchTemplate.contains("{query}")) null
        else searchTemplate.replace("{query}", SearchEngines.encodeQuery(text.trim()))

    /** Human readable summary of a payload for the scanner result dialog. */
    fun describe(payload: Payload): String = when (payload) {
        is Payload.Url -> "Link: ${payload.url}"
        is Payload.Text -> "Text"
        is Payload.Phone -> "Phone: ${payload.number}"
        is Payload.Sms -> "Message to ${payload.number}"
        is Payload.Email -> "Email: ${payload.address}"
        is Payload.Wifi -> "Wi-Fi network: ${payload.ssid}"
        is Payload.Geo -> "Location: ${payload.latitude}, ${payload.longitude}"
    }
}

/** Pluggable QR codec (ML Kit / ZXing). Implemented in the Android layer. */
interface QrCodec {
    /** Encodes [content] as a QR bitmap encoded as ARGB pixels, or null on failure. */
    fun encode(content: String, sizePx: Int): IntArray?
    val width: Int
    val height: Int
}
