package org.kimia.browser.core.root

import java.security.MessageDigest

/**
 * Pure-JVM hashing helpers shared by hosts versioning, certificate
 * fingerprints, backup integrity checks and download verification.
 */
object RootCrypto {

    fun sha256Hex(bytes: ByteArray): String {
        val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
        return digest.joinToString("") { "%02x".format(it) }
    }

    fun sha1Hex(bytes: ByteArray): String {
        val digest = MessageDigest.getInstance("SHA-1").digest(bytes)
        return digest.joinToString("") { "%02x".format(it) }
    }

    /** Colon-separated SHA-256 fingerprint, the format certificate UIs show. */
    fun sha256Fingerprint(bytes: ByteArray): String =
        MessageDigest.getInstance("SHA-256").digest(bytes)
            .joinToString(":") { "%02X".format(it) }

    fun constantTimeEquals(a: String, b: String): Boolean =
        MessageDigest.isEqual(
            a.trim().lowercase().toByteArray(Charsets.UTF_8),
            b.trim().lowercase().toByteArray(Charsets.UTF_8)
        )
}
