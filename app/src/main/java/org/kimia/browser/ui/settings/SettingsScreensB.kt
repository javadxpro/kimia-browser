package org.kimia.browser.ui.settings

import android.app.Activity
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.kimia.browser.R
import org.kimia.browser.core.history.HistoryStats
import org.kimia.browser.core.model.BlockRule
import org.kimia.browser.core.model.BlockRuleType
import org.kimia.browser.core.model.CustomSearchEngineRecord
import org.kimia.browser.core.model.SitePermission
import org.kimia.browser.core.model.SiteSettings
import org.kimia.browser.core.search.SearchEngines
import org.kimia.browser.core.settings.BrowserSettings
import org.kimia.browser.core.translate.Languages
import org.kimia.browser.core.url.UrlUtils
import org.kimia.browser.ui.browser.BrowserViewModel
import org.kimia.browser.ui.components.ConfirmDialog
import org.kimia.browser.ui.components.EmptyState
import org.kimia.browser.ui.components.KimiaIconButton
import org.kimia.browser.ui.components.SectionCard
import org.kimia.browser.util.SecureStore
import java.io.File

// =============================================================== 8. Downloads

@Composable
fun DownloadsSettingsSection(vm: BrowserViewModel, onBack: () -> Unit) {
    val s by vm.settings.collectAsState()
    val context = LocalContext.current
    val treeLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) {
            runCatching {
                context.contentResolver.takePersistableUriPermission(
                    uri,
                    android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION or android.content.Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                )
            }
            vm.updateSettings { it.copy(downloadDirectoryUri = uri.toString()) }
        }
    }

    SettingsScaffold(title = stringResource(R.string.sec_downloads), onBack = onBack) {
        item {
            SectionCard {
                SwitchRow("Ask where to save", "Choose the default folder or a custom folder for every download", s.askDownloadLocation) { v ->
                    vm.updateSettings { it.copy(askDownloadLocation = v) }
                }
                SwitchRow("Download notifications", null, s.downloadNotifications) { v ->
                    vm.updateSettings { it.copy(downloadNotifications = v) }
                }
                ActionRow(
                    "Download folder",
                    s.downloadDirectoryUri?.let { "Custom folder (SAF)" } ?: "Downloads/KIMIA (system default)"
                ) { treeLauncher.launch(null) }
                if (s.downloadDirectoryUri != null) {
                    ActionRow("Use system default folder", null, destructive = true) {
                        vm.updateSettings { it.copy(downloadDirectoryUri = null) }
                    }
                }
            }
        }
        item { InfoTextRow("Files are published to the system Downloads area (or your chosen folder) when complete. Pause/resume uses HTTP range requests; servers that ignore ranges restart the file.") }
    }
}

// ================================================================ 9. Reading

@Composable
fun ReadingSettingsSection(vm: BrowserViewModel, onBack: () -> Unit) {
    val s by vm.settings.collectAsState()
    val scope = rememberCoroutineScope()
    var confirmClear by remember { mutableStateOf(false) }

    SettingsScaffold(title = stringResource(R.string.sec_reading), onBack = onBack) {
        item {
            SectionCard {
                SliderRow("Text size", "${s.readerFontSizeSp} sp", s.readerFontSizeSp.toFloat(), 12f..32f, steps = 19) { v ->
                    vm.updateSettings { it.copy(readerFontSizeSp = v.toInt()) }
                }
                SliderRow("Line spacing", "%.1f".format(s.readerLineSpacing), s.readerLineSpacing, 1.0f..2.5f, steps = 14) { v ->
                    vm.updateSettings { it.copy(readerLineSpacing = v) }
                }
                ChoiceRow(
                    title = "Reading theme",
                    currentLabel = readerThemeLabel(s.readerTheme),
                    options = listOf("System", "Light", "Dark", "Sepia"),
                    onPick = { idx ->
                        val v = listOf(
                            BrowserSettings.READER_THEME_SYSTEM, BrowserSettings.READER_THEME_LIGHT,
                            BrowserSettings.READER_THEME_DARK, BrowserSettings.READER_THEME_SEPIA
                        )[idx]
                        vm.updateSettings { it.copy(readerTheme = v) }
                    }
                )
                ActionRow("Clear reading list", "Remove all pages saved for offline reading", destructive = true) { confirmClear = true }
            }
        }
        item { InfoTextRow("Reader mode extraction works on most article-style pages. It cannot extract text that a site renders only as images or canvas, and some pages require interaction before content appears.") }
    }

    if (confirmClear) {
        ConfirmDialog(
            title = "Clear reading list",
            message = "All saved offline pages will be deleted.",
            confirmLabel = "Clear reading list",
            onConfirm = {
                scope.launch { vm.app.reading.clearAll() }
                confirmClear = false
            },
            onDismiss = { confirmClear = false }
        )
    }
}

private fun readerThemeLabel(v: String) = when (v) {
    BrowserSettings.READER_THEME_LIGHT -> "Light"
    BrowserSettings.READER_THEME_DARK -> "Dark"
    BrowserSettings.READER_THEME_SEPIA -> "Sepia"
    else -> "System"
}

// ============================================================= 10. Translation

@Composable
fun TranslationSettingsSection(vm: BrowserViewModel, onBack: () -> Unit) {
    val s by vm.settings.collectAsState()
    val scope = rememberCoroutineScope()
    val editText = rememberTextEditDialog()
    var confirmClear by remember { mutableStateOf(false) }

    SettingsScaffold(title = stringResource(R.string.sec_translation), onBack = onBack) {
        item {
            SectionCard {
                ChoiceRow(
                    title = "Translation provider",
                    currentLabel = if (s.translationProviderId == "libretranslate") "LibreTranslate" else "MyMemory",
                    options = listOf("MyMemory", "LibreTranslate"),
                    onPick = { idx -> vm.updateSettings { it.copy(translationProviderId = if (idx == 0) "mymemory" else "libretranslate") } }
                )
                ChoiceRow(
                    title = "Target language",
                    currentLabel = Languages.nameOf(s.translationTargetLanguage),
                    options = Languages.SUPPORTED.map { "${it.englishName} (${it.nativeName})" },
                    onPick = { idx -> vm.updateSettings { it.copy(translationTargetLanguage = Languages.SUPPORTED[idx].code) } }
                )
                SwitchRow("Auto-detect source language", "Detect from the text script before translating", s.autoDetectLanguage) { v ->
                    vm.updateSettings { it.copy(autoDetectLanguage = v) }
                }
                if (s.translationProviderId == "libretranslate") {
                    ActionRow("LibreTranslate endpoint", s.libreTranslateEndpoint) {
                        editText("LibreTranslate endpoint URL", s.libreTranslateEndpoint, true) { v ->
                            if (v.isNotBlank()) vm.updateSettings { it.libredeTranslateEndpointSafe(v) }
                        }
                    }
                }
                ActionRow("Clear translation history", null, destructive = true) { confirmClear = true }
            }
        }
        item { InfoTextRow(stringResource(R.string.translation_requires_internet)) }
    }

    if (confirmClear) {
        ConfirmDialog(
            title = stringResource(R.string.translation_history),
            message = "Delete all translation history?",
            confirmLabel = stringResource(R.string.delete),
            onConfirm = {
                scope.launch { vm.app.translations.clearAll() }
                confirmClear = false
            },
            onDismiss = { confirmClear = false }
        )
    }
    @Suppress("unused") scope.hashCode()
}

private fun BrowserSettings.libredeTranslateEndpointSafe(v: String): BrowserSettings = copy(libreTranslateEndpoint = v)

// ======================================================== 11. Content protection

@Composable
fun ContentProtectionSection(vm: BrowserViewModel, onBack: () -> Unit) {
    val s by vm.settings.collectAsState()
    val stats by vm.blockerStats.collectAsState()
    val scope = rememberCoroutineScope()
    val editText = rememberTextEditDialog()
    val rules by vm.app.blocker.rules.collectAsState(initial = emptyList())
    val customRules = remember(rules) { rules.filter { it.listName == "custom" } }
    var updating by remember { mutableStateOf(false) }
    var updateMessage by remember { mutableStateOf<String?>(null) }
    var showAddRule by remember { mutableStateOf(false) }
    var confirmReset by remember { mutableStateOf(false) }

    SettingsScaffold(title = stringResource(R.string.sec_content_protection), onBack = onBack) {
        item {
            SectionCard {
                SwitchRow("Content blocking", "Blocks ads and trackers inside pages", s.blockerEnabled) { v -> vm.updateSettings { it.copy(blockerEnabled = v) } }
                SwitchRow("Block ads", null, s.blockAds) { v -> vm.updateSettings { it.copy(blockAds = v) } }
                SwitchRow("Block trackers", null, s.blockTrackers) { v -> vm.updateSettings { it.copy(blockTrackers = v) } }
                SwitchRow("Custom rules", null, s.blockCustomRules) { v -> vm.updateSettings { it.copy(blockCustomRules = v) } }
                ActionRow("Update filter lists now", updateMessage ?: "Download the configured EasyList-style lists") {
                    if (!updating) {
                        scope.launch {
                            updating = true
                            val result = vm.updateFilterLists()
                            updating = false
                            updateMessage = result.fold(
                                onSuccess = { "Updated: $it rules" },
                                onFailure = { "Update failed: ${it.message}" }
                            )
                        }
                    }
                }
                if (updating) {
                    Row(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                        Spacer(Modifier.width(10.dp))
                        Text("Updating filter lists…")
                    }
                }
                ActionRow("Filter list sources", s.filterListUrls) {
                    editText("Filter list URLs (comma separated)", s.filterListUrls, false) { v ->
                        vm.updateSettings { it.copy(filterListUrls = v) }
                    }
                }
                ActionRow("Global allowlist (comma separated hosts)", s.blockerGlobalAllowlist.ifBlank { "Empty" }) {
                    editText("Global allowlist hosts", s.blockerGlobalAllowlist, false) { v ->
                        vm.updateSettings { it.copy(blockerGlobalAllowlist = v) }
                    }
                }
            }
        }
        item {
            SectionCard(title = "Statistics") {
                Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp), horizontalArrangement = Arrangement.SpaceBetween) {
                    Text(stringResource(R.string.blocked_today))
                    Text("${stats.blockedToday}", fontWeight = FontWeight.Bold)
                }
                Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp), horizontalArrangement = Arrangement.SpaceBetween) {
                    Text(stringResource(R.string.blocked_total))
                    Text("${stats.totalBlocked}", fontWeight = FontWeight.Bold)
                }
                ActionRow("Reset statistics", null, destructive = true) { confirmReset = true }
            }
        }
        item {
            SectionCard(title = "Custom rules") {
                if (customRules.isEmpty()) {
                    InfoTextRow("No custom rules. Add a domain (e.g. ads.example.com) or a URL token (e.g. /ads/).")
                }
                customRules.forEach { rule ->
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text(rule.pattern, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(
                                if (rule.ruleType == BlockRuleType.DOMAIN) "Domain" else "URL token",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                        KimiaIconButton(Icons.Filled.Delete, stringResource(R.string.delete)) {
                            scope.launch {
                                vm.app.blocker.delete(rule.id)
                                vm.blockerEngine.removeCustomRule(rule.pattern)
                            }
                        }
                    }
                }
                ActionRow("Add custom rule", "Block a domain or URL token on all sites") { showAddRule = true }
            }
        }
        item { InfoTextRow(stringResource(R.string.blocker_note)) }
    }

    if (showAddRule) {
        AddBlockRuleDialog(
            onDismiss = { showAddRule = false },
            onSave = { type, pattern ->
                showAddRule = false
                scope.launch {
                    vm.app.blocker.insert(BlockRule(listName = "custom", ruleType = type, pattern = pattern))
                    if (type == BlockRuleType.DOMAIN) vm.blockerEngine.addCustomRule(pattern)
                    else vm.blockerEngine.addCustomTokenRule(pattern)
                }
            }
        )
    }
    if (confirmReset) {
        ConfirmDialog(
            title = "Reset statistics",
            message = "Blocked-request counters and the recent blocked list will be cleared.",
            confirmLabel = stringResource(R.string.delete),
            onConfirm = { vm.resetBlockerStats(); confirmReset = false },
            onDismiss = { confirmReset = false }
        )
    }
}

@Composable
private fun AddBlockRuleDialog(onDismiss: () -> Unit, onSave: (String, String) -> Unit) {
    var pattern by remember { mutableStateOf("") }
    var isDomain by remember { mutableStateOf(true) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Add custom rule") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    androidx.compose.material3.FilterChip(selected = isDomain, onClick = { isDomain = true }, label = { Text("Domain") })
                    androidx.compose.material3.FilterChip(selected = !isDomain, onClick = { isDomain = false }, label = { Text("URL token") })
                }
                OutlinedTextField(
                    value = pattern,
                    onValueChange = { pattern = it },
                    label = { Text(if (isDomain) "Domain (ads.example.com)" else "URL token (/ads/)") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
            }
        },
        confirmButton = {
            TextButton(onClick = {
                if (pattern.isNotBlank()) {
                    onSave(if (isDomain) BlockRuleType.DOMAIN else BlockRuleType.URL_TOKEN, pattern.trim())
                } else onDismiss()
            }) { Text(stringResource(R.string.save)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } }
    )
}

// ============================================================ 12. Accessibility

@Composable
fun AccessibilitySection(vm: BrowserViewModel, onBack: () -> Unit) {
    val s by vm.settings.collectAsState()
    val context = LocalContext.current
    SettingsScaffold(title = stringResource(R.string.sec_accessibility), onBack = onBack) {
        item {
            SectionCard {
                ChoiceRow(
                    title = "App language",
                    currentLabel = languageLabel(s.appLanguage),
                    options = listOf("System default", "English", "Persian (فارسی)"),
                    onPick = { idx ->
                        val v = listOf("system", "en", "fa")[idx]
                        vm.updateSettings { it.copy(appLanguage = v) }
                        (context as? Activity)?.recreate()
                    }
                )
                SwitchRow("High contrast", "Stronger text and border contrast", s.highContrast) { v -> vm.updateSettings { it.copy(highContrast = v) } }
                SwitchRow("Large touch targets", "Bigger buttons for easier tapping", s.largeTouchTargets) { v -> vm.updateSettings { it.copy(largeTouchTargets = v) } }
                SwitchRow("Reduce animations", null, s.reduceAnimations) { v -> vm.updateSettings { it.copy(reduceAnimations = v) } }
                SliderRow("App text size", "${s.appFontScalePercent}%", s.appFontScalePercent.toFloat(), 80f..200f, steps = 23) { v ->
                    vm.updateSettings { it.copy(appFontScalePercent = v.toInt()) }
                }
            }
        }
        item { InfoTextRow("All controls have accessible labels for TalkBack. The interface supports full RTL layouts in Persian. Hardware keyboards work with Ctrl+T (new tab), Ctrl+W (close tab), Ctrl+L (address bar), Ctrl+R (reload), Alt+←/→ (back/forward).") }
    }
}

private fun languageLabel(v: String) = when (v) {
    "en" -> "English"
    "fa" -> "Persian (فارسی)"
    else -> "System default"
}

// ================================================================ 13. Storage

@Composable
fun StorageSection(vm: BrowserViewModel, onBack: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var dbSize by remember { mutableStateOf("…") }
    var cacheSize by remember { mutableStateOf("…") }
    var downloadCount by remember { mutableStateOf(0) }
    var integrity by remember { mutableStateOf<String?>(null) }
    var backupMessage by remember { mutableStateOf<String?>(null) }
    var confirmSiteClear by remember { mutableStateOf(false) }
    var confirmReadingClear by remember { mutableStateOf(false) }
    var confirmTranslationClear by remember { mutableStateOf(false) }
    var confirmClosedClear by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) {
        dbSize = withContext(Dispatchers.IO) {
            runCatching {
                val f = context.getDatabasePath("kimia.db")
                if (f.exists()) HistoryStats.formatBytes(f.length()) else "0 B"
            }.getOrDefault("?")
        }
        cacheSize = withContext(Dispatchers.IO) {
            runCatching {
                val total = context.cacheDir.walkTopDown().filter { it.isFile }.sumOf { it.length() }
                HistoryStats.formatBytes(total)
            }.getOrDefault("?")
        }
        downloadCount = runCatching { vm.downloads.value.size }.getOrDefault(0)
    }

    val exportLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/json")) { uri ->
        if (uri != null) {
            scope.launch {
                backupMessage = runCatching {
                    val json = vm.exportBackupJson(includeHistory = true, includeBookmarks = true)
                    withContext(Dispatchers.IO) {
                        context.contentResolver.openOutputStream(uri)?.use { it.write(json.toByteArray(Charsets.UTF_8)) }
                    }
                    "Backup exported"
                }.getOrElse { "Export failed: ${it.message}" }
            }
        }
    }
    val exportEncryptedLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/plain")) { uri ->
        if (uri != null) {
            scope.launch {
                backupMessage = runCatching {
                    val json = vm.exportBackupJson(includeHistory = true, includeBookmarks = true)
                    val encrypted = SecureStore.encrypt(json)
                    withContext(Dispatchers.IO) {
                        context.contentResolver.openOutputStream(uri)?.use { it.write(encrypted.toByteArray(Charsets.UTF_8)) }
                    }
                    "Encrypted backup exported (this device's key)"
                }.getOrElse { "Export failed: ${it.message}" }
            }
        }
    }
    val importLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            scope.launch {
                backupMessage = runCatching {
                    val raw = withContext(Dispatchers.IO) {
                        context.contentResolver.openInputStream(uri)?.bufferedReader()?.use { it.readText() } ?: ""
                    }
                    val plain = if (SecureStore.isEncrypted(raw)) {
                        SecureStore.decrypt(raw) ?: throw IllegalStateException("Encrypted backup cannot be opened with this device's key")
                    } else raw
                    vm.importBackupJson(plain).fold(
                        onSuccess = { it },
                        onFailure = { throw it }
                    )
                }.getOrElse { "Restore failed: ${it.message}" }
            }
        }
    }
    val exportBookmarksLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/html")) { uri ->
        if (uri != null) {
            scope.launch {
                backupMessage = runCatching {
                    val html = vm.app.bookmarks.exportHtml()
                    withContext(Dispatchers.IO) {
                        context.contentResolver.openOutputStream(uri)?.use { it.write(html.toByteArray(Charsets.UTF_8)) }
                    }
                    "Bookmarks exported"
                }.getOrElse { "Export failed: ${it.message}" }
            }
        }
    }

    SettingsScaffold(title = stringResource(R.string.sec_storage), onBack = onBack) {
        item {
            SectionCard(title = "Usage") {
                InfoRowValue("Browser database", dbSize)
                InfoRowValue("Cache directory", cacheSize)
                InfoRowValue("Download records", "$downloadCount")
                ActionRow("Check database integrity") {
                    scope.launch {
                        integrity = withContext(Dispatchers.IO) {
                            runCatching {
                                val cursor = vm.app.database.openHelper.readableDatabase.query("PRAGMA integrity_check")
                                val ok = cursor.moveToFirst() && cursor.getString(0) == "ok"
                                cursor.close()
                                if (ok) "Database integrity: OK" else "Database integrity check failed"
                            }.getOrElse { "Integrity check failed: ${it.message}" }
                        }
                    }
                }
                if (integrity != null) InfoTextRow(integrity!!)
            }
        }
        item {
            SectionCard(title = stringResource(R.string.clear_browsing_data)) {
                ClearDataActions(vm, scope)
                ActionRow("Clear site settings", "Remove all per-website overrides", destructive = true) { confirmSiteClear = true }
                ActionRow("Clear reading list", null, destructive = true) { confirmReadingClear = true }
                ActionRow("Clear translation history", null, destructive = true) { confirmTranslationClear = true }
                ActionRow("Clear recently closed tabs", null, destructive = true) { confirmClosedClear = true }
            }
        }
        item {
            SectionCard(title = "Backup & restore") {
                ActionRow(stringResource(R.string.export_backup), "Settings, bookmarks, history, engines and tab groups (JSON)") {
                    exportLauncher.launch("kimia-backup.json")
                }
                ActionRow(stringResource(R.string.export_encrypted_backup), "Encrypted with this device's Android Keystore key") {
                    exportEncryptedLauncher.launch("kimia-backup.kimia.enc")
                }
                ActionRow(stringResource(R.string.import_backup), "Restore a backup file (plain or encrypted on this device)") {
                    importLauncher.launch(arrayOf("*/*"))
                }
                ActionRow(stringResource(R.string.export_bookmarks), "NETSCAPE HTML file for other browsers") {
                    exportBookmarksLauncher.launch("kimia-bookmarks.html")
                }
                if (backupMessage != null) InfoTextRow(backupMessage!!)
            }
        }
        item { InfoTextRow("Backups never include cookies, passwords or site storage. Encrypted backups can only be opened on this device because the key lives in the Android Keystore. There are no cloud accounts or sync services.") }
    }

    if (confirmSiteClear) {
        ConfirmDialog("Clear site settings", "All per-website settings and permission choices will be removed.", stringResource(R.string.delete),
            onConfirm = { scope.launch { vm.app.siteSettings.clearAll() }; confirmSiteClear = false },
            onDismiss = { confirmSiteClear = false })
    }
    if (confirmReadingClear) {
        ConfirmDialog("Clear reading list", "All saved offline pages will be deleted.", stringResource(R.string.delete),
            onConfirm = { scope.launch { vm.app.reading.clearAll() }; confirmReadingClear = false },
            onDismiss = { confirmReadingClear = false })
    }
    if (confirmTranslationClear) {
        ConfirmDialog(stringResource(R.string.translation_history), "Delete all translation history?", stringResource(R.string.delete),
            onConfirm = { scope.launch { vm.app.translations.clearAll() }; confirmTranslationClear = false },
            onDismiss = { confirmTranslationClear = false })
    }
    if (confirmClosedClear) {
        ConfirmDialog("Clear recently closed tabs", "The recently-closed list will be emptied.", stringResource(R.string.delete),
            onConfirm = { scope.launch { vm.app.tabs.clearClosedTabs() }; confirmClosedClear = false },
            onDismiss = { confirmClosedClear = false })
    }
    @Suppress("unused") val unusedFile = File::class
    @Suppress("unused") val unusedUri = Uri::class
}

@Composable
private fun InfoRowValue(label: String, value: String) {
    Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp)) {
        Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
        Text(value, style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.primary, fontWeight = FontWeight.Medium)
    }
}

// ================================================================== 14. About

@Composable
fun AboutSection(vm: BrowserViewModel, onBack: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var confirmReset by remember { mutableStateOf(false) }
    val version = remember {
        runCatching {
            context.packageManager.getPackageInfo(context.packageName, 0).versionName ?: "1.0.0"
        }.getOrDefault("1.0.0")
    }

    SettingsScaffold(title = stringResource(R.string.sec_about), onBack = onBack) {
        item {
            Column(Modifier.fillMaxWidth().padding(20.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Text("KIMIA Browser", style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.Bold)
                Spacer(Modifier.height(4.dp))
                Text("Version $version", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Spacer(Modifier.height(10.dp))
                Text(
                    "A fast, private, independent Android browser built with Kotlin, Jetpack Compose and WebView. No accounts, no sync servers, no VPN.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
        }
        item {
            SectionCard(title = "Platform limitations") {
                InfoTextRow("• Reader mode depends on page structure; some sites (canvas/image-heavy) cannot be extracted.")
                InfoTextRow("• Content blocking uses WebView request interception — it is not a network-level filter and cannot affect other apps.")
                InfoTextRow("• Translation requires internet and an external provider; no model is bundled.")
                InfoTextRow("• Stock WebView keeps some storage shared between tabs; private tabs disable DOM storage and are never persisted, but the platform cannot fully isolate every storage type per tab.")
                InfoTextRow("• Picture-in-picture and background audio depend on the website and Android version.")
                InfoTextRow("• Media downloading is only offered for direct file links the site exposes; DRM-protected content is never extracted.")
            }
        }
        item {
            SectionCard(title = "Open source") {
                InfoTextRow("Jetpack Compose · AndroidX · Room · DataStore · Kotlin Coroutines · ZXing (QR)")
            }
        }
        item {
            SectionCard {
                ActionRow(stringResource(R.string.reset_defaults), stringResource(R.string.reset_defaults_confirm), destructive = true) { confirmReset = true }
            }
        }
    }

    if (confirmReset) {
        ConfirmDialog(
            title = stringResource(R.string.reset_defaults),
            message = stringResource(R.string.reset_defaults_confirm),
            confirmLabel = stringResource(R.string.reset_defaults),
            onConfirm = {
                scope.launch { vm.resetSettingsToDefaults() }
                confirmReset = false
            },
            onDismiss = { confirmReset = false }
        )
    }
}

// ----------------------------------------------- custom engines (used by Search)

@Composable
fun CustomEnginesList(vm: BrowserViewModel, onAdd: () -> Unit) {
    val engines by vm.searchEngines.collectAsState()
    val settings by vm.settings.collectAsState()
    val scope = rememberCoroutineScope()
    Column {
        engines.forEach { engine ->
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Column(Modifier.weight(1f)) {
                    Text(engine.name, style = MaterialTheme.typography.bodyLarge)
                    Text(
                        if (engine.id == settings.defaultSearchEngineId) "Default" else if (engine.isCustom) "Custom" else "Built-in",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
                if (engine.isCustom) {
                    KimiaIconButton(Icons.Filled.Delete, stringResource(R.string.delete)) {
                        scope.launch {
                            vm.app.customEngines.delete(engine.id)
                            if (settings.defaultSearchEngineId == engine.id) {
                                vm.updateSettings { it.copy(defaultSearchEngineId = SearchEngines.DUCKDUCKGO.id) }
                            }
                        }
                    }
                }
            }
        }
        ActionRow("Add custom search engine", "URL template containing {query}") { onAdd() }
    }
    @Suppress("unused") val unusedAdd = Icons.Filled.Add
}

@Composable
fun AddCustomEngineDialog(onDismiss: () -> Unit, onSave: (CustomSearchEngineRecord) -> Unit) {
    var name by remember { mutableStateOf("") }
    var template by remember { mutableStateOf("") }
    var suggestions by remember { mutableStateOf("") }
    var image by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Add custom search engine") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text(stringResource(R.string.name)) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                OutlinedTextField(value = template, onValueChange = { template = it; error = null }, label = { Text("Search URL template") }, placeholder = { Text("https://example.com/?q={query}") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                OutlinedTextField(value = suggestions, onValueChange = { suggestions = it }, label = { Text("Suggestions URL (optional)") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                OutlinedTextField(value = image, onValueChange = { image = it }, label = { Text("Image search URL (optional)") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                if (error != null) Text(error!!, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
            }
        },
        confirmButton = {
            TextButton(onClick = {
                val validation = SearchEngines.validateTemplate(template)
                if (validation != null) {
                    error = validation
                } else if (name.isBlank()) {
                    error = "Name is required"
                } else {
                    val id = "custom-" + name.lowercase().replace(Regex("[^a-z0-9]+"), "-").trim('-') + "-" + (System.currentTimeMillis() % 100000)
                    onSave(
                        CustomSearchEngineRecord(
                            id = id,
                            name = name.trim(),
                            searchTemplate = template.trim(),
                            suggestionsTemplate = suggestions.trim().takeIf { it.isNotEmpty() },
                            imageSearchTemplate = image.trim().takeIf { it.isNotEmpty() }
                        )
                    )
                }
            }) { Text(stringResource(R.string.save)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } }
    )
}

// ------------------------------------------- per-site settings (Website §)

@Composable
fun SiteSettingsListScreen(vm: BrowserViewModel, onBack: () -> Unit) {
    val sites by vm.app.siteSettings.all.collectAsState(initial = emptyList())
    val scope = rememberCoroutineScope()
    var editing by remember { mutableStateOf<SiteSettings?>(null) }

    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            KimiaIconButton(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back), onClick = onBack)
            Text(
                stringResource(R.string.site_permissions),
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.weight(1f).padding(start = 4.dp)
            )
        }
        if (sites.isEmpty()) {
            EmptyState(Icons.Filled.Delete, "No per-site settings yet. Open a website, then adjust its settings here — they override the global values.")
        } else {
            LazyColumn(Modifier.fillMaxSize().padding(horizontal = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                items(sites, key = { it.id }) { site ->
                    Column(
                        modifier = Modifier.fillMaxWidth().clickable { editing = site }.padding(14.dp)
                    ) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text(site.host, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Text(
                                    siteSummary(site),
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    maxLines = 2,
                                    overflow = TextOverflow.Ellipsis
                                )
                            }
                            KimiaIconButton(Icons.Filled.Delete, stringResource(R.string.delete)) {
                                scope.launch { vm.app.siteSettings.delete(site.id) }
                            }
                        }
                    }
                }
            }
        }
    }

    editing?.let { site ->
        SiteSettingsEditor(
            site = site,
            onDismiss = { editing = null },
            onSave = { updated ->
                scope.launch {
                    vm.app.siteSettings.upsert(updated.host) { row ->
                        row.javaScriptEnabled = updated.javaScriptEnabled
                        row.cookiesEnabled = updated.cookiesEnabled
                        row.imagesEnabled = updated.imagesEnabled
                        row.desktopMode = updated.desktopMode
                        row.popupsBlocked = updated.popupsBlocked
                        row.autoplayBlocked = updated.autoplayBlocked
                        row.cameraPermission = updated.cameraPermission
                        row.microphonePermission = updated.microphonePermission
                        row.locationPermission = updated.locationPermission
                        row.notificationsPermission = updated.notificationsPermission
                        row.zoomPercent = updated.zoomPercent
                        row.userAgent = updated.userAgent
                    }
                    editing = null
                }
            }
        )
    }
}

private fun siteSummary(site: SiteSettings): String {
    fun tri(v: Boolean?, on: String, off: String, inherit: String) = when (v) { true -> on; false -> off; null -> inherit }
    val parts = mutableListOf<String>()
    parts.add("JS " + tri(site.javaScriptEnabled, "on", "off", "inherit"))
    parts.add("Cookies " + tri(site.cookiesEnabled, "on", "off", "inherit"))
    parts.add("Images " + tri(site.imagesEnabled, "on", "off", "inherit"))
    if (site.desktopMode != null) parts.add("Desktop " + tri(site.desktopMode, "on", "off", ""))
    listOfNotNull(
        site.cameraPermission?.let { if (it != SitePermission.INHERIT) "Camera $it" else null },
        site.microphonePermission?.let { if (it != SitePermission.INHERIT) "Mic $it" else null },
        site.locationPermission?.let { if (it != SitePermission.INHERIT) "Location $it" else null }
    ).forEach { parts.add(it) }
    return parts.joinToString(" · ")
}

@Composable
private fun SiteSettingsEditor(site: SiteSettings, onDismiss: () -> Unit, onSave: (SiteSettings) -> Unit) {
    var js by remember(site.id) { mutableStateOf(site.javaScriptEnabled) }
    var cookies by remember(site.id) { mutableStateOf(site.cookiesEnabled) }
    var images by remember(site.id) { mutableStateOf(site.imagesEnabled) }
    var desktop by remember(site.id) { mutableStateOf(site.desktopMode) }
    var popups by remember(site.id) { mutableStateOf(site.popupsBlocked) }
    var autoplay by remember(site.id) { mutableStateOf(site.autoplayBlocked) }
    var camera by remember(site.id) { mutableStateOf(site.cameraPermission ?: SitePermission.INHERIT) }
    var mic by remember(site.id) { mutableStateOf(site.microphonePermission ?: SitePermission.INHERIT) }
    var location by remember(site.id) { mutableStateOf(site.locationPermission ?: SitePermission.INHERIT) }
    var notif by remember(site.id) { mutableStateOf(site.notificationsPermission ?: SitePermission.INHERIT) }
    var zoom by remember(site.id) { mutableStateOf((site.zoomPercent ?: 100).toFloat()) }
    var ua by remember(site.id) { mutableStateOf(site.userAgent ?: "") }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(site.host, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        text = {
            LazyColumn(Modifier.fillMaxWidth().height(480.dp)) {
                item { TriChoiceRow("JavaScript", js) { js = it } }
                item { TriChoiceRow("Cookies", cookies) { cookies = it } }
                item { TriChoiceRow("Images", images) { images = it } }
                item { TriChoiceRow("Desktop mode", desktop) { desktop = it } }
                item { TriChoiceRow("Block pop-ups", popups) { popups = it } }
                item { TriChoiceRow("Block autoplay", autoplay) { autoplay = it } }
                item { PermissionChoiceRow("Camera", camera) { camera = it } }
                item { PermissionChoiceRow("Microphone", mic) { mic = it } }
                item { PermissionChoiceRow("Location", location) { location = it } }
                item { PermissionChoiceRow("Notifications", notif) { notif = it } }
                item {
                    Column(Modifier.padding(horizontal = 4.dp, vertical = 6.dp)) {
                        Text("Zoom: ${zoom.toInt()}%")
                        androidx.compose.material3.Slider(value = zoom, onValueChange = { zoom = it }, valueRange = 25f..300f, steps = 54)
                    }
                }
                item {
                    OutlinedTextField(
                        value = ua,
                        onValueChange = { ua = it },
                        label = { Text("Custom user-agent (optional)") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth().padding(vertical = 6.dp)
                    )
                }
                item {
                    Text(
                        "Notification choices are stored per site; stock WebView exposes no Web Notifications permission prompt, so this preference is informational on most sites.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(vertical = 8.dp)
                    )
                }
            }
        },
        confirmButton = {
            TextButton(onClick = {
                onSave(
                    site.copy(
                        javaScriptEnabled = js,
                        cookiesEnabled = cookies,
                        imagesEnabled = images,
                        desktopMode = desktop,
                        popupsBlocked = popups,
                        autoplayBlocked = autoplay,
                        cameraPermission = camera,
                        microphonePermission = mic,
                        locationPermission = location,
                        notificationsPermission = notif,
                        zoomPercent = zoom.toInt(),
                        userAgent = ua.trim().takeIf { it.isNotEmpty() }
                    )
                )
            }) { Text(stringResource(R.string.save)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } }
    )
}

@Composable
private fun TriChoiceRow(label: String, value: Boolean?, onChange: (Boolean?) -> Unit) {
    var open by remember { mutableStateOf(false) }
    val current = when (value) { true -> "On"; false -> "Off"; null -> "Inherit (global)" }
    Row(
        Modifier.fillMaxWidth().clickable { open = true }.padding(vertical = 12.dp, horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(label, Modifier.weight(1f))
        Text(current, color = MaterialTheme.colorScheme.primary)
    }
    if (open) {
        AlertDialog(
            onDismissRequest = { open = false },
            title = { Text(label) },
            text = {
                Column {
                    listOf("Inherit (global)", "On", "Off").forEach { option ->
                        Row(
                            Modifier.fillMaxWidth().clickable {
                                onChange(when (option) { "On" -> true; "Off" -> false; else -> null })
                                open = false
                            }.padding(vertical = 12.dp, horizontal = 4.dp)
                        ) {
                            Text(option, Modifier.weight(1f), fontWeight = if (option == current) FontWeight.Bold else FontWeight.Normal)
                            if (option == current) Text("✓", color = MaterialTheme.colorScheme.primary, fontWeight = FontWeight.Bold)
                        }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { open = false }) { Text(stringResource(R.string.close)) } }
        )
    }
}

@Composable
private fun PermissionChoiceRow(label: String, value: String, onChange: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    val options = listOf(SitePermission.INHERIT, SitePermission.ALLOW, SitePermission.BLOCK, SitePermission.ASK)
    fun labelOf(v: String) = when (v) {
        SitePermission.ALLOW -> "Allow"
        SitePermission.BLOCK -> "Block"
        SitePermission.ASK -> "Ask"
        else -> "Inherit (global)"
    }
    Row(
        Modifier.fillMaxWidth().clickable { open = true }.padding(vertical = 12.dp, horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(label, Modifier.weight(1f))
        Text(labelOf(value), color = MaterialTheme.colorScheme.primary)
    }
    if (open) {
        AlertDialog(
            onDismissRequest = { open = false },
            title = { Text(label) },
            text = {
                Column {
                    options.forEach { option ->
                        Row(
                            Modifier.fillMaxWidth().clickable { onChange(option); open = false }
                                .padding(vertical = 12.dp, horizontal = 4.dp)
                        ) {
                            Text(labelOf(option), Modifier.weight(1f), fontWeight = if (option == value) FontWeight.Bold else FontWeight.Normal)
                            if (option == value) Text("✓", color = MaterialTheme.colorScheme.primary, fontWeight = FontWeight.Bold)
                        }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { open = false }) { Text(stringResource(R.string.close)) } }
        )
    }
    @Suppress("unused") val unusedRefresh = Icons.Filled.Refresh
    @Suppress("unused") val unusedHost = UrlUtils::class
    @Suppress("unused") val unusedBack = Icons.AutoMirrored.Filled.ArrowBack
}
