package org.kimia.browser.data.prefs

import android.content.Context
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import org.kimia.browser.core.settings.BrowserSettings
import java.io.IOException

private val Context.settingsDataStore by preferencesDataStore(name = "kimia_settings")

/**
 * DataStore-backed persistence for [BrowserSettings] (stored as JSON so the
 * schema can evolve without migrations). All reads/writes are Flow-based.
 */
class SettingsStore(private val context: Context) {

    private val key = stringPreferencesKey("browser_settings_json")

    val settingsFlow: Flow<BrowserSettings> = context.settingsDataStore.data
        .catch { e ->
            if (e is IOException) emit(androidx.datastore.preferences.core.emptyPreferences()) else throw e
        }
        .map { prefs ->
            val json = prefs[key]
            if (json == null) BrowserSettings.DEFAULT
            else BrowserSettings.fromJson(json) ?: BrowserSettings.DEFAULT
        }

    suspend fun current(): BrowserSettings = settingsFlow.first()

    suspend fun save(settings: BrowserSettings) {
        // Synchronous mirror read by MainActivity.attachBaseContext before
        // DataStore is available (app language selection).
        context.getSharedPreferences("kimia_mirror", Context.MODE_PRIVATE)
            .edit()
            .putString("app_language", settings.appLanguage)
            .putBoolean("native_engine", settings.nativeEngine)
            .apply()
        context.settingsDataStore.edit { prefs ->
            prefs[key] = settings.toJson()
        }
    }

    /** Applies a mutation and persists atomically. */
    suspend fun update(transform: (BrowserSettings) -> BrowserSettings) {
        val next = transform(current())
        save(next)
    }

    suspend fun resetToDefaults() = save(BrowserSettings.DEFAULT)

}
