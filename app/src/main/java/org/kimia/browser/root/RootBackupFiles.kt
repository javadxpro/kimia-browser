package org.kimia.browser.root

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import kotlinx.coroutines.flow.first
import org.kimia.browser.KimiaApplication
import org.kimia.browser.core.backup.BackupManager
import org.kimia.browser.core.json.Json
import org.kimia.browser.core.json.JsonObject
import org.kimia.browser.core.json.JsonString
import org.kimia.browser.core.root.RootBackupCore
import org.kimia.browser.core.root.RootCommands
import org.kimia.browser.core.root.RootModule
import org.kimia.browser.core.root.RootOpIds
import org.kimia.browser.core.root.RootOpStatus
import org.kimia.browser.core.settings.BrowserSettings
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.security.KeyStore
import java.util.zip.ZipEntry
import java.util.zip.ZipInputStream
import java.util.zip.ZipOutputStream
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * AES-256-GCM file encryption with a device Keystore key (never exported).
 *
 * File format: `KIMIAENC1` magic (9 bytes) || ivLen (1 byte) || iv ||
 * ciphertext+tag. A backup encrypted this way can only be restored on the
 * same device — by design, since the key never leaves secure hardware.
 */
object RootFileCrypto {

    private const val ALIAS = "kimia_root_backup_key"
    private const val TRANSFORMATION = "AES/GCM/NoPadding"
    private const val GCM_TAG_BITS = 128
    private val MAGIC = "KIMIAENC1".toByteArray(Charsets.UTF_8)

    private fun getOrCreateKey(): SecretKey {
        val keyStore = KeyStore.getInstance("AndroidKeyStore")
        keyStore.load(null)
        (keyStore.getEntry(ALIAS, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        val spec = KeyGenParameterSpec.Builder(
            ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        )
            .setBlockModes("GCM")
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        generator.init(spec)
        return generator.generateKey()
    }

    fun isEncrypted(data: ByteArray): Boolean =
        data.size > MAGIC.size && MAGIC.contentEquals(data.copyOfRange(0, MAGIC.size))

    fun encrypt(plaintext: ByteArray): ByteArray {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, getOrCreateKey())
        val iv = cipher.iv
        val ciphertext = cipher.doFinal(plaintext)
        val out = ByteArray(MAGIC.size + 1 + iv.size + ciphertext.size)
        MAGIC.copyInto(out)
        out[MAGIC.size] = iv.size.toByte()
        iv.copyInto(out, MAGIC.size + 1)
        ciphertext.copyInto(out, MAGIC.size + 1 + iv.size)
        return out
    }

    /** Returns null when the data is not a valid file for this device's key. */
    fun decrypt(data: ByteArray): ByteArray? {
        return try {
            if (!isEncrypted(data)) return null
            val ivLen = data[MAGIC.size].toInt() and 0xFF
            if (ivLen <= 0 || MAGIC.size + 1 + ivLen >= data.size) return null
            val iv = data.copyOfRange(MAGIC.size + 1, MAGIC.size + 1 + ivLen)
            val ciphertext = data.copyOfRange(MAGIC.size + 1 + ivLen, data.size)
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, getOrCreateKey(), GCMParameterSpec(GCM_TAG_BITS, iv))
            cipher.doFinal(ciphertext)
        } catch (e: Exception) {
            null
        }
    }
}

/** One backup file found in the root-backup directory. */
data class RootBackupFile(
    val file: File,
    val manifest: RootBackupCore.Manifest?,
    val parseError: String?,
    val encrypted: Boolean
) {
    val name: String get() = file.name
    val sizeBytes: Long get() = file.length()
    val createdAt: Long get() = manifest?.createdAt ?: file.lastModified()
}

/**
 * Creates, lists, verifies and restores root-assisted backups.
 *
 * Browser-level sections (settings/bookmarks/history) reuse the existing
 * [BackupManager] JSON payload; file-level sections (database copy, network
 * rules) are handled here. Restoration is selective and never overwrites
 * anything unless the caller passes `confirmed = true` (the UI shows a
 * confirmation dialog first, per the security requirements).
 */
class RootBackupEngine(
    private val app: KimiaApplication,
    private val engine: RootEngine
) {

    private val backupsDir: File = File(app.filesDir, "root_backups").apply { mkdirs() }

    // ---------------------------------------------------------------- create

    suspend fun createBackup(
        sections: Set<RootBackupCore.Section>,
        encrypt: Boolean
    ): RootOpResult {
        try {
            val payloads = linkedMapOf<String, Pair<RootBackupCore.Section, ByteArray>>()

            if (RootBackupCore.Section.SETTINGS in sections) {
                val settingsJson = app.settingsStore.current().toJson()
                payloads["settings.json"] =
                    RootBackupCore.Section.SETTINGS to settingsJson.toByteArray(Charsets.UTF_8)
                val rootCfg = engine.configStore.config().toJson()
                payloads["root_config.json"] =
                    RootBackupCore.Section.SETTINGS to rootCfg.toByteArray(Charsets.UTF_8)
            }
            if (RootBackupCore.Section.BOOKMARKS in sections ||
                RootBackupCore.Section.HISTORY in sections
            ) {
                val json = BackupManager.export(
                    BackupManager.ExportData(
                        bookmarks = if (RootBackupCore.Section.BOOKMARKS in sections)
                            runCatching { app.bookmarks.allList() }.getOrDefault(emptyList()) else null,
                        history = if (RootBackupCore.Section.HISTORY in sections)
                            runCatching { app.history.allList() }.getOrDefault(emptyList()) else null,
                        customEngines = runCatching { app.customEngines.allList() }.getOrNull(),
                        tabGroups = runCatching { app.tabs.allGroups() }.getOrNull()
                    ),
                    appVersion = "1.0.0"
                )
                val section = if (RootBackupCore.Section.BOOKMARKS in sections)
                    RootBackupCore.Section.BOOKMARKS else RootBackupCore.Section.HISTORY
                payloads["browser.json"] = section to json.toByteArray(Charsets.UTF_8)
            }
            if (RootBackupCore.Section.SESSION in sections) {
                val session = runCatching { app.tabs.loadSession() }.getOrNull().orEmpty()
                payloads["session.json"] =
                    RootBackupCore.Section.SESSION to session.toByteArray(Charsets.UTF_8)
            }
            if (RootBackupCore.Section.DOWNLOADS in sections) {
                val records = runCatching { app.downloads.all.first() }.getOrDefault(emptyList())
                val obj = JsonObject()
                obj.put(
                    "downloads",
                    org.kimia.browser.core.json.JsonArray(records.map { r ->
                        JsonObject()
                            .put("id", JsonString(r.id))
                            .put("fileName", JsonString(r.fileName))
                            .put("url", JsonString(r.url))
                            .put("status", JsonString(r.status))
                            .put("totalBytes", JsonString(r.totalBytes.toString()))
                            .put("downloadedBytes", JsonString(r.downloadedBytes.toString()))
                            .put("localUri", JsonString(r.localUri ?: ""))
                    })
                )
                payloads["downloads.json"] =
                    RootBackupCore.Section.DOWNLOADS to Json.stringify(obj).toByteArray(Charsets.UTF_8)
            }
            if (RootBackupCore.Section.NETWORK in sections) {
                val cfg = engine.configStore.config()
                val obj = JsonObject()
                obj.put("blockedDomains", JsonString(cfg.blockedDomains))
                obj.put("allowedDomains", JsonString(cfg.allowedDomains))
                obj.put("customHostsEntries", JsonString(cfg.customHostsEntries))
                obj.put("primaryDns", JsonString(cfg.primaryDns))
                obj.put("secondaryDns", JsonString(cfg.secondaryDns))
                obj.put("proxyHost", JsonString(cfg.proxyHost))
                obj.put("proxyPort", JsonString(cfg.proxyPort.toString()))
                obj.put("hostsBlockingEnabled", JsonString(cfg.hostsBlockingEnabled.toString()))
                payloads["network_rules.json"] =
                    RootBackupCore.Section.NETWORK to Json.stringify(obj).toByteArray(Charsets.UTF_8)
            }
            if (RootBackupCore.Section.DATABASE in sections) {
                val dbFile = app.getDatabasePath("kimia.db")
                if (dbFile.exists()) {
                    val bytes = copyDatabaseViaRoot(dbFile) ?: dbFile.readBytes()
                    payloads["kimia.db"] = RootBackupCore.Section.DATABASE to bytes
                }
            }
            if (RootBackupCore.Section.CERTIFICATES in sections) {
                val names = engine.listSystemCertificates().output
                    .lineSequence().map { it.trim() }.filter { it.isNotEmpty() }.toList()
                val obj = JsonObject()
                obj.put(
                    "certificates",
                    org.kimia.browser.core.json.JsonArray(names.map { JsonString(it) })
                )
                payloads["certificates.json"] =
                    RootBackupCore.Section.CERTIFICATES to Json.stringify(obj).toByteArray(Charsets.UTF_8)
            }

            if (payloads.isEmpty()) {
                return RootOpResult(RootOpStatus.FAILED, "Nothing to back up: no sections selected or source data unavailable")
            }

            // A browser.json backup containing both bookmarks+history gets
            // entries for both sections (verify reads the same bytes twice).
            val entries = mutableListOf<RootBackupCore.FileEntry>()
            payloads.forEach { (path, pair) ->
                entries.add(RootBackupCore.entry(pair.first, path, pair.second))
                if (path == "browser.json" &&
                    RootBackupCore.Section.BOOKMARKS in sections &&
                    RootBackupCore.Section.HISTORY in sections
                ) {
                    entries.add(
                        RootBackupCore.FileEntry(
                            RootBackupCore.Section.HISTORY.id, path,
                            RootBackupCore.entry(pair.first, path, pair.second).sha256,
                            pair.second.size.toLong()
                        )
                    )
                }
            }
            val manifest = RootBackupCore.Manifest.create(
                createdAt = System.currentTimeMillis(),
                appVersion = "1.0.0",
                encrypted = encrypt,
                files = entries
            )

            val zipBytes = ByteArrayOutputStream().use { baos ->
                ZipOutputStream(baos).use { zip ->
                    zip.putNextEntry(ZipEntry("manifest.json"))
                    zip.write(manifest.toJson().toByteArray(Charsets.UTF_8))
                    zip.closeEntry()
                    payloads.forEach { (path, pair) ->
                        zip.putNextEntry(ZipEntry(path))
                        zip.write(pair.second)
                        zip.closeEntry()
                    }
                }
                baos.toByteArray()
            }

            val stamp = java.text.SimpleDateFormat("yyyyMMdd-HHmmss", java.util.Locale.US)
                .format(java.util.Date())
            val finalBytes = if (encrypt) RootFileCrypto.encrypt(zipBytes) else zipBytes
            val extension = if (encrypt) "enc" else "zip"
            val outFile = File(backupsDir, "kimia-root-backup-$stamp.$extension")
            FileOutputStream(outFile).use { it.write(finalBytes) }

            engine.configStore.updateConfig { it.apply { lastBackupAt = System.currentTimeMillis() } }
            val summary = RootBackupCore.describe(manifest)
            return RootOpResult(
                RootOpStatus.SUCCESS,
                "Backup created (${outFile.name}, ${finalBytes.size} bytes): $summary"
            )
        } catch (e: Exception) {
            return RootOpResult(RootOpStatus.FAILED, "Backup failed: ${e.message}")
        }
    }

    // ------------------------------------------------------------------ list

    suspend fun listBackups(): List<RootBackupFile> {
        val files = backupsDir.listFiles()?.filter { it.isFile } ?: return emptyList()
        return files.map { f -> parseBackupFile(f) }
            .sortedByDescending { it.createdAt }
    }

    private fun parseBackupFile(file: File): RootBackupFile {
        return try {
            val raw = file.readBytes()
            val encrypted = RootFileCrypto.isEncrypted(raw)
            val zipBytes = if (encrypted) RootFileCrypto.decrypt(raw) else raw
            if (zipBytes == null) {
                return RootBackupFile(file, null, "Encrypted backup cannot be opened on this device (different key)", true)
            }
            val entries = readZipEntries(zipBytes)
            val manifestJson = entries["manifest.json"]?.toString(Charsets.UTF_8)
                ?: return RootBackupFile(file, null, "Backup has no manifest.json", encrypted)
            val (manifest, error) = RootBackupCore.Manifest.parse(manifestJson)
            RootBackupFile(file, manifest, error, encrypted)
        } catch (e: Exception) {
            RootBackupFile(file, null, "Unreadable backup: ${e.message}", false)
        }
    }

    // --------------------------------------------------------------- restore

    /**
     * @param confirmed must be true — the UI confirmation dialog gates this.
     * @param browserJsonRestorer applies browser.json (settings/bookmarks/
     *        history) through the existing BrowserViewModel import path.
     */
    suspend fun restoreBackup(
        backup: RootBackupFile,
        sections: Set<RootBackupCore.Section>,
        confirmed: Boolean,
        browserJsonRestorer: suspend (String) -> Result<String>
    ): RootOpResult {
        if (!confirmed) {
            return RootOpResult(RootOpStatus.CANCELLED, "Restore cancelled: confirmation required before overwriting data")
        }
        val manifest = backup.manifest
            ?: return RootOpResult(RootOpStatus.FAILED, "Backup manifest unavailable: ${backup.parseError}")
        return try {
            val raw = backup.file.readBytes()
            val zipBytes = if (RootFileCrypto.isEncrypted(raw)) {
                RootFileCrypto.decrypt(raw)
                    ?: return RootOpResult(RootOpStatus.FAILED, "Cannot decrypt this backup on this device")
            } else raw
            val entries = readZipEntries(zipBytes)

            val verification = RootBackupCore.verify(manifest) { path ->
                entries[path]
            }
            if (!verification.ok) {
                return RootOpResult(
                    RootOpStatus.FAILED,
                    "Backup integrity check failed; nothing was restored. " +
                        verification.failures.take(3).joinToString("; ")
                )
            }

            val restored = mutableListOf<String>()
            // Browser-level sections through the existing import path.
            val browserJson = entries["browser.json"]?.toString(Charsets.UTF_8)
            if (browserJson != null &&
                (RootBackupCore.Section.BOOKMARKS in sections || RootBackupCore.Section.HISTORY in sections)
            ) {
                browserJsonRestorer(browserJson).fold(
                    onSuccess = { restored.add(it) },
                    onFailure = { return RootOpResult(RootOpStatus.FAILED, "Browser restore failed: ${it.message}") }
                )
            }
            if (RootBackupCore.Section.SETTINGS in sections) {
                entries["settings.json"]?.toString(Charsets.UTF_8)?.let { json ->
                    BrowserSettings.fromJson(json)?.let { app.settingsStore.save(it) }
                    restored.add("settings")
                }
                entries["root_config.json"]?.toString(Charsets.UTF_8)?.let { json ->
                    val parsed = org.kimia.browser.core.root.RootConfig.fromJson(json)
                    engine.configStore.updateConfig { parsed }
                    restored.add("root configuration")
                }
            }
            if (RootBackupCore.Section.SESSION in sections) {
                entries["session.json"]?.toString(Charsets.UTF_8)?.let { json ->
                    if (json.isNotBlank()) {
                        runCatching { app.tabs.saveSession(json) }
                        restored.add("session (applies on next start)")
                    }
                }
            }
            if (RootBackupCore.Section.NETWORK in sections) {
                entries["network_rules.json"]?.toString(Charsets.UTF_8)?.let { json ->
                    val o = Json.parse(json) as? JsonObject
                    if (o != null) {
                        engine.configStore.updateConfig { cfg ->
                            cfg.apply {
                                blockedDomains = o.getString("blockedDomains") ?: blockedDomains
                                allowedDomains = o.getString("allowedDomains") ?: allowedDomains
                                customHostsEntries = o.getString("customHostsEntries") ?: customHostsEntries
                                primaryDns = o.getString("primaryDns") ?: primaryDns
                                secondaryDns = o.getString("secondaryDns") ?: secondaryDns
                                proxyHost = o.getString("proxyHost") ?: proxyHost
                                proxyPort = o.getString("proxyPort")?.toIntOrNull() ?: proxyPort
                                hostsBlockingEnabled =
                                    o.getString("hostsBlockingEnabled")?.toBooleanStrictOrNull()
                                        ?: hostsBlockingEnabled
                            }
                        }
                        restored.add("network rules")
                    }
                }
            }
            if (RootBackupCore.Section.DATABASE in sections) {
                entries["kimia.db"]?.let { bytes ->
                    val dbFile = app.getDatabasePath("kimia.db")
                    val tmp = File(dbFile.parentFile, "kimia.db.restore-tmp")
                    tmp.writeBytes(bytes)
                    // The database file is replaced atomically; the running
                    // app must restart to open it. Room holds its own handle,
                    // so we surface this clearly instead of pretending live
                    // restore is safe.
                    if (!tmp.renameTo(dbFile)) {
                        dbFile.writeBytes(bytes)
                    }
                    runCatching { File(dbFile.path + "-wal").delete() }
                    runCatching { File(dbFile.path + "-shm").delete() }
                    restored.add("browser database (restart KIMIA to use it)")
                }
            }
            if (RootBackupCore.Section.DOWNLOADS in sections && entries.containsKey("downloads.json")) {
                restored.add("download metadata (informational; files were not touched)")
            }
            if (RootBackupCore.Section.CERTIFICATES in sections && entries.containsKey("certificates.json")) {
                restored.add("certificate list (system store itself was not modified)")
            }

            if (restored.isEmpty()) {
                RootOpResult(RootOpStatus.FAILED, "Nothing was restored for the selected sections")
            } else {
                RootOpResult(RootOpStatus.SUCCESS, "Restored: " + restored.joinToString(", "))
            }
        } catch (e: Exception) {
            RootOpResult(RootOpStatus.FAILED, "Restore failed: ${e.message}")
        }
    }

    fun deleteBackup(backup: RootBackupFile): RootOpResult {
        val ok = runCatching { backup.file.delete() }.getOrDefault(false)
        return if (ok) RootOpResult(RootOpStatus.SUCCESS, "Backup deleted: ${backup.name}")
        else RootOpResult(RootOpStatus.FAILED, "Could not delete ${backup.name}")
    }

    // --------------------------------------------------------------- helpers

    private suspend fun copyDatabaseViaRoot(dbFile: File): ByteArray? {
        val tmp = File(app.cacheDir, "kimia-db-copy.db")
        val outcome = engine.execRegistered(
            RootOpIds.BACKUP_COPY,
            listOf(dbFile.absolutePath, tmp.absolutePath),
            RootModule.BACKUP
        )
        if (outcome.status != RootOpStatus.SUCCESS) return null
        return runCatching { tmp.readBytes() }.getOrNull()
    }

    private fun readZipEntries(zipBytes: ByteArray): Map<String, ByteArray> {
        val out = linkedMapOf<String, ByteArray>()
        ZipInputStream(ByteArrayInputStream(zipBytes)).use { zip ->
            var entry = zip.nextEntry
            while (entry != null) {
                if (!entry.isDirectory) {
                    out[entry.name] = zip.readBytes()
                }
                zip.closeEntry()
                entry = zip.nextEntry
            }
        }
        return out
    }
}
