package org.kimia.browser.core.blocker

import org.kimia.browser.core.url.UrlUtils

/**
 * Lightweight ad/tracker blocking using WebView's supported interception
 * mechanism (`WebViewClient.shouldInterceptRequest`).
 *
 * Limitations (documented in the app and README):
 *  - Matching is host / URL-token based; there is no full cosmetic-filtering or
 *    scriptlet engine like a desktop browser blocker.
 *  - Requests are intercepted only inside WebViews we control; this is NOT a
 *    VPN-level or proxy-level filter and cannot see other apps' traffic.
 *  - Encrypted traffic is never intercepted outside WebView APIs.
 */
class BlockerEngine(
    @Volatile var adsEnabled: Boolean = true,
    @Volatile var trackersEnabled: Boolean = true,
    @Volatile var customRulesEnabled: Boolean = true
) {

    /**
     * Guards every mutable collection/counter below. `decide()` is called
     * from Chromium's background threads via shouldInterceptRequest while
     * the UI thread mutates rules/stats — unsynchronized HashMap/HashSet
     * access here previously risked ConcurrentModificationException and
     * corrupted counts. All public methods synchronize on [lock] (reentrant,
     * so the web layer may also wrap configure+decide atomically).
     */
    private val lock = Any()
    enum class Decision { ALLOW, BLOCK_AD, BLOCK_TRACKER, BLOCK_CUSTOM }

    data class Result(val decision: Decision, val matchedPattern: String? = null) {
        val blocked: Boolean get() = decision != Decision.ALLOW
    }

    // Exact / suffix host sets, lowercased.
    private val adHosts = HashSet<String>()
    private val trackerHosts = HashSet<String>()
    private val customDomainRules = HashSet<String>()
    private val customTokenRules = mutableListOf<String>()
    private val allowHosts = HashSet<String>() // global + per-site allowlist hosts

    /** Per-site allowlist: page hosts where blocking is disabled. */
    private val siteAllowlist = HashSet<String>()

    var totalBlocked: Long = 0
        get() = synchronized(lock) { field }
        private set(value) { synchronized(lock) { field = value } }
    var blockedToday: Long = 0
        get() = synchronized(lock) { field }
        private set(value) { synchronized(lock) { field = value } }
    private var todayKey: String = todayKey()
    private val perHost = HashMap<String, Long>()

    init {
        adHosts.addAll(DEFAULT_AD_HOSTS)
        trackerHosts.addAll(DEFAULT_TRACKER_HOSTS)
    }

    fun setGlobalAllowlist(hosts: Collection<String>) = synchronized(lock) {
        allowHosts.clear()
        allowHosts.addAll(hosts.map { it.trim().lowercase() }.filter { it.isNotEmpty() })
    }

    fun setSiteAllowlisted(pageHost: String, allowlisted: Boolean) = synchronized(lock) {
        val h = pageHost.lowercase()
        if (allowlisted) siteAllowlist.add(h) else siteAllowlist.remove(h)
    }

    fun isSiteAllowlisted(pageHost: String): Boolean = synchronized(lock) {
        pageHost.lowercase() in siteAllowlist
    }

    fun addCustomRule(domain: String) = synchronized(lock) {
        val d = domain.trim().lowercase().removePrefix("||").substringBefore('^').substringBefore('/')
        if (d.isNotEmpty()) customDomainRules.add(d)
    }

    fun addCustomTokenRule(token: String) = synchronized(lock) {
        val t = token.trim().lowercase()
        if (t.isNotEmpty() && t !in customTokenRules) customTokenRules.add(t)
    }

    fun removeCustomRule(domain: String) = synchronized(lock) {
        customDomainRules.remove(domain.trim().lowercase())
    }
    fun customRules(): Set<String> = synchronized(lock) { customDomainRules.toSet() }
    fun customTokenRules(): List<String> = synchronized(lock) { customTokenRules.toList() }

    /** Loads rules from an EasyList-style text body. Returns number of rules added. */
    fun loadFilterList(listName: String, body: String): Int = synchronized(lock) {
        var added = 0
        for (raw in body.lineSequence()) {
            val line = raw.trim()
            if (line.isEmpty() || line.startsWith("!") || line.startsWith("[Adblock")) continue
            if (line.startsWith("@@")) {
                // Exception rule: allowlist the domain part.
                val domain = line.substring(2).removePrefix("||").substringBefore('^').substringBefore('/').substringBefore('$')
                if (domain.isNotBlank()) { allowHosts.add(domain.lowercase()); added++ }
                continue
            }
            if (line.startsWith("||")) {
                val domain = line.substring(2).substringBefore('^').substringBefore('/').substringBefore('$')
                if (domain.isNotBlank() && !domain.contains('*')) { customDomainRules.add(domain.lowercase()); added++ }
                continue
            }
            // Plain host line (hosts-file style) or URL token.
            if (line.matches(Regex("""^[\w.-]+\.[a-z]{2,}$"""))) {
                customDomainRules.add(line.lowercase()); added++
            } else if (line.contains('.') && !line.contains(' ')) {
                val token = line.substringBefore('$').lowercase()
                if (token.isNotEmpty()) { customTokenRules.add(token); added++ }
            }
        }
        return added
    }

    fun decide(requestUrl: String, pageUrl: String): Result = synchronized(lock) {
        val host = UrlUtils.hostOf(requestUrl) ?: return Result(Decision.ALLOW)
        val pageHost = UrlUtils.hostOf(pageUrl) ?: ""

        if (hostMatchesAny(host, allowHosts) || hostMatchesAny(pageHost, allowHosts) ||
            hostMatchesAny(pageHost, siteAllowlist)
        ) return Result(Decision.ALLOW)

        if (customRulesEnabled) {
            if (hostMatchesAny(host, customDomainRules)) return record(Decision.BLOCK_CUSTOM, host, host)
            val lowerUrl = requestUrl.lowercase()
            for (token in customTokenRules) {
                if (lowerUrl.contains(token)) return record(Decision.BLOCK_CUSTOM, token, host)
            }
        }
        if (adsEnabled && hostMatchesAny(host, adHosts)) return record(Decision.BLOCK_AD, host, host)
        if (trackersEnabled && hostMatchesAny(host, trackerHosts)) return record(Decision.BLOCK_TRACKER, host, host)
        return Result(Decision.ALLOW)
    }

    private fun record(decision: Decision, pattern: String, host: String): Result {
        totalBlocked++
        val key = todayKey()
        if (key != todayKey) { todayKey = key; blockedToday = 0 }
        blockedToday++
        perHost[host] = (perHost[host] ?: 0L) + 1
        return Result(decision, pattern)
    }

    fun topBlockedHosts(limit: Int = 10): List<Pair<String, Long>> = synchronized(lock) {
        perHost.entries.sortedByDescending { it.value }.take(limit).map { it.key to it.value }
    }

    fun exportPerHostCounts(): String = synchronized(lock) {
        perHost.entries.joinToString(",") { "${it.key}=${it.value}" }
    }

    fun importPerHostCounts(serialized: String, total: Long, today: Long) = synchronized(lock) {
        totalBlocked = total
        blockedToday = today
        todayKey = todayKey()
        perHost.clear()
        if (serialized.isBlank()) return
        serialized.split(',').forEach { part ->
            val kv = part.split('=')
            if (kv.size == 2) kv[1].toLongOrNull()?.let { perHost[kv[0]] = it }
        }
    }

    fun resetStats() = synchronized(lock) {
        totalBlocked = 0; blockedToday = 0; perHost.clear(); todayKey = todayKey()
    }

    /** Test/maintenance helper: how many rules of each kind are loaded. */
    fun ruleCounts(): Triple<Int, Int, Int> = synchronized(lock) {
        Triple(adHosts.size, trackerHosts.size, customDomainRules.size)
    }

    private fun hostMatchesAny(host: String, set: Set<String>): Boolean {
        if (host.isBlank() || set.isEmpty()) return false
        if (host in set) return true
        // Subdomain match: any parent suffix in the set.
        var h = host
        while (true) {
            val dot = h.indexOf('.')
            if (dot < 0) return false
            h = h.substring(dot + 1)
            if (h in set) return true
        }
    }

    private fun todayKey(): String {
        val cal = java.util.Calendar.getInstance()
        return "%04d-%02d-%02d".format(cal.get(java.util.Calendar.YEAR), cal.get(java.util.Calendar.MONTH) + 1, cal.get(java.util.Calendar.DAY_OF_MONTH))
    }

    companion object {
        /** Curated built-in ad domains (kept small; the full lists are user-updatable). */
        val DEFAULT_AD_HOSTS: Set<String> = setOf(
            "doubleclick.net", "googlesyndication.com", "googleadservices.com", "adsystem.amazon.com",
            "amazon-adsystem.com", "ads.yahoo.com", "adservice.google.com", "pagead2.googlesyndication.com",
            "adservice.google.co.uk", "static.doubleclick.net", "tpc.googlesyndication.com",
            "adnxs.com", "rubiconproject.com", "openx.net", "pubmatic.com", "casalemedia.com",
            "criteo.com", "taboola.com", "outbrain.com", "smartadserver.com", "yieldmo.com",
            "adsrvr.org", "adcolony.com", "vungle.com", "unityads.unity3d.com", "ironsrc.com",
            "popcash.net", "popads.net", "propellerads.com", "exoclick.com", "juicyads.com",
            "trafficjunky.net", "adcash.com", "hilltopads.com", "mgid.com", "revcontent.com",
            "content.ad", "adsafeprotected.com", "adtechus.com", "advertising.com", "atdmt.com",
            "baiduads.com", "cpro.k.a.b", "smaato.net", "teads.tv", "improvedigital.com",
            "sharethrough.com", "sovrn.com", "triplelift.com", "xandr.com", "smartclip.net"
        )

        /** Curated built-in tracker/analytics domains. */
        val DEFAULT_TRACKER_HOSTS: Set<String> = setOf(
            "google-analytics.com", "www.google-analytics.com", "googletagmanager.com",
            "www.googletagmanager.com", "analytics.google.com", "connect.facebook.net",
            "www.facebook.com", "graph.facebook.com", "bat.bing.com", "bat.bing.net",
            "clarity.ms", "hotjar.com", "static.hotjar.com", "mixpanel.com", "api.mixpanel.com",
            "amplitude.com", "api.amplitude.com", "segment.io", "api.segment.io", "cdn.segment.com",
            "heap.io", "mouseflow.com", "fullstory.com", "smartlook.com", "pendo.io",
            "cdn.pendo.io", "intercom.io", "widget.intercom.io", "crisp.chat", "client.crisp.chat",
            "scorecardresearch.com", "quantserve.com", "quantcast.com", "bing.com",
            "ads.twitter.com", "analytics.twitter.com", "platform.twitter.com", "snowplowanalytics.com",
            "tealiumiq.com", "demdex.net", "omtrdc.net", "2mdn.net", "adobedtm.com",
            "trkn.us", "mathtag.com", "everesttech.net", "bluekai.com", "krxd.net",
            "agkn.com", "bidswitch.net", "casalemedia.com", "contextweb.com", "lijit.com",
            "rubiconproject.com", "adsafeprotected.com", "moatads.com", "ias.com", "integralads.com",
            "doubleverify.com", "brandshield.com", "thetradedesk.com", "match.adsrvr.org",
            "adsrvr.org", "w55c.net", "tapad.com", "id5-sync.com"
        )
    }
}
