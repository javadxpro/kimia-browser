package org.kimia.browser.ui.flutter

import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine

/**
 * Hosts the embedded Flutter module (flutter_ui/) inside the Kotlin app.
 * The Dart side talks to the Kotlin core through [KimiaFlutterBridge]
 * on the `kimia/host` MethodChannel.
 */
class KimiaFlutterActivity : FlutterActivity() {
    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        KimiaFlutterBridge.register(this, flutterEngine.dartExecutor.binaryMessenger)
    }
}
