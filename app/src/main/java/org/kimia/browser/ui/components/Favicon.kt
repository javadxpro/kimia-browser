package org.kimia.browser.ui.components

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.kimia.browser.core.url.UrlUtils
import java.io.ByteArrayOutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.ConcurrentHashMap

/** Largest edge (px) we keep for a decoded favicon — plenty for a 36–52dp tile. */
private const val MAX_ICON_PX = 256
private const val ICON_UA = "Mozilla/5.0 (Linux; Android 13; Pixel 7) AppleWebKit/537.36 KIMIA-Browser"

/**
 * In-memory favicon cache, keyed by page URL. Thread-safe: lookups happen in
 * composition (main thread) while loads finish on IO. Failed lookups are
 * remembered in [attempted] so a broken icon is not re-fetched every time its
 * list row recomposes.
 */
object FaviconCache {
    private val cache = ConcurrentHashMap<String, Bitmap>()
    private val attempted = ConcurrentHashMap.newKeySet<String>()

    fun get(url: String?): Bitmap? = url?.let { cache[it] }
    fun hasTried(url: String?): Boolean = url != null && attempted.contains(url)

    fun put(url: String, bmp: Bitmap?) {
        attempted.add(url)
        if (bmp != null) cache[url] = bmp
    }
}

@Composable
fun FaviconImage(url: String?, modifier: Modifier = Modifier, size: Dp = 36.dp) {
    var bitmap by remember(url) { mutableStateOf(FaviconCache.get(url)) }
    LaunchedEffect(url) {
        if (url != null && bitmap == null && !FaviconCache.hasTried(url)) {
            val loaded = withContext(Dispatchers.IO) { loadFavicon(url) }
            FaviconCache.put(url, loaded)
            bitmap = loaded
        }
    }
    val letter = remember(url) {
        (UrlUtils.hostOf(url ?: "")?.firstOrNull()?.uppercase() ?: "•")
    }
    Box(
        modifier = modifier
            .size(size)
            .clip(RoundedCornerShape(8.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant),
        contentAlignment = Alignment.Center
    ) {
        val bmp = bitmap
        if (bmp != null) {
            Image(
                bmp.asImageBitmap(),
                contentDescription = null,
                contentScale = ContentScale.Fit,
                modifier = Modifier.size(size).padding(2.dp)
            )
        } else {
            Text(letter, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.primary)
        }
    }
}

@Composable
fun rememberUriBitmap(uriString: String?): Bitmap? {
    val context = LocalContext.current
    var bmp by remember(uriString) { mutableStateOf<Bitmap?>(null) }
    LaunchedEffect(uriString) {
        if (uriString.isNullOrBlank()) { bmp = null; return@LaunchedEffect }
        bmp = withContext(Dispatchers.IO) {
            runCatching {
                val uri = android.net.Uri.parse(uriString)
                context.contentResolver.openInputStream(uri)?.use { input ->
                    val options = BitmapFactory.Options().apply { inSampleSize = 2 }
                    BitmapFactory.decodeStream(input, null, options)
                }
            }.getOrNull()
        }
    }
    return bmp
}

/**
 * Loads the sharpest favicon we can find for [pageUrl]:
 *  1. Icons declared in the page <head> (apple-touch-icon is usually 180px;
 *     rel=icon may declare large sizes) — best quality.
 *  2. Google's favicon service at sz=128.
 *  3. Same-origin /favicon.ico (often only 16px — last-resort sharpness).
 *  4. Google's service at sz=64.
 * Tiny (<48px) results are kept only as fallbacks while sharper candidates
 * are still being tried — previously the 16px /favicon.ico was used first and
 * stretched to 36dp+, which looked very blurry.
 */
private fun loadFavicon(pageUrl: String): Bitmap? {
    val origin = UrlUtils.originOf(pageUrl)
    val declared = origin?.let { fetchDeclaredIcons(it) }.orEmpty()
    val candidates = declared +
        listOfNotNull(UrlUtils.faviconUrl(pageUrl, 128)) +
        listOfNotNull(origin?.let { "$it/favicon.ico" }) +
        listOfNotNull(UrlUtils.faviconUrl(pageUrl, 64))
    if (candidates.isEmpty()) return null
    var fallback: Bitmap? = null
    for ((index, candidate) in candidates.withIndex()) {
        val bmp = fetchBitmap(candidate) ?: continue
        val sharp = maxOf(bmp.width, bmp.height) >= 48
        if (sharp || index == candidates.lastIndex) return bmp
        if (fallback == null) fallback = bmp
    }
    return fallback
}

/** Fetches [url] (≤[maxBytes]) and decodes it, downsampling to [MAX_ICON_PX]. */
private fun fetchBitmap(url: String): Bitmap? {
    val bytes = fetchBytes(url, maxBytes = 1_000_000) ?: return null
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
    val opts = BitmapFactory.Options().apply {
        inSampleSize = sampleSizeFor(bounds.outWidth, bounds.outHeight, MAX_ICON_PX)
    }
    val bmp = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts) ?: return null
    val largest = maxOf(bmp.width, bmp.height)
    if (largest <= MAX_ICON_PX) return bmp
    val scale = MAX_ICON_PX.toFloat() / largest
    return Bitmap.createScaledBitmap(
        bmp,
        (bmp.width * scale).toInt().coerceAtLeast(1),
        (bmp.height * scale).toInt().coerceAtLeast(1),
        true
    )
}

private fun sampleSizeFor(width: Int, height: Int, maxDim: Int): Int {
    var sample = 1
    while (width / (sample * 2) >= maxDim && height / (sample * 2) >= maxDim) sample *= 2
    return sample
}

/** Downloads [url] fully (bounded), or null on any failure / oversize. */
private fun fetchBytes(url: String, maxBytes: Int): ByteArray? = runCatching {
    val conn = (URL(url).openConnection() as HttpURLConnection).apply {
        connectTimeout = 6_000
        readTimeout = 6_000
        instanceFollowRedirects = true
        setRequestProperty("User-Agent", ICON_UA)
    }
    try {
        if (conn.responseCode !in 200..299) {
            null
        } else {
            conn.inputStream.use { input ->
                val out = ByteArrayOutputStream()
                val buf = ByteArray(8192)
                var total = 0
                var oversize = false
                while (true) {
                    val n = input.read(buf)
                    if (n <= 0) break
                    total += n
                    if (total > maxBytes) {
                        oversize = true
                        break
                    }
                    out.write(buf, 0, n)
                }
                if (oversize) null else out.toByteArray()
            }
        }
    } finally {
        conn.disconnect()
    }
}.getOrNull()

private data class DeclaredIcon(val url: String, val rank: Int, val size: Int)

private val LINK_TAG_REGEX = Regex("""<link\b[^>]*>""", RegexOption.IGNORE_CASE)
private val REL_REGEX = Regex("""rel\s*=\s*["']?([^"'\s>]+)""", RegexOption.IGNORE_CASE)
private val HREF_REGEX = Regex("""href\s*=\s*["']([^"']+)["']""", RegexOption.IGNORE_CASE)
private val SIZES_REGEX = Regex("""sizes\s*=\s*["']([^"']+)["']""", RegexOption.IGNORE_CASE)

/**
 * Parses the site's homepage for declared icons, best first: apple-touch-icon
 * (usually 180×180), then rel=icon with the largest declared size, then any
 * other icon link.
 */
private fun fetchDeclaredIcons(origin: String): List<String> {
    val htmlBytes = fetchBytes(origin, maxBytes = 512 * 1024) ?: return emptyList()
    // Icons live in <head>; capping the parsed prefix bounds the regex work.
    val html = htmlBytes.toString(Charsets.UTF_8).take(262_144)
    val icons = mutableListOf<DeclaredIcon>()
    for (match in LINK_TAG_REGEX.findAll(html)) {
        val tag = match.value
        val rel = REL_REGEX.find(tag)?.groupValues?.getOrNull(1)?.lowercase() ?: continue
        val href = HREF_REGEX.find(tag)?.groupValues?.getOrNull(1)?.trim()
            ?.replace("&amp;", "&").orEmpty()
        if (href.isEmpty()) continue
        val isApple = rel.contains("apple-touch-icon")
        val isIcon = rel == "icon" || rel == "shortcut" || rel.contains("icon")
        if (!isApple && !isIcon) continue
        val sizesAttr = SIZES_REGEX.find(tag)?.groupValues?.getOrNull(1) ?: ""
        val size = sizesAttr.split(' ', ',').mapNotNull { it.substringBefore('x').toIntOrNull() }.maxOrNull() ?: 0
        val rank = when {
            isApple && size >= 120 -> 0
            isApple -> 1
            size > 0 -> 2
            else -> 3
        }
        icons.add(DeclaredIcon(resolveIconUrl(origin, href), rank, size))
    }
    return icons
        .sortedWith(compareBy<DeclaredIcon> { it.rank }.thenByDescending { it.size })
        .map { it.url }
        .distinct()
}

private fun resolveIconUrl(origin: String, href: String): String = when {
    href.startsWith("http://", ignoreCase = true) || href.startsWith("https://", ignoreCase = true) -> href
    href.startsWith("//") -> origin.substringBefore("://") + ":" + href
    href.startsWith("/") -> origin + href
    else -> "$origin/$href"
}
