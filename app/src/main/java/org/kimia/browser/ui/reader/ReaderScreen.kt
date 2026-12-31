package org.kimia.browser.ui.reader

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
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.MenuBook
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Bookmark
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Circle
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Remove
import androidx.compose.material.icons.filled.Translate
import androidx.compose.material3.Card
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch
import org.kimia.browser.R
import org.kimia.browser.core.model.ReadingItem
import org.kimia.browser.core.reader.ReaderExtractor
import org.kimia.browser.core.settings.BrowserSettings
import org.kimia.browser.core.url.UrlUtils
import org.kimia.browser.ui.browser.BrowserViewModel
import org.kimia.browser.ui.components.EmptyState
import org.kimia.browser.ui.components.KimiaIconButton
import org.kimia.browser.util.AppIntents

@Composable
fun ReaderScreen(
    vm: BrowserViewModel,
    tabId: String?,
    savedItem: ReadingItem?,
    onBack: () -> Unit,
    onOpenTranslate: (String) -> Unit,
    onOpenUrl: (String) -> Unit
) {
    val settings by vm.settings.collectAsState()
    val clipboardContext = LocalContext.current
    val scope = rememberCoroutineScope()
    var loading by remember(tabId, savedItem?.id) { mutableStateOf(true) }
    var extraction by remember(tabId, savedItem?.id) { mutableStateOf<ReaderExtractor.Extraction?>(null) }
    var saved by remember { mutableStateOf(false) }
    var controlsVisible by remember { mutableStateOf(true) }

    LaunchedEffect(tabId, savedItem?.id) {
        loading = true
        extraction = if (savedItem != null) {
            ReaderExtractor.Extraction(
                title = savedItem.title,
                url = savedItem.url,
                blocks = savedItem.extractedText.split("\n\n").filter { it.isNotBlank() }
                    .map { ReaderExtractor.Block(ReaderExtractor.BlockType.PARAGRAPH, it.trim()) },
                plainText = savedItem.extractedText,
                wordCount = savedItem.extractedText.split(Regex("""\s+""")).count { it.isNotBlank() },
                readingMinutes = ReaderExtractor.readingMinutesFor(savedItem.extractedText),
                sourceNote = "Saved offline page"
            )
        } else if (tabId != null) {
            vm.extractReader(tabId)
        } else null
        loading = false
        if (savedItem == null && tabId != null) {
            val tab = vm.tabState.value.tabs.firstOrNull { it.id == tabId }
            saved = tab?.url?.let { runCatching { vm.app.reading.byUrl(it) != null }.getOrDefault(false) } == true
        }
    }

    val theme = when (settings.readerTheme) {
        BrowserSettings.READER_THEME_DARK -> ReaderPalette(Color(0xFF14161C), Color(0xFFE8EAF0))
        BrowserSettings.READER_THEME_SEPIA -> ReaderPalette(Color(0xFFF4EBD9), Color(0xFF3E2F1C))
        BrowserSettings.READER_THEME_LIGHT -> ReaderPalette(Color(0xFFFFFFFF), Color(0xFF171A21))
        else -> if (isSystemDark()) ReaderPalette(Color(0xFF14161C), Color(0xFFE8EAF0))
        else ReaderPalette(Color(0xFFFFFFFF), Color(0xFF171A21))
    }

    Column(Modifier.fillMaxSize().background(theme.background)) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            KimiaIconButton(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back), onBack)
            Column(Modifier.weight(1f).clickable { controlsVisible = !controlsVisible }.padding(horizontal = 4.dp)) {
                Text(
                    extraction?.title?.ifBlank { stringResource(R.string.reader_mode) } ?: stringResource(R.string.reader_mode),
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.Bold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    color = theme.foreground
                )
                if (extraction != null) {
                    Text(
                        "${extraction!!.readingMinutes} ${stringResource(R.string.reading_time)} · ${UrlUtils.displayHost(extraction!!.url)}",
                        style = MaterialTheme.typography.bodySmall,
                        color = theme.foreground.copy(alpha = 0.65f)
                    )
                }
            }
            if (savedItem == null) {
                KimiaIconButton(
                    if (saved) Icons.Filled.Check else Icons.Filled.Bookmark,
                    stringResource(R.string.save_for_offline)
                ) {
                    scope.launch {
                        val ok = vm.saveCurrentPageForOffline(tabId ?: "")
                        saved = ok || saved
                    }
                }
            }
            KimiaIconButton(Icons.Filled.Translate, stringResource(R.string.translate), enabled = extraction != null) {
                extraction?.let { onOpenTranslate(it.plainText) }
            }
            KimiaIconButton(Icons.Filled.ContentCopy, stringResource(R.string.copy_text), enabled = extraction != null) {
                extraction?.let { AppIntents.copyToClipboard(clipboardContext, "Article", it.plainText) }
            }
        }

        if (controlsVisible) {
            ReaderControls(
                settings = settings,
                foreground = theme.foreground,
                onUpdate = { transform -> vm.updateSettings(transform) }
            )
        }

        Box(Modifier.fillMaxSize()) {
            when {
                loading -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    CircularProgressIndicator()
                }
                extraction == null || !extraction!!.isUsable -> {
                    Column(
                        Modifier.fillMaxSize().padding(28.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.Center
                    ) {
                        Icon(Icons.AutoMirrored.Filled.MenuBook, contentDescription = null, Modifier.size(56.dp), tint = theme.foreground.copy(alpha = 0.6f))
                        Spacer(Modifier.height(16.dp))
                        Text(
                            stringResource(R.string.reader_unavailable),
                            color = theme.foreground,
                            style = MaterialTheme.typography.bodyLarge
                        )
                        Spacer(Modifier.height(16.dp))
                        if (!extraction?.url.isNullOrBlank()) {
                            TextButton(onClick = { onOpenUrl(extraction!!.url) }) { Text(stringResource(R.string.open_link)) }
                        }
                    }
                }
                else -> {
                    LazyColumn(
                        Modifier.fillMaxSize(),
                        contentPadding = PaddingValues(horizontal = 22.dp, vertical = 18.dp),
                        verticalArrangement = Arrangement.spacedBy(16.dp)
                    ) {
                        item {
                            Text(
                                extraction!!.title,
                                fontSize = (settings.readerFontSizeSp + 8).sp,
                                fontWeight = FontWeight.Bold,
                                color = theme.foreground,
                                lineHeight = ((settings.readerFontSizeSp + 8) * settings.readerLineSpacing).sp
                            )
                            Spacer(Modifier.height(6.dp))
                            Text(
                                extraction!!.sourceNote,
                                fontSize = 13.sp,
                                color = theme.foreground.copy(alpha = 0.55f)
                            )
                            Spacer(Modifier.height(10.dp))
                            Box(Modifier.fillMaxWidth().height(1.dp).background(theme.foreground.copy(alpha = 0.2f)))
                        }
                        items(extraction!!.blocks) { block ->
                            ReaderBlock(block, fontSizeSp = settings.readerFontSizeSp, spacing = settings.readerLineSpacing, foreground = theme.foreground)
                        }
                        item { Spacer(Modifier.height(24.dp)) }
                    }
                }
            }
        }
    }
}

private data class ReaderPalette(val background: Color, val foreground: Color)

@Composable
private fun isSystemDark(): Boolean =
    androidx.compose.foundation.isSystemInDarkTheme()

@Composable
private fun contextCopyLabel(): String = stringResource(R.string.copy_text)

@Composable
private fun ReaderBlock(block: ReaderExtractor.Block, fontSizeSp: Int, spacing: Float, foreground: Color) {
    val lineHeight = (fontSizeSp * spacing).sp
    when (block.type) {
        ReaderExtractor.BlockType.HEADING -> Text(
            block.text,
            fontSize = (fontSizeSp + (6 - block.level.coerceIn(1, 6))).sp,
            fontWeight = FontWeight.Bold,
            color = foreground,
            lineHeight = lineHeight,
            modifier = Modifier.padding(top = 10.dp)
        )
        ReaderExtractor.BlockType.PARAGRAPH -> Text(
            block.text,
            fontSize = fontSizeSp.sp,
            color = foreground,
            lineHeight = lineHeight
        )
        ReaderExtractor.BlockType.LIST_ITEM -> Row {
            Icon(Icons.Filled.Circle, contentDescription = null, Modifier.size(8.dp).padding(top = 8.dp), tint = foreground)
            Spacer(Modifier.padding(start = 8.dp))
            Text(block.text, fontSize = fontSizeSp.sp, color = foreground, lineHeight = lineHeight, modifier = Modifier.weight(1f))
        }
        ReaderExtractor.BlockType.QUOTE -> Box(
            Modifier.fillMaxWidth().border(0.dp, Color.Transparent).background(foreground.copy(alpha = 0.07f), RoundedCornerShape(4.dp)).padding(4.dp)
        ) {
            Row {
                Box(Modifier.size(width = 3.dp, height = 48.dp).background(Color(0xFF5B6ABF)))
                Spacer(Modifier.padding(start = 10.dp))
                Text(
                    block.text,
                    fontSize = fontSizeSp.sp,
                    color = foreground.copy(alpha = 0.9f),
                    fontStyle = FontStyle.Italic,
                    lineHeight = lineHeight,
                    modifier = Modifier.weight(1f)
                )
            }
        }
    }
}

private fun Int.img(): Int = this

@Composable
private fun ReaderControls(
    settings: BrowserSettings,
    foreground: Color,
    onUpdate: ((BrowserSettings) -> BrowserSettings) -> Unit
) {
    Surface(color = foreground.copy(alpha = 0.06f)) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween, modifier = Modifier.fillMaxWidth()) {
                Text("A-", fontSize = 16.sp, fontWeight = FontWeight.Bold, color = foreground, modifier = Modifier.clickable {
                    onUpdate { it.copy(readerFontSizeSp = (it.readerFontSizeSp - 2).coerceAtLeast(12)) }
                }.padding(10.dp))
                Text("Aa", fontSize = 20.sp, fontWeight = FontWeight.Bold, color = foreground)
                Text("A+", fontSize = 24.sp, fontWeight = FontWeight.Bold, color = foreground, modifier = Modifier.clickable {
                    onUpdate { it.copy(readerFontSizeSp = (it.readerFontSizeSp + 2).coerceAtMost(32)) }
                }.padding(10.dp))
                Spacer(Modifier.padding(start = 16.dp))
                listOf(
                    BrowserSettings.READER_THEME_SYSTEM to "System",
                    BrowserSettings.READER_THEME_LIGHT to "Light",
                    BrowserSettings.READER_THEME_DARK to "Dark",
                    BrowserSettings.READER_THEME_SEPIA to "Sepia"
                ).forEach { (value, label) ->
                    Text(
                        label,
                        fontSize = 13.sp,
                        fontWeight = if (settings.readerTheme == value) FontWeight.Bold else FontWeight.Normal,
                        color = if (settings.readerTheme == value) Color(0xFF5B6ABF) else foreground,
                        modifier = Modifier.clickable { onUpdate { it.copy(readerTheme = value) } }.padding(8.dp)
                    )
                }
            }
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
                Icon(Icons.Filled.Remove, contentDescription = "Less spacing", tint = foreground, modifier = Modifier.size(20.dp).clickable {
                    onUpdate { it.copy(readerLineSpacing = (it.readerLineSpacing - 0.2f).coerceAtLeast(1.2f)) }
                }.padding(2.dp))
                Text(
                    "Line spacing ${"%.1f".format(settings.readerLineSpacing)}",
                    fontSize = 13.sp,
                    color = foreground.copy(alpha = 0.75f),
                    modifier = Modifier.weight(1f).padding(horizontal = 12.dp)
                )
                Icon(Icons.Filled.Add, contentDescription = "More spacing", tint = foreground, modifier = Modifier.size(20.dp).clickable {
                    onUpdate { it.copy(readerLineSpacing = (it.readerLineSpacing + 0.2f).coerceAtMost(2.4f)) }
                }.padding(2.dp))
            }
        }
    }
}

@Composable
fun ReadingListScreen(
    vm: BrowserViewModel,
    onBack: () -> Unit,
    onOpenItem: (ReadingItem) -> Unit
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val items by vm.app.reading.all.collectAsState(initial = emptyList())
    var confirmClear by remember { mutableStateOf(false) }

    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            KimiaIconButton(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back), onBack)
            Text(
                stringResource(R.string.reading_list),
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.weight(1f).padding(start = 4.dp)
            )
            if (items.isNotEmpty()) {
                KimiaIconButton(Icons.Filled.Delete, stringResource(R.string.delete)) { confirmClear = true }
            }
        }
        if (items.isEmpty()) {
            EmptyState(Icons.AutoMirrored.Filled.MenuBook, stringResource(R.string.no_items))
        } else {
            LazyColumn(
                Modifier.fillMaxSize().padding(horizontal = 12.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                items(items, key = { it.id }) { item ->
                    Card(
                        modifier = Modifier.fillMaxWidth().clickable { onOpenItem(item) },
                        shape = RoundedCornerShape(16.dp)
                    ) {
                        Column(Modifier.padding(16.dp)) {
                            Text(item.title.ifBlank { item.url }, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            Spacer(Modifier.height(4.dp))
                            Text(
                                item.extractedText.take(180),
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                maxLines = 3,
                                overflow = TextOverflow.Ellipsis
                            )
                            Spacer(Modifier.height(8.dp))
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Text(
                                    UrlUtils.displayHost(item.url) + " · ${ReaderExtractor.readingMinutesFor(item.extractedText)} ${stringResource(R.string.reading_time)}",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    modifier = Modifier.weight(1f)
                                )
                                KimiaIconButton(Icons.Filled.Delete, stringResource(R.string.delete)) {
                                    scope.launch { vm.app.reading.delete(item.id) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if (confirmClear) {
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { confirmClear = false },
            title = { Text(stringResource(R.string.delete)) },
            text = { Text("Delete all saved pages?") },
            confirmButton = {
                TextButton(onClick = { scope.launch { vm.app.reading.clearAll() }; confirmClear = false }) { Text(stringResource(R.string.delete)) }
            },
            dismissButton = { TextButton(onClick = { confirmClear = false }) { Text(stringResource(R.string.cancel)) } }
        )
    }
    @Suppress("unused") val unusedContext = context
    @Suppress("unused") val unusedDropdown = DropdownMenu::class
    @Suppress("unused") val unusedItem = DropdownMenuItem::class
}
