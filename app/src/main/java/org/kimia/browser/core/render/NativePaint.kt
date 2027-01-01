package org.kimia.browser.core.render

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.util.AttributeSet
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import org.kimia.browser.core.KimiaCore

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

    data class Text(
        val x: Float,
        val y: Float,
        val fontSize: Float,
        val argb: Int,
        val text: String,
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
                        out += PaintCommand.Text(
                            parts[1].toFloat(),
                            parts[2].toFloat(),
                            parts[3].toFloat(),
                            argb(parts[4]),
                            unescape(parts[5]),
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

    /** Lowest y covered by any command (0 for an empty list). */
    fun contentHeight(ops: List<PaintCommand>): Float =
        ops.maxOfOrNull { op ->
            when (op) {
                is PaintCommand.Fill -> op.y + op.height
                is PaintCommand.RoundFill -> op.y + op.height
                is PaintCommand.Text -> op.y + op.fontSize * 1.2f
                is PaintCommand.Clip -> op.y + op.height
                is PaintCommand.Link -> op.y + op.height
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
    var linkClickHandler: ((String) -> Unit)? = null

    /** Invoked when a link is long-pressed (href unresolved). */
    var linkLongPressHandler: ((String) -> Unit)? = null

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

    private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val textPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        typeface = Typeface.DEFAULT
    }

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

    override fun onDraw(canvas: Canvas) {
        val saveCount = canvas.save()
        try {
            canvas.scale(scale, scale)
        for (op in ops) {
            when (op) {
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
                is PaintCommand.Link -> {
                    // Metadata only; hit-tested in onTouchEvent.
                }
                is PaintCommand.Text -> {
                    textPaint.color = op.argb
                    textPaint.textSize = op.fontSize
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
        if (!longPressFired && linkLongPressHandler != null) {
            linkAt(downX, downY)?.let { url ->
                longPressFired = true
                performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                linkLongPressHandler?.invoke(url)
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
                        linkClickHandler?.invoke(url)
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
