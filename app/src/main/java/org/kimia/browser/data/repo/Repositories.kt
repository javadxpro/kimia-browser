package org.kimia.browser.data.repo

import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import org.kimia.browser.core.bookmarks.BookmarkTree
import org.kimia.browser.core.model.Bookmark
import org.kimia.browser.core.model.BlockRule
import org.kimia.browser.core.model.BlockedRequestRecord
import org.kimia.browser.core.model.BlockerStats
import org.kimia.browser.core.model.ClosedTab
import org.kimia.browser.core.model.CustomSearchEngineRecord
import org.kimia.browser.core.model.DownloadRecord
import org.kimia.browser.core.model.HistoryEntry
import org.kimia.browser.core.model.ReadingItem
import org.kimia.browser.core.model.SearchHistoryEntry
import org.kimia.browser.core.model.SiteSettings
import org.kimia.browser.core.model.TabGroup
import org.kimia.browser.core.model.TranslationRecord
import org.kimia.browser.data.db.KimiaDatabase
import org.kimia.browser.core.url.UrlUtils

/** Repository layer: the single entry point the UI/ViewModel talks to. */

class BookmarkRepository(private val db: KimiaDatabase) {
    val all: Flow<List<Bookmark>> = db.bookmarkDao().observeAll()
    suspend fun allList(): List<Bookmark> = db.bookmarkDao().all()
    fun children(parentId: Long): Flow<List<Bookmark>> = db.bookmarkDao().observeChildren(parentId)
    suspend fun byId(id: Long): Bookmark? = db.bookmarkDao().byId(id)
    suspend fun byUrl(url: String): Bookmark? = db.bookmarkDao().byUrl(url)
    suspend fun search(q: String): List<Bookmark> = db.bookmarkDao().search(q)
    suspend fun count(): Int = db.bookmarkDao().count()

    suspend fun isBookmarked(url: String): Boolean = findForUrl(url) != null

    /**
     * Finds a bookmark for [url] tolerating cosmetic differences (trailing
     * slash, host case, http vs https). Exact byUrl() misses after redirects,
     * which made the toolbar star fail to remove existing bookmarks.
     */
    suspend fun findForUrl(url: String): Bookmark? {
        db.bookmarkDao().byUrl(url)?.let { return it }
        val target = canonicalUrl(url)
        val all = db.bookmarkDao().all()
        return all.firstOrNull { !it.isFolder && canonicalUrl(it.url) == target }
            ?: all.firstOrNull { !it.isFolder && canonicalUrl(it.url).substringAfter("://") == target.substringAfter("://") }
    }

    private fun canonicalUrl(raw: String): String {
        var s = UrlUtils.normalize(raw).trim()
        val schemeEnd = s.indexOf("://")
        if (schemeEnd >= 0) {
            val authStart = schemeEnd + 3
            val pathStart = s.indexOf('/', authStart)
            val authEnd = if (pathStart >= 0) pathStart else s.length
            val auth = s.substring(authStart, authEnd).lowercase()
            val rest = if (pathStart >= 0) s.substring(pathStart) else ""
            s = s.substring(0, schemeEnd).lowercase() + "://" + auth + rest
        }
        return s.trimEnd('/')
    }

    suspend fun add(title: String, url: String, parentId: Long = Bookmark.ROOT_ID): Bookmark {
        val bm = Bookmark(title = title, url = url, parentId = parentId, faviconUrl = UrlUtils.faviconUrl(url))
        val id = db.bookmarkDao().insert(bm)
        bm.id = id
        return bm
    }

    suspend fun addFolder(title: String, parentId: Long = Bookmark.ROOT_ID): Bookmark {
        val bm = Bookmark(title = title, parentId = parentId, isFolder = true)
        val id = db.bookmarkDao().insert(bm)
        bm.id = id
        return bm
    }

    suspend fun update(bm: Bookmark) {
        bm.lastModified = System.currentTimeMillis()
        db.bookmarkDao().update(bm)
    }

    /** Deletes a bookmark or folder by id. Folders delete their whole subtree. */
    suspend fun deleteById(id: Long) {
        val bm = db.bookmarkDao().byId(id)
        if (bm != null && bm.isFolder) {
            val tree = BookmarkTree.buildTree(db.bookmarkDao().all())
            val node = BookmarkTree.find(tree, id)
            val ids = listOf(id) + (node?.let { BookmarkTree.descendants(it).map { d -> d.bookmark.id } } ?: emptyList())
            ids.forEach { db.bookmarkDao().deleteById(it) }
        } else {
            db.bookmarkDao().deleteById(id)
        }
    }

    suspend fun delete(bm: Bookmark) = deleteById(bm.id)

    suspend fun descendantsOf(folderId: Long): List<Long> {
        val tree = BookmarkTree.buildTree(db.bookmarkDao().all())
        val node = BookmarkTree.find(tree, folderId) ?: return emptyList()
        return BookmarkTree.descendants(node).map { it.bookmark.id }
    }

    /**
     * Imports NETSCAPE HTML bookmarks. Temporary negative ids from the parser
     * are remapped to fresh database ids, deepest semantics preserved.
     */
    suspend fun importHtml(html: String): Int {
        val parsed = BookmarkTree.importHtml(html)
        val idMap = HashMap<Long, Long>()
        idMap[Bookmark.ROOT_ID] = Bookmark.ROOT_ID
        // Folders first so parents exist.
        parsed.filter { it.isFolder }.forEach { bm ->
            val parent = idMap[bm.parentId] ?: Bookmark.ROOT_ID
            val fresh = Bookmark(
                title = bm.title, url = "", parentId = parent, isFolder = true,
                position = bm.position, dateAdded = bm.dateAdded.coerceAtLeast(1),
                lastModified = bm.lastModified.coerceAtLeast(1)
            )
            val newId = db.bookmarkDao().insert(fresh)
            idMap[bm.id] = newId
        }
        var count = 0
        parsed.filter { !it.isFolder }.forEach { bm ->
            val parent = idMap[bm.parentId] ?: Bookmark.ROOT_ID
            db.bookmarkDao().insert(
                Bookmark(
                    title = bm.title, url = bm.url, parentId = parent, isFolder = false,
                    position = bm.position,
                    dateAdded = bm.dateAdded.coerceAtLeast(1),
                    lastModified = System.currentTimeMillis(),
                    faviconUrl = UrlUtils.faviconUrl(bm.url)
                )
            )
            count++
        }
        return count
    }

    suspend fun exportHtml(): String = BookmarkTree.exportHtml(db.bookmarkDao().all())
}

class HistoryRepository(private val db: KimiaDatabase) {
    val all: Flow<List<HistoryEntry>> = db.historyDao().observeAll()
    suspend fun allList(): List<HistoryEntry> = db.historyDao().let { it.recent(Int.MAX_VALUE) }
    suspend fun recent(limit: Int = 20): List<HistoryEntry> = db.historyDao().recent(limit)
    suspend fun frequent(limit: Int = 12): List<HistoryEntry> = db.historyDao().frequent(limit)
    suspend fun search(q: String): List<HistoryEntry> = db.historyDao().search(q)
    suspend fun searchSuggestions(q: String, limit: Int = 8): List<HistoryEntry> =
        db.historyDao().searchSuggestions(q, limit)

    /** Records a visit. Private-tab URLs must never be passed here. */
    suspend fun recordVisit(url: String, title: String) {
        if (url.isBlank() || url == "about:blank") return
        val scheme = UrlUtils.schemeOf(url)?.lowercase()
        if (scheme != "http" && scheme != "https") return
        val now = System.currentTimeMillis()
        val existing = db.historyDao().byUrl(url)
        if (existing != null) {
            existing.visitCount += 1
            existing.lastVisitTime = now
            existing.visitTime = now
            if (title.isNotBlank()) existing.title = title
            db.historyDao().update(existing)
        } else {
            db.historyDao().insert(
                HistoryEntry(
                    url = url, title = title, visitTime = now, visitCount = 1,
                    lastVisitTime = now, faviconUrl = UrlUtils.faviconUrl(url) ?: ""
                )
            )
        }
    }

    suspend fun updateTitle(url: String, title: String) {
        if (title.isBlank()) return
        val existing = db.historyDao().byUrl(url) ?: return
        if (existing.title != title) {
            existing.title = title
            db.historyDao().update(existing)
        }
    }

    suspend fun deleteById(id: Long) = db.historyDao().deleteById(id)
    suspend fun deleteByIds(ids: List<Long>) { if (ids.isNotEmpty()) db.historyDao().deleteByIds(ids) }
    suspend fun clearOlderThan(cutoff: Long) = db.historyDao().deleteOlderThan(cutoff)
    suspend fun clearAll() = db.historyDao().clearAll()
}

class DownloadRepository(private val db: KimiaDatabase) {
    val all: Flow<List<DownloadRecord>> = db.downloadDao().observeAll()
    suspend fun byId(id: String): DownloadRecord? = db.downloadDao().byId(id)
    suspend fun insert(record: DownloadRecord) = db.downloadDao().insert(record)
    suspend fun update(record: DownloadRecord) = db.downloadDao().update(record)
    suspend fun active(): List<DownloadRecord> = db.downloadDao().activeDownloads()
    suspend fun allFileNames(): Set<String> = db.downloadDao().allFileNames().toSet()
    suspend fun deleteRecord(id: String) = db.downloadDao().deleteById(id)
    suspend fun clearHistory() = db.downloadDao().clearAll()
    suspend fun count(): Int = db.downloadDao().count()
}

class TabRepository(private val db: KimiaDatabase) {
    suspend fun saveSession(json: String): Unit =
        db.tabSessionDao().save(org.kimia.browser.core.model.TabSession(id = 1L, json = json))

    suspend fun loadSession(): String? = db.tabSessionDao().get()?.json
    suspend fun clearSession() = db.tabSessionDao().clear()

    val groups: Flow<List<TabGroup>> = db.tabGroupDao().observeAll()
    suspend fun allGroups(): List<TabGroup> = db.tabGroupDao().all()
    suspend fun insertGroup(group: TabGroup): Long = db.tabGroupDao().insert(group)
    suspend fun updateGroup(group: TabGroup) = db.tabGroupDao().update(group)
    suspend fun deleteGroup(id: Long) = db.tabGroupDao().deleteById(id)

    val closedTabs: Flow<List<ClosedTab>> = db.closedTabDao().observeAll()
    suspend fun addClosedTab(tab: ClosedTab) {
        db.closedTabDao().insert(tab)
        // Trim to the most recent 50 persisted entries.
        val count = db.closedTabDao().count()
        if (count > 50) {
            val all = db.closedTabDao().observeAll().first().sortedBy { it.closedAt }
            all.take(count - 50).forEach { db.closedTabDao().deleteById(it.id) }
        }
    }
    suspend fun deleteClosedTab(id: Long) = db.closedTabDao().deleteById(id)
    suspend fun clearClosedTabs() = db.closedTabDao().clearAll()
}

class SearchHistoryRepository(private val db: KimiaDatabase) {
    fun recent(limit: Int = 30): Flow<List<SearchHistoryEntry>> = db.searchHistoryDao().observeRecent(limit)
    suspend fun search(q: String, limit: Int = 8): List<SearchHistoryEntry> = db.searchHistoryDao().search(q, limit)

    suspend fun record(query: String, engineId: String) {
        if (query.isBlank()) return
        db.searchHistoryDao().deleteByQuery(query)
        db.searchHistoryDao().insert(SearchHistoryEntry(query = query, engineId = engineId))
    }

    suspend fun deleteByQuery(query: String) = db.searchHistoryDao().deleteByQuery(query)
    suspend fun clearAll() = db.searchHistoryDao().clearAll()
}

class CustomSearchEngineRepository(private val db: KimiaDatabase) {
    val all: Flow<List<CustomSearchEngineRecord>> = db.customSearchEngineDao().observeAll()
    suspend fun allList(): List<CustomSearchEngineRecord> = db.customSearchEngineDao().all()
    suspend fun insert(engine: CustomSearchEngineRecord) = db.customSearchEngineDao().insert(engine)
    suspend fun delete(id: String) = db.customSearchEngineDao().deleteById(id)
    suspend fun clearAll() = db.customSearchEngineDao().clearAll()
}

class SiteSettingsRepository(private val db: KimiaDatabase) {
    val all: Flow<List<SiteSettings>> = db.siteSettingsDao().observeAll()
    suspend fun byHost(host: String): SiteSettings? = db.siteSettingsDao().byHost(host.lowercase())

    /** Upserts and returns the stored row. */
    suspend fun upsert(host: String, transform: (SiteSettings) -> Unit): SiteSettings {
        val h = host.lowercase()
        val existing = db.siteSettingsDao().byHost(h) ?: SiteSettings(host = h)
        transform(existing)
        existing.updatedAt = System.currentTimeMillis()
        if (existing.id == 0L) existing.id = db.siteSettingsDao().insert(existing)
        else db.siteSettingsDao().update(existing)
        return existing
    }

    suspend fun delete(id: Long) = db.siteSettingsDao().deleteById(id)
    suspend fun clearAll() = db.siteSettingsDao().clearAll()
}

class ReadingRepository(private val db: KimiaDatabase) {
    val all: Flow<List<ReadingItem>> = db.readingDao().observeAll()
    suspend fun byUrl(url: String): ReadingItem? = db.readingDao().byUrl(url)
    suspend fun save(item: ReadingItem): Long = db.readingDao().insert(item)
    suspend fun delete(id: Long) = db.readingDao().deleteById(id)
    suspend fun clearAll() = db.readingDao().clearAll()
}

class TranslationRepository(private val db: KimiaDatabase) {
    fun recent(limit: Int = 50): Flow<List<TranslationRecord>> = db.translationDao().observeRecent(limit)
    suspend fun insert(record: TranslationRecord): Long = db.translationDao().insert(record)
    suspend fun delete(id: Long) = db.translationDao().deleteById(id)
    suspend fun clearAll() = db.translationDao().clearAll()
}

class BlockerRepository(private val db: KimiaDatabase) {
    val rules: Flow<List<BlockRule>> = db.blockRuleDao().observeAll()
    suspend fun enabledRules(): List<BlockRule> = db.blockRuleDao().enabledRules()
    suspend fun insert(rule: BlockRule): Long = db.blockRuleDao().insert(rule)
    suspend fun insertAll(rules: List<BlockRule>) = db.blockRuleDao().insertAll(rules)
    suspend fun update(rule: BlockRule) = db.blockRuleDao().update(rule)
    suspend fun delete(id: Long) = db.blockRuleDao().deleteById(id)
    suspend fun deleteList(listName: String) = db.blockRuleDao().deleteList(listName)
    suspend fun clearRules() = db.blockRuleDao().clearAll()

    fun recentBlocked(limit: Int = 50): Flow<List<BlockedRequestRecord>> =
        db.blockerStatsDao().observeRecent(limit)

    suspend fun saveStats(stats: BlockerStats) = db.blockerStatsDao().save(stats)
    suspend fun loadStats(): BlockerStats? = db.blockerStatsDao().get()
    suspend fun recordBlocked(record: BlockedRequestRecord) {
        db.blockerStatsDao().insertRequest(record)
        db.blockerStatsDao().pruneOlderThan(System.currentTimeMillis() - 7L * 24 * 3600 * 1000)
    }
    suspend fun clearRequests() = db.blockerStatsDao().clearRequests()
}
