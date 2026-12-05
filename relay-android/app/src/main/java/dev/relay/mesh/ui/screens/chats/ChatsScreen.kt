package dev.relay.mesh.ui.screens.chats

import android.content.Context
import android.graphics.Bitmap
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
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
import androidx.compose.material.icons.rounded.ChevronRight
import androidx.compose.material.icons.rounded.GraphicEq
import androidx.compose.material.icons.rounded.GroupAdd
import androidx.compose.material.icons.rounded.Groups
import androidx.compose.material.icons.rounded.QrCode2
import androidx.compose.material.icons.rounded.QrCodeScanner
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.core.ChatKind
import dev.relay.mesh.core.ChatSummary
import dev.relay.mesh.service.MeshForegroundService
import dev.relay.mesh.transport.TransportKind
import dev.relay.mesh.ui.components.DeleteChatDialog
import dev.relay.mesh.ui.components.LeaveGroupDialog
import dev.relay.mesh.ui.components.LocalPulseDot
import dev.relay.mesh.ui.components.MeshAvatar
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.ui.viewmodel.ChatsViewModel
import dev.relay.mesh.ui.viewmodel.RelayViewModelFactory
import dev.relay.mesh.util.Haptics
import dev.relay.mesh.util.formatBytes
import dev.relay.mesh.util.formatChatTime
import dev.relay.mesh.util.generateQrBitmap
import dev.relay.mesh.util.hasBluetoothPermissions
import dev.relay.mesh.util.requiredMeshPermissions
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val BROADCAST_CHAT_ID = "broadcast"

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChatsScreen(
    onOpenChat: (String) -> Unit,
    onOpenAdd: () -> Unit,
    onOpenSettings: () -> Unit,
) {
    val repository = RelayRuntime.repository
    val coordinator = RelayRuntime.coordinator
    val vm: ChatsViewModel = viewModel(factory = RelayViewModelFactory(repository))
    val context = LocalContext.current
    val view = LocalView.current
    val colors = LocalRelayColors.current
    val identity by vm.identity.collectAsStateWithLifecycle()
    val chats by vm.chats.collectAsStateWithLifecycle()
    val nodeCount by vm.nodeCount.collectAsStateWithLifecycle()
    val meshRunning by coordinator.running.collectAsStateWithLifecycle()
    var showMyQr by rememberSaveable { mutableStateOf(false) }
    var showCreateGroup by rememberSaveable { mutableStateOf(false) }
    var showDiagnostics by rememberSaveable { mutableStateOf(false) }
    var chatToDelete by remember { mutableStateOf<ChatSummary?>(null) }
    var groupToLeave by remember { mutableStateOf<ChatSummary?>(null) }
    var permissionsOk by remember { mutableStateOf(hasBluetoothPermissions(context)) }
    val permissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) {
        permissionsOk = hasBluetoothPermissions(context)
        MeshForegroundService.start(context)
    }

    LaunchedEffect(Unit) {
        // The update push stream lives in the same foreground service and does
        // not need Bluetooth permissions, so start it even while the mesh
        // permission dialog is open. BLE/Wi-Fi start themselves only when their
        // own runtime permissions are granted.
        MeshForegroundService.start(context)
        if (!permissionsOk) permissionLauncher.launch(requiredMeshPermissions())
        vm.refresh()
    }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { vm.refresh() }

    val broadcastChat = chats.firstOrNull { it.kind == ChatKind.BROADCAST }
    val personalChats = chats.filter { it.kind != ChatKind.BROADCAST }

    Box(
        Modifier
            .fillMaxSize()
            .background(colors.grouped)
            .windowInsetsPadding(WindowInsets.safeDrawing),
    ) {
        Column(Modifier.fillMaxSize()) {
            ChatsHeader(
                active = meshRunning || nodeCount > 0,
                nodeCount = nodeCount,
                onStatus = { Haptics.click(view); showDiagnostics = true },
                onCreateGroup = { Haptics.click(view); showCreateGroup = true },
                onMyQr = { Haptics.click(view); showMyQr = true },
                onSettings = { Haptics.click(view); onOpenSettings() },
            )

            if (!permissionsOk) {
                PermissionBanner(
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 2.dp),
                    onClick = { permissionLauncher.launch(requiredMeshPermissions()) },
                )
            }

            NearbyCard(
                chat = broadcastChat,
                nodeCount = nodeCount,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
                onClick = {
                    Haptics.tick(view)
                    onOpenChat(broadcastChat?.id ?: BROADCAST_CHAT_ID)
                },
            )

            Row(
                Modifier
                    .fillMaxWidth()
                    .padding(start = 22.dp, end = 22.dp, top = 10.dp, bottom = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    "ЧАТЫ И ГРУППЫ",
                    style = MaterialTheme.typography.labelSmall,
                    color = colors.muted,
                    fontWeight = FontWeight.SemiBold,
                    letterSpacing = 0.6.sp,
                )
                if (personalChats.isNotEmpty()) {
                    Spacer(Modifier.width(7.dp))
                    Text(
                        personalChats.size.toString(),
                        style = MaterialTheme.typography.labelSmall,
                        color = colors.muted.copy(alpha = 0.7f),
                    )
                }
            }

            if (personalChats.isEmpty()) {
                EmptyPersonalChats(
                    onScan = { Haptics.click(view); onOpenAdd() },
                    modifier = Modifier.weight(1f).fillMaxWidth(),
                )
            } else {
                LazyColumn(
                    Modifier.weight(1f).fillMaxWidth(),
                    contentPadding = PaddingValues(start = 14.dp, end = 14.dp, top = 2.dp, bottom = 104.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    items(personalChats, key = { it.id }) { chat ->
                        ChatRow(
                            chat = chat,
                            onClick = { Haptics.tick(view); onOpenChat(chat.id) },
                            onLongClick = {
                                if (chat.canDelete) {
                                    Haptics.heavy(view)
                                    chatToDelete = chat
                                } else if (chat.kind == ChatKind.GROUP) {
                                    Haptics.heavy(view)
                                    groupToLeave = chat
                                }
                            },
                        )
                    }
                }
            }
        }

        if (personalChats.isNotEmpty()) {
            ScanFab(
                onClick = { Haptics.click(view); onOpenAdd() },
                modifier = Modifier
                    .align(Alignment.BottomEnd)
                    .navigationBarsPadding()
                    .padding(end = 18.dp, bottom = 22.dp),
            )
        }
    }

    if (showDiagnostics) {
        NetworkDiagnosticsSheet(
            nodeCount = nodeCount,
            onDismiss = { showDiagnostics = false },
        )
    }

    if (showCreateGroup) {
        CreateGroupSheet(
            onDismiss = { showCreateGroup = false },
            onCreate = { name, onDone, onError ->
                vm.createGroup(
                    name = name,
                    onCreated = { group ->
                        onDone()
                        showCreateGroup = false
                        onOpenChat(group.groupId)
                    },
                    onError = onError,
                )
            },
        )
    }

    chatToDelete?.let { target ->
        DeleteChatDialog(
            chat = target,
            onDismiss = { chatToDelete = null },
            onConfirm = { forEveryone ->
                chatToDelete = null
                vm.deleteChat(target.id, forEveryone) { msg ->
                    Toast.makeText(context, msg, Toast.LENGTH_SHORT).show()
                }
            },
            onLeaveGroup = if (target.kind == ChatKind.GROUP) {
                {
                    chatToDelete = null
                    vm.leaveGroup(target.id) { msg ->
                        Toast.makeText(context, msg, Toast.LENGTH_SHORT).show()
                    }
                }
            } else {
                null
            },
        )
    }

    groupToLeave?.let { target ->
        LeaveGroupDialog(
            chat = target,
            onDismiss = { groupToLeave = null },
            onConfirm = {
                groupToLeave = null
                vm.leaveGroup(target.id) { msg ->
                    Toast.makeText(context, msg, Toast.LENGTH_SHORT).show()
                }
            },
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
                    text = identity?.nickname ?: "Мой QR-код",
                    style = MaterialTheme.typography.titleLarge,
                    color = colors.text,
                    modifier = Modifier.padding(top = 4.dp),
                )
                Text(
                    text = "Покажите этот код собеседнику для обмена ключами",
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.muted,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.padding(top = 3.dp, bottom = 14.dp),
                )
                QRPlate(qr = qr)
                Spacer(Modifier.height(14.dp))
                val cleanFp = fingerprint.filter { it.isLetterOrDigit() }.lowercase()
                val shortFp = if (cleanFp.length >= 12) {
                    "ed25519: ${cleanFp.take(8)}...${cleanFp.takeLast(6)}"
                } else "ed25519: …"
                Text(
                    text = shortFp,
                    style = MaterialTheme.typography.labelSmall.copy(fontFamily = FontFamily.Monospace),
                    color = colors.muted,
                    modifier = Modifier
                        .clip(RoundedCornerShape(9.dp))
                        .background(colors.surfaceAlt)
                        .clickable {
                            clipboard.setText(AnnotatedString(cleanFp))
                            Haptics.tick(view)
                            Toast.makeText(context, "Отпечаток скопирован", Toast.LENGTH_SHORT).show()
                        }
                        .padding(horizontal = 12.dp, vertical = 7.dp),
                )
                Spacer(Modifier.height(18.dp))
                Button(
                    onClick = { scope.launch { sheetState.hide() }.invokeOnCompletion { showMyQr = false } },
                    shape = RoundedCornerShape(13.dp),
                    colors = ButtonDefaults.buttonColors(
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
private fun ChatsHeader(
    active: Boolean,
    nodeCount: Int,
    onStatus: () -> Unit,
    onCreateGroup: () -> Unit,
    onMyQr: () -> Unit,
    onSettings: () -> Unit,
) {
    val colors = LocalRelayColors.current
    Column(
        Modifier
            .fillMaxWidth()
            .padding(start = 20.dp, end = 14.dp, top = 10.dp, bottom = 8.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                "Relay",
                fontSize = 31.sp,
                fontWeight = FontWeight.Bold,
                letterSpacing = (-1).sp,
                color = colors.text,
            )
            Spacer(Modifier.weight(1f))
            HeaderAction(
                icon = Icons.Rounded.GroupAdd,
                description = "Создать группу",
                onClick = onCreateGroup,
            )
            Spacer(Modifier.width(8.dp))
            HeaderAction(
                icon = Icons.Rounded.QrCode2,
                description = "Мой QR",
                onClick = onMyQr,
            )
            Spacer(Modifier.width(8.dp))
            HeaderAction(
                icon = Icons.Rounded.Settings,
                description = "Настройки",
                onClick = onSettings,
            )
        }
        Spacer(Modifier.height(9.dp))
        Row(
            Modifier
                .clip(RoundedCornerShape(999.dp))
                .background(colors.card)
                .border(1.dp, colors.cardLine, RoundedCornerShape(999.dp))
                .clickable(onClick = onStatus)
                .padding(start = 11.dp, end = 8.dp, top = 7.dp, bottom = 7.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            LocalPulseDot(active = active, color = if (active) colors.online else colors.muted)
            Spacer(Modifier.width(7.dp))
            Text(
                text = if (active) "Mesh активен • ${nodeLabel(nodeCount)}" else "Mesh в ожидании • ${nodeLabel(nodeCount)}",
                style = MaterialTheme.typography.labelMedium,
                color = if (active) colors.accent else colors.muted,
                fontWeight = FontWeight.SemiBold,
            )
            Spacer(Modifier.width(2.dp))
            Icon(
                Icons.Rounded.ChevronRight,
                contentDescription = "Диагностика эфира",
                tint = colors.muted,
                modifier = Modifier.size(16.dp),
            )
        }
    }
}

@Composable
private fun HeaderAction(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    description: String,
    onClick: () -> Unit,
) {
    val colors = LocalRelayColors.current
    Box(
        Modifier
            .size(42.dp)
            .clip(CircleShape)
            .background(colors.card)
            .border(1.dp, colors.cardLine, CircleShape)
            .clickable(onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, contentDescription = description, tint = colors.accent, modifier = Modifier.size(20.dp))
    }
}

@Composable
private fun PermissionBanner(modifier: Modifier = Modifier, onClick: () -> Unit) {
    val colors = LocalRelayColors.current
    Row(
        modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(13.dp))
            .background(colors.accentSoft)
            .clickable(onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = "Разрешите Bluetooth и Wi-Fi, чтобы выйти в эфир",
            color = colors.accent,
            style = MaterialTheme.typography.labelSmall,
        )
    }
}

@Composable
private fun NearbyCard(
    chat: ChatSummary?,
    nodeCount: Int,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    val colors = LocalRelayColors.current
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val shape = RoundedCornerShape(18.dp)
    Column(
        modifier
            .fillMaxWidth()
            .clip(shape)
            .background(if (pressed) colors.surfaceAlt else colors.card)
            .border(1.dp, colors.cardLine, shape)
            .clickable(interactionSource = interaction, indication = null, onClick = onClick)
            .padding(15.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(
                Modifier
                    .size(46.dp)
                    .clip(RoundedCornerShape(14.dp))
                    .background(colors.accentSoft),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    Icons.Rounded.GraphicEq,
                    contentDescription = null,
                    tint = colors.accent,
                    modifier = Modifier.size(23.dp),
                )
            }
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Text(
                    "Локальный эфир (Рядом)",
                    style = MaterialTheme.typography.titleMedium,
                    color = colors.text,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Row(
                    Modifier.padding(top = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    LocalPulseDot(active = nodeCount > 0, color = if (nodeCount > 0) colors.online else colors.muted)
                    Spacer(Modifier.width(6.dp))
                    Text(
                        "${radiusLabel(nodeCount)}",
                        style = MaterialTheme.typography.labelSmall,
                        color = if (nodeCount > 0) colors.accent else colors.muted,
                    )
                }
            }
            Icon(
                Icons.Rounded.ChevronRight,
                contentDescription = "Открыть канал",
                tint = colors.muted,
                modifier = Modifier.size(20.dp),
            )
        }
        Spacer(Modifier.height(12.dp))
        Box(Modifier.fillMaxWidth().height(1.dp).background(colors.cardLine))
        Spacer(Modifier.height(10.dp))
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = chat?.lastMessagePreview?.takeIf { it.isNotBlank() }
                    ?: "Пока тихо. Отправьте первую передачу в эфир.",
                style = MaterialTheme.typography.bodyMedium,
                color = if (chat?.lastMessagePreview.isNullOrBlank()) colors.muted.copy(alpha = 0.85f) else colors.text.copy(alpha = 0.82f),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            val stamp = chat?.lastMessageAtMs ?: 0L
            if (stamp > 0) {
                Spacer(Modifier.width(10.dp))
                Text(
                    formatChatTime(stamp),
                    style = MaterialTheme.typography.labelSmall,
                    color = colors.muted,
                )
            }
            val unread = chat?.unreadCount ?: 0u
            if (unread > 0u) {
                Spacer(Modifier.width(8.dp))
                Box(
                    Modifier
                        .clip(RoundedCornerShape(999.dp))
                        .background(colors.accent)
                        .padding(horizontal = 7.dp, vertical = 2.dp),
                ) {
                    Text(
                        if (unread > 99u) "99+" else unread.toString(),
                        color = Color.White,
                        style = MaterialTheme.typography.labelSmall,
                        fontWeight = FontWeight.Bold,
                    )
                }
            }
        }
    }
}

@Composable
private fun EmptyPersonalChats(onScan: () -> Unit, modifier: Modifier = Modifier) {
    val colors = LocalRelayColors.current
    Box(modifier, contentAlignment = Alignment.Center) {
        Column(
            Modifier
                .padding(horizontal = 28.dp, vertical = 16.dp)
                .fillMaxWidth()
                .clip(RoundedCornerShape(22.dp))
                .background(colors.card)
                .border(1.dp, colors.cardLine, RoundedCornerShape(22.dp))
                .padding(horizontal = 24.dp, vertical = 26.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Box(
                Modifier
                    .size(78.dp)
                    .clip(CircleShape)
                    .background(colors.accentSoft),
                contentAlignment = Alignment.Center,
            ) {
                Canvas(Modifier.matchParentSize()) {
                    val centerPoint = center
                    val base = size.minDimension / 2f
                    repeat(3) { ring ->
                        drawCircle(
                            color = colors.accent.copy(alpha = 0.22f),
                            radius = base * (0.36f + ring * 0.19f),
                            center = centerPoint,
                            style = Stroke(width = 1.dp.toPx()),
                        )
                    }
                }
                Icon(
                    Icons.Rounded.QrCode2,
                    contentDescription = null,
                    tint = colors.accent,
                    modifier = Modifier.size(30.dp),
                )
            }
            Spacer(Modifier.height(16.dp))
            Text(
                "Нет личных чатов",
                style = MaterialTheme.typography.titleMedium,
                color = colors.text,
                fontWeight = FontWeight.SemiBold,
            )
            Text(
                "Добавьте собеседника по QR-коду, чтобы общаться с E2EE-шифрованием без интернета.",
                style = MaterialTheme.typography.bodyMedium,
                color = colors.muted,
                textAlign = TextAlign.Center,
                modifier = Modifier.padding(top = 7.dp, bottom = 18.dp),
            )
            Button(
                onClick = onScan,
                shape = RoundedCornerShape(13.dp),
                colors = ButtonDefaults.buttonColors(
                    containerColor = colors.accent,
                    contentColor = Color.White,
                ),
                contentPadding = PaddingValues(horizontal = 18.dp, vertical = 11.dp),
            ) {
                Icon(
                    Icons.Rounded.QrCodeScanner,
                    contentDescription = null,
                    modifier = Modifier.size(18.dp),
                )
                Spacer(Modifier.width(8.dp))
                Text("Сканировать QR", fontWeight = FontWeight.SemiBold)
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ChatRow(
    chat: ChatSummary,
    onClick: () -> Unit,
    onLongClick: () -> Unit,
) {
    val colors = LocalRelayColors.current
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val shape = RoundedCornerShape(16.dp)
    val unread = chat.unreadCount > 0u
    Row(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(if (pressed) colors.surfaceAlt else colors.card)
            .border(1.dp, colors.cardLine, shape)
            .combinedClickable(
                interactionSource = interaction,
                indication = null,
                onClick = onClick,
                onLongClick = onLongClick,
            )
            .padding(horizontal = 13.dp, vertical = 11.dp),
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
                if (chat.kind == ChatKind.GROUP) {
                    Icon(
                        Icons.Rounded.Groups,
                        contentDescription = "Группа",
                        tint = colors.accent,
                        modifier = Modifier.size(16.dp),
                    )
                    Spacer(Modifier.width(5.dp))
                }
                Text(
                    text = chat.title,
                    style = MaterialTheme.typography.titleMedium,
                    color = colors.text,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                if (chat.kind == ChatKind.GROUP) {
                    Spacer(Modifier.width(6.dp))
                    Box(
                        Modifier
                            .clip(RoundedCornerShape(6.dp))
                            .background(colors.accentSoft)
                            .padding(horizontal = 6.dp, vertical = 2.dp),
                    ) {
                        Text(
                            "ГРУППА",
                            style = MaterialTheme.typography.labelSmall.copy(fontSize = 9.sp),
                            color = colors.accent,
                            fontWeight = FontWeight.Bold,
                            letterSpacing = 0.4.sp,
                        )
                    }
                }
                Spacer(Modifier.width(8.dp))
                Text(
                    text = formatChatTime(chat.lastMessageAtMs),
                    style = MaterialTheme.typography.labelSmall,
                    color = if (unread) colors.accent else colors.muted,
                )
            }
            Spacer(Modifier.height(3.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = chat.lastMessagePreview.ifBlank {
                        when (chat.kind) {
                            ChatKind.BROADCAST -> "TTL 2 прыжка"
                            ChatKind.GROUP -> "Рядом: ${chat.nearbyMemberCount} • Приватная группа"
                            ChatKind.DIRECT -> "Личный E2EE-чат"
                        }
                    },
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.muted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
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
}

@Composable
private fun QRPlate(qr: Bitmap?) {
    val colors = LocalRelayColors.current
    Box(
        Modifier
            .size(198.dp)
            .clip(RoundedCornerShape(20.dp))
            .background(Color.White)
            .border(1.dp, colors.cardLine, RoundedCornerShape(20.dp))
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
}

@Composable
private fun ScanFab(onClick: () -> Unit, modifier: Modifier = Modifier) {
    val colors = LocalRelayColors.current
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val scale by animateFloatAsState(if (pressed) 0.9f else 1f, spring(dampingRatio = 0.6f), label = "fab-scale")
    Box(
        modifier
            .size(56.dp)
            .graphicsLayer { scaleX = scale; scaleY = scale }
            .clip(CircleShape)
            .background(colors.accent)
            .border(1.dp, Color.White.copy(alpha = 0.16f), CircleShape)
            .clickable(interactionSource = interaction, indication = null, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(Icons.Rounded.QrCodeScanner, contentDescription = "Сканировать QR собеседника", tint = Color.White, modifier = Modifier.size(24.dp))
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun CreateGroupSheet(
    onDismiss: () -> Unit,
    onCreate: (name: String, onDone: () -> Unit, onError: (String) -> Unit) -> Unit,
) {
    val colors = LocalRelayColors.current
    val view = LocalView.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var name by rememberSaveable { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }

    ModalBottomSheet(
        onDismissRequest = { if (!busy) onDismiss() },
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
                .navigationBarsPadding()
                .padding(start = 24.dp, end = 24.dp, bottom = 28.dp),
        ) {
            Text(
                "Создать группу",
                style = MaterialTheme.typography.titleLarge,
                color = colors.text,
            )
            Text(
                "Приватный офлайн-чат с шифрованием ChaCha20-Poly1305. После создания покажите QR-код участникам.",
                style = MaterialTheme.typography.bodyMedium,
                color = colors.muted,
                modifier = Modifier.padding(top = 4.dp, bottom = 16.dp),
            )
            OutlinedTextField(
                value = name,
                onValueChange = {
                    if (it.length <= 64) {
                        name = it
                        error = null
                    }
                },
                singleLine = true,
                label = { Text("Название группы") },
                placeholder = { Text("Например: Экипаж") },
                shape = RoundedCornerShape(14.dp),
                colors = OutlinedTextFieldDefaults.colors(
                    focusedTextColor = colors.text,
                    unfocusedTextColor = colors.text,
                    cursorColor = colors.accent,
                    focusedBorderColor = colors.accent,
                    unfocusedBorderColor = colors.cardLine,
                    focusedLabelColor = colors.accent,
                    unfocusedLabelColor = colors.muted,
                ),
                modifier = Modifier.fillMaxWidth(),
            )
            if (error != null) {
                Text(
                    error!!,
                    color = colors.danger,
                    style = MaterialTheme.typography.labelSmall,
                    modifier = Modifier.padding(top = 8.dp),
                )
            }
            Spacer(Modifier.height(18.dp))
            Button(
                onClick = {
                    val trimmed = name.trim()
                    if (trimmed.isEmpty() || busy) return@Button
                    Haptics.click(view)
                    busy = true
                    error = null
                    onCreate(
                        trimmed,
                        { busy = false },
                        { msg ->
                            busy = false
                            error = msg
                        },
                    )
                },
                enabled = name.trim().isNotEmpty() && !busy,
                shape = RoundedCornerShape(13.dp),
                colors = ButtonDefaults.buttonColors(
                    containerColor = colors.accent,
                    contentColor = Color.White,
                ),
                modifier = Modifier.fillMaxWidth().height(48.dp),
            ) {
                Text("Создать", fontWeight = FontWeight.SemiBold)
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun NetworkDiagnosticsSheet(
    nodeCount: Int,
    onDismiss: () -> Unit,
) {
    val colors = LocalRelayColors.current
    val coordinator = RelayRuntime.coordinator
    val repository = RelayRuntime.repository
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val running by coordinator.running.collectAsStateWithLifecycle()
    val bleRunning by coordinator.ble.running.collectAsStateWithLifecycle()
    val bleLinks by coordinator.ble.activeLinks.collectAsStateWithLifecycle()
    val bleMtu by coordinator.ble.frameMtu.collectAsStateWithLifecycle()
    val wifiRunning by coordinator.wifi.running.collectAsStateWithLifecycle()
    val wifiConnected by coordinator.wifi.connected.collectAsStateWithLifecycle()
    val wifiLinks by coordinator.wifi.activeLinks.collectAsStateWithLifecycle()
    val peers by coordinator.peers.collectAsStateWithLifecycle()
    val stats by repository.stats.collectAsStateWithLifecycle()
    val blePeers = peers.count { it.kind == TransportKind.BLE }
    val wifiPeers = peers.count { it.kind == TransportKind.WIFI_DIRECT }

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
                .padding(start = 20.dp, end = 20.dp, bottom = 28.dp),
        ) {
            Text(
                "Диагностика эфира",
                style = MaterialTheme.typography.titleLarge,
                color = colors.text,
            )
            Text(
                "Состояние радиоканалов и транзитного буфера",
                style = MaterialTheme.typography.bodyMedium,
                color = colors.muted,
                modifier = Modifier.padding(top = 3.dp, bottom = 14.dp),
            )

            Column(
                Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(16.dp))
                    .background(colors.surfaceAlt.copy(alpha = 0.55f))
                    .border(1.dp, colors.cardLine, RoundedCornerShape(16.dp)),
            ) {
                DiagRow(
                    label = "Mesh",
                    value = if (running) "активен" else "остановлен",
                    accent = running,
                )
                DiagDivider()
                DiagRow(
                    label = "Узлов в радиусе",
                    value = "$nodeCount • BLE $blePeers / Wi-Fi $wifiPeers",
                )
                DiagDivider()
                DiagRow(
                    label = "Bluetooth LE",
                    value = if (bleRunning) "${linkLabel(bleLinks)} • MTU $bleMtu Б" else "выключен",
                    accent = bleRunning,
                )
                DiagDivider()
                DiagRow(
                    label = "Wi-Fi Direct",
                    value = when {
                        !wifiRunning -> "выключен"
                        wifiConnected -> "подключено • ${linkLabel(wifiLinks)}"
                        else -> "ожидание • ${linkLabel(wifiLinks)}"
                    },
                    accent = wifiRunning,
                )
                DiagDivider()
                DiagRow(
                    label = "Транзитный буфер",
                    value = "${formatBytes(stats?.relayPoolBytes?.toLong() ?: 0L)} из ${
                        formatBytes(stats?.relayPoolQuotaBytes?.toLong() ?: 0L)
                    }",
                )
                DiagDivider()
                DiagRow(
                    label = "Очередь исходящих",
                    value = "${packetLabel(stats?.outboxPackets?.toInt() ?: 0)} • ${
                        stats?.relayPoolPackets ?: 0u
                    } в буфере",
                )
                DiagDivider()
                DiagRow(
                    label = "Активные сессии",
                    value = (stats?.activeSessions ?: 0u).toString(),
                )
                DiagDivider()
                DiagRow(
                    label = "Адаптивный PoW",
                    value = "${stats?.powDifficultyBits ?: 14u} бит • транзит ${stats?.transitPowDifficultyBits ?: 14u} бит",
                    accent = (stats?.transitPowDifficultyBits ?: 14u) > (stats?.powDifficultyBits ?: 14u),
                )
                DiagDivider()
                DiagRow(
                    label = "Хранилище ключей",
                    value = repository.hardwareSecurityBackend(),
                    accent = true,
                )
            }

            Text(
                "Данные обновляются в реальном времени. Транзитный буфер хранит только чужие зашифрованные пакеты.",
                style = MaterialTheme.typography.labelSmall,
                color = colors.muted,
                modifier = Modifier.padding(top = 12.dp, bottom = 16.dp),
            )
            Button(
                onClick = onDismiss,
                shape = RoundedCornerShape(13.dp),
                colors = ButtonDefaults.buttonColors(containerColor = colors.accent, contentColor = Color.White),
                modifier = Modifier.fillMaxWidth().height(48.dp),
            ) {
                Text("Понятно", fontWeight = FontWeight.SemiBold)
            }
        }
    }
}

@Composable
private fun DiagRow(label: String, value: String, accent: Boolean? = null) {
    val colors = LocalRelayColors.current
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 11.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            label,
            style = MaterialTheme.typography.bodyMedium,
            color = colors.text,
            modifier = Modifier.weight(1f),
        )
        if (accent != null) {
            Box(
                Modifier
                    .padding(end = 7.dp)
                    .size(6.dp)
                    .clip(CircleShape)
                    .background(if (accent) colors.online else colors.muted),
            )
        }
        Text(
            value,
            style = MaterialTheme.typography.labelSmall,
            color = if (accent == true) colors.accent else colors.muted,
            textAlign = TextAlign.End,
            modifier = Modifier.weight(1.05f),
        )
    }
}

@Composable
private fun DiagDivider() {
    Box(Modifier.fillMaxWidth().height(1.dp).background(LocalRelayColors.current.cardLine.copy(alpha = 0.8f)))
}

private fun nodeLabel(count: Int): String = "$count ${nodeWord(count)} рядом"

private fun radiusLabel(count: Int): String = "$count ${nodeWord(count)} в радиусе 2 прыжков"

private fun nodeWord(count: Int): String {
    val mod10 = count % 10
    val mod100 = count % 100
    return when {
        mod10 == 1 && mod100 != 11 -> "узел"
        mod10 in 2..4 && mod100 !in 12..14 -> "узла"
        else -> "узлов"
    }
}

private fun linkLabel(count: Int): String = "$count ${linkWord(count)}"

private fun linkWord(count: Int): String {
    val mod10 = count % 10
    val mod100 = count % 100
    return when {
        mod10 == 1 && mod100 != 11 -> "линк"
        mod10 in 2..4 && mod100 !in 12..14 -> "линка"
        else -> "линков"
    }
}

private fun packetLabel(count: Int): String {
    val mod10 = count % 10
    val mod100 = count % 100
    val word = when {
        mod10 == 1 && mod100 != 11 -> "пакет"
        mod10 in 2..4 && mod100 !in 12..14 -> "пакета"
        else -> "пакетов"
    }
    return "$count $word"
}
