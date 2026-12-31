package org.kimia.browser.core.root

import java.io.ByteArrayInputStream
import java.security.MessageDigest
import java.security.cert.CertificateFactory
import java.security.cert.X509Certificate
import java.util.Base64
import java.util.Date

/**
 * Certificate inspection logic for the Certificate Manager.
 *
 * Pure JVM (works on Android too): parses PEM/DER, extracts subject/issuer,
 * validity window and SHA-256 fingerprint, and computes the Android system
 * store filename (`<subject-hash>.0`).
 *
 * Security posture: this core never installs anything. Installation is an
 * explicit, confirmed registry operation in the Android layer, and the trust
 * implications are surfaced by [trustWarning]. TLS validation is never
 * disabled and certificate pinning is never bypassed by this extension.
 */
object CertificateCore {

    data class CertInfo(
        val subject: String,
        val issuer: String,
        val serialHex: String,
        val notBefore: Long,
        val notAfter: Long,
        val sha256Fingerprint: String,
        val sha1Fingerprint: String,
        val derBytes: ByteArray,
        val isCa: Boolean
    ) {
        val isExpired: Boolean get() = System.currentTimeMillis() > notAfter
        val isNotYetValid: Boolean get() = System.currentTimeMillis() < notBefore
        val isCurrentlyValid: Boolean get() = !isExpired && !isNotYetValid

        /** Android system-store subject hash (legacy hash used for <hash>.0). */
        val systemHashName: String get() = opensslSubjectHash(derBytes)

        override fun equals(other: Any?): Boolean =
            other is CertInfo && sha256Fingerprint == other.sha256Fingerprint

        override fun hashCode(): Int = sha256Fingerprint.hashCode()
    }

    /** Parses a PEM (-----BEGIN CERTIFICATE-----) or raw DER certificate. */
    fun parse(input: ByteArray): CertInfo? {
        val der = pemToDer(input) ?: input
        return try {
            val factory = CertificateFactory.getInstance("X.509")
            val cert = factory.generateCertificate(ByteArrayInputStream(der)) as? X509Certificate
                ?: return null
            CertInfo(
                subject = cert.subjectX500Principal.name,
                issuer = cert.issuerX500Principal.name,
                serialHex = cert.serialNumber.toString(16),
                notBefore = cert.notBefore.time,
                notAfter = cert.notAfter.time,
                sha256Fingerprint = RootCrypto.sha256Fingerprint(der),
                sha1Fingerprint = colonHex(MessageDigest.getInstance("SHA-1").digest(der)),
                derBytes = der,
                isCa = runCatching { cert.basicConstraints >= 0 }.getOrDefault(false)
            )
        } catch (e: Exception) {
            null
        }
    }

    fun parsePem(text: String): CertInfo? = parse(text.toByteArray(Charsets.UTF_8))

    /** Extracts DER bytes from PEM text; returns the input unchanged if not PEM. */
    fun pemToDer(input: ByteArray): ByteArray? {
        val text = String(input, Charsets.UTF_8)
        val begin = text.indexOf("-----BEGIN CERTIFICATE-----")
        if (begin < 0) return null
        val end = text.indexOf("-----END CERTIFICATE-----", begin)
        if (end < 0) return null
        val body = text.substring(begin + "-----BEGIN CERTIFICATE-----".length, end)
            .filter { !it.isWhitespace() }
        return try {
            Base64.getDecoder().decode(body)
        } catch (e: Exception) {
            null
        }
    }

    fun toPem(der: ByteArray): String {
        val b64 = Base64.getEncoder().encodeToString(der)
        val lines = b64.chunked(64)
        return buildString {
            append("-----BEGIN CERTIFICATE-----\n")
            lines.forEach { append(it).append("\n") }
            append("-----END CERTIFICATE-----\n")
        }
    }

    /**
     * The classic OpenSSL subject hash Android uses to name files in
     * /system/etc/security/cacerts: SHA-1 over the DER-encoded subject name,
     * first four bytes as a little-endian 32-bit value, hex.
     */
    fun opensslSubjectHash(der: ByteArray): String {
        val cert = try {
            CertificateFactory.getInstance("X.509")
                .generateCertificate(ByteArrayInputStream(der)) as X509Certificate
        } catch (e: Exception) {
            return sha1HexOf(der).substring(0, 8)
        }
        val subject = cert.subjectX500Principal.encoded
        val digest = MessageDigest.getInstance("SHA-1").digest(subject)
        val value = (digest[0].toInt() and 0xFF) or
            ((digest[1].toInt() and 0xFF) shl 8) or
            ((digest[2].toInt() and 0xFF) shl 16) or
            ((digest[3].toInt() and 0xFF) shl 24)
        return "%08x".format(value)
    }

    /** Picks the next free `<hash>.N` filename. */
    fun nextStoreFileName(hash: String, existing: Collection<String>): String {
        val taken = existing.map { it.lowercase() }.toSet()
        var n = 0
        while (true) {
            val name = "$hash.$n"
            if (name.lowercase() !in taken) return name
            n++
            if (n > 99) return name // base-100 space exhausted; caller must handle
        }
    }

    /** Human explanation shown before any system-store installation. */
    fun trustWarning(info: CertInfo): String = buildString {
        append("Installing this certificate into the SYSTEM trust store makes every app on this device trust it — including for banking and password traffic.\n\n")
        append("Subject: ${info.subject}\n")
        append("SHA-256: ${info.sha256Fingerprint}\n")
        if (info.isExpired) append("\nWarning: this certificate is EXPIRED.\n")
        if (info.isNotYetValid) append("\nWarning: this certificate is not valid yet.\n")
        append("\nOnly continue if you fully trust the issuer. You can remove it again any time from this screen. TLS validation and pinning in KIMIA Browser are not weakened.")
    }

    fun validityLabel(info: CertInfo, now: Long = System.currentTimeMillis()): String = when {
        now > info.notAfter -> "Expired"
        now < info.notBefore -> "Not yet valid"
        info.notAfter - now < 30L * 24 * 3600 * 1000 -> "Valid, expires soon"
        else -> "Valid"
    }

    fun formatDate(epochMs: Long): String =
        java.text.SimpleDateFormat("yyyy-MM-dd", java.util.Locale.US).format(Date(epochMs))

    private fun sha1HexOf(bytes: ByteArray): String =
        MessageDigest.getInstance("SHA-1").digest(bytes).joinToString("") { "%02x".format(it) }

    private fun colonHex(bytes: ByteArray): String =
        bytes.joinToString(":") { "%02X".format(it) }
}
