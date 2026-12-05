package dev.relay.mesh.ui.components

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.relay.mesh.core.ChatKind
import dev.relay.mesh.core.ChatSummary
import dev.relay.mesh.ui.theme.LocalRelayColors

@Composable
fun DeleteChatDialog(
    chat: ChatSummary,
    onDismiss: () -> Unit,
    onConfirm: (forEveryone: Boolean) -> Unit,
    onLeaveGroup: (() -> Unit)? = null,
) {
    val colors = LocalRelayColors.current
    val isGroup = chat.kind == ChatKind.GROUP
    var forEveryone by remember(chat.id) { mutableStateOf(isGroup) }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.surface,
        title = {
            Text(
                text = if (isGroup) "Удалить группу" else "Удалить чат",
                color = colors.text,
            )
        },
        text = {
            Column {
                Text(
                    text = if (isGroup) {
                        "Группа «${chat.title}» и вся история сообщений будут удалены. Вы также можете просто покинуть её."
                    } else {
                        "Удалить переписку с «${chat.title}»? Все сообщения и медиафайлы будут удалены."
                    },
                    color = colors.muted,
                    style = MaterialTheme.typography.bodyMedium,
                )
                Spacer(Modifier.height(12.dp))
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(10.dp))
                        .clickable { forEveryone = !forEveryone }
                        .padding(vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Checkbox(
                        checked = forEveryone,
                        onCheckedChange = { forEveryone = it },
                        colors = CheckboxDefaults.colors(
                            checkedColor = colors.accent,
                            uncheckedColor = colors.muted,
                        ),
                    )
                    Spacer(Modifier.width(6.dp))
                    Text(
                        text = if (isGroup) {
                            "Удалить для всех участников"
                        } else {
                            "Также удалить для ${chat.title}"
                        },
                        color = colors.text,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                }
            }
        },
        confirmButton = {
            Row {
                if (isGroup && onLeaveGroup != null) {
                    TextButton(onClick = onLeaveGroup) {
                        Text("Покинуть", color = colors.accent, fontWeight = FontWeight.SemiBold)
                    }
                }
                TextButton(onClick = { onConfirm(forEveryone) }) {
                    Text("Удалить", color = colors.danger, fontWeight = FontWeight.SemiBold)
                }
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text("Отмена", color = colors.muted)
            }
        },
    )
}

@Composable
fun LeaveGroupDialog(
    chat: ChatSummary,
    onDismiss: () -> Unit,
    onConfirm: () -> Unit,
) {
    val colors = LocalRelayColors.current
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.surface,
        title = {
            Text("Покинуть группу", color = colors.text)
        },
        text = {
            Text(
                text = "Вы выйдете из группы «${chat.title}», а переписка на этом устройстве будет удалена. Если в группе не останется участников, она удалится автоматически.",
                color = colors.muted,
                style = MaterialTheme.typography.bodyMedium,
            )
        },
        confirmButton = {
            TextButton(onClick = onConfirm) {
                Text("Покинуть", color = colors.danger, fontWeight = FontWeight.SemiBold)
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text("Отмена", color = colors.muted)
            }
        },
    )
}
