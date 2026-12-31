package org.kimia.browser.ui.bookmarks

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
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
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Bookmark
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.CreateNewFolder
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.OpenInBrowser
import androidx.compose.material.icons.filled.Person
import androidx.compose.material.icons.filled.Search
import androidx.compose.foundation.background
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.ui.draw.clip
import androidx.compose.material3.Card
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.kimia.browser.R
import org.kimia.browser.core.model.Bookmark
import org.kimia.browser.core.url.UrlUtils
import org.kimia.browser.ui.browser.BrowserViewModel
import org.kimia.browser.ui.components.EmptyState
import org.kimia.browser.ui.components.FaviconImage
import org.kimia.browser.ui.components.KimiaIconButton
import org.kimia.browser.ui.components.TopBar
import org.kimia.browser.util.AppIntents

@OptIn(ExperimentalFoundationApi::class, ExperimentalMaterial3Api::class)
@Composable
fun BookmarksScreen(
    vm: BrowserViewModel,
    onBack: () -> Unit,
    onOpenUrl: (String) -> Unit
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var folderStack by remember { mutableStateOf(listOf(Bookmark.ROOT_ID)) }
    val currentFolder = folderStack.last()
    // remember() the flow: building a fresh Room flow on every recomposition
    // made the collector restart and reset to emptyList() constantly, which
    // flickered the list and made actions such as Delete appear not to work.
    val childrenFlow = remember(currentFolder) { vm.app.bookmarks.children(currentFolder) }
    val children by childrenFlow.collectAsStateWithLifecycle(emptyList())

    var showSearch by remember { mutableStateOf(false) }
    var query by remember { mutableStateOf("") }
    var searchResults by remember { mutableStateOf<List<Bookmark>>(emptyList()) }
    var selected by remember { mutableStateOf<Bookmark?>(null) }
    var editing by remember { mutableStateOf<Bookmark?>(null) }
    var showAdd by remember { mutableStateOf(false) }
    var showNewFolder by remember { mutableStateOf(false) }
    var moveTarget by remember { mutableStateOf<Bookmark?>(null) }
    var confirmDelete by remember { mutableStateOf<Bookmark?>(null) }
    var editMode by remember { mutableStateOf(false) }
    var menuExpanded by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf<String?>(null) }
    var allBookmarks by remember { mutableStateOf<List<Bookmark>>(emptyList()) }

    LaunchedEffect(currentFolder) {
        allBookmarks = runCatching { vm.app.bookmarks.allList() }.getOrDefault(emptyList())
    }
    LaunchedEffect(query, showSearch) {
        if (showSearch && query.isNotBlank()) {
            searchResults = runCatching { vm.app.bookmarks.search(query) }.getOrDefault(emptyList())
        } else searchResults = emptyList()
    }

    val importLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            scope.launch {
                message = runCatching {
                    val html = withContext(Dispatchers.IO) {
                        context.contentResolver.openInputStream(uri)?.bufferedReader()?.use { it.readText() } ?: ""
                    }
                    val count = vm.app.bookmarks.importHtml(html)
                    "Imported $count bookmarks"
                }.getOrElse { "Import failed: ${it.message}" }
            }
        }
    }
    val exportLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/html")) { uri ->
        if (uri != null) {
            scope.launch {
                message = runCatching {
                    val html = vm.app.bookmarks.exportHtml()
                    withContext(Dispatchers.IO) {
                        context.contentResolver.openOutputStream(uri)?.use { it.write(html.toByteArray(Charsets.UTF_8)) }
                    }
                    "Bookmarks exported"
                }.getOrElse { "Export failed: ${it.message}" }
            }
        }
    }

    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            KimiaIconButton(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back)) {
                if (showSearch) { showSearch = false; query = "" }
                else if (folderStack.size > 1) folderStack = folderStack.dropLast(1)
                else onBack()
            }
            if (showSearch) {
                OutlinedTextField(
                    value = query,
                    onValueChange = { query = it },
                    placeholder = { Text(stringResource(R.string.search_bookmarks)) },
                    singleLine = true,
                    modifier = Modifier.weight(1f),
                    leadingIcon = { Icon(Icons.Filled.Search, null) }
                )
            } else {
                Text(
                    stringResource(R.string.menu_bookmarks),
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier.weight(1f).padding(start = 4.dp)
                )
            }
            KimiaIconButton(Icons.Filled.Search, stringResource(R.string.search_bookmarks)) {
                showSearch = !showSearch
                if (!showSearch) query = ""
            }
            KimiaIconButton(
                if (editMode) Icons.Filled.Check else Icons.Filled.Edit,
                stringResource(R.string.edit_bookmark)
            ) { editMode = !editMode }
            Box {
                KimiaIconButton(Icons.Filled.MoreVert, "More") { menuExpanded = true }
                DropdownMenu(expanded = menuExpanded, onDismissRequest = { menuExpanded = false }) {
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.add_bookmark)) },
                        leadingIcon = { Icon(Icons.Filled.Add, null) },
                        onClick = { menuExpanded = false; showAdd = true }
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.new_folder)) },
                        leadingIcon = { Icon(Icons.Filled.CreateNewFolder, null) },
                        onClick = { menuExpanded = false; showNewFolder = true }
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.import_bookmarks)) },
                        onClick = { menuExpanded = false; importLauncher.launch(arrayOf("text/html", "*/*")) }
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.export_bookmarks)) },
                        onClick = { menuExpanded = false; exportLauncher.launch("kimia-bookmarks.html") }
                    )
                }
            }
        }

        if (message != null) {
            Card(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
                shape = RoundedCornerShape(12.dp)
            ) {
                Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(message!!, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
                    TextButton(onClick = { message = null }) { Text("OK") }
                }
            }
        }

        val displayList = if (showSearch) searchResults else children
        if (displayList.isEmpty()) {
            EmptyState(Icons.Filled.Bookmark, stringResource(R.string.no_items))
        } else {
            LazyColumn(
                Modifier.fillMaxSize().padding(horizontal = 8.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp)
            ) {
                items(displayList, key = { it.id }) { bm ->
                    val dismissState = rememberSwipeToDismissBoxState(
                        confirmValueChange = { value ->
                            if (value == SwipeToDismissBoxValue.EndToStart) {
                                confirmDelete = bm
                            }
                            false
                        }
                    )
                    SwipeToDismissBox(
                        state = dismissState,
                        enableDismissFromStartToEnd = false,
                        backgroundContent = {
                            Box(
                                Modifier
                                    .fillMaxSize()
                                    .clip(RoundedCornerShape(16.dp))
                                    .background(MaterialTheme.colorScheme.errorContainer),
                                contentAlignment = Alignment.CenterEnd
                            ) {
                                Icon(
                                    Icons.Filled.Delete,
                                    contentDescription = stringResource(R.string.delete),
                                    tint = MaterialTheme.colorScheme.onErrorContainer,
                                    modifier = Modifier.padding(end = 20.dp)
                                )
                            }
                        }
                    ) {
                        Card(
                        modifier = Modifier.fillMaxWidth().combinedClickable(
                            onClick = {
                                if (bm.isFolder) {
                                    folderStack = folderStack + bm.id
                                    showSearch = false
                                } else onOpenUrl(bm.url)
                            },
                            onLongClick = { selected = bm }
                        ),
                        shape = RoundedCornerShape(16.dp)
                    ) {
                        Row(
                            Modifier.padding(horizontal = 14.dp, vertical = 12.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            if (bm.isFolder) {
                                Icon(Icons.Filled.Folder, contentDescription = null, modifier = Modifier.size(36.dp), tint = MaterialTheme.colorScheme.primary)
                            } else {
                                FaviconImage(bm.url, size = 36.dp)
                            }
                            Spacer(Modifier.width(12.dp))
                            Column(Modifier.weight(1f)) {
                                Text(
                                    bm.title.ifBlank { bm.url },
                                    style = MaterialTheme.typography.bodyLarge,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )
                                if (!bm.isFolder) {
                                    Text(
                                        UrlUtils.displayHost(bm.url),
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis
                                    )
                                }
                            }
                            if (editMode) {
                                KimiaIconButton(
                                    Icons.Filled.Delete,
                                    stringResource(R.string.delete),
                                    tint = MaterialTheme.colorScheme.error
                                ) { confirmDelete = bm }
                            }
                        }
                    }
                    }
                }
            }
        }
    }

    selected?.let { bm ->
        AlertDialog(
            onDismissRequest = { selected = null },
            title = { Text(bm.title.ifBlank { bm.url }, maxLines = 1, overflow = TextOverflow.Ellipsis) },
            text = {
                Column {
                    if (!bm.isFolder) {
                        ActionText(stringResource(R.string.menu_open_in_new_tab)) {
                            vm.openUrlInNewTab(bm.url); selected = null; onBack()
                        }
                        ActionText(stringResource(R.string.menu_copy_link)) {
                            AppIntents.copyToClipboard(context, "URL", bm.url); selected = null
                        }
                    }
                    if (bm.isFolder) {
                        ActionText(stringResource(R.string.new_folder)) {
                            selected = null
                            scope.launch { folderStack = folderStack + bm.id }
                        }
                    }
                    ActionText(stringResource(R.string.edit_bookmark)) { editing = bm; selected = null }
                    ActionText("Move to folder…") { moveTarget = bm; selected = null }
                    ActionText(stringResource(R.string.delete), destructive = true) { confirmDelete = bm; selected = null }
                }
            },
            confirmButton = { TextButton(onClick = { selected = null }) { Text(stringResource(R.string.cancel)) } }
        )
    }

    editing?.let { bm ->
        var title by remember(bm.id) { mutableStateOf(bm.title) }
        var url by remember(bm.id) { mutableStateOf(bm.url) }
        AlertDialog(
            onDismissRequest = { editing = null },
            title = { Text(stringResource(R.string.edit_bookmark)) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    OutlinedTextField(value = title, onValueChange = { title = it }, label = { Text(stringResource(R.string.title)) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    if (!bm.isFolder) {
                        OutlinedTextField(value = url, onValueChange = { url = it }, label = { Text(stringResource(R.string.url)) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    scope.launch {
                        val updated = bm.copy(title = title.trim(), url = if (bm.isFolder) bm.url else url.trim())
                        vm.app.bookmarks.update(updated)
                        editing = null
                    }
                }) { Text(stringResource(R.string.save)) }
            },
            dismissButton = { TextButton(onClick = { editing = null }) { Text(stringResource(R.string.cancel)) } }
        )
    }

    if (showAdd) {
        var title by remember { mutableStateOf("") }
        var url by remember { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { showAdd = false },
            title = { Text(stringResource(R.string.add_bookmark)) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    OutlinedTextField(value = title, onValueChange = { title = it }, label = { Text(stringResource(R.string.title)) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    OutlinedTextField(value = url, onValueChange = { url = it }, label = { Text(stringResource(R.string.url)) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    scope.launch {
                        if (url.isNotBlank()) vm.app.bookmarks.add(title.ifBlank { url }.trim(), url.trim(), currentFolder)
                        showAdd = false
                    }
                }) { Text(stringResource(R.string.save)) }
            },
            dismissButton = { TextButton(onClick = { showAdd = false }) { Text(stringResource(R.string.cancel)) } }
        )
    }

    if (showNewFolder) {
        var name by remember { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { showNewFolder = false },
            title = { Text(stringResource(R.string.new_folder)) },
            text = { OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text(stringResource(R.string.name)) }, singleLine = true, modifier = Modifier.fillMaxWidth()) },
            confirmButton = {
                TextButton(onClick = {
                    scope.launch {
                        if (name.isNotBlank()) vm.app.bookmarks.addFolder(name.trim(), currentFolder)
                        showNewFolder = false
                    }
                }) { Text(stringResource(R.string.ok)) }
            },
            dismissButton = { TextButton(onClick = { showNewFolder = false }) { Text(stringResource(R.string.cancel)) } }
        )
    }

    moveTarget?.let { bm ->
        val folders = allBookmarks.filter { it.isFolder }
        AlertDialog(
            onDismissRequest = { moveTarget = null },
            title = { Text("Move to folder") },
            text = {
                LazyColumn(Modifier.height(320.dp)) {
                    item {
                        ActionText(stringResource(R.string.my_bookmarks) + " (root)") {
                            scope.launch {
                                val updated = bm.copy(parentId = Bookmark.ROOT_ID)
                                vm.app.bookmarks.update(updated)
                                moveTarget = null
                            }
                        }
                    }
                    items(folders, key = { it.id }) { folder ->
                        if (folder.id != bm.id) {
                            ActionText(folder.title) {
                                scope.launch {
                                    val descendantIds = runCatching { vm.app.bookmarks.descendantsOf(folder.id) }.getOrDefault(emptyList())
                                    if (bm.id !in descendantIds) {
                                        vm.app.bookmarks.update(bm.copy(parentId = folder.id))
                                    }
                                    moveTarget = null
                                }
                            }
                        }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { moveTarget = null }) { Text(stringResource(R.string.cancel)) } }
        )
    }

    confirmDelete?.let { bm ->
        AlertDialog(
            onDismissRequest = { confirmDelete = null },
            title = { Text(stringResource(R.string.delete)) },
            text = { Text(bm.title.ifBlank { bm.url }) },
            confirmButton = {
                TextButton(onClick = {
                    scope.launch {
                        runCatching { vm.app.bookmarks.delete(bm) }
                        allBookmarks = runCatching { vm.app.bookmarks.allList() }.getOrDefault(emptyList())
                        message = context.getString(R.string.bookmark_deleted)
                        confirmDelete = null
                    }
                }) { Text(stringResource(R.string.delete)) }
            },
            dismissButton = { TextButton(onClick = { confirmDelete = null }) { Text(stringResource(R.string.cancel)) } }
        )
    }

    @Suppress("unused") val unused = listOf(Icons.Filled.Edit, Icons.Filled.Delete, Icons.Filled.OpenInBrowser, Icons.Filled.Person)
}

@Composable
private fun ActionText(label: String, destructive: Boolean = false, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable { onClick() }.padding(vertical = 12.dp, horizontal = 4.dp)
    ) {
        Text(
            label,
            style = MaterialTheme.typography.bodyLarge,
            color = if (destructive) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface
        )
    }
}
