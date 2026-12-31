package org.kimia.browser.tests

import org.kimia.browser.core.root.AutomationCore
import org.kimia.browser.core.root.CertificateCore
import org.kimia.browser.core.root.CompatibilityCore
import org.kimia.browser.core.root.HostsEngine
import org.kimia.browser.core.root.ModuleSupport
import org.kimia.browser.core.root.NetworkRules
import org.kimia.browser.core.root.ProcessProfile
import org.kimia.browser.core.root.RootBackupCore
import org.kimia.browser.core.root.RootCommands
import org.kimia.browser.core.root.RootConfig
import org.kimia.browser.core.root.RootCrypto
import org.kimia.browser.core.root.RootModule
import org.kimia.browser.core.root.RootOpIds
import org.kimia.browser.core.root.RootOperationLogEntry
import org.kimia.browser.core.root.RootOpStatus
import org.kimia.browser.core.root.RootProbeData
import org.kimia.browser.core.root.RootRollbackRecord
import org.kimia.browser.core.root.RootUndoStep
import org.kimia.browser.core.root.RootValidator
import org.kimia.browser.core.root.SuImplementation

private var passed = 0
private var failed = 0

private fun check(name: String, condition: Boolean) {
    if (condition) { passed++; println("PASS  $name") }
    else { failed++; println("FAIL  $name") }
}

private fun <T> checkEq(name: String, actual: T, expected: T) {
    check("$name (expected=$expected actual=$actual)", actual == expected)
}

private const val TEST_CERT_PEM = """-----BEGIN CERTIFICATE-----
MIIDRTCCAi2gAwIBAgIUKdHoHOGibD92AC8JqP6wfmbG1vEwDQYJKoZIhvcNAQEL
BQAwMjEbMBkGA1UEAwwSS0lNSUEgUm9vdCBUZXN0IENBMRMwEQYDVQQKDApLSU1J
QSBUZXN0MB4XDTI2MTIzMTA3MTk1OVoXDTM2MTIyODA3MTk1OVowMjEbMBkGA1UE
AwwSS0lNSUEgUm9vdCBUZXN0IENBMRMwEQYDVQQKDApLSU1JQSBUZXN0MIIBIjAN
BgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAnv/IBKzba94kSmgq9QadjrS82lC3
Ev7UoclWTR47DB0G1w7EB30ZXcLF7G8yj1ulRjUVGZDy5NjIwVxNDvXXs33XWh29
6FsTMADQNgaJog2ABiHe/Sn0jpVVJ9h82YUX3H3fMUqKqYNykNli6Qnu1Jpb4QrA
ehDUZVrRl/wsdtPKtW7Q4aAXWo0/ognO5GqYrexFnly0mYFeCi/3VEPJgxS4ALjc
6f7jJmNvz4mo7qcIDUVNs3OGp18zb0VfdmraOsTu+UacNLiznOjnWFjZwDO+TfCp
pBcJD49jyCoTUKYb/3lqVRMB7oizPTVgoHGEQOJMGcpsvs/G3LsU0op9HwIDAQAB
o1MwUTAdBgNVHQ4EFgQUdSVKn9Cc/h0sTdfPUMHvUnWvypMwHwYDVR0jBBgwFoAU
dSVKn9Cc/h0sTdfPUMHvUnWvypMwDwYDVR0TAQH/BAUwAwEB/zANBgkqhkiG9w0B
AQsFAAOCAQEAWtEsuV5hQ+PLwIuwGsYcGBC0LT1skExD5Hsiinzhd1ZYzxtqUUkB
y/XJVCW4sUEIsJx2i0B3jbKrQ3MrZ1fE2ayHWlA6G9exJBP/7y7/lD6TJ7sY37tj
v+VFImsuARaLfSpMe/i47nm5bquRKGqEQY+0Yo3Yr2okAdCeWc4Sa/XprDJkwV4U
V89nh7WrneWxaygeS7jFVGFY21IP2RmDy2XMIvNVCFjqSk4NMQkkhSMmO++cPW0C
+NtcAW22knm0dqb6+x143tGX2FhghKdXHKfMwQuYEEMl2mJ/jznU4EALxYBPS1I7
HISRQxJYQkkdc+NzPRlIeqGbjx1cdjebgQ==
-----END CERTIFICATE-----
"""

fun main() {
    validatorTests()
    commandRegistryTests()
    hostsEngineTests()
    networkRulesTests()
    certificateTests()
    backupCoreTests()
    automationTests()
    compatibilityTests()
    configTests()

    println()
    println("=== ${passed + failed} tests: $passed passed, $failed failed ===")
    if (failed > 0) kotlin.system.exitProcess(1)
}

private fun validatorTests() {
    // domains
    check("domain valid", RootValidator.isValidDomain("ads.example.com"))
    check("domain single label", RootValidator.isValidDomain("localhost"))
    check("domain rejects semicolon injection", !RootValidator.isValidDomain("a.com;id"))
    check("domain rejects dollar", !RootValidator.isValidDomain("a\$b.com"))
    check("domain rejects underscore", !RootValidator.isValidDomain("my_host.local"))
    check("domain rejects leading hyphen label", !RootValidator.isValidDomain("-bad.com"))
    check("domain rejects trailing dot label empty", !RootValidator.isValidDomain("a..com"))
    check("domain rejects slash", !RootValidator.isValidDomain("a.com/x"))
    checkEq("domain normalize wildcard", RootValidator.normalizeDomain("*.Example.COM."), "example.com")
    checkEq("domain normalize invalid", RootValidator.normalizeDomain("not a domain!!"), null)

    // IPs
    check("ipv4 ok", RootValidator.isValidIpv4("8.8.8.8"))
    check("ipv4 999 rejected", !RootValidator.isValidIpv4("999.1.1.1"))
    check("ipv4 leading zero rejected", !RootValidator.isValidIpv4("08.8.8.8"))
    check("ipv4 short rejected", !RootValidator.isValidIpv4("8.8.8"))
    check("ipv6 loopback", RootValidator.isValidIpv6("::1"))
    check("ipv6 fe00", RootValidator.isValidIpv6("fe00::1"))
    check("ipv6 full", RootValidator.isValidIpv6("2001:0db8:85a3:0000:0000:8a2e:0370:7334"))
    check("ipv6 triple colon rejected", !RootValidator.isValidIpv6(":::"))
    check("ipv6 single colon rejected", !RootValidator.isValidIpv6("fe00:1"))

    // ports
    check("port ok", RootValidator.isValidPort("8080"))
    check("port 0 rejected", !RootValidator.isValidPort("0"))
    check("port range ok", RootValidator.isValidPortOrRange("8000:8080"))
    check("port range reversed rejected", !RootValidator.isValidPortOrRange("8080:8000"))
    check("port injection rejected", !RootValidator.isValidPortOrRange("80;id"))

    // properties
    check("prop name ok", RootValidator.isValidPropertyName("net.dns1"))
    check("prop name rejects space", !RootValidator.isValidPropertyName("net dns"))
    check("prop allowlisted", RootValidator.isModifiableProperty("net.dns1"))
    check("prop not allowlisted", !RootValidator.isModifiableProperty("ro.debuggable"))
    check("prop value newline rejected", !RootValidator.isValidPropertyValue("a\nb"))

    // paths
    check("abs path ok", RootValidator.isValidAbsolutePath("/storage/emulated/0/Download/x.bin"))
    check("path traversal rejected", !RootValidator.isValidAbsolutePath("/data/../etc/passwd"))
    check("relative path rejected", !RootValidator.isValidAbsolutePath("etc/hosts"))
    check("path quote rejected", !RootValidator.isValidAbsolutePath("/tmp/a'b"))

    // download destinations + scripts
    check("dl dest ok", RootValidator.isAllowedDownloadDestination("/storage/emulated/0/Download/KIMIA/a.zip"))
    check("dl dest outside rejected", !RootValidator.isAllowedDownloadDestination("/data/data/other/a.zip"))
    check("script path ok", RootValidator.isAllowedScriptPath("/data/local/tmp/kimia/scripts/run.sh"))
    check("script path wrong dir", !RootValidator.isAllowedScriptPath("/sdcard/run.sh"))
    check("script path wrong ext", !RootValidator.isAllowedScriptPath("/data/local/tmp/kimia/scripts/run.txt"))

    // misc
    check("package ok", RootValidator.isValidPackageName("org.kimia.browser"))
    check("package single segment rejected", !RootValidator.isValidPackageName("kimia"))
    check("package injection rejected", !RootValidator.isValidPackageName("org.kimia.browser;id"))
    check("sha256 hex ok", RootValidator.isValidSha256Hex("a".repeat(64)))
    check("sha256 hex short rejected", !RootValidator.isValidSha256Hex("abcd"))
    check("cert hash name ok", RootValidator.isValidCertHashName("0123abcd"))
    check("affinity range", RootValidator.isValidCpuAffinity("0-3"))
    check("affinity list", RootValidator.isValidCpuAffinity("0,2,4"))
    check("affinity out of range", !RootValidator.isValidCpuAffinity("0-99"))
    check("nice ok", RootValidator.isValidNiceValue("-5"))
    check("proxy host domain", RootValidator.isValidProxyHost("proxy.example.com"))
    check("proxy host scheme rejected", !RootValidator.isValidProxyHost("http://proxy.example.com"))
    check("proxy host creds rejected", !RootValidator.isValidProxyHost("user@proxy.example.com"))
    check("pid ok", RootValidator.isValidPid("4242"))
    check("pid injection rejected", !RootValidator.isValidPid("1;rm"))
}

private fun commandRegistryTests() {
    checkEq(
        "firewall block cmd",
        RootCommands.command(RootOpIds.FIREWALL_BLOCK, listOf("iptables", "1.2.3.4", "tcp", "80")),
        "iptables -A OUTPUT -d 1.2.3.4 -p tcp --dport 80 -j DROP"
    )
    checkEq(
        "firewall block no port",
        RootCommands.command(RootOpIds.FIREWALL_BLOCK, listOf("ip6tables", "::1", "udp", "")),
        "ip6tables -A OUTPUT -d ::1 -p udp -j DROP"
    )
    check("firewall injection rejected",
        RootCommands.command(RootOpIds.FIREWALL_BLOCK, listOf("iptables", "1.2.3.4;id", "tcp")) == null)
    check("firewall bad binary rejected",
        RootCommands.command(RootOpIds.FIREWALL_BLOCK, listOf("rm", "1.2.3.4", "tcp")) == null)
    check("firewall bad proto rejected",
        RootCommands.command(RootOpIds.FIREWALL_BLOCK, listOf("iptables", "1.2.3.4", "tcp;id")) == null)

    val fwUndo = RootCommands.undoStep(
        RootOpIds.FIREWALL_BLOCK, listOf("iptables", "1.2.3.4", "tcp", "80")
    )
    checkEq("firewall undo op", fwUndo?.operationId, RootOpIds.FIREWALL_UNBLOCK)
    checkEq("firewall undo args", fwUndo?.args, listOf("iptables", "1.2.3.4", "tcp", "80"))

    val hostsCmd = RootCommands.command(
        RootOpIds.HOSTS_INSTALL, listOf("/data/user/0/org.kimia.browser/cache/hosts", "/data/user/0/org.kimia.browser/files/hosts.bak")
    )
    check("hosts install cmd", hostsCmd != null && hostsCmd!!.startsWith("cp ") && "chmod 644 /etc/hosts" in hostsCmd)
    val hostsUndo = RootCommands.undoStep(
        RootOpIds.HOSTS_INSTALL, listOf("/cache/h", "/files/h.bak")
    )
    checkEq("hosts undo op", hostsUndo?.operationId, RootOpIds.HOSTS_RESTORE)
    checkEq("hosts undo args", hostsUndo?.args, listOf("/files/h.bak"))

    val certCmd = RootCommands.command(RootOpIds.CERT_INSTALL, listOf("/cache/cert.der", "ABCDEF12.0"))
    check("cert install cmd uses lowercase hash",
        certCmd != null && "/system/etc/security/cacerts/abcdef12.0" in certCmd)
    check("cert install traversal rejected",
        RootCommands.command(RootOpIds.CERT_INSTALL, listOf("/cache/c.der", "../x.0")) == null)

    check("setprop allowlisted",
        RootCommands.command(RootOpIds.SYS_SETPROP, listOf("net.dns1", "8.8.8.8")) == "setprop net.dns1 8.8.8.8")
    check("setprop dangerous prop rejected",
        RootCommands.command(RootOpIds.SYS_SETPROP, listOf("persist.sys.something", "1")) == null)
    check("setprop injection value rejected",
        RootCommands.command(RootOpIds.SYS_SETPROP, listOf("debug.layout", "1;reboot")) == null)

    check("dns set invalid ip rejected",
        RootCommands.command(RootOpIds.DNS_SET, listOf("net.dns1", "not-an-ip")) == null)
    check("proxy set ok",
        RootCommands.command(RootOpIds.PROXY_SET, listOf("proxy.local", "8080"))?.contains("proxy.local:8080") == true)
    check("proxy set bad port rejected",
        RootCommands.command(RootOpIds.PROXY_SET, listOf("proxy.local", "99999")) == null)

    check("script exec ok",
        RootCommands.command(
            RootOpIds.SYS_SCRIPT_EXEC,
            listOf("/data/local/tmp/kimia/scripts/a.sh", "a".repeat(64))
        ) != null)
    check("script exec outside dir rejected",
        RootCommands.command(
            RootOpIds.SYS_SCRIPT_EXEC, listOf("/data/local/tmp/evil.sh", "a".repeat(64))
        ) == null)
    check("script exec bad hash rejected",
        RootCommands.command(
            RootOpIds.SYS_SCRIPT_EXEC, listOf("/data/local/tmp/kimia/scripts/a.sh", "zz")
        ) == null)

    check("clear tree root rejected",
        RootCommands.command(RootOpIds.PRIVACY_CLEAR_TREE, listOf("/")) == null)
    check("clear tree ok",
        RootCommands.command(RootOpIds.PRIVACY_CLEAR_TREE, listOf("/data/user/0/org.kimia.browser/cache/x")) != null)
    check("download copy dest restricted",
        RootCommands.command(RootOpIds.DOWNLOAD_COPY, listOf("/cache/a", "/etc/hosts")) == null)
    check("renice cmd",
        RootCommands.command(RootOpIds.PROCESS_RENICE, listOf("1234", "10")) == "renice -n 10 -p 1234")
    check("restart only own package",
        RootCommands.command(RootOpIds.PROCESS_RESTART, listOf("org.kimia.browser")) != null &&
            RootCommands.command(RootOpIds.PROCESS_RESTART, listOf("com.evil.app")) == null)
    check("unknown op rejected", RootCommands.command("nope.nope", emptyList()) == null)
    check("registry has destructive flags",
        RootCommands.spec(RootOpIds.PRIVACY_CLEAR_TREE)?.destructive == true &&
            RootCommands.spec(RootOpIds.HOSTS_INSTALL)?.destructive == false)
}

private fun hostsEngineTests() {
    val (valid, invalid) = HostsEngine.parseDomainList("ads.example.com, tracker.net\nbad domain!!\n*.wild.com")
    checkEq("parseDomainList valid", valid, listOf("ads.example.com", "tracker.net", "bad", "wild.com"))
    checkEq("parseDomainList invalid count", invalid.size, 1)

    val content = HostsEngine.buildHostsFile(
        blocked = listOf("ads.example.com", "doubleclick.net"),
        allowed = listOf("doubleclick.net"),
        customLines = listOf("192.168.1.5 printer.local", "garbage line here!!"),
        includePreset = true,
        existingContent = "127.0.0.1 localhost\n10.0.0.5 myserver\n0.0.0.0 oldblocked.com\n"
    )
    check("hosts keeps localhost", "127.0.0.1 localhost" in content)
    check("hosts blocks user domain", "0.0.0.0 ads.example.com" in content)
    check("hosts allowlist wins over preset+user", !content.contains("0.0.0.0 doubleclick.net"))
    check("hosts keeps custom preserved entry", "10.0.0.5 myserver" in content)
    check("hosts manually added block preserved (pre-marker)", content.contains("0.0.0.0 oldblocked.com"))
    val firstGen = HostsEngine.buildHostsFile(listOf("staleblock.com"), emptyList(), emptyList(), includePreset = false)
    val secondGen = HostsEngine.buildHostsFile(
        blocked = listOf("ads.example.com"), allowed = emptyList(),
        includePreset = false, existingContent = firstGen
    )
    check("hosts drops stale generated block", !secondGen.contains("staleblock.com"))
    check("hosts regenerated block present", secondGen.contains("0.0.0.0 ads.example.com"))
    check("hosts custom line kept", "192.168.1.5 printer.local" in content)
    check("hosts garbage custom dropped", !content.contains("garbage line"))
    check("hosts preset included", "0.0.0.0 doubleclick.net" !in content &&
        content.contains("0.0.0.0 graph.facebook.com"))

    val parsed = HostsEngine.parseHosts(content)
    check("parseHosts blocked includes ads", "ads.example.com" in parsed.blockedDomains)
    check("parseHosts invalid lines counted", HostsEngine.parseHosts("not a hosts line\n").invalidLines == 1)

    val imported = HostsEngine.importDomainsFromText("0.0.0.0 blocked1.com\n# comment\nplainlist.net\n")
    check("importDomains finds hosts+list", imported.containsAll(listOf("blocked1.com", "plainlist.net")))

    val exported = HostsEngine.exportDomains(listOf("b.com", "a.com", "bad domain!"))
    checkEq("exportDomains sorted+validated", exported, "a.com\nb.com")
    checkEq("contentHash deterministic",
        HostsEngine.contentHash("x"), HostsEngine.contentHash("x"))
    check("contentHash differs", HostsEngine.contentHash("x") != HostsEngine.contentHash("y"))
}

private fun networkRulesTests() {
    val (policies, dropped) = NetworkRules.normalizePolicies(listOf(
        NetworkRules.DomainPolicy("ADS.Example.com", NetworkRules.DomainAction.BLOCK),
        NetworkRules.DomainPolicy("bad domain!", NetworkRules.DomainAction.BLOCK),
        NetworkRules.DomainPolicy("ads.example.com", NetworkRules.DomainAction.ALLOW)
    ))
    checkEq("policy later wins", policies["ads.example.com"]?.action, NetworkRules.DomainAction.ALLOW)
    checkEq("policy dropped invalid", dropped, listOf("bad domain!"))

    val (rules, skipped) = NetworkRules.firewallRulesForDomain(
        ips = listOf("1.2.3.4", "::1"),
        protocol = "tcp", port = "443",
        iptablesAvailable = true, ip6tablesAvailable = false
    )
    checkEq("fw rules count", rules.size, 1)
    checkEq("fw skipped v6", skipped, listOf("::1"))
    checkEq("fw rule binary", rules.single().binary, "iptables")

    check("dns plan ok", NetworkRules.dnsPlan("8.8.8.8", "1.1.1.1")?.assignments?.size == 2)
    check("dns plan invalid ip", NetworkRules.dnsPlan("999.999.999.999", "") == null)
    check("dns plan empty", NetworkRules.dnsPlan("", "")?.isEmpty == true)
    check("proxy plan ok", NetworkRules.proxyPlan("127.0.0.1", 8080) != null)
    check("proxy plan bad port", NetworkRules.proxyPlan("127.0.0.1", 0) == null)

    val (blocks, badBlocks) = NetworkRules.parseIpBlocks("1.2.3.4\n5.6.7.8:8080/udp\nnonsense\n")
    checkEq("ip blocks parsed", blocks.size, 2)
    checkEq("ip blocks invalid", badBlocks, listOf("nonsense"))
    checkEq("ip block port+proto", blocks[1].let { it.port to it.protocol }, "8080" to "udp")
}

private fun certificateTests() {
    val info = CertificateCore.parsePem(TEST_CERT_PEM)
    check("cert parses", info != null)
    if (info != null) {
        check("cert subject CN", info.subject.contains("KIMIA Root Test CA"))
        checkEq("cert fingerprint (openssl)",
            info.sha256Fingerprint,
            "41:9B:99:57:57:58:CC:34:69:51:9A:64:97:62:81:F4:55:B1:33:51:AA:80:D9:D3:83:BD:5B:83:A2:93:26:97")
        check("cert fingerprint format", info.sha256Fingerprint.count { it == ':' } == 31)
        check("cert currently valid", info.isCurrentlyValid)
        checkEq("cert validity label", CertificateCore.validityLabel(info), "Valid")
        check("cert hash name 8 hex", info.systemHashName.matches(Regex("[0-9a-f]{8}")))
        check("cert is CA", info.isCa)
        val roundTrip = CertificateCore.parsePem(CertificateCore.toPem(info.derBytes))
        checkEq("cert pem roundtrip fingerprint", roundTrip?.sha256Fingerprint, info.sha256Fingerprint)
        check("cert trust warning mentions fingerprint",
            CertificateCore.trustWarning(info).contains(info.sha256Fingerprint))
    }
    check("cert garbage rejected", CertificateCore.parse("not a cert".toByteArray()) == null)
    checkEq("next store filename free slot",
        CertificateCore.nextStoreFileName("abcdef12", listOf("abcdef12.0", "abcdef12.1")), "abcdef12.2")
    checkEq("next store filename empty", CertificateCore.nextStoreFileName("abcdef12", emptyList()), "abcdef12.0")
    checkEq("sha256 known vector", RootCrypto.sha256Hex("abc".toByteArray()),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
}

private fun backupCoreTests() {
    val files = listOf(
        RootBackupCore.entry(RootBackupCore.Section.SETTINGS, "settings.json", "hello".toByteArray()),
        RootBackupCore.entry(RootBackupCore.Section.BOOKMARKS, "browser.json", "{}".toByteArray())
    )
    val manifest = RootBackupCore.Manifest.create(1700000000000L, "1.0.0", encrypted = true, files = files)
    val (parsed, error) = RootBackupCore.Manifest.parse(manifest.toJson())
    check("manifest roundtrip", parsed != null && error == null)
    checkEq("manifest sections", parsed?.sections(),
        setOf(RootBackupCore.Section.SETTINGS.id, RootBackupCore.Section.BOOKMARKS.id))
    check("manifest digest valid", RootValidator.isValidSha256Hex(parsed!!.manifestDigest))

    val good = mapOf("settings.json" to "hello".toByteArray(), "browser.json" to "{}".toByteArray())
    val verification = RootBackupCore.verify(manifest) { good[it] }
    check("verify ok", verification.ok && verification.checked == 2)

    val tampered = mapOf("settings.json" to "evil".toByteArray(), "browser.json" to "{}".toByteArray())
    val badVerification = RootBackupCore.verify(manifest) { tampered[it] }
    check("verify detects tamper", !badVerification.ok && badVerification.failures.any { "SHA-256 mismatch" in it })

    val missing = RootBackupCore.verify(manifest) { null }
    check("verify detects missing", !missing.ok && missing.failures.size == 2)

    val forged = manifest.toJson().replace("hello", "x").let {
        // flip a hex digit in digest by regenerating with a wrong file list via text edit
        manifest.copy(manifestDigest = "0".repeat(64)).toJson()
    }
    val (forgedParsed, forgedError) = RootBackupCore.Manifest.parse(forged)
    check("manifest forged digest rejected", forgedParsed == null && forgedError != null)
    @Suppress("UNUSED_EXPRESSION") forgedError

    val otherFormat = manifest.toJson().replace("kimia-root-backup", "other-format")
    check("manifest wrong format rejected", RootBackupCore.Manifest.parse(otherFormat).first == null)
    check("describe mentions sections",
        RootBackupCore.describe(manifest).contains("Settings") &&
            RootBackupCore.describe(manifest).contains("encrypted"))
}

private fun automationTests() {
    val now = 1_700_000_000_000L
    fun rule(kind: AutomationCore.Kind, schedule: AutomationCore.Schedule, last: Long = 0) =
        AutomationCore.Rule("r1", kind, enabled = true, schedule = schedule, lastRunAt = last)

    check("due daily first run", AutomationCore.isDue(
        rule(AutomationCore.Kind.BACKUP, AutomationCore.Schedule.DAILY), now, false, true, false))
    check("not due daily recently run", !AutomationCore.isDue(
        rule(AutomationCore.Kind.BACKUP, AutomationCore.Schedule.DAILY, now - 1000), now, false, true, false))
    check("due daily after interval", AutomationCore.isDue(
        rule(AutomationCore.Kind.BACKUP, AutomationCore.Schedule.DAILY, now - 25L * 3600 * 1000), now, false, true, false))
    check("boot rule only on boot", !AutomationCore.isDue(
        rule(AutomationCore.Kind.NETWORK_SYNC, AutomationCore.Schedule.BOOT), now, false, true, false) &&
        AutomationCore.isDue(
            rule(AutomationCore.Kind.NETWORK_SYNC, AutomationCore.Schedule.BOOT), now, true, true, false))
    check("manual never due", !AutomationCore.isDue(
        rule(AutomationCore.Kind.SYSTEM_DIAGNOSTICS, AutomationCore.Schedule.ON_DEMAND), now, true, true, true))
    val disabled = rule(AutomationCore.Kind.BACKUP, AutomationCore.Schedule.DAILY).copy(enabled = false)
    check("disabled never due", !AutomationCore.isDue(disabled, now, false, true, false))
    check("requiresRoot blocks without root", !AutomationCore.isDue(
        rule(AutomationCore.Kind.BACKUP, AutomationCore.Schedule.DAILY), now, false, false, false))
    val noRootNeeded = rule(AutomationCore.Kind.BACKUP, AutomationCore.Schedule.DAILY).copy(requiresRoot = false)
    check("optional root runs without root", AutomationCore.isDue(noRootNeeded, now, false, false, false))
    val wifiOnly = rule(AutomationCore.Kind.HOSTS_UPDATE, AutomationCore.Schedule.WEEKLY).copy(wifiOnly = true)
    check("wifiOnly blocks on mobile data", !AutomationCore.isDue(wifiOnly, now, false, true, false))
    check("wifiOnly runs on wifi", AutomationCore.isDue(wifiOnly, now, false, true, true))

    checkEq("nextDueAt boot null",
        AutomationCore.nextDueAt(rule(AutomationCore.Kind.NETWORK_SYNC, AutomationCore.Schedule.BOOT)), null)
    checkEq("nextDueAt daily computed",
        AutomationCore.nextDueAt(rule(AutomationCore.Kind.BACKUP, AutomationCore.Schedule.DAILY, now)),
        now + AutomationCore.Schedule.DAILY.intervalMs)

    val rules = AutomationCore.defaultRules()
    val restored = AutomationCore.deserialize(AutomationCore.serialize(rules))
    checkEq("automation roundtrip ids", restored.map { it.id }, rules.map { it.id })
    checkEq("automation garbage defaults", AutomationCore.deserialize("{{{").size, 5)
    checkEq("automation first rule kind", rules.first().kind, AutomationCore.Kind.HOSTS_UPDATE)

    checkEq("affinity mask 0-3", ProcessProfile.affinityMask("0-3"), 15L)
    checkEq("affinity mask list", ProcessProfile.affinityMask("0,2"), 5L)
    checkEq("affinity mask invalid", ProcessProfile.affinityMask("0-99"), null)
    check("profile balanced nice", ProcessProfile.BALANCED.niceValue == 0)
}

private fun compatibilityTests() {
    // No root at all: browser-critical modules degrade gracefully.
    val noRoot = CompatibilityCore.evaluate(RootProbeData())
    check("no-root: rootAvailable false", !noRoot.rootAvailable)
    checkEq("no-root network unsupported", noRoot.report(RootModule.NETWORK)?.support, ModuleSupport.UNSUPPORTED)
    checkEq("no-root dashboard supported", noRoot.report(RootModule.DASHBOARD)?.support, ModuleSupport.SUPPORTED)
    checkEq("no-root backup supported", noRoot.report(RootModule.BACKUP)?.support, ModuleSupport.SUPPORTED)
    checkEq("no-root certs unsupported", noRoot.report(RootModule.CERTIFICATES)?.support, ModuleSupport.UNSUPPORTED)
    check("no-root network reason explains", (noRoot.report(RootModule.NETWORK)?.reason ?: "").contains("without root"))

    // su present, user has not granted (or revoked).
    val denied = CompatibilityCore.evaluate(RootProbeData(
        suBinaryPath = "/system/xbin/su", suImplementation = SuImplementation.MAGISK, rootDenied = true
    ))
    checkEq("denied -> permission required", denied.report(RootModule.NETWORK)?.support, ModuleSupport.PERMISSION_REQUIRED)
    check("denied reason mentions revoke/denied",
        denied.report(RootModule.NETWORK)?.reason?.contains("denied") == true)

    // Full Magisk device.
    val full = CompatibilityCore.evaluate(RootProbeData(
        suBinaryPath = "/system/.magisk/su", suImplementation = SuImplementation.MAGISK,
        rootGranted = true, magiskVersion = "27.0", androidVersion = "Android 14 (API 34)",
        kernelVersion = "5.10", selinuxMode = "Enforcing",
        hostsFileReadable = true, hostsFileWritableAsRoot = true, systemPartitionWritable = true,
        iptablesAvailable = true, nftAvailable = true, ip6tablesAvailable = true,
        tasksetAvailable = true, reniceAvailable = true,
        getpropAvailable = true, setpropAvailable = true, serviceCommandAvailable = true,
        cacertsDirReadable = true, cacertsCount = 140, magiskServiceDirExists = true
    ))
    check("full: granted", full.rootGranted)
    checkEq("full network supported", full.report(RootModule.NETWORK)?.support, ModuleSupport.SUPPORTED)
    checkEq("full certs supported", full.report(RootModule.CERTIFICATES)?.support, ModuleSupport.SUPPORTED)
    checkEq("full process supported", full.report(RootModule.PROCESS)?.support, ModuleSupport.SUPPORTED)
    checkEq("full system supported", full.report(RootModule.SYSTEM)?.support, ModuleSupport.SUPPORTED)
    checkEq("full automation supported", full.report(RootModule.AUTOMATION)?.support, ModuleSupport.SUPPORTED)

    // Partial: hosts readable but no firewall; certs readable, system RO.
    val partial = CompatibilityCore.evaluate(RootProbeData(
        suBinaryPath = "/system/xbin/su", suImplementation = SuImplementation.GENERIC, rootGranted = true,
        hostsFileReadable = true, cacertsDirReadable = true, reniceAvailable = true,
        getpropAvailable = true
    ))
    checkEq("partial network", partial.report(RootModule.NETWORK)?.support, ModuleSupport.PARTIAL)
    checkEq("partial certs", partial.report(RootModule.CERTIFICATES)?.support, ModuleSupport.PARTIAL)
    checkEq("partial process (renice only)", partial.report(RootModule.PROCESS)?.support, ModuleSupport.PARTIAL)
    checkEq("partial system (getprop only)", partial.report(RootModule.SYSTEM)?.support, ModuleSupport.PARTIAL)
    checkEq("partial automation (no boot persistence)",
        partial.report(RootModule.AUTOMATION)?.support, ModuleSupport.PARTIAL)
}

private fun configTests() {
    val cfg = RootConfig(
        enabled = true,
        authorizedModules = mutableSetOf(RootModule.NETWORK.id, RootModule.BACKUP.id),
        blockedDomains = "a.com\nb.com",
        logRetention = 5000
    )
    check("config authorized", cfg.isAuthorized(RootModule.NETWORK))
    check("config not authorized", !cfg.isAuthorized(RootModule.SYSTEM))
    cfg.authorize(RootModule.SYSTEM, true)
    check("config authorize on", cfg.isAuthorized(RootModule.SYSTEM))
    cfg.authorize(RootModule.SYSTEM, false)
    check("config authorize off", !cfg.isAuthorized(RootModule.SYSTEM))

    val roundTrip = RootConfig.fromJson(cfg.toJson())
    check("config roundtrip enabled", roundTrip.enabled)
    checkEq("config roundtrip domains", roundTrip.blockedDomains, "a.com\nb.com")
    checkEq("config roundtrip modules", roundTrip.authorizedModules.toSet(),
        setOf(RootModule.NETWORK.id, RootModule.BACKUP.id))
    checkEq("config retention clamped", roundTrip.logRetention, 2000)
    check("config garbage defaults", !RootConfig.fromJson("{{{").enabled)

    val unknownModule = RootConfig.fromJson(
        """{"enabled":true,"authorizedModules":["network","evil_module"]}"""
    )
    checkEq("config unknown module filtered", unknownModule.authorizedModules, setOf("network"))

    val entry = RootOperationLogEntry(
        id = "abc123", timestamp = 42, module = "network", operation = "Apply hosts",
        status = RootOpStatus.SUCCESS, detail = "ok", durationMs = 7, hasRollback = true
    )
    val entryBack = RootOperationLogEntry.fromJsonObject(entry.toJsonObject())!!
    checkEq("log entry roundtrip", entryBack, entry)
    check("log entry bad status tolerated",
        RootOperationLogEntry.fromJsonObject(
            org.kimia.browser.core.json.JsonObject()
                .put("id", org.kimia.browser.core.json.JsonString("x"))
                .put("status", org.kimia.browser.core.json.JsonString("WEIRD"))
        )?.status == RootOpStatus.FAILED)

    val record = RootRollbackRecord(
        id = "r1", createdAt = 99, module = "network", operation = "Apply hosts",
        undoOperations = listOf(RootUndoStep("network.hosts_restore", listOf("/files/h.bak"))),
        description = "restores"
    )
    val recordBack = RootRollbackRecord.fromJsonObject(record.toJsonObject())!!
    checkEq("rollback record roundtrip", recordBack, record)
}
