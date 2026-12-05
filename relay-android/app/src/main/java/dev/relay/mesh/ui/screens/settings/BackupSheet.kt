package dev.relay.mesh.ui.screens.settings

import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.data.exportBackupToUri
import dev.relay.mesh.data.importBackupFromUri
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.util.Haptics
import dev.relay.mesh.util.formatBytes
import kotlinx.coroutines.launch
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

private fun defaultBackupFileName(): String {
    val date = SimpleDateFormat("yyyy-MM-dd", Locale.US).format(Date())
    return "relay-backup-$date.relaybackup"
}

private data class PasswordStrength(val score: Float, val label: String, val color: Color)

@Composable
private fun rememberPasswordStrength(password: String): PasswordStrength {
    val colors = LocalRelayColors.current
    if (password.isEmpty()) return PasswordStrength(0f, "Введите мастер-пароль", colors.muted)
    var pts = 0
    if (password.length >= 6) pts++
    if (password.length >= 10) pts++
    if (password.any { it.isUpperCase() } && password.any { it.isLowerCase() }) pts++
    if (password.any { it.isDigit() }) pts++
    if (password.any { !it.isLetterOrDigit() }) pts++
    return when {
        pts <= 1 -> PasswordStrength(0.25f, "Слабый", colors.danger)
        pts == 2 -> PasswordStrength(0.5f, "Средний", Color(0xFFE09F3E))
        pts == 3 || pts == 4 -> PasswordStrength(0.8f, "Надёжный", colors.online)
        else -> PasswordStrength(1f, "Отличный", colors.accent)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun BackupBottomSheet(
    onDismiss: () -> Unit,
    onRestored: () -> Unit,
) {
    val context = LocalContext.current
    val view = LocalView.current
    val colors = LocalRelayColors.current
    val scope = rememberCoroutineScope()
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)

    var mode by remember { mutableIntStateOf(0) } // 0 = export, 1 = import
    var password by remember { mutableStateOf("") }
    var showPassword by remember { mutableStateOf(false) }
    var includeHistory by remember { mutableStateOf(true) }
    var busy by remember { mutableStateOf(false) }
    var statusText by remember { mutableStateOf<String?>(null) }
    var errorText by remember { mutableStateOf<String?>(null) }

    val strength = rememberPasswordStrength(password)

    val createDocLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("application/octet-stream"),
    ) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        val pw = password
        password = ""
        busy = true
        errorText = null
        statusText = "Генерация ключа Argon2id и шифрование…"
        scope.launch {
            runCatching {
                RelayRuntime.repository.exportBackupToUri(context, uri, pw, includeHistory)
            }.onSuccess { bytes ->
                busy = false
                statusText = null
                Haptics.confirm(view)
                Toast.makeText(
                    context,
                    "Резервная копия сохранена (${formatBytes(bytes)})",
                    Toast.LENGTH_LONG,
                ).show()
                onDismiss()
            }.onFailure { err ->
                busy = false
                statusText = null
                Haptics.recordCancel(view)
                errorText = err.message ?: "Не удалось создать резервную копию"
            }
        }
    }

    val openDocLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.OpenDocument(),
    ) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        val pw = password
        password = ""
        busy = true
        errorText = null
        statusText = "Расшифровка Argon2id и восстановление…"
        scope.launch {
            runCatching {
                RelayRuntime.repository.importBackupFromUri(context, uri, pw)
            }.onSuccess { info ->
                busy = false
                statusText = null
                Haptics.confirm(view)
                Toast.makeText(
                    context,
                    "Профиль «${info.nickname}» восстановлен",
                    Toast.LENGTH_LONG,
                ).show()
                onRestored()
                onDismiss()
            }.onFailure { err ->
                busy = false
                statusText = null
                Haptics.recordCancel(view)
                errorText = err.message ?: "Неверный пароль или повреждённый файл"
            }
        }
    }

    ModalBottomSheet(
        onDismissRequest = { if (!busy) onDismiss() },
        sheetState = sheetState,
        containerColor = colors.card,
    ) {
        Column(
            Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(start = 20.dp, end = 20.dp, bottom = 28.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                "Резервная копия (.relaybackup)",
                style = MaterialTheme.typography.titleLarge,
                color = colors.text,
            )

            Row(
                Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(12.dp))
                    .background(colors.surfaceAlt)
                    .padding(4.dp),
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                listOf("Создать копию", "Восстановить").forEachIndexed { idx, label ->
                    val selected = mode == idx
                    Box(
                        Modifier
                            .weight(1f)
                            .clip(RoundedCornerShape(9.dp))
                            .background(if (selected) colors.accent else Color.Transparent)
                            .clickable(enabled = !busy) {
                                mode = idx
                                errorText = null
                            }
                            .padding(vertical = 9.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            label,
                            color = if (selected) Color.White else colors.muted,
                            style = MaterialTheme.typography.labelLarge,
                            fontWeight = FontWeight.SemiBold,
                        )
                    }
                }
            }

            if (mode == 1) {
                Box(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(10.dp))
                        .background(colors.danger.copy(alpha = 0.12f))
                        .border(0.5.dp, colors.danger.copy(alpha = 0.4f), RoundedCornerShape(10.dp))
                        .padding(10.dp),
                ) {
                    Text(
                        "⚠️ Восстановление перезапишет текущую идентичность, контакты, группы и чаты на этом устройстве.",
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.danger,
                    )
                }
            }

            OutlinedTextField(
                value = password,
                onValueChange = { password = it; errorText = null },
                enabled = !busy,
                singleLine = true,
                label = { Text("Мастер-пароль") },
                visualTransformation = if (showPassword) VisualTransformation.None else PasswordVisualTransformation(),
                trailingIcon = {
                    IconButton(onClick = { showPassword = !showPassword }) {
                        Icon(
                            if (showPassword) Icons.Rounded.VisibilityOff else Icons.Rounded.Visibility,
                            contentDescription = null,
                        )
                    }
                },
                modifier = Modifier.fillMaxWidth(),
            )

            if (mode == 0) {
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    LinearProgressIndicator(
                        progress = { strength.score },
                        color = strength.color,
                        trackColor = colors.line,
                        modifier = Modifier.fillMaxWidth().height(5.dp).clip(RoundedCornerShape(4.dp)),
                    )
                    Text(
                        strength.label,
                        style = MaterialTheme.typography.labelSmall,
                        color = strength.color,
                    )
                }
                Row(
                    Modifier.fillMaxWidth().padding(vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text(
                            "Включить историю сообщений",
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.text,
                        )
                        Text(
                            "Иначе сохранятся только ключи, контакты и группы",
                            style = MaterialTheme.typography.labelSmall,
                            color = colors.muted,
                        )
                    }
                    TgSwitch(checked = includeHistory, onChange = { if (!busy) includeHistory = it })
                }
            }

            if (busy && statusText != null) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                    Text(statusText.orEmpty(), style = MaterialTheme.typography.bodySmall, color = colors.muted)
                }
            }

            errorText?.let {
                Text(it, style = MaterialTheme.typography.labelSmall, color = colors.danger)
            }

            Button(
                onClick = {
                    Haptics.click(view)
                    if (mode == 0) {
                        createDocLauncher.launch(defaultBackupFileName())
                    } else {
                        openDocLauncher.launch(arrayOf("application/octet-stream", "*/*"))
                    }
                },
                enabled = !busy && password.isNotEmpty(),
                shape = RoundedCornerShape(12.dp),
                colors = ButtonDefaults.buttonColors(
                    containerColor = if (mode == 1) colors.danger else colors.accent,
                    contentColor = Color.White,
                ),
                modifier = Modifier.fillMaxWidth().height(48.dp),
            ) {
                Text(
                    if (mode == 0) "Сохранить .relaybackup" else "Выбрать файл и восстановить",
                    fontWeight = FontWeight.SemiBold,
                )
            }

            OutlinedButton(
                onClick = { if (!busy) onDismiss() },
                enabled = !busy,
                shape = RoundedCornerShape(12.dp),
                modifier = Modifier.fillMaxWidth().height(44.dp),
            ) {
                Text("Закрыть", color = colors.text)
            }
        }
    }
}

@Composable
internal fun OnboardingRestoreDialog(
    onDismiss: () -> Unit,
    onRestored: () -> Unit,
) {
    val context = LocalContext.current
    val view = LocalView.current
    val colors = LocalRelayColors.current
    val scope = rememberCoroutineScope()

    var password by remember { mutableStateOf("") }
    var showPassword by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var errorText by remember { mutableStateOf<String?>(null) }

    val openDocLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.OpenDocument(),
    ) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        val pw = password
        password = ""
        busy = true
        errorText = null
        scope.launch {
            runCatching {
                RelayRuntime.repository.importBackupFromUri(context, uri, pw)
            }.onSuccess { info ->
                busy = false
                Haptics.confirm(view)
                Toast.makeText(context, "Профиль «${info.nickname}» восстановлен", Toast.LENGTH_LONG).show()
                onRestored()
            }.onFailure { err ->
                busy = false
                Haptics.recordCancel(view)
                errorText = err.message ?: "Неверный пароль или повреждённый файл"
            }
        }
    }

    AlertDialog(
        onDismissRequest = { if (!busy) onDismiss() },
        containerColor = colors.surface,
        title = { Text("Восстановление из .relaybackup", color = colors.text) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(
                    "Введите мастер-пароль от резервной копии и выберите файл .relaybackup.",
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.muted,
                )
                OutlinedTextField(
                    value = password,
                    onValueChange = { password = it; errorText = null },
                    enabled = !busy,
                    singleLine = true,
                    label = { Text("Мастер-пароль") },
                    visualTransformation = if (showPassword) VisualTransformation.None else PasswordVisualTransformation(),
                    trailingIcon = {
                        IconButton(onClick = { showPassword = !showPassword }) {
                            Icon(
                                if (showPassword) Icons.Rounded.VisibilityOff else Icons.Rounded.Visibility,
                                contentDescription = null,
                            )
                        }
                    },
                    modifier = Modifier.fillMaxWidth(),
                )
                if (busy) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        CircularProgressIndicator(modifier = Modifier.size(16.dp), strokeWidth = 2.dp)
                        Text("Расшифровка Argon2id…", style = MaterialTheme.typography.labelSmall, color = colors.muted)
                    }
                }
                errorText?.let {
                    Text(it, style = MaterialTheme.typography.labelSmall, color = colors.danger)
                }
            }
        },
        confirmButton = {
            TextButton(
                enabled = !busy && password.isNotEmpty(),
                onClick = {
                    Haptics.click(view)
                    openDocLauncher.launch(arrayOf("application/octet-stream", "*/*"))
                },
            ) {
                Text("Выбрать файл", color = colors.accent, fontWeight = FontWeight.SemiBold)
            }
        },
        dismissButton = {
            TextButton(enabled = !busy, onClick = onDismiss) {
                Text("Отмена", color = colors.muted)
            }
        },
    )
}
