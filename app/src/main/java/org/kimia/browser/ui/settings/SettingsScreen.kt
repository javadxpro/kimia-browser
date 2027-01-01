package org.kimia.browser.ui.settings

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Accessibility
import androidx.compose.material.icons.filled.Layers
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Palette
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Shield
import androidx.compose.material.icons.filled.Storage
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material.icons.filled.WebAsset
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.IconButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import kotlinx.coroutines.launch
import org.kimia.browser.R
import org.kimia.browser.core.settings.BrowserSettings
import org.kimia.browser.core.KimiaCore
import org.kimia.browser.core.url.UrlUtils
import org.kimia.browser.ui.browser.BrowserViewModel
import org.kimia.browser.ui.root.RootHubScreen
import org.kimia.browser.ui.components.KimiaIconButton
import org.kimia.browser.ui.theme.ACCENTS
import android.content.Intent
import org.kimia.browser.ui.flutter.KimiaFlutterActivity
import org.kimia.browser.data.prefs.SiteTrustStore

private data class SectionInfo(val key: String, val titleRes: Int, val icon: androidx.compose.ui.graphics.vector.ImageVector)

private val SECTIONS = listOf(
    SectionInfo("general", R.string.sec_general, Icons.Filled.Settings),
    SectionInfo("appearance", R.string.sec_appearance, Icons.Filled.Palette),
    SectionInfo("search", R.string.sec_search, Icons.Filled.MoreVert),
    SectionInfo("tabs", R.string.sec_tabs, Icons.Filled.Layers),
    SectionInfo("privacy", R.string.sec_privacy, Icons.Filled.Shield),
    SectionInfo("security", R.string.sec_security, Icons.Filled.Shield),
    SectionInfo("website", R.string.sec_website, Icons.Filled.WebAsset),
    SectionInfo("downloads", R.string.sec_downloads, Icons.Filled.MoreVert),
    SectionInfo("reading", R.string.sec_reading, Icons.Filled.MoreVert),
    SectionInfo("translation", R.string.sec_translation, Icons.Filled.MoreVert),
    SectionInfo("protection", R.string.sec_content_protection, Icons.Filled.Shield),
    SectionInfo("accessibility", R.string.sec_accessibility, Icons.Filled.Accessibility),
    SectionInfo("storage", R.string.sec_storage, Icons.Filled.Storage),
    SectionInfo("advanced", R.string.sec_advanced, Icons.Filled.Tune),
    SectionInfo("about", R.string.sec_about, Icons.Filled.MoreVert)
)

@Composable
fun SettingsScreen(
    vm: BrowserViewModel,
    onBack: () -> Unit
) {
    var section by remember { mutableStateOf<String?>(null) }
    val back: () -> Unit = { section = null }

    when (val current = section) {
        null -> SettingsRoot(vm, onBack) { section = it }
        "general" -> GeneralSection(vm, back)
        "appearance" -> AppearanceSection(vm, back)
        "search" -> SearchSection(vm, back)
        "tabs" -> TabsSection(vm, back)
        "privacy" -> PrivacySection(vm, back)
        "security" -> SecuritySection(vm, back)
        "website" -> WebsiteSection(vm, back) { section = "sites" }
        "sites" -> SiteSettingsListScreen(vm, back)
        "downloads" -> DownloadsSettingsSection(vm, back)
        "reading" -> ReadingSettingsSection(vm, back)
        "translation" -> TranslationSettingsSection(vm, back)
        "protection" -> ContentProtectionSection(vm, back)
        "accessibility" -> AccessibilitySection(vm, back)
        "storage" -> StorageSection(vm, back)
        "advanced" -> AdvancedSection(vm, back) { section = "root" }
        "root" -> RootHubScreen(browserVm = vm, onBack = back)
        "about" -> AboutSection(vm, back)
        else -> SettingsRoot(vm, onBack) { section = it }
    }
}

@Composable
private fun SettingsRoot(
    vm: BrowserViewModel,
    onBack: () -> Unit,
    onOpen: (String) -> Unit
) {
    val scope = rememberCoroutineScope()
    var menuExpanded by remember { mutableStateOf(false) }
    var confirmReset by remember { mutableStateOf(false) }

    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            KimiaIconButton(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back), onClick = onBack)
            Text(
                stringResource(R.string.menu_settings),
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.weight(1f).padding(start = 4.dp)
            )
            Box {
                KimiaIconButton(Icons.Filled.MoreVert, "More") { menuExpanded = true }
                DropdownMenu(expanded = menuExpanded, onDismissRequest = { menuExpanded = false }) {
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.reset_defaults)) },
                        onClick = { menuExpanded = false; confirmReset = true }
                    )
                }
            }
        }

        LazyColumn(Modifier.fillMaxSize().padding(horizontal = 12.dp)) {
            items(SECTIONS, key = { it.key }) { info ->
                Card(
                    modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp).clickable { onOpen(info.key) },
                    shape = RoundedCornerShape(16.dp)
                ) {
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 16.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Icon(info.icon, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                        Spacer(Modifier.width(16.dp))
                        Text(stringResource(info.titleRes), style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
                        Icon(Icons.Filled.Tune, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(18.dp))
                    }
                }
            }
            item { Spacer(Modifier.height(16.dp)) }
        }
    }

    if (confirmReset) {
        AlertDialog(
            onDismissRequest = { confirmReset = false },
            title = { Text(stringResource(R.string.reset_defaults)) },
            text = { Text(stringResource(R.string.reset_defaults_confirm)) },
            confirmButton = {
                TextButton(onClick = {
                    scope.launch { vm.resetSettingsToDefaults() }
                    confirmReset = false
                }) { Text(stringResource(R.string.reset_defaults)) }
            },
            dismissButton = { TextButton(onClick = { confirmReset = false }) { Text(stringResource(R.string.cancel)) } }
        )
    }
}

// ================================================================ 1. General

@Composable
private fun GeneralSection(vm: BrowserViewModel, onBack: () -> Unit) {
    val s by vm.settings.collectAsState()
    val editText = rememberTextEditDialog()
    SettingsScaffold(title = stringResource(R.string.sec_general), onBack = onBack) {
        item {
            SectionCard {
                ActionRow("Homepage", s.homepageUrl) {
                    editText("Homepage URL", s.homepageUrl, true) { v ->
                        if (v.isNotBlank()) vm.updateSettings { it.copy(homepageUrl = v) }
                    }
                }
                ChoiceRow(
                    title = "On startup",
                    currentLabel = startupLabel(s.startupBehavior),
                    options = listOf("Restore last session", "Show homepage", "New blank tab"),
                    onPick = { idx ->
                        val value = listOf(BrowserSettings.STARTUP_RESTORE, BrowserSettings.STARTUP_HOMEPAGE, BrowserSettings.STARTUP_BLANK)[idx]
                        vm.updateSettings { it.copy(startupBehavior = value, restoreLastSession = value == BrowserSettings.STARTUP_RESTORE) }
                    }
                )
                SwitchRow("Restore last session", "Reopen your tabs after the app restarts", s.restoreLastSession) { v ->
                    vm.updateSettings { it.copy(restoreLastSession = v, startupBehavior = if (v) BrowserSettings.STARTUP_RESTORE else it.startupBehavior) }
                }
                SwitchRow("Open links in new tabs", "Links opened from pages start a new tab", s.openNewLinksInNewTab) { v ->
                    vm.updateSettings { it.copy(openNewLinksInNewTab = v) }
                }
                SwitchRow("Confirm before closing all tabs", null, s.confirmBeforeCloseAllTabs) { v ->
                    vm.updateSettings { it.copy(confirmBeforeCloseAllTabs = v) }
                }
                ChoiceRow(
                    title = "External app links",
                    currentLabel = externalLabel(s.externalAppLinks),
                    options = listOf("Ask first", "Always open app", "Block inside browser"),
                    onPick = { idx ->
                        val value = listOf(BrowserSettings.EXTERNAL_ASK, BrowserSettings.EXTERNAL_ALWAYS, BrowserSettings.EXTERNAL_BLOCK)[idx]
                        vm.updateSettings { it.copy(externalAppLinks = value) }
                    }
                )
                SwitchRow("Swipe between tabs", "Swipe the toolbar to switch tabs", s.swipeTabsEnabled) { v ->
                    vm.updateSettings { it.copy(swipeTabsEnabled = v) }
                }
                SwitchRow("Pull to refresh", "Pull down on a page to reload it", s.pullToRefreshEnabled) { v ->
                    vm.updateSettings { it.copy(pullToRefreshEnabled = v) }
                }
            }
        }
        item { InfoTextRow("External schemes such as tel:, mailto: and geo: are handed to other apps instead of loading inside the browser.") }
    }
}

private fun startupLabel(v: String) = when (v) {
    BrowserSettings.STARTUP_HOMEPAGE -> "Show homepage"
    BrowserSettings.STARTUP_BLANK -> "New blank tab"
    else -> "Restore last session"
}
private fun externalLabel(v: String) = when (v) {
    BrowserSettings.EXTERNAL_ALWAYS -> "Always open app"
    BrowserSettings.EXTERNAL_BLOCK -> "Block inside browser"
    else -> "Ask first"
}

// ============================================================= 2. Appearance

@Composable
private fun AppearanceSection(vm: BrowserViewModel, onBack: () -> Unit) {
    val s by vm.settings.collectAsState()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val imageLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            runCatching {
                context.contentResolver.takePersistableUriPermission(uri, android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            vm.updateSettings { it.copy(homepageBackgroundUri = uri.toString()) }
        }
    }

    SettingsScaffold(title = stringResource(R.string.sec_appearance), onBack = onBack) {
        item {
            SectionCard {
                ChoiceRow(
                    title = "Theme",
                    currentLabel = themeLabel(s.themeMode),
                    options = listOf("System", "Light", "Dark"),
                    onPick = { idx ->
                        val v = listOf(BrowserSettings.THEME_SYSTEM, BrowserSettings.THEME_LIGHT, BrowserSettings.THEME_DARK)[idx]
                        vm.updateSettings { it.copy(themeMode = v) }
                    }
                )
                Column(Modifier.padding(horizontal = 16.dp, vertical = 10.dp)) {
                    Text("Accent color", style = MaterialTheme.typography.bodyLarge)
                    Spacer(Modifier.height(10.dp))
                    Row(horizontalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(10.dp)) {
                        ACCENTS.forEach { (name, color) ->
                            val selected = s.accentColorArgb == color.value.toLong()
                            Box(
                                Modifier.size(40.dp)
                                    .background(color, androidx.compose.foundation.shape.CircleShape)
                                    .clickable { vm.updateSettings { it.copy(accentColorArgb = color.value.toLong()) } },
                                contentAlignment = Alignment.Center
                            ) {
                                if (selected) Text("✓", color = androidx.compose.ui.graphics.Color.White, fontWeight = FontWeight.Bold)
                            }
                            @Suppress("UNUSED_EXPRESSION") name
                        }
                    }
                }
                ChoiceRow(
                    title = "Toolbar position",
                    currentLabel = if (s.toolbarPosition == BrowserSettings.TOOLBAR_TOP) "Top" else "Bottom",
                    options = listOf("Top", "Bottom"),
                    onPick = { idx -> vm.updateSettings { it.copy(toolbarPosition = if (idx == 0) BrowserSettings.TOOLBAR_TOP else BrowserSettings.TOOLBAR_BOTTOM) } }
                )
                SwitchRow("Full-screen browsing", "Hide system bars while browsing", s.fullScreenBrowsing) { v -> vm.updateSettings { it.copy(fullScreenBrowsing = v) } }
                SwitchRow("Immersive mode", "Also hide system bars in fullscreen video", s.immersiveMode) { v -> vm.updateSettings { it.copy(immersiveMode = v) } }
                SliderRow("App text size", "${s.appFontScalePercent}%", s.appFontScalePercent.toFloat(), 80f..200f, steps = 23) { v ->
                    vm.updateSettings { it.copy(appFontScalePercent = v.toInt()) }
                }
            }
        }
        item {
            SectionCard(title = "Toolbar buttons") {
                SwitchRow("Home button", null, s.showHomeButton) { v -> vm.updateSettings { it.copy(showHomeButton = v) } }
                SwitchRow("Bookmarks button", null, s.showBookmarksButton) { v -> vm.updateSettings { it.copy(showBookmarksButton = v) } }
                SwitchRow("Tabs button", null, s.showTabsButton) { v -> vm.updateSettings { it.copy(showTabsButton = v) } }
                SwitchRow("Menu button", null, s.showMenuButton) { v -> vm.updateSettings { it.copy(showMenuButton = v) } }
            }
        }
        item {
            SectionCard(title = "Homepage") {
                ActionRow("Background image", s.homepageBackgroundUri?.let { UrlUtils.displayHost(it) } ?: "Default") {
                    imageLauncher.launch(arrayOf("image/*"))
                }
                if (s.homepageBackgroundUri != null) {
                    ActionRow("Remove background image", null, destructive = true) {
                        vm.updateSettings { it.copy(homepageBackgroundUri = null) }
                    }
                }
                SwitchRow("Show frequently visited", null, s.homepageShowFrequent) { v -> vm.updateSettings { it.copy(homepageShowFrequent = v) } }
                SwitchRow("Show recently visited", null, s.homepageShowRecent) { v -> vm.updateSettings { it.copy(homepageShowRecent = v) } }
                SwitchRow("Show bookmark shortcuts", null, s.homepageShowBookmarks) { v -> vm.updateSettings { it.copy(homepageShowBookmarks = v) } }
                SwitchRow("Show downloads card", null, s.homepageShowDownloads) { v -> vm.updateSettings { it.copy(homepageShowDownloads = v) } }
            }
        }
        item { InfoTextRow("Full-screen and immersive modes are applied while the browser is visible.") }
        @Suppress("unused") scope.hashCode()
    }
}

private fun themeLabel(v: String) = when (v) {
    BrowserSettings.THEME_LIGHT -> "Light"
    BrowserSettings.THEME_DARK -> "Dark"
    else -> "System"
}

// ================================================================= 3. Search

@Composable
private fun SearchSection(vm: BrowserViewModel, onBack: () -> Unit) {
    val s by vm.settings.collectAsState()
    val engines by vm.searchEngines.collectAsState()
    val scope = rememberCoroutineScope()
    var showAddEngine by remember { mutableStateOf(false) }

    SettingsScaffold(title = stringResource(R.string.sec_search), onBack = onBack) {
        item {
            SectionCard {
                ChoiceRow(
                    title = "Default search engine",
                    currentLabel = engines.firstOrNull { it.id == s.defaultSearchEngineId }?.name ?: s.defaultSearchEngineId,
                    options = engines.map { it.name },
                    onPick = { idx -> vm.updateSettings { it.copy(defaultSearchEngineId = engines[idx].id) } }
                )
                SwitchRow("Show search suggestions", "Suggestions from the search engine as you type", s.showSearchSuggestions) { v -> vm.updateSettings { it.copy(showSearchSuggestions = v) } }
                SwitchRow("Suggestions in private tabs", "No queries leave the device from private tabs unless enabled", s.suggestionsInPrivateTabs) { v -> vm.updateSettings { it.copy(suggestionsInPrivateTabs = v) } }
                SwitchRow("Save search history", null, s.searchHistoryEnabled) { v -> vm.updateSettings { it.copy(searchHistoryEnabled = v) } }
                SwitchRow("Show history in address bar", null, s.omniboxShowHistory) { v -> vm.updateSettings { it.copy(omniboxShowHistory = v) } }
                SwitchRow("Show bookmarks in address bar", null, s.omniboxShowBookmarks) { v -> vm.updateSettings { it.copy(omniboxShowBookmarks = v) } }
            }
        }
        item { SectionCard(title = "Search engines") { CustomEnginesList(vm, onAdd = { showAddEngine = true }) } }
        item { InfoTextRow("Custom templates must contain {query}. Self-hosted engines (e.g. SearXNG) work without any KIMIA service.") }
    }

    if (showAddEngine) {
        AddCustomEngineDialog(
            onDismiss = { showAddEngine = false },
            onSave = { engine ->
                scope.launch { vm.app.customEngines.insert(engine) }
                showAddEngine = false
            }
        )
    }
}

// ================================================================== 4. Tabs

@Composable
private fun TabsSection(vm: BrowserViewModel, onBack: () -> Unit) {
    val s by vm.settings.collectAsState()
    SettingsScaffold(title = stringResource(R.string.sec_tabs), onBack = onBack) {
        item {
            SectionCard {
                ChoiceRow(
                    title = "Background tab loading",
                    currentLabel = backgroundLoadingLabel(s.backgroundTabLoading),
                    options = listOf("Load immediately", "Load when opened"),
                    onPick = { idx ->
                        val v = if (idx == 0) BrowserSettings.BG_IMMEDIATE else BrowserSettings.BG_ON_DEMAND
                        vm.updateSettings { it.copy(backgroundTabLoading = v) }
                    }
                )
                SliderRow("Suspend inactive tabs after", if (s.autoSuspendAfterMinutes == 0) "Never" else "${s.autoSuspendAfterMinutes} min",
                    s.autoSuspendAfterMinutes.toFloat(), 0f..240f, steps = 47) { v -> vm.updateSettings { it.copy(autoSuspendAfterMinutes = v.toInt()) } }
                SliderRow("Maximum active WebViews", "${s.maxActiveWebViews}", s.maxActiveWebViews.toFloat(), 1f..10f, steps = 8) { v -> vm.updateSettings { it.copy(maxActiveWebViews = v.toInt()) } }
                SliderRow("Recently closed tabs kept", "${s.restoreClosedTabLimit}", s.restoreClosedTabLimit.toFloat(), 0f..50f, steps = 49) { v -> vm.updateSettings { it.copy(restoreClosedTabLimit = v.toInt()) } }
                SwitchRow("Tab previews", "Capture thumbnails for the tab grid", s.showTabPreviews) { v -> vm.updateSettings { it.copy(showTabPreviews = v) } }
                SwitchRow("KIMIA engine (experimental)", "Render pages with the Rust engine instead of WebView", s.nativeEngine) { v -> vm.updateSettings { it.copy(nativeEngine = v) } }
                SwitchRow("Confirm closing private tabs", null, s.confirmClosePrivateTabs) { v -> vm.updateSettings { it.copy(confirmClosePrivateTabs = v) } }
            }
        }
        item { InfoTextRow("Suspended tabs release their WebView to save memory and reload when reopened. Pinned tabs are never suspended.") }
    }
}

private fun backgroundLoadingLabel(v: String) = when (v) {
    BrowserSettings.BG_IMMEDIATE -> "Load immediately"
    BrowserSettings.BG_NEVER -> "Never load in background"
    else -> "Load when opened"
}

// =============================================================== 5. Privacy

@Composable
private fun PrivacySection(vm: BrowserViewModel, onBack: () -> Unit) {
    val s by vm.settings.collectAsState()
    val scope = rememberCoroutineScope()
    SettingsScaffold(title = stringResource(R.string.sec_privacy), onBack = onBack) {
        item { SectionCard(title = stringResource(R.string.clear_browsing_data)) { ClearDataActions(vm, scope) } }
        item {
            SectionCard {
                SwitchRow("Block pop-ups", null, s.blockPopups) { v -> vm.updateSettings { it.copy(blockPopups = v) } }
                ChoiceRow(
                    title = "Third-party cookies",
                    currentLabel = cookiesLabel(s.thirdPartyCookies),
                    options = listOf("Block third-party", "Allow all", "Block all"),
                    onPick = { idx ->
                        val v = listOf(BrowserSettings.COOKIES_BLOCK_THIRD_PARTY, BrowserSettings.COOKIES_ALLOW_ALL, BrowserSettings.COOKIES_BLOCK_ALL)[idx]
                        vm.updateSettings { it.copy(thirdPartyCookies = v) }
                    }
                )
                SwitchRow("Send Do Not Track", "Sends the DNT: 1 header and prefers sites that honor it", s.doNotTrack) { v -> vm.updateSettings { it.copy(doNotTrack = v) } }
                SwitchRow("HTTPS-Only mode", "Upgrade http:// to https:// automatically", s.httpsOnly) { v -> vm.updateSettings { it.copy(httpsOnly = v) } }
                SwitchRow("Tracking protection", "Block known trackers (see Content Protection)", s.trackingProtection) { v -> vm.updateSettings { it.copy(trackingProtection = v) } }
                SwitchRow("Remember site permissions", "Ask once per site instead of every time", s.rememberSitePermissions) { v -> vm.updateSettings { it.copy(rememberSitePermissions = v) } }
            }
        }
        item {
            SectionCard(title = stringResource(R.string.site_trust_settings_title)) {
                SiteTrustLists()
            }
        }
        item {
            SectionCard(title = "Clear on exit") {
                SwitchRow("Clear history on exit", null, s.clearHistoryOnExit) { v -> vm.updateSettings { it.copy(clearHistoryOnExit = v) } }
                SwitchRow("Clear cookies on exit", null, s.clearCookiesOnExit) { v -> vm.updateSettings { it.copy(clearCookiesOnExit = v) } }
                SwitchRow("Clear cache on exit", null, s.clearCacheOnExit) { v -> vm.updateSettings { it.copy(clearCacheOnExit = v) } }
            }
        }
        item { InfoTextRow(stringResource(R.string.private_browsing_note)) }
    }
}

private fun cookiesLabel(v: String) = when (v) {
    BrowserSettings.COOKIES_ALLOW_ALL -> "Allow all"
    BrowserSettings.COOKIES_BLOCK_ALL -> "Block all"
    else -> "Block third-party"
}

/**
 * Site-trust lists: hosts the user approved with "always allow" and
 * hosts they blocked. Removing a host sends it back to "ask first".
 */
@Composable
private fun SiteTrustLists() {
    val context = LocalContext.current
    val store = remember { SiteTrustStore(context) }
    var version by remember { mutableIntStateOf(0) }
    val allowed = remember(version) { store.allowedHosts().sorted() }
    val denied = remember(version) { store.deniedHosts().sorted() }
    Text(
        stringResource(R.string.site_trust_settings_note),
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant
    )
    Spacer(Modifier.height(12.dp))
    Text(
        stringResource(R.string.site_trust_allowed_header),
        style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant
    )
    if (allowed.isEmpty()) {
        Text(
            stringResource(R.string.site_trust_empty),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
    } else {
        allowed.forEach { host ->
            HostRow(host) {
                store.forget(host)
                version++
            }
        }
    }
    Spacer(Modifier.height(12.dp))
    Text(
        stringResource(R.string.site_trust_denied_header),
        style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant
    )
    if (denied.isEmpty()) {
        Text(
            stringResource(R.string.site_trust_empty),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
    } else {
        denied.forEach { host ->
            HostRow(host) {
                store.forget(host)
                version++
            }
        }
    }
}

@Composable
private fun HostRow(host: String, onRemove: () -> Unit) {
    Row(
        modifier = Modifier.fillMaxWidth().padding(vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(
            host,
            modifier = Modifier.weight(1f),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
        IconButton(onClick = onRemove) {
            Icon(Icons.Filled.Close, contentDescription = host)
        }
    }
}

// =============================================================== 6. Security

@Composable
private fun SecuritySection(vm: BrowserViewModel, onBack: () -> Unit) {
    val s by vm.settings.collectAsState()
    SettingsScaffold(title = stringResource(R.string.sec_security), onBack = onBack) {
        item {
            SectionCard {
                SwitchRow("JavaScript", "Required by most modern sites. Can be overridden per site.", s.javaScriptEnabled) { v -> vm.updateSettings { it.copy(javaScriptEnabled = v) } }
                SwitchRow("Block unsafe URL schemes", "Blocks javascript:, data: text/html and similar navigation tricks", s.blockUnsafeSchemes) { v -> vm.updateSettings { it.copy(blockUnsafeSchemes = v) } }
                SwitchRow("Ask before opening other apps", "Confirm before tel:, mailto:, intent: … leave the browser", s.askBeforeExternalApp) { v -> vm.updateSettings { it.copy(askBeforeExternalApp = v) } }
                SwitchRow("Show secure connection indicator", null, s.showSecureConnectionIndicator) { v -> vm.updateSettings { it.copy(showSecureConnectionIndicator = v) } }
                SwitchRow("Warn on insecure (http) sites", null, s.warnOnHttp) { v -> vm.updateSettings { it.copy(warnOnHttp = v) } }
            }
        }
        item {
            Card(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp),
                shape = RoundedCornerShape(16.dp)
            ) {
                Column(Modifier.padding(16.dp)) {
                    Text("Certificate errors", fontWeight = FontWeight.Bold)
                    Spacer(Modifier.height(6.dp))
                    Text(
                        "If a certificate is invalid, expired or untrusted, KIMIA stops and shows the error. There is no “proceed anyway” option — certificate validation is never bypassed.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
            }
        }
    }
}

// =============================================================== 7. Website

@Composable
private fun WebsiteSection(vm: BrowserViewModel, onBack: () -> Unit, onOpenSites: () -> Unit) {
    val s by vm.settings.collectAsState()
    val editText = rememberTextEditDialog()
    SettingsScaffold(title = stringResource(R.string.sec_website), onBack = onBack) {
        item {
            SectionCard {
                SwitchRow("Cookies", null, s.cookiesEnabledGlobal) { v -> vm.updateSettings { it.copy(cookiesEnabledGlobal = v) } }
                SwitchRow("Images", "Turning this off blocks image loading on pages", s.imagesEnabled) { v -> vm.updateSettings { it.copy(imagesEnabled = v) } }
                SwitchRow("Block autoplay media", "Audio/video requires a tap to start", s.autoplayBlocked) { v -> vm.updateSettings { it.copy(autoplayBlocked = v) } }
                SwitchRow("Desktop site by default", null, s.desktopModeDefault) { v -> vm.updateSettings { it.copy(desktopModeDefault = v) } }
                ChoiceRow(
                    title = "User agent",
                    currentLabel = uaLabel(s.userAgentMode),
                    options = listOf("Automatic", "Desktop", "Mobile", "Custom"),
                    onPick = { idx ->
                        val v = listOf(BrowserSettings.UA_AUTO, BrowserSettings.UA_DESKTOP, BrowserSettings.UA_MOBILE, BrowserSettings.UA_CUSTOM)[idx]
                        vm.updateSettings { it.copy(userAgentMode = v) }
                    }
                )
                if (s.userAgentMode == BrowserSettings.UA_CUSTOM) {
                    ActionRow("Custom user-agent string", s.customUserAgent.ifBlank { "Not set" }) {
                        editText("Custom user-agent", s.customUserAgent, true) { v -> vm.updateSettings { it.copy(customUserAgent = v) } }
                    }
                }
                SliderRow("Default font size", "${s.defaultFontSizeSp} sp", s.defaultFontSizeSp.toFloat(), 10f..32f, steps = 21) { v -> vm.updateSettings { it.copy(defaultFontSizeSp = v.toInt()) } }
                SliderRow("Text zoom", "${s.textZoomPercent}%", s.textZoomPercent.toFloat(), 50f..300f, steps = 49) { v -> vm.updateSettings { it.copy(textZoomPercent = v.toInt()) } }
                SwitchRow("Allow pinch zoom", null, s.forceZoomEnabled) { v -> vm.updateSettings { it.copy(forceZoomEnabled = v) } }
                ChoiceRow(
                    title = "WebRTC IP exposure",
                    currentLabel = webrtcLabel(s.webRtcPolicy),
                    options = listOf("Default (hide local IP)", "Public IP", "Disable WebRTC"),
                    onPick = { idx ->
                        val v = listOf(BrowserSettings.WEBRTC_DEFAULT_IP, BrowserSettings.WEBRTC_PUBLIC_IP, BrowserSettings.WEBRTC_DISABLE)[idx]
                        vm.updateSettings { it.copy(webRtcPolicy = v) }
                    }
                )
                ChoiceRow(
                    title = "Clipboard access from pages",
                    currentLabel = clipboardLabel(s.clipboardPolicy),
                    options = listOf("Ask (browser default)", "Allow", "Block"),
                    onPick = { idx ->
                        val v = listOf(BrowserSettings.CLIPBOARD_ASK, BrowserSettings.CLIPBOARD_ALLOW, BrowserSettings.CLIPBOARD_BLOCK)[idx]
                        vm.updateSettings { it.copy(clipboardPolicy = v) }
                    }
                )
                SwitchRow("File uploads", "Allow pages to open the system file picker", s.fileUploadEnabled) { v -> vm.updateSettings { it.copy(fileUploadEnabled = v) } }
                ActionRow(stringResource(R.string.site_permissions), "Per-website overrides for JavaScript, cookies, permissions and more") { onOpenSites() }
            }
        }
        item { InfoTextRow("Per-site settings override these global values when configured. WebRTC and clipboard policies are enforced with page-level shims because stock WebView exposes no API for them.") }
    }
    @Suppress("unused") val ctx = LocalContext.current
    @Suppress("unused") val hasCam = ContextCompat.checkSelfPermission(LocalContext.current, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
}

private fun uaLabel(v: String) = when (v) {
    BrowserSettings.UA_DESKTOP -> "Desktop"
    BrowserSettings.UA_MOBILE -> "Mobile"
    BrowserSettings.UA_CUSTOM -> "Custom"
    else -> "Automatic"
}
private fun webrtcLabel(v: String) = when (v) {
    BrowserSettings.WEBRTC_PUBLIC_IP -> "Public IP"
    BrowserSettings.WEBRTC_DISABLE -> "Disable WebRTC"
    else -> "Default (hide local IP)"
}
private fun clipboardLabel(v: String) = when (v) {
    BrowserSettings.CLIPBOARD_ALLOW -> "Allow"
    BrowserSettings.CLIPBOARD_BLOCK -> "Block"
    else -> "Ask (browser default)"
}

// Small local SectionCard alias used by this file (delegates to components one).
@Composable
private fun SectionCard(title: String? = null, content: @Composable () -> Unit) {
    org.kimia.browser.ui.components.SectionCard(title = title, content = content)
}

// =============================================================== Advanced

@Composable
private fun AdvancedSection(vm: BrowserViewModel, onBack: () -> Unit, onOpenRoot: () -> Unit) {
    @Suppress("UNUSED_EXPRESSION") vm
    val context = LocalContext.current
    SettingsScaffold(title = stringResource(R.string.sec_advanced), onBack = onBack) {
        item {
            SectionCard {
                ActionRow(
                    stringResource(R.string.root_extensions),
                    "Optional root modules: network, privacy, certificates, backup, processes, automation and diagnostics. The browser works normally without root."
                ) { onOpenRoot() }
            }
        }
        item {
            SectionCard {
                ActionRow(
                    stringResource(R.string.flutter_lab),
                    stringResource(R.string.flutter_lab_subtitle)
                ) {
                    context.startActivity(Intent(context, KimiaFlutterActivity::class.java))
                }
            }
        }
        item {
            SectionCard {
                ActionRow(
                    stringResource(R.string.kimia_core),
                    stringResource(
                        if (KimiaCore.isAvailable) R.string.kimia_core_loaded
                        else R.string.kimia_core_missing
                    )
                ) {}
            }
        }
        item {
            InfoTextRow("Root features are modular and off until you enable them. Nothing here runs from web content, and every operation is validated, logged and reversible where possible.")
        }
    }
}
