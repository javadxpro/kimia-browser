pluginManagement {
    // The Flutter Gradle plugin (dev.flutter.flutter-gradle-plugin) ships
    // inside the Flutter SDK; composite-build it so the embedded Flutter
    // module (:flutter) can apply it by id. The SDK path comes from
    // local.properties (flutter.sdk) or the FLUTTER_ROOT env var; CI writes
    // local.properties before the Gradle steps. See flutter_ui/README.md.
    // (Fully-qualified java.util.Properties: top-level imports in the
    // settings script are unreliable under the Kotlin DSL plugin.)
    val flutterSdkPath = java.util.Properties().run {
        val localProps = rootDir.resolve("local.properties")
        if (localProps.exists()) load(localProps.inputStream())
        getProperty("flutter.sdk") ?: System.getenv("FLUTTER_ROOT") ?: ""
    }
    if (flutterSdkPath.isNotBlank()) {
        includeBuild("$flutterSdkPath/packages/flutter_tools/gradle")
    }
    repositories {
        google {
            content {
                includeGroupByRegex("com\\.android.*")
                includeGroupByRegex("com\\.google.*")
                includeGroupByRegex("androidx.*")
            }
        }
        mavenCentral()
        gradlePluginPortal()
    }
}
plugins {
    // Loads Flutter plugins (and the :flutter_debug/:flutter_profile/
    // :flutter_release engine projects) from the Flutter SDK composite
    // build declared above.
    id("dev.flutter.flutter-plugin-loader") version "1.0.0"
}
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}
rootProject.name = "KIMIA-Browser"
include(":app")
include(":flutter")
// The generated library project lives in .android/Flutter (see
// flutter_ui/.android/include_flutter.groovy in the scaffold); its
// build.gradle reads flutter.sdk from .android/local.properties and
// applies the Flutter Gradle plugin from the SDK.
project(":flutter").projectDir = file("flutter_ui/.android/Flutter")
