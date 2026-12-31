package org.kimia.browser.web

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.net.Uri
import android.net.http.SslError
import android.os.Build
import android.view.View
import android.view.ViewGroup
import android.webkit.ConsoleMessage
import android.webkit.GeolocationPermissions
import android.webkit.JsPromptResult
import android.webkit.JsResult
import android.webkit.PermissionRequest
import android.webkit.SslErrorHandler
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import org.kimia.browser.core.blocker.BlockerEngine
import org.kimia.browser.core.model.SitePermission
import org.kimia.browser.core.settings.BrowserSettings
import org.kimia.browser.core.url.UrlUtils
import org.kimia.browser.data.prefs.SiteTrustStore

/**
 * WebViewClient + WebChromeClient pair for one tab.
 *
 * Security invariants enforced here:
 *  - SSL errors are NEVER accepted (`handler.cancel()` always).
 *  - `javascript:`/`vbscript:` and other unsafe schemes are blocked when the
 *    setting is on (it is on by default).
 *  - External schemes (tel:, mailto:, intent:, market:, ...) are handed to
 *    the OS / other apps instead of being loaded in the WebView.
 *  - Content blocking happens in shouldInterceptRequest using the supported
 *    WebView API only; encrypted traffic outside WebView is untouched.
 */
class KimiaClients(
    private val context: Context,
    private val tabId: String,
    private val host: WebHost,
    private val callbacks: WebHost.Callbacks
) {
    private val scope = CoroutineScope(Dispatchers.Main)

    /** User site-trust decisions, shared with the ViewModel gate and Settings UI. */
    private val trustStore = SiteTrustStore(context)

    val viewClient = object : WebViewClient() {

        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            val url = request.url?.toString() ?: return false
            if (!request.isForMainFrame) return false
            if (request.method.equals("POST", ignoreCase = true)) return false
            return handleNavigation(url, request.hasGesture())
        }

        @Deprecated("Deprecated in Java")
        override fun shouldOverrideUrlLoading(view: WebView?, url: String?): Boolean {
            if (url == null) return false
            return handleNavigation(url, true)
        }

        private fun handleNavigation(url: String, hasGesture: Boolean): Boolean {
            val settings = host.currentSettings
            val interpretation = UrlUtils.interpretInput(url, settings.httpsOnly)
            return when (interpretation) {
                is UrlUtils.InputInterpretation.Url -> {
                    when (trustGate(interpretation.url, hasGesture)) {
                        TrustVerdict.DENY -> true // blocked site: cancel the load
                        TrustVerdict.ASK -> {
                            val hostName = UrlUtils.hostOf(interpretation.url) ?: interpretation.url
                            callbacks.onSiteTrustAsk(tabId, hostName, interpretation.url) { choice ->
                                when (choice) {
                                    TrustChoice.ALLOW_ONCE -> host.loadUrlById(tabId, interpretation.url)
                                    TrustChoice.ALLOW_ALWAYS -> {
                                        trustStore.allow(hostName)
                                        host.loadUrlById(tabId, interpretation.url)
                                    }
                                    TrustChoice.BLOCK -> trustStore.deny(hostName)
                                }
                            }
                            true // cancel for now; the approval callback reloads it
                        }
                        TrustVerdict.ALLOW -> {
                            if (settings.openNewLinksInNewTab) {
                                callbacks.onOpenInNewTab(tabId, interpretation.url)
                                true
                            } else false // let WebView load it
                        }
                    }
                }
                is UrlUtils.InputInterpretation.Unsafe -> {
                    val scheme = interpretation.scheme
                    if (scheme == "javascript" || scheme == "vbscript") {
                        true // swallow silently, never execute via navigation
                    } else if (settings.blockUnsafeSchemes && UrlUtils.isExternalScheme(url) &&
                        settings.externalAppLinks == BrowserSettings.EXTERNAL_BLOCK
                    ) {
                        true
                    } else {
                        // tel:, mailto:, sms:, geo:, intent:, market: ...
                        val handled = callbacks.onExternalScheme(url)
                        handled || true // never load external schemes in WebView
                    }
                }
                else -> false
            }
        }

        /**
         * Site-trust verdict for an in-page navigation. On top of the
         * base policy ([SiteTrust.evaluate]), a cross-domain hop
         * without a user gesture (redirect) must ask even when the
         * target itself is trusted or previously approved, so pages
         * cannot bounce the user onto another site uninvited.
         */
        private fun trustGate(url: String, hasGesture: Boolean): TrustVerdict {
            val base = SiteTrust.evaluate(url, trustStore.allowedHosts(), trustStore.deniedHosts())
            if (base != TrustVerdict.ALLOW || hasGesture) return base
            val targetHost = UrlUtils.hostOf(url)?.lowercase() ?: return base
            val currentHost = UrlUtils.hostOf(host.lastKnownUrl(tabId))?.lowercase() ?: return base
            return if (UrlUtils.isSameSite(currentHost, targetHost)) base else TrustVerdict.ASK
        }

        override fun shouldInterceptRequest(
            view: WebView?,
            request: WebResourceRequest?
        ): WebResourceResponse? {
            // NOTE: the WebView implementation calls this on a background thread. Calling any
            // WebView method here (e.g. view.url) crashes the app, so the
            // page URL comes from the host's main-thread cache.
            val url = request?.url?.toString() ?: return null
            val settings = host.currentSettings
            if (!settings.blockerEnabled) return null
            val engine = host.blockerEngine ?: return null
            if (request.isForMainFrame) return null // never block the page itself
            val pageUrl = host.lastKnownUrl(tabId)
            val result = synchronized(engine) {
                configureEngine(engine, settings)
                engine.decide(url, pageUrl)
            }
            if (result.blocked) {
                val blockedHost = UrlUtils.hostOf(url) ?: ""
                val pageHost = UrlUtils.hostOf(pageUrl) ?: ""
                host.onBlockedRequest?.invoke(pageHost, blockedHost, url, result.decision.name)
                return WebResourceResponse("text/plain", "UTF-8", "".byteInputStream())
            }
            return null
        }

        @Deprecated("Deprecated in Java")
        override fun shouldInterceptRequest(view: WebView?, url: String?): WebResourceResponse? {
            if (url == null) return null
            val settings = host.currentSettings
            if (!settings.blockerEnabled) return null
            val engine = host.blockerEngine ?: return null
            val pageUrl = host.lastKnownUrl(tabId)
            val result = synchronized(engine) {
                configureEngine(engine, settings)
                engine.decide(url, pageUrl)
            }
            if (result.blocked) {
                val blockedHost = UrlUtils.hostOf(url) ?: ""
                val pageHost = UrlUtils.hostOf(pageUrl) ?: ""
                host.onBlockedRequest?.invoke(pageHost, blockedHost, url, result.decision.name)
                return WebResourceResponse("text/plain", "UTF-8", "".byteInputStream())
            }
            return null
        }

        override fun onPageStarted(view: WebView?, url: String?, favicon: Bitmap?) {
            super.onPageStarted(view, url, favicon)
            if (url != null) {
                host.notePageUrl(tabId, url)
                callbacks.onPageStarted(tabId, url)
            }
        }

        override fun onPageFinished(view: WebView?, url: String?) {
            super.onPageFinished(view, url)
            val finalUrl = url ?: view?.url ?: return
            host.notePageUrl(tabId, finalUrl)
            val title = view?.title
            callbacks.onPageFinished(tabId, finalUrl, title)
            if (title != null) {
                // Title updates arrive late; history title sync happens via the ViewModel.
            }
            applyPagePolicies(view)
        }

        override fun onReceivedSslError(view: WebView?, handler: SslErrorHandler?, error: SslError?) {
            // SECURITY: never proceed past a certificate error.
            val url = error?.url ?: view?.url ?: ""
            val primary = error?.primaryError?.let { sslErrorName(it) } ?: "SSL error"
            handler?.cancel()
            callbacks.onSslError(tabId, url, primary)
            super.onReceivedSslError(view, handler, error)
        }

        override fun onReceivedError(
            view: WebView?,
            request: WebResourceRequest?,
            error: android.webkit.WebResourceError?
        ) {
            super.onReceivedError(view, request, error)
            if (request?.isForMainFrame == true) {
                val desc = error?.description?.toString() ?: "Page failed to load"
                callbacks.onSslError(tabId, request.url?.toString() ?: "", desc)
            }
        }

        override fun doUpdateVisitedHistory(view: WebView?, url: String?, isReload: Boolean) {
            super.doUpdateVisitedHistory(view, url, isReload)
        }
    }

    /**
     * Opens a popup's target URL as a new tab, but only through the
     * site-trust policy: unknown popup targets ask the user instead of
     * appearing suddenly, and blocked ones are dropped.
     */
    private fun openPopupTarget(url: String) {
        val hostName = UrlUtils.hostOf(url) ?: url
        when (SiteTrust.evaluate(url, trustStore.allowedHosts(), trustStore.deniedHosts())) {
            TrustVerdict.ALLOW -> callbacks.onOpenInNewTab(tabId, url)
            TrustVerdict.DENY -> { /* blocked popup target: drop it */ }
            TrustVerdict.ASK -> callbacks.onSiteTrustAsk(tabId, hostName, url) { choice ->
                when (choice) {
                    TrustChoice.ALLOW_ONCE -> callbacks.onOpenApprovedInNewTab(tabId, url)
                    TrustChoice.ALLOW_ALWAYS -> {
                        trustStore.allow(hostName)
                        callbacks.onOpenApprovedInNewTab(tabId, url)
                    }
                    TrustChoice.BLOCK -> trustStore.deny(hostName)
                }
            }
        }
    }

    val chromeClient = object : WebChromeClient() {

        override fun onProgressChanged(view: WebView?, newProgress: Int) {
            super.onProgressChanged(view, newProgress)
            callbacks.onProgressChanged(tabId, newProgress)
        }

        override fun onReceivedTitle(view: WebView?, title: String?) {
            super.onReceivedTitle(view, title)
            if (!title.isNullOrBlank()) callbacks.onPageFinished(tabId, view?.url ?: "", title)
        }

        override fun onShowCustomView(view: View?, callback: CustomViewCallback?) {
            super.onShowCustomView(view, callback)
            callbacks.onFullscreenViewChanged(view)
        }

        override fun onHideCustomView() {
            super.onHideCustomView()
            callbacks.onFullscreenViewChanged(null)
        }

        override fun onCreateWindow(
            view: WebView?,
            isDialog: Boolean,
            isUserGesture: Boolean,
            resultMsg: android.os.Message?
        ): Boolean {
            val settings = host.currentSettings
            val transport = resultMsg?.obj as? WebView.WebViewTransport
            if (settings.blockPopups && !isUserGesture) return false
            // The popup only ever becomes a real tab through the
            // site-trust gate (see openPopupTarget).
            val popup = WebView(context)
            popup.webViewClient = object : WebViewClient() {
                override fun onPageStarted(v: WebView?, url: String?, favicon: Bitmap?) {
                    if (!url.isNullOrBlank() && url != "about:blank") {
                        openPopupTarget(url)
                    }
                    v?.destroy()
                }
            }
            transport?.webView = popup
            resultMsg?.sendToTarget()
            return true
        }

        override fun onPermissionRequest(request: PermissionRequest?) {
            val req = request ?: return
            handlePermissionRequest(req)
        }

        override fun onGeolocationPermissionsShowPrompt(
            origin: String?,
            callback: GeolocationPermissions.Callback?
        ) {
            val hostName = UrlUtils.hostOf(origin ?: "") ?: ""
            val settings = host.currentSettings
            scope.launch {
                val site = host.siteSettingsResolver?.invoke(hostName)
                val pref = site?.locationPermission ?: SitePermission.INHERIT
                when (pref) {
                    SitePermission.BLOCK -> callback?.invoke(origin, false, false)
                    SitePermission.ALLOW -> grantLocation(origin, callback, retain = false)
                    else -> {
                        if (!settings.rememberSitePermissions) {
                            grantLocation(origin, callback, retain = false)
                        } else {
                            callbacks.onWebPermissionAsk(
                                hostTab(), hostName, "Location"
                            ) { granted ->
                                scope.launch {
                                    if (granted) grantLocation(origin, callback, retain = true)
                                    else callback?.invoke(origin, false, false)
                                }
                            }
                        }
                    }
                }
            }
        }

        override fun onGeolocationPermissionsHidePrompt() {
            // no-op
        }

        override fun onShowFileChooser(
            webView: WebView?,
            filePathCallback: ValueCallback<Array<Uri>>?,
            fileChooserParams: FileChooserParams?
        ): Boolean {
            val callback = filePathCallback ?: return false
            if (!host.currentSettings.fileUploadEnabled) {
                callback.onReceiveValue(null)
                return true
            }
            val accepts = fileChooserParams?.acceptTypes?.takeIf { it.isNotEmpty() }
                ?: arrayOf("*/*")
            val intent = Intent(Intent.ACTION_GET_CONTENT).apply {
                addCategory(Intent.CATEGORY_OPENABLE)
                type = accepts.firstOrNull() ?: "*/*"
                if (accepts.size > 1) putExtra(Intent.EXTRA_MIME_TYPES, accepts)
                putExtra(Intent.EXTRA_ALLOW_MULTIPLE, fileChooserParams?.mode == FileChooserParams.MODE_OPEN_MULTIPLE)
            }
            host.handleFileChooser(callback, intent)
            return true
        }

        override fun onConsoleMessage(message: ConsoleMessage?): Boolean {
            // Keep console messages out of release UI; returning false is fine.
            return super.onConsoleMessage(message)
        }

        override fun onJsAlert(view: WebView?, url: String?, message: String?, result: JsResult?): Boolean =
            super.onJsAlert(view, url, message, result)

        override fun onJsConfirm(view: WebView?, url: String?, message: String?, result: JsResult?): Boolean =
            super.onJsConfirm(view, url, message, result)

        override fun onJsPrompt(
            view: WebView?,
            url: String?,
            message: String?,
            defaultValue: String?,
            result: JsPromptResult?
        ): Boolean = super.onJsPrompt(view, url, message, defaultValue, result)
    }

    // -------------------------------------------------------------- helpers

    private fun configureEngine(engine: BlockerEngine, settings: BrowserSettings) {
        engine.adsEnabled = settings.blockAds
        engine.trackersEnabled = settings.blockTrackers && settings.trackingProtection
        engine.customRulesEnabled = settings.blockCustomRules
    }

    private fun hostTab(): org.kimia.browser.core.tabs.BrowserTab =
        org.kimia.browser.core.tabs.BrowserTab(id = tabId)

    private fun handlePermissionRequest(request: PermissionRequest) {
        val resources = request.resources?.toSet() ?: emptySet()
        val origin = request.origin?.toString() ?: ""
        val hostName = UrlUtils.hostOf(origin) ?: ""
        val settings = host.currentSettings

        // Map WebRTC/media resources to Android runtime permissions.
        val needsCamera = PermissionRequest.RESOURCE_VIDEO_CAPTURE in resources
        val needsMic = PermissionRequest.RESOURCE_AUDIO_CAPTURE in resources
        val unsupported = resources.any {
            it == PermissionRequest.RESOURCE_PROTECTED_MEDIA_ID ||
                it == PermissionRequest.RESOURCE_MIDI_SYSEX
        }
        if (unsupported && resources.size == 1) {
            request.deny(); return
        }
        if (settings.webRtcPolicy == BrowserSettings.WEBRTC_DISABLE && (needsCamera || needsMic)) {
            request.deny(); return
        }

        scope.launch {
            val site = host.siteSettingsResolver?.invoke(hostName)
            val cameraPref = site?.cameraPermission ?: SitePermission.INHERIT
            val micPref = site?.microphonePermission ?: SitePermission.INHERIT

            fun decideFor(pref: String, androidPerm: String, label: String, granted: (Boolean) -> Unit) {
                when (pref) {
                    SitePermission.BLOCK -> granted(false)
                    SitePermission.ALLOW -> ensureAndroidPermission(androidPerm) { granted(it) }
                    else -> {
                        if (!settings.rememberSitePermissions) {
                            ensureAndroidPermission(androidPerm) { granted(it) }
                        } else {
                            callbacks.onWebPermissionAsk(hostTab(), hostName, label) { answer ->
                                if (answer) ensureAndroidPermission(androidPerm) { granted(it) }
                                else granted(false)
                            }
                        }
                    }
                }
            }

            var cameraOk = true
            var micOk = true
            val pending = mutableListOf<String>()
            if (needsCamera) { pending.add("VIDEO_CAPTURE") }
            if (needsMic) { pending.add("AUDIO_CAPTURE") }
            if (pending.isEmpty()) {
                request.grant(resources.toTypedArray()); return@launch
            }
            var remaining = pending.size
            fun finish(resource: String, ok: Boolean, next: () -> Unit) {
                if (resource == "VIDEO_CAPTURE") cameraOk = ok
                if (resource == "AUDIO_CAPTURE") micOk = ok
                remaining--
                if (remaining <= 0) {
                    val grant = mutableSetOf<String>()
                    if (needsCamera && cameraOk) grant.add(PermissionRequest.RESOURCE_VIDEO_CAPTURE)
                    if (needsMic && micOk) grant.add(PermissionRequest.RESOURCE_AUDIO_CAPTURE)
                    // Always include non-media resources in the original request.
                    resources.filter { it != PermissionRequest.RESOURCE_VIDEO_CAPTURE && it != PermissionRequest.RESOURCE_AUDIO_CAPTURE }
                        .forEach { grant.add(it) }
                    if (grant.isEmpty()) request.deny() else request.grant(grant.toTypedArray())
                } else next()
            }
            fun step(index: Int) {
                if (index >= pending.size) return
                val r = pending[index]
                if (r == "VIDEO_CAPTURE") {
                    decideFor(cameraPref, Manifest.permission.CAMERA, "Camera") { ok ->
                        finish(r, ok) { step(index + 1) }
                    }
                } else {
                    decideFor(micPref, Manifest.permission.RECORD_AUDIO, "Microphone") { ok ->
                        finish(r, ok) { step(index + 1) }
                    }
                }
            }
            step(0)
        }
    }

    private fun ensureAndroidPermission(permission: String, callback: (Boolean) -> Unit) {
        if (ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED) {
            callback(true); return
        }
        val requester = host.permissionRequester
        if (requester == null) { callback(false); return }
        requester(permission) { granted -> callback(granted) }
    }

    private fun grantLocation(origin: String?, callback: GeolocationPermissions.Callback?, retain: Boolean) {
        val fine = ContextCompat.checkSelfPermission(context, Manifest.permission.ACCESS_FINE_LOCATION) == PackageManager.PERMISSION_GRANTED
        val coarse = ContextCompat.checkSelfPermission(context, Manifest.permission.ACCESS_COARSE_LOCATION) == PackageManager.PERMISSION_GRANTED
        if (fine || coarse) {
            callback?.invoke(origin, true, retain)
            return
        }
        val requester = host.permissionRequester
        if (requester == null) {
            callback?.invoke(origin, false, false); return
        }
        requester(Manifest.permission.ACCESS_FINE_LOCATION) { granted ->
            callback?.invoke(origin, granted, retain && granted)
        }
    }

    private fun applyPagePolicies(view: WebView?) {
        val settings = host.currentSettings
        // WebRTC IP exposure + clipboard gating are enforced with JS shims
        // because stock WebView exposes no API for either.
        val scripts = mutableListOf<String>()
        if (settings.webRtcPolicy == BrowserSettings.WEBRTC_DISABLE) {
            scripts.add(
                "try{Object.defineProperty(navigator,'mediaDevices',{value:undefined,configurable:true});}" +
                    "catch(e){}"
            )
        }
        if (settings.clipboardPolicy == BrowserSettings.CLIPBOARD_BLOCK) {
            scripts.add(
                "try{if(navigator.clipboard){navigator.clipboard.readText=()=>Promise.reject(new Error('blocked'));" +
                    "navigator.clipboard.writeText=()=>Promise.reject(new Error('blocked'));}}catch(e){}"
            )
        }
        if (scripts.isNotEmpty()) {
            view?.evaluateJavascript(scripts.joinToString("\n"), null)
        }
    }

    private fun sslErrorName(code: Int): String = when (code) {
        SslError.SSL_DATE_INVALID -> "Certificate date invalid"
        SslError.SSL_EXPIRED -> "Certificate expired"
        SslError.SSL_IDMISMATCH -> "Certificate host mismatch"
        SslError.SSL_NOTYETVALID -> "Certificate not yet valid"
        SslError.SSL_UNTRUSTED -> "Untrusted certificate"
        SslError.SSL_INVALID -> "Invalid certificate"
        else -> "SSL error $code"
    }

    @Suppress("unused")
    private fun isActivity(): Boolean = context is Activity

    @Suppress("unused")
    private fun groupParent(wv: WebView): ViewGroup? = wv.parent as? ViewGroup

    @Suppress("unused")
    private fun mimeFromIntent(intent: Intent): String = intent.type ?: "*/*"

    @Suppress("unused")
    private fun buildInfo(): String = Build.MODEL
}
