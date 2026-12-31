package org.kimia.browser.tests

import org.kimia.browser.core.backup.BackupManager
import org.kimia.browser.core.blocker.BlockerEngine
import org.kimia.browser.core.bookmarks.BookmarkTree
import org.kimia.browser.core.download.DownloadCore
import org.kimia.browser.core.history.HistoryStats
import org.kimia.browser.core.json.Json
import org.kimia.browser.core.json.JsonObject
import org.kimia.browser.core.model.Bookmark
import org.kimia.browser.core.model.CustomSearchEngineRecord
import org.kimia.browser.core.model.DownloadRecord
import org.kimia.browser.core.model.HistoryEntry
import org.kimia.browser.core.qr.QrUtils
import org.kimia.browser.core.reader.ReaderExtractor
import org.kimia.browser.core.search.SearchEngine
import org.kimia.browser.core.search.SearchEngines
import org.kimia.browser.core.settings.BrowserSettings
import org.kimia.browser.core.tabs.TabManager
import org.kimia.browser.core.translate.LanguageDetector
import org.kimia.browser.core.translate.TranslationProviders
import org.kimia.browser.core.url.UrlUtils

private var passed = 0
private var failed = 0

private fun check(name: String, condition: Boolean) {
    if (condition) { passed++; println("PASS  $name") }
    else { failed++; println("FAIL  $name") }
}
private fun <T> checkEq(name: String, actual: T, expected: T) {
    check("$name (expected=$expected actual=$actual)", actual == expected)
}

fun main() {
    // ---- URL parsing
    checkEq("interpret domain", (UrlUtils.interpretInput("example.com") as? UrlUtils.InputInterpretation.Url)?.url, "https://example.com")
    check("interpret search", UrlUtils.interpretInput("kotlin compose tutorial") is UrlUtils.InputInterpretation.Search)
    checkEq("https upgrade", (UrlUtils.interpretInput("http://example.com", upgradeToHttps = true) as? UrlUtils.InputInterpretation.Url)?.url, "https://example.com")
    check("unsafe javascript", UrlUtils.interpretInput("javascript:alert(1)") is UrlUtils.InputInterpretation.Unsafe)
    check("unsafe intent", UrlUtils.interpretInput("intent://x#Intent") is UrlUtils.InputInterpretation.Unsafe)
    checkEq("hostOf", UrlUtils.hostOf("https://user@Example.COM:8080/a?b=1"), "example.com")
    checkEq("registrable co.uk", UrlUtils.registrableDomain("www.bbc.co.uk"), "bbc.co.uk")
    checkEq("registrable plain", UrlUtils.registrableDomain("sub.example.com"), "example.com")
    check("same site", UrlUtils.isSameSite("https://a.example.com", "https://b.example.com"))
    check("different site", !UrlUtils.isSameSite("https://example.com", "https://example.org"))
    checkEq("strip tracking", UrlUtils.stripTrackingParams("https://x.com/?a=1&utm_source=y&b=2"), "https://x.com/?a=1&b=2")
    check("localhost domain", UrlUtils.looksLikeDomain("localhost:8080/path"))
    checkEq("origin", UrlUtils.originOf("https://example.com:8443/a"), "https://example.com:8443")
    checkEq("favicon", UrlUtils.faviconUrl("https://example.com/page"), "https://www.google.com/s2/favicons?domain=example.com&sz=64")

    // ---- JSON
    val obj = JsonObject().put("a", "x").put("n", 42L).put("b", true)
    val roundTrip = Json.parse(Json.stringify(obj)) as JsonObject
    checkEq("json string", roundTrip.getString("a"), "x")
    checkEq("json long", roundTrip.getLong("n"), 42L)
    check("json bad throws", runCatching { Json.parse("{bad") }.isFailure)

    // ---- Search engines
    checkEq("search url", SearchEngines.GOOGLE.searchUrl("kotlin android"), "https://www.google.com/search?q=kotlin+android")
    checkEq("suggestions google", SearchEngines.parseSuggestions("google", """["q",["a","b"]]"""), listOf("a", "b"))
    checkEq("suggestions ddg", SearchEngines.parseSuggestions("duckduckgo", """["a","b"]"""), listOf("a", "b"))
    check("validate ok", SearchEngines.validateTemplate("https://x.com/?q={query}") == null)
    check("validate missing placeholder", SearchEngines.validateTemplate("https://x.com/search") != null)

    // ---- Tabs
    val tm = TabManager()
    val t1 = tm.createTab(url = "https://example.com", title = "Example")
    val t2 = tm.createTab(url = "https://kotlinlang.org", title = "Kotlin")
    checkEq("tab count", tm.tabs.size, 2)
    checkEq("selected is t2", tm.selectedTabId, t2.id)
    val g = tm.createGroup("Work")
    check("move to group", tm.moveTabToGroup(t1.id, g.id))
    checkEq("group size", tm.tabsInGroup(g.id).size, 1)
    check("pin", tm.setPinned(t1.id, true))
    val dup = tm.duplicateTab(t2.id)
    check("duplicate creates", dup != null && tm.tabs.size == 3)
    tm.closeTab(t2.id)
    checkEq("after close", tm.tabs.size, 2)
    val reopened = tm.reopenClosedTab()
    checkEq("reopen url", reopened?.url, "https://kotlinlang.org")
    // private tabs never in closed history
    val priv = tm.createTab(url = "https://secret.example", isPrivate = true)
    tm.closeTab(priv.id)
    check("private not remembered", tm.closedTabs.none { it.url.contains("secret") })
    checkEq("tab search", tm.searchTabs("example").size, 1)
    // session round trip (private excluded)
    val session = tm.serializeSession()
    check("session excludes private", !session.contains("secret"))
    val tm2 = TabManager()
    check("restore session", tm2.restoreSession(session))
    checkEq("restored count", tm2.tabs.size, 3)
    checkEq("restored group name", tm2.groups.firstOrNull()?.name, "Work")
    check("restored selected suspended=false", tm2.selectedTab?.isSuspended == false)

    // ---- Bookmarks
    val root = Bookmark(id = 10, title = "Dev", isFolder = true)
    val bm = Bookmark(id = 11, title = "Kotlin", url = "https://kotlinlang.org", parentId = 10)
    val tree = BookmarkTree.buildTree(listOf(root, bm))
    checkEq("tree children", tree.children.size, 1)
    checkEq("tree search", BookmarkTree.search(listOf(root, bm), "kot").size, 1)
    val html = BookmarkTree.exportHtml(listOf(root, bm))
    check("export html contains link", html.contains("https://kotlinlang.org"))
    val imported = BookmarkTree.importHtml(html)
    check("import html roundtrip", imported.any { it.url == "https://kotlinlang.org" && it.title == "Kotlin" })
    check("import folder", imported.any { it.isFolder && it.title == "Dev" })
    val net = BookmarkTree.importHtml("<DL><p><DT><H3 ADD_DATE=\"1700000000\">Folder</H3><DL><p><DT><A HREF=\"https://example.com\" ADD_DATE=\"1700000000\">Ex</A></DL><p></DL>")
    checkEq("netscape import count", net.size, 2)

    // ---- History stats
    val now = System.currentTimeMillis()
    val entries = listOf(
        HistoryEntry(url = "https://a.com", title = "A", visitTime = now, visitCount = 3, lastVisitTime = now),
        HistoryEntry(url = "https://b.com", title = "B", visitTime = now - 86400000L, visitCount = 1, lastVisitTime = now - 86400000L)
    )
    val stats = HistoryStats.compute(entries)
    checkEq("history total visits", stats.totalVisits, 4L)
    checkEq("history unique sites", stats.uniqueSites, 2)
    val groups = HistoryStats.groupByDay(entries, now)
    checkEq("history group0 is Today", groups.first().label, "Today")
    checkEq("cutoff all", HistoryStats.cutoffFor(HistoryStats.ClearRange.ALL, now), 0L)

    // ---- Blocker
    val blocker = BlockerEngine()
    check("block ad", blocker.decide("https://pagead2.googlesyndication.com/ads.js", "https://news.site/").blocked)
    check("block tracker", blocker.decide("https://www.google-analytics.com/collect", "https://news.site/").blocked)
    check("allow normal", !blocker.decide("https://news.site/app.js", "https://news.site/").blocked)
    check("subdomain block", blocker.decide("https://sub.doubleclick.net/x", "https://news.site/").blocked)
    blocker.setSiteAllowlisted("news.site", true)
    check("site allowlist", !blocker.decide("https://www.google-analytics.com/collect", "https://news.site/").blocked)
    blocker.setSiteAllowlisted("news.site", false)
    // Concurrent-access regression (Chromium calls decide() off the main thread)
    run {
        val errors = java.util.Collections.synchronizedList(mutableListOf<Throwable>())
        val threads = (1..4).map { tid ->
            Thread {
                try {
                    repeat(3000) { i ->
                        blocker.decide("https://ads$tid-${i % 50}.doubleclick.net/x", "https://example.com/")
                        blocker.decide("https://sub.example.com/a$i", "https://example.com/")
                        if (i % 500 == 0) {
                            blocker.setGlobalAllowlist(listOf("example.com"))
                            blocker.loadFilterList("t$tid", "||mut$tid.example.com^")
                            blocker.resetStats()
                            blocker.exportPerHostCounts()
                            blocker.topBlockedHosts(5)
                            blocker.ruleCounts()
                        }
                    }
                } catch (e: Throwable) { errors.add(e) }
            }
        }
        threads.forEach { it.start() }
        threads.forEach { it.join(30_000) }
        check("blocker concurrent access safe (${errors.size} errors)", errors.isEmpty() && threads.none { it.isAlive })
        blocker.setGlobalAllowlist(emptyList())
        blocker.setSiteAllowlisted("news.site", false)
    }
    blocker.addCustomRule("||annoying.example^")
    check("custom rule", blocker.decide("https://annoying.example/banner", "https://news.site/").blocked)
    checkEq("filter list load", blocker.loadFilterList("test", "||ads.example.com^\n! comment\n@@||good.example^\nplain.example.org"), 3)

    // ---- Reader
    val articleHtml = """
        <html><head><title>My Article</title></head><body>
        <nav>Menu Home About</nav><script>var x=1;</script>
        <article><h1>My Article</h1>
        <p>${"This is a long paragraph of meaningful article content that readers actually want to read. ".repeat(3)}</p>
        <p>${"Another substantial paragraph with enough text to be considered real content by the extractor. ".repeat(3)}</p>
        <h2>Section Two</h2><p>${"Final paragraph making the extraction comfortably usable for reading mode tests today. ".repeat(3)}</p>
        </article><footer>Copyright</footer></body></html>
    """.trimIndent()
    val extraction = ReaderExtractor.extract(articleHtml, "https://example.com/a")
    checkEq("reader title", extraction.title, "My Article")
    check("reader usable", extraction.isUsable)
    check("reader excludes nav text", !extraction.plainText.contains("Menu Home"))
    checkEq("reader minutes", extraction.readingMinutes, ReaderExtractor.readingMinutesFor(extraction.plainText))

    // ---- Translation / language detection
    checkEq("detect english", LanguageDetector.detect("The quick brown fox jumps over the lazy dog and runs to the forest"), "en")
    checkEq("detect persian script", LanguageDetector.detect("این یک متن فارسی برای آزمایش تشخیص زبان است که باید درست تشخیص داده شود"), "fa")
    checkEq("detect russian", LanguageDetector.detect("Это русский текст для проверки определения языка документа"), "ru")
    checkEq("detect chinese", LanguageDetector.detect("这是一个用于测试语言检测的中文文本"), "zh-CN")
    val mm = TranslationProviders.MY_MEMORY.buildGetUrl("hello world", "en", "fa")
    check("mymemory url", mm != null && mm.contains("langpair=en%7Cfa") || (mm != null && mm.contains("langpair=en|fa")))
    checkEq("mymemory parse", TranslationProviders.MY_MEMORY.parseResponse("""{"responseData":{"translatedText":"سلام دنیا"}}"""), "سلام دنیا")
    check("canTranslate same lang false", !TranslationProviders.canTranslate("hi", "en", "en"))

    // ---- Settings
    val s = BrowserSettings()
    s.themeMode = "DARK"; s.defaultFontSizeSp = 20; s.homepageBackgroundUri = "content://img/1"
    val s2 = BrowserSettings.fromJson(s.toJson())
    checkEq("settings theme roundtrip", s2?.themeMode, "DARK")
    checkEq("settings font roundtrip", s2?.defaultFontSizeSp, 20)
    checkEq("settings nullable uri", s2?.homepageBackgroundUri, "content://img/1")
    checkEq("settings default engine", BrowserSettings.DEFAULT.defaultSearchEngineId, "duckduckgo")
    check("settings malformed null", BrowserSettings.fromJson("{nope") == null)

    // ---- Backup
    val backupJson = BackupManager.export(
        BackupManager.ExportData(
            settings = s,
            bookmarks = listOf(bm),
            history = entries,
            customEngines = listOf(CustomSearchEngineRecord(id = "mine", name = "Mine", searchTemplate = "https://x.com/?q={query}")),
            tabGroups = listOf(g)
        ), appVersion = "1.0.0"
    )
    val (importedData, error) = BackupManager.import(backupJson)
    check("backup import ok ($error)", importedData != null)
    checkEq("backup bookmarks", importedData?.bookmarks?.size, 1)
    checkEq("backup settings theme", importedData?.settings?.themeMode, "DARK")
    checkEq("backup engines", importedData?.customEngines?.size, 1)
    check("backup wrong format", BackupManager.import("""{"format":"other"}""").first == null)

    // ---- QR utils
    check("qr url", QrUtils.classify("https://example.com") is QrUtils.Payload.Url)
    check("qr domain", QrUtils.classify("example.com/path") is QrUtils.Payload.Url)
    check("qr phone", QrUtils.classify("tel:+123") is QrUtils.Payload.Phone)
    val wifi = QrUtils.classify("WIFI:T:WPA;S:Home;P:secret;;")
    check("qr wifi", wifi is QrUtils.Payload.Wifi && wifi.ssid == "Home" && wifi.password == "secret")
    val wifiGen = QrUtils.qrContentForWifi("Home", "WPA", "secret")
    check("qr wifi roundtrip", wifiGen != null && (QrUtils.classify(wifiGen) as? QrUtils.Payload.Wifi)?.password == "secret")
    check("qr geo", QrUtils.classify("geo:35.7,51.4") is QrUtils.Payload.Geo)
    checkEq("qr content url", QrUtils.qrContentForUrl("example.com"), "https://example.com")
    check("qr content unsafe null", QrUtils.qrContentForUrl("javascript:alert(1)") == null)

    // ---- Downloads core
    checkEq("dl filename url", DownloadCore.fileNameFrom("https://x.com/files/report.pdf?dl=1", null), "report.pdf")
    checkEq("dl filename suggestion", DownloadCore.fileNameFrom("https://x.com/a", "my file.zip"), "my file.zip")
    checkEq("dl dedupe", DownloadCore.dedupeFileName("a.pdf", setOf("a.pdf", "a (1).pdf")), "a (2).pdf")
    checkEq("dl mime pdf", DownloadCore.mimeTypeFromExtension("x.PDF"), "application/pdf")
    checkEq("dl progress", DownloadCore.progressPercent(DownloadRecord(totalBytes = 200, downloadedBytes = 50)), 25)
    checkEq("dl progress unknown", DownloadCore.progressPercent(DownloadRecord(totalBytes = -1)), -1)

    println("\n=== ${passed + failed} tests: $passed passed, $failed failed ===")
    if (failed > 0) kotlin.system.exitProcess(1)
}
