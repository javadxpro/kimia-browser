package org.kimia.browser.ui.tabs

import android.graphics.Bitmap
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items as lazyItems
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.CreateNewFolder
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Pin
import androidx.compose.material.icons.filled.PushPin
import androidx.compose.material.icons.filled.Replay
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.List
import androidx.compose.material.icons.filled.ViewModule
import androidx.compose.material.icons.filled.Share
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import org.kimia.browser.R
import org.kimia.browser.core.model.TabGroup
import org.kimia.browser.core.tabs.BrowserTab
import org.kimia.browser.core.url.UrlUtils
import org.kimia.browser.ui.browser.BrowserViewModel
import org.kimia.browser.ui.components.FaviconImage
import org.kimia.browser.ui.components.KimiaIconButton
import org.kimia.browser.ui.theme.ACCENTS
import kotlinx.coroutines.launch
import org.kimia.browser.util.AppIntents

private sealed interface GroupFilter {
    data object All : GroupFilter
    data object Ungrouped : GroupFilter
    data class Group(val id: Long) : GroupFilter
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun TabsScreen(
    vm: BrowserViewModel,
    onBack: () -> Unit,
    onOpenTab: () -> Unit,
    onOpenHome: () -> Unit
) {
    val tabState by vm.tabState.collectAsState()
    val thumbnails by vm.thumbnails.collectAsState()
    val settings by vm.settings.collectAsState()
    val context = androidx.compose.ui.platform.LocalContext.current

    var query by remember { mutableStateOf("") }
    var showSearch by remember { mutableStateOf(false) }
    var listView by remember { mutableStateOf(false) }
    var filter by remember { mutableStateOf<GroupFilter>(GroupFilter.All) }
    var menuExpanded by remember { mutableStateOf(false) }
    var contextTab by remember { mutableStateOf<BrowserTab?>(null) }
    var groupDialog by remember { mutableStateOf<TabGroup?>(null) }
    var showNewGroup by remember { mutableStateOf(false) }
    var confirmCloseAll by remember { mutableStateOf(false) }
    var moveTarget by remember { mutableStateOf<BrowserTab?>(null) }
    var pendingMoveTab by remember { mutableStateOf<BrowserTab?>(null) }
    val scope = androidx.compose.runtime.rememberCoroutineScope()

    LaunchedEffect(Unit) { vm.enforceWebViewBudget() }

    val allTabs = tabState.tabs
    val visible = remember(allTabs, query, filter) {
        val base = allTabs.sortedWith(
            compareByDescending<BrowserTab> { it.isPinned }.thenBy { it.position }
        )
        val byFilter = when (val f = filter) {
            GroupFilter.All -> base
            GroupFilter.Ungrouped -> base.filter { it.groupId == null }
            is GroupFilter.Group -> base.filter { it.groupId == f.id }
        }
        if (query.isBlank()) byFilter else byFilter.filter {
            it.title.contains(query, ignoreCase = true) || it.url.contains(query, ignoreCase = true)
        }
    }

    Column(Modifier.fillMaxSize()) {
        // Header
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            KimiaIconButton(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back), onClick = onBack)
            if (showSearch) {
                OutlinedTextField(
                    value = query,
                    onValueChange = { query = it },
                    placeholder = { Text(stringResource(R.string.tab_search_hint)) },
                    leadingIcon = { Icon(Icons.Filled.Search, contentDescription = null) },
                    singleLine = true,
                    modifier = Modifier.weight(1f)
                )
            } else {
                Text(
                    stringResource(R.string.tabs) + " (${allTabs.size})",
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier.weight(1f).padding(start = 4.dp)
                )
            }
            KimiaIconButton(Icons.Filled.Search, stringResource(R.string.tab_search_hint)) {
                showSearch = !showSearch
                if (!showSearch) query = ""
            }
            // Firefox-style tab tray view toggle (grid <-> list).
            KimiaIconButton(
                if (listView) Icons.Filled.ViewModule else Icons.Filled.List,
                stringResource(if (listView) R.string.tabs_view_grid else R.string.tabs_view_list)
            ) {
                listView = !listView
            }
            Box {
                KimiaIconButton(Icons.Filled.MoreVert, "More") { menuExpanded = true }
                DropdownMenu(expanded = menuExpanded, onDismissRequest = { menuExpanded = false }) {
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.new_tab)) },
                        leadingIcon = { Icon(Icons.Filled.Add, null) },
                        onClick = { menuExpanded = false; vm.newTab(); onOpenTab() }
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.menu_new_private_tab)) },
                        leadingIcon = { Icon(Icons.Filled.Lock, null) },
                        onClick = { menuExpanded = false; vm.newTab(isPrivate = true); onOpenTab() }
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.new_group)) },
                        leadingIcon = { Icon(Icons.Filled.CreateNewFolder, null) },
                        onClick = { menuExpanded = false; showNewGroup = true }
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.reopen_closed_tab)) },
                        leadingIcon = { Icon(Icons.Filled.Replay, null) },
                        onClick = { menuExpanded = false; vm.reopenClosedTab(); onOpenTab() }
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.close_all_tabs)) },
                        leadingIcon = { Icon(Icons.Filled.Delete, null) },
                        onClick = {
                            menuExpanded = false
                            if (settings.confirmBeforeCloseAllTabs) confirmCloseAll = true
                            else { vm.closeAllTabs(); onOpenHome() }
                        }
                    )
                }
            }
        }

        // Group chips
        LazyRow(
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp),
            modifier = Modifier.fillMaxWidth()
        ) {
            lazyItems(listOf(GroupFilter.All, GroupFilter.Ungrouped)) { f ->
                val label = if (f == GroupFilter.All) stringResource(R.string.tabs) else stringResource(R.string.ungrouped)
                FilterChip(
                    selected = filter == f,
                    onClick = { filter = f },
                    label = { Text(label) }
                )
            }
            lazyItems(tabState.groups) { group ->
                Box(Modifier.combinedClickable(
                    onClick = { filter = GroupFilter.Group(group.id) },
                    onLongClick = { groupDialog = group }
                )) {
                FilterChip(
                    selected = filter == GroupFilter.Group(group.id),
                    onClick = { filter = GroupFilter.Group(group.id) },
                    label = { Text(group.name) },
                    leadingIcon = {
                        Box(
                            Modifier.size(10.dp).clip(CircleShape)
                                .background(ACCENTS.getOrNull(group.colorIndex % ACCENTS.size)?.second ?: Color.Gray)
                        )
                    }
                )
                }
            }
            item {
                FilterChip(
                    selected = false,
                    onClick = { showNewGroup = true },
                    label = { Text("+ " + stringResource(R.string.new_group)) }
                )
            }
        }

        if (visible.isEmpty()) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    Icon(Icons.Filled.Search, contentDescription = null, Modifier.size(48.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                    Spacer(Modifier.height(8.dp))
                    Text(stringResource(R.string.no_items), color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        } else {
            if (listView) {
                LazyColumn(
                    contentPadding = PaddingValues(12.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                    modifier = Modifier.fillMaxSize()
                ) {
                    lazyItems(visible, key = { it.id }) { tab ->
                        TabRow(
                            modifier = Modifier.animateItem(),
                            tab = tab,
                            isSelected = tab.id == tabState.selectedTabId,
                            onClick = {
                                vm.selectTab(tab.id)
                                if (vm.isHomeUrl(tab.url)) onOpenHome() else onOpenTab()
                            },
                            onClose = { vm.closeTab(tab.id) },
                            onLongPress = { contextTab = tab }
                        )
                    }
                }
            } else {
            LazyVerticalGrid(
                columns = GridCells.Fixed(2),
                contentPadding = PaddingValues(12.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
                modifier = Modifier.fillMaxSize()
            ) {
                // Pinned strip is sorted first by the ordering above; cards follow.
                items(visible, key = { it.id }) { tab ->
                    TabCard(
                        modifier = Modifier.animateItem(),
                        tab = tab,
                        isSelected = tab.id == tabState.selectedTabId,
                        thumbnail = if (settings.showTabPreviews) thumbnails[tab.id] else null,
                        onClick = {
                            vm.selectTab(tab.id)
                            if (vm.isHomeUrl(tab.url)) onOpenHome() else onOpenTab()
                        },
                        onClose = { vm.closeTab(tab.id) },
                        onLongPress = { contextTab = tab }
                    )
                }
            }
            }
        }
    }

    // ---- Dialogs

    contextTab?.let { tab ->
        AlertDialog(
            onDismissRequest = { contextTab = null },
            title = { Text(tab.displayTitle, maxLines = 1, overflow = TextOverflow.Ellipsis) },
            text = {
                Column {
                    DialogAction(stringResource(R.string.pin_tab).let { if (tab.isPinned) stringResource(R.string.unpin_tab) else it }) {
                        vm.setPinned(tab.id, !tab.isPinned); contextTab = null
                    }
                    DialogAction(stringResource(R.string.duplicate_tab)) {
                        vm.duplicateTab(tab.id); contextTab = null
                    }
                    DialogAction(stringResource(R.string.move_to_group)) {
                        moveTarget = tab; contextTab = null
                    }
                    DialogAction(stringResource(R.string.share_page)) {
                        AppIntents.sharePage(context, tab.title, tab.url); contextTab = null
                    }
                    DialogAction(stringResource(R.string.menu_copy_link)) {
                        AppIntents.copyToClipboard(context, "URL", tab.url); contextTab = null
                    }
                    DialogAction(stringResource(R.string.close_other_tabs)) {
                        vm.closeOtherTabs(tab.id); contextTab = null
                    }
                    DialogAction(stringResource(R.string.close_tab)) {
                        vm.closeTab(tab.id); contextTab = null
                    }
                }
            },
            confirmButton = { TextButton(onClick = { contextTab = null }) { Text(stringResource(R.string.cancel)) } }
        )
    }

    moveTarget?.let { tab ->
        AlertDialog(
            onDismissRequest = { moveTarget = null },
            title = { Text(stringResource(R.string.move_to_group)) },
            text = {
                Column {
                    DialogAction(stringResource(R.string.ungrouped)) {
                        vm.moveTabToGroup(tab.id, null); moveTarget = null
                    }
                    tabState.groups.forEach { group ->
                        DialogAction(group.name) {
                            vm.moveTabToGroup(tab.id, group.id); moveTarget = null
                        }
                    }
                    DialogAction("+ " + stringResource(R.string.new_group)) {
                        pendingMoveTab = tab
                        moveTarget = null
                        showNewGroup = true
                    }
                }
            },
            confirmButton = { TextButton(onClick = { moveTarget = null }) { Text(stringResource(R.string.cancel)) } }
        )
    }

    if (showNewGroup) {
        var name by remember { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { showNewGroup = false; pendingMoveTab = null },
            title = { Text(stringResource(R.string.new_group)) },
            text = {
                OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text(stringResource(R.string.name)) }, singleLine = true)
            },
            confirmButton = {
                TextButton(onClick = {
                    if (name.isNotBlank()) {
                        val trimmed = name.trim()
                        val pending = pendingMoveTab
                        showNewGroup = false
                        scope.launch {
                            val newId = vm.createGroupAndGetId(trimmed, (0..7).random())
                            pending?.let { vm.moveTabToGroup(it.id, newId) }
                        }
                        pendingMoveTab = null
                    } else showNewGroup = false
                }) { Text(stringResource(R.string.ok)) }
            },
            dismissButton = { TextButton(onClick = { showNewGroup = false; pendingMoveTab = null }) { Text(stringResource(R.string.cancel)) } }
        )
    }

    groupDialog?.let { group ->
        var name by remember(group.id) { mutableStateOf(group.name) }
        AlertDialog(
            onDismissRequest = { groupDialog = null },
            title = { Text(stringResource(R.string.rename_group)) },
            text = {
                Column {
                    OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text(stringResource(R.string.name)) }, singleLine = true)
                    Spacer(Modifier.height(12.dp))
                    Text(stringResource(R.string.delete_group), color = MaterialTheme.colorScheme.error, modifier = Modifier.clickable {
                        vm.deleteGroup(group.id)
                        if (filter == GroupFilter.Group(group.id)) filter = GroupFilter.All
                        groupDialog = null
                    }.padding(8.dp))
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    if (name.isNotBlank()) vm.renameGroup(group.id, name.trim())
                    groupDialog = null
                }) { Text(stringResource(R.string.save)) }
            },
            dismissButton = { TextButton(onClick = { groupDialog = null }) { Text(stringResource(R.string.cancel)) } }
        )
    }

    if (confirmCloseAll) {
        AlertDialog(
            onDismissRequest = { confirmCloseAll = false },
            title = { Text(stringResource(R.string.close_all_tabs)) },
            text = { Text(stringResource(R.string.close_all_tabs) + "?") },
            confirmButton = {
                TextButton(onClick = { confirmCloseAll = false; vm.closeAllTabs(); onOpenHome() }) { Text(stringResource(R.string.close_all_tabs)) }
            },
            dismissButton = { TextButton(onClick = { confirmCloseAll = false }) { Text(stringResource(R.string.cancel)) } }
        )
    }
}

@Composable
private fun DialogAction(label: String, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable { onClick() }.padding(vertical = 12.dp, horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(label, style = MaterialTheme.typography.bodyLarge)
    }
}

/** Compact list-style tab row (Firefox tab tray list view). */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun TabRow(
    tab: BrowserTab,
    isSelected: Boolean,
    onClick: () -> Unit,
    onClose: () -> Unit,
    onLongPress: () -> Unit,
    modifier: Modifier = Modifier
) {
    Card(
        modifier = modifier
            .fillMaxWidth()
            .combinedClickable(onClick = onClick, onLongClick = onLongPress),
        shape = RoundedCornerShape(16.dp),
        colors = CardDefaults.cardColors(
            containerColor = if (isSelected) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surface
        ),
        border = if (isSelected) {
            androidx.compose.foundation.BorderStroke(2.dp, MaterialTheme.colorScheme.primary)
        } else null
    ) {
        Row(
            Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            FaviconImage(tab.url, size = 40.dp)
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Text(
                    tab.displayTitle,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodyMedium,
                    fontWeight = FontWeight.Medium
                )
                Text(
                    UrlUtils.displayHost(tab.url),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
            KimiaIconButton(Icons.Filled.Close, stringResource(R.string.close)) { onClose() }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun TabCard(
    tab: BrowserTab,
    isSelected: Boolean,
    thumbnail: Bitmap?,
    onClick: () -> Unit,
    onClose: () -> Unit,
    onLongPress: () -> Unit,
    modifier: Modifier = Modifier
) {
    Card(
        modifier = modifier
            .fillMaxWidth()
            .combinedClickable(onClick = onClick, onLongClick = onLongPress),
        shape = RoundedCornerShape(16.dp),
        colors = CardDefaults.cardColors(
            containerColor = if (isSelected) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surface
        ),
        border = if (isSelected) {
            androidx.compose.foundation.BorderStroke(2.dp, MaterialTheme.colorScheme.primary)
        } else null
    ) {
        Column {
            Box(
                Modifier
                    .fillMaxWidth()
                    .aspectRatio(4f / 3f)
                    .background(MaterialTheme.colorScheme.surfaceVariant)
            ) {
                if (thumbnail != null) {
                    Image(
                        thumbnail.asImageBitmap(),
                        contentDescription = null,
                        modifier = Modifier.fillMaxSize(),
                        contentScale = ContentScale.Crop
                    )
                } else {
                    Column(
                        Modifier.fillMaxSize().padding(12.dp),
                        verticalArrangement = Arrangement.Center,
                        horizontalAlignment = Alignment.CenterHorizontally
                    ) {
                        FaviconImage(tab.url, size = 44.dp)
                        Spacer(Modifier.height(8.dp))
                        Text(
                            UrlUtils.displayHost(tab.url),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                }
                Row(
                    Modifier.align(Alignment.TopEnd).padding(4.dp),
                    horizontalArrangement = Arrangement.spacedBy(2.dp)
                ) {
                    if (tab.isPinned) {
                        Surface(shape = CircleShape, color = MaterialTheme.colorScheme.primary) {
                            Icon(
                                Icons.Filled.PushPin, contentDescription = stringResource(R.string.pin_tab),
                                tint = MaterialTheme.colorScheme.onPrimary,
                                modifier = Modifier.size(20.dp).padding(3.dp)
                            )
                        }
                    }
                    if (tab.isPrivate) {
                        Surface(shape = CircleShape, color = MaterialTheme.colorScheme.secondaryContainer) {
                            Icon(
                                Icons.Filled.Lock, contentDescription = stringResource(R.string.private_tab),
                                tint = MaterialTheme.colorScheme.onSecondaryContainer,
                                modifier = Modifier.size(20.dp).padding(3.dp)
                            )
                        }
                    }
                    if (tab.isSuspended) {
                        Surface(shape = RoundedCornerShape(8.dp), color = MaterialTheme.colorScheme.surfaceVariant) {
                            Text(
                                "○",
                                modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp),
                                style = MaterialTheme.typography.labelSmall
                            )
                        }
                    }
                }
            }
            Row(
                Modifier.fillMaxWidth().padding(start = 10.dp, end = 4.dp, top = 6.dp, bottom = 6.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Column(Modifier.weight(1f)) {
                    Text(
                        tab.displayTitle,
                        style = MaterialTheme.typography.bodyMedium,
                        fontWeight = FontWeight.Medium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    Text(
                        UrlUtils.displayHost(tab.url),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
                KimiaIconButton(Icons.Filled.Close, stringResource(R.string.close_tab), modifier = Modifier.size(36.dp), onClick = onClose)
            }
        }
    }
}

@Suppress("unused")
private val unusedTabIcons = listOf(Icons.Filled.Folder, Icons.Filled.Pin, Icons.Filled.ContentCopy, Icons.Filled.Share)
