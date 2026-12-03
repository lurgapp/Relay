package dev.relay.mesh.ui.theme

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

enum class RelayThemeMode { System, Light, Dark }

object ThemeController {
    private const val PREFS = "relay_appearance"
    private const val KEY_MODE = "theme_mode"
    private const val KEY_AMOLED = "amoled"

    private val _mode = MutableStateFlow(RelayThemeMode.System)
    val mode: StateFlow<RelayThemeMode> = _mode.asStateFlow()
    private val _amoled = MutableStateFlow(true)
    val amoled: StateFlow<Boolean> = _amoled.asStateFlow()

    fun init(context: Context) {
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        _mode.value = runCatching {
            RelayThemeMode.valueOf(prefs.getString(KEY_MODE, RelayThemeMode.System.name)!!)
        }.getOrDefault(RelayThemeMode.System)
        _amoled.value = prefs.getBoolean(KEY_AMOLED, true)
    }

    fun setMode(context: Context, mode: RelayThemeMode) {
        _mode.value = mode
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit().putString(KEY_MODE, mode.name).apply()
    }

    fun setAmoled(context: Context, enabled: Boolean) {
        _amoled.value = enabled
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit().putBoolean(KEY_AMOLED, enabled).apply()
    }
}
