package org.kimia.browser.ui.root

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import org.kimia.browser.R
import org.kimia.browser.core.root.ModuleSupport
import org.kimia.browser.core.root.RootCapabilities
import org.kimia.browser.core.root.RootModule
import org.kimia.browser.ui.browser.BrowserViewModel
import org.kimia.browser.ui.components.ConfirmDialog
import org.kimia.browser.ui.components.KimiaIconButton
import org.kimia.browser.ui.components.SectionCard
import org.kimia.browser.ui.settings.ActionRow
import org.kimia.browser.ui.settings.InfoTextRow
import org.kimia.browser.ui.settings.SettingsScaffold
import org.kimia.browser.ui.settings.SwitchRow
import java.util.Locale

/** Pages of the Root Extensions hub, in display order. */
val ROOT_PAGE_MODULES: List<RootModule> = listOf(
    RootModule.DASHBOARD,
    RootModule.NETWORK,
    RootModule.PRIVACY,
    RootModule.CERTIFICATES,
    RootModule.DOWNLOADS,
    RootModule.BACKUP,
    RootModule.PERMISSIONS,
    RootModule.PROCESS,
    RootModule.SYSTEM,
    RootModule.AUTOMATION,
    RootModule.DIAGNOSTICS,
    RootModule.HISTORY
)

@Composable
fun rootModuleTitleRes(module: RootModule): Int = when (module) {
    RootModule.DASHBOARD -> R.string.root_dashboard
    RootModule.NETWORK -> R.string.root_network
    RootModule.PRIVACY -> R.string.root_privacy
    RootModule.CERTIFICATES -> R.string.root_certificates
    RootModule.DOWNLOADS -> R.string.root_downloads
    RootModule.BACKUP -> R.string.root_backup
    RootModule.PERMISSIONS -> R.string.root_permissions
    RootModule.PROCESS -> R.string.root_process
    RootModule.SYSTEM -> R.string.root_system
    RootModule.AUTOMATION -> R.string.root_automation
    RootModule.DIAGNOSTICS -> R.string.root_diagnostics
    RootModule.HISTORY -> R.string.root_history
}

@Composable
fun supportLabel(support: ModuleSupport): String = stringResource(
    when (support) {
        ModuleSupport.SUPPORTED -> R.string.root_status_supported
        ModuleSupport.UNSUPPORTED -> R.string.root_status_unsupported
        ModuleSupport.PERMISSION_REQUIRED -> R.string.root_status_permission
        ModuleSupport.PARTIAL -> R.string.root_status_partial
        ModuleSupport.ERROR -> R.string.root_status_error
    }
)

@Composable
fun SupportDot(support: ModuleSupport) {
    val color = when (support) {
        ModuleSupport.SUPPORTED -> MaterialTheme.colorScheme.primary
        ModuleSupport.PARTIAL -> MaterialTheme.colorScheme.tertiary
        ModuleSupport.PERMISSION_REQUIRED -> MaterialTheme.colorScheme.error
        ModuleSupport.ERROR -> MaterialTheme.colorScheme.error
        ModuleSupport.UNSUPPORTED -> MaterialTheme.colorScheme.onSurfaceVariant
    }
    Box(
        Modifier.size(10.dp).clip(CircleShape).background(color)
    )
}

/** Latest operation result banner (real feedback, not decoration). */
@Composable
fun RootLastResult(vm: RootViewModel) {
    val last by vm.lastResult.collectAsState()
    val busy by vm.busy.collectAsState()
    if (busy) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
            Spacer(Modifier.width(10.dp))
            Text("Working…")
        }
    }
    last?.let { text ->
        Card(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp),
            shape = RoundedCornerShape(16.dp)
        ) {
            Text(
                text,
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.padding(14.dp)
            )
        }
    }
}

@Composable
fun RootHubScreen(browserVm: BrowserViewModel, onBack: () -> Unit) {
    val vm: RootViewModel = viewModel()
    var page by remember { mutableStateOf<RootModule?>(null) }
    val caps by vm.capabilities.collectAsState()
    val hubConfig by vm.config.collectAsState()

    val current = page
    if (current == null) {
        SettingsScaffold(title = stringResource(R.string.root_extensions), onBack = onBack) {
            item { RootLastResult(vm) }
            item {
                SectionCard {
                    SwitchRow(
                        "Root extension",
                        "Optional. The browser works normally without root.",
                        checked = hubConfig.enabled,
                        onChange = { on -> vm.op { vm.engine.setExtensionEnabled(on) } }
                    )
                    ActionRow(stringResource(R.string.root_request), caps?.implementation?.label ?: "") {
                        vm.op { vm.engine.requestRootAccess() }
                    }
                    ActionRow(stringResource(R.string.root_refresh)) { vm.refresh() }
                }
            }
            items(ROOT_PAGE_MODULES.size, key = { ROOT_PAGE_MODULES[it].id }) { index ->
                val module = ROOT_PAGE_MODULES[index]
                val report = caps?.report(module)
                Card(
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
                    shape = RoundedCornerShape(16.dp)
                ) {
                    Row(
                        Modifier.fillMaxWidth()
                            .clickable { page = module }
                            .padding(horizontal = 16.dp, vertical = 14.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        if (report != null) {
                            SupportDot(report.support)
                            Spacer(Modifier.width(12.dp))
                        }
                        Text(
                            stringResource(rootModuleTitleRes(module)),
                            style = MaterialTheme.typography.bodyLarge,
                            modifier = Modifier.weight(1f),
                            color = MaterialTheme.colorScheme.onSurface
                        )
                        if (report != null) {
                            Text(
                                supportLabel(report.support),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                            Spacer(Modifier.width(8.dp))
                        }
                        Text(
                            "›",
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(start = 2.dp)
                        )
                    }
                }
            }
            item { InfoTextRow(stringResource(R.string.root_confirm_destructive)) }
        }
    } else {
        val backToHub: () -> Unit = { page = null }
        when (current) {
            RootModule.DASHBOARD -> RootDashboardScreen(vm, backToHub)
            RootModule.NETWORK -> RootNetworkScreen(vm, backToHub)
            RootModule.PRIVACY -> RootPrivacyScreen(browserVm, vm, backToHub)
            RootModule.CERTIFICATES -> RootCertificatesScreen(vm, backToHub)
            RootModule.DOWNLOADS -> RootDownloadsScreen(vm, backToHub)
            RootModule.BACKUP -> RootBackupScreen(browserVm, vm, backToHub)
            RootModule.PERMISSIONS -> RootPermissionsScreen(vm, backToHub)
            RootModule.PROCESS -> RootProcessScreen(vm, backToHub)
            RootModule.SYSTEM -> RootSystemScreen(vm, backToHub)
            RootModule.AUTOMATION -> RootAutomationScreen(vm, backToHub)
            RootModule.DIAGNOSTICS -> RootDiagnosticsScreen(vm, backToHub)
            RootModule.HISTORY -> RootHistoryScreen(vm, backToHub)
        }
    }
}

// -------------------------------------------------------------- dashboard

@Composable
private fun RootDashboardScreen(vm: RootViewModel, onBack: () -> Unit) {
    val caps by vm.capabilities.collectAsState()
    val cfg by vm.config.collectAsState()
    val rollbacks by vm.rollbacks.collectAsState()
    SettingsScaffold(title = stringResource(R.string.root_dashboard), onBack = onBack) {
        item { RootLastResult(vm) }
        item {
            SectionCard(title = stringResource(R.string.root_dashboard)) {
                val c = caps
                if (c == null) {
                    Text("Detecting…", Modifier.padding(16.dp))
                } else {
                    DashboardRow("Implementation", c.implementation.label)
                    DashboardRow("su", c.suPath ?: "—")
                    DashboardRow(
                        stringResource(R.string.root_permissions),
                        if (c.rootGranted) stringResource(R.string.root_granted)
                        else stringResource(R.string.root_not_granted)
                    )
                    if (c.magiskVersion.isNotBlank()) DashboardRow("Magisk", c.magiskVersion)
                    DashboardRow("Android", c.androidVersion)
                    DashboardRow("Kernel", c.kernelVersion.ifBlank { "—" })
                    DashboardRow("SELinux", c.selinuxMode.ifBlank { "—" })
                    DashboardRow(
                        "Modules supported",
                        "${c.supportedCount} supported · ${c.partialCount} partial (of ${c.reports.size})"
                    )
                }
                if (cfg.enabled && caps?.rootAvailable == false) {
                    InfoTextRow(stringResource(R.string.root_not_detected))
                }
            }
        }
        item {
            SectionCard {
                ActionRow(stringResource(R.string.root_request)) {
                    vm.op { vm.engine.requestRootAccess() }
                }
                ActionRow(stringResource(R.string.root_refresh)) { vm.refresh() }
                ActionRow(
                    stringResource(R.string.root_rollback_last),
                    if (rollbacks.isEmpty()) "Nothing to roll back"
                    else "${rollbacks.size} change(s) can be undone",
                    trailing = rollbacks.size.takeIf { it > 0 }?.toString()
                ) {
                    if (rollbacks.isNotEmpty()) vm.op { vm.engine.rollbackLast() }
                }
            }
        }
        if (rollbacks.isNotEmpty()) {
            item {
                SectionCard(title = "Undo available") {
                    rollbacks.takeLast(5).reversed().forEach { rec ->
                        Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                            Text(rec.operation, fontWeight = FontWeight.Medium)
                            Text(
                                rec.description.ifBlank { "Reversible change" },
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                            TextButton(onClick = { vm.op { vm.engine.rollbackById(rec.id) } }) {
                                Text("Roll back")
                            }
                        }
                    }
                }
            }
        }
        item { InfoTextRow(stringResource(R.string.root_confirm_destructive)) }
    }
}

@Composable
private fun DashboardRow(label: String, value: String) {
    Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp)) {
        Text(
            label, Modifier.weight(1f),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        Text(value, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
    }
}

// ------------------------------------------------------------ permissions

@Composable
private fun RootPermissionsScreen(vm: RootViewModel, onBack: () -> Unit) {
    val cfg by vm.config.collectAsState()
    val caps by vm.capabilities.collectAsState()
    val authorizable = listOf(
        RootModule.NETWORK, RootModule.PRIVACY, RootModule.CERTIFICATES,
        RootModule.DOWNLOADS, RootModule.BACKUP, RootModule.PROCESS,
        RootModule.SYSTEM, RootModule.AUTOMATION
    )
    SettingsScaffold(title = stringResource(R.string.root_permissions), onBack = onBack) {
        item { RootLastResult(vm) }
        item {
            SectionCard(title = stringResource(R.string.root_permissions)) {
                SwitchRow(
                    "Root extension",
                    "Master switch. When off, no root detection or execution happens.",
                    checked = cfg.enabled,
                    onChange = { on -> vm.op { vm.engine.setExtensionEnabled(on) } }
                )
                ActionRow(stringResource(R.string.root_request), caps?.suPath ?: "No su binary found") {
                    vm.op { vm.engine.requestRootAccess() }
                }
                ActionRow(stringResource(R.string.root_refresh)) { vm.refresh() }
                SwitchRow(
                    "Confirm destructive operations",
                    "Ask before changes that modify system state",
                    checked = cfg.confirmDestructive,
                    onChange = { v -> vm.updateConfig { it.apply { confirmDestructive = v } } }
                )
                SwitchRow(
                    "Encrypt root backups",
                    "Device-key encryption for root backup files",
                    checked = cfg.encryptBackups,
                    onChange = { v -> vm.updateConfig { it.apply { encryptBackups = v } } }
                )
                SwitchRow(
                    "Operation logging",
                    "Keep an auditable local history of root operations",
                    checked = cfg.operationLogging,
                    onChange = { v -> vm.updateConfig { it.apply { operationLogging = v } } }
                )
            }
        }
        item {
            SectionCard(title = "Module authorization") {
                authorizable.forEach { module ->
                    SwitchRow(
                        stringResource(rootModuleTitleRes(module)),
                        caps?.report(module)?.reason,
                        checked = cfg.isAuthorized(module),
                        onChange = { on -> vm.op { vm.engine.setModuleAuthorized(module, on) } }
                    )
                }
            }
        }
        item {
            InfoTextRow(
                "Revoking a module immediately blocks its operations. Root is requested only when you tap “Request root” or run an authorized operation — never silently, and never from web content."
            )
        }
    }
}

// ------------------------------------------------------------ diagnostics

@Composable
private fun RootDiagnosticsScreen(vm: RootViewModel, onBack: () -> Unit) {
    var text by remember { mutableStateOf<String?>(null) }
    var refreshKey by remember { mutableStateOf(0) }
    val clipboard = LocalClipboardManager.current
    LaunchedEffect(refreshKey) {
        text = vm.loadDiagnostics()
    }
    SettingsScaffold(title = stringResource(R.string.root_diagnostics), onBack = onBack) {
        item { RootLastResult(vm) }
        item {
            SectionCard {
                ActionRow(stringResource(R.string.root_refresh)) {
                    refreshKey++
                }
                ActionRow("Copy diagnostics", "For bug reports — contains no personal browsing data") {
                    text?.let { clipboard.setText(AnnotatedString(it)) }
                }
                val current = text
                if (current == null) {
                    Text("Collecting…", Modifier.padding(16.dp))
                } else {
                    Text(
                        current,
                        style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.padding(16.dp)
                    )
                }
            }
        }
    }
}

// ---------------------------------------------------------------- history

@Composable
private fun RootHistoryScreen(vm: RootViewModel, onBack: () -> Unit) {
    val entries by vm.logEntries.collectAsState()
    var confirmClear by remember { mutableStateOf(false) }
    val fmt = remember { java.text.SimpleDateFormat("MM-dd HH:mm:ss", Locale.US) }
    SettingsScaffold(title = stringResource(R.string.root_history), onBack = onBack) {
        item { RootLastResult(vm) }
        item {
            SectionCard {
                ActionRow("Clear operation history", "Deletes the local audit log on this device", destructive = true) {
                    confirmClear = true
                }
                if (entries.isEmpty()) {
                    Text("No root operations recorded yet.", Modifier.padding(16.dp))
                }
            }
        }
        items(entries.size, key = { entries[entries.lastIndex - it].id }) { index ->
            val e = entries[entries.lastIndex - index]
            Card(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
                shape = RoundedCornerShape(16.dp)
            ) {
                Column(Modifier.padding(14.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(
                            e.operation, fontWeight = FontWeight.Medium,
                            modifier = Modifier.weight(1f)
                        )
                        Text(
                            e.status.name,
                            style = MaterialTheme.typography.bodySmall,
                            color = when (e.status) {
                                org.kimia.browser.core.root.RootOpStatus.SUCCESS,
                                org.kimia.browser.core.root.RootOpStatus.ROLLED_BACK ->
                                    MaterialTheme.colorScheme.primary
                                org.kimia.browser.core.root.RootOpStatus.DENIED,
                                org.kimia.browser.core.root.RootOpStatus.FAILED ->
                                    MaterialTheme.colorScheme.error
                                else -> MaterialTheme.colorScheme.onSurfaceVariant
                            }
                        )
                    }
                    if (e.detail.isNotBlank()) {
                        Text(
                            e.detail,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                    Text(
                        "${fmt.format(java.util.Date(e.timestamp))} · ${e.module}" +
                            if (e.durationMs > 0) " · ${e.durationMs} ms" else "" +
                            if (e.hasRollback) " · reversible" else "",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
            }
        }
        item { Spacer(Modifier.height(16.dp)) }
    }
    if (confirmClear) {
        ConfirmDialog(
            title = "Clear operation history",
            message = "The local audit log of root operations will be deleted. This cannot be undone.",
            confirmLabel = "Clear",
            onConfirm = {
                confirmClear = false
                vm.engine.logger.clear()
            },
            onDismiss = { confirmClear = false }
        )
    }
}

/** Small delete icon button used by list rows. */
@Composable
fun RootDeleteButton(description: String, onClick: () -> Unit) {
    KimiaIconButton(Icons.Filled.Delete, description, onClick = onClick)
}

/** Refresh icon button used next to live status values. */
@Composable
fun RootRefreshButton(onClick: () -> Unit) {
    KimiaIconButton(Icons.Filled.Refresh, "Refresh", onClick = onClick)
}

@Suppress("unused") private fun unusedCaps(c: RootCapabilities?) = c?.reports?.size ?: 0
