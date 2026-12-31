package org.kimia.browser.core.root

import org.kimia.browser.core.json.Json
import org.kimia.browser.core.json.JsonArray
import org.kimia.browser.core.json.JsonBoolean
import org.kimia.browser.core.json.JsonNumber
import org.kimia.browser.core.json.JsonObject
import org.kimia.browser.core.json.JsonString

/**
 * Backup manifest for root-assisted backups.
 *
 * A root backup is a directory/zip containing payload files plus this
 * manifest. The manifest records, for every file: its logical section,
 * archive-internal path and SHA-256. Integrity verification recomputes the
 * hashes before anything is restored, and restoration is *selective*:
 * sections are opt-in, and the Android layer never overwrites existing data
 * without an explicit confirmation.
 *
 * Sections map onto parts of the browser that already exist:
 *  - SETTINGS   — DataStore JSON of BrowserSettings + RootConfig
 *  - BOOKMARKS  — via the existing BackupManager export (JSON section)
 *  - HISTORY    — via the existing BackupManager export (JSON section)
 *  - SESSION    — tab session rows snapshot (JSON section)
 *  - DOWNLOADS  — download metadata JSON (files stay where they are)
 *  - DATABASE   — raw kimia.db file copy (requires app restart to restore)
 *  - NETWORK    — hosts rules + network policy snapshot (JSON section)
 *  - CERTIFICATES — backed-up system CA files (names only; content re-read)
 */
object RootBackupCore {

    const val FORMAT = "kimia-root-backup"
    const val CURRENT_VERSION = 1

    enum class Section(val id: String, val title: String) {
        SETTINGS("settings", "Settings"),
        BOOKMARKS("bookmarks", "Bookmarks"),
        HISTORY("history", "History"),
        SESSION("session", "Session"),
        DOWNLOADS("downloads", "Download metadata"),
        DATABASE("database", "Browser database"),
        NETWORK("network", "Network rules"),
        CERTIFICATES("certificates", "System certificates list")
    }

    data class FileEntry(
        val section: String,
        val archivePath: String,
        val sha256: String,
        val size: Long
    ) {
        fun toJsonObject(): JsonObject {
            val o = JsonObject()
            o.put("section", JsonString(section))
            o.put("path", JsonString(archivePath))
            o.put("sha256", JsonString(sha256))
            o.put("size", JsonNumber(size.toDouble()))
            return o
        }

        companion object {
            fun fromJsonObject(o: JsonObject): FileEntry? {
                val path = o.getString("path") ?: return null
                val sha = o.getString("sha256") ?: return null
                if (!RootValidator.isValidSha256Hex(sha)) return null
                return FileEntry(
                    section = o.getString("section") ?: "",
                    archivePath = path,
                    sha256 = sha.lowercase(),
                    size = o.getLong("size") ?: 0
                )
            }
        }
    }

    data class Manifest(
        val createdAt: Long,
        val appVersion: String,
        val encrypted: Boolean,
        val files: List<FileEntry>,
        /** SHA-256 over the canonical concatenation of file hashes. */
        val manifestDigest: String
    ) {
        fun sections(): Set<String> = files.map { it.section }.toSet()

        fun filesIn(section: Section): List<FileEntry> = files.filter { it.section == section.id }

        fun toJson(): String {
            val root = JsonObject()
            root.put("format", JsonString(FORMAT))
            root.put("version", JsonNumber(CURRENT_VERSION.toDouble()))
            root.put("createdAt", JsonNumber(createdAt.toDouble()))
            root.put("appVersion", JsonString(appVersion))
            root.put("encrypted", JsonBoolean(encrypted))
            root.put("manifestDigest", JsonString(manifestDigest))
            root.put("files", JsonArray(files.map { it.toJsonObject() }))
            return Json.stringify(root)
        }

        companion object {
            fun parse(json: String): Pair<Manifest?, String?> {
                return try {
                    val root = Json.parse(json) as? JsonObject
                        ?: return null to "Backup manifest is not a JSON object"
                    val format = root.getString("format")
                    if (format != FORMAT) return null to "Not a KIMIA root backup (format=$format)"
                    val version = root.getInt("version") ?: return null to "Missing backup version"
                    if (version > CURRENT_VERSION) {
                        return null to "Backup version $version is newer than supported ($CURRENT_VERSION)"
                    }
                    val entries = root.getArray("files")?.mapNotNull { v ->
                        (v as? JsonObject)?.let { FileEntry.fromJsonObject(it) }
                    } ?: emptyList()
                    val manifest = Manifest(
                        createdAt = root.getLong("createdAt") ?: 0,
                        appVersion = root.getString("appVersion") ?: "",
                        encrypted = root.getBoolean("encrypted") ?: false,
                        files = entries,
                        manifestDigest = root.getString("manifestDigest") ?: ""
                    )
                    val expected = digestOf(entries)
                    if (!RootValidator.isValidSha256Hex(manifest.manifestDigest) ||
                        !RootCrypto.constantTimeEquals(expected, manifest.manifestDigest)
                    ) {
                        return null to "Backup manifest digest mismatch — the backup may be corrupt or tampered with"
                    }
                    manifest to null
                } catch (e: Exception) {
                    null to "Invalid backup manifest: ${e.message}"
                }
            }

            /** Digest binding the manifest to its file list. */
            fun digestOf(files: List<FileEntry>): String {
                val canonical = files.sortedBy { it.archivePath }
                    .joinToString("\n") { "${it.archivePath}:${it.sha256}:${it.size}" }
                return RootCrypto.sha256Hex(canonical.toByteArray(Charsets.UTF_8))
            }

            fun create(
                createdAt: Long,
                appVersion: String,
                encrypted: Boolean,
                files: List<FileEntry>
            ): Manifest = Manifest(createdAt, appVersion, encrypted, files, digestOf(files))
        }
    }

    /** Result of verifying every payload file against the manifest. */
    data class Verification(
        val ok: Boolean,
        val checked: Int,
        val failures: List<String>
    )

    /**
     * Verifies payload hashes. [readFile] returns the bytes for an archive
     * path or null when the entry is missing from the archive.
     */
    fun verify(manifest: Manifest, readFile: (String) -> ByteArray?): Verification {
        val failures = mutableListOf<String>()
        var checked = 0
        manifest.files.forEach { entry ->
            val bytes = readFile(entry.archivePath)
            if (bytes == null) {
                failures.add("${entry.archivePath}: missing from backup")
            } else {
                checked++
                val actual = RootCrypto.sha256Hex(bytes)
                if (!RootCrypto.constantTimeEquals(actual, entry.sha256)) {
                    failures.add("${entry.archivePath}: SHA-256 mismatch")
                }
                if (entry.size >= 0 && bytes.size.toLong() != entry.size) {
                    failures.add("${entry.archivePath}: size mismatch")
                }
            }
        }
        return Verification(failures.isEmpty(), checked, failures)
    }

    /** Human-readable restore summary used by the confirmation dialog. */
    fun describe(manifest: Manifest): String {
        val bySection = manifest.files.groupBy { it.section }
        val parts = bySection.entries.sortedBy { it.key }.map { (section, files) ->
            val title = Section.entries.firstOrNull { it.id == section }?.title ?: section
            "$title (${files.size} file${if (files.size == 1) "" else "s"})"
        }
        val enc = if (manifest.encrypted) ", encrypted with this device's key" else ""
        return if (parts.isEmpty()) "Empty backup$enc" else parts.joinToString(", ") + enc
    }

    /** Builds a FileEntry for one payload file. */
    fun entry(section: Section, archivePath: String, bytes: ByteArray): FileEntry =
        FileEntry(section.id, archivePath, RootCrypto.sha256Hex(bytes), bytes.size.toLong())
}
