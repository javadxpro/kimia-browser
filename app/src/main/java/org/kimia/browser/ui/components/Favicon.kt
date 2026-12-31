package org.kimia.browser.ui.components

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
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
import java.net.HttpURLConnection
import java.net.URL

/**
 * Loads a site favicon (same-origin /favicon.ico first, then the Google
 * favicon service). Falls back to a letter tile. Cached in memory.
 */
object FaviconCache {
    private val cache = HashMap<String, Bitmap?>()
    fun get(url: String?): Bitmap? = url?.let { cache[it] }
    fun put(url: String, bmp: Bitmap?) { cache[url] = bmp }
}

@Composable
fun FaviconImage(url: String?, modifier: Modifier = Modifier, size: Dp = 36.dp) {
    var bitmap by remember(url) { mutableStateOf(FaviconCache.get(url)) }
    var tried by remember(url) { mutableStateOf(bitmap != null) }
    LaunchedEffect(url) {
        if (bitmap == null && url != null && !tried) {
            tried = true
            val loaded = withContext(Dispatchers.IO) { loadFavicon(url) }
            bitmap = loaded
            FaviconCache.put(url, loaded)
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
            Image(bmp.asImageBitmap(), contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.size(size))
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

private fun loadFavicon(pageUrl: String): Bitmap? {
    val origin = UrlUtils.originOf(pageUrl)
    val candidates = buildList {
        if (origin != null) add("$origin/favicon.ico")
        UrlUtils.faviconUrl(pageUrl, 64)?.let { add(it) }
    }
    for (candidate in candidates) {
        val bmp = runCatching {
            val conn = (URL(candidate).openConnection() as HttpURLConnection).apply {
                connectTimeout = 5000
                readTimeout = 5000
                instanceFollowRedirects = true
                setRequestProperty("User-Agent", "Mozilla/5.0 (Android) KIMIA-Browser")
            }
            try {
                if (conn.responseCode in 200..299) {
                    conn.inputStream.use { BitmapFactory.decodeStream(it) }
                } else null
            } finally { conn.disconnect() }
        }.getOrNull()
        if (bmp != null) return bmp
    }
    return null
}
