package org.kimia.browser.root

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.SystemClock
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import org.kimia.browser.KimiaApplication
import org.kimia.browser.core.root.AutomationCore

/**
 * Schedules timed automation rules with inexact alarms.
 *
 * Deliberately no WorkManager and no persistent service: alarms are cheap,
 * survive reboot (together with [RootBootReceiver]), and each rule can be
 * enabled/disabled independently. Execution itself goes through the same
 * gated [RootEngine] operations as manual taps — automation cannot do
 * anything the user could not press themselves.
 */
class RootAutomationScheduler(private val context: Context) {

    private val alarmManager = context.getSystemService(AlarmManager::class.java)

    suspend fun scheduleAll() {
        val app = KimiaApplication.from(context)
        val cfg = app.rootEngine.config()
        if (!cfg.enabled) return
        val rules = app.rootEngine.configStore.automationRules()
        rules.forEach { rule ->
            if (!rule.enabled) return@forEach
            val next = AutomationCore.nextDueAt(rule) ?: return@forEach
            scheduleRule(rule.id, next)
        }
    }

    fun scheduleRule(ruleId: String, triggerAtEpochMs: Long) {
        val am = alarmManager ?: return
        val delay = (triggerAtEpochMs - System.currentTimeMillis()).coerceAtLeast(60_000L)
        val trigger = SystemClock.elapsedRealtime() + delay
        val intent = Intent(context, RootAlarmReceiver::class.java).apply {
            action = ACTION_AUTOMATION
            putExtra(EXTRA_RULE_ID, ruleId)
        }
        val pi = PendingIntent.getBroadcast(
            context, ruleId.hashCode(), intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        runCatching {
            am.setAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, trigger, pi)
        }
    }

    fun cancelAll() {
        val am = alarmManager ?: return
        runCatching {
            val rules = AutomationCore.defaultRules()
            rules.forEach { rule ->
                val intent = Intent(context, RootAlarmReceiver::class.java).apply {
                    action = ACTION_AUTOMATION
                    putExtra(EXTRA_RULE_ID, rule.id)
                }
                val pi = PendingIntent.getBroadcast(
                    context, rule.id.hashCode(), intent,
                    PendingIntent.FLAG_NO_CREATE or PendingIntent.FLAG_IMMUTABLE
                )
                if (pi != null) {
                    am.cancel(pi)
                    pi.cancel()
                }
            }
        }
    }

    companion object {
        const val ACTION_AUTOMATION = "org.kimia.browser.action.ROOT_AUTOMATION"
        const val EXTRA_RULE_ID = "rule_id"
    }
}

/** Fires for one scheduled rule; runs due rules then reschedules. */
class RootAlarmReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        val pending = goAsync()
        CoroutineScope(SupervisorJob() + Dispatchers.IO).launch {
            try {
                val app = KimiaApplication.from(context)
                app.rootEngine.runDueAutomation(eventBoot = false)
            } catch (_: Exception) {
            } finally {
                pending.finish()
            }
        }
    }
}

/**
 * Boot-time entry point. The receiver itself takes no commands and no
 * extras from the sender — it only (a) reschedules timed rules and
 * (b) lets the engine evaluate boot-scheduled rules, all behind the same
 * config/authorization/root gates as manual execution.
 */
class RootBootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        if (intent?.action != Intent.ACTION_BOOT_COMPLETED &&
            intent?.action != "android.intent.action.QUICKBOOT_POWERON"
        ) {
            return
        }
        val pending = goAsync()
        CoroutineScope(SupervisorJob() + Dispatchers.IO).launch {
            try {
                val app = KimiaApplication.from(context)
                val engine = app.rootEngine
                engine.configStore.config().let { cfg ->
                    if (cfg.enabled) {
                        RootAutomationScheduler(context).scheduleAll()
                        engine.runDueAutomation(eventBoot = true)
                    }
                }
            } catch (_: Exception) {
            } finally {
                pending.finish()
            }
        }
    }
}

