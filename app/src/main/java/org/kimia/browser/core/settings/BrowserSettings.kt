package org.kimia.browser.core.settings

import org.kimia.browser.core.json.Json
import org.kimia.browser.core.json.JsonBoolean
import org.kimia.browser.core.json.JsonNull
import org.kimia.browser.core.json.JsonNumber
import org.kimia.browser.core.json.JsonObject
import org.kimia.browser.core.json.JsonString

/**
 * The complete, typed browser settings model (single source of truth).
 *
 * Every field here is wired to a real behavior in the Android layer — there are
 * no decorative settings. The model is pure Kotlin so it can be serialized to
 * DataStore (as JSON) and unit-tested on the JVM.
 *
 * Sections mirror the Settings UI:
 *  1 General · 2 Appearance · 3 Search · 4 Tabs · 5 Privacy · 6 Security ·
 *  7 Website · 8 Downloads · 9 Reading · 10 Translation · 11 Content Protection ·
 *  12 Accessibility · 13 Storage · 14 About (version info is code-provided).
 */
data class BrowserSettings(
    // ---- 1. General
    var homepageUrl: String = "kimia://home",
    var restoreLastSession: Boolean = true,
    var startupBehavior: String = STARTUP_RESTORE, // RESTORE | HOMEPAGE | BLANK
    var openNewLinksInNewTab: Boolean = false,
    var confirmBeforeCloseAllTabs: Boolean = true,
    var externalAppLinks: String = EXTERNAL_ASK, // ASK | IN_BROWSER_BLOCKED | ALWAYS_OPEN_APP
    var swipeTabsEnabled: Boolean = true,
    var pullToRefreshEnabled: Boolean = true,

    // ---- 2. Appearance
    var themeMode: String = THEME_SYSTEM, // SYSTEM | LIGHT | DARK
    var accentColorArgb: Long = 0xFF1FA8A0L,
    var toolbarPosition: String = TOOLBAR_TOP, // TOP | BOTTOM
    var showHomeButton: Boolean = true,
    var showBookmarksButton: Boolean = true,
    var showTabsButton: Boolean = true,
    var showMenuButton: Boolean = true,
    var homepageBackgroundUri: String? = null,
    var homepageShowFrequent: Boolean = true,
    var homepageShowRecent: Boolean = true,
    var homepageShowBookmarks: Boolean = true,
    var homepageShowDownloads: Boolean = true,
    var fullScreenBrowsing: Boolean = false,
    var immersiveMode: Boolean = false,
    var appFontScalePercent: Int = 100,

    // ---- 3. Search
    var defaultSearchEngineId: String = "duckduckgo",
    var showSearchSuggestions: Boolean = true,
    var suggestionsInPrivateTabs: Boolean = false,
    var searchHistoryEnabled: Boolean = true,
    var omniboxShowHistory: Boolean = true,
    var omniboxShowBookmarks: Boolean = true,

    // ---- 4. Tabs
    var backgroundTabLoading: String = BG_ON_DEMAND, // IMMEDIATE | ON_DEMAND | NEVER_LOAD
    var autoSuspendAfterMinutes: Int = 30,
    var maxActiveWebViews: Int = 5,
    var restoreClosedTabLimit: Int = 20,
    var showTabPreviews: Boolean = true,
    var nativeEngine: Boolean = false,
    var confirmClosePrivateTabs: Boolean = true,

    // ---- 5. Privacy
    var blockPopups: Boolean = true,
    var thirdPartyCookies: String = COOKIES_BLOCK_THIRD_PARTY, // ALLOW_ALL | BLOCK_THIRD_PARTY | BLOCK_ALL
    var doNotTrack: Boolean = false,
    var httpsOnly: Boolean = true,
    var trackingProtection: Boolean = true,
    var clearHistoryOnExit: Boolean = false,
    var clearCookiesOnExit: Boolean = false,
    var clearCacheOnExit: Boolean = false,
    var rememberSitePermissions: Boolean = true,

    // ---- 6. Security
    var javaScriptEnabled: Boolean = true,
    var blockUnsafeSchemes: Boolean = true,
    var askBeforeExternalApp: Boolean = true,
    var showSecureConnectionIndicator: Boolean = true,
    var warnOnHttp: Boolean = true,

    // ---- 7. Website settings
    var cookiesEnabledGlobal: Boolean = true,
    var imagesEnabled: Boolean = true,
    var autoplayBlocked: Boolean = true,
    var desktopModeDefault: Boolean = false,
    var userAgentMode: String = UA_AUTO, // AUTO | DESKTOP | MOBILE | CUSTOM
    var customUserAgent: String = "",
    var defaultFontSizeSp: Int = 16,
    var textZoomPercent: Int = 100,
    var forceZoomEnabled: Boolean = true,
    var webRtcPolicy: String = WEBRTC_DEFAULT_IP, // DEFAULT_IP | PUBLIC_IP | DISABLE
    var clipboardPolicy: String = CLIPBOARD_ASK, // ASK | ALLOW | BLOCK
    var fileUploadEnabled: Boolean = true,

    // ---- 8. Downloads
    var askDownloadLocation: Boolean = true,
    var downloadNotifications: Boolean = true,
    var downloadDirectoryUri: String? = null,

    // ---- 9. Reading
    var readerFontSizeSp: Int = 18,
    var readerLineSpacing: Float = 1.6f,
    var readerTheme: String = READER_THEME_SYSTEM, // SYSTEM | LIGHT | DARK | SEPIA

    // ---- 10. Translation
    var translationProviderId: String = "mymemory",
    var translationTargetLanguage: String = "fa",
    var autoDetectLanguage: Boolean = true,
    var libreTranslateEndpoint: String = "https://libretranslate.com",

    // ---- 11. Content protection
    var blockerEnabled: Boolean = true,
    var blockAds: Boolean = true,
    var blockTrackers: Boolean = true,
    var blockCustomRules: Boolean = true,
    var filterListUrls: String = "https://easylist.to/easylist/easylist.txt,https://easylist.to/easylist/easyprivacy.txt",
    var blockerGlobalAllowlist: String = "",

    // ---- 12. Accessibility
    var highContrast: Boolean = false,
    var largeTouchTargets: Boolean = false,
    var reduceAnimations: Boolean = false,
    var appLanguage: String = "system" // system | en | fa

) {
    /** Deep copy via JSON round-trip (used for undo/reset previews). */
    fun copyViaJson(): BrowserSettings = fromJson(toJson()) ?: DEFAULT

    fun toJson(): String = Json.stringify(toJsonObject())

    fun toJsonObject(): JsonObject {
        val o = JsonObject()
        o.put("homepageUrl", JsonString(homepageUrl))
        o.put("restoreLastSession", JsonBoolean(restoreLastSession))
        o.put("startupBehavior", JsonString(startupBehavior))
        o.put("openNewLinksInNewTab", JsonBoolean(openNewLinksInNewTab))
        o.put("confirmBeforeCloseAllTabs", JsonBoolean(confirmBeforeCloseAllTabs))
        o.put("externalAppLinks", JsonString(externalAppLinks))
        o.put("swipeTabsEnabled", JsonBoolean(swipeTabsEnabled))
        o.put("pullToRefreshEnabled", JsonBoolean(pullToRefreshEnabled))
        o.put("themeMode", JsonString(themeMode))
        o.put("accentColorArgb", JsonNumber(accentColorArgb.toDouble()))
        o.put("toolbarPosition", JsonString(toolbarPosition))
        o.put("showHomeButton", JsonBoolean(showHomeButton))
        o.put("showBookmarksButton", JsonBoolean(showBookmarksButton))
        o.put("showTabsButton", JsonBoolean(showTabsButton))
        o.put("showMenuButton", JsonBoolean(showMenuButton))
        o.put("homepageBackgroundUri", homepageBackgroundUri?.let { JsonString(it) } ?: JsonNull)
        o.put("homepageShowFrequent", JsonBoolean(homepageShowFrequent))
        o.put("homepageShowRecent", JsonBoolean(homepageShowRecent))
        o.put("homepageShowBookmarks", JsonBoolean(homepageShowBookmarks))
        o.put("homepageShowDownloads", JsonBoolean(homepageShowDownloads))
        o.put("fullScreenBrowsing", JsonBoolean(fullScreenBrowsing))
        o.put("immersiveMode", JsonBoolean(immersiveMode))
        o.put("appFontScalePercent", JsonNumber(appFontScalePercent.toDouble()))
        o.put("defaultSearchEngineId", JsonString(defaultSearchEngineId))
        o.put("showSearchSuggestions", JsonBoolean(showSearchSuggestions))
        o.put("suggestionsInPrivateTabs", JsonBoolean(suggestionsInPrivateTabs))
        o.put("searchHistoryEnabled", JsonBoolean(searchHistoryEnabled))
        o.put("omniboxShowHistory", JsonBoolean(omniboxShowHistory))
        o.put("omniboxShowBookmarks", JsonBoolean(omniboxShowBookmarks))
        o.put("backgroundTabLoading", JsonString(backgroundTabLoading))
        o.put("autoSuspendAfterMinutes", JsonNumber(autoSuspendAfterMinutes.toDouble()))
        o.put("maxActiveWebViews", JsonNumber(maxActiveWebViews.coerceIn(1, 20).toDouble()))
        o.put("restoreClosedTabLimit", JsonNumber(restoreClosedTabLimit.toDouble()))
        o.put("showTabPreviews", JsonBoolean(showTabPreviews))
        o.put("nativeEngine", JsonBoolean(nativeEngine))
        o.put("confirmClosePrivateTabs", JsonBoolean(confirmClosePrivateTabs))
        o.put("blockPopups", JsonBoolean(blockPopups))
        o.put("thirdPartyCookies", JsonString(thirdPartyCookies))
        o.put("doNotTrack", JsonBoolean(doNotTrack))
        o.put("httpsOnly", JsonBoolean(httpsOnly))
        o.put("trackingProtection", JsonBoolean(trackingProtection))
        o.put("clearHistoryOnExit", JsonBoolean(clearHistoryOnExit))
        o.put("clearCookiesOnExit", JsonBoolean(clearCookiesOnExit))
        o.put("clearCacheOnExit", JsonBoolean(clearCacheOnExit))
        o.put("rememberSitePermissions", JsonBoolean(rememberSitePermissions))
        o.put("javaScriptEnabled", JsonBoolean(javaScriptEnabled))
        o.put("blockUnsafeSchemes", JsonBoolean(blockUnsafeSchemes))
        o.put("askBeforeExternalApp", JsonBoolean(askBeforeExternalApp))
        o.put("showSecureConnectionIndicator", JsonBoolean(showSecureConnectionIndicator))
        o.put("warnOnHttp", JsonBoolean(warnOnHttp))
        o.put("cookiesEnabledGlobal", JsonBoolean(cookiesEnabledGlobal))
        o.put("imagesEnabled", JsonBoolean(imagesEnabled))
        o.put("autoplayBlocked", JsonBoolean(autoplayBlocked))
        o.put("desktopModeDefault", JsonBoolean(desktopModeDefault))
        o.put("userAgentMode", JsonString(userAgentMode))
        o.put("customUserAgent", JsonString(customUserAgent))
        o.put("defaultFontSizeSp", JsonNumber(defaultFontSizeSp.toDouble()))
        o.put("textZoomPercent", JsonNumber(textZoomPercent.toDouble()))
        o.put("forceZoomEnabled", JsonBoolean(forceZoomEnabled))
        o.put("webRtcPolicy", JsonString(webRtcPolicy))
        o.put("clipboardPolicy", JsonString(clipboardPolicy))
        o.put("fileUploadEnabled", JsonBoolean(fileUploadEnabled))
        o.put("askDownloadLocation", JsonBoolean(askDownloadLocation))
        o.put("downloadNotifications", JsonBoolean(downloadNotifications))
        o.put("downloadDirectoryUri", downloadDirectoryUri?.let { JsonString(it) } ?: JsonNull)
        o.put("readerFontSizeSp", JsonNumber(readerFontSizeSp.toDouble()))
        o.put("readerLineSpacing", JsonNumber(readerLineSpacing.toDouble()))
        o.put("readerTheme", JsonString(readerTheme))
        o.put("translationProviderId", JsonString(translationProviderId))
        o.put("translationTargetLanguage", JsonString(translationTargetLanguage))
        o.put("autoDetectLanguage", JsonBoolean(autoDetectLanguage))
        o.put("libreTranslateEndpoint", JsonString(libreTranslateEndpoint))
        o.put("blockerEnabled", JsonBoolean(blockerEnabled))
        o.put("blockAds", JsonBoolean(blockAds))
        o.put("blockTrackers", JsonBoolean(blockTrackers))
        o.put("blockCustomRules", JsonBoolean(blockCustomRules))
        o.put("filterListUrls", JsonString(filterListUrls))
        o.put("blockerGlobalAllowlist", JsonString(blockerGlobalAllowlist))
        o.put("highContrast", JsonBoolean(highContrast))
        o.put("largeTouchTargets", JsonBoolean(largeTouchTargets))
        o.put("reduceAnimations", JsonBoolean(reduceAnimations))
        o.put("appLanguage", JsonString(appLanguage))
        return o
    }

    companion object {
        const val STARTUP_RESTORE = "RESTORE"
        const val STARTUP_HOMEPAGE = "HOMEPAGE"
        const val STARTUP_BLANK = "BLANK"

        const val EXTERNAL_ASK = "ASK"
        const val EXTERNAL_BLOCK = "BLOCK"
        const val EXTERNAL_ALWAYS = "ALWAYS_APP"

        const val THEME_SYSTEM = "SYSTEM"; const val THEME_LIGHT = "LIGHT"; const val THEME_DARK = "DARK"
        const val TOOLBAR_TOP = "TOP"; const val TOOLBAR_BOTTOM = "BOTTOM"

        const val BG_IMMEDIATE = "IMMEDIATE"; const val BG_ON_DEMAND = "ON_DEMAND"; const val BG_NEVER = "NEVER_LOAD"

        const val COOKIES_ALLOW_ALL = "ALLOW_ALL"
        const val COOKIES_BLOCK_THIRD_PARTY = "BLOCK_THIRD_PARTY"
        const val COOKIES_BLOCK_ALL = "BLOCK_ALL"

        const val UA_AUTO = "AUTO"; const val UA_DESKTOP = "DESKTOP"; const val UA_MOBILE = "MOBILE"; const val UA_CUSTOM = "CUSTOM"

        const val WEBRTC_DEFAULT_IP = "DEFAULT_IP"; const val WEBRTC_PUBLIC_IP = "PUBLIC_IP"; const val WEBRTC_DISABLE = "DISABLE"
        const val CLIPBOARD_ASK = "ASK"; const val CLIPBOARD_ALLOW = "ALLOW"; const val CLIPBOARD_BLOCK = "BLOCK"

        const val READER_THEME_SYSTEM = "SYSTEM"; const val READER_THEME_LIGHT = "LIGHT"
        const val READER_THEME_DARK = "DARK"; const val READER_THEME_SEPIA = "SEPIA"

        val DEFAULT: BrowserSettings get() = BrowserSettings()

        /** Parses settings JSON; missing keys fall back to defaults. Null on malformed input. */
        fun fromJson(json: String): BrowserSettings? {
            return try {
                val o = Json.parse(json) as? JsonObject ?: return null
                fromJsonObject(o)
            } catch (e: Exception) { null }
        }

        fun fromJsonObject(o: JsonObject): BrowserSettings {
            val d = BrowserSettings()
            fun s(k: String, cur: String) = o.getString(k) ?: cur
            fun b(k: String, cur: Boolean) = o.getBoolean(k) ?: cur
            fun i(k: String, cur: Int) = o.getInt(k) ?: cur
            fun l(k: String, cur: Long) = o.getLong(k) ?: cur
            return BrowserSettings(
                homepageUrl = s("homepageUrl", d.homepageUrl),
                restoreLastSession = b("restoreLastSession", d.restoreLastSession),
                startupBehavior = s("startupBehavior", d.startupBehavior),
                openNewLinksInNewTab = b("openNewLinksInNewTab", d.openNewLinksInNewTab),
                confirmBeforeCloseAllTabs = b("confirmBeforeCloseAllTabs", d.confirmBeforeCloseAllTabs),
                externalAppLinks = s("externalAppLinks", d.externalAppLinks),
                swipeTabsEnabled = b("swipeTabsEnabled", d.swipeTabsEnabled),
                pullToRefreshEnabled = b("pullToRefreshEnabled", d.pullToRefreshEnabled),
                themeMode = s("themeMode", d.themeMode),
                accentColorArgb = l("accentColorArgb", d.accentColorArgb),
                toolbarPosition = s("toolbarPosition", d.toolbarPosition),
                showHomeButton = b("showHomeButton", d.showHomeButton),
                showBookmarksButton = b("showBookmarksButton", d.showBookmarksButton),
                showTabsButton = b("showTabsButton", d.showTabsButton),
                showMenuButton = b("showMenuButton", d.showMenuButton),
                homepageBackgroundUri = o.getString("homepageBackgroundUri"),
                homepageShowFrequent = b("homepageShowFrequent", d.homepageShowFrequent),
                homepageShowRecent = b("homepageShowRecent", d.homepageShowRecent),
                homepageShowBookmarks = b("homepageShowBookmarks", d.homepageShowBookmarks),
                homepageShowDownloads = b("homepageShowDownloads", d.homepageShowDownloads),
                fullScreenBrowsing = b("fullScreenBrowsing", d.fullScreenBrowsing),
                immersiveMode = b("immersiveMode", d.immersiveMode),
                appFontScalePercent = i("appFontScalePercent", d.appFontScalePercent).coerceIn(80, 200),
                defaultSearchEngineId = s("defaultSearchEngineId", d.defaultSearchEngineId),
                showSearchSuggestions = b("showSearchSuggestions", d.showSearchSuggestions),
                suggestionsInPrivateTabs = b("suggestionsInPrivateTabs", d.suggestionsInPrivateTabs),
                searchHistoryEnabled = b("searchHistoryEnabled", d.searchHistoryEnabled),
                omniboxShowHistory = b("omniboxShowHistory", d.omniboxShowHistory),
                omniboxShowBookmarks = b("omniboxShowBookmarks", d.omniboxShowBookmarks),
                backgroundTabLoading = s("backgroundTabLoading", d.backgroundTabLoading),
                autoSuspendAfterMinutes = i("autoSuspendAfterMinutes", d.autoSuspendAfterMinutes).coerceIn(0, 1440),
                maxActiveWebViews = i("maxActiveWebViews", d.maxActiveWebViews).coerceIn(1, 20),
                restoreClosedTabLimit = i("restoreClosedTabLimit", d.restoreClosedTabLimit).coerceIn(0, 100),
                showTabPreviews = b("showTabPreviews", d.showTabPreviews),
                nativeEngine = b("nativeEngine", d.nativeEngine),
                confirmClosePrivateTabs = b("confirmClosePrivateTabs", d.confirmClosePrivateTabs),
                blockPopups = b("blockPopups", d.blockPopups),
                thirdPartyCookies = s("thirdPartyCookies", d.thirdPartyCookies),
                doNotTrack = b("doNotTrack", d.doNotTrack),
                httpsOnly = b("httpsOnly", d.httpsOnly),
                trackingProtection = b("trackingProtection", d.trackingProtection),
                clearHistoryOnExit = b("clearHistoryOnExit", d.clearHistoryOnExit),
                clearCookiesOnExit = b("clearCookiesOnExit", d.clearCookiesOnExit),
                clearCacheOnExit = b("clearCacheOnExit", d.clearCacheOnExit),
                rememberSitePermissions = b("rememberSitePermissions", d.rememberSitePermissions),
                javaScriptEnabled = b("javaScriptEnabled", d.javaScriptEnabled),
                blockUnsafeSchemes = b("blockUnsafeSchemes", d.blockUnsafeSchemes),
                askBeforeExternalApp = b("askBeforeExternalApp", d.askBeforeExternalApp),
                showSecureConnectionIndicator = b("showSecureConnectionIndicator", d.showSecureConnectionIndicator),
                warnOnHttp = b("warnOnHttp", d.warnOnHttp),
                cookiesEnabledGlobal = b("cookiesEnabledGlobal", d.cookiesEnabledGlobal),
                imagesEnabled = b("imagesEnabled", d.imagesEnabled),
                autoplayBlocked = b("autoplayBlocked", d.autoplayBlocked),
                desktopModeDefault = b("desktopModeDefault", d.desktopModeDefault),
                userAgentMode = s("userAgentMode", d.userAgentMode),
                customUserAgent = s("customUserAgent", d.customUserAgent),
                defaultFontSizeSp = i("defaultFontSizeSp", d.defaultFontSizeSp).coerceIn(10, 32),
                textZoomPercent = i("textZoomPercent", d.textZoomPercent).coerceIn(50, 300),
                forceZoomEnabled = b("forceZoomEnabled", d.forceZoomEnabled),
                webRtcPolicy = s("webRtcPolicy", d.webRtcPolicy),
                clipboardPolicy = s("clipboardPolicy", d.clipboardPolicy),
                fileUploadEnabled = b("fileUploadEnabled", d.fileUploadEnabled),
                askDownloadLocation = b("askDownloadLocation", d.askDownloadLocation),
                downloadNotifications = b("downloadNotifications", d.downloadNotifications),
                downloadDirectoryUri = o.getString("downloadDirectoryUri"),
                readerFontSizeSp = i("readerFontSizeSp", d.readerFontSizeSp).coerceIn(12, 32),
                readerLineSpacing = (o.getLong("readerLineSpacing").let { if (it == null) d.readerLineSpacing else it.toFloat() }).coerceIn(1.0f, 2.5f),
                translationProviderId = s("translationProviderId", d.translationProviderId),
                translationTargetLanguage = s("translationTargetLanguage", d.translationTargetLanguage),
                autoDetectLanguage = b("autoDetectLanguage", d.autoDetectLanguage),
                libreTranslateEndpoint = s("libreTranslateEndpoint", d.libreTranslateEndpoint),
                readerTheme = s("readerTheme", d.readerTheme),
                blockerEnabled = b("blockerEnabled", d.blockerEnabled),
                blockAds = b("blockAds", d.blockAds),
                blockTrackers = b("blockTrackers", d.blockTrackers),
                blockCustomRules = b("blockCustomRules", d.blockCustomRules),
                filterListUrls = s("filterListUrls", d.filterListUrls),
                blockerGlobalAllowlist = s("blockerGlobalAllowlist", d.blockerGlobalAllowlist),
                highContrast = b("highContrast", d.highContrast),
                largeTouchTargets = b("largeTouchTargets", d.largeTouchTargets),
                reduceAnimations = b("reduceAnimations", d.reduceAnimations),
                appLanguage = s("appLanguage", d.appLanguage)
            )
        }
    }
}
