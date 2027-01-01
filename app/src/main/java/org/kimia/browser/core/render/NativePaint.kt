package org.kimia.browser.core.render

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.util.AttributeSet
import android.view.View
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

    data class Text(
        val x: Float,
        val y: Float,
        val fontSize: Float,
        val argb: Int,
        val text: String,
    ) : PaintCommand
}

/**
 * Parser for the line format produced by the Rust
 * `kimia_layout_paint` entry point: `F x y w h RRGGBB` fills and
 * `T x y font RRGGBB text` text runs (text escapes: `\\`, `\n`,
 * `\r`, `\t`). Malformed lines are skipped. Pure Kotlin — unit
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
        return out
    }

    /** Lowest y covered by any command (0 for an empty list). */
    fun contentHeight(ops: List<PaintCommand>): Float =
        ops.maxOfOrNull { op ->
            when (op) {
                is PaintCommand.Fill -> op.y + op.height
                is PaintCommand.Text -> op.y + op.fontSize * 1.2f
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
        val rgb = hex.trim().toInt(16)
        return (0xFF shl 24) or rgb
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
    private var contentHeightPx: Float = 0f

    private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val textPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        typeface = Typeface.DEFAULT
    }

    fun setPaintList(payload: String?) {
        ops = payload?.let { NativePaintParser.parse(it) } ?: emptyList()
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
            maxOf(contentHeightPx.toInt(), suggestedMinimumHeight),
            heightMeasureSpec,
        )
        setMeasuredDimension(w, h)
    }

    override fun onDraw(canvas: Canvas) {
        for (op in ops) {
            when (op) {
                is PaintCommand.Fill -> {
                    fillPaint.color = op.argb
                    canvas.drawRect(op.x, op.y, op.x + op.width, op.y + op.height, fillPaint)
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
    }
}
