package org.kimia.browser.core.root

/**
 * Compatibility detection: turns raw probe facts ([RootProbeData], gathered
 * by the Android layer without side effects) into an accurate per-module
 * support report.
 *
 * The mapping is deliberately conservative:
 *  - no su binary            -> everything UNSUPPORTED (browser unaffected)
 *  - su present, not granted -> everything PERMISSION_REQUIRED
 *  - granted, missing binary -> PARTIAL/UNSUPPORTED with the missing piece
 *    named in the reason, so the UI never shows a control that cannot work.
 */
object CompatibilityCore {

    fun evaluate(probe: RootProbeData, probedAt: Long = System.currentTimeMillis()): RootCapabilities {
        val reports = RootModule.entries.map { module -> reportFor(module, probe) }
        return RootCapabilities(
            rootAvailable = probe.suBinaryPath != null || probe.suImplementation != SuImplementation.NONE,
            rootGranted = probe.rootGranted,
            implementation = probe.suImplementation,
            suPath = probe.suBinaryPath,
            magiskVersion = probe.magiskVersion,
            androidVersion = probe.androidVersion,
            kernelVersion = probe.kernelVersion,
            selinuxMode = probe.selinuxMode,
            reports = reports,
            probedAt = probedAt
        )
    }

    private fun reportFor(module: RootModule, p: RootProbeData): RootModuleReport {
        val hasSu = p.suBinaryPath != null || p.suImplementation != SuImplementation.NONE
        fun rep(support: ModuleSupport, reason: String = "") =
            RootModuleReport(module, support, reason)

        if (!hasSu && !p.rootGranted) {
            return if (module == RootModule.DASHBOARD || module == RootModule.PERMISSIONS ||
                module == RootModule.HISTORY || module == RootModule.DIAGNOSTICS ||
                module == RootModule.BACKUP
            ) {
                // These screens stay meaningful without root: dashboard shows
                // status, backup can still work through the normal export.
                rep(ModuleSupport.SUPPORTED, "Works without root (status/reporting only)")
            } else {
                rep(ModuleSupport.UNSUPPORTED, "No su binary found. KIMIA Browser works normally without root.")
            }
        }
        if (!p.rootGranted) {
            return rep(
                ModuleSupport.PERMISSION_REQUIRED,
                if (p.rootDenied) "Root was denied or revoked. Grant KIMIA in your su manager, or continue without root."
                else "Root detected. Tap “Request root” to ask your su manager."
            )
        }

        return when (module) {
            RootModule.DASHBOARD, RootModule.PERMISSIONS, RootModule.HISTORY,
            RootModule.DIAGNOSTICS -> rep(ModuleSupport.SUPPORTED)

            RootModule.NETWORK -> networkReport(p)
            RootModule.PRIVACY -> rep(
                ModuleSupport.SUPPORTED,
                "Cleanup is limited to KIMIA-owned directories; other apps' data is never touched."
            )
            RootModule.CERTIFICATES -> when {
                !p.cacertsDirReadable -> rep(
                    ModuleSupport.UNSUPPORTED, "System CA store is not readable on this device."
                )
                p.systemPartitionWritable -> rep(
                    ModuleSupport.SUPPORTED,
                    "System CA store is writable (after remount); installation still requires explicit confirmation."
                )
                else -> rep(
                    ModuleSupport.PARTIAL,
                    "CA store is readable. Installation needs a remountable /system (or Magisk module); removal/backup may still work."
                )
            }
            RootModule.DOWNLOADS -> rep(ModuleSupport.SUPPORTED)
            RootModule.BACKUP -> rep(
                ModuleSupport.SUPPORTED,
                "Root-assisted file backup available; normal JSON backup always works."
            )
            RootModule.PROCESS -> when {
                p.reniceAvailable && p.tasksetAvailable -> rep(ModuleSupport.SUPPORTED)
                p.reniceAvailable -> rep(
                    ModuleSupport.PARTIAL, "renice available; taskset (CPU affinity) not found."
                )
                else -> rep(
                    ModuleSupport.UNSUPPORTED, "Neither renice nor taskset was found."
                )
            }
            RootModule.SYSTEM -> systemReport(p)
            RootModule.AUTOMATION -> when {
                p.magiskServiceDirExists -> rep(
                    ModuleSupport.SUPPORTED, "Magisk service.d detected: boot-time tasks can be installed."
                )
                p.initdExists -> rep(
                    ModuleSupport.PARTIAL, "init.d detected; boot tasks may run on this ROM."
                )
                else -> rep(
                    ModuleSupport.PARTIAL,
                    "No boot persistence found; scheduled (in-app) automation still works."
                )
            }
        }
    }

    private fun RootModuleReportUnsupportedNetwork(p: RootProbeData): RootModuleReport = RootModuleReport(
        RootModule.NETWORK, ModuleSupport.UNSUPPORTED,
        "No usable network mechanism: /etc/hosts is not writable and no firewall binary was found."
    )

    private fun networkReport(p: RootProbeData): RootModuleReport {
        val hostsOk = p.hostsFileWritableAsRoot || p.hostsFileReadable
        val fwOk = p.iptablesAvailable || p.nftAvailable
        return when {
            hostsOk && fwOk -> RootModuleReport(
                RootModule.NETWORK, ModuleSupport.SUPPORTED,
                "Hosts blocking and firewall rules both available."
            )
            hostsOk -> RootModuleReport(
                RootModule.NETWORK, ModuleSupport.PARTIAL,
                "Hosts-based blocking available; no iptables/nft found, so IP/port firewall rules are unavailable."
            )
            fwOk -> RootModuleReport(
                RootModule.NETWORK, ModuleSupport.PARTIAL,
                "Firewall (iptables/nft) available; /etc/hosts is not writable, so system-wide hosts blocking is unavailable."
            )
            p.getpropAvailable || p.setpropAvailable -> RootModuleReport(
                RootModule.NETWORK, ModuleSupport.PARTIAL,
                "Only DNS/proxy property changes are available on this device."
            )
            else -> RootModuleReportUnsupportedNetwork(p)
        }
    }

    private fun systemReport(p: RootProbeData): RootModuleReport {
        return when {
            p.getpropAvailable && p.setpropAvailable && p.serviceCommandAvailable ->
                RootModuleReport(RootModule.SYSTEM, ModuleSupport.SUPPORTED)
            p.getpropAvailable ->
                RootModuleReport(
                    RootModule.SYSTEM, ModuleSupport.PARTIAL,
                    "Property inspection available; service management is limited."
                )
            else -> RootModuleReport(
                RootModule.SYSTEM, ModuleSupport.UNSUPPORTED,
                "getprop/setprop not available."
            )
        }
    }
}
