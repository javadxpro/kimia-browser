package org.kimia.browser.web

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.os.Build
import android.view.View
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebView
import android.widget.ScrollView
import android.widget.Toast
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import org.kimia.browser.KimiaApplication
import org.kimia.browser.core.KimiaCore
import org.kimia.browser.core.json.Json
import org.kimia.browser.core.json.JsonString
import org.kimia.browser.core.model.SiteSettings
import org.kimia.browser.core.render.NativePaintParser
import org.kimia.browser.core.render.NativePaintView
import org.kimia.browser.core.settings.BrowserSettings
import org.kimia.browser.core.tabs.BrowserTab
import org.kimia.browser.core.url.UrlUtils
import kotlin.coroutines.resume
import java.util.concurrent.ConcurrentHashMap

/**
 * Owns one WebView per active tab and applies the effective (global ×
 * per-site) settings to each. Inactive/suspended tabs have no WebView —
 * see [destroy] — which keeps memory bounded.
 */
class WebHost(
    private val context: Context,
    val callbacks: Callbacks
) {
    interface Callbacks {
        fun onPageStarted(tabId: String, url: String)
        fun onPageFinished(tabId: String, url: String, title: String?)
        fun onProgressChanged(tabId: String, progress: Int)
        fun onDownloadRequested(tabId: String, url: String, userAgent: String?, contentDisposition: String?, mimeType: String?)
        fun onOpenInNewTab(tabId: String, url: String)
        fun onExternalScheme(url: String): Boolean
        fun onSslError(tabId: String, url: String, primaryError: String)
        fun onLongPress(tabId: String, kind: String, extra: String?)
        fun onFullscreenViewChanged(customView: View?)
        /** Ask the user (dialog) whether to grant a web permission. */
        fun onWebPermissionAsk(tab: BrowserTab, host: String, resourceLabel: String, onResult: (Boolean) -> Unit)
        /** Ask the user (dialog) whether an unrecognized site may load. */
        fun onSiteTrustAsk(tabId: String, host: String, url: String, onResult: (TrustChoice) -> Unit)
        /** Open [url] in a new tab after the user already approved it (popup flow). */
        fun onOpenApprovedInNewTab(tabId: String, url: String)
    }

    /** Provided by MainActivity: request an Android runtime permission. */
    var permissionRequester: ((permission: String, callback: (Boolean) -> Unit) -> Unit)? = null

    /** Provided by MainActivity: launch the system file picker. */
    var fileChooserLauncher: ((intent: Intent, callback: (Uri?) -> Unit) -> Unit)? = null

    private val webViews = HashMap<String, WebView>()
    private val clients = HashMap<String, KimiaClients>()
    private val nativeViews = HashMap<String, NativePaintView>()
    private val nativeScrollViews = HashMap<String, ScrollView>()
    private val nativeRenderSeq = HashMap<String, Int>()
    /** URL of the last applied native render, per tab (scroll policy). */
    private val nativeRenderUrls = HashMap<String, String>()
    /** Last paint payload per tab, replayed synchronously on bind
     *  so a re-attached native view does not flash blank while the
     *  fresh layout runs in the background. */
    private val nativePaintCache = HashMap<String, String>()

    /**
     * Last page URL per tab, updated only on the main thread (load /
     * onPageStarted / onPageFinished). Read from
     * `WebViewClient.shouldInterceptRequest`, which the WebView implementation invokes on a
     * background thread — calling `WebView.getUrl()` there crashes with
     * "All WebView methods must be called on the same thread", so the
     * interceptor must use this cache instead.
     */
    private val lastKnownUrls = ConcurrentHashMap<String, String>()

    fun notePageUrl(tabId: String, url: String) {
        if (url.isNotBlank()) lastKnownUrls[tabId] = url
    }

    fun lastKnownUrl(tabId: String): String = lastKnownUrls[tabId] ?: ""

    @Volatile var currentSettings: BrowserSettings = BrowserSettings.DEFAULT
    @Volatile var blockerEngine: org.kimia.browser.core.blocker.BlockerEngine? = null
    @Volatile var siteSettingsResolver: (suspend (host: String) -> SiteSettings?)? = null
    @Volatile var onBlockedRequest: ((pageHost: String, blockedHost: String, url: String, reason: String) -> Unit)? = null
    @Volatile var onHistoryRecord: ((url: String, title: String, isPrivate: Boolean) -> Unit)? = null

    fun activeWebViewCount(): Int = webViews.size
    fun webView(tabId: String): WebView? = webViews[tabId]

    fun getOrCreate(tab: BrowserTab): WebView {
        webViews[tab.id]?.let { return it }
        val wv = WebView(context).apply {
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
            )
            if (tab.isPrivate) {
                // Private tabs never read/write persistent site storage where
                // the platform allows it. (Stock WebView cannot fully isolate
                // storage per-tab; see README limitations.)
                settings.domStorageEnabled = false
                settings.databaseEnabled = false
                settings.setRenderPriority(android.webkit.WebSettings.RenderPriority.HIGH)
            }
            setDownloadListener { url, userAgent, contentDisposition, mimeType, _ ->
                callbacks.onDownloadRequested(tab.id, url, userAgent, contentDisposition, mimeType)
            }
            setOnLongClickListener {
                val result = hitTestResult
                val extra = result.extra
                val kind = when (result.type) {
                    WebView.HitTestResult.SRC_IMAGE_ANCHOR_TYPE -> "imageAnchor"
                    WebView.HitTestResult.SRC_ANCHOR_TYPE -> "anchor"
                    WebView.HitTestResult.IMAGE_TYPE -> "image"
                    WebView.HitTestResult.IMAGE_TYPE + 100 -> "text"
                    else -> "other"
                }
                callbacks.onLongPress(tab.id, kind, extra)
                true
            }
        }
        val pair = KimiaClients(context, tab.id, this, callbacks)
        wv.webViewClient = pair.viewClient
        wv.webChromeClient = pair.chromeClient
        webViews[tab.id] = wv
        clients[tab.id] = pair
        applySettings(wv, tab, null)
        return wv
    }

    /**
     * Experimental Rust-engine rendering is on when the
     * `native_engine` mirror preference is set (synchronously
     * readable, as in MainActivity.attachBaseContext) and the
     * native core library loaded. Default off.
     */
    fun nativeEngineEnabled(): Boolean =
        KimiaCore.isAvailable &&
            context.getSharedPreferences("kimia_mirror", Context.MODE_PRIVATE)
                .getBoolean("native_engine", false)

    /** Attaches (or re-attaches) a tab's view into [container]. */
    /** Resolves a native-view link href against the tab's current
     *  page URL; only http(s) targets are loadable. */
    private fun resolveNativeLink(tabId: String, href: String): String? {
        val resolved = UrlUtils.resolve(currentUrl(tabId), href) ?: return null
        return if (UrlUtils.isHttp(resolved) || UrlUtils.isHttps(resolved)) resolved else null
    }

    fun bind(tab: BrowserTab, container: ViewGroup) {
        val wv = getOrCreate(tab)
        (wv.parent as? ViewGroup)?.removeView(wv)
        val scroll = nativeScrollViews[tab.id]
        (scroll?.parent as? ViewGroup)?.removeView(scroll)
        if (nativeEngineEnabled()) {
            val sv = scroll ?: ScrollView(context).also { sview ->
                val inner = NativePaintView(context)
                inner.linkClickHandler = { href, x, y ->
                    if (href == "kimia-details") {
                        toggleDetailsAt(tab.id, wv, x, y)
                    } else {
                        val resolved = resolveNativeLink(tab.id, href)
                        if (resolved != null) {
                            val cur = currentUrl(tab.id) ?: ""
                            val frag = resolved.substringAfter('#', "")
                            val samePage =
                                resolved.substringBefore('#') == cur.substringBefore('#')
                            if (samePage && frag.isNotEmpty()) {
                                scrollNativeToFragment(tab.id, frag)
                            } else {
                                loadUrlById(tab.id, resolved)
                            }
                        }
                    }
                }
                inner.textLongPressHandler = { word ->
                    val cm = context.getSystemService(
                        android.content.Context.CLIPBOARD_SERVICE,
                    ) as? android.content.ClipboardManager
                    cm?.setPrimaryClip(
                        android.content.ClipData.newPlainText("text", word),
                    )
                    Toast.makeText(context, word, Toast.LENGTH_SHORT).show()
                }
                inner.linkLongPressHandler = { href ->
                    resolveNativeLink(tab.id, href)?.let { resolved ->
                        Toast.makeText(context, resolved, Toast.LENGTH_LONG).show()
                    }
                }
                nativeViews[tab.id] = inner
                sview.addView(
                    inner,
                    ViewGroup.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                    ),
                )
                nativeScrollViews[tab.id] = sview
            }
            container.addView(sv)
            nativeViews[tab.id]?.let { cachedView ->
                cachedView.zoomFactor = currentSettings.textZoomPercent / 100f
                cachedView.baseUrl = currentUrl(tab.id)
                nativePaintCache[tab.id]?.let { cachedView.setPaintList(it) }
            }
            refreshNativeRender(tab.id)
        } else if (wv.parent == null) {
            container.addView(wv)
        }
    }

    /**
     * Re-renders [tabId]'s page through the Rust engine from
     * the (background) WebView's current HTML. Layout runs on
     * the app IO scope; a sequence guard drops stale results.
     * No-op without a bound native view. Called on bind and on
     * page finish.
     */
    /** Total scrollable content height of a native ScrollView. */
    private fun scrollRangeOf(sv: ScrollView): Int {
        val child = sv.getChildAt(0) ?: return sv.height
        return child.height + sv.paddingTop + sv.paddingBottom
    }

    /**
     * Scrolls the native view of [tabId] to a same-page
     * fragment: re-reads the page HTML, asks the Rust core
     * for the target's CSS-px Y, and scrolls to it.
     */
    /**
     * Flips the <details> whose <summary> sits at CSS content
     * coords ([x], [y]) by toggling it in the live WebView DOM,
     * then re-renders natively so the new open state shows.
     */
    private fun toggleDetailsAt(tabId: String, wv: WebView, x: Float, y: Float) {
        val px = String.format(java.util.Locale.US, "%.1f", x)
        val py = String.format(java.util.Locale.US, "%.1f", y)
        val js = "(function(){var e=document.elementFromPoint($px-window.scrollX,$py-window.scrollY);" +
            "var s=e&&e.closest?e.closest('summary'):null;" +
            "if(s&&s.parentElement&&s.parentElement.tagName==='DETAILS'){" +
            "s.parentElement.open=!s.parentElement.open;return '1'}return '0'})()"
        wv.evaluateJavascript(js) { result ->
            if (result != null && result.contains("1")) {
                refreshNativeRender(tabId)
            }
        }
    }

    private fun scrollNativeToFragment(tabId: String, fragment: String) {
        val view = nativeViews[tabId] ?: return
        val wv = webViews[tabId] ?: return
        val sv = nativeScrollViews[tabId] ?: return
        wv.evaluateJavascript("document.documentElement.outerHTML") { value ->
            val html = NativePaintParser.decodeJsString(value) ?: return@evaluateJavascript
            val metrics = context.resources.displayMetrics
            val scale = metrics.density * view.zoomFactor
            val width = (if (view.width > 0) view.width.toFloat()
                else metrics.widthPixels.toFloat()) / scale
            val app = KimiaApplication.from(context)
            app.appScope.launch {
                val y = KimiaCore.layoutAnchorY(html, width.toDouble(), fragment)
                if (y != null) {
                    withContext(Dispatchers.Main) {
                        sv.scrollTo(0, (y * scale).toInt())
                    }
                }
            }
        }
    }

    fun refreshNativeRender(tabId: String) {
        val view = nativeViews[tabId] ?: return
        val wv = webViews[tabId] ?: return
        val seq = (nativeRenderSeq[tabId] ?: 0) + 1
        nativeRenderSeq[tabId] = seq
        runCatching {
            wv.evaluateJavascript("document.documentElement.outerHTML") { value ->
                val html = NativePaintParser.decodeJsString(value) ?: return@evaluateJavascript
                // Rust layout works in CSS px: divide the device
                // viewport by density * text-zoom so the native
                // render matches the WebView's own scaling.
                val metrics = context.resources.displayMetrics
                view.zoomFactor = currentSettings.textZoomPercent / 100f
                val scale = metrics.density * view.zoomFactor
                val width = (if (view.width > 0) view.width.toFloat()
                    else metrics.widthPixels.toFloat()) / scale
                val app = KimiaApplication.from(context)
                val pageUrl = wv.url ?: ""
                app.appScope.launch {
                    val frag = pageUrl.substringAfter('#', "")
                    val payload = KimiaCore.layoutPaintList(html, width.toDouble(), frag)
                    val anchorY = if (frag.isNotEmpty()) {
                        KimiaCore.layoutAnchorY(html, width.toDouble(), frag)
                    } else {
                        null
                    }
                    withContext(Dispatchers.Main) {
                        if (nativeRenderSeq[tabId] == seq) {
                            val sv = nativeScrollViews[tabId]
                            val urlNow = wv.url ?: ""
                            val samePage = nativeRenderUrls[tabId] == urlNow && urlNow.isNotEmpty()
                            // Reading position as a fraction of the
                            // scrollable range, captured before the
                            // new content replaces the old.
                            val rangeBefore = sv?.let { scrollRangeOf(it) } ?: 0
                            val maxBefore = (rangeBefore - (sv?.height ?: 0)).coerceAtLeast(0)
                            val fraction = if (maxBefore > 0) sv!!.scrollY.toFloat() / maxBefore else 0f
                            view.baseUrl = urlNow.ifEmpty { null }
                            view.setPaintList(payload)
                            if (payload != null) nativePaintCache[tabId] = payload
                            else nativePaintCache.remove(tabId)
                            nativeRenderUrls[tabId] = urlNow
                            if (sv != null) {
                                sv.post {
                                    val rangeAfter = scrollRangeOf(sv)
                                    val maxAfter = (rangeAfter - sv.height).coerceAtLeast(0)
                                    val target = when {
                                        anchorY != null -> (anchorY * scale).toInt()
                                        samePage -> (maxAfter * fraction).toInt()
                                        else -> 0
                                    }
                                    sv.scrollTo(0, target)
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fun unbind(tabId: String) {
        val wv = webViews[tabId]
        (wv?.parent as? ViewGroup)?.removeView(wv)
        val scroll = nativeScrollViews[tabId]
        (scroll?.parent as? ViewGroup)?.removeView(scroll)
    }

    /** Destroys a tab's WebView (tab suspension / close). State must be saved by caller first. */
    fun destroy(tabId: String) {
        val native = nativeViews.remove(tabId)
        (native?.parent as? ViewGroup)?.removeView(native)
        val scroll = nativeScrollViews.remove(tabId)
        (scroll?.parent as? ViewGroup)?.removeView(scroll)
        nativeRenderSeq.remove(tabId)
        nativeRenderUrls.remove(tabId)
        nativePaintCache.remove(tabId)
        lastKnownUrls.remove(tabId)
        val wv = webViews.remove(tabId) ?: return
        clients.remove(tabId)
        (wv.parent as? ViewGroup)?.removeView(wv)
        wv.stopLoading()
        wv.webChromeClient = WebChromeClient()
        wv.destroy()
    }

    fun destroyAll() {
        webViews.keys.toList().forEach { destroy(it) }
    }

    fun activityOrNull(): Activity? = context as? Activity

    // ------------------------------------------------------------ settings

    /** Effective JavaScript/cookie/image/zoom/UA values for a tab. */
    suspend fun effectiveSite(tab: BrowserTab): SiteSettings? {
        val host = UrlUtils.hostOf(tab.url) ?: return null
        return siteSettingsResolver?.invoke(host)
    }

    fun applySettings(wv: WebView, tab: BrowserTab, site: SiteSettings?) {
        val s = currentSettings
        val ws = wv.settings
        val js = site?.javaScriptEnabled ?: s.javaScriptEnabled
        val images = site?.imagesEnabled ?: s.imagesEnabled
        val cookies = if (tab.isPrivate) false else (site?.cookiesEnabled ?: s.cookiesEnabledGlobal)
        val zoom = site?.zoomPercent ?: s.textZoomPercent

        ws.javaScriptEnabled = js
        ws.blockNetworkImage = !images
        ws.loadsImagesAutomatically = images
        ws.domStorageEnabled = if (tab.isPrivate) false else true
        ws.databaseEnabled = !tab.isPrivate
        ws.allowFileAccess = false
        ws.allowContentAccess = false
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.JELLY_BEAN) {
            @Suppress("DEPRECATION") ws.allowUniversalAccessFromFileURLs = false
            @Suppress("DEPRECATION") ws.allowFileAccessFromFileURLs = false
        }
        ws.mediaPlaybackRequiresUserGesture = site?.autoplayBlocked ?: s.autoplayBlocked
        ws.setSupportZoom(s.forceZoomEnabled)
        ws.builtInZoomControls = s.forceZoomEnabled
        ws.displayZoomControls = false
        ws.textZoom = zoom.coerceIn(50, 300)
        ws.defaultFontSize = s.defaultFontSizeSp.coerceIn(10, 32)
        ws.setGeolocationEnabled(((site?.locationPermission ?: "INHERIT").let {
            if (it == "INHERIT") "ALLOW" else it
        }) != "BLOCK")
        @Suppress("DEPRECATION") ws.setRenderPriority(android.webkit.WebSettings.RenderPriority.HIGH)

        val desktop = site?.desktopMode ?: tab.desktopMode
        ws.useWideViewPort = desktop
        ws.loadWithOverviewMode = desktop

        val ua = resolveUserAgent(s, site, tab, desktop)
        if (ua != null) ws.userAgentString = ua

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            ws.safeBrowsingEnabled = true
        }
        ws.mixedContentMode = if (s.httpsOnly || s.warnOnHttp) {
            android.webkit.WebSettings.MIXED_CONTENT_NEVER_ALLOW
        } else {
            android.webkit.WebSettings.MIXED_CONTENT_COMPATIBILITY_MODE
        }

        val cm = CookieManager.getInstance()
        cm.setAcceptCookie(cookies)
        // Third-party cookies: the platform applies one global switch; the
        // browser additionally requests SameSite-friendly loads where the
        // WebView version supports it.
        cm.setAcceptThirdPartyCookies(
            wv,
            cookies && s.thirdPartyCookies != BrowserSettings.COOKIES_BLOCK_ALL &&
                s.thirdPartyCookies != BrowserSettings.COOKIES_BLOCK_THIRD_PARTY
        )
    }

    private fun resolveUserAgent(s: BrowserSettings, site: SiteSettings?, tab: BrowserTab, desktop: Boolean): String? {
        site?.userAgent?.takeIf { it.isNotBlank() }?.let { return it }
        tab.customUserAgent?.takeIf { it.isNotBlank() }?.let { return it }
        if (s.customUserAgent.isNotBlank() && s.userAgentMode == BrowserSettings.UA_CUSTOM) return s.customUserAgent
        return when {
            desktop && s.userAgentMode != BrowserSettings.UA_MOBILE -> {
                // Desktop UA (Chrome on Linux shape, mobile platform tokens removed).
                "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36"
            }
            s.userAgentMode == BrowserSettings.UA_DESKTOP -> {
                "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36"
            }
            else -> null // default WebView mobile UA
        }
    }

    // ------------------------------------------------------------ navigation

    fun load(tab: BrowserTab, url: String) {
        val wv = getOrCreate(tab)
        val s = currentSettings
        val target = if (s.httpsOnly) UrlUtils.upgrade(url) else url
        notePageUrl(tab.id, target)
        if (s.doNotTrack) {
            wv.loadUrl(target, mapOf("DNT" to "1"))
        } else if (wv.url == target) {
            wv.reload()
        } else {
            wv.loadUrl(target)
        }
    }

    /** Loads [url] into an existing tab (used after a site-trust approval). */
    fun loadUrlById(tabId: String, url: String) {
        val wv = webViews[tabId] ?: return
        val s = currentSettings
        val target = if (s.httpsOnly) UrlUtils.upgrade(url) else url
        notePageUrl(tabId, target)
        if (s.doNotTrack) {
            wv.loadUrl(target, mapOf("DNT" to "1"))
        } else {
            wv.loadUrl(target)
        }
    }

    fun reload(tabId: String) { webViews[tabId]?.reload() }
    fun stopLoading(tabId: String) { webViews[tabId]?.stopLoading() }
    fun goBack(tabId: String) { webViews[tabId]?.goBack() }
    fun goForward(tabId: String) { webViews[tabId]?.goForward() }
    fun canGoBack(tabId: String): Boolean = webViews[tabId]?.canGoBack() == true
    fun canGoForward(tabId: String): Boolean = webViews[tabId]?.canGoForward() == true
    fun currentUrl(tabId: String): String? = webViews[tabId]?.url
    fun currentTitle(tabId: String): String? = webViews[tabId]?.title

    fun evaluate(tabId: String, script: String) {
        webViews[tabId]?.evaluateJavascript(script, null)
    }

    suspend fun evaluateString(tabId: String, script: String): String {
        val wv = webViews[tabId] ?: return ""
        return withContext(Dispatchers.Main) {
            suspendCancellableCoroutine { cont ->
                wv.evaluateJavascript(script) { result ->
                    if (!cont.isActive) return@evaluateJavascript
                    val decoded = runCatching {
                        (Json.parse(result ?: "\"\"") as? JsonString)?.value ?: ""
                    }.getOrDefault("")
                    cont.resume(decoded)
                }
            }
        }
    }

    /** Full HTML of the live page (for reader extraction / save-for-offline). */
    suspend fun pageHtml(tabId: String): String =
        evaluateString(tabId, "document.documentElement.outerHTML")

    suspend fun selectedText(tabId: String): String =
        evaluateString(tabId, "window.getSelection ? window.getSelection().toString() : ''")

    fun findAll(tabId: String, query: String) {
        webViews[tabId]?.findAllAsync(query)
    }

    fun clearFind(tabId: String) {
        webViews[tabId]?.clearMatches()
    }

    /** Captures a small preview bitmap for the tab grid (best effort). */
    fun captureThumbnail(tabId: String, width: Int = 360, height: Int = 240): Bitmap? {
        val wv = webViews[tabId] ?: return null
        if (wv.width == 0 || wv.height == 0) return null
        return try {
            val bmp = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
            val canvas = android.graphics.Canvas(bmp)
            val scaleX = width.toFloat() / wv.width
            val scaleY = height.toFloat() / wv.height
            canvas.scale(scaleX, scaleY)
            wv.draw(canvas)
            bmp
        } catch (e: Exception) {
            null
        }
    }

    fun saveWebViewState(tabId: String): android.os.Bundle? {
        val wv = webViews[tabId] ?: return null
        return android.os.Bundle().also { wv.saveState(it) }
    }

    fun restoreWebViewState(tabId: String, state: android.os.Bundle) {
        webViews[tabId]?.restoreState(state)
    }

    /** Cookie header for a URL (used by the download engine). */
    fun cookiesFor(url: String): String? =
        CookieManager.getInstance().getCookie(url)

    /** Clears WebView-side data selected by the privacy actions. */
    fun clearWebData(history: Boolean, cookies: Boolean, cache: Boolean, formData: Boolean) {
        val app = KimiaApplication.from(context)
        val scope = app.appScope
        scope.launch {
            withContext(Dispatchers.Main) {
                val anyWv = webViews.values.firstOrNull() ?: WebView(context).also { it.destroy() }
                if (cache) anyWv.clearCache(true)
                if (formData) anyWv.clearFormData()
                if (history) anyWv.clearHistory()
                if (cookies) {
                    val cm = CookieManager.getInstance()
                    cm.removeAllCookies(null)
                    cm.flush()
                }
            }
        }
    }

    internal fun handleFileChooser(callback: ValueCallback<Array<Uri>>, intent: Intent) {
        val launcher = fileChooserLauncher
        if (launcher == null) {
            callback.onReceiveValue(null)
            return
        }
        launcher(intent) { uri ->
            callback.onReceiveValue(if (uri == null) null else arrayOf(uri))
        }
    }
}
