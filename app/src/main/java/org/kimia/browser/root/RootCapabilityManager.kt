package org.kimia.browser.root

import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import org.kimia.browser.core.root.CompatibilityCore
import org.kimia.browser.core.root.RootCapabilities
import org.kimia.browser.core.root.RootCommands
import org.kimia.browser.core.root.RootOpIds
import org.kimia.browser.core.root.RootProbeData
import org.kimia.browser.core.root.SuImplementation
import java.io.File

/**
 * Device probing for the root extension.
 *
 * Probing is split into two phases:
 *  1. **Passive** (no root requested): binary/package/file existence checks,
 *     `/proc/version`, `getenforce`, tool availability. This is cheap and is
 *     all that runs when the dashboard opens.
 *  2. **Active** (only on an explicit "Request root" tap, or when a module
 *     operation needs it): a single `su -c id` through the registry. Root is
 *     never requested speculatively or on a timer.
 */
class RootCapabilityManager(
    private val context: Context,
    private val shell: RootShell
) {

    @Volatile
    var cached: RootCapabilities? = null
        private set

    suspend fun probe(requestRoot: Boolean = false): RootCapabilities {
        val data = RootProbeData()
        try {
            collectPassive(data)
            if (requestRoot) collectActive(data)
        } catch (e: Exception) {
            data.probeError = e.message ?: "probe failed"
        }
        val capabilities = CompatibilityCore.evaluate(data)
        cached = capabilities
        return capabilities
    }

    fun invalidate() {
        cached = null
    }

    // -------------------------------------------------------------- passive

    private suspend fun collectPassive(data: RootProbeData) {
        val suPath = shell.findSuBinary()
        data.suBinaryPath = suPath
        data.suImplementation = detectImplementation(suPath)
        data.androidVersion = "Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT})"
        data.kernelVersion = readProcVersion()
        data.selinuxMode = probeSelinux()
        data.hostsFileReadable = File("/etc/hosts").canRead() ||
            runCatching { File("/etc/hosts").readText().isNotEmpty() }.getOrDefault(false)

        data.iptablesAvailable = binaryExists("iptables")
        data.ip6tablesAvailable = binaryExists("ip6tables")
        data.nftAvailable = binaryExists("nft")
        data.tasksetAvailable = binaryExists("taskset")
        data.reniceAvailable = binaryExists("renice")
        data.getpropAvailable = binaryExists("getprop")
        data.setpropAvailable = binaryExists("setprop")
        data.serviceCommandAvailable = binaryExists("service")

        val cacerts = File("/system/etc/security/cacerts")
        val names = runCatching { cacerts.list() }.getOrNull()
        data.cacertsDirReadable = names != null
        data.cacertsCount = names?.size ?: 0

        data.magiskVersion = magiskPackageVersion()
        data.magiskServiceDirExists = File("/data/adb/service.d").exists()
        data.initdExists = File("/system/etc/init.d").exists()
    }

    private suspend fun collectActive(data: RootProbeData) {
        val cmd = RootCommands.command(RootOpIds.ID_CHECK, emptyList()) ?: return
        val result = shell.execRoot(cmd, timeoutMs = 15_000) ?: run {
            data.rootDenied = true
            return
        }
        data.uidLine = result.stdout.trim().lineSequence().firstOrNull().orEmpty()
        data.rootGranted = result.success && "uid=0" in result.stdout
        data.rootDenied = !data.rootGranted

        if (data.rootGranted) {
            // Writability checks that genuinely need root.
            val hostsCmd = RootCommands.command(RootOpIds.FS_WRITABLE, listOf("/etc/hosts"))
            if (hostsCmd != null) {
                val r = shell.execRoot(hostsCmd)
                data.hostsFileWritableAsRoot = r?.firstLine == "yes"
            }
            val sysCmd = RootCommands.command(RootOpIds.FS_WRITABLE, listOf("/system"))
            if (sysCmd != null) {
                val r = shell.execRoot(sysCmd)
                data.systemPartitionWritable = r?.firstLine == "yes"
            }
            val svcCmd = RootCommands.command(RootOpIds.FS_EXISTS, listOf("/data/adb/service.d"))
            if (svcCmd != null) {
                val r = shell.execRoot(svcCmd)
                data.magiskServiceDirExists = r?.firstLine == "yes" || data.magiskServiceDirExists
            }
            if (data.magiskVersion.isEmpty()) {
                val vCmd = RootCommands.command(RootOpIds.SU_VERSION, listOf("/data/adb/magisk"))
                if (vCmd != null) {
                    val r = shell.execRoot(vCmd)
                    data.magiskVersion = r?.stdout?.trim()?.lineSequence()?.firstOrNull()?.trim().orEmpty()
                }
            }
        }
    }

    // -------------------------------------------------------------- helpers

    private fun detectImplementation(suPath: String?): SuImplementation {
        if (suPath == null) {
            // Magisk can hide the su binary; a granted check is impossible
            // without a path, so presence of the Magisk app alone is reported.
            return if (magiskPackageVersion().isNotEmpty()) SuImplementation.MAGISK else SuImplementation.NONE
        }
        return when {
            "magisk" in suPath.lowercase() -> SuImplementation.MAGISK
            hasPackage("com.topjohnwu.magisk") -> SuImplementation.MAGISK
            hasPackage("eu.chainfire.supersu") || hasPackage("com.noshufou.android.su") ->
                SuImplementation.SUPERSU
            hasPackage("com.kingroot.kinguser") -> SuImplementation.SUPERSU
            getPropQuiet("ro.lineage.version").isNotEmpty() -> SuImplementation.LINEAGE
            else -> SuImplementation.GENERIC
        }
    }

    private fun hasPackage(pkg: String): Boolean = try {
        context.packageManager.getPackageInfo(pkg, 0)
        true
    } catch (e: Exception) {
        false
    }

    private fun magiskPackageVersion(): String = try {
        val info = context.packageManager.getPackageInfo("com.topjohnwu.magisk", 0)
        info.versionName ?: ""
    } catch (e: Exception) {
        ""
    }

    private fun binaryExists(name: String): Boolean {
        val dirs = listOf("/system/bin", "/system/xbin", "/sbin", "/vendor/bin", "/data/adb")
        if (dirs.any { File(it, name).exists() }) return true
        val path = System.getenv("PATH") ?: return false
        return path.split(':').any { File(it, name).exists() }
    }

    private fun readProcVersion(): String = try {
        File("/proc/version").readText().trim()
    } catch (e: Exception) {
        ""
    }

    private fun getPropQuiet(name: String): String = try {
        val method = Class.forName("android.os.SystemProperties")
            .getMethod("get", String::class.java)
        (method.invoke(null, name) as? String).orEmpty()
    } catch (e: Exception) {
        ""
    }

    private suspend fun probeSelinux(): String {
        val cmd = RootCommands.command(RootOpIds.SYS_SELINUX, emptyList()) ?: return ""
        val result = shell.execUser(cmd, timeoutMs = 5_000)
        val out = result.firstLine.trim()
        return when {
            out.equals("Enforcing", ignoreCase = true) -> "Enforcing"
            out.equals("Permissive", ignoreCase = true) -> "Permissive"
            out == "1" -> "Enforcing"
            out == "0" -> "Permissive"
            out.isEmpty() || out == "unknown" -> ""
            else -> out
        }
    }
}
