package org.kimia.browser.ui.flutter

import android.app.Activity
import android.content.Intent
import android.net.Uri
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodChannel
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.kimia.browser.KimiaApplication
import org.kimia.browser.MainActivity
import org.kimia.browser.data.prefs.SettingsStore

/**
 * MethodChannel bridge between the embedded Flutter UI and the Kotlin core.
 * Channel: `kimia/host`.
 *
 * Dart -> Kotlin:
 *  - `getHomeData`        -> { bookmarks, history, downloads, accent, themeMode }
 *  - `openUrl({url})`     -> opens the URL in a browser tab (ACTION_VIEW into
 *                            MainActivity) and finishes the Flutter activity.
 *  - `openDest({dest})`   -> navigates the Compose UI to a destination
 *                            (BOOKMARKS/HISTORY/DOWNLOADS/SETTINGS/TABS) and
 *                            finishes the Flutter activity.
 *
 * The bridge only *reads* app repositories and *navigates*; all privileged
 * work stays in the regular Kotlin services (RootEngine, DownloadEngine…).
 */
class KimiaFlutterBridge(
    private val activity: Activity,
    messenger: BinaryMessenger
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    init {
        MethodChannel(messenger, CHANNEL).setMethodCallHandler { call, result ->
            when (call.method) {
                "getHomeData" -> {
                    scope.launch {
                        val data = runCatching { homeData() }
                            .getOrDefault(emptyMap<String, Any>())
                        withContext(Dispatchers.Main) {
                            runCatching { result.success(data) }
                        }
                    }
                }
                "openUrl" -> {
                    val url = call.argument<String>("url")?.trim().orEmpty()
                    if (url.isEmpty()) {
                        result.error("BAD_URL", "URL is empty", null)
                    } else {
                        openBrowser(url)
                        result.success(null)
                    }
                }
                "openDest" -> {
                    val dest = call.argument<String>("dest")?.trim().orEmpty()
                    if (dest.isEmpty()) {
                        result.error("BAD_DEST", "Destination is empty", null)
                    } else {
                        openDest(dest)
                        result.success(null)
                    }
                }
                else -> result.notImplemented()
            }
        }
    }

    private suspend fun homeData(): Map<String, Any> {
        val app = activity.applicationContext as KimiaApplication
        val settings = SettingsStore(activity.applicationContext).current()
        return mapOf(
            "bookmarks" to runCatching { app.bookmarks.count() }.getOrDefault(0),
            "history" to runCatching { app.history.allList().size }.getOrDefault(0),
            "downloads" to runCatching { app.downloads.count() }.getOrDefault(0),
            "accent" to settings.accentColorArgb,
            "themeMode" to settings.themeMode
        )
    }

    private fun openBrowser(url: String) {
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
            setClass(activity, MainActivity::class.java)
            addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP)
        }
        activity.startActivity(intent)
        activity.finish()
    }

    private fun openDest(dest: String) {
        val intent = Intent(activity, MainActivity::class.java).apply {
            putExtra(EXTRA_DEST, dest)
            addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP)
        }
        activity.startActivity(intent)
        activity.finish()
    }

    companion object {
        const val CHANNEL = "kimia/host"
        const val EXTRA_DEST = "kimia_dest"

        fun register(activity: Activity, messenger: BinaryMessenger) {
            KimiaFlutterBridge(activity, messenger)
        }
    }
}
