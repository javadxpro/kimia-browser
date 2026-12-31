package org.kimia.browser

import android.app.PictureInPictureParams
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.os.Bundle
import android.util.Rational
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import kotlinx.coroutines.launch
import org.kimia.browser.ui.KimiaApp
import org.kimia.browser.ui.browser.BrowserViewModel
import java.util.Locale

/**
 * Single-activity entry point. The Compose UI ([KimiaApp]) owns navigation;
 * this activity handles intents, app language wrapping and PiP entry.
 */
class MainActivity : ComponentActivity() {

    private val vm: BrowserViewModel by viewModels()

    override fun attachBaseContext(newBase: Context) {
        // Language mirror is written synchronously by SettingsStore so the
        // correct locale is available before DataStore loads.
        val lang = newBase.getSharedPreferences("kimia_mirror", Context.MODE_PRIVATE)
            .getString("app_language", "system")
        val wrapped = when (lang) {
            "fa" -> wrapLocale(newBase, Locale("fa"))
            "en" -> wrapLocale(newBase, Locale.ENGLISH)
            else -> newBase
        }
        super.attachBaseContext(wrapped)
    }

    private fun wrapLocale(base: Context, locale: Locale): Context {
        val config = android.content.res.Configuration(base.resources.configuration)
        config.setLocale(locale)
        return base.createConfigurationContext(config)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // Clear-on-exit behavior is applied when the process/activity ends.
        setContent {
            KimiaApp(vm)
        }
        vm.handleIncomingIntent(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        vm.handleIncomingIntent(intent)
    }

    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        // Enter PiP automatically when leaving with a fullscreen video.
        if (vm.fullscreenView.value != null) {
            runCatching {
                enterPictureInPictureMode(
                    PictureInPictureParams.Builder()
                        .setAspectRatio(Rational(16, 9))
                        .build()
                )
            }
        }
    }

    override fun onStop() {
        super.onStop()
        if (isFinishing) {
            applyClearOnExit()
            vm.onActivityDestroyed()
        }
    }

    private fun applyClearOnExit() {
        val s = vm.settings.value
        val app = application as KimiaApplication
        app.appScope.launch {
            runCatching {
                if (s.clearHistoryOnExit) app.history.clearAll()
                if (vm::webHost.isInitialized) {
                    vm.webHost.clearWebData(
                        history = false,
                        cookies = s.clearCookiesOnExit,
                        cache = s.clearCacheOnExit,
                        formData = false
                    )
                }
            }
        }
    }

    companion object {
        @Suppress("unused")
        private fun unwrap(context: Context): Context {
            var ctx = context
            while (ctx is ContextWrapper) {
                if (ctx is ComponentActivity) return ctx
                ctx = ctx.baseContext
            }
            return context
        }
    }
}
