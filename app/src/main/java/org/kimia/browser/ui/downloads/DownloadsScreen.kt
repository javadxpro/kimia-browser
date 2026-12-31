package org.kimia.browser.ui.downloads

import android.net.Uri
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Cancel
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.CloudDownload
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.OpenInBrowser
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Share
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import org.kimia.browser.R
import org.kimia.browser.core.download.DownloadCore
import org.kimia.browser.core.model.DownloadRecord
import org.kimia.browser.core.model.DownloadStatus
import org.kimia.browser.ui.browser.BrowserViewModel
import org.kimia.browser.ui.components.ConfirmDialog
import org.kimia.browser.ui.components.EmptyState
import org.kimia.browser.ui.components.KimiaIconButton
import org.kimia.browser.util.AppIntents
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

@Composable
fun DownloadsScreen(
    vm: BrowserViewModel,
    onBack: () -> Unit
) {
    val scope = rememberCoroutineScope()
    val records by vm.downloads.collectAsState()
    var menuExpanded by remember { mutableStateOf(false) }
    var confirmClear by remember { mutableStateOf(false) }
    var confirmDelete by remember { mutableStateOf<DownloadRecord?>(null) }

    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            KimiaIconButton(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back), onClick = onBack)
            Text(
                stringResource(R.string.downloads),
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.weight(1f).padding(start = 4.dp)
            )
            Box {
                KimiaIconButton(Icons.Filled.MoreVert, "More") { menuExpanded = true }
                DropdownMenu(expanded = menuExpanded, onDismissRequest = { menuExpanded = false }) {
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.clear_download_history)) },
                        onClick = { menuExpanded = false; confirmClear = true }
                    )
                }
            }
        }

        if (records.isEmpty()) {
            EmptyState(Icons.Filled.CloudDownload, stringResource(R.string.no_items))
        } else {
            LazyColumn(
                Modifier.fillMaxSize().padding(horizontal = 12.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                items(records, key = { it.id }) { record ->
                    DownloadCard(
                        vm = vm,
                        record = record,
                        onRequestDelete = { confirmDelete = record }
                    )
                }
            }
        }
    }

    if (confirmClear) {
        ConfirmDialog(
            title = stringResource(R.string.clear_download_history),
            message = "Download records will be removed. Downloaded files on your device are kept.",
            confirmLabel = stringResource(R.string.clear_download_history),
            onConfirm = {
                scope.launch { vm.downloadEngine.clearHistory() }
                confirmClear = false
            },
            onDismiss = { confirmClear = false }
        )
    }

    confirmDelete?.let { record ->
        AlertDialog(
            onDismissRequest = { confirmDelete = null },
            title = { Text(stringResource(R.string.delete_download)) },
            text = { Text(record.fileName) },
            confirmButton = {
                TextButton(onClick = {
                    scope.launch { vm.downloadEngine.deleteDownload(record.id) }
                    confirmDelete = null
                }) { Text(stringResource(R.string.delete)) }
            },
            dismissButton = { TextButton(onClick = { confirmDelete = null }) { Text(stringResource(R.string.cancel)) } }
        )
    }
}

@Composable
private fun DownloadCard(vm: BrowserViewModel, record: DownloadRecord, onRequestDelete: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val percent = DownloadCore.progressPercent(record)
    val isActive = record.status == DownloadStatus.RUNNING || record.status == DownloadStatus.QUEUED

    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(16.dp)
    ) {
        Column(Modifier.padding(14.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(
                    Modifier.size(48.dp).background(MaterialTheme.colorScheme.primaryContainer, RoundedCornerShape(12.dp)),
                    contentAlignment = Alignment.Center
                ) {
                    Icon(
                        imageVector = if (record.status == DownloadStatus.COMPLETED) Icons.Filled.CheckCircle else Icons.Filled.CloudDownload,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.primary
                    )
                }
                Spacer(Modifier.width(12.dp))
                Column(Modifier.weight(1f)) {
                    Text(record.fileName, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    Text(
                        listOfNotNull(
                            DownloadCore.statusLabel(record.status),
                            if (record.totalBytes > 0) DownloadCore.formatBytes(record.totalBytes) else null,
                            formatDate(record.createdAt)
                        ).joinToString(" · "),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    if (record.status == DownloadStatus.FAILED && !record.errorMessage.isNullOrBlank()) {
                        Text(record.errorMessage!!, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    }
                }
            }

            if (isActive || record.status == DownloadStatus.PAUSED) {
                Spacer(Modifier.padding(top = 8.dp))
                if (percent >= 0) {
                    LinearProgressIndicator(
                        progress = { percent / 100f },
                        modifier = Modifier.fillMaxWidth()
                    )
                    Text(
                        "$percent% · ${DownloadCore.formatBytes(record.downloadedBytes)}" +
                            if (record.totalBytes > 0) " / ${DownloadCore.formatBytes(record.totalBytes)}" else "",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(top = 4.dp)
                    )
                } else {
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                    Text(
                        DownloadCore.formatBytes(record.downloadedBytes),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(top = 4.dp)
                    )
                }
            }

            Row(
                Modifier.fillMaxWidth().padding(top = 6.dp),
                horizontalArrangement = Arrangement.End,
                verticalAlignment = Alignment.CenterVertically
            ) {
                when (record.status) {
                    DownloadStatus.RUNNING, DownloadStatus.QUEUED -> {
                        KimiaIconButton(Icons.Filled.Pause, stringResource(R.string.pause_download)) {
                            vm.downloadEngine.pause(record.id)
                        }
                        KimiaIconButton(Icons.Filled.Cancel, stringResource(R.string.cancel_download)) {
                            vm.downloadEngine.cancel(record.id)
                        }
                    }
                    DownloadStatus.PAUSED -> {
                        KimiaIconButton(Icons.Filled.PlayArrow, stringResource(R.string.resume_download)) {
                            vm.downloadEngine.resume(record.id)
                        }
                        KimiaIconButton(Icons.Filled.Cancel, stringResource(R.string.cancel_download)) {
                            vm.downloadEngine.cancel(record.id)
                        }
                    }
                    DownloadStatus.FAILED -> {
                        KimiaIconButton(Icons.Filled.Refresh, stringResource(R.string.retry_download)) {
                            vm.downloadEngine.retry(record.id)
                        }
                    }
                    DownloadStatus.COMPLETED -> {
                        val localUri = record.localUri
                        KimiaIconButton(Icons.Filled.OpenInBrowser, stringResource(R.string.open_file)) {
                            if (localUri != null) openDownloaded(context, localUri, record.mimeType)
                        }
                        KimiaIconButton(Icons.Filled.Share, stringResource(R.string.share_file)) {
                            if (localUri != null) shareDownloaded(context, localUri, record.mimeType, record.fileName)
                        }
                    }
                }
                KimiaIconButton(Icons.Filled.Delete, stringResource(R.string.delete_download)) { onRequestDelete() }
            }
        }
    }
    @Suppress("unused") val unusedScope = scope
}

private fun openDownloaded(context: android.content.Context, localUri: String, mimeType: String) {
    val uri = runCatching { Uri.parse(localUri) }.getOrNull() ?: return
    if (uri.scheme == "file") {
        val path = uri.path ?: return
        AppIntents.openFile(context, File(path), mimeType)
    } else {
        AppIntents.openUri(context, uri, mimeType)
    }
}

private fun shareDownloaded(context: android.content.Context, localUri: String, mimeType: String, fileName: String) {
    val uri = runCatching { Uri.parse(localUri) }.getOrNull() ?: return
    if (uri.scheme == "file") {
        val path = uri.path ?: return
        AppIntents.shareFile(context, File(path), mimeType)
    } else {
        AppIntents.shareUri(context, uri, mimeType)
    }
    @Suppress("UNUSED_EXPRESSION") fileName
}

private fun formatDate(millis: Long): String =
    SimpleDateFormat("yyyy-MM-dd HH:mm", Locale.getDefault()).format(Date(millis))
