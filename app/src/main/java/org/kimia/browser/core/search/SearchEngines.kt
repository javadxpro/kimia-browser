package org.kimia.browser.core.search

/**
 * Search engine profiles with URL templates.
 *
 * A profile is fully described by URL templates, so users can add custom
 * engines (e.g. a self-hosted SearXNG instance) without code changes.
 */
data class SearchEngine(
    val id: String,
    val name: String,
    val searchTemplate: String,
    val suggestionsTemplate: String? = null,
    val imageSearchTemplate: String? = null,
    val homepageUrl: String? = null,
    val isCustom: Boolean = false
) {
    /** Builds a search URL for [query]. Returns null when the template is invalid. */
    fun searchUrl(query: String): String? = fillTemplate(searchTemplate, query)

    /** Builds a suggestions URL for [query], or null when the engine has none. */
    fun suggestionsUrl(query: String): String? = suggestionsTemplate?.let { fillTemplate(it, query) }

    /** Builds an image-search URL for [query], or null when unsupported. */
    fun imageSearchUrl(query: String): String? = imageSearchTemplate?.let { fillTemplate(it, query) }

    private fun fillTemplate(template: String, query: String): String? {
        if (!template.contains(QUERY_PLACEHOLDER)) return null
        return template.replace(QUERY_PLACEHOLDER, SearchEngines.encodeQuery(query))
    }

    companion object {
        const val QUERY_PLACEHOLDER = "{query}"
    }
}

object SearchEngines {

    val GOOGLE = SearchEngine(
        id = "google",
        name = "Google",
        searchTemplate = "https://www.google.com/search?q={query}",
        suggestionsTemplate = "https://suggestqueries.google.com/complete/search?client=firefox&q={query}",
        imageSearchTemplate = "https://www.google.com/searchbyimage?image_url={query}",
        homepageUrl = "https://www.google.com"
    )

    val BING = SearchEngine(
        id = "bing",
        name = "Bing",
        searchTemplate = "https://www.bing.com/search?q={query}",
        suggestionsTemplate = "https://api.bing.microsoft.com/qs?form=QBLH&q={query}",
        imageSearchTemplate = "https://www.bing.com/images/searchbyimage/upload?imgurl={query}",
        homepageUrl = "https://www.bing.com"
    )

    val DUCKDUCKGO = SearchEngine(
        id = "duckduckgo",
        name = "DuckDuckGo",
        searchTemplate = "https://duckduckgo.com/?q={query}",
        suggestionsTemplate = "https://ac.duckduckgo.com/ac/?q={query}&type=list",
        imageSearchTemplate = "https://duckduckgo.com/?q={query}&iar=images&iax=images&ia=images",
        homepageUrl = "https://duckduckgo.com"
    )

    val BRAVE = SearchEngine(
        id = "brave",
        name = "Brave Search",
        searchTemplate = "https://search.brave.com/search?q={query}",
        suggestionsTemplate = "https://search.brave.com/api/suggest?q={query}",
        imageSearchTemplate = "https://search.brave.com/images?q={query}",
        homepageUrl = "https://search.brave.com"
    )

    val YANDEX = SearchEngine(
        id = "yandex",
        name = "Yandex",
        searchTemplate = "https://yandex.com/search/?text={query}",
        imageSearchTemplate = "https://yandex.com/images/search?rpt=imageview&url={query}",
        homepageUrl = "https://yandex.com"
    )

    val STARTPAGE = SearchEngine(
        id = "startpage",
        name = "Startpage",
        searchTemplate = "https://www.startpage.com/sp/search?query={query}",
        homepageUrl = "https://www.startpage.com"
    )

    val MOJEEK = SearchEngine(
        id = "mojeek",
        name = "Mojeek",
        searchTemplate = "https://www.mojeek.com/search?q={query}",
        homepageUrl = "https://www.mojeek.com"
    )

    /** Built-in engines, in display order. */
    val BUILT_IN: List<SearchEngine> = listOf(GOOGLE, DUCKDUCKGO, BRAVE, BING, YANDEX, STARTPAGE, MOJEEK)

    fun byId(id: String, custom: List<SearchEngine> = emptyList()): SearchEngine? =
        (BUILT_IN + custom).firstOrNull { it.id == id }

    /** Parses a suggestions response body into plain suggestion strings. */
    fun parseSuggestions(engineId: String, body: String): List<String> {
        return try {
            when (engineId) {
                "google" -> parseGoogleSuggestions(body)
                "duckduckgo" -> parseDuckDuckGoSuggestions(body)
                "bing" -> parseBingSuggestions(body)
                "brave" -> parseBraveSuggestions(body)
                else -> emptyList()
            }
        } catch (e: Exception) {
            emptyList()
        }
    }

    // Google: ["query", ["s1","s2",...], ...]
    private fun parseGoogleSuggestions(body: String): List<String> {
        val root = org.kimia.browser.core.json.Json.parse(body) as? org.kimia.browser.core.json.JsonArray ?: return emptyList()
        if (root.items.size < 2) return emptyList()
        return (root.items[1] as? org.kimia.browser.core.json.JsonArray)?.strings() ?: emptyList()
    }

    // DuckDuckGo: ["s1","s2",...]
    private fun parseDuckDuckGoSuggestions(body: String): List<String> {
        val root = org.kimia.browser.core.json.Json.parse(body) as? org.kimia.browser.core.json.JsonArray ?: return emptyList()
        return root.strings()
    }

    // Bing: {"suggestions":[{"displayText":"..."}]}
    private fun parseBingSuggestions(body: String): List<String> {
        val root = org.kimia.browser.core.json.Json.parse(body) as? org.kimia.browser.core.json.JsonObject ?: return emptyList()
        val suggestions = root.getArray("suggestions") ?: return emptyList()
        return suggestions.mapNotNull { (it as? org.kimia.browser.core.json.JsonObject)?.getString("displayText") }
    }

    // Brave: {"q":"...","suggestions":["..."]}
    private fun parseBraveSuggestions(body: String): List<String> {
        val root = org.kimia.browser.core.json.Json.parse(body) as? org.kimia.browser.core.json.JsonObject ?: return emptyList()
        return root.getArray("suggestions")?.mapNotNull { (it as? org.kimia.browser.core.json.JsonString)?.value } ?: emptyList()
    }

    /** URL-encodes a query for use inside a URL template. */
    fun encodeQuery(query: String): String {
        val sb = StringBuilder()
        for (b in query.toByteArray(Charsets.UTF_8)) {
            val c = b.toInt() and 0xFF
            val ch = c.toChar()
            when {
                ch.isLetterOrDigit() || ch in "-_.~" -> sb.append(ch)
                ch == ' ' -> sb.append('+')
                else -> sb.append('%').append(String.format("%02X", c))
            }
        }
        return sb.toString()
    }

    /** Validates a custom engine template. Returns an error message or null when valid. */
    fun validateTemplate(template: String): String? {
        val t = template.trim()
        if (t.isEmpty()) return "Template is empty"
        if (!t.contains(SearchEngine.QUERY_PLACEHOLDER)) return "Template must contain {query}"
        if (!t.startsWith("https://", ignoreCase = true) && !t.startsWith("http://", ignoreCase = true)) {
            return "Template must start with http:// or https://"
        }
        return null
    }
}
