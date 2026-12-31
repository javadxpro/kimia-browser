package org.kimia.browser.download

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import org.kimia.browser.KimiaApplication
import org.kimia.browser.R
import org.kimia.browser.core.download.DownloadCore
import org.kimia.browser.core.model.DownloadStatus

/**
 * Foreground service hosting the download engine. Shows one aggregated
 * notification for all active downloads and stops itself when the queue
 * empties. Started from the foreground by [DownloadEngine] only.
 */
class DownloadService : Service() {

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private var collectStarted = false

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        ensureChannel()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        startForeground(NOTIFICATION_ID, buildNotification("Preparing downloads…", 0, true))
        if (!collectStarted) {
            collectStarted = true
            scope.launch {
                val engine = KimiaApplication.from(this@DownloadService).downloadEngine
                engine.records.collectLatest { records ->
                    val active = records.filter {
                        it.status == DownloadStatus.RUNNING || it.status == DownloadStatus.QUEUED
                    }
                    if (active.isEmpty()) {
                        stopForeground(STOP_FOREGROUND_REMOVE)
                        stopSelf()
                    } else {
                        val first = active.first()
                        val pct = DownloadCore.progressPercent(first)
                        val title = if (active.size > 1) {
                            "${first.fileName} (+${active.size - 1} more)"
                        } else first.fileName
                        val text = if (pct >= 0) "$pct% — ${DownloadCore.formatBytes(first.downloadedBytes)}" +
                            (if (first.totalBytes > 0) " of ${DownloadCore.formatBytes(first.totalBytes)}" else "")
                        else DownloadCore.formatBytes(first.downloadedBytes)
                        val manager = getSystemService(NotificationManager::class.java)
                        manager.notify(NOTIFICATION_ID, buildNotification(title, pct, pct < 0, text))
                    }
                }
            }
        }
        return START_STICKY
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    private fun buildNotification(title: String, progress: Int, indeterminate: Boolean, text: String? = null): Notification {
        val builder = NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_download)
            .setContentTitle(title)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setPriority(NotificationCompat.PRIORITY_LOW)
        text?.let { builder.setContentText(it) }
        if (indeterminate) builder.setProgress(0, 0, true)
        else if (progress > 0) builder.setProgress(100, progress, false)
        return builder.build()
    }

    private fun ensureChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val manager = getSystemService(NotificationManager::class.java)
            if (manager.getNotificationChannel(CHANNEL_ID) == null) {
                val channel = NotificationChannel(
                    CHANNEL_ID,
                    "Downloads",
                    NotificationManager.IMPORTANCE_LOW
                ).apply {
                    description = "Download progress"
                }
                manager.createNotificationChannel(channel)
            }
        }
    }

    companion object {
        const val CHANNEL_ID = "kimia_downloads"
        const val NOTIFICATION_ID = 1001
    }
}
