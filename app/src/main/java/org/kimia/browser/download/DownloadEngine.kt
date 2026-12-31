package org.kimia.browser.download

import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.StatFs
import android.provider.MediaStore
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.documentfile.provider.DocumentFile
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.kimia.browser.KimiaApplication
import org.kimia.browser.R
import org.kimia.browser.core.download.DownloadCore
import org.kimia.browser.core.model.DownloadRecord
import org.kimia.browser.core.model.DownloadStatus
import org.kimia.browser.data.repo.DownloadRepository
import java.io.File
import java.io.RandomAccessFile
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.ConcurrentHashMap

/**
 * In-process download engine with pause/resume (HTTP Range), a foreground
 * service host ([DownloadService]) and durable state in Room.
 *
 * Bytes land in a private ".part" file first so resume is a simple append;
 * on completion the file is published to MediaStore Downloads (or the user's
 * chosen Storage Access Framework folder). Interrupted downloads are resumed
 * on the next launch via [restorePendingDownloads].
 */
class DownloadEngine(
    private val appContext: Context,
    private val repository: DownloadRepository
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val jobs = ConcurrentHashMap<String, Job>()
    private val _records = MutableStateFlow<List<DownloadRecord>>(emptyList())
    val records: StateFlow<List<DownloadRecord>> = _records.asStateFlow()

    init {
        scope.launch {
            repository.all.collect { _records.value = it }
        }
    }

    // ------------------------------------------------------------------ API

    /**
     * Enqueues a download. [destinationTreeUri] is an optional SAF tree Uri;
     * when null the default Downloads location is used.
     */
    suspend fun enqueue(
        url: String,
        suggestedFileName: String?,
        mimeType: String?,
        cookies: String? = null,
        userAgent: String? = null,
        referer: String? = null,
        doNotTrack: Boolean = false,
        destinationTreeUri: String? = null,
        notificationPermissionGranted: Boolean = true
    ): Result<DownloadRecord> {
        val existingNames = repository.allFileNames()
        val record = DownloadCore.newRecord(url, suggestedFileName, mimeType)
        record.fileName = DownloadCore.dedupeFileName(record.fileName, existingNames)
        record.destination = destinationTreeUri ?: ""
        // Free-space pre-flight (best effort).
        if (!hasFreeSpaceHint()) {
            record.status = DownloadStatus.FAILED
            record.errorMessage = "Insufficient storage"
            repository.insert(record)
            return Result.failure(IllegalStateException("Insufficient storage"))
        }
        repository.insert(record)
        startServiceIfNeeded()
        launchDownload(record.id, url, cookies, userAgent, referer, doNotTrack, destinationTreeUri)
        return Result.success(record)
    }

    fun pause(id: String) {
        jobs[id]?.cancel(CancellationException("Paused by user"))
        jobs.remove(id)
        scope.launch {
            repository.byId(id)?.let { rec ->
                if (rec.status == DownloadStatus.RUNNING || rec.status == DownloadStatus.QUEUED) {
                    rec.status = DownloadStatus.PAUSED
                    repository.update(rec)
                }
            }
        }
    }

    fun resume(id: String) {
        scope.launch {
            val rec = repository.byId(id) ?: return@launch
            if (rec.status != DownloadStatus.PAUSED && rec.status != DownloadStatus.FAILED) return@launch
            rec.status = DownloadStatus.QUEUED
            rec.errorMessage = null
            repository.update(rec)
            startServiceIfNeeded()
            launchDownload(id, rec.url, null, null, null, false, rec.destination.ifBlank { null })
        }
    }

    fun cancel(id: String) {
        jobs[id]?.cancel(CancellationException("Cancelled by user"))
        jobs.remove(id)
        scope.launch {
            repository.byId(id)?.let { rec ->
                rec.status = DownloadStatus.CANCELLED
                rec.finishedAt = System.currentTimeMillis()
                repository.update(rec)
                deletePartial(rec.id)
            }
        }
    }

    fun retry(id: String) {
        scope.launch {
            val rec = repository.byId(id) ?: return@launch
            deletePartial(rec.id)
            rec.downloadedBytes = 0
            rec.status = DownloadStatus.QUEUED
            rec.errorMessage = null
            rec.finishedAt = 0
            repository.update(rec)
            startServiceIfNeeded()
            launchDownload(id, rec.url, null, null, null, false, rec.destination.ifBlank { null })
        }
    }

    /** Deletes both the database record and the downloaded file. */
    suspend fun deleteDownload(id: String) {
        jobs[id]?.cancel()
        jobs.remove(id)
        val rec = repository.byId(id)
        deletePartial(id)
        rec?.localUri?.let { uriStr ->
            runCatching {
                val uri = Uri.parse(uriStr)
                if (uri.scheme == "content") appContext.contentResolver.delete(uri, null, null)
                else if (uri.scheme == "file") File(uri.path ?: "").delete()
            }
        }
        repository.deleteRecord(id)
    }

    suspend fun clearHistory() {
        val active = jobs.keys.toList()
        active.forEach { jobs[it]?.cancel() }
        jobs.clear()
        repository.clearHistory()
    }

    /** Called on app start: re-queues downloads that were running/paused. */
    suspend fun restorePendingDownloads() {
        val pending = repository.active()
        pending.forEach { rec ->
            if (rec.status == DownloadStatus.RUNNING) {
                rec.status = DownloadStatus.QUEUED
                repository.update(rec)
            }
            if (rec.status == DownloadStatus.QUEUED) {
                launchDownload(rec.id, rec.url, null, null, null, false, rec.destination.ifBlank { null })
            }
        }
        if (pending.isNotEmpty()) startServiceIfNeeded()
    }

    fun hasActiveDownloads(): Boolean = jobs.isNotEmpty()

    // ------------------------------------------------------------- internals

    private fun startServiceIfNeeded() {
        runCatching {
            val intent = Intent(appContext, DownloadService::class.java)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                appContext.startForegroundService(intent)
            } else {
                appContext.startService(intent)
            }
        }
    }

    private fun partialFile(id: String): File {
        val dir = File(appContext.cacheDir, "downloads").apply { mkdirs() }
        return File(dir, "$id.part")
    }

    private fun deletePartial(id: String) {
        runCatching { partialFile(id).delete() }
    }

    private fun launchDownload(
        id: String,
        url: String,
        cookies: String?,
        userAgent: String?,
        referer: String?,
        doNotTrack: Boolean,
        destinationTreeUri: String?
    ) {
        if (jobs.containsKey(id)) return
        val job = scope.launch {
            runDownload(id, url, cookies, userAgent, referer, doNotTrack, destinationTreeUri)
        }
        jobs[id] = job
        job.invokeOnCompletion { jobs.remove(id) }
    }

    private suspend fun runDownload(
        id: String,
        url: String,
        cookies: String?,
        userAgent: String?,
        referer: String?,
        doNotTrack: Boolean,
        destinationTreeUri: String?
    ) {
        var connection: HttpURLConnection? = null
        try {
            val record = repository.byId(id) ?: return
            val part = partialFile(id)
            var downloaded = if (part.exists()) part.length() else 0L
            if (record.downloadedBytes > downloaded) downloaded = record.downloadedBytes

            record.status = DownloadStatus.RUNNING
            repository.update(record)

            connection = (URL(url).openConnection() as HttpURLConnection).apply {
                instanceFollowRedirects = true
                connectTimeout = 30_000
                readTimeout = 30_000
                userAgent?.let { setRequestProperty("User-Agent", it) }
                cookies?.let { if (it.isNotBlank()) setRequestProperty("Cookie", it) }
                referer?.let { if (it.isNotBlank()) setRequestProperty("Referer", it) }
                if (doNotTrack) setRequestProperty("DNT", "1")
                if (downloaded > 0) setRequestProperty("Range", "bytes=$downloaded-")
            }
            val code = connection.responseCode
            val rangeAccepted = code == HttpURLConnection.HTTP_PARTIAL
            if (code != HttpURLConnection.HTTP_OK && !rangeAccepted) {
                throw IllegalStateException("HTTP $code")
            }
            if (!rangeAccepted && downloaded > 0) downloaded = 0 // server ignored Range

            val contentLength = connection.contentLengthLong
            val total = when {
                contentLength > 0 && rangeAccepted -> downloaded + contentLength
                contentLength > 0 -> contentLength
                record.totalBytes > 0 -> record.totalBytes
                else -> -1L
            }
            val finalMime = connection.contentType?.substringBefore(';')?.trim()
                ?.takeIf { it.isNotBlank() } ?: record.mimeType

            val raf = RandomAccessFile(part, "rw")
            try {
                if (downloaded == 0L) raf.setLength(0)
                raf.seek(downloaded)
                connection.inputStream.use { input ->
                    val buffer = ByteArray(64 * 1024)
                    var lastSync = 0L
                    var read: Int
                    while (input.read(buffer).also { read = it } != -1) {
                        raf.write(buffer, 0, read)
                        downloaded += read
                        val now = System.currentTimeMillis()
                        if (now - lastSync > 400) {
                            lastSync = now
                            val current = repository.byId(id) ?: break
                            current.downloadedBytes = downloaded
                            if (total > 0) current.totalBytes = total
                            current.mimeType = finalMime
                            repository.update(current)
                        }
                    }
                }
            } finally {
                raf.close()
            }

            // Publish to destination.
            val publishedUri = withContext(Dispatchers.IO) {
                publishFile(part, record.fileName, finalMime, destinationTreeUri)
            }
            val done = repository.byId(id) ?: return
            done.downloadedBytes = downloaded
            if (total > 0) done.totalBytes = total
            done.mimeType = finalMime
            done.status = DownloadStatus.COMPLETED
            done.localUri = publishedUri?.toString()
            done.finishedAt = System.currentTimeMillis()
            done.errorMessage = null
            repository.update(done)
            deletePartial(id)
            notifyFinished(done, success = true)
        } catch (e: CancellationException) {
            // Pause/cancel path updates status separately; keep partial bytes.
            runCatching {
                val rec = repository.byId(id)
                val partLen = partialFile(id).length()
                if (rec != null) {
                    rec.downloadedBytes = partLen
                    if (rec.status == DownloadStatus.RUNNING) {
                        rec.status = DownloadStatus.PAUSED
                    }
                    repository.update(rec)
                }
            }
        } catch (e: Exception) {
            runCatching {
                val rec = repository.byId(id)
                if (rec != null) {
                    rec.status = DownloadStatus.FAILED
                    rec.errorMessage = e.message ?: "Download failed"
                    rec.downloadedBytes = partialFile(id).length()
                    rec.finishedAt = System.currentTimeMillis()
                    repository.update(rec)
                    notifyFinished(rec, success = false)
                }
            }
        } finally {
            connection?.disconnect()
        }
    }

    private fun publishFile(part: File, fileName: String, mimeType: String, treeUri: String?): Uri? {
        // 1) User-chosen SAF folder.
        if (!treeUri.isNullOrBlank()) {
            runCatching {
                val tree = DocumentFile.fromTreeUri(appContext, Uri.parse(treeUri))
                val created = tree?.createFile(mimeType.ifBlank { "application/octet-stream" }, fileName)
                if (created != null) {
                    appContext.contentResolver.openOutputStream(created.uri)?.use { out ->
                        part.inputStream().use { it.copyTo(out) }
                    }
                    return created.uri
                }
            }
        }
        // 2) MediaStore Downloads (API 29+).
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            runCatching {
                val values = ContentValues().apply {
                    put(MediaStore.Downloads.DISPLAY_NAME, fileName)
                    put(MediaStore.Downloads.MIME_TYPE, mimeType.ifBlank { "application/octet-stream" })
                    put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/KIMIA")
                    put(MediaStore.Downloads.IS_PENDING, 1)
                }
                val uri = appContext.contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                    ?: return@runCatching null
                appContext.contentResolver.openOutputStream(uri)?.use { out ->
                    part.inputStream().use { it.copyTo(out) }
                }
                values.clear()
                values.put(MediaStore.Downloads.IS_PENDING, 0)
                appContext.contentResolver.update(uri, values, null, null)
                return uri
            }
        }
        // 3) App-external Downloads folder (API < 29 and fallback).
        val dir = appContext.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS)
            ?: File(appContext.filesDir, "downloads")
        dir.mkdirs()
        val dest = File(dir, fileName)
        part.inputStream().use { input -> dest.outputStream().use { input.copyTo(it) } }
        return Uri.fromFile(dest)
    }

    private fun hasFreeSpaceHint(): Boolean {
        return try {
            val base = appContext.getExternalFilesDir(null) ?: appContext.filesDir
            val stat = StatFs(base.path)
            val available = stat.availableBytes
            available > 10L * 1024 * 1024 // keep a 10 MB safety margin
        } catch (e: Exception) {
            true
        }
    }

    private fun notifyFinished(record: DownloadRecord, success: Boolean) {
        val settings = KimiaApplication.from(appContext).currentSettings
        if (!settings.downloadNotifications) return
        val notification = NotificationCompat.Builder(appContext, DownloadService.CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_download)
            .setContentTitle(record.fileName)
            .setContentText(if (success) "Download complete" else "Download failed: ${record.errorMessage ?: ""}")
            .setAutoCancel(true)
            .setOnlyAlertOnce(true)
            .build()
        runCatching {
            NotificationManagerCompat.from(appContext)
                .notify(record.id.hashCode(), notification)
        }
    }
}
