package org.kimia.browser.core.download

import org.kimia.browser.core.model.DownloadRecord
import org.kimia.browser.core.model.DownloadStatus
import java.util.UUID

/**
 * Pure download-domain logic: filename derivation/deduplication, MIME
 * detection, progress computation and the pause/resume state machine.
 * Actual byte transfer is done by Android's DownloadManager (system queue,
 * notifications, pause/resume where supported).
 */
object DownloadCore {

    fun newRecord(
        url: String,
        suggestedFileName: String?,
        mimeType: String?,
        destination: String = ""
    ): DownloadRecord {
        val name = fileNameFrom(url, suggestedFileName)
        return DownloadRecord(
            id = UUID.randomUUID().toString(),
            url = url,
            fileName = name,
            mimeType = mimeType?.substringBefore(';')?.trim()?.lowercase() ?: mimeTypeFromExtension(name),
            status = DownloadStatus.QUEUED,
            createdAt = System.currentTimeMillis(),
            destination = destination
        )
    }

    fun fileNameFrom(url: String, suggestedFileName: String?): String {
        val fromSuggestion = suggestedFileName?.trim()?.substringAfterLast('/')?.substringAfterLast('\\')
        if (!fromSuggestion.isNullOrEmpty()) return sanitize(fromSuggestion)
        var path = url.substringBefore('?').substringBefore('#')
        val schemeEnd = path.indexOf("://")
        if (schemeEnd >= 0) path = path.substring(schemeEnd + 3)
        val slash = path.indexOf('/')
        val filePart = if (slash >= 0) path.substring(slash + 1) else path
        val candidate = filePart.substringAfterLast('/').trim()
        if (candidate.isNotEmpty() && candidate.contains('.')) return sanitize(urlDecode(candidate))
        val host = path.substringBefore('/')
        return sanitize(host.ifBlank { "download" })
    }

    /** Resolves collisions: report.pdf -> report (1).pdf -> report (2).pdf … */
    fun dedupeFileName(name: String, existing: Set<String>): String {
        if (name !in existing) return name
        val dot = name.lastIndexOf('.')
        val base = if (dot > 0) name.substring(0, dot) else name
        val ext = if (dot > 0) name.substring(dot) else ""
        var i = 1
        while (true) {
            val candidate = "$base ($i)$ext"
            if (candidate !in existing) return candidate
            i++
        }
    }

    fun sanitize(name: String): String {
        var out = name.trim()
        out = out.replace(Regex("""[\\/:*?"<>|]"""), "_")
        out = out.replace(Regex("""\s+"""), " ")
        if (out.isBlank() || out == "." || out == "..") out = "download"
        return out.take(200)
    }

    fun urlDecode(s: String): String {
        val sb = StringBuilder()
        var i = 0
        while (i < s.length) {
            val c = s[i]
            if (c == '%' && i + 2 < s.length) {
                val v = s.substring(i + 1, i + 3).toIntOrNull(16)
                if (v != null) { sb.append(v.toChar()); i += 3 } else { sb.append(c); i++ }
            } else { sb.append(c); i++ }
        }
        return sb.toString()
    }

    fun mimeTypeFromExtension(fileName: String): String {
        val ext = fileName.substringAfterLast('.', "").lowercase()
        return MIME_BY_EXTENSION[ext] ?: "application/octet-stream"
    }

    fun extensionOf(fileName: String): String = fileName.substringAfterLast('.', "").lowercase()

    fun isSupportedResume(status: String): Boolean = status == DownloadStatus.PAUSED || status == DownloadStatus.FAILED

    /** Percent complete 0..100, or -1 when the total size is unknown. */
    fun progressPercent(record: DownloadRecord): Int {
        if (record.status == DownloadStatus.COMPLETED) return 100
        if (record.totalBytes <= 0) return -1
        return ((record.downloadedBytes * 100) / record.totalBytes).toInt().coerceIn(0, 100)
    }

    fun formatBytes(bytes: Long): String {
        if (bytes < 0) return "Unknown size"
        if (bytes < 1024) return "$bytes B"
        val units = arrayOf("KB", "MB", "GB", "TB")
        var value = bytes.toDouble()
        var unit = -1
        while (value >= 1024 && unit < units.size - 1) { value /= 1024; unit++ }
        return "%.1f %s".format(value, units[unit])
    }

    /** Human label for a status (UI maps these to localized strings). */
    fun statusLabel(status: String): String = when (status) {
        DownloadStatus.QUEUED -> "Queued"
        DownloadStatus.RUNNING -> "Downloading"
        DownloadStatus.PAUSED -> "Paused"
        DownloadStatus.COMPLETED -> "Completed"
        DownloadStatus.FAILED -> "Failed"
        DownloadStatus.CANCELLED -> "Cancelled"
        else -> status
    }

    private val MIME_BY_EXTENSION = mapOf(
        "pdf" to "application/pdf", "zip" to "application/zip", "rar" to "application/x-rar-compressed",
        "7z" to "application/x-7z-compressed", "tar" to "application/x-tar", "gz" to "application/gzip",
        "apk" to "application/vnd.android.package-archive", "dmg" to "application/x-apple-diskimage",
        "iso" to "application/x-iso9660-image", "img" to "application/octet-stream",
        "png" to "image/png", "jpg" to "image/jpeg", "jpeg" to "image/jpeg", "gif" to "image/gif",
        "webp" to "image/webp", "svg" to "image/svg+xml", "bmp" to "image/bmp", "ico" to "image/x-icon",
        "mp3" to "audio/mpeg", "wav" to "audio/wav", "ogg" to "audio/ogg", "flac" to "audio/flac",
        "m4a" to "audio/mp4", "aac" to "audio/aac",
        "mp4" to "video/mp4", "mkv" to "video/x-matroska", "webm" to "video/webm", "mov" to "video/quicktime",
        "avi" to "video/x-msvideo", "3gp" to "video/3gpp",
        "doc" to "application/msword",
        "docx" to "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" to "application/vnd.ms-excel",
        "xlsx" to "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" to "application/vnd.ms-powerpoint",
        "pptx" to "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "txt" to "text/plain", "html" to "text/html", "htm" to "text/html", "csv" to "text/csv",
        "json" to "application/json", "xml" to "application/xml",
        "bin" to "application/octet-stream", "exe" to "application/octet-stream"
    )
}
