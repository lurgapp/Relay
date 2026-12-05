package dev.relay.mesh.ui.screens.settings

import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.relay.mesh.ui.components.MeshAvatar
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.ui.theme.RelayThemeMode
import dev.relay.mesh.util.Haptics

@Composable
internal fun ProfileHero(nickname: String, userId: String, fingerprint: String, size: Dp) {
    val colors = LocalRelayColors.current
    Column(
        Modifier.fillMaxWidth().padding(top = 10.dp, bottom = 20.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        MeshAvatar(name = nickname, id = userId.ifBlank { nickname }, size = size)
        Spacer(Modifier.height(10.dp))
        Text(nickname, style = MaterialTheme.typography.titleLarge, color = colors.text)
        Text(
            if (cleanFingerprint(fingerprint).length >= 12) {
                "ed25519: ${cleanFingerprint(fingerprint).take(8)}...${cleanFingerprint(fingerprint).takeLast(6)}"
            } else "ed25519: …",
            style = MaterialTheme.typography.labelSmall.copy(fontFamily = FontFamily.Monospace),
            color = colors.muted,
            modifier = Modifier.padding(top = 3.dp),
        )
    }
}

@Composable
internal fun SectionTitle(text: String) {
    Text(
        text.uppercase(),
        style = MaterialTheme.typography.labelSmall,
        color = LocalRelayColors.current.muted,
        fontWeight = FontWeight.SemiBold,
        letterSpacing = 0.3.sp,
        modifier = Modifier.padding(start = 12.dp, top = 14.dp, bottom = 6.dp),
    )
}

@Composable
internal fun SettingsGroup(content: @Composable () -> Unit) {
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(LocalRelayColors.current.card)
            .border(1.dp, LocalRelayColors.current.cardLine, RoundedCornerShape(14.dp)),
    ) { content() }
}

@Composable
internal fun SettingsRow(
    title: String,
    subtitle: String? = null,
    titleColor: Color? = null,
    onClick: (() -> Unit)? = null,
    trailing: @Composable () -> Unit = {},
) {
    val colors = LocalRelayColors.current
    val view = LocalView.current
    Row(
        Modifier
            .fillMaxWidth()
            .then(if (onClick != null) Modifier.clickable { Haptics.tick(view); onClick() } else Modifier)
            .padding(horizontal = 14.dp, vertical = 11.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyLarge, color = titleColor ?: colors.text, fontWeight = FontWeight.Medium)
            if (subtitle != null) {
                Text(subtitle, style = MaterialTheme.typography.labelSmall, color = colors.muted, modifier = Modifier.padding(top = 2.dp))
            }
        }
        trailing()
    }
}

@Composable
internal fun Caption(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.labelSmall,
        color = LocalRelayColors.current.muted,
        modifier = Modifier.padding(start = 12.dp, end = 12.dp, top = 6.dp),
    )
}

@Composable
internal fun Divider() {
    Box(Modifier.fillMaxWidth().height(0.5.dp).background(LocalRelayColors.current.line))
}

@Composable
internal fun TgSwitch(checked: Boolean, onChange: (Boolean) -> Unit) {
    val colors = LocalRelayColors.current
    val thumbOffset by animateDpAsState(
        targetValue = if (checked) 18.dp else 0.dp,
        animationSpec = spring(dampingRatio = 0.72f, stiffness = 500f),
        label = "tg-thumb",
    )
    Box(
        Modifier
            .width(46.dp)
            .height(28.dp)
            .clip(RoundedCornerShape(999.dp))
            .background(if (checked) colors.online else colors.line)
            .clickable { onChange(!checked) }
            .padding(3.dp),
        contentAlignment = Alignment.CenterStart,
    ) {
        Box(
            Modifier
                .padding(start = thumbOffset.coerceAtLeast(0.dp))
                .size(22.dp)
                .clip(RoundedCornerShape(50))
                .background(Color.White),
        )
    }
}

@Composable
internal fun ThemePicker(
    mode: RelayThemeMode,
    amoled: Boolean,
    onMode: (RelayThemeMode) -> Unit,
    onAmoled: (Boolean) -> Unit,
) {
    val colors = LocalRelayColors.current
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(colors.card)
            .border(1.dp, colors.cardLine, RoundedCornerShape(14.dp))
            .padding(12.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            RelayThemeMode.entries.forEach { item ->
                val selected = item == mode
                Box(
                    Modifier
                        .weight(1f)
                        .clip(RoundedCornerShape(10.dp))
                        .background(if (selected) colors.accent else colors.surfaceAlt)
                        .clickable { onMode(item) }
                        .padding(vertical = 9.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        when (item) {
                            RelayThemeMode.System -> "Система"
                            RelayThemeMode.Light -> "Светлая"
                            RelayThemeMode.Dark -> "Тёмная"
                        },
                        color = if (selected) Color.White else colors.muted,
                        style = MaterialTheme.typography.labelMedium,
                        fontWeight = FontWeight.SemiBold,
                    )
                }
            }
        }
        Row(Modifier.padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("AMOLED-тёмная", style = MaterialTheme.typography.bodyMedium, color = colors.text)
                Text("Чёрный фон и минимальная подсветка", style = MaterialTheme.typography.labelSmall, color = colors.muted)
            }
            TgSwitch(amoled, onAmoled)
        }
    }
}
