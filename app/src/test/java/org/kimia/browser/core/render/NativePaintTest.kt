package org.kimia.browser.core.render

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class NativePaintTest {

    @Test
    fun parse_fill_and_text_lines() {
        val ops = NativePaintParser.parse(
            "F 8.00 8.00 100.50 20.00 FF0000\n" +
                "T 10.00 12.00 16.00 000000 Hello\\nWorld\n"
        )
        assertEquals(2, ops.size)
        val fill = ops[0] as PaintCommand.Fill
        assertEquals(8f, fill.x)
        assertEquals(100.5f, fill.width, 0.001f)
        assertEquals(0xFFFF0000.toInt(), fill.argb)
        val text = ops[1] as PaintCommand.Text
        assertEquals(16f, text.fontSize)
        assertEquals(0xFF000000.toInt(), text.argb)
        assertEquals("Hello\nWorld", text.text)
    }

    @Test
    fun parse_skips_malformed_lines() {
        val ops = NativePaintParser.parse(
            "\nX nonsense\nF notanumber 1 2 3 FF0000\nT 1.00 2.00 12.00 000000 ok\n"
        )
        assertEquals(1, ops.size)
        assertTrue(ops[0] is PaintCommand.Text)
    }

    @Test
    fun content_height_covers_all_ops() {
        val ops = NativePaintParser.parse(
            "F 0.00 10.00 5.00 30.00 112233\nT 0.00 0.00 20.00 000000 x\n"
        )
        // Fill bottom 40 > text bottom 24.
        assertEquals(40f, NativePaintParser.contentHeight(ops), 0.001f)
        assertEquals(0f, NativePaintParser.contentHeight(emptyList()), 0.001f)
    }

    @Test
    fun decode_js_string_handles_escapes_and_null() {
        assertEquals("<p>a\nb</p>", NativePaintParser.decodeJsString("\"<p>a\\nb</p>\""))
        assertEquals("AB", NativePaintParser.decodeJsString("\"\\u0041\\u0042\""))
        assertEquals("q\"q", NativePaintParser.decodeJsString("\"q\\\"q\""))
        assertNull(NativePaintParser.decodeJsString("null"))
        assertNull(NativePaintParser.decodeJsString(null))
        assertEquals("plain", NativePaintParser.decodeJsString("plain"))
    }
}
