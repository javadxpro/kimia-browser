package org.kimia.browser.core.translate

import org.kimia.browser.core.json.Json
import org.kimia.browser.core.json.JsonObject
import org.kimia.browser.core.search.SearchEngines

/**
 * Provider-independent translation layer.
 *
 * KIMIA ships no bundled translation model. Translation requires an internet
 * connection and a provider; the UI always states this. Two providers are
 * supported out of the box:
 *  - MyMemory (free public API, no key required for low volume)
 *  - LibreTranslate (self-hostable; endpoint is user-configurable)
 *
 * URL building and response parsing live here (pure Kotlin, unit-tested);
 * the Android layer performs the actual HTTP call. Additional providers can
 * be added by implementing [TranslationProvider].
 */
object Languages {
    data class Lang(val code: String, val englishName: String, val nativeName: String)

    val SUPPORTED = listOf(
        Lang("en", "English", "English"),
        Lang("fa", "Persian", "فارسی"),
        Lang("ar", "Arabic", "العربية"),
        Lang("tr", "Turkish", "Türkçe"),
        Lang("ur", "Urdu", "اردو"),
        Lang("ps", "Pashto", "پښتو"),
        Lang("ku", "Kurdish", "Kurdî"),
        Lang("az", "Azerbaijani", "Azərbaycan"),
        Lang("ru", "Russian", "Русский"),
        Lang("uk", "Ukrainian", "Українська"),
        Lang("de", "German", "Deutsch"),
        Lang("fr", "French", "Français"),
        Lang("es", "Spanish", "Español"),
        Lang("it", "Italian", "Italiano"),
        Lang("pt", "Portuguese", "Português"),
        Lang("nl", "Dutch", "Nederlands"),
        Lang("pl", "Polish", "Polski"),
        Lang("sv", "Swedish", "Svenska"),
        Lang("no", "Norwegian", "Norsk"),
        Lang("da", "Danish", "Dansk"),
        Lang("fi", "Finnish", "Suomi"),
        Lang("el", "Greek", "Ελληνικά"),
        Lang("he", "Hebrew", "עברית"),
        Lang("hi", "Hindi", "हिन्दी"),
        Lang("bn", "Bengali", "বাংলা"),
        Lang("zh-CN", "Chinese (Simplified)", "简体中文"),
        Lang("ja", "Japanese", "日本語"),
        Lang("ko", "Korean", "한국어"),
        Lang("id", "Indonesian", "Bahasa Indonesia"),
        Lang("ms", "Malay", "Bahasa Melayu"),
        Lang("th", "Thai", "ไทย"),
        Lang("vi", "Vietnamese", "Tiếng Việt"),
        Lang("kk", "Kazakh", "Қазақша"),
        Lang("uz", "Uzbek", "Oʻzbek"),
        Lang("tg", "Tajik", "Тоҷикӣ")
    )

    fun byCode(code: String): Lang? = SUPPORTED.firstOrNull { it.code.equals(code, ignoreCase = true) }
    fun nameOf(code: String): String = byCode(code)?.englishName ?: code
}

/** Heuristic source-language detection based on script ranges + stopwords. */
object LanguageDetector {

    fun detect(text: String): String {
        val sample = text.take(4000)
        if (sample.isBlank()) return "en"
        val counts = HashMap<String, Int>()
        for (c in sample) {
            when {
                c in '\u0600'..'\u06FF' -> { counts["ar"] = (counts["ar"] ?: 0) + 1; if (c in "چپژگ" || c in "ی") counts["fa"] = (counts["fa"] ?: 0) + 1 }
                c in '\u0750'..'\u077F' || c in '\u08A0'..'\u08FF' -> counts["ar"] = (counts["ar"] ?: 0) + 1
                c in '\u0590'..'\u05FF' -> counts["he"] = (counts["he"] ?: 0) + 1
                c in '\u0400'..'\u04FF' -> counts["ru"] = (counts["ru"] ?: 0) + 1
                c in '\u0370'..'\u03FF' -> counts["el"] = (counts["el"] ?: 0) + 1
                c in '\u4E00'..'\u9FFF' -> counts["zh-CN"] = (counts["zh-CN"] ?: 0) + 1
                c in '\u3040'..'\u30FF' -> counts["ja"] = (counts["ja"] ?: 0) + 1
                c in '\uAC00'..'\uD7AF' || c in '\u1100'..'\u11FF' -> counts["ko"] = (counts["ko"] ?: 0) + 1
                c in '\u0900'..'\u097F' -> counts["hi"] = (counts["hi"] ?: 0) + 1
                c in '\u0E00'..'\u0E7F' -> counts["th"] = (counts["th"] ?: 0) + 1
            }
        }
        val scriptBest = counts.maxByOrNull { it.value }?.let { if (it.value >= 3) it.key else null }
        if (scriptBest != null) {
            // Arabic script: prefer Persian when Persian-specific letters dominate.
            if (scriptBest == "ar" && (counts["fa"] ?: 0) >= 2) return "fa"
            if (scriptBest == "ar") {
                // Persian common words vs Arabic common words.
                val faWords = listOf("است", "را", "که", "این", "برای", "می‌شود", "های", "باشد")
                val arWords = listOf("هذا", "التي", "على", "إلى", "كان", "مع", "ما")
                val faScore = faWords.count { sample.contains(it) }
                val arScore = arWords.count { sample.contains(it) }
                return if (faScore > arScore) "fa" else "ar"
            }
            return scriptBest
        }
        val words = sample.lowercase().split(Regex("""[^a-zà-ÿ']+""")).filter { it.isNotBlank() }
        if (words.isEmpty()) return "en"
        val scores = mutableMapOf<String, Int>()
        fun score(lang: String, vararg stopwords: String) {
            scores[lang] = words.count { it in stopwords }
        }
        score("en", "the", "and", "of", "to", "in", "is", "you", "that", "it", "he", "was", "for", "on", "are", "as", "with", "they", "be", "at", "one")
        score("de", "der", "die", "und", "den", "von", "ist", "das", "mit", "sich", "des", "auf", "für", "ist", "im", "dem", "nicht", "ein", "eine", "als", "auch")
        score("fr", "les", "des", "est", "dans", "que", "pour", "une", "sur", "avec", "pas", "plus", "par", "au", "aux", "être")
        score("es", "los", "las", "del", "una", "con", "para", "por", "que", "es", "en", "un", "se", "su", "al", "lo")
        score("tr", "bir", "ve", "bu", "da", "de", "için", "çok", "ile", "olarak", "en", "gibi")
        score("fa", "است", "را", "که") // latin transliteration only; Arabic script handled above
        val best = scores.maxByOrNull { it.value }
        return if (best != null && best.value >= 2) best.key else "en"
    }
}

interface TranslationProvider {
    val id: String
    val displayName: String
    val requiresInternet: Boolean get() = true
    /** Builds the request URL (GET providers) or returns null (POST providers). */
    fun buildGetUrl(text: String, from: String, to: String): String?
    /** Parses a provider response body. Null when parsing fails. */
    fun parseResponse(body: String): String?
}

object TranslationProviders {

    val MY_MEMORY = object : TranslationProvider {
        override val id = "mymemory"
        override val displayName = "MyMemory"
        override fun buildGetUrl(text: String, from: String, to: String): String =
            "https://api.mymemory.translated.net/get?q=${SearchEngines.encodeQuery(text)}&langpair=${from}|${to}"
        override fun parseResponse(body: String): String? {
            val root = Json.parse(body) as? JsonObject ?: return null
            val data = root.getObject("responseData") ?: return null
            return data.getString("translatedText")?.takeIf { it.isNotBlank() }
        }
    }

    fun libreTranslate(endpoint: String) = object : TranslationProvider {
        override val id = "libretranslate"
        override val displayName = "LibreTranslate"
        override fun buildGetUrl(text: String, from: String, to: String): String? = null // POST form
        override fun parseResponse(body: String): String? {
            val root = Json.parse(body) as? JsonObject ?: return null
            return root.getString("translatedText")?.takeIf { it.isNotBlank() }
        }
        fun endpointUrl(): String = endpoint.trim().trimEnd('/') + "/translate"
        fun formBody(text: String, from: String, to: String): String =
            "q=${SearchEngines.encodeQuery(text)}&source=${from}&target=${to}&format=text"
    }

    fun byId(id: String, libreEndpoint: String = "https://libretranslate.com"): TranslationProvider =
        when (id) {
            "libretranslate" -> libreTranslate(libreEndpoint)
            else -> MY_MEMORY
        }

    val ALL_IDS = listOf("mymemory" to "MyMemory", "libretranslate" to "LibreTranslate")

    /** True when the pair can be translated (different languages, non-empty text). */
    fun canTranslate(text: String, from: String, to: String): Boolean =
        text.isNotBlank() && !from.equals(to, ignoreCase = true)
}
