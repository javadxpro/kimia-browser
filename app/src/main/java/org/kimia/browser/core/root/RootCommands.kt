package org.kimia.browser.core.root

/**
 * The root operation registry — the single security boundary between the app
 * and `su`.
 *
 * Rules:
 *  - There is no API accepting a free-form shell string anywhere in the root
 *    extension. Commands exist only as [Spec] entries registered here.
 *  - Every argument is validated by [RootValidator] before interpolation.
 *    Validators reject shell metacharacters, so a validated value can never
 *    alter the structure of a command (no `;`, `&&`, `$()`, quotes, …).
 *  - Path arguments are additionally single-quoted in templates; since `'`
 *    itself is forbidden in validated arguments, the quoting cannot be
 *    escaped.
 *  - Reversible operations declare an undo step (another registry operation
 *    with pre-validated arguments) used by the Recovery Manager.
 *  - Nothing here is reachable from WebView JavaScript: the registry is only
 *    invoked from the Android root engine, which is only invoked from the
 *    settings UI after explicit user interaction.
 */
object RootCommands {

    data class Spec(
        val id: String,
        val module: RootModule,
        val title: String,
        val description: String = "",
        /** Destructive operations require an in-app confirmation dialog. */
        val destructive: Boolean = false,
        /** False only for read-only probes that also work without su. */
        val requiresRoot: Boolean = true,
        val validate: (List<String>) -> Boolean,
        val build: (List<String>) -> String,
        /** Builds the rollback step for a successful execution, if reversible. */
        val undo: ((List<String>) -> RootUndoStep?)? = null
    )

    private val specs = LinkedHashMap<String, Spec>()

    fun register(spec: Spec) {
        require(spec.id !in specs) { "Duplicate root operation: ${spec.id}" }
        specs[spec.id] = spec
    }

    fun spec(id: String): Spec? = specs[id]

    fun all(): List<Spec> = specs.values.toList()

    fun forModule(module: RootModule): List<Spec> = specs.values.filter { it.module == module }

    /** Validates [args] and builds the shell command, or null when invalid. */
    fun command(id: String, args: List<String>): String? {
        val s = specs[id] ?: return null
        if (!s.validate(args)) return null
        return runCatching { s.build(args) }.getOrNull()
    }

    fun undoStep(id: String, args: List<String>): RootUndoStep? {
        val s = specs[id] ?: return null
        if (!s.validate(args)) return null
        return s.undo?.invoke(args)
    }

    // ------------------------------------------------------------ validators

    private fun arity(n: Int): (List<String>) -> Boolean = { it.size == n }

    private fun path(i: Int): (List<String>) -> Boolean =
        { args -> args.getOrNull(i)?.let { RootValidator.isValidAbsolutePath(it) } == true }

    private fun allPaths(vararg idx: Int): (List<String>) -> Boolean = { args ->
        idx.all { i -> args.getOrNull(i)?.let { RootValidator.isValidAbsolutePath(it) } == true }
    }

    private fun quoted(value: String): String = "'" + value + "'"

    // ------------------------------------------------------------- registry

    init {
        // ---------- core probes ----------
        register(
            Spec(
                id = "core.id_check", module = RootModule.PERMISSIONS,
                title = "Check root (id)",
                description = "Runs `id` under su; success (uid=0) means root was granted.",
                requiresRoot = true,
                validate = arity(0),
                build = { "id" }
            )
        )
        register(
            Spec(
                id = "core.su_version", module = RootModule.PERMISSIONS,
                title = "su version",
                requiresRoot = false,
                validate = { args ->
                    args.size == 1 && args[0].let {
                        it.startsWith('/') && RootValidator.isValidAbsolutePath(it) &&
                            (it.endsWith("/su") || it.endsWith("/magisk"))
                    }
                },
                build = { "'${it[0]}' --version 2>/dev/null || '${it[0]}' -v 2>/dev/null || true" }
            )
        )

        // ---------- filesystem helpers (paths re-checked by the engine) ----------
        register(
            Spec(
                id = "fs.list_dir", module = RootModule.SYSTEM,
                title = "List directory",
                requiresRoot = false,
                validate = { it.size == 1 && path(0)(it) && it[0] != "/" },
                build = { "ls -1 ${quoted(it[0])}" }
            )
        )
        register(
            Spec(
                id = "fs.exists", module = RootModule.SYSTEM,
                title = "Test path exists",
                requiresRoot = false,
                validate = { it.size == 1 && path(0)(it) },
                build = { "test -e ${quoted(it[0])} && echo yes || echo no" }
            )
        )
        register(
            Spec(
                id = "fs.writable", module = RootModule.SYSTEM,
                title = "Test path writable",
                validate = { it.size == 1 && path(0)(it) },
                build = { "test -w ${quoted(it[0])} && echo yes || echo no" }
            )
        )
        register(
            Spec(
                id = "fs.copy_file", module = RootModule.SYSTEM,
                title = "Copy file",
                validate = { it.size == 2 && allPaths(0, 1)(it) },
                build = { "cp ${quoted(it[0])} ${quoted(it[1])}" },
                undo = { a -> RootUndoStep("fs.remove_file", listOf(a[1])) }
            )
        )
        register(
            Spec(
                id = "fs.remove_file", module = RootModule.SYSTEM,
                title = "Remove file",
                destructive = true,
                validate = { it.size == 1 && path(0)(it) && it[0] != "/" },
                build = { "rm -f ${quoted(it[0])}" }
            )
        )
        register(
            Spec(
                id = "fs.mkdir", module = RootModule.SYSTEM,
                title = "Create directory",
                validate = { it.size == 1 && path(0)(it) },
                build = { "mkdir -p ${quoted(it[0])}" },
                undo = { a -> RootUndoStep("fs.remove_tree", listOf(a[0])) }
            )
        )
        register(
            Spec(
                id = "fs.remove_tree", module = RootModule.SYSTEM,
                title = "Remove directory tree",
                destructive = true,
                validate = { it.size == 1 && path(0)(it) && it[0] != "/" },
                build = { "rm -rf ${quoted(it[0])}" }
            )
        )
        register(
            Spec(
                id = "fs.chmod", module = RootModule.SYSTEM,
                title = "Change file mode",
                validate = { args ->
                    args.size == 2 && path(0)(args) && args[1].matches(Regex("[0-7]{3,4}"))
                },
                build = { "chmod ${it[1]} ${quoted(it[0])}" }
            )
        )

        // ---------- network: hosts ----------
        register(
            Spec(
                id = "network.hosts_read", module = RootModule.NETWORK,
                title = "Read /etc/hosts",
                requiresRoot = false,
                validate = arity(0),
                build = { "cat /etc/hosts" }
            )
        )
        register(
            Spec(
                id = "network.hosts_backup", module = RootModule.NETWORK,
                title = "Back up /etc/hosts",
                validate = { it.size == 1 && path(0)(it) },
                build = { "cp /etc/hosts ${quoted(it[0])}" }
            )
        )
        register(
            Spec(
                id = "network.hosts_install", module = RootModule.NETWORK,
                title = "Install /etc/hosts",
                description = "Replaces /etc/hosts with the prepared file and restores mode 644.",
                validate = { it.size == 2 && allPaths(0, 1)(it) },
                build = { a -> "cp ${quoted(a[0])} /etc/hosts && chmod 644 /etc/hosts" },
                undo = { a -> RootUndoStep("network.hosts_restore", listOf(a[1])) }
            )
        )
        register(
            Spec(
                id = "network.hosts_restore", module = RootModule.NETWORK,
                title = "Restore /etc/hosts",
                validate = { it.size == 1 && path(0)(it) },
                build = { a -> "cp ${quoted(a[0])} /etc/hosts && chmod 644 /etc/hosts" }
            )
        )

        // ---------- network: firewall ----------
        register(
            Spec(
                id = "network.firewall_block_ip", module = RootModule.NETWORK,
                title = "Block IP via firewall",
                description = "Adds an OUTPUT DROP rule for one IP (and optional port).",
                validate = { args ->
                    args.size in 3..4 &&
                        args[0] in setOf("iptables", "ip6tables", "xtables-nft-multi") &&
                        RootValidator.isValidIp(args[1]) &&
                        RootValidator.isValidProtocol(args[2]) &&
                        (args.size == 3 || args[3].isEmpty() || RootValidator.isValidPortOrRange(args[3]))
                },
                build = { a ->
                    val port = if (a.size == 4 && a[3].isNotEmpty()) " --dport ${a[3]}" else ""
                    "${a[0]} -A OUTPUT -d ${a[1]} -p ${a[2]}$port -j DROP"
                },
                undo = { a -> RootUndoStep("network.firewall_unblock_ip", a) }
            )
        )
        register(
            Spec(
                id = "network.firewall_unblock_ip", module = RootModule.NETWORK,
                title = "Unblock IP via firewall",
                validate = { args ->
                    args.size in 3..4 &&
                        args[0] in setOf("iptables", "ip6tables", "xtables-nft-multi") &&
                        RootValidator.isValidIp(args[1]) &&
                        RootValidator.isValidProtocol(args[2]) &&
                        (args.size == 3 || args[3].isEmpty() || RootValidator.isValidPortOrRange(args[3]))
                },
                build = { a ->
                    val port = if (a.size == 4 && a[3].isNotEmpty()) " --dport ${a[3]}" else ""
                    "${a[0]} -D OUTPUT -d ${a[1]} -p ${a[2]}$port -j DROP"
                }
            )
        )
        register(
            Spec(
                id = "network.firewall_list", module = RootModule.NETWORK,
                title = "List firewall OUTPUT rules",
                requiresRoot = false,
                validate = { args ->
                    args.size == 1 && args[0] in setOf("iptables", "ip6tables", "xtables-nft-multi")
                },
                build = { "${it[0]} -L OUTPUT -n 2>/dev/null | head -n 50" }
            )
        )

        // ---------- network: DNS ----------
        register(
            Spec(
                id = "network.dns_set", module = RootModule.NETWORK,
                title = "Set DNS property",
                validate = { args ->
                    args.size == 2 && args[0] in setOf("net.dns1", "net.dns2") &&
                        RootValidator.isValidDnsServer(args[1])
                },
                build = { a -> "setprop ${a[0]} ${a[1]}" },
                undo = { a -> RootUndoStep("network.dns_clear", listOf(a[0])) }
            )
        )
        register(
            Spec(
                id = "network.dns_clear", module = RootModule.NETWORK,
                title = "Clear DNS property",
                validate = { args -> args.size == 1 && args[0] in setOf("net.dns1", "net.dns2") },
                build = { a -> "setprop ${a[0]} ''" }
            )
        )

        // ---------- network: proxy ----------
        register(
            Spec(
                id = "network.proxy_set", module = RootModule.NETWORK,
                title = "Set system proxy",
                validate = { args ->
                    args.size == 2 && RootValidator.isValidProxyHost(args[0]) &&
                        RootValidator.isValidPort(args[1])
                },
                build = { a -> "settings put global http_proxy '${a[0]}:${a[1]}'" },
                undo = { RootUndoStep("network.proxy_clear", emptyList()) }
            )
        )
        register(
            Spec(
                id = "network.proxy_clear", module = RootModule.NETWORK,
                title = "Clear system proxy",
                validate = arity(0),
                build = {
                    "settings put global http_proxy ''; " +
                        "settings delete global global_http_proxy_host; " +
                        "settings delete global global_http_proxy_port; " +
                        "settings delete global global_http_proxy_exclusion_list; " +
                        "settings delete global global_http_proxy_pac_url"
                }
            )
        )

        // ---------- privacy ----------
        register(
            Spec(
                id = "privacy.clear_tree", module = RootModule.PRIVACY,
                title = "Clear protected tree",
                description = "Recursively deletes a single validated path (engine restricts it to KIMIA-owned directories).",
                destructive = true,
                validate = { args ->
                    args.size == 1 && path(0)(args) && args[0] !in setOf(
                        "/", "/system", "/data", "/data/data", "/sdcard", "/storage"
                    )
                },
                build = { a -> "rm -rf ${quoted(a[0])}" }
            )
        )
        register(
            Spec(
                id = "privacy.secure_delete", module = RootModule.PRIVACY,
                title = "Secure-delete file",
                description = "Overwrites the file with zeros, then unlinks it. Best effort on flash storage.",
                destructive = true,
                validate = { args -> args.size == 1 && path(0)(args) && args[0] != "/" },
                build = { a ->
                    val p = quoted(a[0])
                    "dd if=/dev/zero of=$p bs=4096 conv=notrunc status=none 2>/dev/null; " +
                        "dd if=/dev/zero of=$p bs=4096 conv=notrunc status=none 2>/dev/null; " +
                        "rm -f $p"
                }
            )
        )

        // ---------- certificates ----------
        register(
            Spec(
                id = "cert.list_system", module = RootModule.CERTIFICATES,
                title = "List system CA certificates",
                requiresRoot = false,
                validate = arity(0),
                build = { "ls -1 /system/etc/security/cacerts" }
            )
        )
        register(
            Spec(
                id = "cert.install_system", module = RootModule.CERTIFICATES,
                title = "Install system CA certificate",
                description = "Copies a validated certificate into the system CA store as <hash>.0.",
                validate = { args ->
                    args.size == 2 && path(0)(args) &&
                        args[1].matches(Regex("[0-9a-fA-F]{8}\\.[0-9]{1,2}"))
                },
                build = { a ->
                    val dest = "/system/etc/security/cacerts/${a[1].lowercase()}"
                    "cp ${quoted(a[0])} $dest && chmod 644 $dest && " +
                        "(chcon u:object_r:system_file:s0 $dest 2>/dev/null || true) && " +
                        "restorecon $dest 2>/dev/null; true"
                },
                undo = { a -> RootUndoStep("cert.remove_system", listOf(a[1])) }
            )
        )
        register(
            Spec(
                id = "cert.remove_system", module = RootModule.CERTIFICATES,
                title = "Remove system CA certificate",
                destructive = true,
                validate = { args ->
                    args.size == 1 && args[0].matches(Regex("[0-9a-fA-F]{8}\\.[0-9]{1,2}"))
                },
                build = { a -> "rm -f /system/etc/security/cacerts/${a[0].lowercase()}" }
            )
        )
        register(
            Spec(
                id = "cert.backup_file", module = RootModule.CERTIFICATES,
                title = "Back up system CA certificate",
                validate = { args ->
                    args.size == 2 && path(1)(args) &&
                        args[0].matches(Regex("[0-9a-fA-F]{8}\\.[0-9]{1,2}"))
                },
                build = { a ->
                    "cp /system/etc/security/cacerts/${a[0].lowercase()} ${quoted(a[1])}"
                }
            )
        )

        // ---------- downloads ----------
        register(
            Spec(
                id = "download.chmod_readable", module = RootModule.DOWNLOADS,
                title = "Fix download permissions",
                validate = { args -> args.size == 1 && path(0)(args) },
                build = { a -> "chmod 644 ${quoted(a[0])}" }
            )
        )
        register(
            Spec(
                id = "download.copy_to_destination", module = RootModule.DOWNLOADS,
                title = "Copy into download destination",
                validate = { args ->
                    args.size == 2 && path(0)(args) &&
                        RootValidator.isAllowedDownloadDestination(args[1])
                },
                build = { a -> "cp ${quoted(a[0])} ${quoted(a[1])}" }
            )
        )
        register(
            Spec(
                id = "download.sha256", module = RootModule.DOWNLOADS,
                title = "SHA-256 of file",
                requiresRoot = false,
                validate = { args -> args.size == 1 && path(0)(args) },
                build = { a -> "sha256sum ${quoted(a[0])}" }
            )
        )
        register(
            Spec(
                id = "download.cleanup_parts", module = RootModule.DOWNLOADS,
                title = "Clean stale partial downloads",
                destructive = true,
                validate = { args ->
                    args.size == 2 && path(0)(args) &&
                        (args[1].toIntOrNull() ?: -1) in 0..10080
                },
                build = { a -> "find ${quoted(a[0])} -name '*.part' -mmin +${a[1]} -delete 2>/dev/null; true" }
            )
        )

        // ---------- backup (root-assisted copies) ----------
        register(
            Spec(
                id = "backup.copy_file", module = RootModule.BACKUP,
                title = "Copy file into root backup",
                validate = { args -> args.size == 2 && allPaths(0, 1)(args) },
                build = { a -> "cp ${quoted(a[0])} ${quoted(a[1])}" }
            )
        )

        // ---------- process ----------
        register(
            Spec(
                id = "process.read_status", module = RootModule.PROCESS,
                title = "Read process status",
                requiresRoot = false,
                validate = { args -> args.size == 1 && RootValidator.isValidPid(args[0]) },
                build = { a -> "cat /proc/${a[0]}/status" }
            )
        )
        register(
            Spec(
                id = "process.renice", module = RootModule.PROCESS,
                title = "Set process nice value",
                validate = { args ->
                    args.size == 2 && RootValidator.isValidPid(args[0]) &&
                        RootValidator.isValidNiceValue(args[1])
                },
                build = { a -> "renice -n ${a[1]} -p ${a[0]}" }
            )
        )
        register(
            Spec(
                id = "process.taskset", module = RootModule.PROCESS,
                title = "Set CPU affinity",
                validate = { args ->
                    args.size == 2 && RootValidator.isValidPid(args[0]) &&
                        args[1].matches(Regex("0[xX][0-9a-fA-F]{1,16}|[0-9]{1,20}"))
                },
                build = { a -> "taskset -p ${a[1]} ${a[0]}" }
            )
        )
        register(
            Spec(
                id = "process.restart_browser", module = RootModule.PROCESS,
                title = "Restart browser process",
                description = "Force-stops KIMIA Browser and relaunches it. The current process is terminated.",
                destructive = true,
                validate = { args -> args.size == 1 && args[0] == "org.kimia.browser" },
                build = {
                    "am force-stop org.kimia.browser; sleep 1; " +
                        "am start -n org.kimia.browser/org.kimia.browser.MainActivity"
                }
            )
        )

        // ---------- system ----------
        register(
            Spec(
                id = "system.getprop", module = RootModule.SYSTEM,
                title = "Read system property",
                requiresRoot = false,
                validate = { args -> args.size == 1 && RootValidator.isValidPropertyName(args[0]) },
                build = { a -> "getprop ${a[0].trim()}" }
            )
        )
        register(
            Spec(
                id = "system.getprop_all", module = RootModule.SYSTEM,
                title = "List system properties",
                requiresRoot = false,
                validate = arity(0),
                build = { "getprop" }
            )
        )
        register(
            Spec(
                id = "system.setprop", module = RootModule.SYSTEM,
                title = "Modify system property",
                validate = { args ->
                    args.size == 2 && RootValidator.isModifiableProperty(args[0]) &&
                        RootValidator.isValidPropertyValue(args[1])
                },
                build = { a ->
                    val v = if (a[1].isEmpty()) "''" else a[1]
                    "setprop ${a[0].trim()} $v"
                },
                undo = { a -> RootUndoStep("system.setprop", listOf(a[0], a[1])) }
            )
        )
        register(
            Spec(
                id = "system.selinux_status", module = RootModule.SYSTEM,
                title = "SELinux status",
                requiresRoot = false,
                validate = arity(0),
                build = { "getenforce 2>/dev/null || cat /sys/fs/selinux/enforce 2>/dev/null || echo unknown" }
            )
        )
        register(
            Spec(
                id = "system.kernel_info", module = RootModule.SYSTEM,
                title = "Kernel info",
                requiresRoot = false,
                validate = arity(0),
                build = { "uname -a 2>/dev/null || cat /proc/version" }
            )
        )
        register(
            Spec(
                id = "system.service_list", module = RootModule.SYSTEM,
                title = "List system services",
                requiresRoot = false,
                validate = arity(0),
                build = { "service list 2>/dev/null | head -n 300" }
            )
        )
        register(
            Spec(
                id = "system.mount_rw", module = RootModule.SYSTEM,
                title = "Remount partition read-write",
                destructive = true,
                validate = { args ->
                    args.size == 1 && args[0] in setOf("/system", "/vendor", "/product")
                },
                build = { a -> "mount -o remount,rw ${a[0]}" },
                undo = { a -> RootUndoStep("system.mount_ro", listOf(a[0])) }
            )
        )
        register(
            Spec(
                id = "system.mount_ro", module = RootModule.SYSTEM,
                title = "Remount partition read-only",
                validate = { args ->
                    args.size == 1 && args[0] in setOf("/system", "/vendor", "/product")
                },
                build = { a -> "mount -o remount,ro ${a[0]}" }
            )
        )
        register(
            Spec(
                id = "system.script_execute", module = RootModule.SYSTEM,
                title = "Execute authorized script",
                description = "Runs a previously authorized script (SHA-256 pinned) with sh.",
                destructive = true,
                validate = { args ->
                    args.size == 2 && RootValidator.isAllowedScriptPath(args[0]) &&
                        RootValidator.isValidSha256Hex(args[1])
                },
                build = { a -> "sh ${quoted(a[0])}" }
            )
        )
        register(
            Spec(
                id = "system.script_sha256", module = RootModule.SYSTEM,
                title = "Hash script file",
                requiresRoot = false,
                validate = { args -> args.size == 1 && RootValidator.isAllowedScriptPath(args[0]) },
                build = { a -> "sha256sum ${quoted(a[0])}" }
            )
        )
    }
}

/** Well-known operation ids (single place to reference registry entries). */
object RootOpIds {
    const val ID_CHECK = "core.id_check"
    const val SU_VERSION = "core.su_version"
    const val HOSTS_READ = "network.hosts_read"
    const val HOSTS_BACKUP = "network.hosts_backup"
    const val HOSTS_INSTALL = "network.hosts_install"
    const val HOSTS_RESTORE = "network.hosts_restore"
    const val FIREWALL_BLOCK = "network.firewall_block_ip"
    const val FIREWALL_UNBLOCK = "network.firewall_unblock_ip"
    const val FIREWALL_LIST = "network.firewall_list"
    const val DNS_SET = "network.dns_set"
    const val DNS_CLEAR = "network.dns_clear"
    const val PROXY_SET = "network.proxy_set"
    const val PROXY_CLEAR = "network.proxy_clear"
    const val PRIVACY_CLEAR_TREE = "privacy.clear_tree"
    const val PRIVACY_SECURE_DELETE = "privacy.secure_delete"
    const val CERT_LIST = "cert.list_system"
    const val CERT_INSTALL = "cert.install_system"
    const val CERT_REMOVE = "cert.remove_system"
    const val CERT_BACKUP = "cert.backup_file"
    const val DOWNLOAD_CHMOD = "download.chmod_readable"
    const val DOWNLOAD_COPY = "download.copy_to_destination"
    const val DOWNLOAD_CLEANUP_PARTS = "download.cleanup_parts"
    const val DOWNLOAD_SHA256 = "download.sha256"
    const val BACKUP_COPY = "backup.copy_file"
    const val PROCESS_STATUS = "process.read_status"
    const val PROCESS_RENICE = "process.renice"
    const val PROCESS_TASKSET = "process.taskset"
    const val PROCESS_RESTART = "process.restart_browser"
    const val SYS_GETPROP = "system.getprop"
    const val SYS_GETPROP_ALL = "system.getprop_all"
    const val SYS_SETPROP = "system.setprop"
    const val SYS_SELINUX = "system.selinux_status"
    const val SYS_KERNEL = "system.kernel_info"
    const val SYS_SERVICES = "system.service_list"
    const val SYS_MOUNT_RW = "system.mount_rw"
    const val SYS_MOUNT_RO = "system.mount_ro"
    const val SYS_SCRIPT_EXEC = "system.script_execute"
    const val SYS_SCRIPT_SHA = "system.script_sha256"
    const val FS_LIST = "fs.list_dir"
    const val FS_EXISTS = "fs.exists"
    const val FS_WRITABLE = "fs.writable"
    const val FS_COPY = "fs.copy_file"
    const val FS_REMOVE = "fs.remove_file"
    const val FS_REMOVE_TREE = "fs.remove_tree"
    const val FS_MKDIR = "fs.mkdir"
    const val FS_CHMOD = "fs.chmod"
}
