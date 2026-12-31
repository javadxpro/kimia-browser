package org.kimia.browser.ui

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.core.content.ContextCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import kotlinx.coroutines.launch
import org.kimia.browser.R
import org.kimia.browser.core.model.ReadingItem
import org.kimia.browser.core.model.SitePermission
import org.kimia.browser.core.url.UrlUtils
import org.kimia.browser.ui.bookmarks.BookmarksScreen
import org.kimia.browser.ui.browser.BrowserScreen
import org.kimia.browser.ui.browser.BrowserViewModel
import org.kimia.browser.ui.downloads.DownloadsScreen
import org.kimia.browser.ui.history.HistoryScreen
import org.kimia.browser.ui.privacy.PrivacyScreen
import org.kimia.browser.ui.qr.QrCreateScreen
import org.kimia.browser.ui.qr.QrScanScreen
import org.kimia.browser.ui.reader.ReaderScreen
import org.kimia.browser.ui.reader.ReadingListScreen
import org.kimia.browser.ui.settings.SettingsScreen
import org.kimia.browser.ui.tabs.TabsScreen
import org.kimia.browser.ui.theme.KimiaTheme
import org.kimia.browser.ui.translate.TranslateScreen
import org.kimia.browser.web.WebHost
import org.kimia.browser.ui.components.KimiaBackground

private enum class Dest {
    BROWSER, TABS, BOOKMARKS, HISTORY, DOWNLOADS, SETTINGS, PRIVACY,
    READER, READING_LIST, TRANSLATE, QR_SCAN, QR_CREATE
}

@Composable
fun KimiaApp(vm: BrowserViewModel, externalDest: String? = null) {
    val settings by vm.settings.collectAsState()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val snackbar = remember { SnackbarHostState() }

    var dest by remember { mutableStateOf(Dest.BROWSER) }
    var backStack by remember { mutableStateOf<List<Dest>>(emptyList()) }
    var readerTabId by remember { mutableStateOf<String?>(null) }
    var readerItem by remember { mutableStateOf<ReadingItem?>(null) }
    var translatePrefill by remember { mutableStateOf<String?>(null) }
    var qrCreateUrl by remember { mutableStateOf("") }

    fun navigate(to: Dest) {
        if (to == dest) return
        backStack = backStack + dest
        dest = to
    }
    fun goBack() {
        val prev = backStack.lastOrNull()
        if (prev == null) {
            dest = Dest.BROWSER
        } else {
            backStack = backStack.dropLast(1)
            dest = prev
        }
    }

    // External navigation requests (e.g. from the embedded Flutter UI via
    // MainActivity's "kimia_dest" extra). Applied once per distinct value.
    LaunchedEffect(externalDest) {
        val target = when (externalDest) {
            "BOOKMARKS" -> Dest.BOOKMARKS
            "HISTORY" -> Dest.HISTORY
            "DOWNLOADS" -> Dest.DOWNLOADS
            "SETTINGS" -> Dest.SETTINGS
            "TABS" -> Dest.TABS
            else -> null
        }
        if (target != null) navigate(target)
    }

    // ------------------------------------------------------------ WebHost
    val webHost = remember {
        WebHost(context.applicationContext, vm.webCallbacks)
    }
    var pendingPermission by remember { mutableStateOf<Pair<String, (Boolean) -> Unit>?>(null) }
    var pendingFileCallback by remember { mutableStateOf<((Uri?) -> Unit)?>(null) }

    val permissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { grantedSystem ->
        val pending = pendingPermission ?: return@rememberLauncherForActivityResult
        pendingPermission = null
        val (permission, callback) = pending
        val selfGranted = ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED
        val coarseGranted = permission == Manifest.permission.ACCESS_FINE_LOCATION &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.ACCESS_COARSE_LOCATION) == PackageManager.PERMISSION_GRANTED
        callback(grantedSystem || selfGranted || coarseGranted)
    }
    val fileLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) { result ->
        val callback = pendingFileCallback ?: return@rememberLauncherForActivityResult
        pendingFileCallback = null
        val data = result.data
        val uri = data?.data
            ?: data?.clipData?.let { if (it.itemCount > 0) it.getItemAt(0).uri else null }
        callback(if (result.resultCode == android.app.Activity.RESULT_OK) uri else null)
    }

    androidx.compose.runtime.SideEffect {
        webHost.permissionRequester = { permission, callback ->
            pendingPermission = permission to callback
            permissionLauncher.launch(permission)
        }
        webHost.fileChooserLauncher = { intent, callback ->
            pendingFileCallback = callback
            fileLauncher.launch(intent)
        }
        vm.attachWebHost(webHost)
    }

    DisposableEffect(Unit) {
        onDispose { vm.onActivityDestroyed() }
    }

    // ------------------------------------------------- fullscreen / immersive
    val activity = context as? android.app.Activity
    LaunchedEffect(settings.fullScreenBrowsing, settings.immersiveMode) {
        val act = activity ?: return@LaunchedEffect
        if (settings.fullScreenBrowsing) {
            act.window.addFlags(WindowManager.LayoutParams.FLAG_FULLSCREEN)
        } else {
            act.window.clearFlags(WindowManager.LayoutParams.FLAG_FULLSCREEN)
        }
        val controller = WindowInsetsControllerCompat(act.window, act.window.decorView)
        if (settings.immersiveMode) {
            controller.systemBarsBehavior =
                WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            controller.hide(WindowInsetsCompat.Type.systemBars())
        } else {
            controller.show(WindowInsetsCompat.Type.systemBars())
        }
        @Suppress("UNUSED_EXPRESSION") Build.VERSION.SDK_INT
        @Suppress("UNUSED_EXPRESSION") WindowCompat::class
    }

    // ------------------------------------------------------------- messages
    LaunchedEffect(Unit) {
        vm.messages.collect { message ->
            snackbar.showSnackbar(message)
        }
    }

    BackHandler(enabled = dest != Dest.BROWSER) { goBack() }

    KimiaTheme(settings = settings) {
        Surface(
            modifier = Modifier
                .fillMaxSize()
                .windowInsetsPadding(WindowInsets.safeDrawing),
            color = MaterialTheme.colorScheme.background
        ) {
            Box(Modifier.fillMaxSize()) {
                KimiaBackground(Modifier.fillMaxSize())
                when (dest) {
                    Dest.BROWSER -> BrowserScreen(
                        vm = vm,
                        onOpenTabs = { navigate(Dest.TABS) },
                        onOpenBookmarks = { navigate(Dest.BOOKMARKS) },
                        onOpenHistory = { navigate(Dest.HISTORY) },
                        onOpenDownloads = { navigate(Dest.DOWNLOADS) },
                        onOpenSettings = { navigate(Dest.SETTINGS) },
                        onOpenPrivacy = { navigate(Dest.PRIVACY) },
                        onOpenReader = { tabId ->
                            readerTabId = tabId
                            readerItem = null
                            navigate(Dest.READER)
                        },
                        onOpenReadingList = { navigate(Dest.READING_LIST) },
                        onOpenTranslate = { text ->
                            translatePrefill = text
                            navigate(Dest.TRANSLATE)
                        },
                        onScanQr = { navigate(Dest.QR_SCAN) },
                        onCreateQr = { url ->
                            qrCreateUrl = url
                            navigate(Dest.QR_CREATE)
                        }
                    )
                    Dest.TABS -> TabsScreen(
                        vm = vm,
                        onBack = { goBack() },
                        onOpenTab = { dest = Dest.BROWSER; backStack = emptyList() },
                        onOpenHome = { dest = Dest.BROWSER; backStack = emptyList() }
                    )
                    Dest.BOOKMARKS -> BookmarksScreen(
                        vm = vm,
                        onBack = { goBack() },
                        onOpenUrl = { url ->
                            vm.openUrlInNewTab(url)
                            dest = Dest.BROWSER
                            backStack = emptyList()
                        }
                    )
                    Dest.HISTORY -> HistoryScreen(
                        vm = vm,
                        onBack = { goBack() },
                        onOpenUrl = { url ->
                            val tab = vm.tabState.value.tabs.firstOrNull { it.id == vm.tabState.value.selectedTabId }
                            if (tab != null) vm.navigateTo(tab.id, url) else vm.openUrlInNewTab(url)
                            dest = Dest.BROWSER
                            backStack = emptyList()
                        }
                    )
                    Dest.DOWNLOADS -> DownloadsScreen(vm = vm, onBack = { goBack() })
                    Dest.SETTINGS -> SettingsScreen(vm = vm, onBack = { goBack() })
                    Dest.PRIVACY -> PrivacyScreen(
                        vm = vm,
                        onBack = { goBack() },
                        onOpenSettings = { navigate(Dest.SETTINGS) }
                    )
                    Dest.READER -> ReaderScreen(
                        vm = vm,
                        tabId = readerTabId,
                        savedItem = readerItem,
                        onBack = { goBack() },
                        onOpenTranslate = { text ->
                            translatePrefill = text
                            navigate(Dest.TRANSLATE)
                        },
                        onOpenUrl = { url ->
                            readerTabId?.let { vm.navigateTo(it, url) } ?: vm.openUrlInNewTab(url)
                            dest = Dest.BROWSER
                            backStack = emptyList()
                        }
                    )
                    Dest.READING_LIST -> ReadingListScreen(
                        vm = vm,
                        onBack = { goBack() },
                        onOpenItem = { item ->
                            readerItem = item
                            readerTabId = null
                            navigate(Dest.READER)
                        }
                    )
                    Dest.TRANSLATE -> TranslateScreen(
                        vm = vm,
                        prefill = translatePrefill,
                        onBack = { goBack() }
                    )
                    Dest.QR_SCAN -> QrScanScreen(
                        vm = vm,
                        onBack = { goBack() },
                        onOpenUrl = { url ->
                            vm.openUrlInNewTab(url)
                            dest = Dest.BROWSER
                            backStack = emptyList()
                        }
                    )
                    Dest.QR_CREATE -> QrCreateScreen(
                        vm = vm,
                        initialUrl = qrCreateUrl,
                        onBack = { goBack() }
                    )
                }

                SnackbarHost(
                    hostState = snackbar,
                    modifier = Modifier
                        .align(androidx.compose.ui.Alignment.BottomCenter)
                        .padding(bottom = 72.dp)
                )
            }
        }

        // Web permission prompt (camera / microphone / location).
        val ask by vm.permissionAsk.collectAsState()
        ask?.let { request ->
            AlertDialog(
                onDismissRequest = { vm.answerPermissionAsk(false) },
                title = { Text(request.host) },
                text = {
                    Text(
                        when (request.resourceLabel) {
                            "Camera" -> "Allow access to your camera?"
                            "Microphone" -> "Allow access to your microphone?"
                            "Location" -> "Allow access to your location?"
                            else -> "Allow ${request.resourceLabel} access on this site?"
                        }
                    )
                },
                confirmButton = {
                    TextButton(onClick = {
                        if (settings.rememberSitePermissions) {
                            val host = request.host
                            scope.launch {
                                runCatching {
                                    vm.app.siteSettings.upsert(host) { row ->
                                        when (request.resourceLabel) {
                                            "Camera" -> row.cameraPermission = SitePermission.ALLOW
                                            "Microphone" -> row.microphonePermission = SitePermission.ALLOW
                                            "Location" -> row.locationPermission = SitePermission.ALLOW
                                        }
                                    }
                                }
                            }
                        }
                        vm.answerPermissionAsk(true)
                    }) { Text(stringResource(R.string.allow)) }
                },
                dismissButton = {
                    TextButton(onClick = {
                        if (settings.rememberSitePermissions) {
                            val host = request.host
                            scope.launch {
                                runCatching {
                                    vm.app.siteSettings.upsert(host) { row ->
                                        when (request.resourceLabel) {
                                            "Camera" -> row.cameraPermission = SitePermission.BLOCK
                                            "Microphone" -> row.microphonePermission = SitePermission.BLOCK
                                            "Location" -> row.locationPermission = SitePermission.BLOCK
                                        }
                                    }
                                }
                            }
                        }
                        vm.answerPermissionAsk(false)
                    }) { Text(stringResource(R.string.deny)) }
                }
            )
        }
    }
    @Suppress("unused") val unusedIntent = Intent::class
    @Suppress("unused") val unusedHostFn = UrlUtils::class
}
