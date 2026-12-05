package dev.relay.mesh.ui.screens.chat

import android.graphics.Bitmap
import android.widget.Toast
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import coil.compose.AsyncImage
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.core.ChatKind
import dev.relay.mesh.core.ChatSummary
import dev.relay.mesh.core.Contact
import dev.relay.mesh.core.RelayException
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.util.Haptics
import dev.relay.mesh.util.generateQrBitmap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import kotlin.math.abs

@Composable
internal fun ChatInfoDialog(
    chat: ChatSummary?,
    nodeCount: Int,
    directContact: Contact?,
    onDismiss: () -> Unit,
    onRotateGroupKeys: () -> Unit,
    onVerifyContactQr: () -> Unit,
    onDeleteChat: () -> Unit,
    onLeaveGroup: () -> Unit,
) {
    val colors = LocalRelayColors.current
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.surface,
        title = { Text(chat?.title ?: "Чат", color = colors.text) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                InfoRow("Тип", when (chat?.kind) {
                    ChatKind.BROADCAST -> "Локальный эфир"
                    ChatKind.GROUP -> "Группа"
                    else -> "Личный чат"
                })
                InfoRow("Узлов в радиусе", nodeCount.toString())
                if (chat?.kind == ChatKind.GROUP) {
                    InfoRow("Участников рядом", (chat?.nearbyMemberCount ?: 0u).toString())
                } else {
                    InfoRow("Участников", (chat?.memberCount ?: 0).toString())
                }
                InfoRow("TTL", when (chat?.kind) {
                    ChatKind.BROADCAST -> "2 прыжка"
                    ChatKind.GROUP -> "5 прыжков"
                    else -> "7 прыжков"
                })
                InfoRow("Шифрование", when (chat?.kind) {
                    ChatKind.BROADCAST -> "Ed25519 подпись"
                    ChatKind.GROUP -> "Hash Ratchet + Ed25519"
                    else -> "Noise XX + ChaCha20"
                })
                if (directContact != null) {
                    InfoRow(
                        "Верификация",
                        when {
                            directContact.revoked -> "⚠️ Ключ отозван"
                            directContact.keyChangedWarning -> "⚠️ Ключ изменён"
                            directContact.verified -> "Подтверждён по QR"
                            else -> "Не подтверждён"
                        },
                    )
                }
                if (chat?.kind == ChatKind.GROUP) {
                    InfoRow("Удаление группы", if (chat?.canDelete == true) "Вы создатель" else "Только создатель")
                    TextButton(onClick = onRotateGroupKeys) {
                        Text("Обновить ключи эпохи (Forward Secrecy)", color = colors.accent)
                    }
                } else if (directContact != null) {
                    TextButton(onClick = onVerifyContactQr) {
                        Text("Проверить / обновить ключ по QR", color = colors.accent)
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text("Понятно") } },
        dismissButton = when {
            chat?.canDelete == true -> {
                {
                    TextButton(onClick = onDeleteChat) {
                        Text(
                            if (chat?.kind == ChatKind.GROUP) "Удалить группу" else "Удалить чат",
                            color = colors.danger,
                        )
                    }
                }
            }
            chat?.kind == ChatKind.GROUP -> {
                {
                    TextButton(onClick = onLeaveGroup) {
                        Text("Покинуть группу", color = colors.danger)
                    }
                }
            }
            else -> null
        },
    )
}

@Composable
internal fun VerifyContactQrDialog(
    directContact: Contact,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val colors = LocalRelayColors.current
    val clipboard = LocalClipboardManager.current
    val scope = rememberCoroutineScope()
    var qrInput by remember { mutableStateOf("") }
    var confirmChange by remember { mutableStateOf(false) }
    var verifyErr by remember { mutableStateOf<String?>(null) }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.surface,
        title = { Text("Проверка ключа по QR", color = colors.text) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    "Вставьте актуальный QR-ключ собеседника (${directContact.nickname}) для ручной повторной верификации.",
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.muted,
                )
                OutlinedTextField(
                    value = qrInput,
                    onValueChange = { qrInput = it; verifyErr = null },
                    placeholder = { Text("relay://peer?v=2&…") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TextButton(onClick = { clipboard.getText()?.text?.let { qrInput = it } }) {
                        Text("Вставить", color = colors.accent)
                    }
                    TextButton(onClick = { confirmChange = !confirmChange }) {
                        Text(
                            if (confirmChange) "✓ Подтвердить смену ключа" else "Разрешить смену ключа",
                            color = if (confirmChange) colors.accent else colors.muted,
                        )
                    }
                }
                verifyErr?.let {
                    Text(it, color = colors.danger, style = MaterialTheme.typography.labelSmall)
                }
            }
        },
        confirmButton = {
            val trimmedQr = qrInput.trim()
            TextButton(
                enabled = trimmedQr.startsWith("relay://peer", ignoreCase = true) ||
                    trimmedQr.startsWith("relay://id/", ignoreCase = true),
                onClick = {
                    scope.launch {
                        runCatching {
                            withContext(Dispatchers.IO) {
                                RelayRuntime.repository.verifyContactQr(
                                    directContact.userId,
                                    trimmedQr,
                                    confirmChange,
                                )
                            }
                        }.onSuccess {
                            onDismiss()
                            Toast.makeText(context, "Ключ контакта подтверждён", Toast.LENGTH_SHORT).show()
                        }.onFailure {
                            verifyErr = (it as? RelayException.InvalidInput)?.detail
                                ?: it.message
                                ?: "Ошибка проверки QR"
                        }
                    }
                },
            ) { Text("Проверить", color = colors.accent) }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Отмена", color = colors.muted) }
        },
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun GroupQrSheet(
    groupId: String,
    groupName: String,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val view = LocalView.current
    val colors = LocalRelayColors.current
    val clipboard = LocalClipboardManager.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    var payload by remember { mutableStateOf("") }
    var qr by remember { mutableStateOf<Bitmap?>(null) }

    LaunchedEffect(groupId) {
        runCatching {
            val uri = withContext(Dispatchers.IO) { RelayRuntime.repository.exportGroupQr(groupId) }
            payload = uri
            qr = withContext(Dispatchers.IO) { generateQrBitmap(uri, 720) }
        }
    }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = colors.card,
        dragHandle = {
            Box(
                Modifier
                    .padding(top = 10.dp, bottom = 6.dp)
                    .size(width = 36.dp, height = 4.dp)
                    .clip(RoundedCornerShape(2.dp))
                    .background(colors.cardLine),
            )
        },
    ) {
        Column(
            Modifier
                .fillMaxWidth()
                .padding(start = 24.dp, end = 24.dp, bottom = 28.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(
                text = groupName,
                style = MaterialTheme.typography.titleLarge,
                color = colors.text,
                modifier = Modifier.padding(top = 4.dp),
            )
            Text(
                text = "Покажите этот QR-код участнику, чтобы он присоединился к группе без интернета",
                style = MaterialTheme.typography.bodyMedium,
                color = colors.muted,
                textAlign = TextAlign.Center,
                modifier = Modifier.padding(top = 4.dp, bottom = 14.dp),
            )
            Box(
                Modifier
                    .size(210.dp)
                    .clip(RoundedCornerShape(20.dp))
                    .background(Color.White)
                    .border(1.dp, colors.cardLine, RoundedCornerShape(20.dp))
                    .padding(14.dp),
                contentAlignment = Alignment.Center,
            ) {
                qr?.let {
                    Image(
                        bitmap = it.asImageBitmap(),
                        contentDescription = "QR-приглашение в группу",
                        modifier = Modifier.fillMaxSize(),
                    )
                }
            }
            Spacer(Modifier.height(18.dp))
            Button(
                onClick = {
                    if (payload.isNotEmpty()) {
                        clipboard.setText(AnnotatedString(payload))
                        Haptics.tick(view)
                        Toast.makeText(context, "Ключ приглашения скопирован", Toast.LENGTH_SHORT).show()
                    }
                },
                enabled = payload.isNotEmpty(),
                shape = RoundedCornerShape(13.dp),
                colors = ButtonDefaults.buttonColors(
                    containerColor = colors.accent,
                    contentColor = Color.White,
                ),
                modifier = Modifier.fillMaxWidth().height(48.dp),
            ) {
                Text("Скопировать ключ приглашения", fontWeight = FontWeight.SemiBold)
            }
            Spacer(Modifier.height(8.dp))
            OutlinedButton(
                onClick = {
                    scope.launch { sheetState.hide() }.invokeOnCompletion { onDismiss() }
                },
                shape = RoundedCornerShape(13.dp),
                modifier = Modifier.fillMaxWidth().height(46.dp),
            ) {
                Text("Закрыть", color = colors.text)
            }
        }
    }
}

@Composable
internal fun PhotoViewerDialog(path: String, onDismiss: () -> Unit) {
    val view = LocalView.current
    var scale by remember { mutableFloatStateOf(1f) }
    var pan by remember { mutableStateOf(Offset.Zero) }
    var dragDismissY by remember { mutableFloatStateOf(0f) }

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        val backdropAlpha = (0.97f * (1f - (abs(dragDismissY) / 550f).coerceIn(0f, 0.75f)))
        Box(
            Modifier
                .fillMaxSize()
                .background(Color.Black.copy(alpha = backdropAlpha))
                .pointerInput(Unit) {
                    detectTapGestures(
                        onDoubleTap = {
                            Haptics.click(view)
                            if (scale > 1.1f) {
                                scale = 1f
                                pan = Offset.Zero
                            } else {
                                scale = 2.4f
                            }
                        },
                        onTap = {
                            if (scale <= 1.05f) onDismiss()
                        },
                    )
                }
                .pointerInput(Unit) {
                    detectTransformGestures { _, gesturePan, gestureZoom, _ ->
                        val nextScale = (scale * gestureZoom).coerceIn(1f, 4f)
                        scale = nextScale
                        if (nextScale > 1.02f) {
                            pan = Offset(
                                (pan.x + gesturePan.x).coerceIn(-600f, 600f),
                                (pan.y + gesturePan.y).coerceIn(-800f, 800f),
                            )
                            dragDismissY = 0f
                        } else {
                            pan = Offset.Zero
                            dragDismissY += gesturePan.y
                            if (abs(dragDismissY) > 220f) {
                                onDismiss()
                            }
                        }
                    }
                },
            contentAlignment = Alignment.Center,
        ) {
            AsyncImage(
                model = File(path),
                contentDescription = "Фото",
                contentScale = ContentScale.Fit,
                modifier = Modifier
                    .fillMaxSize()
                    .padding(12.dp)
                    .graphicsLayer {
                        scaleX = scale
                        scaleY = scale
                        translationX = pan.x
                        translationY = pan.y + dragDismissY
                    },
            )
            IconButton(
                onClick = onDismiss,
                modifier = Modifier
                    .align(Alignment.TopEnd)
                    .windowInsetsPadding(WindowInsets.safeDrawing)
                    .padding(16.dp)
                    .clip(CircleShape)
                    .background(Color.Black.copy(alpha = 0.45f)),
            ) {
                Icon(Icons.Rounded.Close, contentDescription = "Закрыть", tint = Color.White)
            }
        }
    }
}
