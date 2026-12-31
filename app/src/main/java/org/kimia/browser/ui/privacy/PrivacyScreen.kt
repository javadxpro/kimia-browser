package org.kimia.browser.ui.privacy

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Block
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.LockOpen
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Shield
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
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
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import org.kimia.browser.R
import org.kimia.browser.core.settings.BrowserSettings
import org.kimia.browser.core.url.UrlUtils
import org.kimia.browser.ui.browser.BrowserViewModel
import org.kimia.browser.ui.components.KimiaIconButton
import org.kimia.browser.ui.components.SectionCard
import org.kimia.browser.ui.settings.ClearDataActions
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

@Composable
fun PrivacyScreen(
    vm: BrowserViewModel,
    onBack: () -> Unit,
    onOpenSettings: () -> Unit
) {
    val settings by vm.settings.collectAsState()
    val stats by vm.blockerStats.collectAsState()
    val scope = rememberCoroutineScope()
    val tabState by vm.tabState.collectAsState()
    val secureMap by vm.securePages.collectAsState()
    val recentBlocked by vm.app.blocker.recentBlocked(30).collectAsState(initial = emptyList())

    val selectedTab = tabState.tabs.firstOrNull { it.id == tabState.selectedTabId }
    val currentHost = selectedTab?.let { UrlUtils.hostOf(it.url) } ?: ""
    val currentSecure = selectedTab?.let { secureMap[it.id] } ?: false
    var allowlisted by remember(currentHost) { mutableStateOf(vm.isBlockerSiteAllowlisted(currentHost)) }
    var showClearAll by remember { mutableStateOf(false) }

    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            KimiaIconButton(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back), onClick = onBack)
            Text(
                stringResource(R.string.privacy_center),
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.weight(1f).padding(start = 4.dp)
            )
            KimiaIconButton(Icons.Filled.Refresh, "Reset statistics") {
                vm.resetBlockerStats()
                allowlisted = vm.isBlockerSiteAllowlisted(currentHost)
            }
        }

        LazyColumn(
            Modifier.fillMaxSize().padding(horizontal = 4.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp)
        ) {
            item {
                Card(
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp),
                    shape = RoundedCornerShape(18.dp)
                ) {
                    Column(Modifier.padding(18.dp)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Icon(Icons.Filled.Shield, contentDescription = null, tint = MaterialTheme.colorScheme.primary, modifier = Modifier.padding(end = 10.dp))
                            Text(stringResource(R.string.privacy_center), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
                        }
                        Spacer(Modifier.height(12.dp))
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly) {
                            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                                Text("${stats.blockedToday}", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold)
                                Text(stringResource(R.string.blocked_today), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                                Text("${stats.totalBlocked}", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold)
                                Text(stringResource(R.string.blocked_total), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                        if (stats.lastBlockedAt > 0) {
                            Spacer(Modifier.height(8.dp))
                            Text(
                                "Last blocked: " + SimpleDateFormat("yyyy-MM-dd HH:mm", Locale.getDefault()).format(Date(stats.lastBlockedAt)),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                    }
                }
            }

            item {
                SectionCard(title = "Current site") {
                    if (selectedTab == null || vm.isHomeUrl(selectedTab.url)) {
                        Row(Modifier.padding(16.dp)) {
                            Text(stringResource(R.string.no_items), color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    } else {
                        Row(
                            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Icon(
                                if (currentSecure) Icons.Filled.Lock else Icons.Filled.LockOpen,
                                contentDescription = null,
                                tint = if (currentSecure) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error
                            )
                            Spacer(Modifier.width(12.dp))
                            Column(Modifier.weight(1f)) {
                                Text(currentHost, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Text(
                                    if (currentSecure) stringResource(R.string.secure_connection) else stringResource(R.string.insecure_connection),
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant
                                )
                            }
                        }
                        Row(
                            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Column(Modifier.weight(1f)) {
                                Text("Disable content blocking on this site", style = MaterialTheme.typography.bodyLarge)
                                Text(currentHost, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                            Switch(
                                checked = allowlisted,
                                onCheckedChange = { checked ->
                                    allowlisted = checked
                                    vm.setBlockerSiteAllowlisted(currentHost, checked)
                                }
                            )
                        }
                    }
                }
            }

            item {
                SectionCard(title = stringResource(R.string.clear_browsing_data)) {
                    ClearDataActions(vm = vm, scope = scope)
                    Row(
                        Modifier.fillMaxWidth().clickable { showClearAll = true }.padding(horizontal = 16.dp, vertical = 14.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Icon(Icons.Filled.Delete, contentDescription = null, tint = MaterialTheme.colorScheme.error)
                        Spacer(Modifier.width(12.dp))
                        Text("Clear everything…", color = MaterialTheme.colorScheme.error, modifier = Modifier.weight(1f))
                    }
                }
            }

            item {
                SectionCard(title = stringResource(R.string.sec_privacy)) {
                    PrivacyToggleRow("Block pop-ups", settings.blockPopups) { value -> vm.updateSettings { current -> current.copy(blockPopups = value) } }
                    PrivacyToggleRow("HTTPS-Only mode", settings.httpsOnly) { value -> vm.updateSettings { current -> current.copy(httpsOnly = value) } }
                    PrivacyToggleRow("Sending Do Not Track", settings.doNotTrack) { value -> vm.updateSettings { current -> current.copy(doNotTrack = value) } }
                    PrivacyToggleRow("Tracking protection", settings.trackingProtection) { value -> vm.updateSettings { current -> current.copy(trackingProtection = value) } }
                    PrivacyToggleRow("Content blocking", settings.blockerEnabled) { value -> vm.updateSettings { current -> current.copy(blockerEnabled = value) } }
                    Row(
                        Modifier.fillMaxWidth().clickable { onOpenSettings() }.padding(horizontal = 16.dp, vertical = 14.dp)
                    ) {
                        Text(stringResource(R.string.site_permissions), Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
                        Text("›", color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }

            item {
                Card(
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp),
                    shape = RoundedCornerShape(16.dp)
                ) {
                    Column(Modifier.padding(16.dp)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Icon(Icons.Filled.Lock, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                            Spacer(Modifier.width(10.dp))
                            Text(stringResource(R.string.private_tab), fontWeight = FontWeight.Bold)
                        }
                        Spacer(Modifier.height(8.dp))
                        Text(stringResource(R.string.private_browsing_note), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }

            item {
                Card(
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp),
                    shape = RoundedCornerShape(16.dp)
                ) {
                    Column(Modifier.padding(16.dp)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Icon(Icons.Filled.Block, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                            Spacer(Modifier.width(10.dp))
                            Text(stringResource(R.string.sec_content_protection), fontWeight = FontWeight.Bold)
                        }
                        Spacer(Modifier.height(8.dp))
                        Text(stringResource(R.string.blocker_note), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }

            if (recentBlocked.isNotEmpty()) {
                item {
                    Text(
                        "Recently blocked",
                        style = MaterialTheme.typography.titleSmall,
                        color = MaterialTheme.colorScheme.primary,
                        modifier = Modifier.padding(start = 16.dp, top = 12.dp, bottom = 4.dp)
                    )
                }
                items(recentBlocked, key = { it.id }) { rec ->
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Icon(Icons.Filled.Block, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(end = 10.dp))
                        Column(Modifier.weight(1f)) {
                            Text(rec.blockedHost, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(
                                (if (rec.pageHost.isNotBlank()) rec.pageHost + " · " else "") + SimpleDateFormat("HH:mm", Locale.getDefault()).format(Date(rec.blockedAt)),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                    }
                }
            }
            item { Spacer(Modifier.height(16.dp)) }
        }
    }

    if (showClearAll) {
        AlertDialog(
            onDismissRequest = { showClearAll = false },
            title = { Text(stringResource(R.string.clear_browsing_data)) },
            text = { Text("History, cookies, cache, form data, search history, download history, site settings, reading list and translations will be cleared. Bookmarks and settings are kept.") },
            confirmButton = {
                TextButton(onClick = {
                    showClearAll = false
                    scope.launch {
                        vm.app.history.clearAll()
                        vm.app.searchHistory.clearAll()
                        vm.app.siteSettings.clearAll()
                        vm.app.reading.clearAll()
                        vm.app.translations.clearAll()
                        vm.app.tabs.clearClosedTabs()
                        vm.downloadEngine.clearHistory()
                        if (vm.isWebHostAttached) {
                            vm.webHost.clearWebData(history = true, cookies = true, cache = true, formData = true)
                        }
                    }
                }) { Text(stringResource(R.string.clear_browsing_data)) }
            },
            dismissButton = { TextButton(onClick = { showClearAll = false }) { Text(stringResource(R.string.cancel)) } }
        )
    }
}

@Composable
private fun PrivacyToggleRow(label: String, checked: Boolean, onToggle: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
        Switch(checked = checked, onCheckedChange = onToggle)
    }
}

@Suppress("unused")
private fun settingsCopy(s: BrowserSettings): BrowserSettings = s
