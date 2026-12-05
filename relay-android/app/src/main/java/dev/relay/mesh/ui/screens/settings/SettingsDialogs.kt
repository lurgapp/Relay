package dev.relay.mesh.ui.screens.settings

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.view.WindowManager
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.util.Haptics

@Composable
internal fun RevocationDialog(
    revocationBundle: String?,
    onDismiss: () -> Unit,
    onRevoke: (key: String, reason: String) -> Unit,
) {
    val colors = LocalRelayColors.current
    val clipboard = LocalClipboardManager.current
    val view = LocalView.current
    var revokeInput by remember { mutableStateOf("") }
    var revokeReason by remember { mutableStateOf("Устройство утеряно или украдено") }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.surface,
        title = { Text("Ключ экстренного отзыва", color = colors.text) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(
                    "Сохраните этот ключ в надёжном месте оффлайн. Он позволяет отозвать ваш основной ключ при краже телефона.",
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.muted,
                )
                revocationBundle?.let { bundle ->
                    Box(
                        Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(10.dp))
                            .background(colors.surfaceAlt)
                            .clickable {
                                clipboard.setText(AnnotatedString(bundle))
                                Haptics.click(view)
                            }
                            .padding(10.dp),
                    ) {
                        Text(
                            text = "${bundle.take(44)}… (нажмите, чтобы скопировать)",
                            style = MaterialTheme.typography.labelSmall.copy(fontFamily = FontFamily.Monospace),
                            color = colors.accent,
                        )
                    }
                }
                Text(
                    "Отозвать скомпрометированный ключ:",
                    style = MaterialTheme.typography.labelMedium,
                    color = colors.text,
                    fontWeight = FontWeight.SemiBold,
                )
                OutlinedTextField(
                    value = revokeInput,
                    onValueChange = { revokeInput = it },
                    placeholder = { Text("relay://revoke-key/v1/…") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = revokeReason,
                    onValueChange = { revokeReason = it },
                    placeholder = { Text("Причина отзыва") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        },
        confirmButton = {
            TextButton(
                enabled = revokeInput.trim().startsWith("relay://revoke-key/"),
                onClick = {
                    Haptics.heavy(view)
                    onRevoke(revokeInput.trim(), revokeReason.trim())
                },
            ) { Text("Отозвать ключ", color = colors.danger) }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Закрыть", color = colors.muted) }
        },
    )
}

@Composable
internal fun WipeConfirmDialog(
    onDismiss: () -> Unit,
    onConfirm: () -> Unit,
) {
    val colors = LocalRelayColors.current
    val view = LocalView.current
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.surface,
        title = { Text("Удалить всё?", color = colors.text) },
        text = { Text("Будут удалены ключи Ed25519/X25519, контакты, чаты, медиа и транзитный буфер. Это действие необратимо.", color = colors.muted) },
        confirmButton = {
            TextButton(onClick = {
                Haptics.heavy(view)
                onConfirm()
            }) { Text("Удалить", color = colors.danger) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Отмена", color = colors.muted) } },
    )
}

internal fun shortFingerprint(fingerprint: String): String {
    val clean = fingerprint.filter { it.isLetterOrDigit() }.lowercase()
    return if (clean.length >= 8) "${clean.take(4)}...${clean.takeLast(4)}" else "—"
}

internal fun cleanFingerprint(fingerprint: String): String =
    fingerprint.filter { it.isLetterOrDigit() }.lowercase()

internal fun applyScreenSecurity(context: Context, enabled: Boolean) {
    var current: Context? = context
    while (current is ContextWrapper) {
        if (current is Activity) break
        current = current.baseContext
    }
    val activity = current as? Activity ?: return
    if (enabled) activity.window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
    else activity.window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
}
