package org.kimia.browser.core.render

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Shader
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Typeface
import android.util.AttributeSet
import android.util.Base64
import android.util.LruCache
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import org.kimia.browser.core.KimiaCore
import org.kimia.browser.core.url.UrlUtils
import java.net.HttpURLConnection
import java.net.URL

/**
 * One drawing command from the Rust layout engine's paint list.
 * Coordinates are CSS px in the layout viewport, used directly
 * as view pixels by [NativePaintView].
 */
sealed interface PaintCommand {
    data class Fill(
        val x: Float,
        val y: Float,
        val width: Float,
        val height: Float,
        val argb: Int,
    ) : PaintCommand

    /** Rounded-rect fill (border radius; rx == ry). */
    data class RoundFill(
        val x: Float,
        val y: Float,
        val width: Float,
        val height: Float,
        val radius: Float,
        val argb: Int,
    ) : PaintCommand

    /** Rounded-rect border stroke (border box dims). */
    data class RoundStroke(
        val x: Float,
        val y: Float,
        val width: Float,
        val height: Float,
        val radius: Float,
        val strokeWidth: Float,
        val argb: Int,
    ) : PaintCommand

    /**
     * Linear gradient fill: CSS angle (0 = to top,
     * 90 = to right) and (position 0..1, argb) stops.
     */
    data class LinearGradientCmd(
        val x: Float,
        val y: Float,
        val width: Float,
        val height: Float,
        val angleDeg: Float,
        val stops: List<Pair<Float, Int>>,
    ) : PaintCommand

    /**
     * `<img src>` slot; [url] is the src as written in the
     * page (unresolved). Metadata for the view, which
     * resolves, fetches and decodes it.
     */
    data class Image(
        val x: Float,
        val y: Float,
        val width: Float,
        val height: Float,
        val url: String,
        /** 0 fill, 1 contain, 2 cover, 3 none, 4 scale-down. */
        val fit: Int = 0,
        /** Alignment position, percent*100 (5000 = center). */
        val posX: Int = 5000,
        val posY: Int = 5000,
    ) : PaintCommand

    data class Text(
        val x: Float,
        val y: Float,
        val fontSize: Float,
        val argb: Int,
        val text: String,
        /** CSS font-weight (100-900); >= 600 draws bold. */
        val weight: Int = 400,
        val italic: Boolean = false,
    ) : PaintCommand

    /**
     * Scale/rotate about (cx, cy) in CSS px; the emitter
     * wraps it in Save/Restore pairs.
     */
    data class Transform(
        val cx: Float,
        val cy: Float,
        val sx: Float,
        val sy: Float,
        val deg: Float,
    ) : PaintCommand

    data object Save : PaintCommand

    data object Restore : PaintCommand

    data class Clip(
        val x: Float,
        val y: Float,
        val width: Float,
        val height: Float,
    ) : PaintCommand

    /**
     * Clickable area; [url] is the href as written in the page
     * (unresolved). Metadata only — hit-tested by the view.
     */
    data class Link(
        val x: Float,
        val y: Float,
        val width: Float,
        val height: Float,
        val url: String,
    ) : PaintCommand
}

/**
 * Parser for the line format produced by the Rust
 * `kimia_layout_paint` entry point: `F x y w h RRGGBB` fills,
 * `T x y font RRGGBB text` text runs (text escapes: `\\`, `\n`,
 * `\r`, `\t`) and `L x y w h url` link areas. Malformed lines
 * are skipped. Pure Kotlin — unit
 * testable without Android.
 */
object NativePaintParser {

    fun parse(payload: String): List<PaintCommand> {
        val out = ArrayList<PaintCommand>()
        for (line in payload.lines()) {
            if (line.isEmpty()) continue
            val parts = line.split(' ', limit = 6)
            try {
                when (parts[0]) {
                    "F" -> if (parts.size >= 6) {
                        out += PaintCommand.Fill(
                            parts[1].toFloat(),
                            parts[2].toFloat(),
                            parts[3].toFloat(),
                            parts[4].toFloat(),
                            argb(parts[5]),
                        )
                    }
                    "G" -> if (parts.size >= 6) {
                        // Split limit is 6, so the radius
                        // and color share parts[5].
                        val rc = parts[5].split(' ')
                        if (rc.size >= 2) {
                            out += PaintCommand.RoundFill(
                                parts[1].toFloat(),
                                parts[2].toFloat(),
                                parts[3].toFloat(),
                                parts[4].toFloat(),
                                rc[0].toFloat(),
                                argb(rc[1]),
                            )
                        }
                    }
                    "I" -> if (parts.size >= 6) {
                        // Remainder is "<fit> <posX> <posY>
                        // <url>" (pos percent*100); older
                        // cores emit "<fit> <url>".
                        val rest = parts[5]
                        val toks = rest.split(' ', limit = 4)
                        val fitVal = toks.getOrNull(0)?.toIntOrNull()
                        val posX = toks.getOrNull(1)?.toIntOrNull()
                        val posY = toks.getOrNull(2)?.toIntOrNull()
                        if (fitVal != null && posX != null && posY != null && toks.size >= 4) {
                            out += PaintCommand.Image(
                                parts[1].toFloat(),
                                parts[2].toFloat(),
                                parts[3].toFloat(),
                                parts[4].toFloat(),
                                unescape(toks[3]),
                                fitVal,
                                posX,
                                posY,
                            )
                        } else {
                            val sp = rest.indexOf(' ')
                            val fitTok = if (sp > 0) rest.substring(0, sp) else ""
                            val fv = fitTok.toIntOrNull()
                            val urlTok =
                                if (fv != null && sp > 0) rest.substring(sp + 1) else rest
                            out += PaintCommand.Image(
                                parts[1].toFloat(),
                                parts[2].toFloat(),
                                parts[3].toFloat(),
                                parts[4].toFloat(),
                                unescape(urlTok),
                                fv ?: 0,
                            )
                        }
                    }
                    "K" -> if (parts.size >= 6) {
                        // Split limit is 6: radius, width
                        // and color share parts[5].
                        val rwc = parts[5].split(' ')
                        if (rwc.size >= 3) {
                            out += PaintCommand.RoundStroke(
                                parts[1].toFloat(),
                                parts[2].toFloat(),
                                parts[3].toFloat(),
                                parts[4].toFloat(),
                                rwc[0].toFloat(),
                                rwc[1].toFloat(),
                                argb(rwc[2]),
                            )
                        }
                    }
                    "D" -> if (parts.size >= 6) {
                        // Split limit is 6: angle, stop
                        // count and (pos color) pairs share
                        // parts[5].
                        val toks = parts[5].split(' ')
                        val angle = toks.getOrNull(0)?.toFloatOrNull()
                        val n = toks.getOrNull(1)?.toIntOrNull() ?: 0
                        val stops = ArrayList<Pair<Float, Int>>()
                        var ok = angle != null && n >= 2 && toks.size >= 2 + 2 * n
                        if (ok) {
                            for (i in 0 until n) {
                                val pos = toks[2 + 2 * i].toFloatOrNull()
                                if (pos == null) {
                                    ok = false
                                    break
                                }
                                stops += pos to argb(toks[3 + 2 * i])
                            }
                        }
                        if (ok && angle != null) {
                            out += PaintCommand.LinearGradientCmd(
                                parts[1].toFloat(),
                                parts[2].toFloat(),
                                parts[3].toFloat(),
                                parts[4].toFloat(),
                                angle,
                                stops,
                            )
                        }
                    }
                    "X" -> if (parts.size >= 6) {
                        out += PaintCommand.Transform(
                            parts[1].toFloat(),
                            parts[2].toFloat(),
                            parts[3].toFloat(),
                            parts[4].toFloat(),
                            parts[5].toFloat(),
                        )
                    }
                    "S" -> out += PaintCommand.Save
                    "R" -> out += PaintCommand.Restore
                    "C" -> if (parts.size >= 5) {
                        out += PaintCommand.Clip(
                            parts[1].toFloat(),
                            parts[2].toFloat(),
                            parts[3].toFloat(),
                            parts[4].toFloat(),
                        )
                    }
                    "L" -> if (parts.size >= 6) {
                        out += PaintCommand.Link(
                            parts[1].toFloat(),
                            parts[2].toFloat(),
                            parts[3].toFloat(),
                            parts[4].toFloat(),
                            unescape(parts[5]),
                        )
                    }
                    "T" -> if (parts.size >= 6) {
                        // Font field: size[:weight[:i]].
                        val fontParts = parts[3].split(':')
                        out += PaintCommand.Text(
                            parts[1].toFloat(),
                            parts[2].toFloat(),
                            fontParts[0].toFloat(),
                            argb(parts[4]),
                            unescape(parts[5]),
                            fontParts.getOrNull(1)?.toIntOrNull() ?: 400,
                            fontParts.getOrNull(2) == "i",
                        )
                    }
                }
            } catch (e: NumberFormatException) {
                // Skip malformed lines; the rest of the list stays usable.
            }
        }
        // Balance unbalanced saves (truncated payloads):
        // drop trailing saves/clips with no matching restore,
        // and lone restores.
        var depth = 0
        var i = 0
        while (i < out.size) {
            when (out[i]) {
                is PaintCommand.Save -> depth++
                is PaintCommand.Restore -> {
                    if (depth == 0) {
                        out.removeAt(i)
                        continue
                    }
                    depth--
                }
                else -> {}
            }
            i++
        }
        while (depth > 0) {
            val idx = out.indexOfLast { it is PaintCommand.Save }
            if (idx < 0) break
            // Remove the save and everything after it (its
            // commands were meant to be clipped).
            while (out.size > idx) out.removeAt(out.size - 1)
            depth--
        }
        return out
    }

    /**
     * Resolves an `<img src>` value against the page URL:
     * `data:` URIs pass through, http(s) stays, everything
     * else goes through [UrlUtils.resolve]. Returns null
     * when nothing fetchable remains.
     */
    fun resolveImageSource(base: String?, raw: String): String? {
        val src = raw.trim()
        if (src.isEmpty()) return null
        if (src.startsWith("data:", ignoreCase = true)) return src
        val resolved = UrlUtils.resolve(base, src)
        return when {
            resolved != null &&
                (UrlUtils.isHttp(resolved) || UrlUtils.isHttps(resolved)) -> resolved
            UrlUtils.isHttp(src) || UrlUtils.isHttps(src) -> src
            else -> null
        }
    }

    /**
     * Source/destination rects for an image slot:
     * `[sx0, sy0, sx1, sy1, dx0, dy0, dx1, dy1]` where the
     * source is in bitmap px and the destination in CSS px
     * relative to the slot origin. [bmpToCss] converts
     * bitmap px to CSS px (1/scale). Fit codes: 0 fill,
     * 1 contain, 2 cover, 3 none, 4 scale-down.
     */
    fun fitRects(
        bmpW: Float,
        bmpH: Float,
        bmpToCss: Float,
        dstW: Float,
        dstH: Float,
        fit: Int,
        /** Alignment fractions: 0 = start, 0.5 = center, 1 = end. */
        posX: Float = 0.5f,
        posY: Float = 0.5f,
    ): FloatArray {
        if (bmpW <= 0f || bmpH <= 0f || dstW <= 0f || dstH <= 0f) {
            return floatArrayOf(0f, 0f, bmpW, bmpH, 0f, 0f, dstW, dstH)
        }
        val aspect = bmpW / bmpH
        val dstAspect = dstW / dstH
        fun contain(): FloatArray {
            val (w, h) = if (dstAspect > aspect) {
                dstH * aspect to dstH
            } else {
                dstW to dstW / aspect
            }
            val x0 = (dstW - w) * posX
            val y0 = (dstH - h) * posY
            return floatArrayOf(0f, 0f, bmpW, bmpH, x0, y0, x0 + w, y0 + h)
        }
        fun none(): FloatArray {
            val w = bmpW * bmpToCss
            val h = bmpH * bmpToCss
            val x0 = (dstW - w) * posX
            val y0 = (dstH - h) * posY
            return floatArrayOf(0f, 0f, bmpW, bmpH, x0, y0, x0 + w, y0 + h)
        }
        return when (fit) {
            1 -> contain()
            2 -> {
                // Cover: crop the source to the slot aspect.
                val sx0: Float
                val sy0: Float
                val sw: Float
                val sh: Float
                if (aspect > dstAspect) {
                    sw = bmpH * dstAspect
                    sh = bmpH
                    sx0 = (bmpW - sw) * posX
                    sy0 = 0f
                } else {
                    sw = bmpW
                    sh = bmpW / dstAspect
                    sx0 = 0f
                    sy0 = (bmpH - sh) * posY
                }
                floatArrayOf(sx0, sy0, sx0 + sw, sy0 + sh, 0f, 0f, dstW, dstH)
            }
            3 -> none()
            4 -> if (bmpW * bmpToCss <= dstW && bmpH * bmpToCss <= dstH) none() else contain()
            else -> floatArrayOf(0f, 0f, bmpW, bmpH, 0f, 0f, dstW, dstH)
        }
    }

    /**
     * Word under a point (CSS px) for long-press copy:
     * topmost text op containing it, with the character
     * index estimated by the layout metric (0.6em advance).
     */
    fun wordAt(ops: List<PaintCommand>, x: Float, y: Float): String? {
        for (i in ops.indices.reversed()) {
            val op = ops[i] as? PaintCommand.Text ?: continue
            val h = op.fontSize * 1.2f
            if (x < op.x || x > op.x + op.widthHint() || y < op.y || y > op.y + h) continue
            val charW = (op.fontSize * 0.6f).coerceAtLeast(0.1f)
            val idx = ((x - op.x) / charW).toInt().coerceIn(0, op.text.length - 1)
            var a = idx
            var b = idx
            while (a > 0 && !op.text[a - 1].isWhitespace()) a--
            while (b < op.text.length - 1 && !op.text[b + 1].isWhitespace()) b++
            val word = op.text.substring(a, b + 1)
            return word.ifEmpty { null }
        }
        return null
    }

    private fun PaintCommand.Text.widthHint(): Float =
        text.length * fontSize * 0.6f

    /** Lowest y covered by any command (0 for an empty list). */
    fun contentHeight(ops: List<PaintCommand>): Float =
        ops.maxOfOrNull { op ->
            when (op) {
                is PaintCommand.Fill -> op.y + op.height
                is PaintCommand.RoundFill -> op.y + op.height
                is PaintCommand.Image -> op.y + op.height
                is PaintCommand.RoundStroke -> op.y + op.height
                is PaintCommand.LinearGradientCmd -> op.y + op.height
                is PaintCommand.Text -> op.y + op.fontSize * 1.2f
                is PaintCommand.Clip -> op.y + op.height
                is PaintCommand.Link -> op.y + op.height
                is PaintCommand.Transform -> 0f
                PaintCommand.Save, PaintCommand.Restore -> 0f
            }
        } ?: 0f

    fun unescape(s: String): String {
        if ('\\' !in s) return s
        val sb = StringBuilder(s.length)
        var i = 0
        while (i < s.length) {
            val c = s[i]
            if (c == '\\' && i + 1 < s.length) {
                when (s[i + 1]) {
                    'n' -> sb.append('\n')
                    'r' -> sb.append('\r')
                    't' -> sb.append('\t')
                    else -> sb.append(s[i + 1])
                }
                i += 2
            } else {
                sb.append(c)
                i++
            }
        }
        return sb.toString()
    }

    /**
     * Decodes a JSON string literal as delivered by
     * `WebView.evaluateJavascript` (e.g. an outerHTML result):
     * returns null for JS null / null input; tolerates unquoted
     * input by returning it unchanged.
     */
    fun decodeJsString(value: String?): String? {
        if (value == null) return null
        val v = value.trim()
        if (v == "null") return null
        if (v.length < 2 || v.first() != '"' || v.last() != '"') return v
        val sb = StringBuilder(v.length)
        val end = v.length - 1 // index of the closing quote
        var i = 1
        while (i < end) {
            val c = v[i]
            if (c == '\\' && i + 1 < end) {
                when (v[i + 1]) {
                    'n' -> { sb.append('\n'); i += 2 }
                    'r' -> { sb.append('\r'); i += 2 }
                    't' -> { sb.append('\t'); i += 2 }
                    'b' -> { sb.append('\b'); i += 2 }
                    'f' -> { sb.append('\u000C'); i += 2 }
                    'u' -> {
                        val hex = if (i + 6 <= end) v.substring(i + 2, i + 6) else null
                        val code = hex?.toIntOrNull(16)
                        if (code != null) {
                            sb.append(code.toChar())
                            i += 6
                        } else {
                            sb.append('u')
                            i += 2
                        }
                    }
                    else -> { sb.append(v[i + 1]); i += 2 }
                }
            } else {
                sb.append(c)
                i++
            }
        }
        return sb.toString()
    }

    private fun argb(hex: String): Int {
        val s = hex.trim()
        return if (s.length >= 8) {
            // RRGGBBAA -> ARGB. Parse as Long: 8-digit values
            // exceed the signed Int range.
            val v = s.toLong(16)
            val a = (v and 0xFF).toInt()
            (a shl 24) or ((v ushr 8).toInt())
        } else {
            (0xFF shl 24) or s.toInt(16)
        }
    }
}

/**
 * Draws a Rust-engine paint list on a Canvas. Experimental.
 * [setHtml] runs layout synchronously on the calling thread;
 * WebHost instead lays out on a background scope and calls
 * [setPaintList] on the main thread, wrapping this view in a
 * ScrollView. Enable via the `nativeEngine` setting (see
 * WebHost); the WebView keeps loading pages in the background
 * to supply HTML.
 */
class NativePaintView @JvmOverloads constructor(
    context: Context,
    attrs: AttributeSet? = null,
) : View(context, attrs) {

    private var ops: List<PaintCommand> = emptyList()
    private var links: List<PaintCommand.Link> = emptyList()
    private var contentHeightPx: Float = 0f

    /** Invoked with the (unresolved) href when a link is tapped. */
    var linkClickHandler: ((String, Float, Float) -> Unit)? = null

    /** Invoked when a link is long-pressed (href unresolved). */
    var linkLongPressHandler: ((String) -> Unit)? = null

    /** Invoked with the word under a long-press on text. */
    var textLongPressHandler: ((String) -> Unit)? = null

    /**
     * Extra zoom on top of the display density (the user's
     * text-zoom preference / 100), applied to both drawing and
     * hit-testing so CSS px stay CSS px for the Rust layout.
     */
    var zoomFactor: Float = 1f
        set(value) {
            field = value.coerceIn(0.5f, 3f)
            requestLayout()
            invalidate()
        }

    private val scale: Float
        get() = context.resources.displayMetrics.density * zoomFactor

    init {
        isClickable = true
    }

    /**
     * Page URL used to resolve relative `<img src>` values.
     * Set by WebHost whenever a paint list is installed.
     */
    var baseUrl: String? = null

    private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val strokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
    }
    private val boldTypeface: Typeface =
        Typeface.create(Typeface.DEFAULT, Typeface.BOLD)
    private val italicTypeface: Typeface =
        Typeface.create(Typeface.DEFAULT, Typeface.ITALIC)
    private val boldItalicTypeface: Typeface =
        Typeface.create(Typeface.DEFAULT, Typeface.BOLD_ITALIC)

    private val textPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        typeface = Typeface.DEFAULT
    }

    private val imageCache = object : LruCache<String, Bitmap>(8 * 1024) {
        override fun sizeOf(key: String, value: Bitmap): Int =
            (value.byteCount / 1024).coerceAtLeast(1)
    }
    private val imageInFlight = mutableSetOf<String>()
    private val imagePaint = Paint(Paint.FILTER_BITMAP_FLAG)
    private val imageDst = RectF()
    private val imageSrc = Rect()

    fun setPaintList(payload: String?) {
        ops = payload?.let { NativePaintParser.parse(it) } ?: emptyList()
        links = ops.filterIsInstance<PaintCommand.Link>()
        contentHeightPx = NativePaintParser.contentHeight(ops)
        requestLayout()
        invalidate()
    }

    /** Lays out [html] natively at [viewportWidth] px and draws the result. */
    fun setHtml(html: String, viewportWidth: Float) {
        setPaintList(KimiaCore.layoutPaintList(html, viewportWidth.toDouble()))
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val w = resolveSize(suggestedMinimumWidth, widthMeasureSpec)
        val h = resolveSize(
            maxOf((contentHeightPx * scale).toInt(), suggestedMinimumHeight),
            heightMeasureSpec,
        )
        setMeasuredDimension(w, h)
    }

    /**
     * Cached bitmap for an image slot, or null (placeholder
     * shows). Starts abackground fetch on first sight.
     */
    private fun bitmapFor(op: PaintCommand.Image): Bitmap? {
        val key = NativePaintParser.resolveImageSource(baseUrl, op.url) ?: return null
        imageCache[key]?.let { return it }
        val fresh = synchronized(imageInFlight) { imageInFlight.add(key) }
        if (fresh) {
            val targetW = (op.width * scale).toInt().coerceAtLeast(1)
            val targetH = (op.height * scale).toInt().coerceAtLeast(1)
            Thread {
                try {
                    val bmp = fetchBitmap(key, targetW, targetH)
                    if (bmp != null) imageCache.put(key, bmp)
                } catch (t: Throwable) {
                    // Placeholder stays; a later draw retries.
                } finally {
                    synchronized(imageInFlight) { imageInFlight.remove(key) }
                    postInvalidate()
                }
            }.start()
        }
        return null
    }

    private fun fetchBitmap(source: String, targetW: Int, targetH: Int): Bitmap? {
        val bytes: ByteArray = if (source.startsWith("data:", ignoreCase = true)) {
            val comma = source.indexOf(',')
            if (comma < 0 || !source.substring(0, comma).contains(";base64", ignoreCase = true)) {
                return null
            }
            Base64.decode(source.substring(comma + 1), Base64.DEFAULT)
        } else {
            if (!UrlUtils.isHttp(source) && !UrlUtils.isHttps(source)) return null
            val conn = (URL(source).openConnection() as? HttpURLConnection) ?: return null
            conn.connectTimeout = 10_000
            conn.readTimeout = 15_000
            conn.instanceFollowRedirects = true
            try {
                val stream = conn.inputStream ?: return null
                stream.use { input ->
                    val buf = java.io.ByteArrayOutputStream()
                    val chunk = ByteArray(32 * 1024)
                    var total = 0
                    while (true) {
                        val n = input.read(chunk)
                        if (n < 0) break
                        total += n
                        if (total > 15 * 1024 * 1024) return null
                        buf.write(chunk, 0, n)
                    }
                    buf.toByteArray()
                }
            } finally {
                conn.disconnect()
            }
        }
        // Two-pass decode with downsampling to the slot size
        // (device px), so big photos do not exhaust memory.
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
        var sample = 1
        while (bounds.outWidth / (sample * 2) >= targetW &&
            bounds.outHeight / (sample * 2) >= targetH
        ) {
            sample *= 2
        }
        val opts = BitmapFactory.Options().apply { inSampleSize = sample }
        return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts)
    }

    override fun onDraw(canvas: Canvas) {
        val saveCount = canvas.save()
        try {
            canvas.scale(scale, scale)
        for (op in ops) {
            when (op) {
                is PaintCommand.Transform -> {
                    canvas.translate(op.cx, op.cy)
                    canvas.scale(op.sx, op.sy)
                    canvas.rotate(op.deg)
                    canvas.translate(-op.cx, -op.cy)
                }
                PaintCommand.Save -> canvas.save()
                PaintCommand.Restore -> canvas.restore()
                is PaintCommand.Clip -> canvas.clipRect(
                    op.x, op.y, op.x + op.width, op.y + op.height,
                )
                is PaintCommand.Fill -> {
                    fillPaint.color = op.argb
                    canvas.drawRect(op.x, op.y, op.x + op.width, op.y + op.height, fillPaint)
                }
                is PaintCommand.RoundFill -> {
                    fillPaint.color = op.argb
                    canvas.drawRoundRect(
                        op.x, op.y, op.x + op.width, op.y + op.height,
                        op.radius, op.radius, fillPaint,
                    )
                }
                is PaintCommand.LinearGradientCmd -> {
                    val rad = Math.toRadians(op.angleDeg.toDouble())
                    val dx = kotlin.math.sin(rad).toFloat()
                    val dy = -kotlin.math.cos(rad).toFloat()
                    val cx = op.x + op.width / 2f
                    val cy = op.y + op.height / 2f
                    val half = (kotlin.math.abs(op.width * dx) +
                        kotlin.math.abs(op.height * dy)) / 2f
                    val colors = IntArray(op.stops.size) { op.stops[it].second }
                    val positions = FloatArray(op.stops.size)
                    var prev = 0f
                    for (i in op.stops.indices) {
                        prev = maxOf(prev, op.stops[i].first.coerceIn(0f, 1f))
                        positions[i] = prev
                    }
                    fillPaint.shader = LinearGradient(
                        cx - dx * half, cy - dy * half,
                        cx + dx * half, cy + dy * half,
                        colors, positions, Shader.TileMode.CLAMP,
                    )
                    canvas.drawRect(op.x, op.y, op.x + op.width, op.y + op.height, fillPaint)
                    fillPaint.shader = null
                }
                is PaintCommand.RoundStroke -> {
                    strokePaint.color = op.argb
                    strokePaint.strokeWidth = op.strokeWidth
                    val half = op.strokeWidth / 2f
                    canvas.drawRoundRect(
                        op.x + half, op.y + half,
                        op.x + op.width - half, op.y + op.height - half,
                        (op.radius - half).coerceAtLeast(0f),
                        (op.radius - half).coerceAtLeast(0f),
                        strokePaint,
                    )
                }
                is PaintCommand.Image -> {
                    val bmp = bitmapFor(op)
                    if (bmp != null) {
                        val r = NativePaintParser.fitRects(
                            bmp.width.toFloat(), bmp.height.toFloat(),
                            1f / scale, op.width, op.height, op.fit,
                            op.posX / 10000f, op.posY / 10000f,
                        )
                        imageSrc.set(r[0].toInt(), r[1].toInt(), r[2].toInt(), r[3].toInt())
                        imageDst.set(op.x + r[4], op.y + r[5], op.x + r[6], op.y + r[7])
                        val saved = canvas.save()
                        canvas.clipRect(op.x, op.y, op.x + op.width, op.y + op.height)
                        canvas.drawBitmap(bmp, imageSrc, imageDst, imagePaint)
                        canvas.restoreToCount(saved)
                    }
                    // No bitmap yet: the gray placeholder and
                    // alt text under this op stay visible.
                }
                is PaintCommand.Link -> {
                    // Metadata only; hit-tested in onTouchEvent.
                }
                is PaintCommand.Text -> {
                    textPaint.color = op.argb
                    textPaint.textSize = op.fontSize
                    val face = when {
                        op.weight >= 600 && op.italic -> boldItalicTypeface
                        op.weight >= 600 -> boldTypeface
                        op.italic -> italicTypeface
                        else -> Typeface.DEFAULT
                    }
                    if (textPaint.typeface !== face) textPaint.typeface = face
                    // Rect y is the top of the (1.2em) line box;
                    // drawText wants a baseline.
                    canvas.drawText(op.text, op.x, op.y + op.fontSize * 1.2f, textPaint)
                }
            }
        }
        } finally {
            canvas.restoreToCount(saveCount)
        }
    }

    private var downX = 0f
    private var downY = 0f
    private var downTime = 0L
    private var longPressFired = false

    private val longPressRunnable = Runnable {
        if (longPressFired) return@Runnable
        val url = linkAt(downX, downY)
        if (url != null && linkLongPressHandler != null) {
            longPressFired = true
            performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
            linkLongPressHandler?.invoke(url)
            return@Runnable
        }
        if (textLongPressHandler != null) {
            NativePaintParser.wordAt(ops, downX / scale, downY / scale)?.let { word ->
                longPressFired = true
                performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                textLongPressHandler?.invoke(word)
            }
        }
    }

    /**
     * Tap (little movement, short duration) on a link area
     * invokes [linkClickHandler]. Drags still scroll: the
     * enclosing ScrollView intercepts once the touch slop is
     * exceeded, long before ACTION_UP.
     */
    override fun onTouchEvent(event: MotionEvent): Boolean {
        val slop = ViewConfiguration.get(context).scaledTouchSlop
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                downX = event.x
                downY = event.y
                downTime = event.eventTime
                longPressFired = false
                removeCallbacks(longPressRunnable)
                postDelayed(
                    longPressRunnable,
                    ViewConfiguration.getLongPressTimeout().toLong(),
                )
                return true
            }
            MotionEvent.ACTION_MOVE -> {
                val dx = event.x - downX
                val dy = event.y - downY
                if (dx * dx + dy * dy > slop * slop) {
                    // Scrolling: cancel any pending long-press.
                    removeCallbacks(longPressRunnable)
                }
            }
            MotionEvent.ACTION_UP -> {
                removeCallbacks(longPressRunnable)
                if (longPressFired) return true
                val dx = event.x - downX
                val dy = event.y - downY
                if (dx * dx + dy * dy <= slop * slop &&
                    event.eventTime - downTime <= TAP_TIMEOUT_MS
                ) {
                    linkAt(event.x, event.y)?.let { url ->
                        performClick()
                        linkClickHandler?.invoke(url, event.x / scale, event.y / scale)
                        return true
                    }
                }
            }
            MotionEvent.ACTION_CANCEL -> {
                removeCallbacks(longPressRunnable)
            }
        }
        return super.onTouchEvent(event)
    }

    override fun performClick(): Boolean {
        super.performClick()
        return true
    }

    /** Topmost (last-painted) link containing the point, if any.
     *  Coordinates are device px (touch space); converted here. */
    fun linkAt(x: Float, y: Float): String? {
        val lx = x / scale
        val ly = y / scale
        for (i in links.indices.reversed()) {
            val l = links[i]
            if (lx >= l.x && lx < l.x + l.width && ly >= l.y && ly < l.y + l.height) {
                return l.url
            }
        }
        return null
    }

    private companion object {
        const val TAP_TIMEOUT_MS = 600L
    }
}
