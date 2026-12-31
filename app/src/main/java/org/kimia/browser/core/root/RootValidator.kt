package org.kimia.browser.core.root

/**
 * Strict argument validation for every root operation.
 *
 * The root command registry is the only place shell commands are built, and
 * every interpolated value must pass one of these validators first. The
 * validators reject shell metacharacters (`; & | $ \` \n \r < > ( ) { } * ? ~ #`),
 * quotes, whitespace tricks and path traversal, so a validated argument can
 * never break out of its position in a command template — even if a future UI
 * bug passes user text straight through.
 */
object RootValidator {

    /** Characters that must never appear in a root command argument. */
    private val FORBIDDEN = setOf(
        ';', '&', '|', '$', '`', '\n', '\r', '<', '>', '(', ')', '{', '}', '*', '?',
        '~', '#', '"', '\'', '\\', '!', '\n', '\t'
    )

    fun containsForbiddenChars(value: String): Boolean =
        value.any { it in FORBIDDEN || it.code < 0x20 }

    fun noShellMeta(value: String): Boolean = !containsForbiddenChars(value)

    // --------------------------------------------------------------- domains

    private fun isLabelChar(c: Char): Boolean =
        c in 'a'..'z' || c in 'A'..'Z' || c in '0'..'9' || c == '-'

    /**
     * Validates a hostname/domain for hosts files, firewall rules and policy.
     * Accepts plain domains and single-label names; rejects wildcards, spaces,
     * leading/trailing dots or hyphens. `*.example.com` is normalized by the
     * caller when wildcards are meaningful, never passed through raw.
     */
    fun isValidDomain(raw: String): Boolean {
        val d = raw.trim().lowercase()
        if (d.isEmpty() || d.length > 253) return false
        if (containsForbiddenChars(d) || '/' in d || ':' in d || '_' in d) return false
        val labels = d.split('.')
        if (labels.any { it.isEmpty() || it.length > 63 }) return false
        return labels.all { label ->
            label.first().isLetterOrDigit() && label.last().isLetterOrDigit() &&
                label.all { isLabelChar(it) }
        }
    }

    fun normalizeDomain(raw: String): String? {
        val d = raw.trim().lowercase().removePrefix("*.").trimEnd('.')
        return if (isValidDomain(d)) d else null
    }

    // ------------------------------------------------------------------- IPs

    fun isValidIpv4(raw: String): Boolean {
        val parts = raw.trim().split('.')
        if (parts.size != 4) return false
        return parts.all { p ->
            p.isNotEmpty() && p.length <= 3 && p.all { it.isDigit() } &&
                (p.length == 1 || p.first() != '0') &&
                (p.toIntOrNull() ?: -1) in 0..255
        }
    }

    fun isValidIpv6(raw: String): Boolean {
        val v = raw.trim()
        if (v.isEmpty() || v.length > 45 || containsForbiddenChars(v)) return false
        if (v.count { it == ':' } < 2) return false
        if (":::" in v) return false
        // At most one "::" compression token.
        if (v.split("::").size - 1 > 1) return false
        val compressed = "::" in v
        // Accept a conservative subset: hex groups, :: compression, one IPv4 tail.
        val tail = if ('.' in v) v.substringAfterLast(':') else null
        if (tail != null && !isValidIpv4(tail)) return false
        val hexPart = if (tail != null) v.substringBeforeLast(':') else v
        val groups = hexPart.split(':')
        val empties = groups.count { it.isEmpty() }
        if (!compressed && empties > 0) return false            // ":1:2" or "1:2:"
        if (compressed && empties > 2) return false             // "::" only at an edge gives 2
        val hexGroups = groups.filter { it.isNotEmpty() }
        if (hexGroups.size > 8) return false
        if (!compressed && hexGroups.size + (if (tail != null) 1 else 0) != 8) return false
        return hexGroups.all { g ->
            g.length <= 4 && g.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' }
        }
    }

    fun isValidIp(raw: String): Boolean = isValidIpv4(raw) || isValidIpv6(raw)

    fun isValidPort(raw: String): Boolean {
        val p = raw.trim().toIntOrNull() ?: return false
        return p in 1..65535
    }

    fun isValidPortOrRange(raw: String): Boolean {
        val v = raw.trim()
        if (containsForbiddenChars(v) || ' ' in v) return false
        if (':' !in v) return isValidPort(v)
        val parts = v.split(':')
        if (parts.size != 2) return false
        val a = parts[0].toIntOrNull() ?: return false
        val b = parts[1].toIntOrNull() ?: return false
        return a in 1..65535 && b in a..65535
    }

    // -------------------------------------------------------------------- DNS

    fun isValidDnsServer(raw: String): Boolean = isValidIp(raw.trim())

    // ------------------------------------------------------------- properties

    /** Android system property names: letters, digits, '.', '_' and '-' only. */
    fun isValidPropertyName(raw: String): Boolean {
        val v = raw.trim()
        if (v.isEmpty() || v.length > 91) return false
        return v.all { it.isLetterOrDigit() || it == '.' || it == '_' || it == '-' } &&
            !v.startsWith('.')
    }

    fun isValidPropertyValue(raw: String): Boolean {
        val v = raw
        if (v.length > 91 || containsForbiddenChars(v)) return false
        return v.none { it == '\n' || it == '\r' }
    }

    /** Only these properties may be modified by the extension (allowlist). */
    val MODIFIABLE_PROPERTIES: Set<String> = setOf(
        "net.dns1", "net.dns2",
        "debug.layout", "debug.network",
        "persist.sys.timezone"
    )

    fun isModifiableProperty(name: String): Boolean =
        isValidPropertyName(name) && name.trim() in MODIFIABLE_PROPERTIES

    // ------------------------------------------------------------------ paths

    /**
     * Validates an absolute path for file operations. Parent traversal (`..`),
     * shell metacharacters and control characters are rejected. Callers add
     * their own directory allowlists on top of this structural check.
     */
    fun isValidAbsolutePath(raw: String): Boolean {
        val p = raw.trim()
        if (!p.startsWith('/')) return false
        if (p.length > 512 || containsForbiddenChars(p)) return false
        if ("//" in p || p.contains("/../") || p.endsWith("/..")) return false
        return p.split('/').none { it == ".." }
    }

    /** Directories the root download engine may write to. */
    val DOWNLOAD_DESTINATION_PREFIXES: List<String> = listOf(
        "/storage/emulated/0/Download",
        "/sdcard/Download",
        "/data/local/tmp/kimia"
    )

    fun isAllowedDownloadDestination(rawPath: String): Boolean {
        if (!isValidAbsolutePath(rawPath)) return false
        val p = rawPath.trim()
        return DOWNLOAD_DESTINATION_PREFIXES.any { prefix ->
            p == prefix || p.startsWith("$prefix/")
        }
    }

    /** Directories from which user-authorized scripts may be executed. */
    val SCRIPT_DIRECTORIES: List<String> = listOf(
        "/data/adb/service.d",
        "/data/local/tmp/kimia/scripts"
    )

    fun isAllowedScriptPath(rawPath: String): Boolean {
        if (!isValidAbsolutePath(rawPath)) return false
        val p = rawPath.trim()
        if (!p.endsWith(".sh")) return false
        return SCRIPT_DIRECTORIES.any { dir -> p.startsWith("$dir/") }
    }

    // ------------------------------------------------------------ misc values

    /** Android package names: dot-separated lowercase-ish segments. */
    fun isValidPackageName(raw: String): Boolean {
        val v = raw.trim()
        if (v.length !in 3..255 || containsForbiddenChars(v)) return false
        val segments = v.split('.')
        if (segments.size < 2) return false
        return segments.all { seg ->
            seg.isNotEmpty() && seg.first().isLetter() &&
                seg.all { it.isLetterOrDigit() || it == '_' }
        }
    }

    /** SHA-256 hex digest (64 lowercase hex chars). */
    fun isValidSha256Hex(raw: String): Boolean {
        val v = raw.trim().lowercase()
        return v.length == 64 && v.all { it in '0'..'9' || it in 'a'..'f' }
    }

    /** Certificate hash.0 filename stem: 8 hex chars (openssl subject hash). */
    fun isValidCertHashName(raw: String): Boolean =
        raw.trim().matches(Regex("[0-9a-fA-F]{8}"))

    /** CPU affinity spec like "0", "0-3" or "0,2,4". */
    fun isValidCpuAffinity(raw: String): Boolean {
        val v = raw.trim()
        if (v.isEmpty() || v.length > 64 || containsForbiddenChars(v)) return false
        return v.split(',').all { part ->
            val p = part.trim()
            if ('-' in p) {
                val ab = p.split('-')
                if (ab.size != 2) false
                else {
                    val a = ab[0].toIntOrNull(); val b = ab[1].toIntOrNull()
                    a != null && b != null && a in 0..63 && b in a..63
                }
            } else {
                (p.toIntOrNull() ?: -1) in 0..63
            }
        }
    }

    /** Nice values for renice: -20..19 (extension only *lowers* priority). */
    fun isValidNiceValue(raw: String): Boolean {
        val v = raw.trim().toIntOrNull() ?: return false
        return v in -20..19
    }

    fun isValidPid(raw: String): Boolean {
        val v = raw.trim().toIntOrNull() ?: return false
        return v in 1..4_194_304
    }

    /** Proxy host may be a domain or IP, no scheme, no credentials. */
    fun isValidProxyHost(raw: String): Boolean {
        val v = raw.trim()
        if (v.contains("://") || '@' in v || '/' in v) return false
        return isValidDomain(v) || isValidIp(v)
    }

    /** Protocol tokens for firewall rules. */
    val PROTOCOLS: Set<String> = setOf("tcp", "udp", "icmp")

    fun isValidProtocol(raw: String): Boolean = raw.trim().lowercase() in PROTOCOLS
}
