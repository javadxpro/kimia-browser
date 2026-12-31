package org.kimia.browser.core.root

/**
 * Network rule planning: per-domain policies, firewall rule generation and
 * DNS/proxy plans.
 *
 * This layer only *plans* (pure functions returning validated registry
 * argument lists). Execution happens in the Android engine, which resolves
 * domains to IPs, picks the available firewall binary and records rollback
 * steps. Keeping planning/Android operations separate makes the destructive
 * parts reviewable and unit-testable.
 */
object NetworkRules {

    enum class DomainAction { BLOCK, ALLOW }

    /** Per-domain network policy, keyed by normalized domain. */
    data class DomainPolicy(
        val domain: String,
        val action: DomainAction,
        val reason: String = ""
    )

    /**
     * Validates and normalizes a policy map. Later entries win; invalid
     * domains are dropped and reported via [dropped].
     */
    fun normalizePolicies(
        raw: List<DomainPolicy>
    ): Pair<Map<String, DomainPolicy>, List<String>> {
        val out = LinkedHashMap<String, DomainPolicy>()
        val dropped = mutableListOf<String>()
        raw.forEach { p ->
            val normalized = RootValidator.normalizeDomain(p.domain)
            if (normalized == null) {
                dropped.add(p.domain)
            } else {
                out[normalized] = p.copy(domain = normalized)
            }
        }
        return out to dropped
    }

    /**
     * One firewall rule to add (or remove). [binary] is chosen by the engine
     * from probe results; [port] is "" for all ports.
     */
    data class FirewallRule(
        val binary: String,
        val ip: String,
        val protocol: String = "tcp",
        val port: String = ""
    ) {
        fun args(): List<String> =
            if (port.isEmpty()) listOf(binary, ip, protocol) else listOf(binary, ip, protocol, port)

        fun describe(): String =
            "block $ip/$protocol" + if (port.isEmpty()) "" else ":$port"
    }

    /** Validates a firewall rule request; returns null with no side effects. */
    fun validateRule(binary: String, ip: String, protocol: String, port: String): FirewallRule? {
        if (binary !in setOf("iptables", "ip6tables", "xtables-nft-multi")) return null
        if (!RootValidator.isValidIp(ip)) return null
        if (!RootValidator.isValidProtocol(protocol)) return null
        if (port.isNotEmpty() && !RootValidator.isValidPortOrRange(port)) return null
        return FirewallRule(binary, ip, protocol.lowercase(), port.trim())
    }

    /**
     * Expands the IPs resolved for one domain into firewall rules. IPv4
     * addresses use iptables, IPv6 use ip6tables; if the matching binary is
     * unavailable the rule is skipped and reported in [skipped].
     */
    fun firewallRulesForDomain(
        ips: Collection<String>,
        protocol: String,
        port: String,
        iptablesAvailable: Boolean,
        ip6tablesAvailable: Boolean
    ): Pair<List<FirewallRule>, List<String>> {
        val rules = mutableListOf<FirewallRule>()
        val skipped = mutableListOf<String>()
        ips.forEach { ip ->
            val binary = when {
                RootValidator.isValidIpv4(ip) && iptablesAvailable -> "iptables"
                RootValidator.isValidIpv6(ip) && ip6tablesAvailable -> "ip6tables"
                else -> null
            }
            val rule = binary?.let { validateRule(it, ip, protocol, port) }
            if (rule != null) rules.add(rule) else skipped.add(ip)
        }
        return rules to skipped
    }

    // ------------------------------------------------------------ DNS plans

    /** A DNS redirection plan: which properties change, to what. */
    data class DnsPlan(val assignments: List<Pair<String, String>>) {
        val isEmpty: Boolean get() = assignments.isEmpty()
    }

    fun dnsPlan(primary: String, secondary: String): DnsPlan? {
        val out = mutableListOf<Pair<String, String>>()
        val p = primary.trim()
        val s = secondary.trim()
        if (p.isNotEmpty()) {
            if (!RootValidator.isValidDnsServer(p)) return null
            out.add("net.dns1" to p)
        }
        if (s.isNotEmpty()) {
            if (!RootValidator.isValidDnsServer(s)) return null
            out.add("net.dns2" to s)
        }
        return DnsPlan(out)
    }

    // ---------------------------------------------------------- proxy plans

    data class ProxyPlan(val host: String, val port: Int) {
        fun args(): List<String> = listOf(host, port.toString())
    }

    fun proxyPlan(host: String, port: Int): ProxyPlan? {
        val h = host.trim()
        if (h.isEmpty()) return null
        if (!RootValidator.isValidProxyHost(h)) return null
        if (port !in 1..65535) return null
        return ProxyPlan(h, port)
    }

    // ------------------------------------------------------- IP/port blocks

    data class IpBlock(
        val ip: String,
        val protocol: String = "tcp",
        val port: String = ""
    )

    fun validateIpBlock(ip: String, protocol: String, port: String): IpBlock? {
        if (!RootValidator.isValidIp(ip)) return null
        if (!RootValidator.isValidProtocol(protocol)) return null
        if (port.isNotEmpty() && !RootValidator.isValidPortOrRange(port)) return null
        return IpBlock(ip.trim(), protocol.lowercase(), port.trim())
    }

    /** Parses `ip[:port][/proto]` lines for bulk IP blocking. */
    fun parseIpBlocks(text: String): Pair<List<IpBlock>, List<String>> {
        val valid = mutableListOf<IpBlock>()
        val invalid = mutableListOf<String>()
        text.lineSequence().forEach { raw ->
            val line = raw.substringBefore('#').trim()
            if (line.isEmpty()) return@forEach
            val main = line.substringBefore('/')
            val proto = line.substringAfter('/', "tcp").trim().lowercase()
            val ip = main.substringBefore(':').trim()
            val port = if (':' in main) main.substringAfter(':').trim() else ""
            val block = validateIpBlock(ip, proto, port)
            if (block != null) valid.add(block) else invalid.add(line)
        }
        return valid to invalid
    }
}
