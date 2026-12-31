package org.kimia.browser.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.kimia.browser.core.settings.BrowserSettings

/**
 * KIMIA calm palette: soft sky blue, muted turquoise, gentle teal, misty
 * blue, soft lavender, cool light gray, deep navy and subtle white
 * highlights. The user's chosen accent drives `primary`; containers are
 * derived from the accent by lerping toward white (light theme) or deep
 * navy (dark theme) so every accent stays harmonious, while secondary
 * (turquoise) and tertiary (soft lavender) anchor the identity everywhere.
 */
val ACCENTS: List<Pair<String, Color>> = listOf(
    "Sky" to Color(0xFF4A90C2),
    "Turquoise" to Color(0xFF1FA8A0),
    "Teal" to Color(0xFF17857F),
    "Lavender" to Color(0xFF8B84C7),
    "Misty" to Color(0xFF5B84AE),
    "Emerald" to Color(0xFF2E9E77),
    "Amber" to Color(0xFFB07E28),
    "Rose" to Color(0xFFC05B7E)
)

val LocalLargeTouchTargets = androidx.compose.runtime.staticCompositionLocalOf { false }
val LocalReduceAnimations = androidx.compose.runtime.staticCompositionLocalOf { false }

private val KimiaShapes = Shapes(
    extraSmall = RoundedCornerShape(8.dp),
    small = RoundedCornerShape(12.dp),
    medium = RoundedCornerShape(16.dp),
    large = RoundedCornerShape(20.dp),
    extraLarge = RoundedCornerShape(28.dp)
)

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

    // Shared anchors (deep navy / subtle white highlight of the palette).
    val deepNavy = Color(0xFF152A42)
    val navyCanvas = Color(0xFF0A1424)
    val whiteHighlight = Color(0xFFE9F2F9)
    val secondaryLight = Color(0xFF3E8E8C)   // gentle teal
    val secondaryDark = Color(0xFF7FBFB8)    // muted turquoise (dark)
    val tertiaryLight = Color(0xFF8F8AD4)    // soft lavender
    val tertiaryDark = Color(0xFFB9B3E8)     // soft lavender (dark)
    val errorLight = Color(0xFFB94A48)
    val errorDark = Color(0xFFE8A09A)

    val colorScheme = if (dark) {
        darkColorScheme(
            primary = if (highContrast) accent.copy(alpha = 1f) else accent,
            onPrimary = Color.White,
            primaryContainer = lerp(accent, navyCanvas, 0.72f),
            onPrimaryContainer = lerp(accent, Color.White, 0.68f),
            secondary = secondaryDark,
            onSecondary = Color(0xFF0A2530),
            secondaryContainer = lerp(secondaryDark, navyCanvas, 0.70f),
            onSecondaryContainer = lerp(secondaryDark, Color.White, 0.65f),
            tertiary = tertiaryDark,
            onTertiary = Color(0xFF241E4E),
            tertiaryContainer = lerp(tertiaryDark, navyCanvas, 0.70f),
            onTertiaryContainer = lerp(tertiaryDark, Color.White, 0.65f),
            background = if (highContrast) Color.Black else navyCanvas,
            onBackground = whiteHighlight,
            surface = if (highContrast) Color.Black else Color(0xFF0F1F36),
            onSurface = whiteHighlight,
            surfaceVariant = Color(0xFF1C324F),
            onSurfaceVariant = if (highContrast) Color.White else Color(0xFFA9BFD2),
            surfaceContainerLowest = Color(0xFF0C1A2E),
            surfaceContainerLow = Color(0xFF11233C),
            surfaceContainer = Color(0xFF152A47),
            surfaceContainerHigh = Color(0xFF1A3355),
            surfaceContainerHighest = Color(0xFF203C60),
            outline = Color(0xFF37597C),
            outlineVariant = Color(0xFF2A4869),
            error = errorDark,
            onError = Color(0xFF4A1710),
            errorContainer = lerp(errorDark, navyCanvas, 0.70f),
            onErrorContainer = lerp(errorDark, Color.White, 0.60f),
            inverseSurface = Color(0xFFDCE9F2),
            inverseOnSurface = Color(0xFF13263E),
            inversePrimary = lerp(accent, navyCanvas, 0.40f)
        )
    } else {
        lightColorScheme(
            primary = accent,
            onPrimary = Color.White,
            primaryContainer = lerp(accent, Color.White, 0.85f),
            onPrimaryContainer = lerp(accent, deepNavy, 0.50f),
            secondary = secondaryLight,
            onSecondary = Color.White,
            secondaryContainer = lerp(secondaryLight, Color.White, 0.82f),
            onSecondaryContainer = lerp(secondaryLight, deepNavy, 0.50f),
            tertiary = tertiaryLight,
            onTertiary = Color.White,
            tertiaryContainer = lerp(tertiaryLight, Color.White, 0.82f),
            onTertiaryContainer = lerp(tertiaryLight, deepNavy, 0.50f),
            background = if (highContrast) Color.White else Color(0xFFEDF2F5),
            onBackground = if (highContrast) Color.Black else deepNavy,
            surface = Color.White,
            onSurface = if (highContrast) Color.Black else deepNavy,
            surfaceVariant = Color(0xFFDBE7EF),
            onSurfaceVariant = if (highContrast) Color.Black else Color(0xFF4E6478),
            surfaceContainerLowest = Color.White,
            surfaceContainerLow = Color(0xFFF5F9FB),
            surfaceContainer = Color(0xFFEFF5F8),
            surfaceContainerHigh = Color(0xFFE3EDF3),
            surfaceContainerHighest = Color(0xFFD8E5EE),
            outline = Color(0xFFA9C2D4),
            outlineVariant = Color(0xFFCBDCE8),
            error = errorLight,
            onError = Color.White,
            errorContainer = lerp(errorLight, Color.White, 0.85f),
            onErrorContainer = lerp(errorLight, deepNavy, 0.50f),
            inverseSurface = deepNavy,
            inverseOnSurface = Color(0xFFEAF2F8),
            inversePrimary = lerp(accent, Color.White, 0.75f)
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
            shapes = KimiaShapes,
            content = content
        )
    }
}
