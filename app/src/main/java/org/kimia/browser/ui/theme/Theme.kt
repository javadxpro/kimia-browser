package org.kimia.browser.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.sp
import org.kimia.browser.core.settings.BrowserSettings

/** Accent palette offered in Appearance settings. */
val ACCENTS: List<Pair<String, Color>> = listOf(
    "Indigo" to Color(0xFF5B6ABF),
    "Teal" to Color(0xFF0E7C7B),
    "Emerald" to Color(0xFF1E8E5A),
    "Amber" to Color(0xFFB7791F),
    "Rose" to Color(0xFFC2437A),
    "Violet" to Color(0xFF7C4DBE),
    "Cyan" to Color(0xFF0E7490),
    "Slate" to Color(0xFF546E7A)
)

val LocalLargeTouchTargets = androidx.compose.runtime.staticCompositionLocalOf { false }
val LocalReduceAnimations = androidx.compose.runtime.staticCompositionLocalOf { false }

@Composable
fun KimiaTheme(
    settings: BrowserSettings,
    content: @Composable () -> Unit
) {
    val systemDark = isSystemInDarkTheme()
    val dark = when (settings.themeMode) {
        BrowserSettings.THEME_DARK -> true
        BrowserSettings.THEME_LIGHT -> false
        else -> systemDark
    }
    val accent = Color(settings.accentColorArgb.toInt())
    val highContrast = settings.highContrast

    val colorScheme = if (dark) {
        darkColorScheme(
            primary = if (highContrast) accent.copy(alpha = 1f) else accent,
            onPrimary = Color.White,
            secondary = accent,
            background = if (highContrast) Color.Black else Color(0xFF12141A),
            surface = if (highContrast) Color.Black else Color(0xFF1B1F2A),
            surfaceVariant = Color(0xFF262B38),
            onBackground = Color.White,
            onSurface = Color.White,
            onSurfaceVariant = if (highContrast) Color.White else Color(0xFFB9C0CC),
            outline = Color(0xFF4A5163),
            error = Color(0xFFFF6B6B)
        )
    } else {
        lightColorScheme(
            primary = accent,
            onPrimary = Color.White,
            secondary = accent,
            background = if (highContrast) Color.White else Color(0xFFF7F8FA),
            surface = if (highContrast) Color.White else Color.White,
            surfaceVariant = Color(0xFFE8EBF0),
            onBackground = if (highContrast) Color.Black else Color(0xFF171A21),
            onSurface = if (highContrast) Color.Black else Color(0xFF171A21),
            onSurfaceVariant = Color(0xFF556072),
            outline = Color(0xFFC4CBD6),
            error = Color(0xFFC62828)
        )
    }

    val baseTypography = Typography(
        bodyLarge = TextStyle(fontFamily = FontFamily.Default, fontWeight = FontWeight.Normal, fontSize = 16.sp),
        bodyMedium = TextStyle(fontFamily = FontFamily.Default, fontWeight = FontWeight.Normal, fontSize = 14.sp),
        titleLarge = TextStyle(fontFamily = FontFamily.Default, fontWeight = FontWeight.SemiBold, fontSize = 22.sp),
        titleMedium = TextStyle(fontFamily = FontFamily.Default, fontWeight = FontWeight.SemiBold, fontSize = 16.sp),
        labelLarge = TextStyle(fontFamily = FontFamily.Default, fontWeight = FontWeight.Medium, fontSize = 14.sp)
    )

    val systemDensity = LocalDensity.current
    val fontScale = (settings.appFontScalePercent.coerceIn(80, 200) / 100f)
    val density = Density(
        density = systemDensity.density,
        fontScale = systemDensity.fontScale * fontScale
    )

    CompositionLocalProvider(
        LocalDensity provides density,
        LocalLargeTouchTargets provides settings.largeTouchTargets,
        LocalReduceAnimations provides settings.reduceAnimations
    ) {
        MaterialTheme(
            colorScheme = colorScheme,
            typography = baseTypography,
            content = content
        )
    }
}
