package org.kimia.browser

import android.app.Application
import android.os.Build
import android.webkit.WebView
import org.kimia.browser.core.settings.BrowserSettings
import org.kimia.browser.data.db.KimiaDatabase
import org.kimia.browser.data.prefs.SettingsStore
import org.kimia.browser.data.repo.BlockerRepository
import org.kimia.browser.data.repo.BookmarkRepository
import org.kimia.browser.data.repo.CustomSearchEngineRepository
import org.kimia.browser.data.repo.DownloadRepository
import org.kimia.browser.data.repo.HistoryRepository
import org.kimia.browser.data.repo.ReadingRepository
import org.kimia.browser.data.repo.SearchHistoryRepository
import org.kimia.browser.data.repo.SiteSettingsRepository
import org.kimia.browser.data.repo.TabRepository
import org.kimia.browser.data.repo.TranslationRepository
import org.kimia.browser.download.DownloadEngine
import org.kimia.browser.root.RootConfigStore
import org.kimia.browser.root.RootEngine
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/**
 * Application object: owns the database, settings store, repositories and the
 * download engine so any layer can reach them without a DI framework.
 */
class KimiaApplication : Application() {

    lateinit var database: KimiaDatabase
        private set
    lateinit var settingsStore: SettingsStore
        private set

    val bookmarks: BookmarkRepository by lazy { BookmarkRepository(database) }
    val history: HistoryRepository by lazy { HistoryRepository(database) }
    val downloads: DownloadRepository by lazy { DownloadRepository(database) }
    val tabs: TabRepository by lazy { TabRepository(database) }
    val searchHistory: SearchHistoryRepository by lazy { SearchHistoryRepository(database) }
    val customEngines: CustomSearchEngineRepository by lazy { CustomSearchEngineRepository(database) }
    val siteSettings: SiteSettingsRepository by lazy { SiteSettingsRepository(database) }
    val reading: ReadingRepository by lazy { ReadingRepository(database) }
    val translations: TranslationRepository by lazy { TranslationRepository(database) }
    val blocker: BlockerRepository by lazy { BlockerRepository(database) }
    val downloadEngine: DownloadEngine by lazy { DownloadEngine(this, downloads) }

    /** Advanced Root Extension (optional; inert unless enabled by the user). */
    val rootConfigStore: RootConfigStore by lazy { RootConfigStore(this) }
    val rootEngine: RootEngine by lazy { RootEngine(this) }

    val appScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /** Latest known settings (kept fresh by the ViewModel); used by non-UI layers. */
    @Volatile
    var currentSettings: BrowserSettings = BrowserSettings.DEFAULT
        private set

    override fun onCreate() {
        super.onCreate()
        database = KimiaDatabase.get(this)
        settingsStore = SettingsStore(this)

        // Warm the WebView renderer process early when the platform supports it.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            runCatching { WebView.startSafeBrowsing(this) { /* completion callback */ } }
        }

        appScope.launch {
            runCatching {
                currentSettings = settingsStore.settingsFlow.first()
                settingsStore.settingsFlow.collect { currentSettings = it }
            }
            // Resume interrupted downloads after a process death.
            runCatching { downloadEngine.restorePendingDownloads() }
        }
    }

    companion object {
        fun from(context: android.content.Context): KimiaApplication =
            context.applicationContext as KimiaApplication
    }
}
