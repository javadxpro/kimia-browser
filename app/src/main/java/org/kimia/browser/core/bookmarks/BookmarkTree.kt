package org.kimia.browser.core.bookmarks

import org.kimia.browser.core.model.Bookmark

/**
 * Bookmark tree operations and NETSCAPE-Bookmark HTML import/export.
 *
 * The HTML format is the de-facto standard written by Chrome/Firefox/Safari,
 * so files produced here can be imported by other browsers and vice versa.
 */
object BookmarkTree {

    /** A node in the in-memory bookmark tree. */
    data class Node(
        val bookmark: Bookmark,
        val children: MutableList<Node> = mutableListOf()
    ) {
        val isFolder: Boolean get() = bookmark.isFolder
    }

    /** Builds a tree from a flat list of bookmarks. Orphans are attached to the root. */
    fun buildTree(bookmarks: List<Bookmark>): Node {
        val root = Node(Bookmark(id = Bookmark.ROOT_ID, title = "Bookmarks", isFolder = true))
        val byId = mutableMapOf<Long, Node>()
        byId[Bookmark.ROOT_ID] = root
        // Folders first so children can attach.
        bookmarks.filter { it.isFolder }.sortedBy { it.id }.forEach { bm ->
            val node = Node(bm)
            byId[bm.id] = node
            val parent = byId[bm.parentId] ?: root
            parent.children.add(node)
        }
        bookmarks.filter { !it.isFolder }.sortedBy { it.id }.forEach { bm ->
            val node = Node(bm)
            val parent = byId[bm.parentId] ?: root
            parent.children.add(node)
        }
        sortRecursively(root)
        return root
    }

    private fun sortRecursively(node: Node) {
        node.children.sortWith(compareBy<Node> { !it.isFolder }.thenBy { it.bookmark.position }.thenBy { it.bookmark.title.lowercase() })
        node.children.forEach { sortRecursively(it) }
    }

    /** All descendants of [node] (not including [node] itself). */
    fun descendants(node: Node): List<Node> {
        val out = mutableListOf<Node>()
        fun walk(n: Node) {
            n.children.forEach {
                out.add(it)
                walk(it)
            }
        }
        walk(node)
        return out
    }

    /** Finds a node by id, or null. */
    fun find(node: Node, id: Long): Node? {
        if (node.bookmark.id == id) return node
        for (child in node.children) {
            find(child, id)?.let { return it }
        }
        return null
    }

    /** Path of nodes from the root down to (and including) the node with [id]. */
    fun pathTo(node: Node, id: Long): List<Node> {
        if (node.bookmark.id == id) return listOf(node)
        for (child in node.children) {
            val sub = pathTo(child, id)
            if (sub.isNotEmpty()) return listOf(node) + sub
        }
        return emptyList()
    }

    /** True when [candidate] is [ancestor] itself or one of its descendants. */
    fun isDescendantOf(ancestor: Node, candidateId: Long): Boolean {
        if (ancestor.bookmark.id == candidateId) return true
        return ancestor.children.any { isDescendantOf(it, candidateId) }
    }

    /** Searches bookmarks by title or URL. */
    fun search(bookmarks: List<Bookmark>, query: String): List<Bookmark> {
        val q = query.trim().lowercase()
        if (q.isEmpty()) return emptyList()
        return bookmarks.filter {
            !it.isFolder && (it.title.lowercase().contains(q) || it.url.lowercase().contains(q))
        }.sortedBy { it.title.lowercase() }
    }

    // ---------------------------------------------------------------- HTML I/O

    /** Exports bookmarks to the NETSCAPE-Bookmark HTML format. */
    fun exportHtml(bookmarks: List<Bookmark>): String {
        val root = buildTree(bookmarks)
        val sb = StringBuilder()
        sb.append("<!DOCTYPE NETSCAPE-Bookmark-file-1>\n")
        sb.append("<!-- This is an automatically generated file. -->\n")
        sb.append("<META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n")
        sb.append("<TITLE>Bookmarks</TITLE>\n")
        sb.append("<H1>Bookmarks</H1>\n")
        sb.append("<DL><p>\n")
        writeNode(sb, root, 1)
        sb.append("</DL><p>\n")
        return sb.toString()
    }

    private fun writeNode(sb: StringBuilder, node: Node, depth: Int) {
        val indent = "    ".repeat(depth)
        for (child in node.children) {
            val bm = child.bookmark
            if (bm.isFolder) {
                sb.append(indent)
                    .append("<H3 ADD_DATE=\"").append(bm.dateAdded / 1000).append("\" LAST_MODIFIED=\"")
                    .append(bm.lastModified / 1000).append("\">")
                    .append(escapeHtml(bm.title)).append("</H3>\n")
                sb.append(indent).append("<DL><p>\n")
                writeNode(sb, child, depth + 1)
                sb.append(indent).append("</DL><p>\n")
            } else {
                sb.append(indent)
                    .append("<A HREF=\"").append(escapeHtml(bm.url)).append("\" ADD_DATE=\"")
                    .append(bm.dateAdded / 1000).append("\">")
                    .append(escapeHtml(bm.title.ifBlank { bm.url })).append("</A>\n")
            }
        }
    }

    /**
     * Imports bookmarks from NETSCAPE-Bookmark HTML.
     * Returns a flat list with parent ids assigned (folder ids are negative
     * placeholders that the repository replaces with real ids on insert).
     */
    fun importHtml(html: String): List<Bookmark> {
        val result = mutableListOf<Bookmark>()
        var nextTempId = -1L
        // Stack of (folder temp id) for nesting.
        val stack = ArrayDeque<Long>()
        stack.addLast(Bookmark.ROOT_ID)

        val tokenRegex = Regex("""<(H3|A|DL|/DL)\b([^>]*)>([^<]*)""", RegexOption.IGNORE_CASE)
        for (match in tokenRegex.findAll(html)) {
            val tag = match.groupValues[1].uppercase()
            val attrs = match.groupValues[2]
            val text = decodeHtml(match.groupValues[3].trim())
            when (tag) {
                "H3" -> {
                    val id = nextTempId--
                    val bm = Bookmark(
                        id = id,
                        title = text.ifBlank { "Folder" },
                        parentId = stack.last(),
                        isFolder = true,
                        dateAdded = (attrLong(attrs, "ADD_DATE") ?: 0L) * 1000,
                        lastModified = (attrLong(attrs, "LAST_MODIFIED") ?: 0L) * 1000
                    )
                    result.add(bm)
                    stack.addLast(id)
                }
                "A" -> {
                    val href = attrString(attrs, "HREF") ?: continue
                    if (href.isBlank()) continue
                    result.add(
                        Bookmark(
                            id = nextTempId--,
                            title = text.ifBlank { href },
                            url = href,
                            parentId = stack.last(),
                            isFolder = false,
                            dateAdded = (attrLong(attrs, "ADD_DATE") ?: 0L) * 1000
                        )
                    )
                }
                "/DL" -> {
                    if (stack.size > 1) stack.removeLast()
                }
                "DL" -> { /* opening DL handled by H3 stack */ }
            }
        }
        return result
    }

    private fun attrString(attrs: String, name: String): String? {
        val regex = Regex("""$name\s*=\s*"([^"]*)"|$name\s*=\s*'([^']*)'""", RegexOption.IGNORE_CASE)
        val m = regex.find(attrs) ?: return null
        return m.groupValues[1].ifBlank { m.groupValues[2] }
    }

    private fun attrLong(attrs: String, name: String): Long? =
        attrString(attrs, name)?.toLongOrNull()

    fun escapeHtml(s: String): String = s
        .replace("&", "&amp;")
        .replace("<", "&lt;")
        .replace(">", "&gt;")
        .replace("\"", "&quot;")

    fun decodeHtml(s: String): String {
        var out = s
        out = out.replace("&amp;", "&")
        out = out.replace("&lt;", "<")
        out = out.replace("&gt;", ">")
        out = out.replace("&quot;", "\"")
        out = out.replace("&#39;", "'")
        out = out.replace("&apos;", "'")
        out = out.replace("&nbsp;", " ")
        // Numeric entities &#123; and &#x1F600;
        out = Regex("""&#(\d+);""").replace(out) { it.groupValues[1].toIntOrNull()?.let { c -> c.toChar().toString() } ?: it.value }
        out = Regex("""&#x([0-9a-fA-F]+);""").replace(out) { it.groupValues[1].toIntOrNull(16)?.let { c -> c.toChar().toString() } ?: it.value }
        return out
    }
}
