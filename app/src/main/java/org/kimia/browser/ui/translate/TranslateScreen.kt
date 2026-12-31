package org.kimia.browser.ui.translate

import androidx.compose.foundation.clickable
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
import androidx.compose.material.icons.automirrored.filled.CompareArrows
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.History
import androidx.compose.material.icons.filled.Language
import androidx.compose.material.icons.filled.Translate
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import org.kimia.browser.R
import org.kimia.browser.core.model.TranslationRecord
import org.kimia.browser.core.translate.LanguageDetector
import org.kimia.browser.core.translate.Languages
import org.kimia.browser.ui.browser.BrowserViewModel
import org.kimia.browser.ui.components.KimiaIconButton
import org.kimia.browser.util.AppIntents

@Composable
fun TranslateScreen(
    vm: BrowserViewModel,
    prefill: String?,
    onBack: () -> Unit
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val settings by vm.settings.collectAsState()
    val history by vm.app.translations.recent(50).collectAsState(initial = emptyList())

    var input by remember(prefill) { mutableStateOf(prefill ?: "") }
    var fromCode by remember { mutableStateOf("auto") }
    var toCode by remember(settings.translationTargetLanguage) { mutableStateOf(settings.translationTargetLanguage) }
    var detected by remember { mutableStateOf<String?>(null) }
    var result by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var pickFor by remember { mutableStateOf<String?>(null) } // "from" / "to"
    var confirmClear by remember { mutableStateOf(false) }

    LaunchedEffect(input) {
        detected = if (input.isNotBlank()) LanguageDetector.detect(input) else null
    }

    fun doTranslate() {
        if (input.isBlank() || busy) return
        busy = true
        error = null
        scope.launch {
            val from = if (fromCode == "auto") (detected ?: "en") else fromCode
            val outcome = vm.translateText(input, from, toCode)
            busy = false
            outcome.fold(
                onSuccess = { result = it },
                onFailure = { error = it.message ?: "Translation failed. Check your connection." }
            )
        }
    }

    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            KimiaIconButton(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back), onBack)
            Text(
                stringResource(R.string.translate),
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.weight(1f).padding(start = 4.dp)
            )
            if (history.isNotEmpty()) {
                KimiaIconButton(Icons.Filled.Delete, stringResource(R.string.delete)) { confirmClear = true }
            }
        }

        LazyColumn(
            Modifier.fillMaxSize().padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            item {
                Card(
                    modifier = Modifier.fillMaxWidth().padding(top = 6.dp),
                    shape = RoundedCornerShape(16.dp)
                ) {
                    Column(Modifier.padding(14.dp)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Icon(Icons.Filled.Language, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                            Spacer(Modifier.width(8.dp))
                            Text(
                                stringResource(R.string.translation_requires_internet),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                        Spacer(Modifier.height(10.dp))
                        OutlinedTextField(
                            value = input,
                            onValueChange = { input = it; result = null; error = null },
                            placeholder = { Text(stringResource(R.string.translate_hint)) },
                            modifier = Modifier.fillMaxWidth(),
                            minLines = 4
                        )
                        if (detected != null) {
                            Spacer(Modifier.height(6.dp))
                            Text(
                                stringResource(R.string.detected_language) + " " + Languages.nameOf(detected!!),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.primary
                            )
                        }
                    }
                }
            }

            item {
                Row(
                    Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    LangPicker(
                        label = if (fromCode == "auto") "Auto-detect" else Languages.nameOf(fromCode),
                        modifier = Modifier.weight(1f)
                    ) { pickFor = "from" }
                    KimiaIconButton(Icons.AutoMirrored.Filled.CompareArrows, "Swap languages") {
                        val oldFrom = if (fromCode == "auto") (detected ?: "en") else fromCode
                        fromCode = toCode
                        toCode = oldFrom
                        result = null
                    }
                    LangPicker(
                        label = Languages.nameOf(toCode),
                        modifier = Modifier.weight(1f)
                    ) { pickFor = "to" }
                }
            }

            item {
                Button(
                    onClick = { doTranslate() },
                    enabled = input.isNotBlank() && !busy,
                    modifier = Modifier.fillMaxWidth()
                ) {
                    if (busy) {
                        CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                        Spacer(Modifier.width(10.dp))
                    } else {
                        Icon(Icons.Filled.Translate, contentDescription = null)
                        Spacer(Modifier.width(8.dp))
                    }
                    Text(stringResource(R.string.translate))
                }
                if (error != null) {
                    Spacer(Modifier.height(8.dp))
                    Text(error!!, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
                }
            }

            result?.let { translated ->
                item {
                    Card(
                        modifier = Modifier.fillMaxWidth(),
                        shape = RoundedCornerShape(16.dp)
                    ) {
                        Column(Modifier.padding(16.dp)) {
                            Text(Languages.nameOf(toCode), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
                            Spacer(Modifier.height(8.dp))
                            Text(translated, style = MaterialTheme.typography.bodyLarge)
                            Spacer(Modifier.height(10.dp))
                            TextButton(onClick = { AppIntents.copyToClipboard(context, "Translation", translated) }) {
                                Icon(Icons.Filled.ContentCopy, contentDescription = null, Modifier.size(18.dp))
                                Spacer(Modifier.width(6.dp))
                                Text(stringResource(R.string.copy_text))
                            }
                        }
                    }
                }
            }

            if (history.isNotEmpty()) {
                item {
                    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(top = 8.dp)) {
                        Icon(Icons.Filled.History, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(8.dp))
                        Text(stringResource(R.string.translation_history), style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold)
                    }
                }
                items(history, key = { it.id }) { record: TranslationRecord ->
                    Card(
                        modifier = Modifier.fillMaxWidth().clickable {
                            input = record.sourceText
                            result = record.translatedText
                            fromCode = record.sourceLanguage
                            toCode = record.targetLanguage
                        },
                        shape = RoundedCornerShape(14.dp)
                    ) {
                        Row(Modifier.padding(14.dp), verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text(
                                    "${Languages.nameOf(record.sourceLanguage)} → ${Languages.nameOf(record.targetLanguage)}",
                                    style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.primary
                                )
                                Text(record.sourceText, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
                                Text(record.translatedText, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                            KimiaIconButton(Icons.Filled.Delete, stringResource(R.string.delete)) {
                                scope.launch { vm.app.translations.delete(record.id) }
                            }
                        }
                    }
                }
                item { Spacer(Modifier.height(16.dp)) }
            }
        }
    }

    pickFor?.let { which ->
        AlertDialog(
            onDismissRequest = { pickFor = null },
            title = { Text(if (which == "from") "Source language" else "Target language") },
            text = {
                LazyColumn(Modifier.height(400.dp)) {
                    if (which == "from") {
                        item {
                            LangRow("Auto-detect", selected = fromCode == "auto") {
                                fromCode = "auto"; pickFor = null
                            }
                        }
                    }
                    items(Languages.SUPPORTED, key = { it.code }) { lang ->
                        LangRow("${lang.englishName} · ${lang.nativeName}", selected = (if (which == "from") fromCode else toCode) == lang.code) {
                            if (which == "from") fromCode = lang.code else {
                                toCode = lang.code
                                vm.updateSettings { it.copy(translationTargetLanguage = lang.code) }
                            }
                            pickFor = null
                        }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { pickFor = null }) { Text(stringResource(R.string.close)) } }
        )
    }

    if (confirmClear) {
        AlertDialog(
            onDismissRequest = { confirmClear = false },
            title = { Text(stringResource(R.string.translation_history)) },
            text = { Text("Delete all translation history?") },
            confirmButton = {
                TextButton(onClick = { scope.launch { vm.app.translations.clearAll() }; confirmClear = false }) { Text(stringResource(R.string.delete)) }
            },
            dismissButton = { TextButton(onClick = { confirmClear = false }) { Text(stringResource(R.string.cancel)) } }
        )
    }
}

@Composable
private fun LangPicker(label: String, modifier: Modifier = Modifier, onClick: () -> Unit) {
    Card(modifier = modifier.clickable { onClick() }, shape = RoundedCornerShape(14.dp)) {
        Text(
            label,
            modifier = Modifier.padding(horizontal = 14.dp, vertical = 14.dp),
            style = MaterialTheme.typography.bodyLarge,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
    }
}

@Composable
private fun LangRow(label: String, selected: Boolean, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable { onClick() }.padding(vertical = 12.dp, horizontal = 6.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(label, Modifier.weight(1f), fontWeight = if (selected) FontWeight.Bold else FontWeight.Normal)
        if (selected) Text("✓", color = MaterialTheme.colorScheme.primary, fontWeight = FontWeight.Bold)
    }
}

@Suppress("unused")
private val unusedBox = Box::class
