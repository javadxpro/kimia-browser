package org.kimia.browser.ui.root

import android.app.Application
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import org.kimia.browser.KimiaApplication
import org.kimia.browser.core.root.AutomationCore
import org.kimia.browser.core.root.HostsEngine
import org.kimia.browser.core.root.RootCapabilities
import org.kimia.browser.core.root.RootConfig
import org.kimia.browser.root.ConnectionSummary
import org.kimia.browser.root.ProcessSnapshot
import org.kimia.browser.root.PrivacyTarget
import org.kimia.browser.root.RootBackupFile
import org.kimia.browser.root.RootEngine
import org.kimia.browser.root.RootNetworkState
import org.kimia.browser.root.RootOpResult
import java.io.File

/**
 * UI state for the Root Extension screens. Thin by design: all real work
 * lives in [RootEngine]; this class only exposes StateFlows, runs operations
 * with a busy flag, and republishes capability/config state after changes.
 */
class RootViewModel(application: Application) : AndroidViewModel(application) {

    val app: KimiaApplication = application as KimiaApplication
    val engine: RootEngine get() = app.rootEngine

    val config: StateFlow<RootConfig> = engine.configStore.configFlow
        .stateIn(viewModelScope, SharingStarted.Eagerly, RootConfig())

    val automationRules: StateFlow<List<AutomationCore.Rule>> = engine.configStore.automationFlow
        .stateIn(viewModelScope, SharingStarted.Eagerly, AutomationCore.defaultRules())

    val networkState: StateFlow<RootNetworkState> = engine.configStore.networkFlow
        .stateIn(viewModelScope, SharingStarted.Eagerly, RootNetworkState())

    val rollbacks: StateFlow<List<org.kimia.browser.core.root.RootRollbackRecord>> =
        engine.configStore.rollbacksFlow
            .stateIn(viewModelScope, SharingStarted.Eagerly, emptyList())

    val logEntries = engine.logger.entries

    private val _capabilities = MutableStateFlow<RootCapabilities?>(null)
    val capabilities: StateFlow<RootCapabilities?> = _capabilities.asStateFlow()

    private val _busy = MutableStateFlow(false)
    val busy: StateFlow<Boolean> = _busy.asStateFlow()

    private val _lastResult = MutableStateFlow<String?>(null)
    val lastResult: StateFlow<String?> = _lastResult.asStateFlow()

    init {
        viewModelScope.launch {
            _capabilities.value = runCatching { engine.probe(requestRoot = false) }.getOrNull()
        }
    }

    fun refresh(requestRoot: Boolean = false) {
        viewModelScope.launch {
            _busy.value = true
            runCatching { engine.probe(requestRoot = requestRoot) }
                .onSuccess { _capabilities.value = it }
                .onFailure { _lastResult.value = "Detection failed: ${it.message}" }
            _busy.value = false
        }
    }

    /** Runs one engine operation, tracks busy/result state, returns the result. */
    suspend fun runOp(block: suspend () -> RootOpResult): RootOpResult {
        _busy.value = true
        val result = runCatching { block() }
            .getOrElse { RootOpResult(org.kimia.browser.core.root.RootOpStatus.FAILED, "Failed: ${it.message}") }
        _lastResult.value = "[${result.status}] ${result.message}"
        _busy.value = false
        // A passive re-probe keeps support indicators truthful after changes.
        runCatching { _capabilities.value = engine.probe(requestRoot = false) }
        return result
    }

    fun op(block: suspend () -> RootOpResult) {
        viewModelScope.launch { runOp(block) }
    }

    fun updateConfig(transform: (RootConfig) -> RootConfig) {
        viewModelScope.launch { engine.configStore.updateConfig(transform) }
    }

    fun updateRule(rule: AutomationCore.Rule) {
        viewModelScope.launch {
            val rules = engine.configStore.automationRules().map {
                if (it.id == rule.id) rule else it
            }
            engine.configStore.saveAutomationRules(rules)
        }
    }

    // ------------------------------------------------------ one-shot loaders

    suspend fun loadConnections(): ConnectionSummary = engine.connectionSummary()

    suspend fun loadOwnProcess(): ProcessSnapshot = engine.ownProcessSnapshot()

    suspend fun loadProcessTree(): List<ProcessSnapshot> = engine.browserProcessTree()

    suspend fun loadProperties(filter: String): List<Pair<String, String>> =
        engine.listProperties(filter)

    suspend fun loadServices(): List<String> = engine.listServices()

    suspend fun loadSelinux(): String = engine.selinuxStatus()

    suspend fun loadKernel(): String = engine.kernelInfo()

    suspend fun loadDiagnostics(): String = engine.diagnosticsText()

    suspend fun loadCurrentProxy(): String = engine.currentProxy()

    suspend fun loadSystemCertificates(): RootOpResult = engine.listSystemCertificates()

    suspend fun previewHosts(): String {
        val cfg = engine.config()
        val (blocked, _) = HostsEngine.parseDomainList(cfg.blockedDomains)
        val (allowed, _) = HostsEngine.parseDomainList(cfg.allowedDomains)
        val existing = runCatching { File("/etc/hosts").readText() }.getOrNull()
        return HostsEngine.buildHostsFile(
            blocked, allowed, cfg.customHostsEntries.lineSequence().toList(), true, existing
        )
    }

    suspend fun loadBackups(): List<RootBackupFile> = engine.backupEngine.listBackups()

    suspend fun hashOfFile(path: String): String? = engine.sha256OfFile(path)

    suspend fun cleanup(targets: Set<PrivacyTarget>): RootOpResult =
        runOp { engine.cleanupPrivacy(targets) }
}
