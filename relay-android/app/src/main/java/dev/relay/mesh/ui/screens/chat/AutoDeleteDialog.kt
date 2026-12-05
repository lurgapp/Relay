package dev.relay.mesh.ui.screens.chat

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.RadioButtonDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.dp
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.util.Haptics

private val autoDeleteOptions: List<Pair<String, UInt?>> = listOf(
    "Выкл" to null,
    "1 минута" to 60u,
    "1 час" to 3600u,
    "24 часа" to 86400u,
    "7 дней" to 604800u,
)

@Composable
internal fun AutoDeleteTimerDialog(
    currentSeconds: UInt?,
    supportsDisappearing: Boolean = true,
    onSelect: (UInt?) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalRelayColors.current
    val view = LocalView.current

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.surface,
        title = { Text("Автоудаление сообщений", color = colors.text) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(
                    if (supportsDisappearing) {
                        "Таймер запускается на устройствах только после прочтения сообщения."
                    } else {
                        "Собеседник использует старую версию Relay"
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = if (supportsDisappearing) colors.muted else colors.danger,
                    modifier = Modifier.padding(bottom = 6.dp),
                )
                autoDeleteOptions.forEach { (label, seconds) ->
                    val selected = currentSeconds == seconds
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(10.dp))
                            .clickable(enabled = supportsDisappearing) {
                                Haptics.tick(view)
                                onSelect(seconds)
                            }
                            .padding(horizontal = 4.dp, vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RadioButton(
                            selected = selected,
                            enabled = supportsDisappearing,
                            onClick = {
                                if (supportsDisappearing) {
                                    Haptics.tick(view)
                                    onSelect(seconds)
                                }
                            },
                            colors = RadioButtonDefaults.colors(selectedColor = colors.accent),
                        )
                        Text(
                            text = label,
                            style = MaterialTheme.typography.bodyLarge,
                            color = if (supportsDisappearing) colors.text else colors.muted,
                            modifier = Modifier.padding(start = 6.dp),
                        )
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) {
                Text("Закрыть", color = colors.muted)
            }
        },
    )
}
