package org.kimia.browser.ui.root

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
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
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import org.kimia.browser.R
import org.kimia.browser.core.download.DownloadCore
import org.kimia.browser.core.root.AutomationCore
import org.kimia.browser.core.root.CertificateCore
import org.kimia.browser.core.root.HostsEngine
import org.kimia.browser.core.root.ProcessProfile
import org.kimia.browser.core.root.RootBackupCore
import org.kimia.browser.core.root.RootModule
import org.kimia.browser.core.root.RootOpStatus
import org.kimia.browser.root.ConnectionSummary
import org.kimia.browser.root.PrivacyTarget
import org.kimia.browser.root.ProcessSnapshot
import org.kimia.browser.root.RootBackupFile
import org.kimia.browser.root.RootOpResult
import org.kimia.browser.ui.browser.BrowserViewModel
import org.kimia.browser.ui.components.ConfirmDialog
import org.kimia.browser.ui.components.SectionCard
import org.kimia.browser.ui.settings.ActionRow
import org.kimia.browser.ui.settings.ChoiceRow
import org.kimia.browser.ui.settings.InfoTextRow
import org.kimia.browser.ui.settings.SettingsScaffold
import org.kimia.browser.ui.settings.SliderRow
import org.kimia.browser.ui.settings.SwitchRow
import org.kimia.browser.ui.settings.rememberTextEditDialog
import java.io.File
import java.util.Locale

// --------------------------------------------------------------- utilities

/** Runs [action] directly, or stores it behind a confirmation dialog. */
@Composable
private fun rememberConfirmGate(
    confirmDestructive: Boolean
): Pair<@Composable () -> Unit, (String, () -> Unit) -> Unit> {
    var pending by remember { mutableStateOf<Pair<String, () -> Unit>?>(null) }
    val gate: (String, () -> Unit) -> Unit = { message, action ->
        if (confirmDestructive) pending = message to action else action()
    }
    val dialog: @Composable () -> Unit = {
        pending?.let { (message, action) ->
            ConfirmDialog(
                title = "Confirm",
                message = message,
                confirmLabel = stringResource(R.string.ok),
                onConfirm = { pending = null; action() },
                onDismiss = { pending = null }
            )
        }
    }
    return dialog to gate
}

@Composable
private fun MessageDialog(title: String, message: String, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Text(
                message,
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.heightIn(max = 420.dp).verticalScroll(rememberScrollState())
            )
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.close)) } }
    )
}

@Composable
private fun SupportHeader(vm: RootViewModel, module: RootModule) {
    val caps by vm.capabilities.collectAsState()
    val report = caps?.report(module)
    if (report != null) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            SupportDot(report.support)
            Spacer(Modifier.width(10.dp))
            Column(Modifier.weight(1f)) {
                Text(supportLabel(report.support), fontWeight = FontWeight.Medium)
                if (report.reason.isNotBlank()) {
                    Text(
                        report.reason,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
            }
        }
    }
}

// ------------------------------------------------------------------ network

@Composable
fun RootNetworkScreen(vm: RootViewModel, onBack: () -> Unit) {
    val cfg by vm.config.collectAsState()
    val state by vm.networkState.collectAsState()
    val scope = rememberCoroutineScope()
    val clipboard = LocalClipboardManager.current
    val editText = rememberTextEditDialog()
    val (confirmDialog, gate) = rememberConfirmGate(cfg.confirmDestructive)
    var showIpDialog by remember { mutableStateOf(false) }
    var showDomainDialog by remember { mutableStateOf(false) }
    var preview by remember { mutableStateOf<String?>(null) }
    var connections by remember { mutableStateOf<ConnectionSummary?>(null) }
    var currentProxy by remember { mutableStateOf("") }

    LaunchedEffect(Unit) {
        connections = vm.loadConnections()
        currentProxy = vm.loadCurrentProxy()
    }

    val blockedCount = remember(cfg.blockedDomains) {
        HostsEngine.parseDomainList(cfg.blockedDomains).first.size
    }
    val allowedCount = remember(cfg.allowedDomains) {
        HostsEngine.parseDomainList(cfg.allowedDomains).first.size
    }

    SettingsScaffold(title = stringResource(R.string.root_network), onBack = onBack) {
        item { RootLastResult(vm) }
        item {
            SectionCard(title = stringResource(R.string.root_network)) {
                SupportHeader(vm, RootModule.NETWORK)
            }
        }
        item {
            SectionCard(title = "System hosts blocking") {
                SwitchRow(
                    "Hosts blocking",
                    "Block domains system-wide via /etc/hosts (applies to all apps)",
                    checked = cfg.hostsBlockingEnabled,
                    onChange = { v -> vm.updateConfig { it.apply { hostsBlockingEnabled = v } } }
                )
                ActionRow("Apply hosts file", "Backs up the current /etc/hosts first; reversible") {
                    gate("Replace /etc/hosts with the generated blocking file? The current file is backed up and can be restored.") {
                        vm.op { vm.engine.applyHosts() }
                    }
                }
                ActionRow(
                    "Restore previous /etc/hosts",
                    if (state.hostsBackupPath.isBlank()) "No backup recorded" else "Backup available"
                ) {
                    gate("Restore the backed-up /etc/hosts?") { vm.op { vm.engine.restoreHosts() } }
                }
                ActionRow("Preview generated hosts file") {
                    scope.launch { preview = vm.previewHosts() }
                }
                ActionRow("Blocked domains", "$blockedCount domains") {
                    editText("Blocked domains (one per line)", cfg.blockedDomains, false) { v ->
                        vm.updateConfig { it.apply { blockedDomains = v } }
                    }
                }
                ActionRow("Allowed domains", "$allowedCount domains — never blocked") {
                    editText("Allowed domains (one per line)", cfg.allowedDomains, false) { v ->
                        vm.updateConfig { it.apply { allowedDomains = v } }
                    }
                }
                ActionRow("Custom hosts entries", "Lines like: 192.168.1.5 printer.local") {
                    editText("Custom hosts entries", cfg.customHostsEntries, false) { v ->
                        vm.updateConfig { it.apply { customHostsEntries = v } }
                    }
                }
                ActionRow("Import domains from text", "Paste a hosts/list text; valid domains are merged") {
                    editText("Import domains", "", false) { v ->
                        vm.op { vm.engine.importBlockedDomains(v) }
                    }
                }
                ActionRow("Export blocked domains", "Copies the list to the clipboard") {
                    scope.launch {
                        clipboard.setText(AnnotatedString(vm.engine.exportBlockedDomains()))
                    }
                }
            }
        }
        item {
            SectionCard(title = "Firewall IP rules") {
                if (state.firewallRules.isEmpty()) {
                    Text("No active firewall rules.", Modifier.padding(16.dp))
                }
                state.firewallRules.forEach { serialized ->
                    val rule = vm.engine.parseRule(serialized)
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            rule?.describe() ?: serialized,
                            Modifier.weight(1f),
                            style = MaterialTheme.typography.bodyMedium
                        )
                        RootDeleteButton("Remove rule") {
                            vm.op { vm.engine.unblockIp(serialized) }
                        }
                    }
                }
                ActionRow("Block IP address…", "IP + optional protocol/port via iptables/ip6tables") {
                    showIpDialog = true
                }
                ActionRow("Block domain via firewall…", "Resolves the domain, then blocks its IPs") {
                    showDomainDialog = true
                }
            }
        }
        item {
            SectionCard(title = "DNS & proxy") {
                ActionRow("Primary DNS", cfg.primaryDns.ifBlank { "Not set" }) {
                    editText("Primary DNS (IP)", cfg.primaryDns, true) { v ->
                        vm.updateConfig { it.apply { primaryDns = v } }
                    }
                }
                ActionRow("Secondary DNS", cfg.secondaryDns.ifBlank { "Not set" }) {
                    editText("Secondary DNS (IP)", cfg.secondaryDns, true) { v ->
                        vm.updateConfig { it.apply { secondaryDns = v } }
                    }
                }
                ActionRow("Apply DNS redirection", "Sets net.dns1/net.dns2 (previous values kept for rollback)") {
                    gate("Change the system DNS properties? Previous values are saved for rollback.") {
                        vm.op { vm.engine.applyDns() }
                    }
                }
                ActionRow("Clear DNS redirection") {
                    gate("Clear the DNS redirection?") { vm.op { vm.engine.clearDns() } }
                }
                ActionRow("Proxy host", cfg.proxyHost.ifBlank { "Not set" }) {
                    editText("Proxy host (domain or IP)", cfg.proxyHost, true) { v ->
                        vm.updateConfig { it.apply { proxyHost = v } }
                    }
                }
                ActionRow("Proxy port", if (cfg.proxyPort == 0) "Not set" else cfg.proxyPort.toString()) {
                    editText("Proxy port", if (cfg.proxyPort == 0) "" else cfg.proxyPort.toString(), true) { v ->
                        vm.updateConfig { it.apply { proxyPort = v.toIntOrNull() ?: 0 } }
                    }
                }
                ActionRow("Current system proxy", currentProxy.ifBlank { "None" }) {
                    scope.launch { currentProxy = vm.loadCurrentProxy() }
                }
                ActionRow("Apply system proxy") {
                    gate("Set the system-wide HTTP proxy? This affects all apps.") {
                        vm.op { vm.engine.applyProxy() }
                    }
                }
                ActionRow("Clear system proxy") {
                    gate("Clear the system proxy?") { vm.op { vm.engine.clearProxy() } }
                }
            }
        }
        item {
            SectionCard(title = "Network connections") {
                val c = connections
                if (c == null) {
                    Text("Reading…", Modifier.padding(16.dp))
                } else {
                    Text(
                        "Sockets: ${c.totalSockets} · Established: ${c.established} · Listening: ${c.listening}",
                        Modifier.padding(16.dp),
                        style = MaterialTheme.typography.bodyMedium
                    )
                }
                ActionRow("Refresh counts") {
                    scope.launch { connections = vm.loadConnections() }
                }
            }
        }
        item {
            InfoTextRow(
                "Hosts and firewall changes are system-wide and reversible. If a mechanism is unsupported on this device, the module reports it above instead of failing silently."
            )
        }
    }
    confirmDialog()
    if (showIpDialog) {
        IpBlockDialog(
            onDismiss = { showIpDialog = false },
            onConfirm = { ip, proto, port ->
                showIpDialog = false
                vm.op { vm.engine.blockIp(ip, proto, port) }
            }
        )
    }
    if (showDomainDialog) {
        DomainBlockDialog(
            onDismiss = { showDomainDialog = false },
            onConfirm = { domain, proto, port ->
                showDomainDialog = false
                vm.op { vm.engine.blockDomain(domain, proto, port) }
            }
        )
    }
    preview?.let { text ->
        MessageDialog("Hosts file preview", text) { preview = null }
    }
}

@Composable
private fun IpBlockDialog(onDismiss: () -> Unit, onConfirm: (String, String, String) -> Unit) {
    var ip by remember { mutableStateOf("") }
    var port by remember { mutableStateOf("") }
    var proto by remember { mutableStateOf("tcp") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Block IP address") },
        text = {
            Column {
                OutlinedTextField(ip, { ip = it }, label = { Text("IP address") }, singleLine = true)
                Spacer(Modifier.height(8.dp))
                OutlinedTextField(port, { port = it }, label = { Text("Port (optional, e.g. 80 or 8000:8080)") }, singleLine = true)
                Spacer(Modifier.height(8.dp))
                Row {
                    listOf("tcp", "udp", "icmp").forEach { p ->
                        TextButton(onClick = { proto = p }) {
                            Text(if (p == proto) "● $p" else p)
                        }
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = { onConfirm(ip.trim(), proto, port.trim()) }) { Text("Block") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } }
    )
}

@Composable
private fun DomainBlockDialog(onDismiss: () -> Unit, onConfirm: (String, String, String) -> Unit) {
    var domain by remember { mutableStateOf("") }
    var port by remember { mutableStateOf("") }
    var proto by remember { mutableStateOf("tcp") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Block domain via firewall") },
        text = {
            Column {
                OutlinedTextField(domain, { domain = it }, label = { Text("Domain") }, singleLine = true)
                Spacer(Modifier.height(8.dp))
                OutlinedTextField(port, { port = it }, label = { Text("Port (optional)") }, singleLine = true)
                Spacer(Modifier.height(8.dp))
                Row {
                    listOf("tcp", "udp", "icmp").forEach { p ->
                        TextButton(onClick = { proto = p }) {
                            Text(if (p == proto) "● $p" else p)
                        }
                    }
                }
                Text(
                    "The domain is resolved on-device; each IP gets a firewall DROP rule.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
        },
        confirmButton = {
            TextButton(onClick = { onConfirm(domain.trim(), proto, port.trim()) }) { Text("Block") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } }
    )
}

// ------------------------------------------------------------------ privacy

@Composable
fun RootPrivacyScreen(browserVm: BrowserViewModel, vm: RootViewModel, onBack: () -> Unit) {
    val cfg by vm.config.collectAsState()
    val scope = rememberCoroutineScope()
    val editText = rememberTextEditDialog()
    val (confirmDialog, gate) = rememberConfirmGate(cfg.confirmDestructive)
    var cap by remember { mutableStateOf(true) }
    var webviewFiles by remember { mutableStateOf(true) }
    var downloadTemp by remember { mutableStateOf(true) }
    var certCount by remember { mutableStateOf<Int?>(null) }
    var certListText by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(Unit) {
        val result = vm.loadSystemCertificates()
        if (result.output.isNotBlank()) {
            certCount = result.output.lineSequence().count { it.isNotBlank() }
        }
    }

    SettingsScaffold(title = stringResource(R.string.root_privacy), onBack = onBack) {
        item { RootLastResult(vm) }
        item {
            SectionCard {
                SupportHeader(vm, RootModule.PRIVACY)
            }
        }
        item {
            SectionCard(title = "Advanced file cleanup") {
                SwitchRow("App cache", "KIMIA's own cache directories", cap) { cap = it }
                SwitchRow("WebView cache files", "Leftover WebView files on disk (live WebView data is cleared below)", webviewFiles) { webviewFiles = it }
                SwitchRow("Temporary downloads", "Partial (.part) files in the download cache", downloadTemp) { downloadTemp = it }
                ActionRow("Run cleanup", "Only KIMIA-owned directories are touched — never other apps' data") {
                    val targets = buildSet {
                        if (cap) add(PrivacyTarget.APP_CACHE)
                        if (webviewFiles) add(PrivacyTarget.WEBVIEW_CACHE)
                        if (downloadTemp) add(PrivacyTarget.DOWNLOAD_TEMP)
                    }
                    gate("Delete the selected cache/temp files?") {
                        vm.op { vm.engine.cleanupPrivacy(targets) }
                    }
                }
                ActionRow("Secure-delete a KIMIA file…", "Overwrites with zeros, then unlinks (best effort on flash)") {
                    editText("Absolute path inside KIMIA's data directory", "", true) { path ->
                        gate("Secure-delete $path? This cannot be undone.") {
                            vm.op { vm.engine.secureDeleteFile(path.trim()) }
                        }
                    }
                }
            }
        }
        item {
            SectionCard(title = "WebView data (existing browser controls)") {
                ActionRow("Clear cookies, history, cache & form data", "Uses the same WebView APIs as the Privacy screen") {
                    gate("Clear all WebView data now?") {
                        vm.op {
                            if (browserVm.isWebHostAttached) {
                                browserVm.webHost.clearWebData(
                                    history = true, cookies = true, cache = true, formData = true
                                )
                            }
                            RootOpResult(RootOpStatus.SUCCESS, "WebView data cleared")
                        }
                    }
                }
            }
        }
        item {
            SectionCard(title = "System certificates") {
                Text(
                    certCount?.let { "System CA store: $it certificates" } ?: "System CA store: unknown",
                    Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                    style = MaterialTheme.typography.bodyMedium
                )
                ActionRow("List system certificates") {
                    scope.launch {
                        val r = vm.loadSystemCertificates()
                        certListText = r.output.ifBlank { r.message }
                    }
                }
                InfoTextRow("Managing certificates (install/remove/backup) lives in the Certificate Manager.")
            }
        }
    }
    confirmDialog()
    certListText?.let { MessageDialog("System CA certificates", it) { certListText = null } }
    @Suppress("UNUSED_EXPRESSION") scope
}

// -------------------------------------------------------------- certificates

@Composable
fun RootCertificatesScreen(vm: RootViewModel, onBack: () -> Unit) {
    val cfg by vm.config.collectAsState()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val (confirmDialog, gate) = rememberConfirmGate(cfg.confirmDestructive)
    var selected by remember { mutableStateOf<CertificateCore.CertInfo?>(null) }
    var names by remember { mutableStateOf<List<String>>(emptyList()) }
    var namesLoaded by remember { mutableStateOf(false) }

    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) {
            scope.launch {
                val bytes = runCatching {
                    context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                }.getOrNull()
                selected = bytes?.let { CertificateCore.parse(it) }
                if (selected == null) {
                    vm.runOp {
                        RootOpResult(RootOpStatus.FAILED, "The selected file is not a valid X.509 certificate (PEM or DER)")
                    }
                }
            }
        }
    }

    LaunchedEffect(Unit) {
        val r = vm.loadSystemCertificates()
        names = r.output.lineSequence().map { it.trim() }.filter { it.isNotEmpty() }.toList()
        namesLoaded = true
    }

    SettingsScaffold(title = stringResource(R.string.root_certificates), onBack = onBack) {
        item { RootLastResult(vm) }
        item {
            SectionCard(title = "Install a certificate") {
                SupportHeader(vm, RootModule.CERTIFICATES)
                ActionRow("Pick certificate file (.pem/.der/.crt)") {
                    picker.launch(arrayOf("*/*"))
                }
                val info = selected
                if (info != null) {
                    Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                        Text("Subject: ${info.subject}", style = MaterialTheme.typography.bodyMedium)
                        Text("Issuer: ${info.issuer}", style = MaterialTheme.typography.bodySmall)
                        Text(
                            "Valid: ${CertificateCore.formatDate(info.notBefore)} → ${CertificateCore.formatDate(info.notAfter)} (${CertificateCore.validityLabel(info)})",
                            style = MaterialTheme.typography.bodySmall,
                            color = if (info.isCurrentlyValid) MaterialTheme.colorScheme.onSurfaceVariant
                            else MaterialTheme.colorScheme.error
                        )
                        Text(
                            "SHA-256: ${info.sha256Fingerprint}",
                            style = MaterialTheme.typography.bodySmall
                        )
                        Text(
                            "SHA-1: ${info.sha1Fingerprint}",
                            style = MaterialTheme.typography.bodySmall
                        )
                        Text(
                            "Store name: ${info.systemHashName}.0",
                            style = MaterialTheme.typography.bodySmall
                        )
                    }
                    ActionRow("Install into system store…", "Shows the full trust warning first") {
                        gate(CertificateCore.trustWarning(info)) {
                            vm.op { vm.engine.installSystemCertificate(info.derBytes, confirmedTrust = true) }
                        }
                    }
                } else {
                    InfoTextRow("Certificates are never installed silently. You will see the fingerprint and trust implications before confirming.")
                }
            }
        }
        item {
            SectionCard(title = "System CA store (${names.size})") {
                if (!namesLoaded) {
                    Text("Loading…", Modifier.padding(16.dp))
                } else if (names.isEmpty()) {
                    Text("No certificates listed (store unreadable or empty).", Modifier.padding(16.dp))
                }
                names.take(60).forEach { name ->
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(name, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
                        TextButton(onClick = { vm.op { vm.engine.backupSystemCertificate(name) } }) {
                            Text("Back up")
                        }
                        TextButton(
                            onClick = {
                                gate("Remove $name from the system trust store? Apps using it will stop trusting it until reinstalled.") {
                                    vm.op { vm.engine.removeSystemCertificate(name) }
                                }
                            }
                        ) { Text("Remove") }
                    }
                }
                if (names.size > 60) {
                    Text("…and ${names.size - 60} more", Modifier.padding(16.dp))
                }
                ActionRow("Refresh list") {
                    scope.launch {
                        val r = vm.loadSystemCertificates()
                        names = r.output.lineSequence().map { it.trim() }.filter { it.isNotEmpty() }.toList()
                    }
                }
            }
        }
        item {
            InfoTextRow("TLS validation and certificate pinning in KIMIA Browser are never weakened by this screen.")
        }
    }
    confirmDialog()
}

// ---------------------------------------------------------------- downloads

@Composable
fun RootDownloadsScreen(vm: RootViewModel, onBack: () -> Unit) {
    val cfg by vm.config.collectAsState()
    val context = LocalContext.current
    val editText = rememberTextEditDialog()
    val (confirmDialog, gate) = rememberConfirmGate(cfg.confirmDestructive)
    var minAge by remember { mutableStateOf(60f) }
    val cachePartsDir = remember { File(context.cacheDir, "downloads").absolutePath }

    SettingsScaffold(title = stringResource(R.string.root_downloads), onBack = onBack) {
        item { RootLastResult(vm) }
        item {
            SectionCard {
                SupportHeader(vm, RootModule.DOWNLOADS)
            }
        }
        item {
            SectionCard(title = "Integrity & files") {
                ActionRow("Verify file SHA-256…", "Hashes the file and compares with your expected digest") {
                    editText("Absolute file path", "", true) { path ->
                        editText("Expected SHA-256 (64 hex)", "", true) { expected ->
                            vm.op { vm.engine.verifyDownload(path.trim(), expected.trim()) }
                        }
                    }
                }
                ActionRow("Fix file permissions (644)…") {
                    editText("Absolute file path", "", true) { path ->
                        vm.op { vm.engine.fixDownloadPermissions(path.trim()) }
                    }
                }
                ActionRow("Copy file to Download/KIMIA…", "Controlled destination inside the browser's download area") {
                    editText("Absolute source path", "", true) { src ->
                        editText("Destination file name", "", true) { name ->
                            vm.op { vm.engine.copyToProtectedDestination(src.trim(), name.trim()) }
                        }
                    }
                }
            }
        }
        item {
            SectionCard(title = "Temporary download cleanup") {
                SliderRow(
                    "Only .part files older than",
                    "${minAge.toInt()} min",
                    minAge, 0f..1440f, steps = 23
                ) { minAge = it }
                ActionRow("Clean stale partials", cachePartsDir) {
                    gate("Delete .part files older than ${minAge.toInt()} minutes in the download cache? Completed downloads are not touched.") {
                        vm.op { vm.engine.cleanupStaleParts(cachePartsDir, minAge.toInt()) }
                    }
                }
                InfoTextRow("The existing download manager, pause/resume and notifications are unchanged; this only adds maintenance operations.")
            }
        }
    }
    confirmDialog()
}

// -------------------------------------------------------------------- backup

@Composable
fun RootBackupScreen(browserVm: BrowserViewModel, vm: RootViewModel, onBack: () -> Unit) {
    val cfg by vm.config.collectAsState()
    val scope = rememberCoroutineScope()
    val (confirmDialog, gate) = rememberConfirmGate(cfg.confirmDestructive)
    var selectedSections by remember {
        mutableStateOf(
            setOf(
                RootBackupCore.Section.SETTINGS,
                RootBackupCore.Section.BOOKMARKS,
                RootBackupCore.Section.NETWORK,
                RootBackupCore.Section.DOWNLOADS
            )
        )
    }
    var backups by remember { mutableStateOf<List<RootBackupFile>>(emptyList()) }
    var restoreTarget by remember { mutableStateOf<RootBackupFile?>(null) }
    val fmt = remember { java.text.SimpleDateFormat("yyyy-MM-dd HH:mm", Locale.US) }

    LaunchedEffect(Unit) { backups = vm.loadBackups() }

    SettingsScaffold(title = stringResource(R.string.root_backup), onBack = onBack) {
        item { RootLastResult(vm) }
        item {
            SectionCard(title = "Create backup") {
                SupportHeader(vm, RootModule.BACKUP)
                SwitchRow(
                    "Encrypt with device key",
                    "Encrypted backups can only be restored on this device",
                    checked = cfg.encryptBackups,
                    onChange = { v -> vm.updateConfig { it.apply { encryptBackups = v } } }
                )
                RootBackupCore.Section.entries.forEach { section ->
                    SwitchRow(
                        section.title,
                        null,
                        checked = section in selectedSections,
                        onChange = { on ->
                            selectedSections = if (on) selectedSections + section else selectedSections - section
                        }
                    )
                }
                ActionRow("Create backup") {
                    val sections = selectedSections
                    val encrypt = cfg.encryptBackups
                    vm.op {
                        val r = vm.engine.backupEngine.createBackup(sections, encrypt)
                        backups = vm.loadBackups()
                        r
                    }
                }
                if (cfg.lastBackupAt > 0) {
                    Text(
                        "Last backup: ${fmt.format(java.util.Date(cfg.lastBackupAt))}",
                        Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
            }
        }
        item {
            SectionCard(title = "Existing backups") {
                if (backups.isEmpty()) {
                    Text("No backups yet.", Modifier.padding(16.dp))
                }
                backups.forEach { backup ->
                    Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                        Text(backup.name, fontWeight = FontWeight.Medium)
                        Text(
                            "${fmt.format(java.util.Date(backup.createdAt))} · ${DownloadCore.formatBytes(backup.sizeBytes)}" +
                                if (backup.encrypted) " · encrypted" else "",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                        val m = backup.manifest
                        if (m != null) {
                            Text(
                                RootBackupCore.describe(m),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                            Row {
                                TextButton(onClick = { restoreTarget = backup }) { Text("Restore…") }
                                TextButton(
                                    onClick = {
                                        gate("Delete backup ${backup.name}? This cannot be undone.") {
                                            vm.op {
                                                val r = vm.engine.backupEngine.deleteBackup(backup)
                                                backups = vm.loadBackups()
                                                r
                                            }
                                        }
                                    }
                                ) { Text("Delete") }
                            }
                        } else {
                            Text(
                                "Unavailable: ${backup.parseError ?: "unknown error"}",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.error
                            )
                        }
                    }
                }
                ActionRow("Refresh list") {
                    scope.launch { backups = vm.loadBackups() }
                }
            }
        }
        item {
            InfoTextRow("Restoration verifies every file's SHA-256 first and never overwrites anything without your confirmation. Database restores apply on the next app start.")
        }
    }
    confirmDialog()
    restoreTarget?.let { target ->
        RestoreBackupDialog(
            backup = target,
            onDismiss = { restoreTarget = null },
            onRestore = { sections ->
                restoreTarget = null
                vm.op {
                    vm.engine.backupEngine.restoreBackup(
                        backup = target,
                        sections = sections,
                        confirmed = true,
                        browserJsonRestorer = { json -> browserVm.importBackupJson(json) }
                    )
                }
            }
        )
    }
    @Suppress("UNUSED_EXPRESSION") scope
}

@Composable
private fun RestoreBackupDialog(
    backup: RootBackupFile,
    onDismiss: () -> Unit,
    onRestore: (Set<RootBackupCore.Section>) -> Unit
) {
    val manifest = backup.manifest
    var stage by remember { mutableStateOf(0) }
    var chosen by remember {
        mutableStateOf(
            manifest?.sections()?.mapNotNull { id ->
                RootBackupCore.Section.entries.firstOrNull { it.id == id }
            }?.toSet() ?: emptySet()
        )
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(if (stage == 0) "Restore backup" else "Confirm overwrite") },
        text = {
            Column(Modifier.heightIn(max = 420.dp).verticalScroll(rememberScrollState())) {
                if (manifest != null) {
                    Text(RootBackupCore.describe(manifest), style = MaterialTheme.typography.bodyMedium)
                    Spacer(Modifier.height(8.dp))
                }
                if (stage == 0) {
                    RootBackupCore.Section.entries.forEach { section ->
                        val available = manifest?.sections()?.contains(section.id) == true
                        SwitchRow(
                            section.title,
                            if (available) null else "Not in this backup",
                            checked = available && section in chosen,
                            onChange = { on ->
                                if (available) {
                                    chosen = if (on) chosen + section else chosen - section
                                }
                            }
                        )
                    }
                } else {
                    Text(
                        "The selected sections will overwrite current data. Settings, bookmarks and history are merged/applied through the browser's normal import; the database file is replaced and applies on next start.\n\nIntegrity was verified against the manifest.",
                        style = MaterialTheme.typography.bodyMedium
                    )
                }
            }
        },
        confirmButton = {
            if (stage == 0) {
                TextButton(
                    onClick = { stage = 1 },
                    enabled = chosen.isNotEmpty()
                ) { Text("Continue") }
            } else {
                TextButton(onClick = { onRestore(chosen) }) { Text("Restore now") }
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) }
        }
    )
}

// ------------------------------------------------------------------- process

@Composable
fun RootProcessScreen(vm: RootViewModel, onBack: () -> Unit) {
    val cfg by vm.config.collectAsState()
    val scope = rememberCoroutineScope()
    val editText = rememberTextEditDialog()
    val (confirmDialog, gate) = rememberConfirmGate(cfg.confirmDestructive)
    var own by remember { mutableStateOf<ProcessSnapshot?>(null) }
    var tree by remember { mutableStateOf<List<ProcessSnapshot>>(emptyList()) }
    var profile by remember { mutableStateOf(ProcessProfile.byId(cfg.processProfile)) }
    var affinity by remember { mutableStateOf(cfg.cpuAffinity) }

    LaunchedEffect(cfg.processProfile, cfg.cpuAffinity) {
        profile = ProcessProfile.byId(cfg.processProfile)
        affinity = cfg.cpuAffinity
    }
    LaunchedEffect(Unit) {
        own = vm.loadOwnProcess()
        tree = vm.loadProcessTree()
    }

    SettingsScaffold(title = stringResource(R.string.root_process), onBack = onBack) {
        item { RootLastResult(vm) }
        item {
            SectionCard(title = "Browser processes") {
                SupportHeader(vm, RootModule.PROCESS)
                val o = own
                if (o == null) {
                    Text("Reading…", Modifier.padding(16.dp))
                } else {
                    Text("Name: ${o.name} (pid ${o.pid})", Modifier.padding(horizontal = 16.dp, vertical = 4.dp))
                    Text(
                        "RSS ≈ ${o.rssKb / 1024} MB · VM ${o.vmSizeKb / 1024} MB · Threads ${o.threads}",
                        Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
                tree.filter { it.pid != own?.pid }.forEach { p ->
                    Text(
                        "Child: ${p.name} (pid ${p.pid}) · RSS ≈ ${p.rssKb / 1024} MB · Threads ${p.threads}",
                        Modifier.padding(horizontal = 16.dp, vertical = 2.dp),
                        style = MaterialTheme.typography.bodySmall
                    )
                }
                ActionRow("Refresh process info") {
                    scope.launch {
                        own = vm.loadOwnProcess()
                        tree = vm.loadProcessTree()
                    }
                }
                InfoTextRow("Only KIMIA's own process tree is shown and managed. Unrelated system processes are never touched.")
            }
        }
        item {
            SectionCard(title = "Performance profile") {
                ChoiceRow(
                    "Profile",
                    profile.title,
                    ProcessProfile.entries.filter { it != ProcessProfile.CUSTOM }.map { it.title },
                    onPick = { idx ->
                        profile = ProcessProfile.entries.filter { it != ProcessProfile.CUSTOM }[idx]
                    }
                )
                ActionRow("CPU affinity", affinity.ifBlank { "Default (${profile.affinityHint.ifBlank { "no pin" }})" }) {
                    editText("CPU affinity, e.g. 0-3 or 0,2 (blank = profile default)", affinity, true) { v ->
                        affinity = v
                    }
                }
                ActionRow("Apply profile to browser process") {
                    val p = profile
                    val a = affinity
                    vm.op { vm.engine.applyPerformanceProfile(p, a) }
                }
                ActionRow("Restart browser process", "Force-stops and relaunches KIMIA; leads to a full restart", destructive = true) {
                    gate("Restart KIMIA Browser now? Open pages will reload from the current session.") {
                        vm.op { vm.engine.restartBrowser() }
                    }
                }
            }
        }
    }
    confirmDialog()
}

// -------------------------------------------------------------------- system

@Composable
fun RootSystemScreen(vm: RootViewModel, onBack: () -> Unit) {
    val cfg by vm.config.collectAsState()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val editText = rememberTextEditDialog()
    val (confirmDialog, gate) = rememberConfirmGate(cfg.confirmDestructive)
    var selinux by remember { mutableStateOf<String?>(null) }
    var kernel by remember { mutableStateOf<String?>(null) }
    var propFilter by remember { mutableStateOf("") }
    var props by remember { mutableStateOf<List<Pair<String, String>>>(emptyList()) }
    var services by remember { mutableStateOf<List<String>>(emptyList()) }
    var scriptOutput by remember { mutableStateOf<String?>(null) }

    val scriptPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) {
            scope.launch {
                val bytes = runCatching {
                    context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                }.getOrNull()
                if (bytes == null) {
                    vm.runOp { RootOpResult(RootOpStatus.FAILED, "Could not read the picked script") }
                    return@launch
                }
                val name = uri.lastPathSegment?.substringAfterLast('/') ?: "script.sh"
                val tmp = File(context.cacheDir, "picked_script.sh").apply { writeBytes(bytes) }
                vm.runOp { vm.engine.authorizeScript(tmp.absolutePath, name) }
            }
        }
    }

    LaunchedEffect(Unit) {
        selinux = vm.loadSelinux()
        kernel = vm.loadKernel()
    }

    SettingsScaffold(title = stringResource(R.string.root_system), onBack = onBack) {
        item { RootLastResult(vm) }
        item {
            SectionCard(title = "System status") {
                SupportHeader(vm, RootModule.SYSTEM)
                Text(
                    "SELinux: ${selinux ?: "…"}",
                    Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
                    style = MaterialTheme.typography.bodyMedium
                )
                Text(
                    "Kernel: ${kernel ?: "…"}",
                    Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
                ActionRow("Refresh status") {
                    scope.launch {
                        selinux = vm.loadSelinux()
                        kernel = vm.loadKernel()
                    }
                }
            }
        }
        item {
            SectionCard(title = "System properties") {
                OutlinedTextField(
                    value = propFilter,
                    onValueChange = { propFilter = it },
                    label = { Text("Filter (e.g. dns, ro.build)") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)
                )
                ActionRow("Load properties (${props.size})") {
                    scope.launch { props = vm.loadProperties(propFilter) }
                }
                if (props.isNotEmpty()) {
                    Column(
                        Modifier.padding(horizontal = 16.dp, vertical = 8.dp)
                            .heightIn(max = 360.dp).verticalScroll(rememberScrollState())
                    ) {
                        props.take(80).forEach { (name, value) ->
                            Text(
                                "$name = $value",
                                style = MaterialTheme.typography.bodySmall
                            )
                        }
                        if (props.size > 80) Text("…and ${props.size - 80} more")
                    }
                }
                ActionRow("Modify allowed property…", "Only: net.dns1, net.dns2, debug.layout, debug.network, persist.sys.timezone") {
                    editText("Property name", "", true) { name ->
                        editText("New value", "", true) { value ->
                            gate("Set ${name.trim()} = $value? The previous value is kept for rollback.") {
                                vm.op { vm.engine.setSystemProperty(name.trim(), value) }
                            }
                        }
                    }
                }
            }
        }
        item {
            SectionCard(title = "System services") {
                ActionRow("List services (${services.size})") {
                    scope.launch { services = vm.loadServices() }
                }
                if (services.isNotEmpty()) {
                    Column(
                        Modifier.padding(horizontal = 16.dp, vertical = 8.dp)
                            .heightIn(max = 300.dp).verticalScroll(rememberScrollState())
                    ) {
                        services.take(80).forEach { name ->
                            Text(name, style = MaterialTheme.typography.bodySmall)
                        }
                        if (services.size > 80) Text("…and ${services.size - 80} more")
                    }
                }
            }
        }
        item {
            SectionCard(title = "Scripts & boot tasks") {
                val path = cfg.authorizedScriptPath
                val hash = cfg.authorizedScriptSha256
                Text(
                    if (path.isBlank()) "No script authorized."
                    else "Authorized: $path\nSHA-256: $hash",
                    Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
                    style = MaterialTheme.typography.bodySmall
                )
                ActionRow("Pick & authorize script…", "Copied to /data/local/tmp/kimia/scripts and hash-pinned") {
                    scriptPicker.launch(arrayOf("*/*"))
                }
                ActionRow("Execute authorized script", "Runs only if the hash still matches", destructive = true) {
                    gate("Execute the hash-pinned script now? It runs with root.") {
                        vm.op {
                            val r = vm.engine.executeAuthorizedScript()
                            if (r.output.isNotBlank()) scriptOutput = r.output
                            r
                        }
                    }
                }
                ActionRow("Install boot task (/data/adb/service.d)", "Re-applies the staged hosts file at boot (Magisk)") {
                    gate("Install the KIMIA boot task? It runs at every boot to re-apply your hosts file.") {
                        vm.op { vm.engine.installBootTask() }
                    }
                }
                ActionRow("Remove boot task", destructive = true) {
                    gate("Remove the KIMIA boot task?") { vm.op { vm.engine.removeBootTask() } }
                }
                InfoTextRow("Scripts are never executed from downloads or web content. Only a script you explicitly picked, reviewed and hash-pinned can run, and only after a confirmation tap.")
            }
        }
    }
    confirmDialog()
    scriptOutput?.let { MessageDialog("Script output", it) { scriptOutput = null } }
}

// --------------------------------------------------------------- automation

@Composable
fun RootAutomationScreen(vm: RootViewModel, onBack: () -> Unit) {
    val rules by vm.automationRules.collectAsState()
    val fmt = remember { java.text.SimpleDateFormat("yyyy-MM-dd HH:mm", Locale.US) }
    SettingsScaffold(title = stringResource(R.string.root_automation), onBack = onBack) {
        item { RootLastResult(vm) }
        item {
            SectionCard {
                SupportHeader(vm, RootModule.AUTOMATION)
                InfoTextRow("Every rule is individually configurable and runs through the same gated operations as manual taps. Timed rules use inexact alarms (no background service); boot rules run from the boot receiver.")
            }
        }
        items(rules.size, key = { rules[it].id }) { index ->
            val rule = rules[index]
            Card(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp),
                shape = RoundedCornerShape(16.dp)
            ) {
                Column(Modifier.padding(vertical = 4.dp)) {
                    SwitchRow(
                        rule.kind.title,
                        when (rule.kind) {
                            AutomationCore.Kind.HOSTS_UPDATE -> "Re-apply system hosts blocking"
                            AutomationCore.Kind.PRIVACY_CLEANUP -> "Clean app/download caches"
                            AutomationCore.Kind.BACKUP -> "Create a root backup with selected defaults"
                            AutomationCore.Kind.NETWORK_SYNC -> "Re-apply hosts/DNS/proxy settings"
                            AutomationCore.Kind.SYSTEM_DIAGNOSTICS -> "Collect a diagnostics snapshot"
                            else -> ""
                        },
                        checked = rule.enabled,
                        onChange = { v -> vm.updateRule(rule.copy(enabled = v)) }
                    )
                    ChoiceRow(
                        "Schedule",
                        rule.schedule.title,
                        AutomationCore.Schedule.entries.map { it.title },
                        onPick = { idx ->
                            vm.updateRule(rule.copy(schedule = AutomationCore.Schedule.entries[idx]))
                        }
                    )
                    SwitchRow(
                        "Requires root",
                        "Skip when root is not granted",
                        checked = rule.requiresRoot,
                        onChange = { v -> vm.updateRule(rule.copy(requiresRoot = v)) }
                    )
                    SwitchRow(
                        "Wi-Fi only",
                        "Skip on mobile data",
                        checked = rule.wifiOnly,
                        onChange = { v -> vm.updateRule(rule.copy(wifiOnly = v)) }
                    )
                    if (rule.lastRunAt > 0) {
                        Text(
                            "Last run: ${fmt.format(java.util.Date(rule.lastRunAt))} — ${rule.lastResult}",
                            Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                    ActionRow("Run now") {
                        vm.op { vm.engine.runAutomationRuleNow(rule) }
                    }
                }
            }
        }
        item { Spacer(Modifier.height(16.dp)) }
    }
}
