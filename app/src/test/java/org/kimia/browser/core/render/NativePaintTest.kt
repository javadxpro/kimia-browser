package org.kimia.browser.core.render

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class NativePaintTest {

    @Test
    fun parse_round_fill_line() {
        val ops = NativePaintParser.parse(
            "G 8.00 10.00 100.00 50.00 12.50 112233FF\n" +
                "F 1.00 2.00 3.00 4.00 000000FF",
        )
        assertEquals(2, ops.size)
        val g = ops[0] as PaintCommand.RoundFill
        assertEquals(8f, g.x, 0.001f)
        assertEquals(50f, g.height, 0.001f)
        assertEquals(12.5f, g.radius, 0.001f)
        assertEquals(0x112233.toInt(), g.argb and 0xFFFFFF)
        assertEquals(0xFF, g.argb ushr 24)
        assertTrue(ops[1] is PaintCommand.Fill)
        assertEquals(60f, NativePaintParser.contentHeight(ops), 0.001f)
    }

    @Test
    fun parse_image_line_and_resolve_sources() {
        val ops = NativePaintParser.parse(
            "I 8.00 10.00 100.00 50.00 2 images/pic.png",
        )
        assertEquals(1, ops.size)
        val img = ops[0] as PaintCommand.Image
        assertEquals(8f, img.x, 0.001f)
        assertEquals("images/pic.png", img.url)
        assertEquals(2, img.fit)
        assertEquals(60f, NativePaintParser.contentHeight(ops), 0.001f)
        // Resolution against the page URL.
        assertEquals(
            "https://example.com/a/images/pic.png",
            NativePaintParser.resolveImageSource(
                "https://example.com/a/page.html", "images/pic.png",
            ),
        )
        assertEquals(
            "https://cdn.example.com/x.png",
            NativePaintParser.resolveImageSource(
                "https://example.com/a/page.html", "//cdn.example.com/x.png",
            ),
        )
        val dataUri = "data:image/png;base64,iVBORw0KGgo="
        assertEquals(
            dataUri,
            NativePaintParser.resolveImageSource("https://example.com/", dataUri),
        )
        assertNull(NativePaintParser.resolveImageSource(null, ""))
        assertNull(NativePaintParser.resolveImageSource(null, "relative.png"))
    }

    @Test
    fun image_position_parsed_and_applied() {
        // New protocol: fit, posX, posY (percent*100), url.
        val ops = NativePaintParser.parse(
            "I 8.00 10.00 100.00 50.00 2 10000 0 bg.png",
        )
        val img = ops[0] as PaintCommand.Image
        assertEquals(10000, img.posX)
        assertEquals(0, img.posY)
        assertEquals("bg.png", img.url)
        assertEquals(2, img.fit)
        // Cover crop pinned to the right edge at posX=1.
        val coverRight = NativePaintParser.fitRects(400f, 200f, 1f, 100f, 100f, 2, 1f, 0f)
        assertEquals(200f, coverRight[0], 0.001f)
        assertEquals(400f, coverRight[2], 0.001f)
        // Contain at top-left.
        val containTl = NativePaintParser.fitRects(400f, 200f, 1f, 100f, 100f, 1, 0f, 0f)
        assertEquals(0f, containTl[4], 0.001f)
        assertEquals(0f, containTl[5], 0.001f)
        assertEquals(50f, containTl[7], 0.001f)
    }

    @Test
    fun fit_rects_cover_contain_none() {
        // Cover: 400x200 into 100x100 crops width to 200 centered.
        val cover = NativePaintParser.fitRects(400f, 200f, 1f, 100f, 100f, 2)
        assertEquals(100f, cover[0], 0.001f)
        assertEquals(300f, cover[2], 0.001f)
        assertEquals(0f, cover[4], 0.001f)
        assertEquals(100f, cover[6], 0.001f)
        // Contain: letterbox to 100x50 centered vertically.
        val contain = NativePaintParser.fitRects(400f, 200f, 1f, 100f, 100f, 1)
        assertEquals(0f, contain[4], 0.001f)
        assertEquals(25f, contain[5], 0.001f)
        assertEquals(100f, contain[6], 0.001f)
        assertEquals(75f, contain[7], 0.001f)
        // None: natural size 40x20 centered in 100x100.
        val none = NativePaintParser.fitRects(40f, 20f, 1f, 100f, 100f, 3)
        assertEquals(30f, none[4], 0.001f)
        assertEquals(40f, none[5], 0.001f)
        assertEquals(70f, none[6], 0.001f)
        assertEquals(60f, none[7], 0.001f)
        // Scale-down: small bitmap behaves as none...
        val sdSmall = NativePaintParser.fitRects(40f, 20f, 1f, 100f, 100f, 4)
        assertEquals(30f, sdSmall[4], 0.001f)
        // ...large bitmap behaves as contain.
        val sdBig = NativePaintParser.fitRects(400f, 200f, 1f, 100f, 100f, 4)
        assertEquals(75f, sdBig[7], 0.001f)
        // Fill (default): full source, full dest.
        val fill = NativePaintParser.fitRects(400f, 200f, 1f, 100f, 100f, 0)
        assertEquals(400f, fill[2], 0.001f)
        assertEquals(100f, fill[6], 0.001f)
    }

    @Test
    fun word_at_finds_long_pressed_word() {
        // font 10px -> char advance 6px; "hello world" starts at x=100.
        val ops = NativePaintParser.parse(
            "T 100.00 50.00 10.00 FF000000 hello world",
        )
        // x=103 -> index 0 ("hello"); x=140 -> index 6 ("world").
        assertEquals("hello", NativePaintParser.wordAt(ops, 103f, 55f))
        assertEquals("world", NativePaintParser.wordAt(ops, 140f, 55f))
        // Outside the text rect: nothing.
        assertNull(NativePaintParser.wordAt(ops, 90f, 55f))
        assertNull(NativePaintParser.wordAt(ops, 103f, 200f))
        assertNull(NativePaintParser.wordAt(emptyList(), 103f, 55f))
    }

    @Test
    fun parse_transform_line() {
        val ops = NativePaintParser.parse("X 58.00 33.00 2.00 0.50 90.00")
        assertEquals(1, ops.size)
        val t = ops[0] as PaintCommand.Transform
        assertEquals(58f, t.cx, 0.001f)
        assertEquals(33f, t.cy, 0.001f)
        assertEquals(2f, t.sx, 0.001f)
        assertEquals(0.5f, t.sy, 0.001f)
        assertEquals(90f, t.deg, 0.001f)
        // Transform alone does not extend content height.
        assertEquals(0f, NativePaintParser.contentHeight(ops), 0.001f)
    }

    @Test
    fun parse_linear_gradient_line() {
        val ops = NativePaintParser.parse(
            "D 8.00 10.00 100.00 50.00 90.00 3 0.00 FF0000FF 0.50 00FF0080 1.00 0000FFFF",
        )
        assertEquals(1, ops.size)
        val g = ops[0] as PaintCommand.LinearGradientCmd
        assertEquals(90f, g.angleDeg, 0.001f)
        assertEquals(3, g.stops.size)
        assertEquals(0f, g.stops[0].first, 0.001f)
        assertEquals(0xFF0000, g.stops[0].second and 0xFFFFFF)
        assertEquals(0.5f, g.stops[1].first, 0.001f)
        assertEquals(0x80, g.stops[1].second ushr 24)
        assertEquals(60f, NativePaintParser.contentHeight(ops), 0.001f)
        // Malformed (one stop) is skipped.
        val bad = NativePaintParser.parse("D 0.00 0.00 10.00 10.00 180.00 1 0.00 FF0000FF")
        assertEquals(0, bad.size)
    }

    @Test
    fun parse_round_stroke_line() {
        val ops = NativePaintParser.parse(
            "K 8.00 10.00 100.00 50.00 12.00 3.00 FF0000FF",
        )
        assertEquals(1, ops.size)
        val k = ops[0] as PaintCommand.RoundStroke
        assertEquals(8f, k.x, 0.001f)
        assertEquals(12f, k.radius, 0.001f)
        assertEquals(3f, k.strokeWidth, 0.001f)
        assertEquals(0xFF0000, k.argb and 0xFFFFFF)
        assertEquals(60f, NativePaintParser.contentHeight(ops), 0.001f)
    }

    @Test
    fun parse_text_font_field_weight_italic() {
        val ops = NativePaintParser.parse(
            "T 1.00 2.00 16.00:700:i FF0000 bolditalic\n" +
                "T 3.00 4.00 12.00 000000 plain\n" +
                "T 5.00 6.00 14.00:300 112233 light",
        )
        assertEquals(3, ops.size)
        val a = ops[0] as PaintCommand.Text
        assertEquals(16f, a.fontSize, 0.001f)
        assertEquals(700, a.weight)
        assertTrue(a.italic)
        assertEquals("bolditalic", a.text)
        val b = ops[1] as PaintCommand.Text
        assertEquals(400, b.weight)
        assertTrue(!b.italic)
        val c = ops[2] as PaintCommand.Text
        assertEquals(300, c.weight)
        assertTrue(!c.italic)
    }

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

    @Test
    fun parse_save_clip_restore_balances() {
        val ops = NativePaintParser.parse(
            "S\nC 8.00 8.00 100.00 50.00\nF 0.00 0.00 10.00 10.00 FF0000\nR\n"
        )
        assertEquals(4, ops.size)
        assertTrue(ops[0] is PaintCommand.Save)
        val clip = ops[1] as PaintCommand.Clip
        assertEquals(100f, clip.width, 0.001f)
        assertTrue(ops[3] is PaintCommand.Restore)

        // Unbalanced save at the end: it and its tail are dropped.
        val unbalanced = NativePaintParser.parse(
            "F 0.00 0.00 10.00 10.00 FF0000\nS\nC 1.00 1.00 5.00 5.00\n"
        )
        assertEquals(1, unbalanced.size)
        assertTrue(unbalanced[0] is PaintCommand.Fill)

        // Lone restore is dropped.
        val lone = NativePaintParser.parse(
            "R\nF 0.00 0.00 10.00 10.00 FF0000\n"
        )
        assertEquals(1, lone.size)
    }

    @Test
    fun parse_link_lines() {
        val ops = NativePaintParser.parse(
            "T 8.00 8.00 16.00 000000 go\n" +
                "L 8.00 8.00 38.40 19.20 https://example.com/x\n" +
                "L 0.00 20.00 10.00 10.00 /relative path\n"
        )
        assertEquals(3, ops.size)
        val link = ops[1] as PaintCommand.Link
        assertEquals(8f, link.x)
        assertEquals(38.4f, link.width, 0.001f)
        assertEquals("https://example.com/x", link.url)
        // URLs keep their spaces (split limit).
        val rel = ops[2] as PaintCommand.Link
        assertEquals("/relative path", rel.url)
        // Link bottoms count toward content height.
        assertEquals(30f, NativePaintParser.contentHeight(ops), 0.001f)
    }

    @Test
    fun parse_eight_digit_rgba_colors() {
        val ops = NativePaintParser.parse("F 0.00 0.00 10.00 10.00 FF000080\n")
        assertEquals(1, ops.size)
        val fill = ops[0] as PaintCommand.Fill
        // RRGGBBAA -> ARGB: alpha 0x80 over opaque red.
        assertEquals((0x80 shl 24) or 0xFF0000, fill.argb)
    }
}
