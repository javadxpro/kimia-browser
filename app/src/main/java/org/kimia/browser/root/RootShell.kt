package org.kimia.browser.root

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.BufferedReader
import java.io.File
import java.io.InputStreamReader
import java.util.concurrent.TimeUnit

/**
 * Controlled process execution for the root extension.
 *
 * This class is the *only* place in the app that spawns `su` (or a plain
 * `sh -c` for non-root probes). It accepts an already-built command string —
 * building commands is exclusively the core registry's job
 * ([org.kimia.browser.core.root.RootCommands]) — and guarantees:
 *  - a hard timeout with forcible process destruction,
 *  - bounded output capture (no unbounded memory growth),
 *  - streams are always closed (no lingering root processes).
 *
 * Nothing in the WebView can reach this class: there is no JavaScript bridge,
 * no exported component calls it, and the only caller is the root engine
 * behind explicit user gestures in Settings.
 */
class RootShell {

    data class Result(
        val exitCode: Int,
        val stdout: String,
        val stderr: String,
        val timedOut: Boolean = false
    ) {
        val success: Boolean get() = exitCode == 0 && !timedOut
        val firstLine: String get() = stdout.lineSequence().firstOrNull()?.trim().orEmpty()
    }

    /** Well-known su locations, incl. Magisk and emulator paths. */
    val suCandidates: List<String> = listOf(
        "/system/bin/su",
        "/system/xbin/su",
        "/sbin/su",
        "/system/su",
        "/data/local/su",
        "/data/local/bin/su",
        "/data/local/xbin/su",
        "/debug_ramdisk/su",
        "/apex/com.android.os.statsd/bin/su",
        "/usr/bin/su"
    )

    @Volatile
    var cachedSuPath: String? = null
        private set

    fun findSuBinary(): String? {
        cachedSuPath?.let { if (File(it).exists()) return it }
        suCandidates.firstOrNull { File(it).exists() }?.let {
            cachedSuPath = it
            return it
        }
        return null
    }

    /** Non-root probe: runs a registry command via `sh -c`. */
    suspend fun execUser(command: String, timeoutMs: Long = 10_000): Result =
        exec(listOf("sh", "-c", command), timeoutMs)

    /** Root execution via the detected su binary. Null path = no su found. */
    suspend fun execRoot(command: String, timeoutMs: Long = 20_000): Result? {
        val su = findSuBinary() ?: return null
        return try {
            exec(listOf(su, "-c", command), timeoutMs)
        } catch (e: Exception) {
            Result(-1, "", e.message ?: "su execution failed")
        }
    }

    suspend fun exec(argv: List<String>, timeoutMs: Long): Result = withContext(Dispatchers.IO) {
        var process: Process? = null
        try {
            val pb = ProcessBuilder(argv)
            pb.redirectErrorStream(false)
            process = pb.start()

            val outError = StringBuilder()
            val errError = StringBuilder()
            val outThread = Thread {
                try {
                    BufferedReader(InputStreamReader(process!!.inputStream)).use { r ->
                        var line: String?
                        var remaining = MAX_OUTPUT_CHARS
                        while (r.readLine().also { line = it } != null && remaining > 0) {
                            val l = line!!
                            outError.append(l).append('\n')
                            remaining -= l.length + 1
                        }
                    }
                } catch (_: Exception) {
                }
            }
            val errThread = Thread {
                try {
                    BufferedReader(InputStreamReader(process!!.errorStream)).use { r ->
                        var line: String?
                        var remaining = MAX_ERROR_CHARS
                        while (r.readLine().also { line = it } != null && remaining > 0) {
                            val l = line!!
                            errError.append(l).append('\n')
                            remaining -= l.length + 1
                        }
                    }
                } catch (_: Exception) {
                }
            }
            outThread.isDaemon = true
            errThread.isDaemon = true
            outThread.start()
            errThread.start()

            val finished = process.waitFor(timeoutMs, TimeUnit.MILLISECONDS)
            if (!finished) {
                process.destroyForcibly()
                process.waitFor(1, TimeUnit.SECONDS)
                outThread.join(500)
                errThread.join(500)
                return@withContext Result(-2, outError.toString(), "Timed out after ${timeoutMs}ms", timedOut = true)
            }
            outThread.join(1000)
            errThread.join(1000)
            Result(process.exitValue(), outError.toString(), errError.toString())
        } catch (e: Exception) {
            Result(-1, "", e.message ?: "process failed to start")
        } finally {
            runCatching { process?.destroy() }
        }
    }

    companion object {
        const val MAX_OUTPUT_CHARS = 512 * 1024
        const val MAX_ERROR_CHARS = 64 * 1024
    }
}
