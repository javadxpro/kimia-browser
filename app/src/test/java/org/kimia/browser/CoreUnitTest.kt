package org.kimia.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.kimia.browser.core.backup.BackupManager
import org.kimia.browser.core.blocker.BlockerEngine
import org.kimia.browser.core.bookmarks.BookmarkTree
import org.kimia.browser.core.download.DownloadCore
import org.kimia.browser.core.history.HistoryStats
import org.kimia.browser.core.model.Bookmark
import org.kimia.browser.core.model.CustomSearchEngineRecord
import org.kimia.browser.core.model.DownloadRecord
import org.kimia.browser.core.model.HistoryEntry
import org.kimia.browser.core.qr.QrUtils
import org.kimia.browser.core.reader.ReaderExtractor
import org.kimia.browser.core.search.SearchEngines
import org.kimia.browser.core.settings.BrowserSettings
import org.kimia.browser.core.tabs.TabManager
import org.kimia.browser.core.translate.LanguageDetector
import org.kimia.browser.core.translate.TranslationProviders
import org.kimia.browser.core.url.UrlUtils

/** JVM unit tests for the pure-Kotlin browser core (see also tests/CoreTests.kt). */
class CoreUnitTest {

    @Test fun urlInterpretation() {
        assertEquals("https://example.com",
            (UrlUtils.interpretInput("example.com") as UrlUtils.InputInterpretation.Url).url)
        assertTrue(UrlUtils.interpretInput("kotlin compose") is UrlUtils.InputInterpretation.Search)
        // With the native core loaded, normalize() canonicalizes
        // via WHATWG serialization ("https://example.com/"); the
        // Kotlin fallback keeps the bare form.
        val upgraded = (UrlUtils.interpretInput("http://example.com", true) as UrlUtils.InputInterpretation.Url).url
        assertTrue(upgraded == "https://example.com" || upgraded == "https://example.com/")
        assertTrue(UrlUtils.interpretInput("javascript:alert(1)") is UrlUtils.InputInterpretation.Unsafe)
    }

    @Test fun urlHelpers() {
        assertEquals("example.com", UrlUtils.hostOf("https://user@Example.COM:8080/a"))
        assertEquals("bbc.co.uk", UrlUtils.registrableDomain("www.bbc.co.uk"))
        assertTrue(UrlUtils.isSameSite("https://a.example.com", "https://b.example.com"))
        assertFalse(UrlUtils.isSameSite("https://example.com", "https://example.org"))
        assertEquals("https://x.com/?a=1&b=2", UrlUtils.stripTrackingParams("https://x.com/?a=1&utm_source=y&b=2"))
        // Relative resolution against the current page.
        assertEquals("https://example.com/a/next", UrlUtils.resolve("https://example.com/a/b", "next"))
        assertEquals("https://example.com/root", UrlUtils.resolve("https://example.com/a/b", "/root"))
        assertEquals("https://other.com/x", UrlUtils.resolve("https://example.com/a", "//other.com/x"))
        assertEquals("https://example.com/a/b#frag", UrlUtils.resolve("https://example.com/a/b", "#frag"))
        assertEquals("https://abs.com/y", UrlUtils.resolve("https://example.com/a", "https://abs.com/y"))
        assertEquals("/rel", UrlUtils.resolve(null, "/rel"))
        assertNull(UrlUtils.resolve("https://example.com/", "  "))
        // Canonical storage keys: cosmetic differences collapse.
        assertEquals("https://example.com/Path", UrlUtils.canonical("https://Example.COM/Path/"))
        assertEquals("https://example.com/Path", UrlUtils.canonical("HTTPS://example.com/Path"))
        assertEquals(UrlUtils.canonical("https://example.com/a"), UrlUtils.canonical("https://EXAMPLE.com/a/"))
        // Query/fragment trailing slashes are significant and kept;
        // only the path loses trailing slashes.
        assertEquals("https://example.com?next=/", UrlUtils.canonical("https://example.com/?next=/"))
        assertEquals("https://example.com/a#Sec", UrlUtils.canonical("https://example.com/a#Sec"))
        // Userinfo case is preserved; only the host lowercases.
        assertEquals("https://User@example.com:8080/a", UrlUtils.canonical("https://User@EXAMPLE.com:8080/a/"))
        assertEquals("https://[2001:db8::1]:8080/a", UrlUtils.canonical("https://[2001:DB8::1]:8080/a/"))
    }

    @Test fun searchEnginesAndSuggestions() {
        assertEquals("https://www.google.com/search?q=kotlin+android",
            SearchEngines.GOOGLE.searchUrl("kotlin android"))
        assertEquals(listOf("a", "b"), SearchEngines.parseSuggestions("google", """["q",["a","b"]]"""))
        assertNull(SearchEngines.validateTemplate("https://x.com/?q={query}"))
        assertNotNull(SearchEngines.validateTemplate("https://x.com/search"))
    }

    @Test fun tabLifecycleAndSession() {
        val tm = TabManager()
        val t1 = tm.createTab(url = "https://example.com", title = "Example")
        val t2 = tm.createTab(url = "https://kotlinlang.org", title = "Kotlin")
        val group = tm.createGroup("Work")
        assertTrue(tm.moveTabToGroup(t1.id, group.id))
        assertTrue(tm.setPinned(t1.id, true))
        tm.duplicateTab(t2.id)
        assertEquals(3, tm.tabs.size)
        tm.closeTab(t2.id)
        assertEquals("https://kotlinlang.org", tm.reopenClosedTab()?.url)
        val priv = tm.createTab(url = "https://secret.example", isPrivate = true)
        tm.closeTab(priv.id)
        assertTrue(tm.closedTabs.none { it.url.contains("secret") })
        val session = tm.serializeSession()
        assertFalse(session.contains("secret"))
        val restored = TabManager()
        assertTrue(restored.restoreSession(session))
        assertEquals(3, restored.tabs.size)
        assertEquals("Work", restored.groups.first().name)
    }

    @Test fun bookmarksHtmlRoundTrip() {
        val folder = Bookmark(id = 10, title = "Dev", isFolder = true)
        val bm = Bookmark(id = 11, title = "Kotlin", url = "https://kotlinlang.org", parentId = 10)
        val html = BookmarkTree.exportHtml(listOf(folder, bm))
        val imported = BookmarkTree.importHtml(html)
        assertTrue(imported.any { it.url == "https://kotlinlang.org" && it.title == "Kotlin" })
        assertTrue(imported.any { it.isFolder && it.title == "Dev" })
    }

    @Test fun historyStats() {
        val now = System.currentTimeMillis()
        val entries = listOf(
            HistoryEntry(url = "https://a.com", title = "A", visitTime = now, visitCount = 3, lastVisitTime = now),
            HistoryEntry(url = "https://b.com", title = "B", visitTime = now - 86_400_000L, visitCount = 1, lastVisitTime = now - 86_400_000L)
        )
        val stats = HistoryStats.compute(entries)
        assertEquals(4L, stats.totalVisits)
        assertEquals(2, stats.uniqueSites)
        assertEquals("Today", HistoryStats.groupByDay(entries, now).first().label)
    }

    @Test fun blockerConcurrentAccess() {
        // Regression: shouldInterceptRequest runs on Chromium background
        // threads while the UI thread mutates rules/stats. Unsynchronized
        // HashMap/HashSet access crashed with ConcurrentModificationException
        // (and WebView.getUrl() off the main thread crashed separately).
        val engine = BlockerEngine()
        val errors = java.util.Collections.synchronizedList(mutableListOf<Throwable>())
        val threads = (1..4).map { tid ->
            Thread {
                try {
                    repeat(3000) { i ->
                        engine.decide("https://ads$tid-${i % 50}.doubleclick.net/x", "https://example.com/")
                        engine.decide("https://sub.example.com/a$i", "https://example.com/")
                        if (i % 500 == 0) {
                            engine.setGlobalAllowlist(listOf("example.com"))
                            engine.loadFilterList("t$tid", "||mut$tid.example.com^\n@@||ok.example.com^\n")
                            engine.addCustomRule("||c$tid.example.com^")
                            engine.resetStats()
                            engine.exportPerHostCounts()
                            engine.topBlockedHosts(5)
                            engine.ruleCounts()
                            engine.customRules()
                        }
                    }
                } catch (e: Throwable) {
                    errors.add(e)
                }
            }
        }
        threads.forEach { it.start() }
        threads.forEach { it.join(30_000) }
        assertTrue("no thread should still be running", threads.none { it.isAlive })
        assertTrue("concurrent blocker access failed: $errors", errors.isEmpty())
    }

    @Test fun blockerDecisions() {
        val blocker = BlockerEngine()
        assertTrue(blocker.decide("https://pagead2.googlesyndication.com/a.js", "https://news.site/").blocked)
        assertTrue(blocker.decide("https://www.google-analytics.com/collect", "https://news.site/").blocked)
        assertFalse(blocker.decide("https://news.site/app.js", "https://news.site/").blocked)
        blocker.setSiteAllowlisted("news.site", true)
        assertFalse(blocker.decide("https://www.google-analytics.com/collect", "https://news.site/").blocked)
    }

    @Test fun readerExtraction() {
        val html = """<html><head><title>T</title></head><body><nav>MENU</nav>
            <article><h1>T</h1><p>${"Long readable paragraph text for extraction purposes here. ".repeat(4)}</p>
            <p>${"Another substantial paragraph with enough text to use. ".repeat(4)}</p></article></body></html>"""
        val extraction = ReaderExtractor.extract(html, "https://example.com/a")
        assertEquals("T", extraction.title)
        assertTrue(extraction.isUsable)
        assertFalse(extraction.plainText.contains("MENU"))
    }

    @Test fun languageDetection() {
        assertEquals("en", LanguageDetector.detect("The quick brown fox jumps over the lazy dog and runs"))
        assertEquals("fa", LanguageDetector.detect("این یک متن فارسی برای آزمایش تشخیص زبان است"))
        assertEquals("ru", LanguageDetector.detect("Это русский текст для проверки определения языка"))
        assertEquals("سلام دنیا", TranslationProviders.MY_MEMORY.parseResponse("""{"responseData":{"translatedText":"سلام دنیا"}}"""))
    }

    @Test fun settingsAndBackupRoundTrip() {
        val s = BrowserSettings().copy(themeMode = "DARK", defaultFontSizeSp = 20)
        val restored = BrowserSettings.fromJson(s.toJson())
        assertEquals("DARK", restored?.themeMode)
        assertEquals(20, restored?.defaultFontSizeSp)
        assertNull(BrowserSettings.fromJson("{nope"))

        val json = BackupManager.export(
            BackupManager.ExportData(
                settings = s,
                bookmarks = listOf(Bookmark(title = "K", url = "https://kotlinlang.org")),
                customEngines = listOf(CustomSearchEngineRecord(id = "mine", name = "Mine", searchTemplate = "https://x.com/?q={query}"))
            ),
            appVersion = "1.0.0"
        )
        val (data, error) = BackupManager.import(json)
        assertNull(error)
        assertEquals(1, data?.bookmarks?.size)
        assertEquals("DARK", data?.settings?.themeMode)
        assertEquals(1, data?.customEngines?.size)
    }

    @Test fun qrClassification() {
        assertTrue(QrUtils.classify("https://example.com") is QrUtils.Payload.Url)
        assertTrue(QrUtils.classify("tel:+123") is QrUtils.Payload.Phone)
        val wifi = QrUtils.classify("WIFI:T:WPA;S:Home;P:secret;;") as QrUtils.Payload.Wifi
        assertEquals("Home", wifi.ssid)
        assertEquals("secret", wifi.password)
        assertNull(QrUtils.qrContentForUrl("javascript:alert(1)"))
    }

    @Test fun downloadCore() {
        assertEquals("report.pdf", DownloadCore.fileNameFrom("https://x.com/f/report.pdf?dl=1", null))
        assertEquals("a (2).pdf", DownloadCore.dedupeFileName("a.pdf", setOf("a.pdf", "a (1).pdf")))
        assertEquals("application/pdf", DownloadCore.mimeTypeFromExtension("x.PDF"))
        assertEquals(25, DownloadCore.progressPercent(DownloadRecord(totalBytes = 200, downloadedBytes = 50)))
        assertEquals(-1, DownloadCore.progressPercent(DownloadRecord(totalBytes = -1)))
    }
}
