package org.kimia.browser.core.history

import org.kimia.browser.core.model.HistoryEntry
import java.util.Calendar
import java.util.TimeZone

/**
 * History grouping, statistics and time-range helpers.
 */
object HistoryStats {

    enum class TimeBucket { TODAY, YESTERDAY, THIS_WEEK, THIS_MONTH, OLDER }

    data class DayGroup(val label: String, val entries: List<HistoryEntry>)

    fun bucketOf(timestamp: Long, now: Long = System.currentTimeMillis()): TimeBucket {
        val cal = Calendar.getInstance()
        val nowCal = Calendar.getInstance().apply { timeInMillis = now }
        cal.timeInMillis = timestamp
        return when {
            sameDay(cal, nowCal) -> TimeBucket.TODAY
            sameDay(cal, nowCal.apply { add(Calendar.DAY_OF_YEAR, -1) }) -> TimeBucket.YESTERDAY
            timestamp >= startOfWeek(now) -> TimeBucket.THIS_WEEK
            timestamp >= startOfMonth(now) -> TimeBucket.THIS_MONTH
            else -> TimeBucket.OLDER
        }
    }

    /** Groups entries into labelled day buckets, newest first. */
    fun groupByDay(entries: List<HistoryEntry>, now: Long = System.currentTimeMillis()): List<DayGroup> {
        val sorted = entries.sortedByDescending { it.visitTime }
        val groups = LinkedHashMap<String, MutableList<HistoryEntry>>()
        for (entry in sorted) {
            val label = dayLabel(entry.visitTime, now)
            groups.getOrPut(label) { mutableListOf() }.add(entry)
        }
        return groups.map { DayGroup(it.key, it.value) }
    }

    fun dayLabel(timestamp: Long, now: Long = System.currentTimeMillis()): String {
        val cal = Calendar.getInstance().apply { timeInMillis = timestamp }
        val nowCal = Calendar.getInstance().apply { timeInMillis = now }
        return when {
            sameDay(cal, nowCal) -> "Today"
            sameDay(cal, Calendar.getInstance().apply { timeInMillis = now; add(Calendar.DAY_OF_YEAR, -1) }) -> "Yesterday"
            else -> {
                val year = cal.get(Calendar.YEAR)
                val month = cal.get(Calendar.MONTH) + 1
                val day = cal.get(Calendar.DAY_OF_MONTH)
                "%04d-%02d-%02d".format(year, month, day)
            }
        }
    }

    /** Aggregate statistics shown in the history screen. */
    data class Stats(
        val totalEntries: Int,
        val totalVisits: Long,
        val uniqueSites: Int,
        val mostVisited: List<HistoryEntry>,
        val oldestEntry: Long?,
        val newestEntry: Long?
    )

    fun compute(entries: List<HistoryEntry>): Stats {
        if (entries.isEmpty()) return Stats(0, 0L, 0, emptyList(), null, null)
        val totalVisits = entries.sumOf { it.visitCount.toLong() }
        val uniqueSites = entries.mapNotNull { org.kimia.browser.core.url.UrlUtils.hostOf(it.url) }.toSet().size
        val mostVisited = entries.sortedByDescending { it.visitCount }.take(5)
        return Stats(
            totalEntries = entries.size,
            totalVisits = totalVisits,
            uniqueSites = uniqueSites,
            mostVisited = mostVisited,
            oldestEntry = entries.minOf { it.visitTime },
            newestEntry = entries.maxOf { it.visitTime }
        )
    }

    /** Cutoff timestamp for "clear history older than X". */
    fun cutoffFor(range: ClearRange, now: Long = System.currentTimeMillis()): Long {
        val cal = Calendar.getInstance().apply { timeInMillis = now }
        return when (range) {
            ClearRange.LAST_HOUR -> now - 60L * 60 * 1000
            ClearRange.TODAY -> startOfDay(now)
            ClearRange.LAST_7_DAYS -> now - 7L * 24 * 60 * 60 * 1000
            ClearRange.LAST_4_WEEKS -> now - 28L * 24 * 60 * 60 * 1000
            ClearRange.ALL -> 0L
        }
    }

    enum class ClearRange { LAST_HOUR, TODAY, LAST_7_DAYS, LAST_4_WEEKS, ALL }

    fun startOfDay(timestamp: Long): Long {
        val cal = Calendar.getInstance().apply { timeInMillis = timestamp; set(Calendar.HOUR_OF_DAY, 0); set(Calendar.MINUTE, 0); set(Calendar.SECOND, 0); set(Calendar.MILLISECOND, 0) }
        return cal.timeInMillis
    }

    fun startOfWeek(timestamp: Long): Long {
        val cal = Calendar.getInstance().apply {
            timeInMillis = timestamp
            set(Calendar.DAY_OF_WEEK, Calendar.MONDAY)
            set(Calendar.HOUR_OF_DAY, 0); set(Calendar.MINUTE, 0); set(Calendar.SECOND, 0); set(Calendar.MILLISECOND, 0)
        }
        return cal.timeInMillis
    }

    fun startOfMonth(timestamp: Long): Long {
        val cal = Calendar.getInstance().apply {
            timeInMillis = timestamp
            set(Calendar.DAY_OF_MONTH, 1)
            set(Calendar.HOUR_OF_DAY, 0); set(Calendar.MINUTE, 0); set(Calendar.SECOND, 0); set(Calendar.MILLISECOND, 0)
        }
        return cal.timeInMillis
    }

    private fun sameDay(a: Calendar, b: Calendar): Boolean =
        a.get(Calendar.YEAR) == b.get(Calendar.YEAR) &&
            a.get(Calendar.DAY_OF_YEAR) == b.get(Calendar.DAY_OF_YEAR) &&
            a.timeZone == b.timeZone

    /** Formats a byte count for display. */
    fun formatBytes(bytes: Long): String {
        if (bytes < 0) return "Unknown size"
        if (bytes < 1024) return "$bytes B"
        val units = arrayOf("KB", "MB", "GB", "TB")
        var value = bytes.toDouble()
        var unit = -1
        while (value >= 1024 && unit < units.size - 1) {
            value /= 1024
            unit++
        }
        return "%.1f %s".format(value, units[unit])
    }

    /** Formats a duration in milliseconds for display. */
    fun formatDuration(millis: Long): String {
        val seconds = millis / 1000
        return when {
            seconds < 60 -> "$seconds s"
            seconds < 3600 -> "${seconds / 60} min"
            seconds < 86400 -> "${seconds / 3600} h"
            else -> "${seconds / 86400} d"
        }
    }

    fun timeZone(): TimeZone = TimeZone.getDefault()
}
