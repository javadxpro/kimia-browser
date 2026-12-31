package org.kimia.browser.core.tabs

import org.kimia.browser.core.json.Json
import org.kimia.browser.core.json.JsonArray
import org.kimia.browser.core.json.JsonBoolean
import org.kimia.browser.core.json.JsonNull
import org.kimia.browser.core.json.JsonNumber
import org.kimia.browser.core.json.JsonObject
import org.kimia.browser.core.json.JsonString
import org.kimia.browser.core.model.ClosedTab
import org.kimia.browser.core.model.TabGroup
import org.kimia.browser.core.url.UrlUtils
import java.util.UUID

/**
 * A single logical tab. The Android layer keeps one WebView per *active* tab;
 * suspended tabs hold no WebView and reload their URL when activated.
 */
data class BrowserTab(
    val id: String = UUID.randomUUID().toString(),
    var url: String = "about:blank",
    var title: String = "",
    var groupId: Long? = null,
    var isPinned: Boolean = false,
    var isPrivate: Boolean = false,
    var desktopMode: Boolean = false,
    var customUserAgent: String? = null,
    var createdAt: Long = System.currentTimeMillis(),
    var lastActiveAt: Long = System.currentTimeMillis(),
    var scrollY: Int = 0,
    var isSuspended: Boolean = false,
    /** Position inside its group / the flat tab list. */
    var position: Int = 0
) {
    val isBlank: Boolean get() = url == "about:blank" || url.isBlank()
    val displayTitle: String get() = title.ifBlank { UrlUtils.displayHost(url) }
    fun touch(now: Long = System.currentTimeMillis()) { lastActiveAt = now }
}

/**
 * Pure-Kotlin tab state machine: creation, closing/reopen, groups, pinning,
 * ordering, search, suspension candidates and session (de)serialization.
 *
 * No Android types are used here, so the whole class is unit-testable on the JVM.
 */
class TabManager(maxClosedHistory: Int = 20) {

    private val _tabs = mutableListOf<BrowserTab>()
    val tabs: List<BrowserTab> get() = _tabs.toList()

    private val _groups = mutableListOf<TabGroup>()
    val groups: List<TabGroup> get() = _groups.toList()

    private val _closed = ArrayDeque<ClosedTab>()
    val closedTabs: List<ClosedTab> get() = _closed.toList()

    private val closedCap: Int = if (maxClosedHistory < 0) 0 else maxClosedHistory

    var selectedTabId: String? = null
        private set

    val selectedTab: BrowserTab? get() = _tabs.firstOrNull { it.id == selectedTabId }
    val selectedIndex: Int get() = _tabs.indexOfFirst { it.id == selectedTabId }

    // ------------------------------------------------------------- lifecycle

    fun createTab(
        url: String = "about:blank",
        title: String = "",
        groupId: Long? = null,
        isPrivate: Boolean = false,
        desktopMode: Boolean = false,
        select: Boolean = true
    ): BrowserTab {
        val tab = BrowserTab(
            url = url,
            title = title,
            groupId = groupId,
            isPrivate = isPrivate || (groupId?.let { g -> _groups.firstOrNull { it.id == g }?.pinned == true && false } ?: false),
            desktopMode = desktopMode,
            position = _tabs.size
        )
        _tabs.add(tab)
        if (select) selectTab(tab.id)
        reindex()
        return tab
    }

    fun tabById(id: String): BrowserTab? = _tabs.firstOrNull { it.id == id }

    fun selectTab(id: String): BrowserTab? {
        val tab = tabById(id) ?: return null
        selectedTabId = id
        tab.isSuspended = false
        tab.touch()
        return tab
    }

    /** Closes a tab and remembers it for "reopen closed tab". Returns the closed tab. */
    fun closeTab(id: String): BrowserTab? {
        val index = _tabs.indexOfFirst { it.id == id }
        if (index < 0) return null
        val tab = _tabs.removeAt(index)
        if (!tab.isPrivate && closedCap > 0) {
            _closed.addFirst(
                ClosedTab(title = tab.title, url = tab.url, groupId = tab.groupId, isPrivate = false)
            )
            while (_closed.size > closedCap) _closed.removeLast()
        }
        if (selectedTabId == id) {
            selectedTabId = _tabs.getOrNull(index.coerceAtMost(_tabs.size - 1))?.id
                ?: _tabs.lastOrNull()?.id
        }
        reindex()
        return tab
    }

    fun closeAllTabs(includePrivate: Boolean = true): List<BrowserTab> {
        val toClose = _tabs.filter { includePrivate || !it.isPrivate }
        toClose.forEach { closeTab(it.id) }
        return toClose
    }

    fun closeOtherTabs(keepId: String): List<BrowserTab> =
        _tabs.filter { it.id != keepId }.mapNotNull { closeTab(it.id) }

    fun duplicateTab(id: String): BrowserTab? {
        val source = tabById(id) ?: return null
        val copy = createTab(
            url = source.url, title = source.title, groupId = source.groupId,
            isPrivate = source.isPrivate, desktopMode = source.desktopMode
        )
        copy.customUserAgent = source.customUserAgent
        copy.isPinned = source.isPinned
        return copy
    }

    /** Reopens the most recently closed tab. Private tabs are never remembered. */
    fun reopenClosedTab(): BrowserTab? {
        if (_closed.isEmpty()) return null
        val closed = _closed.removeFirst()
        return createTab(url = closed.url, title = closed.title, groupId = closed.groupId)
    }

    // --------------------------------------------------------------- groups

    fun createGroup(name: String, colorIndex: Int = 0): TabGroup {
        val group = TabGroup(id = ( _groups.maxOfOrNull { it.id } ?: 0L) + 1, name = name, colorIndex = colorIndex)
        _groups.add(group)
        return group
    }

    fun renameGroup(id: Long, newName: String): Boolean {
        val group = _groups.firstOrNull { it.id == id } ?: return false
        group.name = newName
        group.pinned = group.pinned
        return true
    }

    fun deleteGroup(id: Long, moveTabsToUngrouped: Boolean = true): Boolean {
        val existed = _groups.removeAll { it.id == id }
        if (existed && moveTabsToUngrouped) {
            _tabs.forEach { if (it.groupId == id) it.groupId = null }
        }
        return existed
    }

    fun moveTabToGroup(tabId: String, groupId: Long?): Boolean {
        val tab = tabById(tabId) ?: return false
        if (groupId != null && _groups.none { it.id == groupId }) return false
        tab.groupId = groupId
        return true
    }

    fun tabsInGroup(groupId: Long?): List<BrowserTab> =
        _tabs.filter { it.groupId == groupId }.sortedBy { it.position }

    fun setPinned(tabId: String, pinned: Boolean): Boolean {
        val tab = tabById(tabId) ?: return false
        tab.isPinned = pinned
        return true
    }

    // --------------------------------------------------------------- ordering

    fun moveTab(tabId: String, toIndex: Int): Boolean {
        val from = _tabs.indexOfFirst { it.id == tabId }
        if (from < 0) return false
        val target = toIndex.coerceIn(0, _tabs.size - 1)
        if (from == target) return true
        val tab = _tabs.removeAt(from)
        _tabs.add(target, tab)
        reindex()
        return true
    }

    /** Pinned tabs first, then by manual order. Used by the tab grid. */
    fun sortedForDisplay(): List<BrowserTab> =
        _tabs.sortedWith(compareByDescending<BrowserTab> { it.isPinned }.thenBy { it.position })

    fun searchTabs(query: String): List<BrowserTab> {
        val q = query.trim().lowercase()
        if (q.isEmpty()) return emptyList()
        return _tabs.filter {
            it.title.lowercase().contains(q) || it.url.lowercase().contains(q)
        }
    }

    /**
     * Tabs that may be suspended to free memory: not selected, not pinned, not
     * downloading/media tabs (the Android layer additionally checks audio state),
     * inactive for at least [idleMillis]. Oldest first.
     */
    fun suspensionCandidates(idleMillis: Long, now: Long = System.currentTimeMillis()): List<BrowserTab> =
        _tabs.filter {
            it.id != selectedTabId && !it.isPinned && !it.isSuspended &&
                (now - it.lastActiveAt) >= idleMillis
        }.sortedBy { it.lastActiveAt }

    fun markSuspended(id: String, suspended: Boolean = true): Boolean {
        val tab = tabById(id) ?: return false
        tab.isSuspended = suspended
        return true
    }

    private fun reindex() {
        _tabs.forEachIndexed { index, tab -> tab.position = index }
    }

    // ---------------------------------------------------------- serialization

    /**
     * Serializes tabs + groups + selection to JSON for session restore.
     * Private tabs are excluded unless [includePrivate] is true (it never should
     * be for persisted sessions).
     */
    fun serializeSession(includePrivate: Boolean = false): String {
        val root = JsonObject()
        root.put("version", JsonNumber(1.0))
        root.put("selectedTabId", selectedTabId?.let { JsonString(it) } ?: JsonNull)
        val groupArr = _groups.map { g ->
            JsonObject()
                .put("id", JsonNumber(g.id.toDouble()))
                .put("name", JsonString(g.name))
                .put("colorIndex", JsonNumber(g.colorIndex.toDouble()))
                .put("createdAt", JsonNumber(g.createdAt.toDouble()))
                .put("pinned", JsonBoolean(g.pinned))
        }
        root.put("groups", JsonArray(groupArr))
        val tabArr = _tabs.filter { includePrivate || !it.isPrivate }.map { t ->
            JsonObject()
                .put("id", JsonString(t.id))
                .put("url", JsonString(t.url))
                .put("title", JsonString(t.title))
                .put("groupId", t.groupId?.let { JsonNumber(it.toDouble()) } ?: JsonNull)
                .put("isPinned", JsonBoolean(t.isPinned))
                .put("isPrivate", JsonBoolean(t.isPrivate))
                .put("desktopMode", JsonBoolean(t.desktopMode))
                .put("customUserAgent", t.customUserAgent?.let { JsonString(it) } ?: JsonNull)
                .put("createdAt", JsonNumber(t.createdAt.toDouble()))
                .put("lastActiveAt", JsonNumber(t.lastActiveAt.toDouble()))
                .put("scrollY", JsonNumber(t.scrollY.toDouble()))
                .put("position", JsonNumber(t.position.toDouble()))
        }
        root.put("tabs", JsonArray(tabArr))
        return Json.stringify(root)
    }

    /** Restores a session previously written by [serializeSession]. Replaces current state. */
    fun restoreSession(json: String): Boolean {
        return try {
            val root = Json.parse(json) as? JsonObject ?: return false
            _tabs.clear()
            _groups.clear()
            _closed.clear()
            root.getArray("groups")?.forEach { v ->
                val o = v as? JsonObject ?: return@forEach
                _groups.add(
                    TabGroup(
                        id = o.getLong("id") ?: return@forEach,
                        name = o.getString("name") ?: "",
                        colorIndex = o.getInt("colorIndex") ?: 0,
                        createdAt = o.getLong("createdAt") ?: System.currentTimeMillis(),
                        pinned = o.getBoolean("pinned") ?: false
                    )
                )
            }
            root.getArray("tabs")?.forEach { v ->
                val o = v as? JsonObject ?: return@forEach
                val url = o.getString("url") ?: return@forEach
                _tabs.add(
                    BrowserTab(
                        id = o.getString("id") ?: UUID.randomUUID().toString(),
                        url = url,
                        title = o.getString("title") ?: "",
                        groupId = o.getLong("groupId"),
                        isPinned = o.getBoolean("isPinned") ?: false,
                        isPrivate = o.getBoolean("isPrivate") ?: false,
                        desktopMode = o.getBoolean("desktopMode") ?: false,
                        customUserAgent = o.getString("customUserAgent"),
                        createdAt = o.getLong("createdAt") ?: System.currentTimeMillis(),
                        lastActiveAt = o.getLong("lastActiveAt") ?: System.currentTimeMillis(),
                        scrollY = o.getInt("scrollY") ?: 0,
                        // Restored tabs start suspended; they reload lazily on activation.
                        isSuspended = true,
                        position = o.getInt("position") ?: _tabs.size
                    )
                )
            }
            _tabs.sortBy { it.position }
            reindex()
            val selected = root.getString("selectedTabId")
            selectedTabId = if (selected != null && _tabs.any { it.id == selected }) selected else _tabs.lastOrNull()?.id
            selectedTab?.let { it.isSuspended = false }
            true
        } catch (e: Exception) {
            false
        }
    }

    // ------------------------------------------------------------ Room mapping

    fun toRoomSession(): org.kimia.browser.core.model.TabSession =
        org.kimia.browser.core.model.TabSession(id = 1L, json = serializeSession(includePrivate = false))

    fun loadFromRoom(session: org.kimia.browser.core.model.TabSession): Boolean =
        restoreSession(session.json)

    fun restoreGroups(groups: List<TabGroup>) {
        _groups.clear()
        _groups.addAll(groups)
    }

    fun applyGroupsFromRoom() { /* groups are kept in-memory; see TabRepository */ }
}
