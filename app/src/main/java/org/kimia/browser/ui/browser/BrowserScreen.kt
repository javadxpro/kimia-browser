package org.kimia.browser.ui.browser

import android.app.Activity
import android.app.PictureInPictureParams
import android.content.Context
import android.util.Rational
import android.view.ViewGroup
import android.widget.FrameLayout
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.ArrowForward
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Bookmark
import androidx.compose.material.icons.filled.BookmarkBorder
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.CloudDownload
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.DesktopWindows
import androidx.compose.material.icons.filled.FindInPage
import androidx.compose.material.icons.filled.History
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.Language
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.LockOpen
import androidx.compose.material.icons.filled.MenuBook
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.OpenInBrowser
import androidx.compose.material.icons.filled.PictureInPictureAlt
import androidx.compose.material.icons.filled.QrCode
import androidx.compose.material.icons.filled.QrCodeScanner
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Share
import androidx.compose.material.icons.filled.Shield
import androidx.compose.material.icons.filled.Translate
import androidx.compose.material.icons.filled.TabUnselected
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.material3.LinearProgressIndicator
import org.kimia.browser.ui.theme.LocalReduceAnimations
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isAltPressed
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.swiperefreshlayout.widget.SwipeRefreshLayout
import kotlinx.coroutines.launch
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import org.kimia.browser.R
import org.kimia.browser.core.settings.BrowserSettings
import org.kimia.browser.core.url.UrlUtils
import org.kimia.browser.ui.components.FaviconImage
import org.kimia.browser.ui.components.KimiaIconButton
import org.kimia.browser.ui.home.HomeScreen
import org.kimia.browser.util.AppIntents
import org.kimia.browser.web.TrustChoice

@Composable
fun BrowserScreen(
    vm: BrowserViewModel,
    onOpenTabs: () -> Unit,
    onOpenBookmarks: () -> Unit,
    onOpenHistory: () -> Unit,
    onOpenDownloads: () -> Unit,
    onOpenSettings: () -> Unit,
    onOpenPrivacy: () -> Unit,
    onOpenReader: (String) -> Unit,
    onOpenReadingList: () -> Unit,
    onOpenTranslate: (String?) -> Unit,
    onScanQr: () -> Unit,
    onCreateQr: (String) -> Unit
) {
    val context = LocalContext.current
    val activity = context as? Activity
    val settings by vm.settings.collectAsState()
    val tabState by vm.tabState.collectAsState()
    val progressMap by vm.progress.collectAsState()
    val navMap by vm.navigation.collectAsState()
    val secureMap by vm.securePages.collectAsState()
    val sslBlocked by vm.sslBlocked.collectAsState()
    val fullscreenView by vm.fullscreenView.collectAsState()
    val longPress by vm.longPress.collectAsState()
    val scope = rememberCoroutineScope()
    val keyboard = LocalSoftwareKeyboardController.current

    val selected = tabState.tabs.firstOrNull { it.id == tabState.selectedTabId }
    val isBottomToolbar = settings.toolbarPosition == BrowserSettings.TOOLBAR_BOTTOM
    val isHome = selected == null || vm.isHomeUrl(selected.url)
    val progress = selected?.let { progressMap[it.id] ?: 0 } ?: 0
    val navPair = selected?.let { navMap[it.id] } ?: (false to false)
    val isSecure = selected?.let { secureMap[it.id] } ?: false

    var menuOpen by remember { mutableStateOf(false) }
    var findVisible by remember { mutableStateOf(false) }
    var findQuery by remember { mutableStateOf("") }
    val omniboxFocus = remember { FocusRequester() }
    var omniboxFocused by remember { mutableStateOf(false) }

    // Long-press context menu state
    var longPressText by remember { mutableStateOf("") }

    BackHandler(enabled = fullscreenView == null) {
        when {
            selected != null && navPair.first && !isHome -> vm.goBack()
            else -> activity?.finish()
        }
    }

    // External keyboard shortcuts (Ctrl+T/W/L/R, Alt+arrows).
    val keyboardModifiers = Modifier.onPreviewKeyEvent { event ->
        if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
        when {
            event.isCtrlPressed && event.key == Key.T -> { vm.newTab(); true }
            event.isCtrlPressed && event.key == Key.W -> { selected?.let { vm.closeTab(it.id) }; true }
            event.isCtrlPressed && event.key == Key.L -> {
                runCatching { omniboxFocus.requestFocus() }; true
            }
            event.isCtrlPressed && event.key == Key.R -> { vm.reload(); true }
            event.isAltPressed && event.key == Key.DirectionLeft -> { vm.goBack(); true }
            event.isAltPressed && event.key == Key.DirectionRight -> { vm.goForward(); true }
            else -> false
        }
    }

    Column(Modifier.fillMaxSize().then(keyboardModifiers)) {
        if (!isBottomToolbar) {
            BrowserToolbar(
                vm = vm,
                tab = selected,
                isHome = isHome,
                progress = progress,
                isSecure = isSecure,
                canGoBack = navPair.first,
                canGoForward = navPair.second,
                focusRequester = omniboxFocus,
                onFocusChanged = { omniboxFocused = it },
                onOpenTabs = onOpenTabs,
                onOpenMenu = { menuOpen = true }
            )
        }

        Box(Modifier.weight(1f).fillMaxWidth()) {
            when {
                fullscreenView != null -> {
                    Box(Modifier.fillMaxSize().background(Color.Black)) {
                        AndroidView(
                            factory = { ctx ->
                                FrameLayout(ctx).also { frame ->
                                    val view = fullscreenView!!
                                    (view.parent as? ViewGroup)?.removeView(view)
                                    frame.addView(view)
                                }
                            },
                            modifier = Modifier.fillMaxSize()
                        )
                        Row(
                            Modifier.align(Alignment.TopEnd).padding(8.dp),
                            horizontalArrangement = Arrangement.spacedBy(8.dp)
                        ) {
                            IconButton(
                                onClick = { enterPip(activity) },
                                modifier = Modifier.background(Color.Black.copy(alpha = 0.5f), RoundedCornerShape(12.dp))
                            ) {
                                Icon(Icons.Filled.PictureInPictureAlt, contentDescription = "Picture in picture", tint = Color.White)
                            }
                            IconButton(
                                onClick = {
                                    selected?.let { vm.webHost.evaluate(it.id, "if(document.exitFullscreen){document.exitFullscreen().catch(()=>{})}") }
                                },
                                modifier = Modifier.background(Color.Black.copy(alpha = 0.5f), RoundedCornerShape(12.dp))
                            ) {
                                Icon(Icons.Filled.Close, contentDescription = stringResource(R.string.close), tint = Color.White)
                            }
                        }
                    }
                }
                sslBlocked != null && selected != null && sslBlocked!!.tabId == selected.id -> {
                    SslErrorPage(
                        vm = vm,
                        url = sslBlocked!!.url,
                        message = sslBlocked!!.message,
                        onGoHome = { vm.dismissSslBlockage(); vm.navigateHome(selected.id) }
                    )
                }
                selected == null || isHome -> {
                    val tabId = selected?.id ?: "home"
                    HomeScreen(
                        vm = vm,
                        tabId = tabId,
                        onOpenUrl = { url -> selected?.let { vm.navigateTo(it.id, url) } },
                        onFocusSearch = {
                            runCatching { omniboxFocus.requestFocus() }
                            keyboard?.show()
                        },
                        onOpenBookmarks = onOpenBookmarks,
                        onOpenDownloads = onOpenDownloads,
                        onOpenHistory = onOpenHistory,
                        onOpenReadingList = onOpenReadingList,
                        onScanQr = onScanQr,
                        onOpenTranslate = { onOpenTranslate(null) },
                        onOpenSettings = onOpenSettings
                    )
                }
                else -> {
                    val tab = selected
                    WebContent(
                        vm = vm,
                        tabId = tab.id,
                        pullToRefresh = settings.pullToRefreshEnabled,
                        progress = progress
                    )
                    if (progress in 1..99) {
                        LinearProgressIndicator(
                            progress = { progress / 100f },
                            modifier = Modifier.align(Alignment.TopCenter).fillMaxWidth(),
                            color = MaterialTheme.colorScheme.primary,
                            trackColor = MaterialTheme.colorScheme.surfaceContainerHighest
                        )
                    }
                    if (tab.isPrivate) {
                        Surface(
                            color = MaterialTheme.colorScheme.secondaryContainer,
                            shape = RoundedCornerShape(bottomStart = 12.dp, bottomEnd = 12.dp),
                            modifier = Modifier.align(Alignment.TopCenter)
                        ) {
                            Row(Modifier.padding(horizontal = 12.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                                Icon(Icons.Filled.Lock, contentDescription = null, Modifier.size(14.dp))
                                Spacer(Modifier.width(6.dp))
                                Text(stringResource(R.string.private_tab), style = MaterialTheme.typography.labelMedium)
                            }
                        }
                    }
                }
            }
        }

        if (isBottomToolbar) {
            BrowserToolbar(
                vm = vm,
                tab = selected,
                isHome = isHome,
                progress = progress,
                isSecure = isSecure,
                canGoBack = navPair.first,
                canGoForward = navPair.second,
                focusRequester = omniboxFocus,
                onFocusChanged = { omniboxFocused = it },
                onOpenTabs = onOpenTabs,
                onOpenMenu = { menuOpen = true }
            )
        }
    }

    if (findVisible && selected != null && !isHome) {
        Box(Modifier.fillMaxSize().padding(top = if (isBottomToolbar) 8.dp else 108.dp), contentAlignment = Alignment.TopCenter) {
            Card(shape = RoundedCornerShape(20.dp), modifier = Modifier.padding(horizontal = 16.dp)) {
                Row(Modifier.padding(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    OutlinedTextField(
                        value = findQuery,
                        onValueChange = {
                            findQuery = it
                            vm.webHost.findAll(selected.id, it)
                        },
                        placeholder = { Text(stringResource(R.string.menu_find_in_page)) },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                        leadingIcon = { Icon(Icons.Filled.Search, contentDescription = null) }
                    )
                    KimiaIconButton(Icons.Filled.Close, stringResource(R.string.close)) {
                        vm.webHost.clearFind(selected.id)
                        findQuery = ""
                        findVisible = false
                    }
                }
            }
        }
    }

    if (menuOpen && selected != null) {
        BrowserMenuDialog(
            vm = vm,
            tab = selected,
            onDismiss = { menuOpen = false },
            onOpenTabs = { menuOpen = false; onOpenTabs() },
            onOpenBookmarks = { menuOpen = false; onOpenBookmarks() },
            onOpenHistory = { menuOpen = false; onOpenHistory() },
            onOpenDownloads = { menuOpen = false; onOpenDownloads() },
            onOpenSettings = { menuOpen = false; onOpenSettings() },
            onOpenPrivacy = { menuOpen = false; onOpenPrivacy() },
            onOpenReader = { menuOpen = false; onOpenReader(selected.id) },
            onFindInPage = { menuOpen = false; findVisible = true },
            onTranslatePage = {
                menuOpen = false
                scope.launch {
                    val extraction = vm.extractReader(selected.id)
                    val text = extraction?.plainText?.takeIf { it.isNotBlank() }
                        ?: vm.webHost.selectedText(selected.id)
                    onOpenTranslate(text)
                }
            },
            onScanQr = { menuOpen = false; onScanQr() },
            onCreateQr = { menuOpen = false; onCreateQr(selected.url) }
        )
    }

    // Download-location confirmation (Settings > Downloads > Ask where to save)
    val pendingDownload by vm.pendingDownload.collectAsState()
    val treeLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) {
            runCatching {
                context.contentResolver.takePersistableUriPermission(
                    uri, android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION or android.content.Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                )
            }
            vm.confirmPendingDownload(uri.toString())
        } else {
            vm.confirmPendingDownload(null)
        }
    }
    pendingDownload?.let { pending ->
        AlertDialog(
            onDismissRequest = { vm.dismissPendingDownload() },
            title = { Text(pending.fileName, maxLines = 2, overflow = TextOverflow.Ellipsis) },
            text = { Text(UrlUtils.displayHost(pending.url)) },
            confirmButton = {
                TextButton(onClick = { vm.confirmPendingDownload(null) }) { Text(stringResource(R.string.downloads)) }
            },
            dismissButton = {
                Row {
                    TextButton(onClick = { treeLauncher.launch(null) }) { Text("Choose folder…") }
                    TextButton(onClick = { vm.dismissPendingDownload() }) { Text(stringResource(R.string.cancel)) }
                }
            }
        )
    }

    // External-app confirmation (Settings > Security / General)
    val externalAsk by vm.externalAsk.collectAsState()
    externalAsk?.let { url ->
        AlertDialog(
            onDismissRequest = { vm.dismissExternalAsk() },
            title = { Text("Open in another app?") },
            text = { Text(url, maxLines = 3, overflow = TextOverflow.Ellipsis) },
            confirmButton = {
                TextButton(onClick = { vm.confirmExternalAsk() }) { Text(stringResource(R.string.open_link)) }
            },
            dismissButton = {
                TextButton(onClick = { vm.dismissExternalAsk() }) { Text(stringResource(R.string.cancel)) }
            }
        )
    }

    // Site-trust confirmation: unrecognized sites ask before loading
    // (dismissing the dialog counts as "block" — the safe default).
    val trustAsk by vm.trustAsk.collectAsState()
    trustAsk?.let { ask ->
        AlertDialog(
            onDismissRequest = { vm.answerTrustAsk(TrustChoice.BLOCK) },
            title = { Text(stringResource(R.string.site_trust_prompt_title)) },
            text = { Text(stringResource(R.string.site_trust_ask_msg, ask.host)) },
            confirmButton = {
                TextButton(onClick = { vm.answerTrustAsk(TrustChoice.ALLOW_ONCE) }) {
                    Text(stringResource(R.string.site_trust_allow_once))
                }
            },
            dismissButton = {
                Row {
                    TextButton(onClick = { vm.answerTrustAsk(TrustChoice.ALLOW_ALWAYS) }) {
                        Text(stringResource(R.string.site_trust_allow_always))
                    }
                    TextButton(onClick = { vm.answerTrustAsk(TrustChoice.BLOCK) }) {
                        Text(stringResource(R.string.site_trust_block))
                    }
                }
            }
        )
    }

    // Blocked-site notice (site is on the user's block list)
    val blockedNotice by vm.siteBlockedNotice.collectAsState()
    blockedNotice?.let { hostName ->
        AlertDialog(
            onDismissRequest = { vm.dismissSiteBlockedNotice() },
            title = { Text(stringResource(R.string.site_trust_blocked_title)) },
            text = { Text(stringResource(R.string.site_trust_blocked_msg, hostName)) },
            confirmButton = {
                TextButton(onClick = { vm.dismissSiteBlockedNotice() }) { Text(stringResource(R.string.ok)) }
            }
        )
    }

    longPress?.let { event ->
        val tab = tabState.tabs.firstOrNull { it.id == event.tabId }
        if (tab != null) {
            LaunchedEffect(event) {
                if (event.kind == "text" || event.kind == "other") {
                    longPressText = vm.webHost.selectedText(event.tabId)
                }
            }
            LongPressDialog(
                vm = vm,
                tabId = event.tabId,
                kind = event.kind,
                extra = event.extra,
                selectedText = longPressText,
                onDismiss = { vm.consumeLongPress(); longPressText = "" },
                onOpenTranslate = { text -> vm.consumeLongPress(); onOpenTranslate(text) }
            )
        } else {
            LaunchedEffect(event) { vm.consumeLongPress() }
        }
    }
}

private fun enterPip(activity: Activity?) {
    val act = activity ?: return
    runCatching {
        val params = PictureInPictureParams.Builder()
            .setAspectRatio(Rational(16, 9))
            .build()
        act.enterPictureInPictureMode(params)
    }
}

@Composable
private fun WebContent(vm: BrowserViewModel, tabId: String, pullToRefresh: Boolean, progress: Int) {
    val tabState by vm.tabState.collectAsState()
    val tab = tabState.tabs.firstOrNull { it.id == tabId } ?: return
    var container by remember { mutableStateOf<FrameLayout?>(null) }

    LaunchedEffect(tabId) {
        container?.let { vm.webHost.bind(tab, it) }
    }

    AndroidView(
        factory = { ctx ->
            SwipeRefreshLayout(ctx).apply {
                val frame = FrameLayout(ctx)
                frame.layoutParams = ViewGroup.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.MATCH_PARENT
                )
                addView(frame)
                container = frame
                vm.webHost.bind(tab, frame)
                setOnRefreshListener { vm.reload() }
            }
        },
        update = { layout ->
            layout.isEnabled = pullToRefresh
            layout.isRefreshing = progress in 1..99
            container?.let { frame ->
                if (vm.webHost.webView(tabId)?.parent !== frame) {
                    vm.webHost.bind(tab, frame)
                }
            }
        },
        modifier = Modifier.fillMaxSize()
    )
}

@Composable
private fun BrowserToolbar(
    vm: BrowserViewModel,
    tab: org.kimia.browser.core.tabs.BrowserTab?,
    isHome: Boolean,
    progress: Int,
    isSecure: Boolean,
    canGoBack: Boolean,
    canGoForward: Boolean,
    focusRequester: FocusRequester,
    onFocusChanged: (Boolean) -> Unit,
    onOpenTabs: () -> Unit,
    onOpenMenu: () -> Unit
) {
    val settings by vm.settings.collectAsState()
    val tabCount = vm.tabState.collectAsState().value.tabs.size
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val keyboard = LocalSoftwareKeyboardController.current

    var query by remember(tab?.id) { mutableStateOf(displayUrl(tab)) }
    var focused by remember(tab?.id) { mutableStateOf(false) }
    var suggestions by remember(tab?.id) { mutableStateOf<List<OmniboxSuggestion>>(emptyList()) }

    var toolbarBookmarked by remember(tab?.id, tab?.url) { mutableStateOf(false) }
    LaunchedEffect(tab?.id, tab?.url) {
        val u = tab?.url
        toolbarBookmarked = u != null && !vm.isHomeUrl(u) &&
            runCatching { vm.app.bookmarks.findForUrl(u) != null }.getOrDefault(false)
    }

    // Keep the omnibox in sync with navigations while it is not being edited.
    LaunchedEffect(tab?.url, tab?.title, tab?.id) {
        if (!focused) query = displayUrl(tab)
    }

    LaunchedEffect(query, focused) {
        if (!focused || tab == null) {
            suggestions = emptyList()
            return@LaunchedEffect
        }
        kotlinx.coroutines.delay(180)
        suggestions = vm.omniboxSuggestions(query, tab.isPrivate)
    }

    Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, shadowElevation = 2.dp) {
        Column(
            Modifier
                .fillMaxWidth()
                .then(
                    if (settings.swipeTabsEnabled && tab != null) {
                        Modifier.pointerInput(tab.id) {
                            var totalDrag = 0f
                            detectHorizontalDragGestures(
                                onDragStart = { totalDrag = 0f },
                                onHorizontalDrag = { change, dragAmount ->
                                    totalDrag += dragAmount
                                    change.consume()
                                },
                                onDragEnd = {
                                    val tabs = vm.tabState.value.tabs
                                    val index = tabs.indexOfFirst { it.id == tab.id }
                                    when {
                                        totalDrag > 220f && index > 0 -> vm.selectTab(tabs[index - 1].id)
                                        totalDrag < -220f && index in 0 until tabs.size - 1 -> vm.selectTab(tabs[index + 1].id)
                                    }
                                }
                            )
                        }
                    } else Modifier
                )
        ) {
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(2.dp)
            ) {
                if (settings.showHomeButton) {
                    KimiaIconButton(Icons.Filled.Home, stringResource(R.string.home), enabled = tab != null) {
                        tab?.let { vm.navigateHome(it.id) }
                    }
                }
                Box(Modifier.weight(1f)) {
                    OutlinedTextField(
                        value = query,
                        onValueChange = { query = it },
                        placeholder = { Text(stringResource(R.string.search_hint)) },
                        singleLine = true,
                        shape = RoundedCornerShape(28.dp),
                        colors = OutlinedTextFieldDefaults.colors(
                            focusedBorderColor = Color.Transparent,
                            unfocusedBorderColor = Color.Transparent,
                            disabledBorderColor = Color.Transparent,
                            focusedContainerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
                            unfocusedContainerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
                            disabledContainerColor = MaterialTheme.colorScheme.surfaceContainerHigh
                        ),
                        modifier = Modifier
                            .fillMaxWidth()
                            .focusRequester(focusRequester)
                            .onFocusChanged {
                                focused = it.isFocused
                                onFocusChanged(it.isFocused)
                                if (it.isFocused && (vm.isHomeUrl(tab?.url) || query.isBlank())) {
                                    query = ""
                                } else if (it.isFocused) {
                                    // Select-all feel: show the full URL for editing.
                                    query = tab?.url ?: query
                                }
                            },
                        leadingIcon = {
                            if (settings.showSecureConnectionIndicator && !isHome && tab != null) {
                                Icon(
                                    if (isSecure) Icons.Filled.Lock else Icons.Filled.LockOpen,
                                    contentDescription = stringResource(if (isSecure) R.string.secure_connection else R.string.insecure_connection),
                                    tint = if (isSecure) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error,
                                    modifier = Modifier.size(18.dp)
                                )
                            }
                        },
                        trailingIcon = {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                if (progress in 1..99) {
                                    IconButton(onClick = { vm.stopLoading() }) {
                                        Icon(Icons.Filled.Close, contentDescription = stringResource(R.string.cancel), modifier = Modifier.size(18.dp))
                                    }
                                } else if (query.isNotBlank() && !isHome) {
                                    IconButton(onClick = { tab?.let { vm.navigateTo(it.id, it.url) }; keyboard?.hide() }) {
                                        Icon(Icons.Filled.Refresh, contentDescription = stringResource(R.string.reload), modifier = Modifier.size(18.dp))
                                    }
                                }
                            }
                        },
                        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Go),
                        keyboardActions = KeyboardActions(onGo = {
                            val t = tab ?: return@KeyboardActions
                            if (query.isNotBlank()) {
                                vm.navigateTo(t.id, query)
                                focused = false
                                keyboard?.hide()
                            }
                        })
                    )
                }
            }

            Row(
                Modifier.fillMaxWidth().padding(horizontal = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceEvenly
            ) {
                KimiaIconButton(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back), enabled = canGoBack && !isHome) { vm.goBack() }
                KimiaIconButton(Icons.AutoMirrored.Filled.ArrowForward, stringResource(R.string.forward), enabled = canGoForward && !isHome) { vm.goForward() }
                if (settings.showBookmarksButton) {
                    val reduceAnim = LocalReduceAnimations.current
                    Crossfade(
                        targetState = toolbarBookmarked,
                        animationSpec = if (reduceAnim) snap() else tween(durationMillis = 180),
                        label = "bookmarkStar"
                    ) { filled ->
                        KimiaIconButton(
                            if (filled) Icons.Filled.Bookmark else Icons.Filled.BookmarkBorder,
                            stringResource(R.string.menu_bookmarks),
                            tint = if (filled) MaterialTheme.colorScheme.primary else Color.Unspecified
                        ) {
                            scope.launch {
                                val t = tab
                                if (t != null && !vm.isHomeUrl(t.url)) {
                                    val existing = vm.app.bookmarks.findForUrl(t.url)
                                    if (existing == null) {
                                        vm.app.bookmarks.add(t.title.ifBlank { t.url }, t.url)
                                        toolbarBookmarked = true
                                    } else {
                                        vm.app.bookmarks.delete(existing)
                                        toolbarBookmarked = false
                                    }
                                }
                            }
                        }
                    }
                }
                KimiaIconButton(Icons.Filled.Add, stringResource(R.string.new_tab)) { vm.newTab() }
                if (settings.showTabsButton) {
                    Box {
                        KimiaIconButton(Icons.Filled.TabUnselected, stringResource(R.string.tabs), onClick = onOpenTabs)
                        Surface(
                            color = MaterialTheme.colorScheme.primary,
                            shape = RoundedCornerShape(8.dp),
                            modifier = Modifier.align(Alignment.TopEnd).padding(top = 2.dp, end = 2.dp)
                        ) {
                            Text(
                                "$tabCount",
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onPrimary,
                                modifier = Modifier.padding(horizontal = 5.dp, vertical = 1.dp)
                            )
                        }
                    }
                }
                if (settings.showMenuButton) {
                    KimiaIconButton(Icons.Filled.MoreVert, "Menu", onClick = onOpenMenu)
                }
            }

            if (focused && suggestions.isNotEmpty() && tab != null) {
                Card(
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp),
                    shape = RoundedCornerShape(16.dp)
                ) {
                    LazyColumn(Modifier.fillMaxWidth().height(maxOf(120.dp, (suggestions.size * 52).dp))) {
                        items(suggestions) { sug ->
                            Row(
                                Modifier.fillMaxWidth().clickable {
                                    val t = tab
                                    if (sug.url != null) vm.navigateTo(t.id, sug.url)
                                    else if (sug.searchQuery != null) vm.navigateTo(t.id, sug.searchQuery)
                                    suggestions = emptyList()
                                    keyboard?.hide()
                                }.padding(horizontal = 14.dp, vertical = 10.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                when (sug.kind) {
                                    OmniboxSuggestion.Kind.HISTORY, OmniboxSuggestion.Kind.BOOKMARK ->
                                        FaviconImage(sug.url, size = 28.dp)
                                    else ->
                                        Icon(Icons.Filled.Search, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(28.dp).padding(3.dp))
                                }
                                Spacer(Modifier.width(12.dp))
                                Column(Modifier.weight(1f)) {
                                    Text(sug.title, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
                                    Text(sug.subtitle, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    @Suppress("unused") val unusedContext = context
}

private fun displayUrl(tab: org.kimia.browser.core.tabs.BrowserTab?): String {
    if (tab == null) return ""
    val url = tab.url
    return when {
        url.isBlank() || url == "about:blank" || url == "kimia://home" -> ""
        url.startsWith("http", ignoreCase = true) -> UrlUtils.displayHost(url) +
            url.removePrefix(UrlUtils.schemeOf(url)?.let { "$it://" } ?: "").let { rest ->
                val host = UrlUtils.hostOf(url) ?: ""
                val idx = rest.indexOf(host)
                if (idx >= 0) rest.substring(idx + host.length) else ""
            }
        else -> url
    }
}

@Composable
private fun SslErrorPage(vm: BrowserViewModel, url: String, message: String, onGoHome: () -> Unit) {
    Column(
        Modifier.fillMaxSize().padding(28.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center
    ) {
        Icon(Icons.Filled.LockOpen, contentDescription = null, Modifier.size(64.dp), tint = MaterialTheme.colorScheme.error)
        Spacer(Modifier.height(16.dp))
        Text("Secure connection problem", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold)
        Spacer(Modifier.height(10.dp))
        Text(message, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Spacer(Modifier.height(6.dp))
        Text(UrlUtils.displayHost(url), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
        Spacer(Modifier.height(20.dp))
        Text(
            "KIMIA Browser never bypasses certificate errors. This site was not loaded.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        Spacer(Modifier.height(24.dp))
        TextButton(onClick = onGoHome) { Text(stringResource(R.string.home)) }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun BrowserMenuDialog(
    vm: BrowserViewModel,
    tab: org.kimia.browser.core.tabs.BrowserTab,
    onDismiss: () -> Unit,
    onOpenTabs: () -> Unit,
    onOpenBookmarks: () -> Unit,
    onOpenHistory: () -> Unit,
    onOpenDownloads: () -> Unit,
    onOpenSettings: () -> Unit,
    onOpenPrivacy: () -> Unit,
    onOpenReader: () -> Unit,
    onFindInPage: () -> Unit,
    onTranslatePage: () -> Unit,
    onScanQr: () -> Unit,
    onCreateQr: () -> Unit
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val settings by vm.settings.collectAsState()
    var bookmarked by remember(tab.url) { mutableStateOf(false) }
    LaunchedEffect(tab.url) {
        bookmarked = runCatching { vm.app.bookmarks.findForUrl(tab.url) != null }.getOrDefault(false)
    }
    val isHome = vm.isHomeUrl(tab.url)

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        containerColor = MaterialTheme.colorScheme.surfaceContainerLow
    ) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp)) {
            Column(Modifier.padding(top = 4.dp, bottom = 10.dp)) {
                Text(tab.displayTitle, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleMedium)
                Text(UrlUtils.displayHost(tab.url), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            LazyColumn(Modifier.fillMaxWidth().height(430.dp)) {
                item { MenuItem(Icons.Filled.Add, stringResource(R.string.menu_new_tab)) { vm.newTab(); onDismiss() } }
                item { MenuItem(Icons.Filled.Lock, stringResource(R.string.menu_new_private_tab)) { vm.newTab(isPrivate = true); onDismiss() } }
                item { MenuItem(Icons.Filled.MenuBook, stringResource(R.string.reader_mode), enabled = !isHome) { onOpenReader() } }
                item { MenuItem(Icons.Filled.Translate, stringResource(R.string.menu_translate_page), enabled = !isHome) { onTranslatePage() } }
                item { MenuItem(Icons.Filled.FindInPage, stringResource(R.string.menu_find_in_page), enabled = !isHome) { onFindInPage() } }
                item {
                    MenuItem(
                        Icons.Filled.DesktopWindows,
                        stringResource(R.string.menu_desktop_site),
                        trailing = if (tab.desktopMode) "✓" else null,
                        enabled = !isHome
                    ) {
                        vm.setDesktopMode(tab.id, !tab.desktopMode); onDismiss()
                    }
                }
                item {
                    MenuItem(
                        if (bookmarked) Icons.Filled.Bookmark else Icons.Filled.BookmarkBorder,
                        stringResource(R.string.menu_add_bookmark),
                        enabled = !isHome
                    ) {
                        scope.launch {
                            if (bookmarked) {
                                vm.app.bookmarks.findForUrl(tab.url)?.let { vm.app.bookmarks.delete(it) }
                            } else {
                                vm.app.bookmarks.add(tab.title.ifBlank { tab.url }, tab.url)
                            }
                            onDismiss()
                        }
                    }
                }
                item { MenuItem(Icons.Filled.Share, stringResource(R.string.share_page), enabled = !isHome) { vm.shareCurrentPage(); onDismiss() } }
                item { MenuItem(Icons.Filled.ContentCopy, stringResource(R.string.menu_copy_link), enabled = !isHome) { vm.copyCurrentUrl(); onDismiss() } }
                item { MenuItem(Icons.Filled.OpenInBrowser, "Open in external app", enabled = !isHome) { vm.openExternalForCurrent(); onDismiss() } }
                item { MenuItem(Icons.Filled.QrCodeScanner, stringResource(R.string.scan_qr)) { onScanQr() } }
                item { MenuItem(Icons.Filled.QrCode, stringResource(R.string.create_qr), enabled = !isHome) { onCreateQr() } }
                item { MenuItem(Icons.Filled.Bookmark, stringResource(R.string.menu_bookmarks)) { onOpenBookmarks() } }
                item { MenuItem(Icons.Filled.History, stringResource(R.string.menu_history)) { onOpenHistory() } }
                item { MenuItem(Icons.Filled.CloudDownload, stringResource(R.string.menu_downloads)) { onOpenDownloads() } }
                item { MenuItem(Icons.Filled.Shield, stringResource(R.string.menu_privacy_center)) { onOpenPrivacy() } }
                item { MenuItem(Icons.Filled.Settings, stringResource(R.string.menu_settings)) { onOpenSettings() } }
                item { MenuItem(Icons.Filled.Info, stringResource(R.string.sec_about)) { onOpenSettings() } }
            }
            Spacer(Modifier.height(20.dp))
        }
    }
    @Suppress("unused") val s = settings
    @Suppress("unused") val ctx = context
}

@Composable
private fun MenuItem(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    label: String,
    trailing: String? = null,
    enabled: Boolean = true,
    onClick: () -> Unit
) {
    Row(
        Modifier.fillMaxWidth().clickable(enabled = enabled) { onClick() }.padding(vertical = 12.dp, horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Icon(icon, contentDescription = null, tint = if (enabled) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant)
        Spacer(Modifier.width(16.dp))
        Text(label, Modifier.weight(1f), color = if (enabled) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant)
        if (trailing != null) Text(trailing, color = MaterialTheme.colorScheme.primary)
    }
}

@Composable
private fun LongPressDialog(
    vm: BrowserViewModel,
    tabId: String,
    kind: String,
    extra: String?,
    selectedText: String,
    onDismiss: () -> Unit,
    onOpenTranslate: (String?) -> Unit
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val tab = vm.tabState.collectAsState().value.tabs.firstOrNull { it.id == tabId }
    val link = extra?.takeIf { it.isNotBlank() && (it.startsWith("http") || it.startsWith("https")) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(link?.let { UrlUtils.displayHost(it) } ?: selectedText.ifBlank { "Selection" }, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        text = {
            Column {
                if (link != null) {
                    DialogTextAction(stringResource(R.string.menu_open_in_new_tab)) {
                        vm.openUrlInNewTab(link, tab?.isPrivate == true); onDismiss()
                    }
                    DialogTextAction(stringResource(R.string.menu_copy_link)) {
                        AppIntents.copyToClipboard(context, "Link", link); onDismiss()
                    }
                    DialogTextAction(stringResource(R.string.share_page)) {
                        AppIntents.shareText(context, link, link); onDismiss()
                    }
                    if (kind == "image" || kind == "imageAnchor") {
                        DialogTextAction(stringResource(R.string.downloads)) {
                            tab?.let { vm.downloadFromLink(it, link) }; onDismiss()
                        }
                        DialogTextAction("Search by image") {
                            vm.imageSearchForUrl(link); onDismiss()
                        }
                    }
                }
                if (selectedText.isNotBlank()) {
                    DialogTextAction(stringResource(R.string.copy_text)) {
                        AppIntents.copyToClipboard(context, "Text", selectedText); onDismiss()
                    }
                    DialogTextAction(stringResource(R.string.search)) {
                        vm.searchSelectedText(selectedText); onDismiss()
                    }
                    DialogTextAction(stringResource(R.string.translate)) {
                        onOpenTranslate(selectedText)
                    }
                    DialogTextAction(stringResource(R.string.share_page)) {
                        AppIntents.shareText(context, "Text", selectedText); onDismiss()
                    }
                }
                if (link == null && selectedText.isBlank()) {
                    Text(stringResource(R.string.no_items))
                }
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } }
    )
    @Suppress("unused") val unusedScope = scope
}

@Composable
private fun DialogTextAction(label: String, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable { onClick() }.padding(vertical = 12.dp, horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(label, style = MaterialTheme.typography.bodyLarge)
    }
}
