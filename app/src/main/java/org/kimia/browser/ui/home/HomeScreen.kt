package org.kimia.browser.ui.home

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Bookmark
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.CloudDownload
import androidx.compose.material.icons.filled.HourglassEmpty
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.QrCodeScanner
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Translate
import androidx.compose.material3.Card
import androidx.compose.material3.IconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import org.kimia.browser.R
import org.kimia.browser.core.model.Bookmark
import org.kimia.browser.core.model.HistoryEntry
import org.kimia.browser.core.url.UrlUtils
import org.kimia.browser.ui.browser.BrowserViewModel
import org.kimia.browser.ui.components.FaviconImage
import org.kimia.browser.ui.components.rememberUriBitmap
import java.util.Calendar

@Composable
fun HomeScreen(
    vm: BrowserViewModel,
    tabId: String,
    onOpenUrl: (String) -> Unit,
    onFocusSearch: () -> Unit,
    onOpenBookmarks: () -> Unit,
    onOpenDownloads: () -> Unit,
    onOpenHistory: () -> Unit,
    onOpenReadingList: () -> Unit,
    onScanQr: () -> Unit,
    onOpenTranslate: () -> Unit,
    onOpenSettings: () -> Unit
) {
    val settings by vm.settings.collectAsState()
    val tabState by vm.tabState.collectAsState()
    val bg = rememberUriBitmap(settings.homepageBackgroundUri)

    var frequent by remember(tabId) { mutableStateOf<List<HistoryEntry>>(emptyList()) }
    var recent by remember(tabId) { mutableStateOf<List<HistoryEntry>>(emptyList()) }
    var shortcuts by remember(tabId) { mutableStateOf<List<Bookmark>>(emptyList()) }
    var activeDownloads by remember(tabId) { mutableStateOf(0) }

    LaunchedEffect(tabId) {
        frequent = runCatching { vm.app.history.frequent(12) }.getOrDefault(emptyList())
        recent = runCatching { vm.app.history.recent(10) }.getOrDefault(emptyList())
        shortcuts = runCatching {
            vm.app.bookmarks.allList().filter { !it.isFolder }.take(12)
        }.getOrDefault(emptyList())
        activeDownloads = vm.downloads.value.count {
            it.status == "RUNNING" || it.status == "QUEUED" || it.status == "PAUSED"
        }
    }

    // Firefox-style "Jump back in": the other open tabs, recent first.
    val jumpBackTabs = remember(tabState.tabs, tabId) {
        tabState.tabs
            .filter { it.id != tabId && (it.title.isNotBlank() || !it.isBlank) }
            .sortedByDescending { it.lastActiveAt }
            .take(8)
    }

    Box(Modifier.fillMaxSize()) {
        if (bg != null) {
            Image(
                bg.asImageBitmap(),
                contentDescription = null,
                modifier = Modifier.fillMaxSize(),
                contentScale = ContentScale.Crop
            )
            Box(
                Modifier
                    .fillMaxSize()
                    .background(Color.Black.copy(alpha = 0.35f))
            )
        }

        LazyColumn(
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(16.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp)
        ) {
            item {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .padding(top = 12.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    // Gradient logo tile (custom K mark) — identity anchor.
                    Box(
                        Modifier
                            .size(48.dp)
                            .clip(RoundedCornerShape(14.dp))
                            .background(
                                Brush.linearGradient(
                                    listOf(
                                        MaterialTheme.colorScheme.primary,
                                        MaterialTheme.colorScheme.tertiary
                                    )
                                )
                            ),
                        contentAlignment = Alignment.Center
                    ) {
                        Icon(
                            painterResource(R.drawable.kimia_mark),
                            contentDescription = null,
                            tint = Color.White,
                            modifier = Modifier.size(30.dp)
                        )
                    }
                    Spacer(Modifier.width(12.dp))
                    Column {
                        Text(
                            text = greeting(),
                            style = MaterialTheme.typography.headlineSmall,
                            fontWeight = FontWeight.Bold,
                            color = if (bg != null) Color.White else MaterialTheme.colorScheme.onBackground
                        )
                        Text(
                            text = stringResource(R.string.app_name),
                            style = MaterialTheme.typography.bodyMedium,
                            color = if (bg != null) Color.White.copy(alpha = 0.85f) else MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                }
            }

            item {
                // Tapping opens (and focuses) the omnibox.
                Card(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clickable { onFocusSearch() },
                    shape = RoundedCornerShape(28.dp)
                ) {
                    Row(
                        Modifier.padding(horizontal = 16.dp, vertical = 14.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Icon(Icons.Filled.Search, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                        Spacer(Modifier.width(12.dp))
                        Text(
                            stringResource(R.string.search_hint),
                            style = MaterialTheme.typography.bodyLarge,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                }
            }

            item {
                QuickActionsRow(
                    onNewTab = { vm.newTab() },
                    onNewPrivateTab = { vm.newTab(isPrivate = true) },
                    onScanQr = onScanQr,
                    onOpenTranslate = onOpenTranslate,
                    onOpenSettings = onOpenSettings
                )
            }

            if (jumpBackTabs.isNotEmpty()) {
                item { SectionTitle(stringResource(R.string.jump_back_in)) }
                item {
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        items(jumpBackTabs, key = { it.id }) { tab ->
                            JumpBackCard(
                                title = tab.displayTitle,
                                url = tab.url,
                                onClick = { vm.selectTab(tab.id) },
                                onClose = { vm.closeTab(tab.id) }
                            )
                        }
                    }
                }
            }

            if (settings.homepageShowFrequent && frequent.isNotEmpty()) {
                item { SectionTitle(stringResource(R.string.frequently_visited)) }
                item {
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        items(frequent) { entry ->
                            SiteShortcut(entry.title, entry.url) { onOpenUrl(entry.url) }
                        }
                    }
                }
            }

            if (settings.homepageShowRecent && recent.isNotEmpty()) {
                item {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Box(Modifier.weight(1f)) { SectionTitle(stringResource(R.string.recently_visited)) }
                        Text(
                            stringResource(R.string.menu_history),
                            style = MaterialTheme.typography.labelLarge,
                            color = MaterialTheme.colorScheme.primary,
                            modifier = Modifier.clickable { onOpenHistory() }.padding(8.dp)
                        )
                    }
                }
                items(recent) { entry ->
                    Card(
                        modifier = Modifier.fillMaxWidth().clickable { onOpenUrl(entry.url) },
                        shape = RoundedCornerShape(14.dp)
                    ) {
                        Row(
                            Modifier.padding(12.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            FaviconImage(entry.url, size = 40.dp)
                            Spacer(Modifier.width(12.dp))
                            Column(Modifier.weight(1f)) {
                                Text(entry.title.ifBlank { entry.url }, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
                                Text(UrlUtils.displayHost(entry.url), maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                    }
                }
            }

            if (settings.homepageShowBookmarks && shortcuts.isNotEmpty()) {
                item {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Box(Modifier.weight(1f)) { SectionTitle(stringResource(R.string.my_bookmarks)) }
                        Text(
                            stringResource(R.string.menu_bookmarks),
                            style = MaterialTheme.typography.labelLarge,
                            color = MaterialTheme.colorScheme.primary,
                            modifier = Modifier.clickable { onOpenBookmarks() }.padding(8.dp)
                        )
                    }
                }
                item {
                    // Opera-style Speed Dial: grid of big rounded tiles.
                    shortcuts.chunked(4).forEach { rowItems ->
                        Row(
                            Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(12.dp)
                        ) {
                            rowItems.forEach { bm ->
                                DialTile(
                                    title = bm.title,
                                    url = bm.url,
                                    modifier = Modifier.weight(1f)
                                ) { onOpenUrl(bm.url) }
                            }
                            repeat(4 - rowItems.size) { Spacer(Modifier.weight(1f)) }
                        }
                        Spacer(Modifier.height(12.dp))
                    }
                }
            }

            // Opera-style Discover: curated well-known sites.
            item { SectionTitle(stringResource(R.string.discover_title)) }
            item {
                DISCOVER_SITES.chunked(2).forEach { rowItems ->
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(12.dp)
                    ) {
                        rowItems.forEach { (name, url) ->
                            DiscoverCard(name, url, Modifier.weight(1f)) { onOpenUrl(url) }
                        }
                        repeat(2 - rowItems.size) { Spacer(Modifier.weight(1f)) }
                    }
                    Spacer(Modifier.height(12.dp))
                }
            }

            if (settings.homepageShowDownloads) {
                item {
                    Card(
                        modifier = Modifier.fillMaxWidth().clickable { onOpenDownloads() },
                        shape = RoundedCornerShape(16.dp)
                    ) {
                        Row(Modifier.padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
                            Box(
                                Modifier.size(44.dp).clip(RoundedCornerShape(12.dp))
                                    .background(MaterialTheme.colorScheme.primaryContainer),
                                contentAlignment = Alignment.Center
                            ) {
                                Icon(Icons.Filled.CloudDownload, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                            }
                            Spacer(Modifier.width(12.dp))
                            Column(Modifier.weight(1f)) {
                                Text(stringResource(R.string.my_downloads), style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                                if (activeDownloads > 0) {
                                    Text("$activeDownloads in progress", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                }
                            }
                            Icon(Icons.Filled.Refresh, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                }
            }

            item {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    TextButtonShortcut(stringResource(R.string.reading_list), Modifier.weight(1f)) { onOpenReadingList() }
                    TextButtonShortcut(stringResource(R.string.menu_bookmarks), Modifier.weight(1f)) { onOpenBookmarks() }
                }
            }

            item { Spacer(Modifier.height(8.dp)) }
        }

        // Subtle top gradient for legibility over custom backgrounds.
        if (bg != null) {
            Box(
                Modifier.fillMaxWidth().height(80.dp).background(
                    Brush.verticalGradient(listOf(Color.Black.copy(alpha = 0.35f), Color.Transparent))
                )
            )
        }
    }
}

@Composable
private fun greeting(): String {
    val hour = Calendar.getInstance().get(Calendar.HOUR_OF_DAY)
    return when (hour) {
        in 5..11 -> "Good morning"
        in 12..17 -> "Good afternoon"
        in 18..22 -> "Good evening"
        else -> "Hello"
    }
}

@Composable
private fun SectionTitle(text: String) {
    Text(text, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold, modifier = Modifier.padding(bottom = 4.dp))
}

@Composable
private fun TextButtonShortcut(label: String, modifier: Modifier, onClick: () -> Unit) {
    Card(modifier = modifier.clickable { onClick() }, shape = RoundedCornerShape(14.dp)) {
        Text(label, modifier = Modifier.padding(14.dp), style = MaterialTheme.typography.labelLarge)
    }
}

@Composable
private fun QuickActionsRow(
    onNewTab: () -> Unit,
    onNewPrivateTab: () -> Unit,
    onScanQr: () -> Unit,
    onOpenTranslate: () -> Unit,
    onOpenSettings: () -> Unit
) {
    Row(
        Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween
    ) {
        QuickAction(Icons.Filled.Add, stringResource(R.string.new_tab), onNewTab)
        QuickAction(Icons.Filled.Lock, stringResource(R.string.private_tab), onNewPrivateTab)
        QuickAction(Icons.Filled.QrCodeScanner, stringResource(R.string.scan_qr), onScanQr)
        QuickAction(Icons.Filled.Translate, stringResource(R.string.translate), onOpenTranslate)
        QuickAction(Icons.Filled.Settings, stringResource(R.string.menu_settings), onOpenSettings)
    }
}

@Composable
private fun QuickAction(icon: androidx.compose.ui.graphics.vector.ImageVector, label: String, onClick: () -> Unit) {
    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        modifier = Modifier.width(64.dp).clickable { onClick() }.padding(vertical = 4.dp)
    ) {
        Box(
            Modifier.size(52.dp).clip(RoundedCornerShape(16.dp))
                .background(MaterialTheme.colorScheme.primaryContainer),
            contentAlignment = Alignment.Center
        ) {
            Icon(icon, contentDescription = label, tint = MaterialTheme.colorScheme.primary, modifier = Modifier.size(26.dp))
        }
        Spacer(Modifier.height(6.dp))
        Text(label, style = MaterialTheme.typography.labelSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun SiteShortcut(title: String, url: String, onClick: () -> Unit) {
    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        modifier = Modifier.width(76.dp).clickable { onClick() }.padding(vertical = 4.dp)
    ) {
        FaviconImage(url, size = 52.dp)
        Spacer(Modifier.height(6.dp))
        Text(
            title.ifBlank { UrlUtils.displayHost(url) },
            style = MaterialTheme.typography.labelSmall,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.fillMaxWidth(),
            textAlign = androidx.compose.ui.text.style.TextAlign.Center
        )
    }
}

/** Curated well-known sites for the Discover section (Opera-style start page). */
private val DISCOVER_SITES = listOf(
    "Wikipedia" to "https://www.wikipedia.org",
    "BBC News" to "https://www.bbc.com",
    "YouTube" to "https://www.youtube.com",
    "GitHub" to "https://github.com",
    "DuckDuckGo" to "https://duckduckgo.com",
    "Archive.org" to "https://archive.org",
    "Mozilla" to "https://www.mozilla.org",
    "Telegram Web" to "https://web.telegram.org"
)

/** Firefox-style recent-tab card for the "Jump back in" row. */
@Composable
private fun JumpBackCard(title: String, url: String, onClick: () -> Unit, onClose: () -> Unit) {
    Card(
        modifier = Modifier.width(208.dp).clickable { onClick() },
        shape = RoundedCornerShape(16.dp)
    ) {
        Column(Modifier.padding(12.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                FaviconImage(url, size = 36.dp)
                Spacer(Modifier.weight(1f))
                IconButton(onClick = onClose, modifier = Modifier.size(32.dp)) {
                    Icon(
                        Icons.Filled.Close,
                        contentDescription = stringResource(R.string.close),
                        modifier = Modifier.size(18.dp)
                    )
                }
            }
            Spacer(Modifier.height(8.dp))
            Text(title.ifBlank { url }, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
            Text(UrlUtils.displayHost(url), maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

/** Wide Opera-Discover style tile for a curated site. */
@Composable
private fun DiscoverCard(title: String, url: String, modifier: Modifier = Modifier, onClick: () -> Unit) {
    Card(
        modifier = modifier.clickable { onClick() },
        shape = RoundedCornerShape(16.dp)
    ) {
        Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
            FaviconImage(url, size = 40.dp)
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
                Text(UrlUtils.displayHost(url), maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

@Composable
private fun DialTile(title: String, url: String, modifier: Modifier = Modifier, onClick: () -> Unit) {
    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        modifier = modifier.clickable { onClick() }
    ) {
        Box(
            Modifier
                .size(64.dp)
                .clip(RoundedCornerShape(20.dp))
                .background(MaterialTheme.colorScheme.surfaceContainer)
                .border(1.dp, MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.7f), RoundedCornerShape(20.dp)),
            contentAlignment = Alignment.Center
        ) {
            FaviconImage(url, size = 40.dp)
        }
        Spacer(Modifier.height(6.dp))
        Text(
            title.ifBlank { UrlUtils.displayHost(url) },
            style = MaterialTheme.typography.labelMedium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.fillMaxWidth(),
            textAlign = androidx.compose.ui.text.style.TextAlign.Center
        )
    }
}

@Suppress("unused")
private val unusedIcons = listOf(Icons.Filled.HourglassEmpty, Icons.Filled.Bookmark)
