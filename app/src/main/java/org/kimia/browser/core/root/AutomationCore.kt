package org.kimia.browser.core.root

import org.kimia.browser.core.json.Json
import org.kimia.browser.core.json.JsonArray
import org.kimia.browser.core.json.JsonBoolean
import org.kimia.browser.core.json.JsonNumber
import org.kimia.browser.core.json.JsonObject
import org.kimia.browser.core.json.JsonString

/**
 * Automation rules for the Root Automation Engine.
 *
 * A rule is a *registered operation template* (hosts update, privacy cleanup,
 * backup, network sync) with a schedule and conditions. Rules are evaluated
 * purely here ([isDue]) and executed by the Android layer through the normal
 * command registry — automation can never run anything that the UI could not
 * also run manually, and every execution is logged like a manual one.
 */
object AutomationCore {

    enum class Kind(val id: String, val title: String) {
        HOSTS_UPDATE("hosts_update", "Update hosts blocking list"),
        PRIVACY_CLEANUP("privacy_cleanup", "Automatic privacy cleanup"),
        BACKUP("backup", "Automatic backup"),
        NETWORK_SYNC("network_sync", "Synchronize network rules"),
        SYSTEM_DIAGNOSTICS("diagnostics", "Collect system diagnostics")
    }

    enum class Schedule(val id: String, val title: String, val intervalMs: Long) {
        BOOT("boot", "At boot", -1L),
        DAILY("daily", "Daily", 24L * 3600 * 1000),
        WEEKLY("weekly", "Weekly", 7L * 24 * 3600 * 1000),
        ON_DEMAND("manual", "Manual only", -1L)
    }

    data class Rule(
        var id: String,
        var kind: Kind,
        var enabled: Boolean = true,
        var schedule: Schedule = Schedule.DAILY,
        /** Only run when root is currently granted. */
        var requiresRoot: Boolean = true,
        /** Only run while on Wi-Fi (checked by the Android layer). */
        var wifiOnly: Boolean = false,
        /** Previous run timestamp (0 = never). */
        var lastRunAt: Long = 0,
        /** Last run result text for the history view. */
        var lastResult: String = ""
    ) {
        fun toJsonObject(): JsonObject {
            val o = JsonObject()
            o.put("id", JsonString(id))
            o.put("kind", JsonString(kind.id))
            o.put("enabled", JsonBoolean(enabled))
            o.put("schedule", JsonString(schedule.id))
            o.put("requiresRoot", JsonBoolean(requiresRoot))
            o.put("wifiOnly", JsonBoolean(wifiOnly))
            o.put("lastRunAt", JsonNumber(lastRunAt.toDouble()))
            o.put("lastResult", JsonString(lastResult))
            return o
        }

        companion object {
            fun fromJsonObject(o: JsonObject): Rule? {
                val id = o.getString("id") ?: return null
                val kind = Kind.entries.firstOrNull { it.id == o.getString("kind") } ?: return null
                val schedule = Schedule.entries.firstOrNull { it.id == o.getString("schedule") }
                    ?: Schedule.DAILY
                return Rule(
                    id = id,
                    kind = kind,
                    enabled = o.getBoolean("enabled") ?: true,
                    schedule = schedule,
                    requiresRoot = o.getBoolean("requiresRoot") ?: true,
                    wifiOnly = o.getBoolean("wifiOnly") ?: false,
                    lastRunAt = o.getLong("lastRunAt") ?: 0,
                    lastResult = o.getString("lastResult") ?: ""
                )
            }
        }

        fun toJson(): String = Json.stringify(toJsonObject())
    }

    fun defaultRules(): MutableList<Rule> = mutableListOf(
        Rule(id = "auto-hosts", kind = Kind.HOSTS_UPDATE, enabled = false, schedule = Schedule.WEEKLY),
        Rule(id = "auto-cleanup", kind = Kind.PRIVACY_CLEANUP, enabled = false, schedule = Schedule.DAILY),
        Rule(id = "auto-backup", kind = Kind.BACKUP, enabled = false, schedule = Schedule.WEEKLY),
        Rule(id = "auto-network", kind = Kind.NETWORK_SYNC, enabled = false, schedule = Schedule.BOOT),
        Rule(id = "auto-diagnostics", kind = Kind.SYSTEM_DIAGNOSTICS, enabled = false, schedule = Schedule.ON_DEMAND)
    )

    /**
     * Whether [rule] should run now.
     *
     * @param eventBoot true when evaluated from the BOOT_COMPLETED receiver
     * @param rootGranted whether root is currently available
     * @param onWifi whether the device is on Wi-Fi right now
     */
    fun isDue(
        rule: Rule,
        now: Long,
        eventBoot: Boolean,
        rootGranted: Boolean,
        onWifi: Boolean
    ): Boolean {
        if (!rule.enabled) return false
        if (rule.requiresRoot && !rootGranted) return false
        if (rule.wifiOnly && !onWifi) return false
        return when (rule.schedule) {
            Schedule.BOOT -> eventBoot
            Schedule.ON_DEMAND -> false
            Schedule.DAILY, Schedule.WEEKLY -> {
                if (rule.lastRunAt <= 0L) true
                else now - rule.lastRunAt >= rule.schedule.intervalMs
            }
        }
    }

    /** Next time a timed rule becomes due (or null for boot/manual rules). */
    fun nextDueAt(rule: Rule): Long? {
        if (rule.schedule.intervalMs <= 0) return null
        if (rule.lastRunAt <= 0L) return System.currentTimeMillis()
        return rule.lastRunAt + rule.schedule.intervalMs
    }

    fun serialize(rules: List<Rule>): String =
        Json.stringify(JsonArray(rules.map { it.toJsonObject() }))

    fun deserialize(json: String?): List<Rule> {
        if (json.isNullOrBlank()) return defaultRules()
        return try {
            val arr = Json.parse(json) as? JsonArray ?: return defaultRules()
            val rules = arr.items.mapNotNull { (it as? JsonObject)?.let { o -> Rule.fromJsonObject(o) } }
            if (rules.isEmpty()) defaultRules() else rules
        } catch (e: Exception) {
            defaultRules()
        }
    }
}

/**
 * Process performance profiles. A profile is data only; the Android engine
 * applies it to KIMIA's own process (renice + optional CPU affinity) and
 * refuses to touch unrelated processes.
 */
enum class ProcessProfile(
    val id: String,
    val title: String,
    /** renice target. Higher = lower priority. Never below -5 in this app. */
    val niceValue: Int,
    /** Human description of the affinity applied together with this profile. */
    val affinityHint: String
) {
    POWER_SAVE("power_save", "Power save", 10, ""),
    BALANCED("balanced", "Balanced", 0, ""),
    PERFORMANCE("performance", "Performance", -5, "0-3"),
    CUSTOM("custom", "Custom", 0, "");

    companion object {
        fun byId(id: String): ProcessProfile = entries.firstOrNull { it.id == id } ?: BALANCED

        /** Converts an affinity spec ("0-3", "0,2") to a taskset bitmask. */
        fun affinityMask(spec: String): Long? {
            if (!RootValidator.isValidCpuAffinity(spec)) return null
            var mask = 0L
            spec.split(',').forEach { part ->
                val p = part.trim()
                if ('-' in p) {
                    val (a, b) = p.split('-')
                    for (cpu in a.toInt()..b.toInt()) mask = mask or (1L shl cpu)
                } else {
                    mask = mask or (1L shl p.toInt())
                }
            }
            return if (mask == 0L) null else mask
        }

        fun maskHex(mask: Long): String = "0x" + mask.toString(16)
    }
}
