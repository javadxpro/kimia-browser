package org.kimia.browser.ui.settings

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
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
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import org.kimia.browser.R
import org.kimia.browser.core.history.HistoryStats
import org.kimia.browser.ui.browser.BrowserViewModel
import org.kimia.browser.ui.components.ConfirmDialog
import org.kimia.browser.ui.components.KimiaIconButton
import org.kimia.browser.ui.components.SectionCard

@Composable
fun SettingsScaffold(
    title: String,
    onBack: () -> Unit,
    content: androidx.compose.foundation.lazy.LazyListScope.() -> Unit
) {
    BackHandler { onBack() }
    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            KimiaIconButton(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back), onBack)
            Text(
                title,
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.weight(1f).padding(start = 4.dp),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
        }
        LazyColumn(Modifier.fillMaxSize().padding(bottom = 16.dp)) {
            content()
        }
    }
}

@Composable
fun SwitchRow(
    title: String,
    subtitle: String? = null,
    checked: Boolean,
    onChange: (Boolean) -> Unit
) {
    Row(
        Modifier.fillMaxWidth().clickable { onChange(!checked) }.padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyLarge)
            if (subtitle != null) {
                Text(subtitle, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        Switch(checked = checked, onCheckedChange = onChange)
    }
}

@Composable
fun ChoiceRow(
    title: String,
    currentLabel: String,
    options: List<String>,
    onPick: (Int) -> Unit
) {
    var open by remember { mutableStateOf(false) }
    Row(
        Modifier.fillMaxWidth().clickable { open = true }.padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyLarge)
            Text(currentLabel, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    if (open) {
        AlertDialog(
            onDismissRequest = { open = false },
            title = { Text(title) },
            text = {
                Column {
                    options.forEachIndexed { index, label ->
                        Row(
                            Modifier.fillMaxWidth().clickable {
                                onPick(index)
                                open = false
                            }.padding(vertical = 12.dp, horizontal = 4.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Text(label, Modifier.weight(1f), fontWeight = if (label == currentLabel) FontWeight.Bold else FontWeight.Normal)
                            if (label == currentLabel) {
                                Text("✓", color = MaterialTheme.colorScheme.primary, fontWeight = FontWeight.Bold)
                            }
                        }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { open = false }) { Text(stringResource(R.string.close)) } }
        )
    }
}

@Composable
fun SliderRow(
    title: String,
    valueLabel: String,
    value: Float,
    valueRange: ClosedFloatingPointRange<Float>,
    steps: Int = 0,
    onChange: (Float) -> Unit
) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(title, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
            Text(valueLabel, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.primary, fontWeight = FontWeight.Medium)
        }
        Slider(value = value, onValueChange = onChange, valueRange = valueRange, steps = steps)
    }
}

@Composable
fun ActionRow(
    title: String,
    subtitle: String? = null,
    destructive: Boolean = false,
    trailing: String? = null,
    onClick: () -> Unit
) {
    Row(
        Modifier.fillMaxWidth().clickable { onClick() }.padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Column(Modifier.weight(1f)) {
            Text(
                title,
                style = MaterialTheme.typography.bodyLarge,
                color = if (destructive) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface
            )
            if (subtitle != null) {
                Text(subtitle, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
        }
        if (trailing != null) {
            Text(trailing, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Spacer(Modifier.width(4.dp))
        }
        Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
fun InfoTextRow(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp)
    )
}

/** Multi-line text editing dialog (homepage URL, filter lists, allowlist…). */
@Composable
fun rememberTextEditDialog(): ((title: String, initial: String, singleLine: Boolean, onSave: (String) -> Unit) -> Unit) {
    var state by remember { mutableStateOf<Triple<String, String, (String) -> Unit>?>(null) }
    var text by remember { mutableStateOf("") }
    var singleLine by remember { mutableStateOf(true) }
    val show: (String, String, Boolean, (String) -> Unit) -> Unit = { title, initial, sl, onSave ->
        text = initial
        singleLine = sl
        state = Triple(title, initial, onSave)
    }
    if (state != null) {
        AlertDialog(
            onDismissRequest = { state = null },
            title = { Text(state!!.first) },
            text = {
                OutlinedTextField(
                    value = text,
                    onValueChange = { text = it },
                    modifier = Modifier.fillMaxWidth(),
                    singleLine = singleLine,
                    minLines = if (singleLine) 1 else 3
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    state!!.third(text.trim())
                    state = null
                }) { Text(stringResource(R.string.save)) }
            },
            dismissButton = { TextButton(onClick = { state = null }) { Text(stringResource(R.string.cancel)) } }
        )
    }
    return show
}

@Composable
fun SimpleTextEditDialog(
    title: String,
    initial: String,
    singleLine: Boolean = true,
    onDismiss: () -> Unit,
    onSave: (String) -> Unit
) {
    var text by remember(initial) { mutableStateOf(initial) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            OutlinedTextField(
                value = text,
                onValueChange = { text = it },
                modifier = Modifier.fillMaxWidth(),
                singleLine = singleLine,
                minLines = if (singleLine) 1 else 3
            )
        },
        confirmButton = {
            TextButton(onClick = { onSave(text.trim()); onDismiss() }) { Text(stringResource(R.string.save)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } }
    )
}

/**
 * The individual "clear…" actions shared by Privacy Center, Settings ›
 * Privacy and Settings › Storage. Each row performs its action for real.
 */
@Composable
fun ClearDataActions(vm: BrowserViewModel, scope: CoroutineScope = rememberCoroutineScope()) {
    var historyRange by remember { mutableStateOf<HistoryStats.ClearRange?>(null) }
    var confirmCookies by remember { mutableStateOf(false) }
    var confirmCache by remember { mutableStateOf(false) }
    var confirmForm by remember { mutableStateOf(false) }
    var confirmDownloads by remember { mutableStateOf(false) }
    var confirmSearch by remember { mutableStateOf(false) }

    ActionRow(stringResource(R.string.clear_history), stringResource(R.string.menu_history)) { historyRange = HistoryStats.ClearRange.ALL }
    ActionRow(stringResource(R.string.clear_cookies)) { confirmCookies = true }
    ActionRow(stringResource(R.string.clear_cache)) { confirmCache = true }
    ActionRow(stringResource(R.string.clear_form_data)) { confirmForm = true }
    ActionRow(stringResource(R.string.clear_download_history)) { confirmDownloads = true }
    ActionRow("Clear search history") { confirmSearch = true }

    historyRange?.let { range ->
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
                    if (range == HistoryStats.ClearRange.ALL) vm.app.history.clearAll()
                    else vm.app.history.clearOlderThan(HistoryStats.cutoffFor(range))
                    if (vm::webHost.isInitialized) vm.webHost.clearWebData(history = true, cookies = false, cache = false, formData = false)
                }
                historyRange = null
            },
            onDismiss = { historyRange = null }
        )
    }
    if (confirmCookies) {
        ConfirmDialog(
            title = stringResource(R.string.clear_cookies),
            message = "You will be signed out of websites. Continue?",
            confirmLabel = stringResource(R.string.clear_cookies),
            onConfirm = {
                scope.launch {
                    if (vm::webHost.isInitialized) vm.webHost.clearWebData(history = false, cookies = true, cache = false, formData = false)
                }
                confirmCookies = false
            },
            onDismiss = { confirmCookies = false }
        )
    }
    if (confirmCache) {
        ConfirmDialog(
            title = stringResource(R.string.clear_cache),
            message = "Cached web content will be removed. Pages will load slower once.",
            confirmLabel = stringResource(R.string.clear_cache),
            onConfirm = {
                scope.launch {
                    if (vm::webHost.isInitialized) vm.webHost.clearWebData(history = false, cookies = false, cache = true, formData = false)
                }
                confirmCache = false
            },
            onDismiss = { confirmCache = false }
        )
    }
    if (confirmForm) {
        ConfirmDialog(
            title = stringResource(R.string.clear_form_data),
            message = "Saved form data (autocomplete) will be cleared.",
            confirmLabel = stringResource(R.string.clear_form_data),
            onConfirm = {
                scope.launch {
                    if (vm::webHost.isInitialized) vm.webHost.clearWebData(history = false, cookies = false, cache = false, formData = true)
                }
                confirmForm = false
            },
            onDismiss = { confirmForm = false }
        )
    }
    if (confirmDownloads) {
        ConfirmDialog(
            title = stringResource(R.string.clear_download_history),
            message = "Download records will be removed. Files are kept.",
            confirmLabel = stringResource(R.string.clear_download_history),
            onConfirm = {
                scope.launch { vm.downloadEngine.clearHistory() }
                confirmDownloads = false
            },
            onDismiss = { confirmDownloads = false }
        )
    }
    if (confirmSearch) {
        ConfirmDialog(
            title = "Clear search history",
            message = "Omnibox search history will be cleared.",
            confirmLabel = "Clear search history",
            onConfirm = {
                scope.launch { vm.app.searchHistory.clearAll() }
                confirmSearch = false
            },
            onDismiss = { confirmSearch = false }
        )
    }
    @Suppress("unused") val unusedCard = Card::class
    @Suppress("unused") val unusedIcon = Icons.Filled.Delete
    @Suppress("unused") val unusedShape = RoundedCornerShape(16.dp)
    @Suppress("unused") val unusedSpacer = Spacer(Modifier.height(2.dp))
}
