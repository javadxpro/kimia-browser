package org.kimia.browser.ui.history

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.History
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Replay
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import org.kimia.browser.R
import org.kimia.browser.core.history.HistoryStats
import org.kimia.browser.core.model.HistoryEntry
import org.kimia.browser.core.url.UrlUtils
import org.kimia.browser.ui.browser.BrowserViewModel
import org.kimia.browser.ui.components.ConfirmDialog
import org.kimia.browser.ui.components.EmptyState
import org.kimia.browser.ui.components.FaviconImage
import org.kimia.browser.ui.components.KimiaIconButton
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun HistoryScreen(
    vm: BrowserViewModel,
    onBack: () -> Unit,
    onOpenUrl: (String) -> Unit
) {
    val scope = rememberCoroutineScope()
    val all by vm.app.history.all.collectAsState(initial = emptyList())
    val closed by vm.app.tabs.closedTabs.collectAsState(initial = emptyList())

    var query by remember { mutableStateOf("") }
    var showSearch by remember { mutableStateOf(false) }
    var searchResults by remember { mutableStateOf<List<HistoryEntry>>(emptyList()) }
    var selection by remember { mutableStateOf<Set<Long>>(emptySet()) }
    var clearDialog by remember { mutableStateOf<HistoryStats.ClearRange?>(null) }
    var menuExpanded by remember { mutableStateOf(false) }

    LaunchedEffect(query, showSearch) {
        searchResults = if (showSearch && query.isNotBlank()) {
            runCatching { vm.app.history.search(query) }.getOrDefault(emptyList())
        } else emptyList()
    }

    val displayEntries = if (showSearch) searchResults else all
    val groups = remember(displayEntries) { HistoryStats.groupByDay(displayEntries) }
    val stats = remember(all) { HistoryStats.compute(all) }
    val selecting = selection.isNotEmpty()

    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            KimiaIconButton(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back)) {
                if (selecting) selection = emptySet() else onBack()
            }
            if (selecting) {
                Text(
                    "${selection.size}",
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier.weight(1f).padding(start = 4.dp)
                )
                KimiaIconButton(Icons.Filled.Delete, stringResource(R.string.delete)) {
                    scope.launch {
                        vm.app.history.deleteByIds(selection.toList())
                        selection = emptySet()
                    }
                }
                KimiaIconButton(Icons.Filled.Close, stringResource(R.string.close)) { selection = emptySet() }
            } else if (showSearch) {
                OutlinedTextField(
                    value = query,
                    onValueChange = { query = it },
                    placeholder = { Text(stringResource(R.string.search_history)) },
                    singleLine = true,
                    modifier = Modifier.weight(1f),
                    leadingIcon = { Icon(Icons.Filled.Search, null) }
                )
            } else {
                Text(
                    stringResource(R.string.menu_history),
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier.weight(1f).padding(start = 4.dp)
                )
            }
            if (!selecting) {
                KimiaIconButton(Icons.Filled.Search, stringResource(R.string.search_history)) {
                    showSearch = !showSearch
                    if (!showSearch) query = ""
                }
                Box {
                    KimiaIconButton(Icons.Filled.MoreVert, "More") { menuExpanded = true }
                    DropdownMenu(expanded = menuExpanded, onDismissRequest = { menuExpanded = false }) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.clear_history)) },
                            onClick = { menuExpanded = false; clearDialog = HistoryStats.ClearRange.ALL }
                        )
                        DropdownMenuItem(
                            text = { Text("Clear last hour") },
                            onClick = { menuExpanded = false; clearDialog = HistoryStats.ClearRange.LAST_HOUR }
                        )
                        DropdownMenuItem(
                            text = { Text("Clear today") },
                            onClick = { menuExpanded = false; clearDialog = HistoryStats.ClearRange.TODAY }
                        )
                        DropdownMenuItem(
                            text = { Text("Clear last 7 days") },
                            onClick = { menuExpanded = false; clearDialog = HistoryStats.ClearRange.LAST_7_DAYS }
                        )
                        DropdownMenuItem(
                            text = { Text("Clear last 4 weeks") },
                            onClick = { menuExpanded = false; clearDialog = HistoryStats.ClearRange.LAST_4_WEEKS }
                        )
                    }
                }
            }
        }

        if (all.isNotEmpty() && !showSearch) {
            Card(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp),
                shape = RoundedCornerShape(16.dp)
            ) {
                Row(
                    Modifier.fillMaxWidth().padding(16.dp),
                    horizontalArrangement = Arrangement.SpaceEvenly
                ) {
                    StatCell(stringResource(R.string.total_visits), "${stats.totalVisits}")
                    StatCell(stringResource(R.string.unique_sites), "${stats.uniqueSites}")
                    StatCell(stringResource(R.string.menu_history), "${stats.totalEntries}")
                }
            }
        }

        if (displayEntries.isEmpty() && closed.isEmpty()) {
            EmptyState(Icons.Filled.History, stringResource(R.string.no_items))
        } else {
            LazyColumn(
                Modifier.fillMaxSize().padding(horizontal = 8.dp),
                contentPadding = PaddingValues(bottom = 16.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp)
            ) {
                if (closed.isNotEmpty() && !showSearch) {
                    item {
                        Text(
                            stringResource(R.string.reopen_closed_tab),
                            style = MaterialTheme.typography.titleSmall,
                            color = MaterialTheme.colorScheme.primary,
                            modifier = Modifier.padding(start = 8.dp, top = 10.dp, bottom = 4.dp)
                        )
                    }
                    items(closed.take(10), key = { "closed-${it.id}" }) { ct ->
                        Card(
                            modifier = Modifier.fillMaxWidth().clickable { vm.reopenClosedFromDb(ct); onBack() },
                            shape = RoundedCornerShape(14.dp)
                        ) {
                            Row(Modifier.padding(14.dp), verticalAlignment = Alignment.CenterVertically) {
                                Icon(Icons.Filled.Replay, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                                Spacer(Modifier.width(12.dp))
                                Column(Modifier.weight(1f)) {
                                    Text(ct.title.ifBlank { ct.url }, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
                                    Text(UrlUtils.displayHost(ct.url), maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                }
                                KimiaIconButton(Icons.Filled.Delete, stringResource(R.string.delete)) {
                                    scope.launch { vm.app.tabs.deleteClosedTab(ct.id) }
                                }
                            }
                        }
                    }
                }

                groups.forEach { group ->
                    item(key = "head-${group.label}") {
                        Text(
                            localizeDayLabel(group.label),
                            style = MaterialTheme.typography.titleSmall,
                            color = MaterialTheme.colorScheme.primary,
                            modifier = Modifier.padding(start = 8.dp, top = 14.dp, bottom = 4.dp)
                        )
                    }
                    items(group.entries, key = { it.id }) { entry ->
                        val isSelected = entry.id in selection
                        Card(
                            modifier = Modifier.fillMaxWidth().combinedClickable(
                                onClick = {
                                    if (selecting) {
                                        selection = if (isSelected) selection - entry.id else selection + entry.id
                                    } else onOpenUrl(entry.url)
                                },
                                onLongClick = { selection = selection + entry.id }
                            ),
                            shape = RoundedCornerShape(14.dp)
                        ) {
                            Row(
                                Modifier
                                    .padding(horizontal = 12.dp, vertical = 10.dp)
                                    .background(if (isSelected) MaterialTheme.colorScheme.primaryContainer.copy(alpha = 0.5f) else androidx.compose.ui.graphics.Color.Transparent),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                if (selecting) {
                                    Checkbox(checked = isSelected, onCheckedChange = { checked ->
                                        selection = if (checked) selection + entry.id else selection - entry.id
                                    })
                                    Spacer(Modifier.width(4.dp))
                                }
                                FaviconImage(entry.url, size = 36.dp)
                                Spacer(Modifier.width(12.dp))
                                Column(Modifier.weight(1f)) {
                                    Text(
                                        entry.title.ifBlank { entry.url },
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                        style = MaterialTheme.typography.bodyMedium
                                    )
                                    Text(
                                        UrlUtils.displayHost(entry.url) + " · " + formatTime(entry.visitTime) + if (entry.visitCount > 1) " · ×${entry.visitCount}" else "",
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant
                                    )
                                }
                                if (!selecting) {
                                    KimiaIconButton(Icons.Filled.Delete, stringResource(R.string.delete)) {
                                        scope.launch { vm.app.history.deleteById(entry.id) }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    clearDialog?.let { range ->
        ConfirmDialog(
            title = stringResource(R.string.clear_history),
            message = when (range) {
                HistoryStats.ClearRange.ALL -> "Delete all browsing history?"
                HistoryStats.ClearRange.LAST_HOUR -> "Delete history older than the last hour?"
                HistoryStats.ClearRange.TODAY -> "Delete history from before today?"
                HistoryStats.ClearRange.LAST_7_DAYS -> "Delete history older than 7 days?"
                HistoryStats.ClearRange.LAST_4_WEEKS -> "Delete history older than 4 weeks?"
            },
            confirmLabel = stringResource(R.string.clear_history),
            onConfirm = {
                scope.launch {
                    val cutoff = HistoryStats.cutoffFor(range)
                    if (range == HistoryStats.ClearRange.ALL) vm.app.history.clearAll()
                    else vm.app.history.clearOlderThan(cutoff)
                    selection = emptySet()
                    clearDialog = null
                }
            },
            onDismiss = { clearDialog = null }
        )
    }

    @Suppress("unused") val unused = Icons.Filled.CheckCircle
}

@Composable
private fun StatCell(label: String, value: String) {
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Text(value, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
        Text(label, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun localizeDayLabel(label: String): String {
    return when (label) {
        "Today" -> stringResource(R.string.today)
        "Yesterday" -> stringResource(R.string.yesterday)
        else -> label
    }
}

private fun formatTime(millis: Long): String =
    SimpleDateFormat("HH:mm", Locale.getDefault()).format(Date(millis))
