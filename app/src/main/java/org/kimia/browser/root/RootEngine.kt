package org.kimia.browser.root

import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.provider.Settings
import org.kimia.browser.KimiaApplication
import org.kimia.browser.core.download.DownloadCore
import org.kimia.browser.core.root.AutomationCore
import org.kimia.browser.core.root.CertificateCore
import org.kimia.browser.core.root.HostsEngine
import org.kimia.browser.core.root.NetworkRules
import org.kimia.browser.core.root.ProcessProfile
import org.kimia.browser.core.root.RootCapabilities
import org.kimia.browser.core.root.RootCommands
import org.kimia.browser.core.root.RootBackupCore
import org.kimia.browser.core.root.RootConfig
import org.kimia.browser.core.root.RootModule
import org.kimia.browser.core.root.RootOpIds
import org.kimia.browser.core.root.RootOpStatus
import org.kimia.browser.core.root.RootRollbackRecord
import org.kimia.browser.core.root.RootUndoStep
import org.kimia.browser.core.root.RootValidator
import java.io.File
import java.io.RandomAccessFile
import java.security.MessageDigest

/** Result of a user-visible root operation. */
data class RootOpResult(
    val status: RootOpStatus,
    val message: String,
    val output: String = "",
    val rollbackId: String? = null
) {
    val success: Boolean get() = status == RootOpStatus.SUCCESS || status == RootOpStatus.ROLLED_BACK
}

internal data class ShellOutcome(
    val status: RootOpStatus,
    val output: String,
    val stderr: String
)

/** Snapshot of one browser-related process (own process or a child). */
data class ProcessSnapshot(
    val pid: Int,
    val name: String,
    val rssKb: Long = 0,
    val vmSizeKb: Long = 0,
    val threads: Int = 0,
    val parentPid: Int = 0
)

/** Coarse network connection counts from /proc/net/tcp{,6}. */
data class ConnectionSummary(
    val totalSockets: Int,
    val established: Int,
    val listening: Int
)

enum class PrivacyTarget(val title: String) {
    APP_CACHE("App cache"),
    WEBVIEW_CACHE("WebView cache files"),
    DOWNLOAD_TEMP("Temporary download files")
}

/**
 * The root engine: the only caller of the command registry.
 *
 * Every mutating method goes through three gates, in order:
 *  1. [guard] — extension enabled, module authorized by the user, root
 *     granted (for root-requiring operations);
 *  2. arguments validated again by [RootValidator] inside the registry;
 *  3. execution through [RootShell] with timeout + bounded output.
 * Results are written to the operation log, and reversible changes push a
 * rollback record so the user can undo them from the dashboard.
 *
 * Nothing here is exposed to WebView content, other apps or background
 * callers other than the app's own boot/alarm receivers (which run the same
 * gated operations).
 */
class RootEngine(val app: KimiaApplication) {

    val shell = RootShell()
    val configStore = RootConfigStore(app)
    val logger = RootOperationLogger(app)
    val capabilities = RootCapabilityManager(app, shell)

    val backupEngine: RootBackupEngine by lazy { RootBackupEngine(app, this) }

    private val context get() = app

    // ------------------------------------------------------------ primitives

    suspend fun config(): RootConfig = configStore.config()

    internal suspend fun execRegistered(
        opId: String,
        args: List<String>,
        module: RootModule? = null,
        useRoot: Boolean = true,
        timeoutMs: Long = 20_000
    ): ShellOutcome {
        @Suppress("UNUSED_EXPRESSION") module
        val command = RootCommands.command(opId, args)
            ?: return ShellOutcome(RootOpStatus.FAILED, "", "Arguments rejected by validator for $opId")
        val result = if (useRoot) {
            shell.execRoot(command, timeoutMs)
                ?: return ShellOutcome(RootOpStatus.DENIED, "", "su binary not found")
        } else {
            shell.execUser(command, timeoutMs)
        }
        val status = when {
            result.success -> RootOpStatus.SUCCESS
            result.timedOut -> RootOpStatus.FAILED
            else -> RootOpStatus.FAILED
        }
        val err = buildString {
            append(result.stderr.trim())
            if (result.timedOut) append(" (timed out)")
        }
        return ShellOutcome(status, result.stdout, err)
    }

    /** Returns a failure result when the operation must not proceed. */
    private suspend fun guard(
        module: RootModule,
        mutating: Boolean,
        requireRoot: Boolean = true
    ): RootOpResult? {
        val cfg = config()
        if (!cfg.enabled) {
            return RootOpResult(
                RootOpStatus.FAILED,
                "Root extension is disabled. Enable it in Permission Manager."
            )
        }
        if (mutating && !cfg.isAuthorized(module)) {
            return RootOpResult(
                RootOpStatus.DENIED,
                "${module.title} is not authorized. Turn it on in Permission Manager first."
            )
        }
        if (requireRoot) {
            val caps = capabilities.cached ?: capabilities.probe(requestRoot = false)
            if (!caps.rootGranted) {
                return RootOpResult(
                    RootOpStatus.DENIED,
                    "Root is not granted. Use “Request root” in the Permission Manager, or continue without root."
                )
            }
        }
        return null
    }

    private suspend fun logged(
        module: RootModule,
        title: String,
        block: suspend () -> RootOpResult
    ): RootOpResult {
        val start = System.currentTimeMillis()
        val result = runCatching { block() }
            .getOrElse { RootOpResult(RootOpStatus.FAILED, "Unexpected error: ${it.message}") }
        runCatching {
            if (config().operationLogging) {
                logger.append(
                    module = module.id,
                    operation = title,
                    status = result.status,
                    detail = result.message,
                    durationMs = System.currentTimeMillis() - start,
                    hasRollback = result.rollbackId != null
                )
            }
        }
        return result
    }

    private suspend fun pushRollback(
        module: RootModule,
        operation: String,
        steps: List<RootUndoStep>,
        description: String
    ): String? {
        if (steps.isEmpty()) return null
        val record = RootRollbackRecord(
            id = newRootLogEntryId() + "-" + (System.currentTimeMillis() % 100000),
            createdAt = System.currentTimeMillis(),
            module = module.id,
            operation = operation,
            undoOperations = steps,
            description = description
        )
        configStore.pushRollback(record)
        return record.id
    }

    suspend fun rollbackLast(): RootOpResult = logged(RootModule.DASHBOARD, "Rollback last change") {
        val record = configStore.popRollback()
            ?: return@logged RootOpResult(RootOpStatus.FAILED, "Nothing to roll back")
        executeRollback(record)
    }

    suspend fun rollbackById(id: String): RootOpResult = logged(RootModule.DASHBOARD, "Rollback change") {
        val record = configStore.popRollback(id)
            ?: return@logged RootOpResult(RootOpStatus.FAILED, "Rollback record not found (already used?)")
        executeRollback(record)
    }

    private suspend fun executeRollback(record: RootRollbackRecord): RootOpResult {
        val failures = mutableListOf<String>()
        record.undoOperations.forEach { step ->
            val outcome = execRegistered(step.operationId, step.args, useRoot = true)
            if (outcome.status != RootOpStatus.SUCCESS) {
                failures.add("${step.operationId}: ${outcome.stderr.ifBlank { "failed" }}")
            }
        }
        return if (failures.isEmpty()) {
            RootOpResult(
                RootOpStatus.ROLLED_BACK,
                "Rolled back “${record.operation}”${if (record.description.isNotBlank()) " (${record.description})" else ""}"
            )
        } else {
            RootOpResult(
                RootOpStatus.FAILED,
                "Rollback of “${record.operation}” partially failed: " + failures.joinToString("; ")
            )
        }
    }

    // ------------------------------------------------------ permission / probe

    suspend fun probe(requestRoot: Boolean = false): RootCapabilities =
        capabilities.probe(requestRoot)

    suspend fun requestRootAccess(): RootOpResult = logged(RootModule.PERMISSIONS, "Request root") {
        val caps = capabilities.probe(requestRoot = true)
        when {
            caps.rootGranted ->
                RootOpResult(RootOpStatus.SUCCESS, "Root granted (${caps.implementation.label}, ${caps.suPath ?: "su"})")
            caps.rootAvailable ->
                RootOpResult(RootOpStatus.DENIED, "Root was denied or revoked by your su manager. Grant KIMIA there, or continue without root.")
            else ->
                RootOpResult(RootOpStatus.FAILED, "No root (su) implementation found on this device. KIMIA Browser works normally without root.")
        }
    }

    suspend fun setExtensionEnabled(on: Boolean): RootOpResult = logged(RootModule.PERMISSIONS, if (on) "Enable root extension" else "Disable root extension") {
        configStore.updateConfig { it.apply { enabled = on } }
        if (on) {
            RootAutomationScheduler(context).scheduleAll()
        } else {
            RootAutomationScheduler(context).cancelAll()
        }
        RootOpResult(
            RootOpStatus.SUCCESS,
            if (on) "Root extension enabled. Authorize individual modules below; nothing runs without root being granted."
            else "Root extension disabled. No root probing or execution will happen. Applied system changes stay in place until rolled back or restored."
        )
    }

    suspend fun setModuleAuthorized(module: RootModule, on: Boolean): RootOpResult =
        logged(RootModule.PERMISSIONS, "${if (on) "Authorize" else "Revoke"} ${module.title}") {
            configStore.updateConfig { it.apply { authorize(module, on) } }
            RootOpResult(
                RootOpStatus.SUCCESS,
                if (on) "${module.title} authorized." else "${module.title} authorization revoked."
            )
        }

    suspend fun diagnosticsText(): String {
        val caps = capabilities.cached ?: capabilities.probe(requestRoot = false)
        return buildString {
            appendLine("KIMIA Browser — Root Diagnostics")
            appendLine("Implementation: ${caps.implementation.label}")
            appendLine("su path: ${caps.suPath ?: "not found"}")
            appendLine("Root granted: ${if (caps.rootGranted) "yes" else "no"}")
            if (caps.magiskVersion.isNotBlank()) appendLine("Magisk: ${caps.magiskVersion}")
            appendLine("Android: ${caps.androidVersion}")
            appendLine("Kernel: ${caps.kernelVersion}")
            appendLine("SELinux: ${caps.selinuxMode.ifBlank { "unknown" }}")
            appendLine("")
            appendLine("Module support:")
            caps.reports.forEach { r ->
                appendLine("- ${r.module.title}: ${r.support}" + if (r.reason.isNotBlank()) " — ${r.reason}" else "")
            }
            appendLine("")
            appendLine("Probed at: ${caps.probedAt}")
        }
    }

    // ------------------------------------------------------------- network

    private fun readHostsTextDirect(): String? = runCatching {
        File("/etc/hosts").readText()
    }.getOrNull()

    suspend fun readCurrentHosts(): RootOpResult = logged(RootModule.NETWORK, "Read /etc/hosts") {
        guard(RootModule.NETWORK, mutating = false, requireRoot = false)?.let { return@logged it }
        val direct = readHostsTextDirect()
        if (direct != null) return@logged RootOpResult(RootOpStatus.SUCCESS, "Current /etc/hosts", output = direct)
        val outcome = execRegistered(RootOpIds.HOSTS_READ, emptyList(), useRoot = true)
        if (outcome.status == RootOpStatus.SUCCESS) {
            RootOpResult(RootOpStatus.SUCCESS, "Current /etc/hosts", output = outcome.output)
        } else {
            RootOpResult(RootOpStatus.FAILED, "Could not read /etc/hosts: ${outcome.stderr}")
        }
    }

    suspend fun applyHosts(): RootOpResult = logged(RootModule.NETWORK, "Apply system hosts blocking") {
        guard(RootModule.NETWORK, mutating = true)?.let { return@logged it }
        val cfg = config()
        val (blocked, invalidBlocked) = HostsEngine.parseDomainList(cfg.blockedDomains)
        val (allowed, invalidAllowed) = HostsEngine.parseDomainList(cfg.allowedDomains)
        val existing = readHostsTextDirect()
        val content = HostsEngine.buildHostsFile(
            blocked = blocked,
            allowed = allowed,
            customLines = cfg.customHostsEntries.lineSequence().toList(),
            includePreset = true,
            existingContent = existing
        )
        val tmp = File(context.cacheDir, "kimia_hosts_new").apply { writeText(content) }
        val stamp = System.currentTimeMillis()
        val backupFile = File(context.filesDir, "hosts_backup_$stamp").apply { parentFile?.mkdirs() }

        execRegistered(RootOpIds.HOSTS_BACKUP, listOf(backupFile.absolutePath), RootModule.NETWORK)
            .takeIf { it.status == RootOpStatus.SUCCESS }
            ?: return@logged RootOpResult(
                RootOpStatus.FAILED,
                "Could not back up the current /etc/hosts. Nothing was changed."
            )

        val install = execRegistered(
            RootOpIds.HOSTS_INSTALL,
            listOf(tmp.absolutePath, backupFile.absolutePath),
            RootModule.NETWORK,
            timeoutMs = 30_000
        )
        if (install.status != RootOpStatus.SUCCESS) {
            return@logged RootOpResult(
                RootOpStatus.FAILED,
                "Installing /etc/hosts failed (${install.stderr}). Your previous hosts file is backed up at ${backupFile.name}."
            )
        }

        configStore.updateNetwork { state ->
            state.apply {
                hostsBackupPath = backupFile.absolutePath
                hostsInstalledHash = HostsEngine.contentHash(content)
                hostsInstalledAt = System.currentTimeMillis()
            }
        }
        configStore.updateConfig { it.apply { lastHostsUpdateAt = System.currentTimeMillis() } }

        // Stage a copy for the optional Magisk boot task (best effort).
        stageHostsForBoot(content)

        val undo = RootCommands.undoStep(
            RootOpIds.HOSTS_INSTALL, listOf(tmp.absolutePath, backupFile.absolutePath)
        )
        val rollbackId = undo?.let {
            pushRollback(RootModule.NETWORK, "Apply hosts blocking", listOf(it), "restores previous /etc/hosts")
        }
        val invalidCount = invalidBlocked.size + invalidAllowed.size
        RootOpResult(
            RootOpStatus.SUCCESS,
            "System-wide hosts blocking applied: ${blocked.size} blocked domains" +
                if (invalidCount > 0) " ($invalidCount invalid entries ignored)" else "",
            rollbackId = rollbackId
        )
    }

    suspend fun restoreHosts(): RootOpResult = logged(RootModule.NETWORK, "Restore /etc/hosts") {
        guard(RootModule.NETWORK, mutating = true)?.let { return@logged it }
        val state = configStore.networkState()
        val backupPath = state.hostsBackupPath
        if (backupPath.isBlank() || !RootValidator.isValidAbsolutePath(backupPath)) {
            return@logged RootOpResult(RootOpStatus.FAILED, "No hosts backup recorded. Nothing to restore.")
        }
        val outcome = execRegistered(RootOpIds.HOSTS_RESTORE, listOf(backupPath), RootModule.NETWORK)
        if (outcome.status != RootOpStatus.SUCCESS) {
            return@logged RootOpResult(RootOpStatus.FAILED, "Restoring /etc/hosts failed: ${outcome.stderr}")
        }
        configStore.updateNetwork { it.apply { hostsBackupPath = ""; hostsInstalledHash = ""; hostsInstalledAt = 0 } }
        RootOpResult(RootOpStatus.SUCCESS, "Previous /etc/hosts restored")
    }

    suspend fun importBlockedDomains(text: String): RootOpResult {
        val domains = HostsEngine.importDomainsFromText(text)
        if (domains.isEmpty()) {
            return RootOpResult(RootOpStatus.FAILED, "No valid domains found in the imported text")
        }
        val cfg = config()
        val (existing, _) = HostsEngine.parseDomainList(cfg.blockedDomains)
        val merged = (existing + domains).distinct()
        configStore.updateConfig { it.apply { blockedDomains = merged.joinToString("\n") } }
        return RootOpResult(RootOpStatus.SUCCESS, "Imported ${domains.size} domains (list now has ${merged.size})")
    }

    suspend fun exportBlockedDomains(): String = HostsEngine.exportDomains(
        HostsEngine.parseDomainList(config().blockedDomains).first
    )

    private suspend fun stageHostsForBoot(content: String) {
        runCatching {
            val dir = File("/data/local/tmp/kimia")
            val tmp = File(context.cacheDir, "kimia_hosts_stage")
            tmp.writeText(content)
            execRegistered(RootOpIds.FS_MKDIR, listOf(dir.absolutePath), RootModule.NETWORK)
            val dest = File(dir, "hosts")
            execRegistered(RootOpIds.FS_COPY, listOf(tmp.absolutePath, dest.absolutePath), RootModule.NETWORK)
        }
    }

    // firewall

    suspend fun blockIp(ip: String, protocol: String, port: String): RootOpResult =
        logged(RootModule.NETWORK, "Block IP $ip") {
            guard(RootModule.NETWORK, mutating = true)?.let { return@logged it }
            val caps = capabilities.cached ?: capabilities.probe(requestRoot = false)
            val rule = NetworkRules.validateRule(
                binary = when {
                    RootValidator.isValidIpv6(ip) -> "ip6tables"
                    else -> "iptables"
                },
                ip = ip, protocol = protocol, port = port
            ) ?: return@logged RootOpResult(RootOpStatus.FAILED, "Invalid firewall rule arguments rejected")
            // Binary availability comes from the live probe; when it says the
            // firewall is unsupported we surface that instead of a cryptic
            // shell error. (When granted, a failing command still reports
            // the kernel's own answer.)
            val fwSupport = caps.report(RootModule.NETWORK)?.support
            if (fwSupport == org.kimia.browser.core.root.ModuleSupport.UNSUPPORTED) {
                return@logged RootOpResult(
                    RootOpStatus.UNSUPPORTED,
                    "No firewall binary (iptables/ip6tables/nft) was found on this device"
                )
            }
            val outcome = execRegistered(RootOpIds.FIREWALL_BLOCK, rule.args(), RootModule.NETWORK)
            if (outcome.status != RootOpStatus.SUCCESS) {
                return@logged RootOpResult(RootOpStatus.FAILED, "Firewall rule failed (${outcome.stderr}). The kernel may not permit it.")
            }
            val serialized = serializeRule(rule)
            configStore.updateNetwork { it.apply { if (serialized !in firewallRules) firewallRules.add(serialized) } }
            val undo = RootCommands.undoStep(RootOpIds.FIREWALL_BLOCK, rule.args())
            val rollbackId = undo?.let {
                pushRollback(RootModule.NETWORK, "Block ${rule.describe()}", listOf(it), "removes the firewall rule")
            }
            RootOpResult(RootOpStatus.SUCCESS, "Blocked ${rule.describe()}", rollbackId = rollbackId)
        }

    suspend fun unblockIp(serialized: String): RootOpResult =
        logged(RootModule.NETWORK, "Unblock IP") {
            guard(RootModule.NETWORK, mutating = true)?.let { return@logged it }
            val rule = parseRule(serialized)
                ?: return@logged RootOpResult(RootOpStatus.FAILED, "Unknown rule format")
            val outcome = execRegistered(RootOpIds.FIREWALL_UNBLOCK, rule.args(), RootModule.NETWORK)
            if (outcome.status != RootOpStatus.SUCCESS) {
                return@logged RootOpResult(RootOpStatus.FAILED, "Removing firewall rule failed: ${outcome.stderr}")
            }
            configStore.updateNetwork { it.apply { firewallRules.remove(serialized) } }
            RootOpResult(RootOpStatus.SUCCESS, "Unblocked ${rule.describe()}")
        }

    suspend fun blockDomain(domain: String, protocol: String = "tcp", port: String = ""): RootOpResult =
        logged(RootModule.NETWORK, "Block domain $domain") {
            guard(RootModule.NETWORK, mutating = true)?.let { return@logged it }
            val normalized = RootValidator.normalizeDomain(domain)
                ?: return@logged RootOpResult(RootOpStatus.FAILED, "Invalid domain rejected")
            val ips = runCatching {
                wheneverResolveAll(normalized)
            }.getOrDefault(emptyList())
            if (ips.isEmpty()) {
                return@logged RootOpResult(
                    RootOpStatus.FAILED,
                    "Could not resolve $normalized. Add its IP manually, or use hosts blocking for the domain."
                )
            }
            val caps = capabilities.cached ?: capabilities.probe(requestRoot = false)
            val (rules, skipped) = NetworkRules.firewallRulesForDomain(
                ips, protocol, port,
                iptablesAvailable = caps.implementation != org.kimia.browser.core.root.SuImplementation.NONE,
                ip6tablesAvailable = caps.implementation != org.kimia.browser.core.root.SuImplementation.NONE
            )
            if (rules.isEmpty()) {
                return@logged RootOpResult(RootOpStatus.UNSUPPORTED, "No usable firewall binary for the resolved addresses")
            }
            val applied = mutableListOf<NetworkRules.FirewallRule>()
            val failures = mutableListOf<String>()
            rules.forEach { rule ->
                val outcome = execRegistered(RootOpIds.FIREWALL_BLOCK, rule.args(), RootModule.NETWORK)
                if (outcome.status == RootOpStatus.SUCCESS) applied.add(rule) else failures.add(rule.ip)
            }
            if (applied.isEmpty()) {
                return@logged RootOpResult(RootOpStatus.FAILED, "All firewall rules failed for $normalized")
            }
            val serialized = applied.map { serializeRule(it) }
            configStore.updateNetwork { st ->
                st.apply { applied.forEach { r -> val s = serializeRule(r); if (s !in firewallRules) firewallRules.add(s) } }
            }
            val undoSteps = applied.mapNotNull { RootCommands.undoStep(RootOpIds.FIREWALL_BLOCK, it.args()) }
            val rollbackId = pushRollback(
                RootModule.NETWORK, "Block domain $normalized", undoSteps, "removes ${applied.size} firewall rules"
            )
            RootOpResult(
                RootOpStatus.SUCCESS,
                "Blocked $normalized via ${applied.size} firewall rule(s)" +
                    if (skipped.isNotEmpty()) " (${skipped.size} addresses skipped: no matching firewall)" else "" +
                    if (failures.isNotEmpty()) " (${failures.size} failed)" else "",
                rollbackId = rollbackId
            )
        }

    private fun wheneverResolveAll(host: String): List<String> =
        java.net.InetAddress.getAllByName(host).map { it.hostAddress }.filterNotNull().distinct()

    fun serializeRule(rule: NetworkRules.FirewallRule): String =
        listOf(rule.binary, rule.ip, rule.protocol, rule.port).joinToString("|")

    fun parseRule(serialized: String): NetworkRules.FirewallRule? {
        val parts = serialized.split("|")
        if (parts.size != 4) return null
        return NetworkRules.validateRule(parts[0], parts[1], parts[2], parts[3])
    }

    // DNS + proxy

    suspend fun applyDns(): RootOpResult = logged(RootModule.NETWORK, "Apply DNS redirection") {
        guard(RootModule.NETWORK, mutating = true)?.let { return@logged it }
        val cfg = config()
        val plan = NetworkRules.dnsPlan(cfg.primaryDns, cfg.secondaryDns)
            ?: return@logged RootOpResult(RootOpStatus.FAILED, "Invalid DNS server address rejected")
        if (plan.isEmpty) return@logged RootOpResult(RootOpStatus.FAILED, "No DNS servers configured")
        val previous = mutableMapOf<String, String>()
        val undoSteps = mutableListOf<RootUndoStep>()
        for ((prop, value) in plan.assignments) {
            val old = readPropertyNow(prop).orEmpty()
            previous[prop] = old
            val outcome = execRegistered(RootOpIds.DNS_SET, listOf(prop, value), RootModule.NETWORK)
            if (outcome.status != RootOpStatus.SUCCESS) {
                return@logged RootOpResult(RootOpStatus.FAILED, "Setting $prop failed: ${outcome.stderr}")
            }
            undoSteps.add(
                if (old.isBlank()) RootUndoStep(RootOpIds.DNS_CLEAR, listOf(prop))
                else RootUndoStep(RootOpIds.DNS_SET, listOf(prop, old))
            )
        }
        configStore.updateNetwork { it.apply { dnsPrevious.putAll(previous) } }
        val rollbackId = pushRollback(RootModule.NETWORK, "DNS redirection", undoSteps, "restores previous DNS")
        RootOpResult(RootOpStatus.SUCCESS, "DNS set to ${plan.assignments.joinToString { it.second }}", rollbackId = rollbackId)
    }

    suspend fun clearDns(): RootOpResult = logged(RootModule.NETWORK, "Clear DNS redirection") {
        guard(RootModule.NETWORK, mutating = true)?.let { return@logged it }
        val state = configStore.networkState()
        val props = (state.dnsPrevious.keys + listOf("net.dns1", "net.dns2")).distinct()
        props.forEach { prop ->
            val old = state.dnsPrevious[prop].orEmpty()
            if (old.isNotBlank() && RootValidator.isValidDnsServer(old)) {
                execRegistered(RootOpIds.DNS_SET, listOf(prop, old), RootModule.NETWORK)
            } else {
                execRegistered(RootOpIds.DNS_CLEAR, listOf(prop), RootModule.NETWORK)
            }
        }
        configStore.updateNetwork { it.apply { dnsPrevious.clear() } }
        RootOpResult(RootOpStatus.SUCCESS, "DNS redirection cleared")
    }

    suspend fun applyProxy(): RootOpResult = logged(RootModule.NETWORK, "Set system proxy") {
        guard(RootModule.NETWORK, mutating = true)?.let { return@logged it }
        val cfg = config()
        val plan = NetworkRules.proxyPlan(cfg.proxyHost, cfg.proxyPort)
            ?: return@logged RootOpResult(RootOpStatus.FAILED, "Invalid proxy host/port rejected")
        val previous = readSystemProxy()
        val outcome = execRegistered(RootOpIds.PROXY_SET, plan.args(), RootModule.NETWORK)
        if (outcome.status != RootOpStatus.SUCCESS) {
            return@logged RootOpResult(RootOpStatus.FAILED, "Setting proxy failed: ${outcome.stderr}")
        }
        configStore.updateNetwork { it.apply { proxyPrevious = previous } }
        val undo: RootUndoStep? = if (previous.isBlank()) {
            RootUndoStep(RootOpIds.PROXY_CLEAR, emptyList())
        } else {
            val host = previous.substringBeforeLast(":")
            val port = previous.substringAfterLast(":")
            if (RootValidator.isValidProxyHost(host) && RootValidator.isValidPort(port))
                RootUndoStep(RootOpIds.PROXY_SET, listOf(host, port))
            else RootUndoStep(RootOpIds.PROXY_CLEAR, emptyList())
        }
        val rollbackId = undo?.let {
            pushRollback(RootModule.NETWORK, "System proxy ${plan.host}:${plan.port}", listOf(it), "restores previous proxy")
        }
        RootOpResult(RootOpStatus.SUCCESS, "System proxy set to ${plan.host}:${plan.port}", rollbackId = rollbackId)
    }

    suspend fun clearProxy(): RootOpResult = logged(RootModule.NETWORK, "Clear system proxy") {
        guard(RootModule.NETWORK, mutating = true)?.let { return@logged it }
        val outcome = execRegistered(RootOpIds.PROXY_CLEAR, emptyList(), RootModule.NETWORK)
        if (outcome.status != RootOpStatus.SUCCESS) {
            return@logged RootOpResult(RootOpStatus.FAILED, "Clearing proxy failed: ${outcome.stderr}")
        }
        configStore.updateNetwork { it.apply { proxyPrevious = "" } }
        RootOpResult(RootOpStatus.SUCCESS, "System proxy cleared")
    }

    private fun readSystemProxy(): String = runCatching {
        Settings.Global.getString(context.contentResolver, Settings.Global.HTTP_PROXY).orEmpty()
    }.getOrDefault("")

    suspend fun currentProxy(): String = readSystemProxy()

    private suspend fun readPropertyNow(name: String): String? {
        val outcome = execRegistered(RootOpIds.SYS_GETPROP, listOf(name), RootModule.SYSTEM, useRoot = false)
        return outcome.output.trim().lineSequence().firstOrNull()?.trim()
    }

    suspend fun connectionSummary(): ConnectionSummary {
        var total = 0; var established = 0; var listening = 0
        listOf("/proc/net/tcp", "/proc/net/tcp6").forEach { path ->
            runCatching {
                File(path).readLines().drop(1).forEach { line ->
                    val cols = line.trim().split(Regex("\\s+"))
                    if (cols.size >= 4) {
                        total++
                        when (cols[3]) {
                            "01" -> established++
                            "0A" -> listening++
                        }
                    }
                }
            }
        }
        return ConnectionSummary(total, established, listening)
    }

    // --------------------------------------------------------------- privacy

    private fun privacyPaths(target: PrivacyTarget): List<File> = when (target) {
        PrivacyTarget.APP_CACHE -> listOf(
            context.cacheDir,
            context.codeCacheDir
        )
        PrivacyTarget.WEBVIEW_CACHE -> listOfNotNull(
            File(context.dataDir, "app_webview").let { if (it.exists()) it else null }
        )
        PrivacyTarget.DOWNLOAD_TEMP -> listOfNotNull(
            File(context.cacheDir, "downloads").let { if (it.exists()) it else null }
        )
    }

    private fun dirSize(file: File, budget: IntArray = intArrayOf(20000)): Long {
        if (!file.exists()) return 0
        if (file.isFile) return file.length()
        var total = 0L
        val stack = ArrayDeque<File>()
        stack.add(file)
        while (stack.isNotEmpty() && budget[0]-- > 0) {
            val f = stack.removeLast()
            f.listFiles()?.forEach { child ->
                if (child.isDirectory) stack.add(child) else total += child.length()
            }
        }
        return total
    }

    private suspend fun deleteTreeSmart(file: File): Boolean {
        val caps = capabilities.cached
        val rootPath = file.absolutePath
        val underApp = rootPath == context.dataDir.absolutePath ||
            rootPath.startsWith(context.dataDir.absolutePath + "/")
        if (caps?.rootGranted == true && underApp) {
            val outcome = execRegistered(RootOpIds.PRIVACY_CLEAR_TREE, listOf(rootPath), RootModule.PRIVACY)
            if (outcome.status == RootOpStatus.SUCCESS) return true
        }
        return runCatching { file.deleteRecursively() }.getOrDefault(false)
    }

    suspend fun cleanupPrivacy(targets: Set<PrivacyTarget>): RootOpResult =
        logged(RootModule.PRIVACY, "Privacy cleanup") {
            // File cleanup of KIMIA-owned directories works with or without
            // root; root only widens coverage to locked WebView files.
            guard(RootModule.PRIVACY, mutating = true, requireRoot = false)?.let { return@logged it }
            if (targets.isEmpty()) {
                return@logged RootOpResult(RootOpStatus.FAILED, "Select at least one cleanup target")
            }
            // Note: WebView's own cache is primarily cleared through the
            // WebView APIs in BrowserViewModel (clearCache/clearHistory);
            // this engine handles the file-level leftovers it cannot reach.
            var before = 0L
            var after = 0L
            val cleaned = mutableListOf<String>()
            targets.forEach { target ->
                val paths = privacyPaths(target)
                paths.forEach { p ->
                    before += dirSize(p)
                    val ok = when (target) {
                        PrivacyTarget.DOWNLOAD_TEMP -> deleteTreeSmart(p)
                        else -> {
                            // Never delete the directory itself mid-run
                            // (WebView/the app keep using it): clear children.
                            p.listFiles()?.fold(true) { acc, child ->
                                deleteTreeSmart(child) && acc
                            } ?: true
                        }
                    }
                    if (ok) cleaned.add(target.title)
                }
            }
            targets.forEach { t -> privacyPaths(t).forEach { after += dirSize(it) } }
            val freed = (before - after).coerceAtLeast(0)
            RootOpResult(
                RootOpStatus.SUCCESS,
                "Cleaned ${cleaned.distinct().joinToString(", ")}; freed ≈ ${DownloadCore.formatBytes(freed)}" +
                    if (capabilities.cached?.rootGranted != true)
                        ". (Root not granted: only app-owned files were removed.)"
                    else ""
            )
        }

    suspend fun secureDeleteFile(path: String): RootOpResult =
        logged(RootModule.PRIVACY, "Secure-delete file") {
            guard(RootModule.PRIVACY, mutating = true, requireRoot = false)?.let { return@logged it }
            if (!RootValidator.isValidAbsolutePath(path)) {
                return@logged RootOpResult(RootOpStatus.FAILED, "Invalid path rejected")
            }
            val f = File(path)
            val underApp = path.startsWith(context.dataDir.absolutePath + "/") ||
                path.startsWith(context.cacheDir.absolutePath + "/")
            if (!underApp) {
                return@logged RootOpResult(
                    RootOpStatus.FAILED,
                    "Secure deletion is restricted to KIMIA-owned files; unrelated app data is never touched."
                )
            }
            val caps = capabilities.cached ?: capabilities.probe(requestRoot = false)
            if (caps.rootGranted) {
                val outcome = execRegistered(RootOpIds.PRIVACY_SECURE_DELETE, listOf(path), RootModule.PRIVACY)
                if (outcome.status == RootOpStatus.SUCCESS) {
                    return@logged RootOpResult(RootOpStatus.SUCCESS, "Secure-deleted $path (overwritten, then unlinked)")
                }
            }
            // Non-root fallback: overwrite then unlink.
            val ok = runCatching {
                if (f.exists() && f.isFile) {
                    val len = f.length()
                    RandomAccessFile(f, "rw").use { raf ->
                        raf.seek(0)
                        val zeros = ByteArray(8192)
                        var remaining = len
                        while (remaining > 0) {
                            val n = minOf(remaining, zeros.size.toLong()).toInt()
                            raf.write(zeros, 0, n)
                            remaining -= n
                        }
                        val now = System.currentTimeMillis()
                        raf.channel.force(true)
                        @Suppress("UNUSED_EXPRESSION") now
                    }
                }
                f.delete()
            }.getOrDefault(false)
            if (ok) RootOpResult(RootOpStatus.SUCCESS, "Secure-deleted $path (overwritten, then unlinked)")
            else RootOpResult(RootOpStatus.FAILED, "Could not secure-delete $path")
        }

    // ----------------------------------------------------------- certificates

    suspend fun listSystemCertificates(): RootOpResult = logged(RootModule.CERTIFICATES, "List system CA certificates") {
        guard(RootModule.CERTIFICATES, mutating = false, requireRoot = false)?.let { return@logged it }
        val names = runCatching {
            File("/system/etc/security/cacerts").list()?.sorted()
        }.getOrNull()
        if (names != null) {
            return@logged RootOpResult(RootOpStatus.SUCCESS, "${names.size} system CA certificates", output = names.joinToString("\n"))
        }
        val outcome = execRegistered(RootOpIds.CERT_LIST, emptyList(), RootModule.CERTIFICATES, useRoot = true)
        if (outcome.status == RootOpStatus.SUCCESS) {
            val list = outcome.output.lineSequence().map { it.trim() }.filter { it.isNotEmpty() }.sorted().toList()
            RootOpResult(RootOpStatus.SUCCESS, "${list.size} system CA certificates", output = list.joinToString("\n"))
        } else {
            RootOpResult(RootOpStatus.FAILED, "Could not list the system CA store: ${outcome.stderr}")
        }
    }

    private suspend fun ensureDirWritableForCerts(): Boolean {
        val outcome = execRegistered(RootOpIds.FS_WRITABLE, listOf("/system/etc/security/cacerts"), RootModule.CERTIFICATES)
        if (outcome.output.trim().lineSequence().firstOrNull()?.trim() == "yes") return true
        val remount = execRegistered(RootOpIds.SYS_MOUNT_RW, listOf("/system"), RootModule.SYSTEM)
        if (remount.status != RootOpStatus.SUCCESS) return false
        val again = execRegistered(RootOpIds.FS_WRITABLE, listOf("/system/etc/security/cacerts"), RootModule.CERTIFICATES)
        return again.output.trim().lineSequence().firstOrNull()?.trim() == "yes"
    }

    suspend fun installSystemCertificate(derBytes: ByteArray, confirmedTrust: Boolean): RootOpResult =
        logged(RootModule.CERTIFICATES, "Install system CA certificate") {
            if (!confirmedTrust) {
                return@logged RootOpResult(
                    RootOpStatus.CANCELLED,
                    "Installation cancelled. Certificates are never installed silently — confirm the trust warning first."
                )
            }
            guard(RootModule.CERTIFICATES, mutating = true)?.let { return@logged it }
            val info = CertificateCore.parse(derBytes)
                ?: return@logged RootOpResult(RootOpStatus.FAILED, "The selected file is not a valid X.509 certificate")
            val tmp = File(context.cacheDir, "cert_install.der").apply { writeBytes(info.derBytes) }
            if (!ensureDirWritableForCerts()) {
                return@logged RootOpResult(
                    RootOpStatus.UNSUPPORTED,
                    "The system CA store is not writable on this device (read-only /system). Installation is unsupported here; use a Magisk trust module instead."
                )
            }
            val listed = listSystemCertificates()
            val existing = listed.output.lineSequence().map { it.trim() }.filter { it.isNotEmpty() }.toList()
            val fileName = CertificateCore.nextStoreFileName(info.systemHashName, existing)
            val outcome = execRegistered(
                RootOpIds.CERT_INSTALL, listOf(tmp.absolutePath, fileName), RootModule.CERTIFICATES
            )
            // Always leave /system read-only again.
            val wasRemounted = true
            if (wasRemounted) {
                execRegistered(RootOpIds.SYS_MOUNT_RO, listOf("/system"), RootModule.SYSTEM)
            }
            if (outcome.status != RootOpStatus.SUCCESS) {
                return@logged RootOpResult(RootOpStatus.FAILED, "Certificate installation failed: ${outcome.stderr}")
            }
            val undoSteps = listOfNotNull(
                RootUndoStep(RootOpIds.SYS_MOUNT_RW, listOf("/system")),
                RootUndoStep(RootOpIds.CERT_REMOVE, listOf(fileName)),
                RootUndoStep(RootOpIds.SYS_MOUNT_RO, listOf("/system"))
            )
            val rollbackId = pushRollback(
                RootModule.CERTIFICATES, "Install CA $fileName", undoSteps, "removes the certificate"
            )
            RootOpResult(
                RootOpStatus.SUCCESS,
                "Installed as $fileName for subject ${info.subject}. Validity: ${CertificateCore.validityLabel(info)}",
                rollbackId = rollbackId
            )
        }

    suspend fun removeSystemCertificate(fileName: String): RootOpResult =
        logged(RootModule.CERTIFICATES, "Remove system CA certificate") {
            guard(RootModule.CERTIFICATES, mutating = true)?.let { return@logged it }
            if (!fileName.matches(Regex("[0-9a-fA-F]{8}\\.[0-9]{1,2}"))) {
                return@logged RootOpResult(RootOpStatus.FAILED, "Invalid certificate file name rejected")
            }
            ensureDirWritableForCerts()
            val outcome = execRegistered(RootOpIds.CERT_REMOVE, listOf(fileName.lowercase()), RootModule.CERTIFICATES)
            execRegistered(RootOpIds.SYS_MOUNT_RO, listOf("/system"), RootModule.SYSTEM)
            if (outcome.status != RootOpStatus.SUCCESS) {
                return@logged RootOpResult(RootOpStatus.FAILED, "Removing certificate failed: ${outcome.stderr}")
            }
            RootOpResult(RootOpStatus.SUCCESS, "Removed $fileName. Apps must restart to drop the trust anchor.")
        }

    suspend fun backupSystemCertificate(fileName: String): RootOpResult =
        logged(RootModule.CERTIFICATES, "Back up system CA certificate") {
            guard(RootModule.CERTIFICATES, mutating = true)?.let { return@logged it }
            if (!fileName.matches(Regex("[0-9a-fA-F]{8}\\.[0-9]{1,2}"))) {
                return@logged RootOpResult(RootOpStatus.FAILED, "Invalid certificate file name rejected")
            }
            val dir = File(context.filesDir, "cert_backups").apply { mkdirs() }
            val dest = File(dir, fileName.lowercase() + ".der")
            val outcome = execRegistered(
                RootOpIds.CERT_BACKUP, listOf(fileName.lowercase(), dest.absolutePath), RootModule.CERTIFICATES
            )
            if (outcome.status != RootOpStatus.SUCCESS) {
                return@logged RootOpResult(RootOpStatus.FAILED, "Certificate backup failed: ${outcome.stderr}")
            }
            RootOpResult(RootOpStatus.SUCCESS, "Backed up to ${dest.name}", output = dest.absolutePath)
        }

    // -------------------------------------------------------------- downloads

    suspend fun sha256OfFile(path: String): String? {
        if (!RootValidator.isValidAbsolutePath(path)) return null
        val f = File(path)
        if (f.canRead()) {
            return runCatching {
                val digest = MessageDigest.getInstance("SHA-256")
                f.inputStream().use { input ->
                    val buf = ByteArray(8192)
                    var n: Int
                    while (input.read(buf).also { n = it } > 0) digest.update(buf, 0, n)
                }
                digest.digest().joinToString("") { "%02x".format(it) }
            }.getOrNull()
        }
        val outcome = execRegistered(RootOpIds.DOWNLOAD_SHA256, listOf(path), RootModule.DOWNLOADS, useRoot = true)
        if (outcome.status != RootOpStatus.SUCCESS) return null
        val token = outcome.output.trim().split(Regex("\\s+")).firstOrNull() ?: return null
        return token.takeIf { RootValidator.isValidSha256Hex(it) }?.lowercase()
    }

    suspend fun verifyDownload(path: String, expectedSha256: String): RootOpResult =
        logged(RootModule.DOWNLOADS, "Verify download integrity") {
            guard(RootModule.DOWNLOADS, mutating = false, requireRoot = false)?.let { return@logged it }
            if (!RootValidator.isValidSha256Hex(expectedSha256)) {
                return@logged RootOpResult(RootOpStatus.FAILED, "Expected hash is not a valid SHA-256")
            }
            val actual = sha256OfFile(path)
                ?: return@logged RootOpResult(RootOpStatus.FAILED, "Could not read $path to hash it (permission?)")
            if (org.kimia.browser.core.root.RootCrypto.constantTimeEquals(actual, expectedSha256)) {
                RootOpResult(RootOpStatus.SUCCESS, "Integrity OK: SHA-256 matches $actual")
            } else {
                RootOpResult(RootOpStatus.FAILED, "Integrity FAILED: expected ${expectedSha256.lowercase()}, got $actual")
            }
        }

    suspend fun fixDownloadPermissions(path: String): RootOpResult =
        logged(RootModule.DOWNLOADS, "Fix download permissions") {
            guard(RootModule.DOWNLOADS, mutating = true, requireRoot = false)?.let { return@logged it }
            if (!RootValidator.isValidAbsolutePath(path)) {
                return@logged RootOpResult(RootOpStatus.FAILED, "Invalid path rejected")
            }
            val caps = capabilities.cached ?: capabilities.probe(requestRoot = false)
            if (caps.rootGranted) {
                val outcome = execRegistered(RootOpIds.DOWNLOAD_CHMOD, listOf(path), RootModule.DOWNLOADS)
                if (outcome.status == RootOpStatus.SUCCESS) {
                    return@logged RootOpResult(RootOpStatus.SUCCESS, "Permissions set to 644 on $path")
                }
            }
            val ok = runCatching { File(path).setReadable(true, false) }.getOrDefault(false)
            if (ok) RootOpResult(RootOpStatus.SUCCESS, "Marked readable: $path")
            else RootOpResult(RootOpStatus.FAILED, "Could not change permissions on $path (root required?)")
        }

    suspend fun copyToProtectedDestination(sourcePath: String, fileName: String): RootOpResult =
        logged(RootModule.DOWNLOADS, "Copy to protected destination") {
            guard(RootModule.DOWNLOADS, mutating = true, requireRoot = false)?.let { return@logged it }
            val safeName = DownloadCore.sanitize(fileName).ifBlank { "download" }
            val destDir = "/storage/emulated/0/Download/KIMIA"
            val destPath = "$destDir/$safeName"
            if (!RootValidator.isAllowedDownloadDestination(destPath)) {
                return@logged RootOpResult(RootOpStatus.UNSUPPORTED, "Destination outside the allowed Download/KIMIA area rejected")
            }
            val caps = capabilities.cached ?: capabilities.probe(requestRoot = false)
            if (caps.rootGranted) {
                execRegistered(RootOpIds.FS_MKDIR, listOf(destDir), RootModule.DOWNLOADS)
                val outcome = execRegistered(RootOpIds.DOWNLOAD_COPY, listOf(sourcePath, destPath), RootModule.DOWNLOADS)
                if (outcome.status == RootOpStatus.SUCCESS) {
                    return@logged RootOpResult(RootOpStatus.SUCCESS, "Copied to $destPath")
                }
            }
            val src = File(sourcePath)
            val dest = File("/storage/emulated/0/Download/KIMIA", safeName)
            val ok = runCatching {
                dest.parentFile?.mkdirs()
                src.copyTo(dest, overwrite = true)
                true
            }.getOrDefault(false)
            if (ok) RootOpResult(RootOpStatus.SUCCESS, "Copied to ${dest.absolutePath}")
            else RootOpResult(RootOpStatus.FAILED, "Copy failed (storage permission?). Grant root or storage access and retry.")
        }

    suspend fun cleanupStaleParts(dirPath: String, minAgeMinutes: Int): RootOpResult =
        logged(RootModule.DOWNLOADS, "Clean stale partial downloads") {
            guard(RootModule.DOWNLOADS, mutating = true, requireRoot = false)?.let { return@logged it }
            val cacheParts = File(context.cacheDir, "downloads").absolutePath
            val allowedRoots = listOf(cacheParts) + RootValidator.DOWNLOAD_DESTINATION_PREFIXES
            if (!allowedRoots.any { dirPath == it || dirPath.startsWith("$it/") }) {
                return@logged RootOpResult(RootOpStatus.FAILED, "Cleanup directory is outside the allowed download areas")
            }
            val age = minAgeMinutes.coerceIn(0, 10080)
            val caps = capabilities.cached ?: capabilities.probe(requestRoot = false)
            if (caps.rootGranted) {
                val outcome = execRegistered(
                    RootOpIds.DOWNLOAD_CLEANUP_PARTS, listOf(dirPath, age.toString()), RootModule.DOWNLOADS
                )
                return@logged if (outcome.status == RootOpStatus.SUCCESS) {
                    RootOpResult(RootOpStatus.SUCCESS, "Removed .part files older than $age minutes in $dirPath")
                } else {
                    RootOpResult(RootOpStatus.FAILED, "Cleanup failed: ${outcome.stderr}")
                }
            }
            val cutoff = System.currentTimeMillis() - age * 60_000L
            var count = 0
            val dir = File(dirPath)
            dir.listFiles()?.forEach { f ->
                if (f.isFile && f.name.endsWith(".part") && f.lastModified() < cutoff && f.delete()) count++
            }
            RootOpResult(RootOpStatus.SUCCESS, "Removed $count stale .part file(s)")
        }

    // --------------------------------------------------------------- process

    private fun parseStatus(pid: Int, parentPid: Int, text: String): ProcessSnapshot {
        fun field(prefix: String): String =
            text.lineSequence().firstOrNull { it.startsWith(prefix) }
                ?.substringAfter(':')?.trim().orEmpty()
        fun longField(prefix: String): Long =
            field(prefix).split(" ").firstOrNull()?.toLongOrNull() ?: 0
        return ProcessSnapshot(
            pid = pid,
            name = field("Name").ifBlank { "pid $pid" },
            rssKb = longField("VmRSS"),
            vmSizeKb = longField("VmSize"),
            threads = field("Threads").toIntOrNull() ?: 0,
            parentPid = parentPid
        )
    }

    suspend fun ownProcessSnapshot(): ProcessSnapshot {
        val pid = android.os.Process.myPid()
        val text = runCatching { File("/proc/self/status").readText() }.getOrDefault("")
        return parseStatus(pid, 0, text)
    }

    suspend fun browserProcessTree(): List<ProcessSnapshot> {
        val myPid = android.os.Process.myPid()
        val out = mutableListOf<ProcessSnapshot>()
        runCatching { File("/proc/self/status").readText() }.getOrNull()?.let {
            out.add(parseStatus(myPid, 0, it))
        }
        val proc = File("/proc")
        val entries = proc.listFiles()?.filter { it.name.all { c -> c.isDigit() } } ?: emptyList()
        var scanned = 0
        entries.forEach { dir ->
            if (scanned++ > 400 || out.size > 50) return@forEach
            val pid = dir.name.toIntOrNull() ?: return@forEach
            if (pid == myPid) return@forEach
            val stat = runCatching { File(dir, "stat").readText() }.getOrNull() ?: return@forEach
            // stat format: pid (comm) state ppid ...
            val closeParen = stat.lastIndexOf(')')
            if (closeParen < 0) return@forEach
            val rest = stat.substring(closeParen + 2).split(" ")
            val ppid = rest.getOrNull(1)?.toIntOrNull() ?: return@forEach
            if (ppid != myPid) return@forEach
            val statusText = runCatching { File(dir, "status").readText() }.getOrDefault("")
            out.add(parseStatus(pid, ppid, statusText))
        }
        return out
    }

    private fun onlineCpuSpec(): String = runCatching {
        File("/sys/devices/system/cpu/online").readText().trim()
    }.getOrDefault("").ifBlank { "0-${Runtime.getRuntime().availableProcessors() - 1}" }

    suspend fun applyPerformanceProfile(profile: ProcessProfile, affinitySpec: String): RootOpResult =
        logged(RootModule.PROCESS, "Apply performance profile") {
            guard(RootModule.PROCESS, mutating = true)?.let { return@logged it }
            val pid = android.os.Process.myPid()
            val undoSteps = mutableListOf<RootUndoStep>()
            if (profile.niceValue != 0) {
                val outcome = execRegistered(
                    RootOpIds.PROCESS_RENICE, listOf(pid.toString(), profile.niceValue.toString()),
                    RootModule.PROCESS
                )
                if (outcome.status != RootOpStatus.SUCCESS) {
                    return@logged RootOpResult(RootOpStatus.FAILED, "renice failed: ${outcome.stderr}")
                }
                undoSteps.add(RootUndoStep(RootOpIds.PROCESS_RENICE, listOf(pid.toString(), "0")))
            }
            val affinity = affinitySpec.ifBlank { profile.affinityHint }
            if (affinity.isNotBlank()) {
                val mask = ProcessProfile.affinityMask(affinity)
                    ?: return@logged RootOpResult(RootOpStatus.FAILED, "Invalid CPU affinity “$affinity”")
                val outcome = execRegistered(
                    RootOpIds.PROCESS_TASKSET, listOf(pid.toString(), ProcessProfile.maskHex(mask)),
                    RootModule.PROCESS
                )
                if (outcome.status != RootOpStatus.SUCCESS) {
                    return@logged RootOpResult(RootOpStatus.FAILED, "taskset failed: ${outcome.stderr}")
                }
                val fullMask = ProcessProfile.affinityMask(onlineCpuSpec())
                if (fullMask != null) {
                    undoSteps.add(
                        RootUndoStep(RootOpIds.PROCESS_TASKSET, listOf(pid.toString(), ProcessProfile.maskHex(fullMask)))
                    )
                }
            }
            configStore.updateConfig { it.apply {
                processProfile = profile.id
                cpuAffinity = affinity
            } }
            val rollbackId = pushRollback(
                RootModule.PROCESS, "Profile ${profile.title}", undoSteps, "restores neutral priority/affinity"
            )
            RootOpResult(
                RootOpStatus.SUCCESS,
                "Applied ${profile.title} to KIMIA's own process (pid $pid)" +
                    if (affinity.isNotBlank()) "; affinity $affinity" else "",
                rollbackId = rollbackId
            )
        }

    suspend fun restartBrowser(): RootOpResult {
        val denied = guard(RootModule.PROCESS, mutating = true)
        if (denied != null) return denied
        // Log BEFORE terminating ourselves.
        runCatching {
            logger.append(
                RootModule.PROCESS.id, "Restart browser process", RootOpStatus.SUCCESS,
                "Force-stop and relaunch requested by user", 0, false
            )
        }
        val outcome = execRegistered(
            RootOpIds.PROCESS_RESTART, listOf("org.kimia.browser"), RootModule.PROCESS, timeoutMs = 10_000
        )
        // If we are still alive, the restart did not take effect.
        return if (outcome.status == RootOpStatus.SUCCESS) {
            RootOpResult(RootOpStatus.SUCCESS, "Restart command issued")
        } else {
            RootOpResult(RootOpStatus.FAILED, "Restart failed: ${outcome.stderr}")
        }
    }

    // ---------------------------------------------------------------- system

    suspend fun listProperties(filter: String): List<Pair<String, String>> {
        val outcome = execRegistered(RootOpIds.SYS_GETPROP_ALL, emptyList(), RootModule.SYSTEM, useRoot = false)
        if (outcome.status != RootOpStatus.SUCCESS) return emptyList()
        val f = filter.trim()
        return outcome.output.lineSequence().mapNotNull { line ->
            val match = Regex("""\[(.+?)]: \[(.*?)]""").find(line) ?: return@mapNotNull null
            val name = match.groupValues[1]
            val value = match.groupValues[2]
            if (f.isEmpty() || name.contains(f, ignoreCase = true)) name to value else null
        }.take(300).toList()
    }

    suspend fun readProperty(name: String): String = readPropertyNow(name).orEmpty()

    suspend fun setSystemProperty(name: String, value: String): RootOpResult =
        logged(RootModule.SYSTEM, "Set system property $name") {
            guard(RootModule.SYSTEM, mutating = true)?.let { return@logged it }
            if (!RootValidator.isModifiableProperty(name)) {
                return@logged RootOpResult(
                    RootOpStatus.FAILED,
                    "“$name” is not in the modifiable-property allowlist. KIMIA only changes a small set of safe properties."
                )
            }
            if (!RootValidator.isValidPropertyValue(value)) {
                return@logged RootOpResult(RootOpStatus.FAILED, "Invalid property value rejected")
            }
            val old = readPropertyNow(name).orEmpty()
            val outcome = execRegistered(RootOpIds.SYS_SETPROP, listOf(name.trim(), value), RootModule.SYSTEM)
            if (outcome.status != RootOpStatus.SUCCESS) {
                return@logged RootOpResult(RootOpStatus.FAILED, "setprop failed: ${outcome.stderr}")
            }
            val rollbackId = pushRollback(
                RootModule.SYSTEM, "Set $name",
                listOf(RootUndoStep(RootOpIds.SYS_SETPROP, listOf(name.trim(), old))),
                "restores previous value"
            )
            RootOpResult(RootOpStatus.SUCCESS, "$name = $value (was: ${old.ifBlank { "<unset>" }})", rollbackId = rollbackId)
        }

    suspend fun selinuxStatus(): String {
        val outcome = execRegistered(RootOpIds.SYS_SELINUX, emptyList(), RootModule.SYSTEM, useRoot = false)
        return outcome.output.trim().lineSequence().firstOrNull()?.trim().orEmpty().ifBlank { "unknown" }
    }

    suspend fun kernelInfo(): String {
        val direct = runCatching { File("/proc/version").readText().trim() }.getOrNull()
        if (!direct.isNullOrBlank()) return direct
        val outcome = execRegistered(RootOpIds.SYS_KERNEL, emptyList(), RootModule.SYSTEM, useRoot = false)
        return outcome.output.trim().ifBlank { "unknown" }
    }

    suspend fun listServices(): List<String> {
        val outcome = execRegistered(RootOpIds.SYS_SERVICES, emptyList(), RootModule.SYSTEM, useRoot = false)
        if (outcome.status != RootOpStatus.SUCCESS) return emptyList()
        return outcome.output.lineSequence().mapNotNull { line ->
            // Format: "0  service-name: [IInterface]" (approximately).
            val trimmed = line.trim()
            val idx = trimmed.indexOf(' ')
            if (idx < 0) return@mapNotNull null
            val rest = trimmed.substring(idx + 1).trim()
            val name = rest.substringBefore(':').trim()
            name.takeIf { it.isNotEmpty() && it.none { c -> c.isWhitespace() } }
        }.distinct().take(200).toList()
    }

    // scripts + boot tasks

    suspend fun authorizeScript(sourcePath: String, destFileName: String): RootOpResult =
        logged(RootModule.SYSTEM, "Authorize root script") {
            guard(RootModule.SYSTEM, mutating = true)?.let { return@logged it }
            val safeName = destFileName.substringAfterLast('/').ifBlank { "script.sh" }
            val scriptName = if (safeName.endsWith(".sh")) safeName else "$safeName.sh"
            val src = File(sourcePath)
            if (!src.canRead()) {
                return@logged RootOpResult(RootOpStatus.FAILED, "Cannot read the picked script file")
            }
            val scriptsDir = "/data/local/tmp/kimia/scripts"
            execRegistered(RootOpIds.FS_MKDIR, listOf(scriptsDir), RootModule.SYSTEM)
            val destPath = "$scriptsDir/$scriptName"
            if (!RootValidator.isAllowedScriptPath(destPath)) {
                return@logged RootOpResult(RootOpStatus.FAILED, "Script destination rejected by policy")
            }
            val tmp = File(context.cacheDir, scriptName)
            runCatching { src.copyTo(tmp, overwrite = true) }
            val copy = execRegistered(RootOpIds.FS_COPY, listOf(tmp.absolutePath, destPath), RootModule.SYSTEM)
            if (copy.status != RootOpStatus.SUCCESS) {
                return@logged RootOpResult(RootOpStatus.FAILED, "Copying script into place failed: ${copy.stderr}")
            }
            val hashOutcome = execRegistered(RootOpIds.SYS_SCRIPT_SHA, listOf(destPath), RootModule.SYSTEM)
            val sha = hashOutcome.output.trim().split(Regex("\\s+")).firstOrNull()?.lowercase()
            if (sha == null || !RootValidator.isValidSha256Hex(sha)) {
                return@logged RootOpResult(RootOpStatus.FAILED, "Could not hash the installed script")
            }
            configStore.updateConfig { it.apply {
                authorizedScriptPath = destPath
                authorizedScriptSha256 = sha
            } }
            RootOpResult(
                RootOpStatus.SUCCESS,
                "Script authorized and pinned:\n$destPath\nSHA-256: $sha\nIt will only run after an explicit tap, and only if this hash still matches.",
                output = sha
            )
        }

    suspend fun executeAuthorizedScript(): RootOpResult =
        logged(RootModule.SYSTEM, "Execute authorized script") {
            guard(RootModule.SYSTEM, mutating = true)?.let { return@logged it }
            val cfg = config()
            val path = cfg.authorizedScriptPath
            val expected = cfg.authorizedScriptSha256
            if (path.isBlank() || !RootValidator.isValidSha256Hex(expected)) {
                return@logged RootOpResult(
                    RootOpStatus.FAILED,
                    "No script is authorized yet. Pick a script and authorize it first (its hash is pinned)."
                )
            }
            val hashOutcome = execRegistered(RootOpIds.SYS_SCRIPT_SHA, listOf(path), RootModule.SYSTEM)
            val current = hashOutcome.output.trim().split(Regex("\\s+")).firstOrNull()?.lowercase().orEmpty()
            if (!org.kimia.browser.core.root.RootCrypto.constantTimeEquals(current, expected)) {
                return@logged RootOpResult(
                    RootOpStatus.FAILED,
                    "Script changed since authorization (hash mismatch). Re-authorize it before running."
                )
            }
            val outcome = execRegistered(
                RootOpIds.SYS_SCRIPT_EXEC, listOf(path, expected), RootModule.SYSTEM, timeoutMs = 60_000
            )
            if (outcome.status == RootOpStatus.SUCCESS) {
                RootOpResult(RootOpStatus.SUCCESS, "Script executed", output = outcome.output.take(4000))
            } else {
                RootOpResult(RootOpStatus.FAILED, "Script failed: ${outcome.stderr}", output = outcome.output.take(2000))
            }
        }

    suspend fun installBootTask(): RootOpResult = logged(RootModule.SYSTEM, "Install boot task") {
        guard(RootModule.SYSTEM, mutating = true)?.let { return@logged it }
        val caps = capabilities.cached ?: capabilities.probe(requestRoot = false)
        val automation = caps.report(RootModule.AUTOMATION)
        if (automation?.support == org.kimia.browser.core.root.ModuleSupport.UNSUPPORTED) {
            return@logged RootOpResult(RootOpStatus.UNSUPPORTED, "No boot persistence mechanism detected on this device")
        }
        val script = buildString {
            appendLine("#!/system/bin/sh")
            appendLine("# KIMIA Browser boot task (generated by the Root Extension)")
            appendLine("if [ -f /data/local/tmp/kimia/hosts ]; then")
            appendLine("  cp /data/local/tmp/kimia/hosts /etc/hosts")
            appendLine("  chmod 644 /etc/hosts")
            appendLine("fi")
        }
        val tmp = File(context.cacheDir, "99-kimia.sh").apply { writeText(script) }
        val destDir = "/data/adb/service.d"
        execRegistered(RootOpIds.FS_MKDIR, listOf(destDir), RootModule.SYSTEM)
        val dest = "$destDir/99-kimia.sh"
        val copy = execRegistered(RootOpIds.FS_COPY, listOf(tmp.absolutePath, dest), RootModule.SYSTEM)
        if (copy.status != RootOpStatus.SUCCESS) {
            return@logged RootOpResult(
                RootOpStatus.FAILED,
                "Installing the boot task failed (${copy.stderr}). This needs Magisk's service.d or a writable init.d."
            )
        }
        execRegistered(RootOpIds.FS_CHMOD, listOf(dest, "755"), RootModule.SYSTEM)
        val rollbackId = pushRollback(
            RootModule.SYSTEM, "Install boot task",
            listOf(RootUndoStep(RootOpIds.FS_REMOVE, listOf(dest))),
            "removes /data/adb/service.d/99-kimia.sh"
        )
        RootOpResult(RootOpStatus.SUCCESS, "Boot task installed at $dest (applies the staged hosts file at boot)", rollbackId = rollbackId)
    }

    suspend fun removeBootTask(): RootOpResult = logged(RootModule.SYSTEM, "Remove boot task") {
        guard(RootModule.SYSTEM, mutating = true)?.let { return@logged it }
        val dest = "/data/adb/service.d/99-kimia.sh"
        val outcome = execRegistered(RootOpIds.FS_REMOVE, listOf(dest), RootModule.SYSTEM)
        if (outcome.status != RootOpStatus.SUCCESS) {
            return@logged RootOpResult(RootOpStatus.FAILED, "Removing boot task failed: ${outcome.stderr}")
        }
        RootOpResult(RootOpStatus.SUCCESS, "Boot task removed")
    }

    // ------------------------------------------------------------- automation

    private fun isOnWifi(): Boolean = runCatching {
        val cm = context.getSystemService(ConnectivityManager::class.java)
        val network = cm?.activeNetwork ?: return false
        val caps = cm.getNetworkCapabilities(network) ?: return false
        caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)
    }.getOrDefault(false)

    suspend fun runDueAutomation(eventBoot: Boolean): List<RootOpResult> {
        val cfg = config()
        if (!cfg.enabled) return emptyList()
        val caps = capabilities.cached ?: capabilities.probe(requestRoot = false)
        val onWifi = isOnWifi()
        val now = System.currentTimeMillis()
        val rules = configStore.automationRules()
        val results = mutableListOf<RootOpResult>()
        val updated = rules.map { it.copy() }.toMutableList()
        rules.forEachIndexed { index, rule ->
            if (AutomationCore.isDue(rule, now, eventBoot, caps.rootGranted, onWifi)) {
                val result = runAutomationRule(rule)
                results.add(result)
                updated[index] = rule.copy(
                    lastRunAt = now,
                    lastResult = "${result.status}: ${result.message.take(160)}"
                )
            }
        }
        if (results.isNotEmpty()) {
            configStore.saveAutomationRules(updated)
            RootAutomationScheduler(context).scheduleAll()
        }
        return results
    }

    suspend fun runAutomationRuleNow(rule: AutomationCore.Rule): RootOpResult {
        val result = runAutomationRule(rule)
        val now = System.currentTimeMillis()
        val rules = configStore.automationRules().map {
            if (it.id == rule.id) it.copy(
                lastRunAt = now,
                lastResult = "${result.status}: ${result.message.take(160)}"
            ) else it
        }
        configStore.saveAutomationRules(rules)
        return result
    }

    private suspend fun runAutomationRule(rule: AutomationCore.Rule): RootOpResult {
        if (!config().enabled) {
            return RootOpResult(RootOpStatus.SKIPPED, "Root extension disabled")
        }
        return when (rule.kind) {
            AutomationCore.Kind.HOSTS_UPDATE -> applyHosts()
            AutomationCore.Kind.PRIVACY_CLEANUP -> cleanupPrivacy(
                setOf(PrivacyTarget.APP_CACHE, PrivacyTarget.DOWNLOAD_TEMP)
            )
            AutomationCore.Kind.BACKUP -> backupEngine.createBackup(
                setOf(
                    RootBackupCore.Section.SETTINGS,
                    RootBackupCore.Section.BOOKMARKS,
                    RootBackupCore.Section.NETWORK,
                    RootBackupCore.Section.DOWNLOADS
                ),
                encrypt = config().encryptBackups
            )
            AutomationCore.Kind.NETWORK_SYNC -> {
                val cfg = config()
                val parts = mutableListOf<String>()
                if (cfg.hostsBlockingEnabled) {
                    val r = applyHosts()
                    parts.add("hosts: ${r.status}")
                }
                if (cfg.primaryDns.isNotBlank() || cfg.secondaryDns.isNotBlank()) {
                    val r = applyDns()
                    parts.add("dns: ${r.status}")
                }
                if (cfg.proxyHost.isNotBlank() && cfg.proxyPort != 0) {
                    val r = applyProxy()
                    parts.add("proxy: ${r.status}")
                }
                if (parts.isEmpty()) {
                    RootOpResult(RootOpStatus.SKIPPED, "Nothing configured to sync")
                } else {
                    RootOpResult(RootOpStatus.SUCCESS, "Network sync: " + parts.joinToString(", "))
                }
            }
            AutomationCore.Kind.SYSTEM_DIAGNOSTICS -> {
                val text = diagnosticsText()
                RootOpResult(RootOpStatus.SUCCESS, "Diagnostics collected", output = text)
            }
        }
    }

}
