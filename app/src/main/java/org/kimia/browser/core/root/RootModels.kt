package org.kimia.browser.core.root

import org.kimia.browser.core.json.Json
import org.kimia.browser.core.json.JsonArray
import org.kimia.browser.core.json.JsonBoolean
import org.kimia.browser.core.json.JsonNull
import org.kimia.browser.core.json.JsonNumber
import org.kimia.browser.core.json.JsonObject
import org.kimia.browser.core.json.JsonString
import org.kimia.browser.core.json.JsonValue

/**
 * Shared data model for the Advanced Root Extension.
 *
 * Everything in this package is pure Kotlin (no Android imports) so the whole
 * root security layer — validation, command registry, hosts/network planning,
 * certificate handling, backup manifests, automation scheduling and
 * compatibility detection — is unit-testable on a plain JVM.
 *
 * Security invariants enforced by construction:
 *  - Root operations exist only as registry entries ([RootCommands]); there is
 *    no API that accepts a free-form shell string.
 *  - Every argument passes [RootValidator] before it can enter a command.
 *  - Every reversible operation carries a rollback command.
 */

// ---------------------------------------------------------------------- enums

/** Support level of one root module on the current device. */
enum class ModuleSupport {
    SUPPORTED,
    UNSUPPORTED,
    PERMISSION_REQUIRED,
    PARTIAL,
    ERROR
}

/** Identifies a root module. The UI groups its screens by these ids. */
enum class RootModule(val id: String, val title: String) {
    DASHBOARD("dashboard", "Root Dashboard"),
    NETWORK("network", "Network Engine"),
    PRIVACY("privacy", "Privacy Engine"),
    CERTIFICATES("certificates", "Certificate Manager"),
    DOWNLOADS("downloads", "Download Engine"),
    BACKUP("backup", "Backup & Restore"),
    PERMISSIONS("permissions", "Permission Manager"),
    PROCESS("process", "Process Manager"),
    SYSTEM("system", "System Manager"),
    AUTOMATION("automation", "Automation Engine"),
    DIAGNOSTICS("diagnostics", "Root Diagnostics"),
    HISTORY("history", "Operation History")
}

/** What kind of `su` implementation was found. */
enum class SuImplementation(val label: String) {
    NONE("None"),
    MAGISK("Magisk"),
    LINEAGE("LineageOS su"),
    SUPERSU("SuperSU / legacy su"),
    GENERIC("Generic su"),
    UNKNOWN("Unknown")
}

/** Outcome of a single root operation. */
enum class RootOpStatus {
    SUCCESS, FAILED, DENIED, UNSUPPORTED, CANCELLED, ROLLED_BACK, SKIPPED
}

// --------------------------------------------------------------------- config

/**
 * Persistent configuration of the root extension. Stored separately from
 * [org.kimia.browser.core.settings.BrowserSettings] so the browser remains
 * fully functional when root is disabled, denied or removed.
 */
data class RootConfig(
    /** Master switch: when false, no root probing/execution happens at all. */
    var enabled: Boolean = false,
    /** Modules the user has individually authorized. */
    var authorizedModules: MutableSet<String> = mutableSetOf(),
    /** Require an in-app confirmation dialog before destructive operations. */
    var confirmDestructive: Boolean = true,
    /** Encrypt root backups with a device Keystore key. */
    var encryptBackups: Boolean = true,
    /** Keep an auditable log of every root operation. */
    var operationLogging: Boolean = true,
    /** Maximum number of retained log entries. */
    var logRetention: Int = 200,
    /** System-wide hosts blocking (bind-mounted /etc/hosts). */
    var hostsBlockingEnabled: Boolean = false,
    /** User-defined blocked domains (one per line in the UI). */
    var blockedDomains: String = "",
    /** User-defined allowed domains (never blocked, even system-wide). */
    var allowedDomains: String = "",
    /** Additional hosts entries the user manages directly. */
    var customHostsEntries: String = "",
    /** Primary DNS used by the DNS redirection feature (blank = untouched). */
    var primaryDns: String = "",
    /** Secondary DNS (blank = untouched). */
    var secondaryDns: String = "",
    /** System proxy host (blank = no proxy). */
    var proxyHost: String = "",
    /** System proxy port, 0 = unset. */
    var proxyPort: Int = 0,
    /** Performance profile applied to the browser process (see ProcessProfile). */
    var processProfile: String = ProcessProfile.BALANCED.id,
    /** CPU affinity mask string such as "0-3" (blank = untouched). */
    var cpuAffinity: String = "",
    /** Audit hash (SHA-256 hex) of the last user-authorized root script. */
    var authorizedScriptSha256: String = "",
    /** Path of the last user-authorized root script. */
    var authorizedScriptPath: String = "",
    /** Last successful backup timestamp (epoch millis, 0 = never). */
    var lastBackupAt: Long = 0,
    /** Last successful hosts-list update timestamp. */
    var lastHostsUpdateAt: Long = 0
) {
    fun isAuthorized(module: RootModule): Boolean =
        enabled && module.id in authorizedModules

    fun authorize(module: RootModule, on: Boolean) {
        if (on) authorizedModules.add(module.id) else authorizedModules.remove(module.id)
    }

    fun toJsonObject(): JsonObject {
        val o = JsonObject()
        o.put("enabled", JsonBoolean(enabled))
        o.put("authorizedModules", JsonArray(authorizedModules.sorted().map { JsonString(it) }))
        o.put("confirmDestructive", JsonBoolean(confirmDestructive))
        o.put("encryptBackups", JsonBoolean(encryptBackups))
        o.put("operationLogging", JsonBoolean(operationLogging))
        o.put("logRetention", JsonNumber(logRetention.toDouble()))
        o.put("hostsBlockingEnabled", JsonBoolean(hostsBlockingEnabled))
        o.put("blockedDomains", JsonString(blockedDomains))
        o.put("allowedDomains", JsonString(allowedDomains))
        o.put("customHostsEntries", JsonString(customHostsEntries))
        o.put("primaryDns", JsonString(primaryDns))
        o.put("secondaryDns", JsonString(secondaryDns))
        o.put("proxyHost", JsonString(proxyHost))
        o.put("proxyPort", JsonNumber(proxyPort.toDouble()))
        o.put("processProfile", JsonString(processProfile))
        o.put("cpuAffinity", JsonString(cpuAffinity))
        o.put("authorizedScriptSha256", JsonString(authorizedScriptSha256))
        o.put("authorizedScriptPath", JsonString(authorizedScriptPath))
        o.put("lastBackupAt", JsonNumber(lastBackupAt.toDouble()))
        o.put("lastHostsUpdateAt", JsonNumber(lastHostsUpdateAt.toDouble()))
        return o
    }

    fun toJson(): String = Json.stringify(toJsonObject())

    companion object {
        fun fromJson(json: String?): RootConfig {
            if (json.isNullOrBlank()) return RootConfig()
            return try {
                val o = Json.parse(json) as? JsonObject ?: return RootConfig()
                fromJsonObject(o)
            } catch (e: Exception) {
                RootConfig()
            }
        }

        fun fromJsonObject(o: JsonObject): RootConfig {
            val d = RootConfig()
            fun s(k: String, cur: String) = o.getString(k) ?: cur
            fun b(k: String, cur: Boolean) = o.getBoolean(k) ?: cur
            fun i(k: String, cur: Int) = o.getInt(k) ?: cur
            fun l(k: String, cur: Long) = o.getLong(k) ?: cur
            val mods = o.getArray("authorizedModules")?.mapNotNull { (it as? JsonString)?.value }
                ?.filter { id -> RootModule.entries.any { it.id == id } }
                ?: emptyList()
            return RootConfig(
                enabled = b("enabled", d.enabled),
                authorizedModules = mods.toMutableSet(),
                confirmDestructive = b("confirmDestructive", d.confirmDestructive),
                encryptBackups = b("encryptBackups", d.encryptBackups),
                operationLogging = b("operationLogging", d.operationLogging),
                logRetention = i("logRetention", d.logRetention).coerceIn(10, 2000),
                hostsBlockingEnabled = b("hostsBlockingEnabled", d.hostsBlockingEnabled),
                blockedDomains = s("blockedDomains", d.blockedDomains),
                allowedDomains = s("allowedDomains", d.allowedDomains),
                customHostsEntries = s("customHostsEntries", d.customHostsEntries),
                primaryDns = s("primaryDns", d.primaryDns),
                secondaryDns = s("secondaryDns", d.secondaryDns),
                proxyHost = s("proxyHost", d.proxyHost),
                proxyPort = i("proxyPort", d.proxyPort),
                processProfile = s("processProfile", d.processProfile),
                cpuAffinity = s("cpuAffinity", d.cpuAffinity),
                authorizedScriptSha256 = s("authorizedScriptSha256", d.authorizedScriptSha256),
                authorizedScriptPath = s("authorizedScriptPath", d.authorizedScriptPath),
                lastBackupAt = l("lastBackupAt", d.lastBackupAt),
                lastHostsUpdateAt = l("lastHostsUpdateAt", d.lastHostsUpdateAt)
            )
        }
    }
}

// ----------------------------------------------------------------- log entry

/** One auditable record of a root operation attempt. */
data class RootOperationLogEntry(
    val id: String,
    val timestamp: Long,
    val module: String,
    val operation: String,
    val status: RootOpStatus,
    val detail: String = "",
    val durationMs: Long = 0,
    val hasRollback: Boolean = false
) {
    fun toJsonObject(): JsonObject {
        val o = JsonObject()
        o.put("id", JsonString(id))
        o.put("timestamp", JsonNumber(timestamp.toDouble()))
        o.put("module", JsonString(module))
        o.put("operation", JsonString(operation))
        o.put("status", JsonString(status.name))
        o.put("detail", JsonString(detail))
        o.put("durationMs", JsonNumber(durationMs.toDouble()))
        o.put("hasRollback", JsonBoolean(hasRollback))
        return o
    }

    companion object {
        fun fromJsonObject(o: JsonObject): RootOperationLogEntry? {
            val id = o.getString("id") ?: return null
            val status = o.getString("status")?.let {
                runCatching { RootOpStatus.valueOf(it) }.getOrNull()
            } ?: RootOpStatus.FAILED
            return RootOperationLogEntry(
                id = id,
                timestamp = o.getLong("timestamp") ?: 0,
                module = o.getString("module") ?: "",
                operation = o.getString("operation") ?: "",
                status = status,
                detail = o.getString("detail") ?: "",
                durationMs = o.getLong("durationMs") ?: 0,
                hasRollback = o.getBoolean("hasRollback") ?: false
            )
        }
    }
}

// --------------------------------------------------------------- capabilities

/** Raw facts gathered by the Android probe layer; interpreted by the core. */
data class RootProbeData(
    var suBinaryPath: String? = null,
    var suImplementation: SuImplementation = SuImplementation.NONE,
    var rootGranted: Boolean = false,
    var rootDenied: Boolean = false,
    var uidLine: String = "",
    var magiskVersion: String = "",
    var androidVersion: String = "",
    var kernelVersion: String = "",
    var selinuxMode: String = "",          // Enforcing | Permissive | Disabled | ""
    var hostsFileReadable: Boolean = false,
    var hostsFileWritableAsRoot: Boolean = false,
    var systemPartitionWritable: Boolean = false,
    var iptablesAvailable: Boolean = false,
    var nftAvailable: Boolean = false,
    var ip6tablesAvailable: Boolean = false,
    var tasksetAvailable: Boolean = false,
    var reniceAvailable: Boolean = false,
    var getpropAvailable: Boolean = false,
    var setpropAvailable: Boolean = false,
    var serviceCommandAvailable: Boolean = false,
    var cacertsDirReadable: Boolean = false,
    var cacertsCount: Int = 0,
    var magiskServiceDirExists: Boolean = false,
    var initdExists: Boolean = false,
    var probeError: String = ""
)

/** Support report for one module; every module reports independently. */
data class RootModuleReport(
    val module: RootModule,
    val support: ModuleSupport,
    val reason: String = ""
)

/** Full capability snapshot shown on the dashboard. */
data class RootCapabilities(
    val rootAvailable: Boolean,
    val rootGranted: Boolean,
    val implementation: SuImplementation,
    val suPath: String?,
    val magiskVersion: String,
    val androidVersion: String,
    val kernelVersion: String,
    val selinuxMode: String,
    val reports: List<RootModuleReport>,
    val probedAt: Long
) {
    fun report(module: RootModule): RootModuleReport? = reports.firstOrNull { it.module == module }
    val supportedCount: Int get() = reports.count { it.support == ModuleSupport.SUPPORTED }
    val partialCount: Int get() = reports.count { it.support == ModuleSupport.PARTIAL }
}

/** A reversible change kept for rollback (command is registry-built). */
data class RootRollbackRecord(
    val id: String,
    val createdAt: Long,
    val module: String,
    val operation: String,
    /** Registry operation ids to execute, in order, to undo the change. */
    val undoOperations: List<RootUndoStep>,
    val description: String = ""
) {
    fun toJsonObject(): JsonObject {
        val o = JsonObject()
        o.put("id", JsonString(id))
        o.put("createdAt", JsonNumber(createdAt.toDouble()))
        o.put("module", JsonString(module))
        o.put("operation", JsonString(operation))
        o.put("description", JsonString(description))
        o.put(
            "undoOperations",
            JsonArray(undoOperations.map { step ->
                JsonObject()
                    .put("operationId", JsonString(step.operationId))
                    .put("args", JsonArray(step.args.map { JsonString(it) }))
            })
        )
        return o
    }

    companion object {
        fun fromJsonObject(o: JsonObject): RootRollbackRecord? {
            val id = o.getString("id") ?: return null
            val steps = o.getArray("undoOperations")?.mapNotNull { v ->
                val so = v as? JsonObject ?: return@mapNotNull null
                val opId = so.getString("operationId") ?: return@mapNotNull null
                val args = so.getArray("args")?.mapNotNull { (it as? JsonString)?.value } ?: emptyList()
                RootUndoStep(opId, args)
            } ?: emptyList()
            return RootRollbackRecord(
                id = id,
                createdAt = o.getLong("createdAt") ?: 0,
                module = o.getString("module") ?: "",
                operation = o.getString("operation") ?: "",
                undoOperations = steps,
                description = o.getString("description") ?: ""
            )
        }
    }
}

/** One registry undo step: operation id plus pre-validated string arguments. */
data class RootUndoStep(val operationId: String, val args: List<String>)

/** JSON helpers shared by the root stores. */
object RootJson {
    fun stringList(value: JsonValue?): List<String> =
        (value as? JsonArray)?.strings() ?: emptyList()

    fun stringArray(values: List<String>): JsonArray = JsonArray(values.map { JsonString(it) })

    fun optString(o: JsonObject, key: String): String? = o.getString(key)?.takeIf { it.isNotBlank() }

    fun escapeNone(): JsonValue = JsonNull
}
