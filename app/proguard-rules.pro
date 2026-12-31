# Room keeps generated implementations; keep entity classes reachable.
-keep class org.kimia.browser.core.model.** { *; }
-keep class org.kimia.browser.data.db.** { *; }

# ZXing is used reflectively nowhere, but keep its public API for safety.
-dontwarn com.google.zxing.**
