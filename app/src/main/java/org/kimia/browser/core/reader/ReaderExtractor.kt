package org.kimia.browser.core.reader

import org.kimia.browser.core.KimiaCore

/**
 * Reader-mode article extraction.
 *
 * Works on raw HTML (obtained from the WebView via evaluateJavascript on the
 * live DOM, so scripts have already run). The extractor:
 *  1. removes script/style/nav/header/footer/aside/form/button blocks,
 *  2. prefers <article>/<main> content when present,
 *  3. otherwise keeps the text blocks (<p>, headings, list items, quotes)
 *     inside the container with the most paragraph text,
 *  4. returns clean blocks plus reading-time estimates.
 *
 * It does NOT claim compatibility with every website: pages that render
 * content as canvas/images or require interaction may yield little text, in
 * which case [Extraction.isUsable] is false and the UI tells the user so.
 */
object ReaderExtractor {

    enum class BlockType { HEADING, PARAGRAPH, LIST_ITEM, QUOTE }

    data class Block(val type: BlockType, val text: String, val level: Int = 0)

    data class Extraction(
        val title: String,
        val url: String,
        val blocks: List<Block>,
        val plainText: String,
        val wordCount: Int,
        val readingMinutes: Int,
        val sourceNote: String
    ) {
        val isUsable: Boolean get() = blocks.size >= 2 && plainText.length >= 200
    }

    fun extract(html: String, url: String): Extraction {
        val title = extractTitle(html)
        val cleaned = stripNonContent(html)

        // Prefer article/main region when it contains paragraphs.
        val articleRegion = firstRegion(cleaned, "article") ?: firstRegion(cleaned, "main")
        val candidates = listOfNotNull(articleRegion, cleaned)
        var bestBlocks: List<Block> = emptyList()
        var bestScore = -1
        var bestNote = ""
        for ((index, region) in candidates.withIndex()) {
            val blocks = extractBlocks(region)
            val score = blocks.sumOf { it.text.length }
            if (score > bestScore) {
                bestScore = score
                bestBlocks = blocks
                bestNote = when {
                    index == 0 && articleRegion != null -> "Extracted from the article element."
                    else -> "Extracted from the main page content."
                }
            }
        }

        var blocks = bestBlocks
        var note = bestNote
        var plain = blocks.joinToString("\n\n") { it.text }
        // Native fallback: when the structural extraction found
        // little (e.g. content in plain divs/spans rather than
        // <p> blocks), ask the Rust core for the document's
        // visible text and offer it as paragraph blocks.
        val usable = blocks.size >= 2 && plain.length >= 200
        if (!usable) {
            val nativeText = KimiaCore.htmlText(html)
                ?.replace(Regex("\\s+"), " ")?.trim()
            if (!nativeText.isNullOrBlank() && nativeText.length > plain.length) {
                // textContent has no element boundaries left:
                // re-chunk by sentences into ~450-char paragraphs.
                val paras = mutableListOf<String>()
                val current = StringBuilder()
                for (sentence in nativeText.split(Regex("(?<=[.!?])\\s+"))) {
                    val piece = sentence.trim()
                    if (piece.isEmpty()) continue
                    if (current.isNotEmpty() && current.length + piece.length > 450) {
                        paras += current.toString()
                        current.clear()
                    }
                    if (current.isNotEmpty()) current.append(' ')
                    current.append(piece)
                }
                if (current.isNotEmpty()) paras += current.toString()
                // Drop boilerplate stubs; glue a tiny tail back.
                val kept = paras.filter { it.length >= 40 }.toMutableList()
                if (kept.isEmpty() && paras.isNotEmpty()) kept += paras.joinToString(" ")
                if (kept.isNotEmpty()) {
                    blocks = kept.map { Block(BlockType.PARAGRAPH, it) }
                    plain = blocks.joinToString("\n\n") { it.text }
                    note = "Extracted by the native KIMIA core."
                }
            }
        }
        val words = plain.split(Regex("""\s+""")).filter { it.isNotBlank() }.size
        val minutes = if (words == 0) 0 else maxOf(1, (words + 199) / 200)
        return Extraction(title, url, blocks, plain, words, minutes, note)
    }

    fun extractTitle(html: String): String {
        val titleTag = Regex("""<title[^>]*>(.*?)</title>""", setOf(RegexOption.IGNORE_CASE, RegexOption.DOT_MATCHES_ALL))
            .find(html)?.groupValues?.get(1)
        val h1 = Regex("""<h1[^>]*>(.*?)</h1>""", setOf(RegexOption.IGNORE_CASE, RegexOption.DOT_MATCHES_ALL))
            .find(html)?.groupValues?.get(1)
        // The native core parses the document properly (RCDATA
        // title, entity decoding) — prefer it over the regex when
        // loaded. It returns already-decoded text, so it must not
        // go through decodeEntities again.
        val nativeTitle = KimiaCore.htmlTitle(html)?.takeIf { it.isNotBlank() }
        val chosen = when {
            h1 != null -> decodeEntities(stripTags(h1)).trim()
            nativeTitle != null -> nativeTitle.trim()
            else -> decodeEntities(stripTags(titleTag ?: "")).trim()
        }
        return chosen.take(300)
    }

    private fun stripNonContent(html: String): String {
        var out = html
        val removable = listOf("script", "style", "noscript", "nav", "header", "footer", "aside", "form", "button", "svg", "iframe", "select", "textarea")
        for (tag in removable) {
            out = Regex("""<$tag\b[^>]*>.*?</$tag\s*>""", setOf(RegexOption.IGNORE_CASE, RegexOption.DOT_MATCHES_ALL))
                .replace(out, " ")
        }
        // Remove comments.
        out = Regex("""<!--.*?-->""", RegexOption.DOT_MATCHES_ALL).replace(out, " ")
        return out
    }

    private fun firstRegion(html: String, tag: String): String? {
        val open = Regex("""<$tag\b[^>]*>""", RegexOption.IGNORE_CASE).find(html) ?: return null
        val closeIdx = html.lowercase().indexOf("</$tag>", open.range.last)
        if (closeIdx < 0) return null
        return html.substring(open.range.first, closeIdx + tag.length + 3)
    }

    private fun extractBlocks(html: String): List<Block> {
        val blocks = mutableListOf<Block>()
        val blockRegex = Regex(
            """<(h[1-6]|p|li|blockquote)\b[^>]*>(.*?)</\1\s*>""",
            setOf(RegexOption.IGNORE_CASE, RegexOption.DOT_MATCHES_ALL)
        )
        for (m in blockRegex.findAll(html)) {
            val tag = m.groupValues[1].lowercase()
            val inner = m.groupValues[2]
            val text = decodeEntities(stripTags(inner)).replace(Regex("""\s+"""), " ").trim()
            if (text.length < 2) continue
            val block = when {
                tag.startsWith("h") -> Block(BlockType.HEADING, text, tag[1].digitToIntOrNull() ?: 1)
                tag == "li" -> Block(BlockType.LIST_ITEM, text)
                tag == "blockquote" -> Block(BlockType.QUOTE, text)
                // Paragraphs: keep only reasonably textual ones.
                text.length >= 40 -> Block(BlockType.PARAGRAPH, text)
                else -> null
            }
            if (block != null) blocks.add(block)
        }
        // De-duplicate consecutive identical blocks (menus often repeat).
        return blocks.distinctBy { it.text }
    }

    fun stripTags(html: String): String {
        var out = Regex("""<br\s*/?>""", RegexOption.IGNORE_CASE).replace(html, "\n")
        out = Regex("""</(p|div|li|tr|h[1-6])>""", RegexOption.IGNORE_CASE).replace(out, "\n")
        out = Regex("""<[^>]+>""").replace(out, " ")
        return out
    }

    fun decodeEntities(s: String): String {
        var out = s
        out = out.replace("&nbsp;", " ")
        out = out.replace("&amp;", "&")
        out = out.replace("&lt;", "<")
        out = out.replace("&gt;", ">")
        out = out.replace("&quot;", "\"")
        out = out.replace("&#39;", "'")
        out = out.replace("&apos;", "'")
        out = out.replace("&hellip;", "…")
        out = out.replace("&mdash;", "—")
        out = out.replace("&ndash;", "–")
        out = Regex("""&#(\d+);""").replace(out) {
            it.groupValues[1].toIntOrNull()?.let { c -> runCatching { c.toChar().toString() }.getOrDefault(it.value) } ?: it.value
        }
        out = Regex("""&#x([0-9a-fA-F]+);""").replace(out) {
            it.groupValues[1].toIntOrNull(16)?.let { c -> c.toChar().toString() } ?: it.value
        }
        return out
    }

    /** Reading-time estimate for arbitrary text (also used for saved pages). */
    fun readingMinutesFor(text: String): Int {
        val words = text.split(Regex("""\s+""")).count { it.isNotBlank() }
        return if (words == 0) 0 else maxOf(1, (words + 199) / 200)
    }
}
