package org.kimia.browser.data.db

import androidx.room.Dao
import androidx.room.Delete
import androidx.room.Insert
import androidx.room.OnConflictStrategy
import androidx.room.Query
import androidx.room.Update
import kotlinx.coroutines.flow.Flow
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

@Dao
interface BookmarkDao {
    @Query("SELECT * FROM bookmarks ORDER BY isFolder DESC, title ASC")
    fun observeAll(): Flow<List<Bookmark>>

    @Query("SELECT * FROM bookmarks ORDER BY isFolder DESC, title ASC")
    suspend fun all(): List<Bookmark>

    @Query("SELECT * FROM bookmarks WHERE id = :id")
    suspend fun byId(id: Long): Bookmark?

    @Query("SELECT * FROM bookmarks WHERE url = :url AND isFolder = 0 LIMIT 1")
    suspend fun byUrl(url: String): Bookmark?

    @Query("SELECT * FROM bookmarks WHERE parentId = :parentId ORDER BY isFolder DESC, position ASC, title ASC")
    fun observeChildren(parentId: Long): Flow<List<Bookmark>>

    @Query("SELECT * FROM bookmarks WHERE title LIKE '%' || :q || '%' OR url LIKE '%' || :q || '%' ORDER BY title ASC")
    suspend fun search(q: String): List<Bookmark>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insert(bookmark: Bookmark): Long

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insertAll(bookmarks: List<Bookmark>)

    @Update
    suspend fun update(bookmark: Bookmark)

    @Delete
    suspend fun delete(bookmark: Bookmark)

    @Query("DELETE FROM bookmarks WHERE id = :id")
    suspend fun deleteById(id: Long)

    @Query("SELECT COUNT(*) FROM bookmarks")
    suspend fun count(): Int
}

@Dao
interface HistoryDao {
    @Query("SELECT * FROM history ORDER BY visitTime DESC")
    fun observeAll(): Flow<List<HistoryEntry>>

    @Query("SELECT * FROM history ORDER BY visitTime DESC LIMIT :limit")
    suspend fun recent(limit: Int): List<HistoryEntry>

    @Query("SELECT * FROM history ORDER BY visitCount DESC, visitTime DESC LIMIT :limit")
    suspend fun frequent(limit: Int): List<HistoryEntry>

    @Query("SELECT * FROM history WHERE url = :url LIMIT 1")
    suspend fun byUrl(url: String): HistoryEntry?

    @Query("SELECT * FROM history WHERE url LIKE '%' || :q || '%' OR title LIKE '%' || :q || '%' ORDER BY visitTime DESC")
    suspend fun search(q: String): List<HistoryEntry>

    @Query("SELECT * FROM history WHERE url LIKE '%' || :q || '%' OR title LIKE '%' || :q || '%' ORDER BY visitCount DESC, visitTime DESC LIMIT :limit")
    suspend fun searchSuggestions(q: String, limit: Int): List<HistoryEntry>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insert(entry: HistoryEntry): Long

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insertAll(entries: List<HistoryEntry>)

    @Update
    suspend fun update(entry: HistoryEntry)

    @Query("DELETE FROM history WHERE id = :id")
    suspend fun deleteById(id: Long)

    @Query("DELETE FROM history WHERE id IN (:ids)")
    suspend fun deleteByIds(ids: List<Long>)

    @Query("DELETE FROM history WHERE visitTime < :cutoff")
    suspend fun deleteOlderThan(cutoff: Long)

    @Query("DELETE FROM history")
    suspend fun clearAll()

    @Query("SELECT COUNT(*) FROM history")
    suspend fun count(): Int

    @Query("SELECT COALESCE(SUM(visitCount),0) FROM history")
    suspend fun totalVisits(): Long
}

@Dao
interface DownloadDao {
    @Query("SELECT * FROM downloads ORDER BY createdAt DESC")
    fun observeAll(): Flow<List<DownloadRecord>>

    @Query("SELECT * FROM downloads WHERE id = :id")
    suspend fun byId(id: String): DownloadRecord?

    @Query("SELECT * FROM downloads WHERE status IN ('QUEUED','RUNNING','PAUSED') ORDER BY createdAt ASC")
    suspend fun activeDownloads(): List<DownloadRecord>

    @Query("SELECT fileName FROM downloads")
    suspend fun allFileNames(): List<String>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insert(record: DownloadRecord)

    @Update
    suspend fun update(record: DownloadRecord)

    @Query("DELETE FROM downloads WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM downloads")
    suspend fun clearAll()

    @Query("SELECT COUNT(*) FROM downloads")
    suspend fun count(): Int
}

@Dao
interface TabGroupDao {
    @Query("SELECT * FROM tab_groups ORDER BY createdAt ASC")
    fun observeAll(): Flow<List<TabGroup>>

    @Query("SELECT * FROM tab_groups")
    suspend fun all(): List<TabGroup>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insert(group: TabGroup): Long

    @Update
    suspend fun update(group: TabGroup)

    @Query("DELETE FROM tab_groups WHERE id = :id")
    suspend fun deleteById(id: Long)

    @Query("DELETE FROM tab_groups")
    suspend fun clearAll()
}

@Dao
interface TabSessionDao {
    @Query("SELECT * FROM tab_session WHERE id = 1")
    suspend fun get(): TabSession?

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun save(session: TabSession)

    @Query("DELETE FROM tab_session")
    suspend fun clear()
}

@Dao
interface ClosedTabDao {
    @Query("SELECT * FROM closed_tabs ORDER BY closedAt DESC")
    fun observeAll(): Flow<List<ClosedTab>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insert(tab: ClosedTab): Long

    @Query("DELETE FROM closed_tabs WHERE id = :id")
    suspend fun deleteById(id: Long)

    @Query("DELETE FROM closed_tabs")
    suspend fun clearAll()

    @Query("SELECT COUNT(*) FROM closed_tabs")
    suspend fun count(): Int
}

@Dao
interface SearchHistoryDao {
    @Query("SELECT * FROM search_history ORDER BY searchedAt DESC LIMIT :limit")
    fun observeRecent(limit: Int): Flow<List<SearchHistoryEntry>>

    @Query("SELECT * FROM search_history WHERE query LIKE '%' || :q || '%' ORDER BY searchedAt DESC LIMIT :limit")
    suspend fun search(q: String, limit: Int): List<SearchHistoryEntry>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insert(entry: SearchHistoryEntry): Long

    @Query("DELETE FROM search_history WHERE query = :query")
    suspend fun deleteByQuery(query: String)

    @Query("DELETE FROM search_history")
    suspend fun clearAll()
}

@Dao
interface CustomSearchEngineDao {
    @Query("SELECT * FROM custom_search_engines ORDER BY name ASC")
    fun observeAll(): Flow<List<CustomSearchEngineRecord>>

    @Query("SELECT * FROM custom_search_engines")
    suspend fun all(): List<CustomSearchEngineRecord>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insert(engine: CustomSearchEngineRecord)

    @Query("DELETE FROM custom_search_engines WHERE id = :id")
    suspend fun deleteById(id: String)

    @Query("DELETE FROM custom_search_engines")
    suspend fun clearAll()
}

@Dao
interface SiteSettingsDao {
    @Query("SELECT * FROM site_settings ORDER BY host ASC")
    fun observeAll(): Flow<List<SiteSettings>>

    @Query("SELECT * FROM site_settings WHERE host = :host LIMIT 1")
    suspend fun byHost(host: String): SiteSettings?

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insert(settings: SiteSettings): Long

    @Update
    suspend fun update(settings: SiteSettings)

    @Query("DELETE FROM site_settings WHERE id = :id")
    suspend fun deleteById(id: Long)

    @Query("DELETE FROM site_settings")
    suspend fun clearAll()
}

@Dao
interface ReadingDao {
    @Query("SELECT * FROM reading_list ORDER BY savedAt DESC")
    fun observeAll(): Flow<List<ReadingItem>>

    @Query("SELECT * FROM reading_list WHERE url = :url LIMIT 1")
    suspend fun byUrl(url: String): ReadingItem?

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insert(item: ReadingItem): Long

    @Query("DELETE FROM reading_list WHERE id = :id")
    suspend fun deleteById(id: Long)

    @Query("DELETE FROM reading_list")
    suspend fun clearAll()
}

@Dao
interface TranslationDao {
    @Query("SELECT * FROM translations ORDER BY createdAt DESC LIMIT :limit")
    fun observeRecent(limit: Int): Flow<List<TranslationRecord>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insert(record: TranslationRecord): Long

    @Query("DELETE FROM translations WHERE id = :id")
    suspend fun deleteById(id: Long)

    @Query("DELETE FROM translations")
    suspend fun clearAll()
}

@Dao
interface BlockRuleDao {
    @Query("SELECT * FROM block_rules ORDER BY listName ASC, pattern ASC")
    fun observeAll(): Flow<List<BlockRule>>

    @Query("SELECT * FROM block_rules WHERE enabled = 1")
    suspend fun enabledRules(): List<BlockRule>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insert(rule: BlockRule): Long

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insertAll(rules: List<BlockRule>)

    @Update
    suspend fun update(rule: BlockRule)

    @Query("DELETE FROM block_rules WHERE id = :id")
    suspend fun deleteById(id: Long)

    @Query("DELETE FROM block_rules WHERE listName = :listName")
    suspend fun deleteList(listName: String)

    @Query("DELETE FROM block_rules")
    suspend fun clearAll()
}

@Dao
interface BlockerStatsDao {
    @Query("SELECT * FROM blocker_stats WHERE id = 1")
    suspend fun get(): BlockerStats?

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun save(stats: BlockerStats)

    @Query("SELECT * FROM blocked_requests ORDER BY blockedAt DESC LIMIT :limit")
    fun observeRecent(limit: Int): Flow<List<BlockedRequestRecord>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insertRequest(record: BlockedRequestRecord): Long

    @Query("DELETE FROM blocked_requests WHERE blockedAt < :cutoff")
    suspend fun pruneOlderThan(cutoff: Long)

    @Query("DELETE FROM blocked_requests")
    suspend fun clearRequests()
}
