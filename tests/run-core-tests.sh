#!/usr/bin/env bash
# Runs the pure-Kotlin core test suite (tests/CoreTests.kt) without Android SDK.
# Requires a Kotlin compiler (kotlinc) on PATH or KOTLINC_HOME set.
set -euo pipefail
cd "$(dirname "$0")/.."

KOTLINC="${KOTLINC:-kotlinc}"
OUT="${TMPDIR:-/tmp}/kimia-core-tests"
rm -rf "$OUT"
mkdir -p "$OUT/classes"

# Room annotations are compile-time only for the core; generate minimal stubs
# so Models.kt compiles on a plain JVM.
STUBS="$OUT/RoomStubs.kt"
cat > "$STUBS" <<'EOF'
package androidx.room
annotation class Entity(val tableName: String = "", val indices: Array<Index> = [])
annotation class Index(val value: Array<String>, val unique: Boolean = false)
annotation class PrimaryKey(val autoGenerate: Boolean = false)
annotation class ColumnInfo(val defaultValue: String = "")
EOF

find app/src/main/java/org/kimia/browser/core -name '*.kt' > "$OUT/sources.txt"
echo "$STUBS" >> "$OUT/sources.txt"

"$KOTLINC" @"$OUT/sources.txt" -d "$OUT/classes"
"$KOTLINC" -cp "$OUT/classes" -d "$OUT/classes" tests/CoreTests.kt
"$KOTLINC" -cp "$OUT/classes" -d "$OUT/classes" tests/RootCoreTests.kt

KOTLIN_HOME="$(dirname "$(dirname "$(readlink -f "$(command -v "$KOTLINC")")")")"
java -cp "$OUT/classes:$KOTLIN_HOME/lib/kotlin-stdlib.jar" org.kimia.browser.tests.CoreTestsKt
java -cp "$OUT/classes:$KOTLIN_HOME/lib/kotlin-stdlib.jar" org.kimia.browser.tests.RootCoreTestsKt
