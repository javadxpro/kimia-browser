package org.kimia.browser.data.db

import android.content.Context
import androidx.room.Database
import androidx.room.Room
import androidx.room.RoomDatabase
import org.kimia.browser.core.model.BlockRule
import org.kimia.browser.core.model.BlockedRequestRecord
import org.kimia.browser.core.model.BlockerStats
import org.kimia.browser.core.model.Bookmark
import org.kimia.browser.core.model.ClosedTab
import org.kimia.browser.core.model.CustomSearchEngineRecord
import org.kimia.browser.core.model.DownloadRecord
import org.kimia.browser.core.model.HistoryEntry
import org.kimia.browser.core.model.ReadingItem
import org.kimia.browser.core.model.SearchHistoryEntry
import org.kimia.browser.core.model.SiteSettings
import org.kimia.browser.core.model.TabGroup
import org.kimia.browser.core.model.TabSession
import org.kimia.browser.core.model.TranslationRecord

@Database(
    entities = [
        Bookmark::class,
        HistoryEntry::class,
        DownloadRecord::class,
        TabGroup::class,
        TabSession::class,
        ClosedTab::class,
        SearchHistoryEntry::class,
        CustomSearchEngineRecord::class,
        SiteSettings::class,
        ReadingItem::class,
        TranslationRecord::class,
        BlockRule::class,
        BlockerStats::class,
        BlockedRequestRecord::class
    ],
    version = 1,
    exportSchema = false
)
abstract class KimiaDatabase : RoomDatabase() {
    abstract fun bookmarkDao(): BookmarkDao
    abstract fun historyDao(): HistoryDao
    abstract fun downloadDao(): DownloadDao
    abstract fun tabGroupDao(): TabGroupDao
    abstract fun tabSessionDao(): TabSessionDao
    abstract fun closedTabDao(): ClosedTabDao
    abstract fun searchHistoryDao(): SearchHistoryDao
    abstract fun customSearchEngineDao(): CustomSearchEngineDao
    abstract fun siteSettingsDao(): SiteSettingsDao
    abstract fun readingDao(): ReadingDao
    abstract fun translationDao(): TranslationDao
    abstract fun blockRuleDao(): BlockRuleDao
    abstract fun blockerStatsDao(): BlockerStatsDao

    companion object {
        @Volatile private var instance: KimiaDatabase? = null

        fun get(context: Context): KimiaDatabase =
            instance ?: synchronized(this) {
                instance ?: Room.databaseBuilder(
                    context.applicationContext,
                    KimiaDatabase::class.java,
                    "kimia.db"
                )
                    .fallbackToDestructiveMigration()
                    .build()
                    .also { instance = it }
            }
    }
}
