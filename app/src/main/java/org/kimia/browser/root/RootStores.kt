package org.kimia.browser.root

import android.content.Context
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import org.kimia.browser.core.json.Json
import org.kimia.browser.core.json.JsonArray
import org.kimia.browser.core.json.JsonBoolean
import org.kimia.browser.core.json.JsonObject
import org.kimia.browser.core.json.JsonString
import org.kimia.browser.core.root.AutomationCore
import org.kimia.browser.core.root.RootConfig
import org.kimia.browser.core.root.RootOperationLogEntry
import org.kimia.browser.core.root.RootOpStatus
import org.kimia.browser.core.root.RootRollbackRecord
import java.io.File
import java.io.IOException
import java.util.UUID
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

private val Context.rootDataStore by preferencesDataStore(name = "kimia_root")

/**
 * Mutable network state recorded by the engine so changes stay reversible:
 * the hosts backup path, firewall rules currently applied, previous DNS
 * values and previous proxy value.
 */
data class RootNetworkState(
    var hostsBackupPath: String = "",
    var hostsInstalledHash: String = "",
    var hostsInstalledAt: Long = 0,
    /** Serialized firewall rules: "binary|ip|protocol|port". */
    var firewallRules: MutableList<String> = mutableListOf(),
    /** property -> previous value ("" means it was unset). */
    var dnsPrevious: MutableMap<String, String> = mutableMapOf(),
    var proxyPrevious: String = ""
) {
    fun toJson(): String {
        val o = JsonObject()
        o.put("hostsBackupPath", JsonString(hostsBackupPath))
        o.put("hostsInstalledHash", JsonString(hostsInstalledHash))
        o.put("hostsInstalledAt", JsonString(hostsInstalledAt.toString()))
        o.put("firewallRules", JsonArray(firewallRules.map { JsonString(it) }))
        val dns = JsonObject()
        dnsPrevious.forEach { (k, v) -> dns.put(k, JsonString(v)) }
        o.put("dnsPrevious", dns)
        o.put("proxyPrevious", JsonString(proxyPrevious))
        return Json.stringify(o)
    }

    companion object {
        fun fromJson(json: String?): RootNetworkState {
            if (json.isNullOrBlank()) return RootNetworkState()
            return try {
                val o = Json.parse(json) as? JsonObject ?: return RootNetworkState()
                val s = RootNetworkState()
                s.hostsBackupPath = o.getString("hostsBackupPath") ?: ""
                s.hostsInstalledHash = o.getString("hostsInstalledHash") ?: ""
                s.hostsInstalledAt = o.getString("hostsInstalledAt")?.toLongOrNull() ?: 0
                s.firewallRules = (o.getArray("firewallRules") ?: emptyList())
                    .mapNotNull { (it as? JsonString)?.value }.toMutableList()
                val dnsObj = o.getObject("dnsPrevious")
                dnsObj?.entries?.forEach { (k, v) ->
                    (v as? JsonString)?.let { s.dnsPrevious[k] = it.value }
                }
                s.proxyPrevious = o.getString("proxyPrevious") ?: ""
                s
            } catch (e: Exception) {
                RootNetworkState()
            }
        }
    }
}

/**
 * Persistence for the root extension: [RootConfig], automation rules,
 * network state and rollback records. Kept in its own DataStore so the
 * browser's normal settings are never coupled to root availability.
 */
class RootConfigStore(private val context: Context) {

    private val configKey = stringPreferencesKey("root_config_json")
    private val automationKey = stringPreferencesKey("root_automation_json")
    private val networkKey = stringPreferencesKey("root_network_json")
    private val rollbackKey = stringPreferencesKey("root_rollbacks_json")

    val configFlow: Flow<RootConfig> = context.rootDataStore.data
        .catch { e -> if (e is IOException) emit(androidx.datastore.preferences.core.emptyPreferences()) else throw e }
        .map { RootConfig.fromJson(it[configKey]) }

    suspend fun config(): RootConfig = configFlow.first()

    suspend fun updateConfig(transform: (RootConfig) -> RootConfig) {
        val next = transform(config())
        context.rootDataStore.edit { it[configKey] = next.toJson() }
    }

    val automationFlow: Flow<List<AutomationCore.Rule>> = context.rootDataStore.data
        .catch { e -> if (e is IOException) emit(androidx.datastore.preferences.core.emptyPreferences()) else throw e }
        .map { AutomationCore.deserialize(it[automationKey]) }

    suspend fun automationRules(): List<AutomationCore.Rule> = automationFlow.first()

    suspend fun saveAutomationRules(rules: List<AutomationCore.Rule>) {
        context.rootDataStore.edit { it[automationKey] = AutomationCore.serialize(rules) }
    }

    val networkFlow: Flow<RootNetworkState> = context.rootDataStore.data
        .catch { e -> if (e is IOException) emit(androidx.datastore.preferences.core.emptyPreferences()) else throw e }
        .map { RootNetworkState.fromJson(it[networkKey]) }

    suspend fun networkState(): RootNetworkState = networkFlow.first()

    suspend fun updateNetwork(transform: (RootNetworkState) -> RootNetworkState) {
        val next = transform(networkState())
        context.rootDataStore.edit { it[networkKey] = next.toJson() }
    }

    val rollbacksFlow: Flow<List<RootRollbackRecord>> = context.rootDataStore.data
        .catch { e -> if (e is IOException) emit(androidx.datastore.preferences.core.emptyPreferences()) else throw e }
        .map { prefs ->
            val json = prefs[rollbackKey] ?: return@map emptyList()
            try {
                val arr = Json.parse(json) as? JsonArray ?: return@map emptyList()
                arr.items.mapNotNull { (it as? JsonObject)?.let { o -> RootRollbackRecord.fromJsonObject(o) } }
            } catch (e: Exception) {
                emptyList()
            }
        }

    suspend fun rollbacks(): List<RootRollbackRecord> = rollbacksFlow.first()

    suspend fun pushRollback(record: RootRollbackRecord) {
        val list = (rollbacks() + record).takeLast(20)
        saveRollbacks(list)
    }

    suspend fun popRollback(id: String? = null): RootRollbackRecord? {
        val list = rollbacks()
        val target = (if (id == null) list.lastOrNull() else list.firstOrNull { it.id == id }) ?: return null
        saveRollbacks(list.filter { it.id != target.id })
        return target
    }

    private suspend fun saveRollbacks(list: List<RootRollbackRecord>) {
        val json = Json.stringify(JsonArray(list.map { it.toJsonObject() }))
        context.rootDataStore.edit { it[rollbackKey] = json }
    }

    /** Master-enabled convenience used by boot-time code paths. */
    suspend fun isEnabled(): Boolean = config().enabled
}

/**
 * Auditable, append-only operation log (JSON lines in app-private storage).
 * The log is the evidence trail for every root action; it is never sent
 * anywhere and can be cleared by the user from the History screen.
 */
class RootOperationLogger(context: Context) {

    private val file: File = File(context.filesDir, "root_operations.jsonl")
    private val lock = ReentrantLock()

    private val _entries = MutableStateFlow<List<RootOperationLogEntry>>(emptyList())
    val entries: StateFlow<List<RootOperationLogEntry>> = _entries.asStateFlow()

    init {
        _entries.value = load()
    }

    fun append(
        module: String,
        operation: String,
        status: RootOpStatus,
        detail: String = "",
        durationMs: Long = 0,
        hasRollback: Boolean = false
    ) {
        val entry = RootOperationLogEntry(
            id = UUID.randomUUID().toString().take(8),
            timestamp = System.currentTimeMillis(),
            module = module,
            operation = operation,
            status = status,
            detail = detail.take(500),
            durationMs = durationMs,
            hasRollback = hasRollback
        )
        lock.withLock {
            runCatching {
                file.parentFile?.mkdirs()
                file.appendText(Json.stringify(entry.toJsonObject()) + "\n")
            }
            trimLocked()
            _entries.value = (_entries.value + entry).takeLast(500)
        }
    }

    fun clear() {
        lock.withLock {
            runCatching { file.delete() }
            _entries.value = emptyList()
        }
    }

    private fun load(): List<RootOperationLogEntry> {
        if (!file.exists()) return emptyList()
        return try {
            file.readLines().mapNotNull { line ->
                runCatching { Json.parse(line) as? JsonObject }
                    .getOrNull()?.let { RootOperationLogEntry.fromJsonObject(it) }
            }.takeLast(500)
        } catch (e: Exception) {
            emptyList()
        }
    }

    private fun trimLocked(retention: Int = 500) {
        runCatching {
            if (!file.exists()) return
            val lines = file.readLines()
            if (lines.size > retention) {
                file.writeText(lines.takeLast(retention).joinToString("\n") + "\n")
            }
        }
    }
}

/** Convenience constructor used by the engine. */
fun newRootLogEntryId(): String = UUID.randomUUID().toString().take(8)

@Suppress("unused") private val jsonBooleanUnused = JsonBoolean(true)
