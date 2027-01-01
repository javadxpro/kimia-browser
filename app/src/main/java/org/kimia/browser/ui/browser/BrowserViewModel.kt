package org.kimia.browser.ui.browser

import android.app.Application
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.view.View
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.kimia.browser.KimiaApplication
import org.kimia.browser.core.backup.BackupManager
import org.kimia.browser.core.blocker.BlockerEngine
import org.kimia.browser.core.bookmarks.BookmarkTree
import org.kimia.browser.core.download.DownloadCore
import org.kimia.browser.core.json.Json
import org.kimia.browser.core.json.JsonObject
import org.kimia.browser.core.model.BlockRule
import org.kimia.browser.core.model.BlockRuleType
import org.kimia.browser.core.model.BlockedRequestRecord
import org.kimia.browser.core.model.BlockerStats
import org.kimia.browser.core.model.Bookmark
import org.kimia.browser.core.model.CustomSearchEngineRecord
import org.kimia.browser.core.model.DownloadRecord
import org.kimia.browser.core.model.HistoryEntry
import org.kimia.browser.core.model.SiteSettings
import org.kimia.browser.core.model.TabGroup
import org.kimia.browser.core.model.TranslationRecord
import org.kimia.browser.core.qr.QrUtils
import org.kimia.browser.core.reader.ReaderExtractor
import org.kimia.browser.core.search.SearchEngine
import org.kimia.browser.core.search.SearchEngines
import org.kimia.browser.core.settings.BrowserSettings
import org.kimia.browser.core.tabs.BrowserTab
import org.kimia.browser.core.tabs.TabManager
import org.kimia.browser.core.translate.LanguageDetector
import org.kimia.browser.core.translate.TranslationProviders
import org.kimia.browser.core.url.UrlUtils
import org.kimia.browser.download.DownloadEngine
import org.kimia.browser.util.AppIntents
import org.kimia.browser.web.WebHost
import org.kimia.browser.data.prefs.SiteTrustStore
import org.kimia.browser.web.SiteTrust
import org.kimia.browser.web.TrustChoice
import org.kimia.browser.web.TrustVerdict
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.util.UUID

data class TabSnapshot(
    val tabs: List<BrowserTab> = emptyList(),
    val groups: List<TabGroup> = emptyList(),
    val selectedTabId: String? = null,
    val closedCount: Int = 0
)

data class OmniboxSuggestion(
    val title: String,
    val subtitle: String,
    val url: String? = null,
    val searchQuery: String? = null,
    val kind: Kind
) {
    enum class Kind { HISTORY, BOOKMARK, SEARCH_HISTORY, ENGINE_SUGGESTION, SEARCH }
}

data class PermissionAsk(
    val tabId: String,
    val host: String,
    val resourceLabel: String,
    val callback: (Boolean) -> Unit
)

/** A pending site-trust prompt for an unrecognized site. */
data class TrustAsk(
    val tabId: String,
    val host: String,
    val url: String,
    val callback: (TrustChoice) -> Unit
)

data class SslBlockage(val tabId: String, val url: String, val message: String)

/**
 * Central UI state holder. Owns the [TabManager], observes settings, mediates
 * WebView callbacks, downloads, blocker, reader, translation and backup.
 */
class BrowserViewModel(application: Application) : AndroidViewModel(application) {

    val app: KimiaApplication = application as KimiaApplication

    // ------------------------------------------------------------ settings
    val settings: StateFlow<BrowserSettings> = app.settingsStore.settingsFlow
        .stateIn(viewModelScope, SharingStarted.Eagerly, BrowserSettings.DEFAULT)

    val customEngines: StateFlow<List<CustomSearchEngineRecord>> =
        app.customEngines.all.stateIn(viewModelScope, SharingStarted.Eagerly, emptyList())

    val searchEngines: StateFlow<List<SearchEngine>> = app.customEngines.all.map { customs ->
        SearchEngines.BUILT_IN + customs.map { rec ->
            SearchEngine(rec.id, rec.name, rec.searchTemplate, rec.suggestionsTemplate, rec.imageSearchTemplate, rec.homepageUrl, isCustom = true)
        }
    }.stateIn(viewModelScope, SharingStarted.Eagerly, SearchEngines.BUILT_IN)

    fun defaultEngine(): SearchEngine =
        searchEngines.value.firstOrNull { it.id == settings.value.defaultSearchEngineId }
            ?: SearchEngines.DUCKDUCKGO

    fun updateSettings(transform: (BrowserSettings) -> BrowserSettings) {
        viewModelScope.launch {
            app.settingsStore.update(transform)
        }
    }

    fun resetSettingsToDefaults() {
        viewModelScope.launch { app.settingsStore.resetToDefaults() }
    }

    // --------------------------------------------------------------- tabs
    val tabManager = TabManager()

    private val _tabState = MutableStateFlow(TabSnapshot())
    val tabState: StateFlow<TabSnapshot> = _tabState.asStateFlow()

    private val _progress = MutableStateFlow<Map<String, Int>>(emptyMap())
    val progress: StateFlow<Map<String, Int>> = _progress.asStateFlow()

    private val _navigation = MutableStateFlow<Map<String, Pair<Boolean, Boolean>>>(emptyMap())
    val navigation: StateFlow<Map<String, Pair<Boolean, Boolean>>> = _navigation.asStateFlow()

    private val _secure = MutableStateFlow<Map<String, Boolean>>(emptyMap())
    val securePages: StateFlow<Map<String, Boolean>> = _secure.asStateFlow()

    private val _thumbnails = MutableStateFlow<Map<String, Bitmap>>(emptyMap())
    val thumbnails: StateFlow<Map<String, Bitmap>> = _thumbnails.asStateFlow()

    data class PendingDownload(
        val url: String, val fileName: String, val mimeType: String?,
        val cookies: String?, val userAgent: String?, val referer: String?
    )

    private val _pendingDownload = MutableStateFlow<PendingDownload?>(null)
    val pendingDownload: StateFlow<PendingDownload?> = _pendingDownload.asStateFlow()

    private val _externalAsk = MutableStateFlow<String?>(null)
    val externalAsk: StateFlow<String?> = _externalAsk.asStateFlow()

    fun confirmExternalAsk() {
        val url = _externalAsk.value ?: return
        _externalAsk.value = null
        startExternalIntent(url)
    }
    fun dismissExternalAsk() { _externalAsk.value = null }

    fun confirmPendingDownload(destinationTreeUri: String?) {
        val pending = _pendingDownload.value ?: return
        _pendingDownload.value = null
        viewModelScope.launch {
            val result = downloadEngine.enqueue(
                url = pending.url,
                suggestedFileName = pending.fileName,
                mimeType = pending.mimeType,
                cookies = pending.cookies,
                userAgent = pending.userAgent,
                referer = pending.referer,
                doNotTrack = settings.value.doNotTrack,
                destinationTreeUri = destinationTreeUri ?: settings.value.downloadDirectoryUri
            )
            if (result.isFailure) _messages.emit("Insufficient storage")
        }
    }
    fun dismissPendingDownload() { _pendingDownload.value = null }

    private val _sslBlocked = MutableStateFlow<SslBlockage?>(null)
    val sslBlocked: StateFlow<SslBlockage?> = _sslBlocked.asStateFlow()
    fun dismissSslBlockage() { _sslBlocked.value = null }

    private val _permissionAsk = MutableStateFlow<PermissionAsk?>(null)
    val permissionAsk: StateFlow<PermissionAsk?> = _permissionAsk.asStateFlow()

    private val _trustAsk = MutableStateFlow<TrustAsk?>(null)
    val trustAsk: StateFlow<TrustAsk?> = _trustAsk.asStateFlow()

    private val _siteBlockedNotice = MutableStateFlow<String?>(null)
    val siteBlockedNotice: StateFlow<String?> = _siteBlockedNotice.asStateFlow()

    /** User site-trust decisions; backs the navigation gates and the Settings lists. */
    val siteTrustStore: SiteTrustStore by lazy { SiteTrustStore(application) }

    private val _fullscreenView = MutableStateFlow<View?>(null)
    val fullscreenView: StateFlow<View?> = _fullscreenView.asStateFlow()

    private val _messages = MutableSharedFlow<String>(extraBufferCapacity = 8)
    val messages: SharedFlow<String> = _messages.asSharedFlow()

    private val webViewStates = HashMap<String, android.os.Bundle>()

    lateinit var webHost: WebHost
        private set
    private var webHostAttached = false

    val isWebHostAttached: Boolean get() = webHostAttached

    private var sessionRestoreDone = false
    private val pendingIntents = mutableListOf<Intent>()

    val blockerEngine = BlockerEngine()
    private val _blockerStats = MutableStateFlow(BlockerStats())
    val blockerStats: StateFlow<BlockerStats> = _blockerStats.asStateFlow()

    val downloads: StateFlow<List<DownloadRecord>> = app.downloadEngine.records
    val downloadEngine: DownloadEngine get() = app.downloadEngine

    init {
        viewModelScope.launch {
            // 1) Restore previous session (non-private tabs only are persisted).
            val saved = runCatching { app.tabs.loadSession() }.getOrNull()
            val dbGroups = runCatching { app.tabs.allGroups() }.getOrDefault(emptyList())
            val current = settings.first()
            when {
                current.restoreLastSession && !saved.isNullOrBlank() && tabManager.restoreSession(saved) -> {
                    tabManager.restoreGroups(dbGroups)
                }
                current.startupBehavior == BrowserSettings.STARTUP_RESTORE && !saved.isNullOrBlank() -> {
                    if (tabManager.restoreSession(saved)) tabManager.restoreGroups(dbGroups)
                }
                else -> { /* fall through to starter tab */ }
            }
            if (tabManager.tabs.isEmpty()) {
                createTabInternal(url = homeUrl(), select = true)
            }
            tabManager.restoreGroups(dbGroups)
            publishTabState()
            sessionRestoreDone = true
            val queued = pendingIntents.toList()
            pendingIntents.clear()
            queued.forEach { handleIncomingIntentNow(it) }
        }
        viewModelScope.launch {
            settings.collect { s ->
                if (webHostAttached) webHost.currentSettings = s
                syncBlockerFromSettings(s)
            }
        }
        viewModelScope.launch {
            loadBlockerRules()
            loadBlockerStats()
        }
    }

    /** Called once by the UI layer after constructing the [WebHost]. */
    fun attachWebHost(host: WebHost) {
        if (webHostAttached) return
        webHost = host
        webHostAttached = true
        host.currentSettings = settings.value
        host.blockerEngine = blockerEngine
        host.siteSettingsResolver = { hostName -> app.siteSettings.byHost(hostName) }
        host.onHistoryRecord = { url, title, isPrivate ->
            if (!isPrivate) viewModelScope.launch { app.history.recordVisit(url, title) }
        }
        host.onBlockedRequest = { pageHost, blockedHost, url, reason ->
            onRequestBlocked(pageHost, blockedHost, url, reason)
        }
        publishTabState()
    }

    fun onActivityDestroyed() {
        if (webHostAttached) runCatching { webHost.destroyAll() }
        saveSessionNow()
    }

    // ---------------------------------------------------------- tab actions

    fun homeUrl(): String {
        val h = settings.value.homepageUrl
        return h.ifBlank { "kimia://home" }
    }

    fun isHomeUrl(url: String?): Boolean {
        if (url.isNullOrBlank() || url == "about:blank") return true
        val home = homeUrl()
        return url == home || url == "kimia://home"
    }

    fun newTab(url: String = homeUrl(), isPrivate: Boolean = false, groupId: Long? = null, title: String = ""): BrowserTab {
        val tab = createTabInternal(url = url, isPrivate = isPrivate, groupId = groupId, title = title)
        publishTabState()
        saveSessionSoon()
        return tab
    }

    private fun createTabInternal(
        url: String,
        title: String = "",
        groupId: Long? = null,
        isPrivate: Boolean = false,
        desktopMode: Boolean = false,
        select: Boolean = true
    ): BrowserTab = tabManager.createTab(
        url = url, title = title, groupId = groupId,
        isPrivate = isPrivate, desktopMode = desktopMode, select = select
    )

    fun selectTab(id: String) {
        val previous = tabManager.selectedTabId
        if (previous != null && previous != id) captureThumbnail(previous)
        tabManager.selectTab(id)
        publishTabState()
        saveSessionSoon()
    }

    fun closeTab(id: String) {
        val tab = tabManager.tabById(id) ?: return
        checkSuspendState(id)
        val closed = tabManager.closeTab(id)
        if (webHostAttached) webHost.destroy(id)
        if (closed != null && !closed.isPrivate) {
            viewModelScope.launch {
                runCatching {
                    app.tabs.addClosedTab(
                        org.kimia.browser.core.model.ClosedTab(
                            title = closed.title, url = closed.url, groupId = closed.groupId
                        )
                    )
                }
            }
        }
        if (tabManager.tabs.isEmpty()) {
            createTabInternal(url = homeUrl(), select = true)
        }
        publishTabState()
        saveSessionSoon()
    }

    fun closeAllTabs(includePrivate: Boolean = true) {
        val ids = tabManager.tabs.filter { includePrivate || !it.isPrivate }.map { it.id }
        ids.forEach { closeTab(it) }
        if (tabManager.tabs.isEmpty()) createTabInternal(url = homeUrl(), select = true)
        publishTabState()
        saveSessionSoon()
    }

    fun closeOtherTabs(keepId: String) {
        val ids = tabManager.tabs.filter { it.id != keepId }.map { it.id }
        ids.forEach { closeTab(it) }
        publishTabState()
        saveSessionSoon()
    }

    fun duplicateTab(id: String) {
        tabManager.duplicateTab(id)?.let { copy ->
            // move copy right after source
            val srcIndex = tabManager.tabs.indexOfFirst { it.id == id }
            if (srcIndex >= 0) tabManager.moveTab(copy.id, srcIndex + 1)
            publishTabState()
            saveSessionSoon()
        }
    }

    fun reopenClosedTab() {
        val tab = tabManager.reopenClosedTab()
        if (tab != null) {
            publishTabState()
            saveSessionSoon()
        } else {
            viewModelScope.launch { _messages.emit("No recently closed tab") }
        }
    }

    fun reopenClosedFromDb(closed: org.kimia.browser.core.model.ClosedTab) {
        viewModelScope.launch {
            app.tabs.deleteClosedTab(closed.id)
            createTabInternal(url = closed.url, title = closed.title, groupId = closed.groupId)
            publishTabState()
            saveSessionSoon()
        }
    }

    fun setPinned(tabId: String, pinned: Boolean) {
        tabManager.setPinned(tabId, pinned)
        publishTabState()
        saveSessionSoon()
    }

    fun moveTabToGroup(tabId: String, groupId: Long?) {
        tabManager.moveTabToGroup(tabId, groupId)
        publishTabState()
        saveSessionSoon()
    }

    fun moveTab(tabId: String, toIndex: Int) {
        tabManager.moveTab(tabId, toIndex)
        publishTabState()
        saveSessionSoon()
    }

    fun setDesktopMode(tabId: String, enabled: Boolean) {
        val tab = tabManager.tabById(tabId) ?: return
        tab.desktopMode = enabled
        if (webHostAttached) {
            viewModelScope.launch {
                val site = app.siteSettings.byHost(UrlUtils.hostOf(tab.url) ?: "")
                webHost.webView(tabId)?.let { webHost.applySettings(it, tab, site) }
                webHost.load(tab, tab.url)
            }
        }
        publishTabState()
    }

    fun searchTabs(query: String): List<BrowserTab> = tabManager.searchTabs(query)

    // -------------------------------------------------------------- groups

    fun createGroup(name: String, colorIndex: Int = 0) {
        viewModelScope.launch {
            runCatching {
                val id = app.tabs.insertGroup(TabGroup(name = name, colorIndex = colorIndex))
                syncGroupsFromDb()
                id
            }
        }
    }

    /** Creates a group and returns its id (for "move tab to new group" flows). */
    suspend fun createGroupAndGetId(name: String, colorIndex: Int = 0): Long {
        val id = app.tabs.insertGroup(TabGroup(name = name, colorIndex = colorIndex))
        syncGroupsFromDb()
        return id
    }

    fun renameGroup(id: Long, newName: String) {
        viewModelScope.launch {
            val group = tabManager.groups.firstOrNull { it.id == id } ?: return@launch
            group.name = newName
            runCatching { app.tabs.updateGroup(group) }
            syncGroupsFromDb()
        }
    }

    fun deleteGroup(id: Long) {
        viewModelScope.launch {
            tabManager.deleteGroup(id, moveTabsToUngrouped = true)
            runCatching { app.tabs.deleteGroup(id) }
            publishTabState()
            saveSessionSoon()
        }
    }

    /** Suspends idle tabs (destroys WebViews beyond the active budget). */
    fun enforceWebViewBudget() {
        if (!webHostAttached) return
        val s = settings.value
        val maxActive = s.maxActiveWebViews.coerceIn(1, 20)
        val selected = tabManager.selectedTabId
        val candidates = tabManager.suspensionCandidates(
            idleMillis = s.autoSuspendAfterMinutes.coerceAtLeast(0).toLong() * 60_000L
        )
        var excess = webHost.activeWebViewCount() - maxActive
        for (tab in candidates) {
            if (excess <= 0) break
            if (tab.id == selected) continue
            checkSuspendState(tab.id, suspend = true)
            excess--
        }
    }

    private fun checkSuspendState(tabId: String, suspend: Boolean = false) {
        if (webHostAttached) {
            webViewStates[tabId] = webHost.saveWebViewState(tabId) ?: android.os.Bundle()
        }
        tabManager.markSuspended(tabId, suspend)
    }

    fun captureThumbnail(tabId: String) {
        if (!webHostAttached || !settings.value.showTabPreviews) return
        val bmp = webHost.captureThumbnail(tabId) ?: return
        _thumbnails.value = _thumbnails.value + (tabId to bmp)
    }

    // ---------------------------------------------------------- navigation

    /**
     * Loads [input] (URL or search text) into [tabId] (or the selected tab).
     *
     * Site trust applies here: well-known or previously approved sites
     * load directly, blocked sites show a notice, and unrecognized
     * sites ask the user before anything is loaded.
     */
    fun navigateTo(tabId: String, input: String): Boolean {
        tabManager.tabById(tabId) ?: return false
        val url = resolveInputUrl(input) ?: return false
        return when (SiteTrust.evaluate(url, siteTrustStore.allowedHosts(), siteTrustStore.deniedHosts())) {
            TrustVerdict.ALLOW -> {
                loadNow(tabId, url)
                true
            }
            TrustVerdict.DENY -> {
                _siteBlockedNotice.value = UrlUtils.hostOf(url) ?: url
                true
            }
            TrustVerdict.ASK -> {
                val hostName = UrlUtils.hostOf(url) ?: url
                _trustAsk.value = TrustAsk(tabId, hostName, url) { choice ->
                    when (choice) {
                        TrustChoice.ALLOW_ONCE -> loadNow(tabId, url)
                        TrustChoice.ALLOW_ALWAYS -> {
                            siteTrustStore.allow(hostName)
                            loadNow(tabId, url)
                        }
                        TrustChoice.BLOCK -> siteTrustStore.deny(hostName)
                    }
                }
                true
            }
        }
    }

    /** Actually loads [url] into [tabId] (post site-trust approval). */
    private fun loadNow(tabId: String, url: String) {
        val tab = tabManager.tabById(tabId) ?: return
        tab.url = url
        tab.isSuspended = false
        if (webHostAttached) webHost.load(tab, url)
        tabManager.selectTab(tabId)
        publishTabState()
        saveSessionSoon()
    }

    fun navigateHome(tabId: String) {
        val tab = tabManager.tabById(tabId) ?: return
        tab.url = homeUrl()
        tab.title = ""
        tab.isSuspended = false
        publishTabState()
        saveSessionSoon()
    }

    fun openUrlInNewTab(url: String, isPrivate: Boolean = false) {
        val normalized = when (val i = UrlUtils.interpretInput(url, settings.value.httpsOnly)) {
            is UrlUtils.InputInterpretation.Url -> i.url
            else -> resolveInputUrl(url) ?: url
        }
        when (SiteTrust.evaluate(normalized, siteTrustStore.allowedHosts(), siteTrustStore.deniedHosts())) {
            TrustVerdict.ALLOW -> newTab(url = normalized, isPrivate = isPrivate)
            TrustVerdict.DENY -> {
                _siteBlockedNotice.value = UrlUtils.hostOf(normalized) ?: normalized
            }
            TrustVerdict.ASK -> {
                val hostName = UrlUtils.hostOf(normalized) ?: normalized
                _trustAsk.value = TrustAsk("", hostName, normalized) { choice ->
                    when (choice) {
                        TrustChoice.ALLOW_ONCE -> newTab(url = normalized, isPrivate = isPrivate)
                        TrustChoice.ALLOW_ALWAYS -> {
                            siteTrustStore.allow(hostName)
                            newTab(url = normalized, isPrivate = isPrivate)
                        }
                        TrustChoice.BLOCK -> siteTrustStore.deny(hostName)
                    }
                }
            }
        }
    }

    fun resolveInputUrl(input: String): String? {
        val s = settings.value
        return when (val i = UrlUtils.interpretInput(input, s.httpsOnly)) {
            is UrlUtils.InputInterpretation.Url -> i.url
            is UrlUtils.InputInterpretation.Search -> {
                if (s.searchHistoryEnabled) {
                    viewModelScope.launch { app.searchHistory.record(i.query, s.defaultSearchEngineId) }
                }
                defaultEngine().searchUrl(i.query)
            }
            is UrlUtils.InputInterpretation.Unsafe -> null
            UrlUtils.InputInterpretation.Empty -> null
        }
    }

    fun goBack() { tabManager.selectedTabId?.let { if (webHostAttached) webHost.goBack(it) } }
    fun goForward() { tabManager.selectedTabId?.let { if (webHostAttached) webHost.goForward(it) } }
    fun reload() { tabManager.selectedTabId?.let { if (webHostAttached) webHost.reload(it) } }
    fun stopLoading() { tabManager.selectedTabId?.let { if (webHostAttached) webHost.stopLoading(it) } }

    // ---------------------------------------------------------- omnibox

    suspend fun omniboxSuggestions(query: String, isPrivateTab: Boolean): List<OmniboxSuggestion> {
        val s = settings.value
        val q = query.trim()
        if (q.isEmpty()) return emptyList()
        val out = mutableListOf<OmniboxSuggestion>()

        val interpretedUrl = (UrlUtils.interpretInput(q, s.httpsOnly) as? UrlUtils.InputInterpretation.Url)?.url
        if (interpretedUrl != null) {
            out.add(OmniboxSuggestion(title = q, subtitle = interpretedUrl, url = interpretedUrl, kind = OmniboxSuggestion.Kind.HISTORY))
        }

        // History + bookmarks (never for private tabs unless enabled for suggestions)
        if (!isPrivateTab || s.suggestionsInPrivateTabs) {
            if (s.omniboxShowHistory) {
                runCatching { app.history.searchSuggestions(q, 6) }.getOrDefault(emptyList()).forEach { h ->
                    out.add(OmniboxSuggestion(h.title.ifBlank { h.url }, UrlUtils.displayHost(h.url), url = h.url, kind = OmniboxSuggestion.Kind.HISTORY))
                }
            }
            if (s.omniboxShowBookmarks) {
                runCatching { app.bookmarks.search(q) }.getOrDefault(emptyList()).take(4).forEach { b ->
                    out.add(OmniboxSuggestion(b.title, UrlUtils.displayHost(b.url), url = b.url, kind = OmniboxSuggestion.Kind.BOOKMARK))
                }
            }
            if (s.searchHistoryEnabled) {
                runCatching { app.searchHistory.search(q, 4) }.getOrDefault(emptyList()).forEach { h ->
                    out.add(OmniboxSuggestion(h.query, "Search history", searchQuery = h.query, kind = OmniboxSuggestion.Kind.SEARCH_HISTORY))
                }
            }
        }

        // Engine suggestions (network, best effort). Skipped when disabled,
        // always skipped in private tabs unless explicitly enabled.
        if (s.showSearchSuggestions && (!isPrivateTab || s.suggestionsInPrivateTabs)) {
            val engine = defaultEngine()
            val suggestionsUrl = engine.suggestionsUrl(q)
            if (suggestionsUrl != null) {
                val body = runCatching { fetchText(suggestionsUrl) }.getOrNull()
                if (body != null) {
                    SearchEngines.parseSuggestions(engine.id, body).take(6).forEach { sug ->
                        out.add(OmniboxSuggestion(sug, "Search with ${engine.name}", searchQuery = sug, kind = OmniboxSuggestion.Kind.ENGINE_SUGGESTION))
                    }
                }
            }
        }

        out.add(OmniboxSuggestion(q, "Search with ${defaultEngine().name}", searchQuery = q, kind = OmniboxSuggestion.Kind.SEARCH))
        // Dedupe by title+url while keeping order.
        return out.distinctBy { it.title.lowercase() + "|" + (it.url ?: it.searchQuery ?: "") }.take(12)
    }

    // ---------------------------------------------------------- reader

    suspend fun extractReader(tabId: String): ReaderExtractor.Extraction? {
        if (!webHostAttached) return null
        val tab = tabManager.tabById(tabId) ?: return null
        val html = withContext(Dispatchers.Main) { webHost.pageHtml(tabId) }
        if (html.isBlank()) return null
        return ReaderExtractor.extract(html, tab.url)
    }

    suspend fun saveCurrentPageForOffline(tabId: String): Boolean {
        val extraction = extractReader(tabId) ?: return false
        if (!extraction.isUsable) return false
        app.reading.save(
            org.kimia.browser.core.model.ReadingItem(
                url = extraction.url, title = extraction.title,
                extractedText = extraction.plainText, source = "reader"
            )
        )
        return true
    }

    // ------------------------------------------------------- translation

    suspend fun translateText(text: String, from: String, to: String, pageUrl: String = ""): Result<String> {
        val s = settings.value
        val provider = TranslationProviders.byId(s.translationProviderId, s.libreTranslateEndpoint)
        val source = if (s.autoDetectLanguage && from == "auto") LanguageDetector.detect(text) else from
        if (!TranslationProviders.canTranslate(text, source, to)) {
            return Result.failure(IllegalArgumentException("Source and target languages are the same"))
        }
        return withContext(Dispatchers.IO) {
            runCatching {
                val resultText = when (provider.id) {
                    "libretranslate" -> {
                        val endpoint = s.libreTranslateEndpoint.trim().trimEnd('/') + "/translate"
                        val body = httpPostForm(
                            endpoint,
                            "q=${SearchEngines.encodeQuery(text)}&source=$source&target=$to&format=text"
                        )
                        provider.parseResponse(body) ?: throw IOException("Empty translation response")
                    }
                    else -> {
                        val url = provider.buildGetUrl(text, source, to) ?: throw IOException("Provider has no GET URL")
                        val body = fetchText(url)
                        provider.parseResponse(body) ?: throw IOException("Empty translation response")
                    }
                }
                app.translations.insert(
                    TranslationRecord(
                        sourceText = text.take(4000), translatedText = resultText,
                        sourceLanguage = source, targetLanguage = to, pageUrl = pageUrl
                    )
                )
                resultText
            }
        }
    }

    // ----------------------------------------------------------- downloads

    fun enqueueDownload(
        url: String,
        suggestedFileName: String?,
        mimeType: String?,
        cookies: String? = null,
        userAgent: String? = null,
        referer: String? = null,
        destinationTreeUri: String? = null
    ) {
        val s = settings.value
        viewModelScope.launch {
            val result = downloadEngine.enqueue(
                url = url,
                suggestedFileName = suggestedFileName,
                mimeType = mimeType,
                cookies = cookies,
                userAgent = userAgent,
                referer = referer,
                doNotTrack = s.doNotTrack,
                destinationTreeUri = destinationTreeUri ?: s.downloadDirectoryUri
            )
            if (result.isFailure) {
                _messages.emit("Insufficient storage")
            }
        }
    }

    fun downloadFromLink(tab: BrowserTab, url: String) {
        val cookies = if (webHostAttached && !tab.isPrivate) webHost.cookiesFor(url) else null
        val ua = if (webHostAttached) webHost.webView(tab.id)?.settings?.userAgentString else null
        enqueueDownload(url, null, null, cookies, ua, tab.url)
    }

    // ------------------------------------------------------------- blocker

    private fun syncBlockerFromSettings(s: BrowserSettings) {
        blockerEngine.adsEnabled = s.blockAds
        blockerEngine.trackersEnabled = s.blockTrackers && s.trackingProtection
        blockerEngine.customRulesEnabled = s.blockCustomRules
        blockerEngine.setGlobalAllowlist(
            s.blockerGlobalAllowlist.split(',').map { it.trim() }.filter { it.isNotEmpty() }
        )
        if (webHostAttached) webHost.blockerEngine = blockerEngine
    }

    private suspend fun loadBlockerRules() {
        val rules = runCatching { app.blocker.enabledRules() }.getOrDefault(emptyList())
        for (rule in rules) {
            when (rule.ruleType) {
                BlockRuleType.DOMAIN -> if (rule.allowlist) {
                    blockerEngine.setGlobalAllowlist(listOf(rule.pattern))
                } else blockerEngine.addCustomRule(rule.pattern)
                BlockRuleType.URL_TOKEN -> blockerEngine.addCustomTokenRule(rule.pattern)
            }
        }
        // Re-apply user allowlist from settings on top.
        syncBlockerFromSettings(settings.value)
    }

    private suspend fun loadBlockerStats() {
        val stored = runCatching { app.blocker.loadStats() }.getOrNull() ?: return
        blockerEngine.importPerHostCounts(stored.perHostCounts, stored.totalBlocked, stored.blockedToday)
        _blockerStats.value = stored
    }

    private var lastStatsSave = 0L
    fun onRequestBlocked(pageHost: String, blockedHost: String, url: String, reason: String) {
        val stats = BlockerStats(
            totalBlocked = blockerEngine.totalBlocked,
            blockedToday = blockerEngine.blockedToday,
            todayDate = todayKey(),
            lastBlockedAt = System.currentTimeMillis(),
            perHostCounts = blockerEngine.exportPerHostCounts()
        )
        _blockerStats.value = stats
        viewModelScope.launch {
            runCatching {
                app.blocker.saveStats(stats)
                app.blocker.recordBlocked(
                    BlockedRequestRecord(
                        pageHost = pageHost, blockedHost = blockedHost,
                        blockedUrl = url.take(500), reason = reason
                    )
                )
            }
        }
        lastStatsSave = System.currentTimeMillis()
    }

    fun setBlockerSiteAllowlisted(host: String, allowlisted: Boolean) {
        blockerEngine.setSiteAllowlisted(host, allowlisted)
        viewModelScope.launch {
            // Persist as a DOMAIN allowlist rule namespaced per host.
            val listName = "site:$host"
            runCatching { app.blocker.deleteList(listName) }
            if (allowlisted) {
                app.blocker.insert(
                    BlockRule(listName = listName, ruleType = BlockRuleType.DOMAIN, pattern = host, allowlist = true)
                )
            }
            loadBlockerRules()
        }
    }

    fun isBlockerSiteAllowlisted(host: String): Boolean = blockerEngine.isSiteAllowlisted(host)

    /** Downloads and installs the configured filter lists. Returns rules added. */
    suspend fun updateFilterLists(): Result<Int> = withContext(Dispatchers.IO) {
        runCatching {
            val urls = settings.value.filterListUrls.split(',').map { it.trim() }.filter { it.isNotEmpty() }
            var total = 0
            for (url in urls) {
                val body = fetchText(url)
                val listName = UrlUtils.hostOf(url) ?: url.take(40)
                val before = blockerEngine.ruleCounts().third
                val added = blockerEngine.loadFilterList(listName, body)
                total += added
                // Persist a bounded representation for the next launch.
                val parsedDomains = mutableListOf<BlockRule>()
                body.lineSequence().take(25000).forEach { raw ->
                    val line = raw.trim()
                    when {
                        line.startsWith("||") -> {
                            val domain = line.substring(2).substringBefore('^').substringBefore('/').substringBefore('$')
                            if (domain.isNotBlank() && !domain.contains('*')) {
                                parsedDomains.add(BlockRule(listName = listName, ruleType = BlockRuleType.DOMAIN, pattern = domain.lowercase()))
                            }
                        }
                        line.matches(Regex("""^[\w.-]+\.[a-z]{2,}$""")) ->
                            parsedDomains.add(BlockRule(listName = listName, ruleType = BlockRuleType.DOMAIN, pattern = line.lowercase()))
                    }
                }
                app.blocker.deleteList(listName)
                if (parsedDomains.isNotEmpty()) app.blocker.insertAll(parsedDomains.distinctBy { it.pattern })
                if (added == 0) { /* list had no usable rules */ }
                before.hashCode() // silence unused warnings in spirit
            }
            total
        }
    }

    fun resetBlockerStats() {
        blockerEngine.resetStats()
        viewModelScope.launch {
            app.blocker.saveStats(BlockerStats(todayDate = todayKey()))
            app.blocker.clearRequests()
            _blockerStats.value = BlockerStats(todayDate = todayKey())
        }
    }

    // --------------------------------------------------------------- backup

    suspend fun exportBackupJson(includeHistory: Boolean, includeBookmarks: Boolean): String {
        val s = settings.value
        return BackupManager.export(
            BackupManager.ExportData(
                settings = s,
                bookmarks = if (includeBookmarks) app.bookmarks.allList() else null,
                history = if (includeHistory) runCatching { app.history.allList() }.getOrDefault(emptyList()) else null,
                customEngines = app.customEngines.allList(),
                tabGroups = runCatching { app.tabs.allGroups() }.getOrDefault(emptyList())
            ),
            appVersion = "1.0.0"
        )
    }

    /** Applies a validated backup. Returns a human-readable summary or error. */
    suspend fun importBackupJson(json: String): Result<String> = withContext(Dispatchers.IO) {
        val (data, error) = BackupManager.import(json)
        if (data == null) return@withContext Result.failure(IllegalArgumentException(error ?: "Invalid backup"))
        runCatching {
            data.settings?.let { app.settingsStore.save(it) }
            if (data.bookmarks.isNotEmpty()) {
                // Merge: append everything under root/folders with fresh ids.
                val idMap = HashMap<Long, Long>().apply { put(Bookmark.ROOT_ID, Bookmark.ROOT_ID) }
                // Folder ids were exported, so nesting can be remapped exactly.
                data.bookmarks.filter { it.isFolder }.sortedBy { it.id }.forEach { bm ->
                    val fresh = Bookmark(title = bm.title, parentId = idMap[bm.parentId] ?: Bookmark.ROOT_ID, isFolder = true)
                    val newId = app.bookmarksAddFolderInternal(fresh)
                    if (bm.id != 0L) idMap[bm.id] = newId
                }
                data.bookmarks.filter { !it.isFolder }.forEach { bm ->
                    app.bookmarksAddInternal(bm.copy(id = 0, parentId = idMap[bm.parentId] ?: Bookmark.ROOT_ID))
                }
            }
            if (data.history.isNotEmpty()) {
                val existing = app.history.allList().map { it.url }.toSet()
                val fresh = data.history.filter { it.url !in existing }
                if (fresh.isNotEmpty()) app.historyInsertAll(fresh)
            }
            data.customEngines.forEach { engine -> runCatching { app.customEngines.insert(engine) } }
            data.tabGroups.forEach { group ->
                runCatching {
                    if (group.id == 0L) app.tabs.insertGroup(TabGroup(name = group.name, colorIndex = group.colorIndex, pinned = group.pinned))
                }
            }
            syncGroupsFromDb()
            "Restored: " + BackupManager.describe(data)
        }
    }

    // --------------------------------------------------------- web callbacks

    val webCallbacks = object : WebHost.Callbacks {
        override fun onPageStarted(tabId: String, url: String) {
            _sslBlocked.value = null
            _progress.value = _progress.value + (tabId to 0)
            tabManager.tabById(tabId)?.let { tab ->
                if (!tab.isPrivate) {
                    tab.url = url
                }
            }
        }

        override fun onPageFinished(tabId: String, url: String, title: String?) {
            _progress.value = _progress.value + (tabId to 100)
            val tab = tabManager.tabById(tabId)
            if (tab != null) {
                if (!tab.isPrivate) tab.url = url
                if (!title.isNullOrBlank()) tab.title = title
                if (!tab.isPrivate && settings.value.omniboxShowHistory) {
                    viewModelScope.launch {
                        app.history.recordVisit(url, title ?: "")
                        if (!title.isNullOrBlank()) app.history.updateTitle(url, title)
                    }
                }
                _secure.value = _secure.value + (tabId to UrlUtils.isHttps(url))
                refreshNavigationState(tabId)
                webHost.refreshNativeRender(tabId)
                if (settings.value.showTabPreviews) captureThumbnail(tabId)
                publishTabState()
                saveSessionSoon()
            }
        }

        override fun onProgressChanged(tabId: String, progress: Int) {
            _progress.value = _progress.value + (tabId to progress)
            if (progress == 100) refreshNavigationState(tabId)
        }

        override fun onDownloadRequested(tabId: String, url: String, userAgent: String?, contentDisposition: String?, mimeType: String?) {
            val tab = tabManager.tabById(tabId)
            val fileName = parseContentDispositionFileName(contentDisposition)
                ?: android.webkit.URLUtil.guessFileName(url, contentDisposition, mimeType)
            val cookies = if (webHostAttached && tab?.isPrivate != true) webHost.cookiesFor(url) else null
            if (settings.value.askDownloadLocation) {
                _pendingDownload.value = PendingDownload(url, fileName, mimeType, cookies, userAgent, url)
            } else {
                enqueueDownload(
                    url = url,
                    suggestedFileName = fileName,
                    mimeType = mimeType,
                    cookies = cookies,
                    userAgent = userAgent,
                    referer = url
                )
                viewModelScope.launch { _messages.emit("Download started") }
            }
        }

        override fun onOpenInNewTab(tabId: String, url: String) {
            val source = tabManager.tabById(tabId)
            newTab(url = url, isPrivate = source?.isPrivate == true)
        }

        override fun onExternalScheme(url: String): Boolean {
            return handleExternalScheme(url)
        }

        override fun onSslError(tabId: String, url: String, primaryError: String) {
            _sslBlocked.value = SslBlockage(tabId, url, primaryError)
            _progress.value = _progress.value + (tabId to 0)
        }

        override fun onLongPress(tabId: String, kind: String, extra: String?) {
            // Routed to the UI via a one-shot event; UI reads current tab state.
            _longPress.value = LongPressEvent(tabId, kind, extra, System.currentTimeMillis())
        }

        override fun onFullscreenViewChanged(customView: View?) {
            _fullscreenView.value = customView
        }

        override fun onWebPermissionAsk(tab: BrowserTab, host: String, resourceLabel: String, onResult: (Boolean) -> Unit) {
            _permissionAsk.value = PermissionAsk(tab.id, host, resourceLabel, onResult)
        }

        override fun onSiteTrustAsk(tabId: String, host: String, url: String, onResult: (TrustChoice) -> Unit) {
            _trustAsk.value = TrustAsk(tabId, host, url, onResult)
        }

        override fun onOpenApprovedInNewTab(tabId: String, url: String) {
            val source = tabManager.tabById(tabId)
            newTab(url = url, isPrivate = source?.isPrivate == true)
        }
    }

    data class LongPressEvent(val tabId: String, val kind: String, val extra: String?, val at: Long)

    private val _longPress = MutableStateFlow<LongPressEvent?>(null)
    val longPress: StateFlow<LongPressEvent?> = _longPress.asStateFlow()
    fun consumeLongPress() { _longPress.value = null }

    fun answerPermissionAsk(granted: Boolean) {
        val ask = _permissionAsk.value ?: return
        _permissionAsk.value = null
        ask.callback(granted)
    }

    fun answerTrustAsk(choice: TrustChoice) {
        val ask = _trustAsk.value ?: return
        _trustAsk.value = null
        ask.callback(choice)
    }

    fun dismissSiteBlockedNotice() { _siteBlockedNotice.value = null }

    fun handleExternalScheme(url: String): Boolean {
        val s = settings.value
        if (s.externalAppLinks == BrowserSettings.EXTERNAL_BLOCK) return false
        if (s.externalAppLinks == BrowserSettings.EXTERNAL_ASK && s.askBeforeExternalApp) {
            _externalAsk.value = url
            return true // consumed; confirmation dialog decides
        }
        return startExternalIntent(url)
    }

    private fun startExternalIntent(url: String): Boolean {
        val context = getApplication<Application>()
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        return try {
            if (intent.resolveActivity(context.packageManager) == null) {
                viewModelScope.launch { _messages.emit("No app can open this link") }
                false
            } else {
                context.startActivity(intent)
                true
            }
        } catch (e: Exception) {
            viewModelScope.launch { _messages.emit("No app can open this link") }
            false
        }
    }

    /** Handles VIEW / SEND / WEB_SEARCH intents delivered to MainActivity. */
    fun handleIncomingIntent(intent: Intent?) {
        if (intent == null) return
        if (!sessionRestoreDone) {
            pendingIntents.add(intent)
            return
        }
        handleIncomingIntentNow(intent)
    }

    private fun handleIncomingIntentNow(intent: Intent) {
        when (intent.action) {
            Intent.ACTION_VIEW -> {
                val data = intent.dataString ?: return
                openUrlInNewTab(data)
            }
            Intent.ACTION_SEND -> {
                if (intent.type == "text/plain") {
                    val text = intent.getStringExtra(Intent.EXTRA_TEXT)?.trim().orEmpty()
                    if (text.isNotEmpty()) openUrlInNewTab(text)
                }
            }
            Intent.ACTION_WEB_SEARCH -> {
                val query = intent.getStringExtra(android.app.SearchManager.QUERY)?.trim().orEmpty()
                if (query.isNotEmpty()) {
                    val url = defaultEngine().searchUrl(query)
                    if (url != null) newTab(url = url)
                }
            }
        }
        publishTabState()
        saveSessionSoon()
    }

    // ------------------------------------------------------------- helpers

    private fun refreshNavigationState(tabId: String) {
        if (!webHostAttached) return
        val pair = webHost.canGoBack(tabId) to webHost.canGoForward(tabId)
        _navigation.value = _navigation.value + (tabId to pair)
    }

    private fun publishTabState() {
        _tabState.value = TabSnapshot(
            tabs = tabManager.tabs,
            groups = tabManager.groups,
            selectedTabId = tabManager.selectedTabId,
            closedCount = tabManager.closedTabs.size
        )
    }

    private var saveJob: kotlinx.coroutines.Job? = null
    fun saveSessionSoon() {
        saveJob?.cancel()
        saveJob = viewModelScope.launch {
            kotlinx.coroutines.delay(600)
            saveSessionNow()
        }
    }

    fun saveSessionNow() {
        val json = tabManager.serializeSession(includePrivate = false)
        viewModelScope.launch { runCatching { app.tabs.saveSession(json) } }
    }

    private suspend fun syncGroupsFromDb() {
        val dbGroups = runCatching { app.tabs.allGroups() }.getOrDefault(emptyList())
        tabManager.restoreGroups(dbGroups)
        publishTabState()
    }

    private fun todayKey(): String {
        val cal = java.util.Calendar.getInstance()
        return "%04d-%02d-%02d".format(cal.get(java.util.Calendar.YEAR), cal.get(java.util.Calendar.MONTH) + 1, cal.get(java.util.Calendar.DAY_OF_MONTH))
    }

    private fun parseContentDispositionFileName(disposition: String?): String? {
        if (disposition.isNullOrBlank()) return null
        val match = Regex("""filename\*?=(?:UTF-8'')?"?([^";]+)"?""", RegexOption.IGNORE_CASE).find(disposition)
        return match?.groupValues?.get(1)?.trim()?.trim('"')?.takeIf { it.isNotBlank() }
    }

    private suspend fun fetchText(url: String): String = withContext(Dispatchers.IO) {
        val connection = (URL(url).openConnection() as HttpURLConnection).apply {
            instanceFollowRedirects = true
            connectTimeout = 8000
            readTimeout = 8000
            setRequestProperty("User-Agent", "KIMIA-Browser/1.0 (Android)")
            setRequestProperty("Accept", "application/json, text/plain, */*")
        }
        try {
            val code = connection.responseCode
            if (code !in 200..299) throw IOException("HTTP $code for $url")
            connection.inputStream.bufferedReader(Charsets.UTF_8).use { it.readText() }
        } finally {
            connection.disconnect()
        }
    }

    private suspend fun httpPostForm(url: String, formBody: String): String = withContext(Dispatchers.IO) {
        val connection = (URL(url).openConnection() as HttpURLConnection).apply {
            requestMethod = "POST"
            instanceFollowRedirects = true
            connectTimeout = 15000
            readTimeout = 15000
            doOutput = true
            setRequestProperty("Content-Type", "application/x-www-form-urlencoded")
            setRequestProperty("User-Agent", "KIMIA-Browser/1.0 (Android)")
        }
        try {
            connection.outputStream.use { it.write(formBody.toByteArray(Charsets.UTF_8)) }
            val code = connection.responseCode
            if (code !in 200..299) throw IOException("HTTP $code")
            connection.inputStream.bufferedReader(Charsets.UTF_8).use { it.readText() }
        } finally {
            connection.disconnect()
        }
    }

    // --------------------------------------------------- repo convenience

    private suspend fun KimiaApplication.bookmarksAddFolderInternal(bm: Bookmark): Long {
        val copy = bm.copy(id = 0)
        val id = database.bookmarkDao().insert(copy)
        return id
    }

    private suspend fun KimiaApplication.bookmarksAddInternal(bm: Bookmark) {
        database.bookmarkDao().insert(bm.copy(id = 0))
    }

    private suspend fun KimiaApplication.historyInsertAll(entries: List<HistoryEntry>) {
        database.historyDao().insertAll(entries.map { it.copy(id = 0) })
    }

    // ------------------------------------------------------------ misc API

    fun shareCurrentPage() {
        val tab = tabManager.selectedTab ?: return
        AppIntents.sharePage(getApplication(), tab.displayTitle, tab.url)
    }

    fun copyCurrentUrl() {
        val tab = tabManager.selectedTab ?: return
        AppIntents.copyToClipboard(getApplication(), "URL", tab.url)
    }

    fun openExternalForCurrent() {
        val tab = tabManager.selectedTab ?: return
        handleExternalScheme(tab.url)
    }

    fun searchSelectedText(text: String) {
        val url = QrUtils.searchForText(text, defaultEngine().searchTemplate) ?: return
        newTab(url = url)
    }

    fun openSearch(text: String) {
        val url = defaultEngine().searchUrl(text) ?: return
        newTab(url = url)
    }

    fun imageSearchForUrl(url: String) {
        val engine = defaultEngine()
        val target = engine.imageSearchUrl(url) ?: engine.searchUrl(url) ?: return
        newTab(url = target)
    }

    override fun onCleared() {
        saveSessionNow()
        super.onCleared()
    }

    companion object {
        @Suppress("unused")
        private fun jsonOf(text: String): JsonObject? =
            runCatching { Json.parse(text) as? JsonObject }.getOrNull()
    }
}
