package org.kimia.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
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
import org.kimia.browser.core.root.RootModule
import org.kimia.browser.core.root.RootOpIds
import org.kimia.browser.core.root.RootProbeData
import org.kimia.browser.core.root.RootValidator
import org.kimia.browser.core.root.SuImplementation

/**
 * JVM unit tests for the pure-Kotlin root-extension core (mirrors the most
 * security-relevant checks in tests/RootCoreTests.kt, which also runs
 * standalone without the Android SDK).
 */
class RootCoreUnitTest {

    @Test fun validatorRejectsInjection() {
        assertTrue(RootValidator.isValidDomain("ads.example.com"))
        assertFalse(RootValidator.isValidDomain("a.com;id"))
        assertFalse(RootValidator.isValidDomain("a\$b.com"))
        assertFalse(RootValidator.isValidIpv4("999.1.1.1"))
        assertTrue(RootValidator.isValidIpv6("::1"))
        assertFalse(RootValidator.isValidIpv6(":::"))
        assertFalse(RootValidator.isValidPortOrRange("80;id"))
        assertFalse(RootValidator.isModifiableProperty("ro.debuggable"))
        assertTrue(RootValidator.isModifiableProperty("net.dns1"))
        assertFalse(RootValidator.isValidAbsolutePath("/data/../etc/passwd"))
    }

    @Test fun registryBuildsOnlyValidatedCommands() {
        assertEquals(
            "iptables -A OUTPUT -d 1.2.3.4 -p tcp --dport 80 -j DROP",
            RootCommands.command(RootOpIds.FIREWALL_BLOCK, listOf("iptables", "1.2.3.4", "tcp", "80"))
        )
        assertNull(RootCommands.command(RootOpIds.FIREWALL_BLOCK, listOf("iptables", "1.2.3.4;id", "tcp")))
        assertNull(RootCommands.command(RootOpIds.SYS_SETPROP, listOf("persist.sys.evil", "1")))
        assertNull(RootCommands.command(RootOpIds.PRIVACY_CLEAR_TREE, listOf("/")))
        assertNull(RootCommands.command(
            RootOpIds.SYS_SCRIPT_EXEC, listOf("/sdcard/evil.sh", "a".repeat(64))))
        val undo = RootCommands.undoStep(
            RootOpIds.HOSTS_INSTALL, listOf("/cache/hosts", "/files/hosts.bak"))
        assertEquals(RootOpIds.HOSTS_RESTORE, undo?.operationId)
        assertEquals(listOf("/files/hosts.bak"), undo?.args)
    }

    @Test fun hostsEngineAllowlistWins() {
        val content = HostsEngine.buildHostsFile(
            blocked = listOf("ads.example.com", "doubleclick.net"),
            allowed = listOf("doubleclick.net"),
            customLines = listOf("192.168.1.5 printer.local", "garbage!!"),
            includePreset = true,
            existingContent = null
        )
        assertTrue(content.contains("127.0.0.1 localhost"))
        assertTrue(content.contains("0.0.0.0 ads.example.com"))
        assertFalse(content.contains("0.0.0.0 doubleclick.net"))
        assertTrue(content.contains("192.168.1.5 printer.local"))
        assertFalse(content.contains("garbage"))
    }

    @Test fun hostsRegenerationDropsStaleBlocks() {
        val first = HostsEngine.buildHostsFile(listOf("stale.com"), emptyList(), emptyList(), false)
        val second = HostsEngine.buildHostsFile(listOf("fresh.com"), emptyList(), emptyList(), false, first)
        assertFalse(second.contains("stale.com"))
        assertTrue(second.contains("0.0.0.0 fresh.com"))
    }

    @Test fun networkPlanning() {
        val (rules, skipped) = NetworkRules.firewallRulesForDomain(
            listOf("1.2.3.4", "::1"), "tcp", "443",
            iptablesAvailable = true, ip6tablesAvailable = false
        )
        assertEquals(1, rules.size)
        assertEquals(listOf("::1"), skipped)
        assertNull(NetworkRules.dnsPlan("999.1.1.1", ""))
        assertNotNull(NetworkRules.proxyPlan("127.0.0.1", 8080))
        assertNull(NetworkRules.proxyPlan("127.0.0.1", 0))
    }

    @Test fun certificateParsingAndFingerprint() {
        val info = CertificateCore.parsePem(TEST_CERT_PEM)
        assertNotNull(info)
        info!!
        assertTrue(info.subject.contains("KIMIA Root Test CA"))
        assertEquals(
            "41:9B:99:57:57:58:CC:34:69:51:9A:64:97:62:81:F4:55:B1:33:51:AA:80:D9:D3:83:BD:5B:83:A2:93:26:97",
            info.sha256Fingerprint
        )
        assertTrue(info.isCurrentlyValid)
        assertTrue(info.systemHashName.matches(Regex("[0-9a-f]{8}")))
        assertNull(CertificateCore.parse("junk".toByteArray()))
    }

    @Test fun backupManifestIntegrity() {
        val files = listOf(
            RootBackupCore.entry(RootBackupCore.Section.SETTINGS, "settings.json", "hi".toByteArray())
        )
        val manifest = RootBackupCore.Manifest.create(1L, "1.0.0", false, files)
        val (parsed, error) = RootBackupCore.Manifest.parse(manifest.toJson())
        assertNull(error)
        assertNotNull(parsed)
        val ok = RootBackupCore.verify(parsed!!) { "hi".toByteArray() }
        assertTrue(ok.ok)
        val bad = RootBackupCore.verify(parsed) { "tampered".toByteArray() }
        assertFalse(bad.ok)
        val forged = RootBackupCore.Manifest.parse(
            parsed.copy(manifestDigest = "0".repeat(64)).toJson()
        )
        assertNull(forged.first)
    }

    @Test fun automationDueLogic() {
        val now = 1_700_000_000_000L
        val daily = AutomationCore.Rule(
            "r", AutomationCore.Kind.BACKUP, enabled = true,
            schedule = AutomationCore.Schedule.DAILY, lastRunAt = now - 1000
        )
        assertFalse(AutomationCore.isDue(daily, now, false, true, false))
        assertTrue(AutomationCore.isDue(daily, now + 25L * 3600 * 1000, false, true, false))
        assertFalse(AutomationCore.isDue(daily.copy(requiresRoot = true), now, false, false, false))
        val wifi = daily.copy(wifiOnly = true, lastRunAt = 0)
        assertFalse(AutomationCore.isDue(wifi, now, false, true, false))
        assertTrue(AutomationCore.isDue(wifi, now, false, true, true))
    }

    @Test fun compatibilityMatrix() {
        val none = CompatibilityCore.evaluate(RootProbeData())
        assertEquals(ModuleSupport.UNSUPPORTED, none.report(RootModule.NETWORK)?.support)
        assertEquals(ModuleSupport.SUPPORTED, none.report(RootModule.DASHBOARD)?.support)

        val denied = CompatibilityCore.evaluate(RootProbeData(
            suBinaryPath = "/system/xbin/su", suImplementation = SuImplementation.MAGISK, rootDenied = true
        ))
        assertEquals(ModuleSupport.PERMISSION_REQUIRED, denied.report(RootModule.NETWORK)?.support)

        val full = CompatibilityCore.evaluate(RootProbeData(
            suBinaryPath = "/system/xbin/su", suImplementation = SuImplementation.MAGISK,
            rootGranted = true, hostsFileReadable = true, hostsFileWritableAsRoot = true,
            iptablesAvailable = true, reniceAvailable = true, tasksetAvailable = true,
            getpropAvailable = true, setpropAvailable = true, serviceCommandAvailable = true,
            cacertsDirReadable = true, systemPartitionWritable = true, magiskServiceDirExists = true
        ))
        assertEquals(ModuleSupport.SUPPORTED, full.report(RootModule.NETWORK)?.support)
        assertEquals(ModuleSupport.SUPPORTED, full.report(RootModule.CERTIFICATES)?.support)
    }

    @Test fun configRoundTripAndAuthorization() {
        val cfg = RootConfig(enabled = true, authorizedModules = mutableSetOf("network"))
        assertTrue(cfg.isAuthorized(RootModule.NETWORK))
        assertFalse(cfg.isAuthorized(RootModule.SYSTEM))
        val back = RootConfig.fromJson(cfg.toJson())
        assertTrue(back.enabled)
        assertEquals(setOf("network"), back.authorizedModules.toSet())
        val filtered = RootConfig.fromJson("""{"enabled":true,"authorizedModules":["network","nope"]}""")
        assertEquals(setOf("network"), filtered.authorizedModules.toSet())
    }

    @Test fun processProfileAffinity() {
        assertEquals(15L, ProcessProfile.affinityMask("0-3"))
        assertEquals(5L, ProcessProfile.affinityMask("0,2"))
        assertNull(ProcessProfile.affinityMask("0-99"))
    }

    private companion object {
        const val TEST_CERT_PEM = """-----BEGIN CERTIFICATE-----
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
    }
}
