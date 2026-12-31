package org.kimia.browser.core.backup

import org.kimia.browser.core.json.Json
import org.kimia.browser.core.json.JsonArray
import org.kimia.browser.core.json.JsonBoolean
import org.kimia.browser.core.json.JsonNull
import org.kimia.browser.core.json.JsonNumber
import org.kimia.browser.core.json.JsonObject
import org.kimia.browser.core.json.JsonString
import org.kimia.browser.core.model.Bookmark
import org.kimia.browser.core.model.CustomSearchEngineRecord
import org.kimia.browser.core.model.HistoryEntry
import org.kimia.browser.core.model.TabGroup
import org.kimia.browser.core.settings.BrowserSettings

/**
 * Local backup export/import (JSON).
 *
 * A backup carries a format version, creation time and a section selection:
 * settings, bookmarks, history, custom search engines and tab groups.
 * Passwords/cookies are never included — sensitive data stays in Android's
 * protected stores. Import validates every section before applying anything.
 */
object BackupManager {

    const val FORMAT = "kimia-browser-backup"
    const val CURRENT_VERSION = 1

    data class ExportData(
        val settings: BrowserSettings? = null,
        val bookmarks: List<Bookmark>? = null,
        val history: List<HistoryEntry>? = null,
        val customEngines: List<CustomSearchEngineRecord>? = null,
        val tabGroups: List<TabGroup>? = null,
        val includeReadingList: Boolean = false
    )

    data class ImportData(
        val settings: BrowserSettings? = null,
        val bookmarks: List<Bookmark> = emptyList(),
        val history: List<HistoryEntry> = emptyList(),
        val customEngines: List<CustomSearchEngineRecord> = emptyList(),
        val tabGroups: List<TabGroup> = emptyList(),
        val createdAt: Long = 0,
        val appVersion: String = ""
    )

    fun export(data: ExportData, appVersion: String = ""): String {
        val root = JsonObject()
        root.put("format", JsonString(FORMAT))
        root.put("version", JsonNumber(CURRENT_VERSION.toDouble()))
        root.put("createdAt", JsonNumber(System.currentTimeMillis().toDouble()))
        root.put("appVersion", JsonString(appVersion))
        data.settings?.let { root.put("settings", it.toJsonObject()) }
        data.bookmarks?.let { list ->
            root.put("bookmarks", JsonArray(list.map { bookmarkToJson(it) }))
        }
        data.history?.let { list ->
            root.put("history", JsonArray(list.map { historyToJson(it) }))
        }
        data.customEngines?.let { list ->
            root.put("customSearchEngines", JsonArray(list.map { engineToJson(it) }))
        }
        data.tabGroups?.let { list ->
            root.put("tabGroups", JsonArray(list.map { groupToJson(it) }))
        }
        root.put("includesSensitiveData", JsonBoolean(false))
        return Json.stringify(root)
    }

    /** Parses and validates a backup. Returns null + error message on failure. */
    fun import(json: String): Pair<ImportData?, String?> {
        return try {
            val root = Json.parse(json) as? JsonObject ?: return null to "Backup is not a JSON object"
            val format = root.getString("format")
            if (format != FORMAT) return null to "Not a KIMIA Browser backup (format=$format)"
            val version = root.getInt("version") ?: return null to "Missing backup version"
            if (version > CURRENT_VERSION) return null to "Backup version $version is newer than supported ($CURRENT_VERSION)"
            val settings = root.getObject("settings")?.let { BrowserSettings.fromJsonObject(it) }
            val bookmarks = root.getArray("bookmarks")?.mapNotNull { v ->
                (v as? JsonObject)?.let { bookmarkFromJson(it) }
            } ?: emptyList()
            val history = root.getArray("history")?.mapNotNull { v ->
                (v as? JsonObject)?.let { historyFromJson(it) }
            } ?: emptyList()
            val engines = root.getArray("customSearchEngines")?.mapNotNull { v ->
                (v as? JsonObject)?.let { engineFromJson(it) }
            } ?: emptyList()
            val groups = root.getArray("tabGroups")?.mapNotNull { v ->
                (v as? JsonObject)?.let { groupFromJson(it) }
            } ?: emptyList()
            ImportData(
                settings = settings,
                bookmarks = bookmarks,
                history = history,
                customEngines = engines,
                tabGroups = groups,
                createdAt = root.getLong("createdAt") ?: 0,
                appVersion = root.getString("appVersion") ?: ""
            ) to null
        } catch (e: Exception) {
            null to "Invalid backup: ${e.message}"
        }
    }

    /** Quick sanity summary for the restore confirmation dialog. */
    fun describe(import: ImportData): String {
        val parts = mutableListOf<String>()
        if (import.settings != null) parts.add("settings")
        if (import.bookmarks.isNotEmpty()) parts.add("${import.bookmarks.size} bookmarks")
        if (import.history.isNotEmpty()) parts.add("${import.history.size} history entries")
        if (import.customEngines.isNotEmpty()) parts.add("${import.customEngines.size} search engines")
        if (import.tabGroups.isNotEmpty()) parts.add("${import.tabGroups.size} tab groups")
        return if (parts.isEmpty()) "Empty backup" else parts.joinToString(", ")
    }

    // ------------------------------------------------------------------ mappers

    private fun bookmarkToJson(b: Bookmark) = JsonObject()
        .put("id", JsonNumber(b.id.toDouble()))
        .put("title", JsonString(b.title))
        .put("url", JsonString(b.url))
        .put("parentId", JsonNumber(b.parentId.toDouble()))
        .put("isFolder", JsonBoolean(b.isFolder))
        .put("position", JsonNumber(b.position.toDouble()))
        .put("dateAdded", JsonNumber(b.dateAdded.toDouble()))
        .put("lastModified", JsonNumber(b.lastModified.toDouble()))
        .put("faviconUrl", b.faviconUrl?.let { JsonString(it) } ?: JsonNull)

    private fun bookmarkFromJson(o: JsonObject): Bookmark? {
        val title = o.getString("title") ?: return null
        return Bookmark(
            id = o.getLong("id") ?: 0,
            title = title,
            url = o.getString("url") ?: "",
            parentId = o.getLong("parentId") ?: Bookmark.ROOT_ID,
            isFolder = o.getBoolean("isFolder") ?: false,
            position = o.getInt("position") ?: 0,
            dateAdded = o.getLong("dateAdded") ?: System.currentTimeMillis(),
            lastModified = o.getLong("lastModified") ?: System.currentTimeMillis(),
            faviconUrl = o.getString("faviconUrl")
        )
    }

    private fun historyToJson(h: HistoryEntry) = JsonObject()
        .put("url", JsonString(h.url))
        .put("title", JsonString(h.title))
        .put("visitTime", JsonNumber(h.visitTime.toDouble()))
        .put("visitCount", JsonNumber(h.visitCount.toDouble()))
        .put("lastVisitTime", JsonNumber(h.lastVisitTime.toDouble()))
        .put("faviconUrl", JsonString(h.faviconUrl))

    private fun historyFromJson(o: JsonObject): HistoryEntry? {
        val url = o.getString("url")?.takeIf { it.isNotBlank() } ?: return null
        return HistoryEntry(
            url = url,
            title = o.getString("title") ?: "",
            visitTime = o.getLong("visitTime") ?: System.currentTimeMillis(),
            visitCount = o.getInt("visitCount") ?: 1,
            lastVisitTime = o.getLong("lastVisitTime") ?: System.currentTimeMillis(),
            faviconUrl = o.getString("faviconUrl") ?: ""
        )
    }

    private fun engineToJson(e: CustomSearchEngineRecord) = JsonObject()
        .put("id", JsonString(e.id))
        .put("name", JsonString(e.name))
        .put("searchTemplate", JsonString(e.searchTemplate))
        .put("suggestionsTemplate", e.suggestionsTemplate?.let { JsonString(it) } ?: JsonNull)
        .put("imageSearchTemplate", e.imageSearchTemplate?.let { JsonString(it) } ?: JsonNull)
        .put("homepageUrl", e.homepageUrl?.let { JsonString(it) } ?: JsonNull)

    private fun engineFromJson(o: JsonObject): CustomSearchEngineRecord? {
        val id = o.getString("id")?.takeIf { it.isNotBlank() } ?: return null
        val template = o.getString("searchTemplate") ?: return null
        if (org.kimia.browser.core.search.SearchEngines.validateTemplate(template) != null) return null
        return CustomSearchEngineRecord(
            id = id,
            name = o.getString("name") ?: id,
            searchTemplate = template,
            suggestionsTemplate = o.getString("suggestionsTemplate"),
            imageSearchTemplate = o.getString("imageSearchTemplate"),
            homepageUrl = o.getString("homepageUrl")
        )
    }

    private fun groupToJson(g: TabGroup) = JsonObject()
        .put("id", JsonNumber(g.id.toDouble()))
        .put("name", JsonString(g.name))
        .put("colorIndex", JsonNumber(g.colorIndex.toDouble()))
        .put("createdAt", JsonNumber(g.createdAt.toDouble()))
        .put("pinned", JsonBoolean(g.pinned))

    private fun groupFromJson(o: JsonObject): TabGroup? {
        val name = o.getString("name") ?: return null
        return TabGroup(
            id = o.getLong("id") ?: 0,
            name = name,
            colorIndex = o.getInt("colorIndex") ?: 0,
            createdAt = o.getLong("createdAt") ?: System.currentTimeMillis(),
            pinned = o.getBoolean("pinned") ?: false
        )
    }
}
