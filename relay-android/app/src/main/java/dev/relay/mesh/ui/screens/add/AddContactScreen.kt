package dev.relay.mesh.ui.screens.add

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.core.QrContactStatus
import dev.relay.mesh.core.QrInspection
import dev.relay.mesh.core.RelayException
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.util.Haptics
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
fun AddContactScreen(
    onClose: () -> Unit,
    onContactAdded: (String) -> Unit,
) {
    val context = LocalContext.current
    val view = LocalView.current
    val colors = LocalRelayColors.current
    val scope = rememberCoroutineScope()
    var mode by remember { mutableIntStateOf(0) } // 0 camera, 1 manual
    var received by remember { mutableStateOf(false) }
    var manualError by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var pendingKeyChange by remember { mutableStateOf<Pair<String, QrInspection>?>(null) }
    var cameraGranted by remember {
        mutableStateOf(
            ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED,
        )
    }
    val cameraPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        cameraGranted = it
    }

    fun accept(payload: String) {
        if (received || busy) return
        val trimmed = payload.trim()
        if (trimmed.isEmpty()) return
        busy = true
        manualError = null
        scope.launch {
            if (trimmed.startsWith("relay://group", ignoreCase = true)) {
                val result = withContext(Dispatchers.IO) {
                    runCatching { RelayRuntime.repository.joinGroupFromQr(trimmed).groupId }
                }
                result
                    .onSuccess { chatId ->
                        received = true
                        Haptics.heavy(view)
                        onContactAdded(chatId)
                    }
                    .onFailure { manualError = it.userErrorMessage("Ключ группы не распознан") }
                busy = false
                return@launch
            }

            val inspectionResult = withContext(Dispatchers.IO) {
                runCatching { RelayRuntime.repository.inspectQrPayload(trimmed) }
            }
            inspectionResult
                .onSuccess { info ->
                    if ((info.status == QrContactStatus.KEY_CHANGED || info.status == QrContactStatus.KEY_REVOKED) && info.oldUserId != null) {
                        pendingKeyChange = trimmed to info
                        busy = false
                    } else {
                        val added = withContext(Dispatchers.IO) {
                            runCatching { RelayRuntime.repository.addContact(trimmed).directChatId }
                        }
                        added
                            .onSuccess { chatId ->
                                received = true
                                Haptics.heavy(view)
                                onContactAdded(chatId)
                            }
                            .onFailure { manualError = it.userErrorMessage("Ключ не распознан") }
                        busy = false
                    }
                }
                .onFailure {
                    manualError = it.userErrorMessage("Ключ не распознан")
                    busy = false
                }
        }
    }

    LaunchedEffect(mode) {
        if (mode == 0 && !cameraGranted) cameraPermission.launch(Manifest.permission.CAMERA)
    }

    Column(
        Modifier
            .fillMaxSize()
            .background(Color(0xFF0A0A0C))
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .imePadding(),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .height(54.dp)
                .padding(horizontal = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton(onClick = { Haptics.tick(view); onClose() }) {
                Icon(Icons.Rounded.Close, contentDescription = "Закрыть", tint = Color.White)
            }
            Text(
                text = "Сканировать QR",
                style = MaterialTheme.typography.titleMedium,
                color = Color.White,
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier.weight(1f),
                textAlign = TextAlign.Center,
            )
            Spacer(Modifier.width(36.dp))
        }

        if (mode == 0) {
            Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                if (cameraGranted) {
                    CameraQrPreview(onPayload = ::accept)
                } else {
                    Box(
                        Modifier.fillMaxSize().background(
                            Brush.radialGradient(listOf(Color(0xFF1E293B), Color(0xFF090D16))),
                        ),
                    )
                }
                ScanFrame()
                Column(
                    Modifier.align(Alignment.BottomCenter).padding(bottom = 20.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    manualError?.let { err ->
                        Text(
                            text = err,
                            style = MaterialTheme.typography.labelMedium,
                            color = colors.danger,
                            textAlign = TextAlign.Center,
                            modifier = Modifier.padding(horizontal = 32.dp, vertical = 8.dp),
                        )
                    }
                    Text(
                        text = if (received) "Готово" else "Наведите камеру на QR-код собеседника или приглашение в группу Relay",
                        style = MaterialTheme.typography.bodyMedium,
                        color = Color.White.copy(alpha = 0.88f),
                        textAlign = TextAlign.Center,
                        modifier = Modifier.padding(horizontal = 42.dp),
                    )
                }
                if (busy) {
                    CircularProgressIndicator(
                        Modifier.align(Alignment.Center).size(34.dp),
                        color = colors.accent,
                        strokeWidth = 2.5.dp,
                    )
                }
            }
        } else {
            ManualKeyPanel(
                busy = busy,
                error = manualError,
                onAdd = ::accept,
                modifier = Modifier.weight(1f),
            )
        }

        SegmentSwitch(
            selected = mode,
            onSelect = { if (!busy) { Haptics.tick(view); mode = it } },
            modifier = Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .padding(horizontal = 24.dp, vertical = 16.dp),
            dark = true,
        )
    }

    pendingKeyChange?.let { (qrString, info) ->
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { pendingKeyChange = null },
            containerColor = colors.surface,
            title = {
                Text(
                    if (info.status == QrContactStatus.KEY_REVOKED) "⚠️ Ключ был отозван!" else "⚠️ Ключ собеседника изменился",
                    color = colors.danger,
                )
            },
            text = {
                Text(
                    "${info.message}\n\nСтарый: ${info.oldFingerprint ?: "—"}\nНовый: ${info.newFingerprint}",
                    color = colors.text,
                )
            },
            confirmButton = {
                androidx.compose.material3.TextButton(
                    onClick = {
                        val oldId = info.oldUserId ?: return@TextButton
                        pendingKeyChange = null
                        busy = true
                        scope.launch {
                            val res = withContext(Dispatchers.IO) {
                                runCatching {
                                    RelayRuntime.repository.verifyContactQr(oldId, qrString, true).directChatId
                                }
                            }
                            res
                                .onSuccess { chatId ->
                                    received = true
                                    Haptics.heavy(view)
                                    onContactAdded(chatId)
                                }
                                .onFailure { manualError = it.userErrorMessage("Не удалось обновить ключ") }
                            busy = false
                        }
                    },
                ) { Text("Подтвердить замену", color = colors.accent) }
            },
            dismissButton = {
                androidx.compose.material3.TextButton(onClick = { pendingKeyChange = null }) {
                    Text("Отмена", color = colors.muted)
                }
            },
        )
    }
}

private fun Throwable.userErrorMessage(fallback: String): String = when (this) {
    is RelayException.InvalidInput -> detail
    is RelayException.Protocol -> detail
    is RelayException.Crypto -> detail
    is RelayException.Storage -> detail
    else -> message ?: fallback
}
