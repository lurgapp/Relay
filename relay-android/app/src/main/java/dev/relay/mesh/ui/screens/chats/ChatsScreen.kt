package dev.relay.mesh.ui.screens.chats

import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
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
import dev.relay.mesh.ui.components.DeleteChatDialog
import dev.relay.mesh.ui.components.LeaveGroupDialog
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.ui.viewmodel.ChatsViewModel
import dev.relay.mesh.ui.viewmodel.RelayViewModelFactory
import dev.relay.mesh.util.Haptics
import dev.relay.mesh.util.hasBluetoothPermissions
import dev.relay.mesh.util.requiredMeshPermissions

private const val BROADCAST_CHAT_ID = "broadcast"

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
        MyQrSheet(
            nickname = identity?.nickname,
            userId = identity?.userId,
            onDismiss = { showMyQr = false },
        )
    }
}
