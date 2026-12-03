package dev.relay.mesh.ui.screens.chats

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Campaign
import androidx.compose.material.icons.rounded.Groups
import androidx.compose.material.icons.rounded.QrCode2
import androidx.compose.material.icons.rounded.QrCodeScanner
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.core.ChatKind
import dev.relay.mesh.core.ChatSummary
import dev.relay.mesh.service.MeshForegroundService
import dev.relay.mesh.ui.components.LocalPulseDot
import dev.relay.mesh.ui.components.MeshAvatar
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.ui.viewmodel.ChatsViewModel
import dev.relay.mesh.ui.viewmodel.RelayViewModelFactory
import dev.relay.mesh.util.Haptics
import dev.relay.mesh.util.formatChatTime
import dev.relay.mesh.util.generateQrBitmap
import dev.relay.mesh.util.hasBluetoothPermissions
import dev.relay.mesh.util.requiredMeshPermissions
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.Locale

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChatsScreen(
    onOpenChat: (String) -> Unit,
    onOpenAdd: () -> Unit,
    onOpenSettings: () -> Unit,
) {
    val repository = RelayRuntime.repository
    val vm: ChatsViewModel = viewModel(factory = RelayViewModelFactory(repository))
    val context = LocalContext.current
    val view = LocalView.current
    val colors = LocalRelayColors.current
    val identity by vm.identity.collectAsStateWithLifecycle()
    val chats by vm.chats.collectAsStateWithLifecycle()
    val peers by vm.peers.collectAsStateWithLifecycle()
    var showMyQr by rememberSaveable { mutableStateOf(false) }
    var permissionsOk by remember { mutableStateOf(hasBluetoothPermissions(context)) }
    val permissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) {
        permissionsOk = hasBluetoothPermissions(context)
        if (permissionsOk) MeshForegroundService.start(context)
    }

    LaunchedEffect(Unit) {
        if (!permissionsOk) permissionLauncher.launch(requiredMeshPermissions())
        else MeshForegroundService.start(context)
        vm.refresh()
    }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { vm.refresh() }

    Box(
        Modifier
            .fillMaxSize()
            .background(colors.surface)
            .windowInsetsPadding(WindowInsets.safeDrawing),
    ) {
        Column(Modifier.fillMaxSize()) {
            Header(
                nodeCount = peers.size,
                onMyQr = { Haptics.click(view); showMyQr = true },
                onSettings = { Haptics.click(view); onOpenSettings() },
            )
            if (!permissionsOk) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clickable { permissionLauncher.launch(requiredMeshPermissions()) }
                        .background(colors.accentSoft)
                        .padding(horizontal = 16.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = "Разрешите Bluetooth и Wi-Fi, чтобы выйти в эфир",
                        color = colors.accent,
                        style = MaterialTheme.typography.labelSmall,
                    )
                }
            }
            LazyColumn(
                Modifier.weight(1f).fillMaxWidth(),
                contentPadding = PaddingValues(bottom = 96.dp),
            ) {
                items(chats, key = { it.id }) { chat ->
                    ChatRow(chat = chat, onClick = { Haptics.tick(view); onOpenChat(chat.id) })
                }
            }
        }

        ScanFab(
            onClick = { Haptics.click(view); onOpenAdd() },
            modifier = Modifier
                .align(Alignment.BottomEnd)
                .navigationBarsPadding()
                .padding(end = 18.dp, bottom = 22.dp),
        )
    }

    if (showMyQr) {
        val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
        val scope = rememberCoroutineScope()
        val clipboard = LocalClipboardManager.current
        var qr by remember { mutableStateOf<Bitmap?>(null) }
        var fingerprint by remember { mutableStateOf("") }
        var payload by remember { mutableStateOf("") }
        LaunchedEffect(showMyQr, identity?.userId) {
            runCatching {
                payload = withContext(Dispatchers.IO) { repository.qrPayload() }
                fingerprint = withContext(Dispatchers.IO) { repository.fingerprint() }
                qr = withContext(Dispatchers.IO) { generateQrBitmap(payload, 720) }
            }
        }
        ModalBottomSheet(
            onDismissRequest = { showMyQr = false },
            sheetState = sheetState,
            containerColor = colors.surface,
            dragHandle = {
                Box(
                    Modifier
                        .padding(top = 10.dp, bottom = 6.dp)
                        .size(width = 36.dp, height = 4.dp)
                        .clip(RoundedCornerShape(2.dp))
                        .background(colors.line),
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
                    text = identity?.nickname ?: "Мой QR-код",
                    style = MaterialTheme.typography.titleLarge,
                    color = colors.text,
                    modifier = Modifier.padding(top = 4.dp),
                )
                Text(
                    text = "Покажите этот код собеседнику для обмена ключами",
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.muted,
                    modifier = Modifier.padding(top = 3.dp, bottom = 12.dp),
                )
                Box(
                    Modifier
                        .size(196.dp)
                        .clip(RoundedCornerShape(20.dp))
                        .background(Color.White)
                        .border(1.dp, colors.line, RoundedCornerShape(20.dp))
                        .padding(14.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    qr?.let {
                        Image(
                            bitmap = it.asImageBitmap(),
                            contentDescription = "QR идентичности Relay",
                            modifier = Modifier.fillMaxSize(),
                        )
                    }
                }
                Spacer(Modifier.height(14.dp))
                val cleanFp = fingerprint.filter { it.isLetterOrDigit() }.lowercase()
                val shortFp = if (cleanFp.length >= 12) {
                    "ed25519: ${cleanFp.take(8)}...${cleanFp.takeLast(6)}"
                } else "ed25519: …"
                Text(
                    text = shortFp,
                    style = MaterialTheme.typography.labelSmall.copy(fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace),
                    color = colors.muted,
                    modifier = Modifier
                        .clip(RoundedCornerShape(8.dp))
                        .background(colors.surfaceAlt)
                        .clickable {
                            clipboard.setText(AnnotatedString(cleanFp))
                            Toast.makeText(context, "Отпечаток скопирован", Toast.LENGTH_SHORT).show()
                        }
                        .padding(horizontal = 12.dp, vertical = 6.dp),
                )
                Spacer(Modifier.height(18.dp))
                androidx.compose.material3.Button(
                    onClick = { scope.launch { sheetState.hide() }.invokeOnCompletion { showMyQr = false } },
                    shape = RoundedCornerShape(12.dp),
                    colors = androidx.compose.material3.ButtonDefaults.buttonColors(
                        containerColor = colors.accent,
                        contentColor = Color.White,
                    ),
                    modifier = Modifier.fillMaxWidth().height(48.dp),
                ) {
                    Text("Закрыть", fontWeight = FontWeight.SemiBold)
                }
            }
        }
    }
}

@Composable
private fun Header(nodeCount: Int, onMyQr: () -> Unit, onSettings: () -> Unit) {
    val colors = LocalRelayColors.current
    Row(
        Modifier
            .fillMaxWidth()
            .height(54.dp)
            .background(colors.surface)
            .border(width = 0.5.dp, color = colors.line)
            .padding(horizontal = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text("Relay", fontSize = 20.sp, fontWeight = FontWeight.Bold, letterSpacing = (-0.4).sp, color = colors.text)
        Spacer(Modifier.width(10.dp))
        Row(
            Modifier
                .clip(RoundedCornerShape(999.dp))
                .background(colors.accentSoft)
                .padding(horizontal = 10.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            LocalPulseDot(active = true, color = colors.online)
            Spacer(Modifier.width(6.dp))
            Text(
                text = nodeLabel(nodeCount),
                style = MaterialTheme.typography.labelMedium,
                color = colors.accent,
                fontWeight = FontWeight.SemiBold,
            )
        }
        Spacer(Modifier.weight(1f))
        Box(
            Modifier.size(36.dp).clip(CircleShape).clickable(onClick = onMyQr),
            contentAlignment = Alignment.Center,
        ) {
            Icon(Icons.Rounded.QrCode2, contentDescription = "Мой QR-код", tint = colors.accent, modifier = Modifier.size(20.dp))
        }
        Spacer(Modifier.width(2.dp))
        Box(
            Modifier.size(36.dp).clip(CircleShape).clickable(onClick = onSettings),
            contentAlignment = Alignment.Center,
        ) {
            Icon(Icons.Rounded.Settings, contentDescription = "Настройки", tint = colors.accent, modifier = Modifier.size(20.dp))
        }
    }
}

@Composable
private fun ChatRow(chat: ChatSummary, onClick: () -> Unit) {
    val colors = LocalRelayColors.current
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val background = if (pressed) colors.surfaceAlt else Color.Transparent
    val unread = chat.unreadCount > 0u
    Box(
        Modifier
            .fillMaxWidth()
            .height(72.dp)
            .background(background)
            .clickable(interactionSource = interaction, indication = null, onClick = onClick),
    ) {
        Row(
            Modifier.fillMaxSize().padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (chat.kind == ChatKind.BROADCAST) {
                Box(
                    Modifier.size(50.dp).clip(CircleShape).background(colors.accent),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(Icons.Rounded.Campaign, contentDescription = null, tint = Color.White, modifier = Modifier.size(25.dp))
                }
            } else {
                MeshAvatar(name = chat.title, id = chat.id, size = 50.dp)
            }
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        text = chat.title,
                        style = MaterialTheme.typography.titleMedium,
                        color = colors.text,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    Spacer(Modifier.width(8.dp))
                    Text(
                        text = formatChatTime(chat.lastMessageAtMs),
                        style = MaterialTheme.typography.labelSmall,
                        color = colors.muted,
                    )
                }
                Spacer(Modifier.height(3.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        text = chat.lastMessagePreview.ifBlank {
                            when (chat.kind) {
                                ChatKind.BROADCAST -> "TTL 2 прыжка"
                                ChatKind.GROUP -> "${chat.memberCount} участников"
                                ChatKind.DIRECT -> "Зашифрованный чат"
                            }
                        },
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.muted,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    if (chat.kind == ChatKind.GROUP) {
                        Spacer(Modifier.width(5.dp))
                        Icon(Icons.Rounded.Groups, contentDescription = null, tint = colors.muted, modifier = Modifier.size(13.dp))
                    }
                    if (unread) {
                        Spacer(Modifier.width(8.dp))
                        Box(
                            Modifier
                                .clip(RoundedCornerShape(999.dp))
                                .background(colors.accent)
                                .padding(horizontal = 7.dp, vertical = 2.dp),
                        ) {
                            Text(
                                if (chat.unreadCount > 99u) "99+" else chat.unreadCount.toString(),
                                color = Color.White,
                                style = MaterialTheme.typography.labelSmall,
                                fontWeight = FontWeight.Bold,
                            )
                        }
                    }
                }
            }
        }
        Box(
            Modifier
                .align(Alignment.BottomStart)
                .padding(start = 78.dp)
                .fillMaxWidth()
                .height(0.5.dp)
                .background(colors.line),
        )
    }
}

@Composable
private fun ScanFab(onClick: () -> Unit, modifier: Modifier = Modifier) {
    val colors = LocalRelayColors.current
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val scale by animateFloatAsState(if (pressed) 0.9f else 1f, spring(dampingRatio = 0.6f), label = "fab-scale")
    Box(
        modifier
            .size(54.dp)
            .graphicsLayer { scaleX = scale; scaleY = scale }
            .clip(CircleShape)
            .background(colors.accent)
            .clickable(interactionSource = interaction, indication = null, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(Icons.Rounded.QrCodeScanner, contentDescription = "Сканировать QR собеседника", tint = Color.White, modifier = Modifier.size(24.dp))
    }
}

private fun nodeLabel(count: Int): String {
    val mod10 = count % 10
    val mod100 = count % 100
    val word = when {
        mod10 == 1 && mod100 != 11 -> "узел"
        mod10 in 2..4 && mod100 !in 12..14 -> "узла"
        else -> "узлов"
    }
    return "$count $word рядом"
}
