package dev.relay.mesh.ui.theme

import android.app.Activity
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat

data class RelayColors(
    val background: Color,
    val grouped: Color,
    val chatBackground: Color,
    val surface: Color,
    val surfaceAlt: Color,
    val text: Color,
    val muted: Color,
    val line: Color,
    val accent: Color,
    val accentSoft: Color,
    val outgoingBubble: Color,
    val incomingBubble: Color,
    val outgoingSub: Color,
    val danger: Color,
    val online: Color,
)

val LightRelayColors = RelayColors(
    background = Color(0xFFFFFFFF),
    grouped = Color(0xFFF2F2F7),
    chatBackground = Color(0xFFEEF1F5),
    surface = Color(0xFFFFFFFF),
    surfaceAlt = Color(0xFFF4F4F5),
    text = Color(0xFF0F0F0F),
    muted = Color(0xFF707579),
    line = Color(0xFFE4E4E7),
    accent = Color(0xFF2481CC),
    accentSoft = Color(0x1F2481CC),
    outgoingBubble = Color(0xFFEEFFDE),
    incomingBubble = Color(0xFFFFFFFF),
    outgoingSub = Color(0xFF4FAE4E),
    danger = Color(0xFFE53935),
    online = Color(0xFF34C759),
)

val DarkRelayColors = RelayColors(
    background = Color(0xFF141414),
    grouped = Color(0xFF0F0F10),
    chatBackground = Color(0xFF0E1621),
    surface = Color(0xFF17212B),
    surfaceAlt = Color(0xFF1F2936),
    text = Color(0xFFF5F5F5),
    muted = Color(0xFF7F91A4),
    line = Color(0xFF232E3C),
    accent = Color(0xFF3390EC),
    accentSoft = Color(0x293390EC),
    outgoingBubble = Color(0xFF2B5278),
    incomingBubble = Color(0xFF182533),
    outgoingSub = Color(0xFF7AB8F5),
    danger = Color(0xFFE53935),
    online = Color(0xFF34C759),
)

val LocalRelayColors = staticCompositionLocalOf { LightRelayColors }

private val RelayTypography = Typography(
    displayLarge = TextStyle(fontFamily = FontFamily.SansSerif, fontWeight = FontWeight.Bold, fontSize = 32.sp, letterSpacing = (-0.6).sp),
    headlineLarge = TextStyle(fontFamily = FontFamily.SansSerif, fontWeight = FontWeight.Bold, fontSize = 28.sp, letterSpacing = (-0.56).sp),
    headlineMedium = TextStyle(fontFamily = FontFamily.SansSerif, fontWeight = FontWeight.Bold, fontSize = 19.sp, letterSpacing = (-0.2).sp),
    titleLarge = TextStyle(fontFamily = FontFamily.SansSerif, fontWeight = FontWeight.SemiBold, fontSize = 18.sp, letterSpacing = (-0.2).sp),
    titleMedium = TextStyle(fontFamily = FontFamily.SansSerif, fontWeight = FontWeight.SemiBold, fontSize = 15.5.sp, letterSpacing = (-0.1).sp),
    bodyLarge = TextStyle(fontFamily = FontFamily.SansSerif, fontSize = 15.sp, lineHeight = 21.sp),
    bodyMedium = TextStyle(fontFamily = FontFamily.SansSerif, fontSize = 14.sp, lineHeight = 19.sp),
    labelLarge = TextStyle(fontFamily = FontFamily.SansSerif, fontWeight = FontWeight.SemiBold, fontSize = 14.sp),
    labelMedium = TextStyle(fontFamily = FontFamily.SansSerif, fontWeight = FontWeight.Medium, fontSize = 12.5.sp),
    labelSmall = TextStyle(fontFamily = FontFamily.SansSerif, fontWeight = FontWeight.Medium, fontSize = 11.5.sp, letterSpacing = 0.1.sp),
)

@Composable
fun RelayTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    amoled: Boolean = false,
    content: @Composable () -> Unit,
) {
    val colors = if (darkTheme) DarkRelayColors else LightRelayColors
    val effective = if (amoled && darkTheme) {
        colors.copy(
            background = Color.Black,
            grouped = Color.Black,
            chatBackground = Color(0xFF05080C),
            surface = Color(0xFF0D1319),
            surfaceAlt = Color(0xFF161F29),
        )
    } else {
        colors
    }
    val scheme = if (darkTheme) {
        darkColorScheme(
            primary = effective.accent,
            onPrimary = Color.White,
            background = effective.background,
            onBackground = effective.text,
            surface = effective.surface,
            onSurface = effective.text,
            surfaceVariant = effective.surfaceAlt,
            onSurfaceVariant = effective.muted,
            outline = effective.line,
            error = effective.danger,
        )
    } else {
        lightColorScheme(
            primary = effective.accent,
            onPrimary = Color.White,
            background = effective.background,
            onBackground = effective.text,
            surface = effective.surface,
            onSurface = effective.text,
            surfaceVariant = effective.surfaceAlt,
            onSurfaceVariant = effective.muted,
            outline = effective.line,
            error = effective.danger,
        )
    }

    val view = LocalView.current
    if (!view.isInEditMode) {
        SideEffect {
            val window = (view.context as? Activity)?.window ?: return@SideEffect
            WindowCompat.getInsetsController(window, view).apply {
                isAppearanceLightStatusBars = !darkTheme
                isAppearanceLightNavigationBars = !darkTheme
            }
        }
    }
    val finalColors = if (amoled && darkTheme) effective else colors
    CompositionLocalProvider(LocalRelayColors provides finalColors) {
        MaterialTheme(colorScheme = scheme, typography = RelayTypography, content = content)
    }
}
