package org.kimia.browser.data.prefs

import android.content.Context

/**
 * Persists the user's site-trust decisions: exact hosts approved with
 * "always allow" and hosts the user blocked at a trust prompt.
 *
 * Synchronous SharedPreferences on purpose: navigation callbacks must
 * produce a verdict on the main thread without suspending. Multiple
 * instances over the same file stay consistent because
 * SharedPreferences caches are per-process.
 */
class SiteTrustStore(context: Context) {

    private val prefs = context.applicationContext
        .getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    fun allowedHosts(): Set<String> =
        prefs.getStringSet(KEY_ALLOWED, emptySet()) ?: emptySet()

    fun deniedHosts(): Set<String> =
        prefs.getStringSet(KEY_DENIED, emptySet()) ?: emptySet()

    /** Records an "always allow" decision for [host] (exact host). */
    fun allow(host: String) {
        val h = normalize(host)
        prefs.edit()
            .putStringSet(KEY_ALLOWED, allowedHosts() + h)
            .putStringSet(KEY_DENIED, deniedHosts() - h)
            .apply()
    }

    /** Records a block decision for [host] (exact host). */
    fun deny(host: String) {
        val h = normalize(host)
        prefs.edit()
            .putStringSet(KEY_DENIED, deniedHosts() + h)
            .putStringSet(KEY_ALLOWED, allowedHosts() - h)
            .apply()
    }

    /** Removes [host] from both lists (back to "ask the user"). */
    fun forget(host: String) {
        val h = normalize(host)
        prefs.edit()
            .putStringSet(KEY_ALLOWED, allowedHosts() - h)
            .putStringSet(KEY_DENIED, deniedHosts() - h)
            .apply()
    }

    private fun normalize(host: String): String =
        host.trim().trimEnd('.').lowercase()

    companion object {
        private const val PREFS_NAME = "kimia_site_trust"
        private const val KEY_ALLOWED = "allowed_hosts"
        private const val KEY_DENIED = "denied_hosts"
    }
}
