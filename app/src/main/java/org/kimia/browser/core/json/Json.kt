package org.kimia.browser.core.json

/**
 * Minimal, dependency-free JSON value model, parser and writer.
 *
 * Used for tab-session snapshots and backup files so that the browser core
 * stays free of serialization libraries. Supports objects, arrays, strings,
 * numbers, booleans and null. Numbers are kept as [Double] (integers round-trip
 * through [JsonNumber.longValue] / [JsonNumber.intValue]).
 */
sealed interface JsonValue

data class JsonObject(val entries: LinkedHashMap<String, JsonValue> = LinkedHashMap()) : JsonValue {
    fun get(key: String): JsonValue? = entries[key]
    fun getString(key: String): String? = (entries[key] as? JsonString)?.value
    fun getLong(key: String): Long? = (entries[key] as? JsonNumber)?.longValue
    fun getInt(key: String): Int? = (entries[key] as? JsonNumber)?.intValue
    fun getBoolean(key: String): Boolean? = (entries[key] as? JsonBoolean)?.value
    fun getArray(key: String): List<JsonValue>? = (entries[key] as? JsonArray)?.items
    fun getObject(key: String): JsonObject? = entries[key] as? JsonObject

    fun put(key: String, value: JsonValue) = apply { entries[key] = value }
    fun put(key: String, value: String?) = apply { entries[key] = if (value == null) JsonNull else JsonString(value) }
    fun put(key: String, value: Long?) = apply { entries[key] = if (value == null) JsonNull else JsonNumber(value.toDouble()) }
    fun put(key: String, value: Int?) = apply { entries[key] = if (value == null) JsonNull else JsonNumber(value.toDouble()) }
    fun put(key: String, value: Boolean?) = apply { entries[key] = if (value == null) JsonNull else JsonBoolean(value) }
    fun put(key: String, value: List<JsonValue>) = apply { entries[key] = JsonArray(value) }
}

data class JsonArray(val items: List<JsonValue> = emptyList()) : JsonValue {
    fun strings(): List<String> = items.mapNotNull { (it as? JsonString)?.value }
    fun objects(): List<JsonObject> = items.mapNotNull { it as? JsonObject }
}

data class JsonString(val value: String) : JsonValue
data class JsonNumber(val value: Double) : JsonValue {
    val longValue: Long get() = value.toLong()
    val intValue: Int get() = value.toInt()
}

data class JsonBoolean(val value: Boolean) : JsonValue
object JsonNull : JsonValue

class JsonParseException(message: String) : Exception(message)

object Json {
    fun parse(text: String): JsonValue {
        val parser = Parser(text)
        val value = parser.parseValue()
        parser.skipWhitespace()
        if (!parser.isAtEnd()) throw JsonParseException("Trailing content at index ${parser.pos}")
        return value
    }

    fun stringify(value: JsonValue): String {
        val sb = StringBuilder()
        write(value, sb, 0)
        return sb.toString()
    }

    private fun write(value: JsonValue, sb: StringBuilder, indent: Int) {
        when (value) {
            is JsonObject -> {
                if (value.entries.isEmpty()) { sb.append("{}"); return }
                sb.append("{\n")
                val items = value.entries.entries.toList()
                items.forEachIndexed { index, (key, v) ->
                    sb.append("  ".repeat(indent + 1))
                    writeString(key, sb)
                    sb.append(": ")
                    write(v, sb, indent + 1)
                    if (index < items.size - 1) sb.append(",")
                    sb.append("\n")
                }
                sb.append("  ".repeat(indent)).append("}")
            }
            is JsonArray -> {
                if (value.items.isEmpty()) { sb.append("[]"); return }
                sb.append("[\n")
                value.items.forEachIndexed { index, item ->
                    sb.append("  ".repeat(indent + 1))
                    write(item, sb, indent + 1)
                    if (index < value.items.size - 1) sb.append(",")
                    sb.append("\n")
                }
                sb.append("  ".repeat(indent)).append("]")
            }
            is JsonString -> writeString(value.value, sb)
            is JsonNumber -> {
                val d = value.value
                if (d == d.toLong().toDouble() && !d.isInfinite()) sb.append(d.toLong().toString()) else sb.append(d.toString())
            }
            is JsonBoolean -> sb.append(if (value.value) "true" else "false")
            JsonNull -> sb.append("null")
        }
    }

    private fun writeString(s: String, sb: StringBuilder) {
        sb.append('"')
        for (c in s) {
            when (c) {
                '"' -> sb.append("\\\"")
                '\\' -> sb.append("\\\\")
                '\n' -> sb.append("\\n")
                '\r' -> sb.append("\\r")
                '\t' -> sb.append("\\t")
                '\b' -> sb.append("\\b")
                '\u000C' -> sb.append("\\f")
                else -> if (c < ' ') sb.append(String.format("\\u%04x", c.code)) else sb.append(c)
            }
        }
        sb.append('"')
    }

    private class Parser(private val text: String) {
        var pos = 0
        fun isAtEnd(): Boolean = pos >= text.length

        fun skipWhitespace() {
            while (pos < text.length && text[pos].isWhitespace()) pos++
        }

        fun parseValue(): JsonValue {
            skipWhitespace()
            if (isAtEnd()) throw JsonParseException("Unexpected end of input")
            return when (text[pos]) {
                '{' -> parseObject()
                '[' -> parseArray()
                '"' -> JsonString(parseString())
                't' -> { expect("true"); JsonBoolean(true) }
                'f' -> { expect("false"); JsonBoolean(false) }
                'n' -> { expect("null"); JsonNull }
                else -> parseNumber()
            }
        }

        private fun expect(literal: String) {
            if (!text.startsWith(literal, pos)) throw JsonParseException("Expected '$literal' at index $pos")
            pos += literal.length
        }

        private fun parseObject(): JsonObject {
            pos++ // {
            val obj = JsonObject()
            skipWhitespace()
            if (!isAtEnd() && text[pos] == '}') { pos++; return obj }
            while (true) {
                skipWhitespace()
                if (isAtEnd() || text[pos] != '"') throw JsonParseException("Expected string key at index $pos")
                val key = parseString()
                skipWhitespace()
                if (isAtEnd() || text[pos] != ':') throw JsonParseException("Expected ':' at index $pos")
                pos++
                obj.entries[key] = parseValue()
                skipWhitespace()
                if (isAtEnd()) throw JsonParseException("Unterminated object")
                when (text[pos]) {
                    ',' -> pos++
                    '}' -> { pos++; return obj }
                    else -> throw JsonParseException("Expected ',' or '}' at index $pos")
                }
            }
        }

        private fun parseArray(): JsonArray {
            pos++ // [
            val items = mutableListOf<JsonValue>()
            skipWhitespace()
            if (!isAtEnd() && text[pos] == ']') { pos++; return JsonArray(items) }
            while (true) {
                items.add(parseValue())
                skipWhitespace()
                if (isAtEnd()) throw JsonParseException("Unterminated array")
                when (text[pos]) {
                    ',' -> pos++
                    ']' -> { pos++; return JsonArray(items) }
                    else -> throw JsonParseException("Expected ',' or ']' at index $pos")
                }
            }
        }

        private fun parseString(): String {
            pos++ // opening quote
            val sb = StringBuilder()
            while (true) {
                if (isAtEnd()) throw JsonParseException("Unterminated string")
                val c = text[pos++]
                when (c) {
                    '"' -> return sb.toString()
                    '\\' -> {
                        if (isAtEnd()) throw JsonParseException("Unterminated escape")
                        when (val e = text[pos++]) {
                            '"' -> sb.append('"')
                            '\\' -> sb.append('\\')
                            '/' -> sb.append('/')
                            'b' -> sb.append('\b')
                            'f' -> sb.append('\u000C')
                            'n' -> sb.append('\n')
                            'r' -> sb.append('\r')
                            't' -> sb.append('\t')
                            'u' -> {
                                if (pos + 4 > text.length) throw JsonParseException("Bad unicode escape")
                                val hex = text.substring(pos, pos + 4)
                                sb.append(hex.toInt(16).toChar())
                                pos += 4
                            }
                            else -> throw JsonParseException("Invalid escape '\\$e'")
                        }
                    }
                    else -> sb.append(c)
                }
            }
        }

        private fun parseNumber(): JsonNumber {
            val start = pos
            if (!isAtEnd() && text[pos] == '-') pos++
            while (!isAtEnd() && (text[pos].isDigit() || text[pos] in ".eE+-")) pos++
            if (start == pos) throw JsonParseException("Invalid value at index $start")
            val num = text.substring(start, pos).toDoubleOrNull()
                ?: throw JsonParseException("Invalid number at index $start")
            return JsonNumber(num)
        }
    }
}
