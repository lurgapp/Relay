package dev.relay.mesh.ui.theme

import android.app.Activity
import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsControllerCompat

data class RelayColors(
    val accent: Color,
    val accentSoft: Color,
    val outgoingBubble: Color,
    val incomingBubble: Color,
    val glass: Color,
    val glassBorder: Color,
    val muted: Color,
    val online: Color,
    val danger: Color,
)

val LocalRelayColors = staticCompositionLocalOf {
    RelayColors(
        accent = Color(0xFF5BE7C4),
        accentSoft = Color(0x335BE7C4),
        outgoingBubble = Color(0xFF17342F),
        incomingBubble = Color(0xFF1A1E24),
        glass = Color(0xCC12151A),
        glassBorder = Color(0x26FFFFFF),
        muted = Color(0xFF8D96A2),
        online = Color(0xFF5BE7C4),
        danger = Color(0xFFFF6E6E),
    )
}

private val RelayTypography = Typography(
    displayLarge = TextStyle(fontFamily = FontFamily.SansSerif, fontWeight = FontWeight.SemiBold, fontSize = 44.sp, letterSpacing = (-1.2).sp),
    headlineLarge = TextStyle(fontFamily = FontFamily.SansSerif, fontWeight = FontWeight.SemiBold, fontSize = 30.sp, letterSpacing = (-0.6).sp),
    headlineMedium = TextStyle(fontFamily = FontFamily.SansSerif, fontWeight = FontWeight.SemiBold, fontSize = 24.sp, letterSpacing = (-0.4).sp),
    titleLarge = TextStyle(fontFamily = FontFamily.SansSerif, fontWeight = FontWeight.SemiBold, fontSize = 20.sp),
    titleMedium = TextStyle(fontFamily = FontFamily.SansSerif, fontWeight = FontWeight.Medium, fontSize = 16.sp),
    bodyLarge = TextStyle(fontFamily = FontFamily.SansSerif, fontSize = 16.sp, lineHeight = 22.sp),
    bodyMedium = TextStyle(fontFamily = FontFamily.SansSerif, fontSize = 14.sp, lineHeight = 19.sp),
    labelLarge = TextStyle(fontFamily = FontFamily.SansSerif, fontWeight = FontWeight.SemiBold, fontSize = 14.sp),
    labelSmall = TextStyle(fontFamily = FontFamily.SansSerif, fontWeight = FontWeight.Medium, fontSize = 11.sp, letterSpacing = 0.3.sp),
)

@Composable
fun RelayTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    amoled: Boolean = false,
    dynamicColor: Boolean = true,
    content: @Composable () -> Unit,
) {
    val context = LocalContext.current
    val scheme = when {
        dynamicColor && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && darkTheme ->
            dynamicDarkColorScheme(context)
        dynamicColor && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S ->
            dynamicLightColorScheme(context)
        darkTheme -> darkColorScheme(
            primary = Color(0xFF5BE7C4),
            onPrimary = Color(0xFF00201A),
            primaryContainer = Color(0xFF12463D),
            onPrimaryContainer = Color(0xFFB6FFEF),
            secondary = Color(0xFF9CCFC3),
            background = Color(0xFF0B0F14),
            onBackground = Color(0xFFE9EEF4),
            surface = Color(0xFF10151B),
            onSurface = Color(0xFFE9EEF4),
            surfaceVariant = Color(0xFF1B222A),
            onSurfaceVariant = Color(0xFFB7C2CE),
            outline = Color(0xFF39434D),
            error = Color(0xFFFF6E6E),
        )
        else -> lightColorScheme(
            primary = Color(0xFF047A66),
            onPrimary = Color.White,
            primaryContainer = Color(0xFFC7F7E9),
            onPrimaryContainer = Color(0xFF00201A),
            background = Color(0xFFF5F8F8),
            onBackground = Color(0xFF151A20),
            surface = Color(0xFFFFFFFF),
            onSurface = Color(0xFF151A20),
            surfaceVariant = Color(0xFFE6EDEE),
            onSurfaceVariant = Color(0xFF46515A),
            outline = Color(0xFFB6C3C5),
            error = Color(0xFFC92A2A),
        )
    }

    val effective = if (amoled && darkTheme) {
        scheme.copy(
            background = Color.Black,
            surface = Color(0xFF060708),
            surfaceVariant = Color(0xFF111417),
            surfaceContainer = Color(0xFF0A0C0E),
            surfaceContainerLow = Color(0xFF080A0C),
            surfaceContainerHigh = Color(0xFF121619),
            surfaceContainerHighest = Color(0xFF181D21),
        )
    } else {
        scheme
    }

    val accent = if (darkTheme) Color(0xFF5BE7C4) else Color(0xFF047A66)
    val relayColors = RelayColors(
        accent = accent,
        accentSoft = accent.copy(alpha = 0.18f),
        outgoingBubble = if (darkTheme) Color(0xFF12342E) else Color(0xFFD7F8EF),
        incomingBubble = if (darkTheme) Color(0xFF181D23) else Color(0xFFFFFFFF),
        glass = if (darkTheme) Color(0xCC0E1217) else Color(0xE6FFFFFF),
        glassBorder = if (darkTheme) Color(0x1FFFFFFF) else Color(0x14000000),
        muted = if (darkTheme) Color(0xFF8D96A2) else Color(0xFF68747E),
        online = Color(0xFF54E6A5),
        danger = if (darkTheme) Color(0xFFFF6E6E) else Color(0xFFC92A2A),
    )

    val view = LocalView.current
    if (!view.isInEditMode) {
        SideEffect {
            val window = (view.context as? Activity)?.window ?: return@SideEffect
            WindowCompat.getInsetsController(window, view).apply {
                isAppearanceLightStatusBars = !darkTheme
                isAppearanceLightNavigationBars = !darkTheme
                systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            }
        }
    }

    CompositionLocalProvider(LocalRelayColors provides relayColors) {
        MaterialTheme(
            colorScheme = effective,
            typography = RelayTypography,
            content = content,
        )
    }
}
