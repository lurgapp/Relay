package dev.relay.mesh.ui.screens.chats

import android.Manifest
import android.content.Context
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Campaign
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Groups
import androidx.compose.material.icons.rounded.GroupAdd
import androidx.compose.material.icons.rounded.Person
import androidx.compose.material.icons.rounded.QrCode2
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.core.ChatKind
import dev.relay.mesh.core.ChatSummary
import dev.relay.mesh.service.MeshForegroundService
import dev.relay.mesh.ui.components.MeshAvatar
import dev.relay.mesh.ui.components.NearbyPulse
import dev.relay.mesh.ui.components.glassSurface
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.ui.viewmodel.ChatsViewModel
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import dev.relay.mesh.ui.viewmodel.RelayViewModelFactory
import dev.relay.mesh.util.Haptics
import dev.relay.mesh.util.formatBytes
import dev.relay.mesh.util.formatChatTime
import dev.relay.mesh.util.hasBluetoothPermissions
import dev.relay.mesh.util.requiredMeshPermissions
import kotlinx.coroutines.launch

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ChatsScreen(
    onOpenChat: (String) -> Unit,
    onOpenQr: () -> Unit,
    onOpenSettings: () -> Unit,
) {
    val repository = RelayRuntime.repository
    val vm: ChatsViewModel = viewModel(factory = RelayViewModelFactory(repository))
    val context = LocalContext.current
    val view = LocalView.current
    val colors = LocalRelayColors.current
    val chats by vm.filtered.collectAsStateWithLifecycle()
    val peers by vm.peers.collectAsStateWithLifecycle()
    val stats by vm.stats.collectAsStateWithLifecycle()
    val contacts by vm.contacts.collectAsStateWithLifecycle()
    val query by vm.query.collectAsStateWithLifecycle()
    var searching by rememberSaveable { mutableStateOf(false) }
    var showGroup by rememberSaveable { mutableStateOf(false) }
    var permissionsOk by remember { mutableStateOf(hasBluetoothPermissions(context)) }
    val permissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) {
        permissionsOk = hasBluetoothPermissions(context)
        Haptics.confirm(view)
    }

    LaunchedEffect(permissionsOk) {
        if (permissionsOk) {
            runCatching { MeshForegroundService.start(context) }
        }
        vm.refresh()
    }

    Scaffold(
        containerColor = Color.Transparent,
        floatingActionButton = {
            FloatingActionButton(
                onClick = {
                    Haptics.click(view)
                    onOpenQr()
                },
                containerColor = colors.accent,
                contentColor = Color(0xFF04221C),
                shape = RoundedCornerShape(20.dp),
                modifier = Modifier.padding(bottom = 8.dp),
            ) {
                Icon(Icons.Rounded.QrCode2, contentDescription = "QR-обмен")
            }
        },
        modifier = Modifier.background(
            Brush.verticalGradient(
                listOf(
                    MaterialTheme.colorScheme.background,
                    MaterialTheme.colorScheme.background,
                    colors.accent.copy(alpha = 0.035f),
                ),
            ),
        ),
    ) { padding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding)
                .windowInsetsPadding(WindowInsets.safeDrawing)
                .padding(horizontal = 16.dp),
        ) {
            Spacer(Modifier.height(10.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    Text(
                        text = "Relay",
                        style = MaterialTheme.typography.headlineLarge,
                        color = MaterialTheme.colorScheme.onBackground,
                        letterSpacing = (-0.8).sp,
                    )
                    Text(
                        text = "офлайн-эфир · store-carry-forward",
                        color = colors.muted,
                        style = MaterialTheme.typography.labelSmall,
                    )
                }
                IconButton(onClick = { searching = !searching }) {
                    Icon(
                        if (searching) Icons.Rounded.Close else Icons.Rounded.Search,
                        contentDescription = "Поиск",
                        tint = MaterialTheme.colorScheme.onBackground,
                    )
                }
                IconButton(onClick = { showGroup = true }) {
                    Icon(
                        Icons.Rounded.GroupAdd,
                        contentDescription = "Новая группа",
                        tint = MaterialTheme.colorScheme.onBackground,
                    )
                }
                IconButton(onClick = { Haptics.click(view); onOpenSettings() }) {
                    Icon(
                        Icons.Rounded.Settings,
                        contentDescription = "Настройки",
                        tint = MaterialTheme.colorScheme.onBackground,
                    )
                }
            }
            AnimatedVisibility(visible = searching, enter = fadeIn() + scaleIn(), exit = fadeOut()) {
                OutlinedTextField(
                    value = query,
                    onValueChange = vm::setQuery,
                    singleLine = true,
                    placeholder = { Text("Поиск по эфиру") },
                    shape = RoundedCornerShape(16.dp),
                    colors = OutlinedTextFieldDefaults.colors(
                        focusedBorderColor = colors.accent,
                        unfocusedBorderColor = Color.White.copy(alpha = 0.12f),
                        focusedContainerColor = Color.White.copy(alpha = 0.03f),
                        unfocusedContainerColor = Color.White.copy(alpha = 0.02f),
                    ),
                    modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                )
            }
            Spacer(Modifier.height(12.dp))
            NearbyStatus(
                nodeCount = peers.size,
                active = permissionsOk,
                totalSessions = stats?.activeSessions?.toInt() ?: 0,
                onClick = {
                    if (!permissionsOk) {
                        permissionLauncher.launch(requiredMeshPermissions())
                    }
                },
            )
            AnimatedVisibility(visible = !permissionsOk) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(top = 8.dp)
                        .glassSurface(RoundedCornerShape(14.dp))
                        .clickable {
                            permissionLauncher.launch(requiredMeshPermissions())
                        }
                        .padding(horizontal = 14.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(Icons.Rounded.Add, contentDescription = null, tint = colors.accent, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(10.dp))
                    Text(
                        text = "Разрешите Bluetooth и Wi-Fi, чтобы выйти в эфир",
                        color = colors.accent,
                        style = MaterialTheme.typography.labelSmall,
                    )
                }
            }
            Spacer(Modifier.height(12.dp))
            if (chats.isEmpty()) {
                EmptyChats(hasPeers = peers.isNotEmpty())
            } else {
                LazyColumn(
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                    contentPadding = androidx.compose.foundation.layout.PaddingValues(bottom = 108.dp),
                    modifier = Modifier.fillMaxSize(),
                ) {
                    items(chats, key = { it.id }) { chat ->
                        ChatRow(chat = chat, onClick = { onOpenChat(chat.id) })
                    }
                }
            }
        }
    }

    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
        vm.refresh()
    }

    if (showGroup) {
        CreateGroupDialog(
            contacts = contacts,
            onDismiss = { showGroup = false },
            onCreate = { title, ids ->
                vm.createGroup(title, ids) { chat ->
                    showGroup = false
                    onOpenChat(chat.id)
                }
            },
        )
    }

}

@Composable
private fun NearbyStatus(
    nodeCount: Int,
    active: Boolean,
    totalSessions: Int,
    onClick: () -> Unit,
) {
    val colors = LocalRelayColors.current
    val animatedNodes by animateFloatAsState(nodeCount.toFloat(), label = "nodes")
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .glassSurface(RoundedCornerShape(22.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        NearbyPulse(active = active && nodeCount > 0, color = if (active) colors.online else colors.muted, size = 26.dp)
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(
                text = when {
                    !active -> "Эфир выключен"
                    nodeCount > 0 -> "Рядом ${animatedNodes.toInt()} ${pluralNodes(animatedNodes.toInt())}"
                    else -> "Сканирую эфир"
                },
                color = if (active && nodeCount > 0) colors.accent else MaterialTheme.colorScheme.onBackground,
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
            )
            Text(
                text = if (active) {
                    "BLE + Wi-Fi Direct · сессий $totalSessions · без интернета"
                } else {
                    "Нажмите, чтобы выдать разрешения"
                },
                color = colors.muted,
                style = MaterialTheme.typography.labelSmall,
            )
        }
        Box(
            Modifier
                .size(8.dp)
                .clip(CircleShape)
                .background(if (active) colors.online else colors.muted.copy(alpha = 0.5f)),
        )
    }
}

@Composable
private fun ChatRow(chat: ChatSummary, onClick: () -> Unit) {
    val colors = LocalRelayColors.current
    val view = LocalView.current
    val unread = chat.unreadCount > 0u
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(18.dp))
            .clickable {
                Haptics.tick(view)
                onClick()
            }
            .padding(horizontal = 8.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (chat.kind == ChatKind.BROADCAST) {
            Box(
                Modifier
                    .size(52.dp)
                    .clip(CircleShape)
                    .background(colors.accent.copy(alpha = 0.12f)),
                contentAlignment = Alignment.Center,
            ) {
                Icon(Icons.Rounded.Campaign, contentDescription = null, tint = colors.accent, modifier = Modifier.size(26.dp))
            }
        } else {
            MeshAvatar(name = chat.title, id = chat.id, size = 52.dp)
        }
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = chat.title,
                    color = MaterialTheme.colorScheme.onBackground,
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = if (unread) FontWeight.Bold else FontWeight.Medium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    text = formatChatTime(chat.lastMessageAtMs),
                    color = if (unread) colors.accent else colors.muted,
                    style = MaterialTheme.typography.labelSmall,
                )
            }
            Spacer(Modifier.height(3.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = chat.lastMessagePreview.ifBlank {
                        when (chat.kind) {
                            ChatKind.BROADCAST -> "Локальный эфир: TTL 2 прыжка"
                            ChatKind.GROUP -> "${chat.memberCount} участников"
                            ChatKind.DIRECT -> "Начните разговор"
                        }
                    },
                    color = if (unread) MaterialTheme.colorScheme.onSurface else colors.muted,
                    style = MaterialTheme.typography.bodyMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                if (chat.kind == ChatKind.GROUP) {
                    Icon(Icons.Rounded.Groups, contentDescription = null, tint = colors.muted, modifier = Modifier.size(13.dp))
                }
                if (unread) {
                    Spacer(Modifier.width(8.dp))
                    Box(
                        Modifier
                            .size(20.dp)
                            .clip(CircleShape)
                            .background(colors.accent),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            text = if (chat.unreadCount > 99u) "99+" else chat.unreadCount.toString(),
                            color = Color(0xFF04221C),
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
private fun EmptyChats(hasPeers: Boolean) {
    val colors = LocalRelayColors.current
    Column(
        modifier = Modifier.fillMaxSize().padding(bottom = 72.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Box(
            Modifier
                .size(86.dp)
                .clip(CircleShape)
                .background(colors.accent.copy(alpha = 0.08f)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(Icons.Rounded.Person, contentDescription = null, tint = colors.accent, modifier = Modifier.size(38.dp))
        }
        Spacer(Modifier.height(16.dp))
        Text(
            text = if (hasPeers) "Эфир рядом" else "Пока тихо",
            style = MaterialTheme.typography.titleLarge,
            color = MaterialTheme.colorScheme.onBackground,
        )
        Text(
            text = if (hasPeers) {
                "Устройства обнаружены. Сообщение в «Локальном эфире» увидят все в радиусе двух прыжков."
            } else {
                "Включите Bluetooth на двух устройствах рядом — и отправьте первое сообщение в «Локальный эфир»."
            },
            color = colors.muted,
            style = MaterialTheme.typography.bodyMedium,
            modifier = Modifier.padding(horizontal = 36.dp, vertical = 8.dp),
            textAlign = androidx.compose.ui.text.style.TextAlign.Center,
        )
    }
}

@Composable
private fun ProfileSheet(
    identity: dev.relay.mesh.core.IdentityInfo?,
    stats: dev.relay.mesh.core.RelayStats?,
    onOpenQr: () -> Unit,
) {
    val colors = LocalRelayColors.current
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .navigationBarsPadding()
            .padding(horizontal = 24.dp)
            .padding(bottom = 20.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            MeshAvatar(name = identity?.nickname ?: "Relay", id = identity?.userId ?: "self", size = 62.dp)
            Spacer(Modifier.width(14.dp))
            Column(Modifier.weight(1f)) {
                Text(
                    text = identity?.nickname ?: "Без имени",
                    style = MaterialTheme.typography.headlineMedium,
                    color = MaterialTheme.colorScheme.onSurface,
                )
                Text(
                    text = identity?.userId?.take(20)?.chunked(4)?.joinToString(" ") ?: "ключи не созданы",
                    style = MaterialTheme.typography.labelSmall,
                    color = colors.muted,
                )
            }
        }
        Spacer(Modifier.height(20.dp))
        Row(
            modifier = Modifier.fillMaxWidth().glassSurface(RoundedCornerShape(18.dp)).padding(16.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            StatCell("Пакетов", stats?.outboxPackets?.toString() ?: "0")
            StatCell("Ретрансляция", stats?.relayPoolPackets?.toString() ?: "0")
            StatCell("Пул", stats?.relayPoolBytes?.let { formatBytes(it.toLong()) } ?: "0 Б")
            StatCell("Сессии", stats?.activeSessions?.toString() ?: "0")
        }
        Spacer(Modifier.height(16.dp))
        TextButton(onClick = onOpenQr, modifier = Modifier.fillMaxWidth()) {
            Icon(Icons.Rounded.QrCode2, contentDescription = null, tint = colors.accent)
            Spacer(Modifier.width(8.dp))
            Text("Показать мой QR", color = colors.accent)
        }
        Text(
            text = "Идентичность хранится только на устройстве. Резервное копирование отключено намеренно.",
            color = colors.muted,
            style = MaterialTheme.typography.labelSmall,
        )
    }
}

@Composable
private fun StatCell(label: String, value: String) {
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Text(label, color = LocalRelayColors.current.muted, style = MaterialTheme.typography.labelSmall)
        Text(value, color = MaterialTheme.colorScheme.onSurface, style = MaterialTheme.typography.titleMedium)
    }
}


@Composable
private fun CreateGroupDialog(
    contacts: List<dev.relay.mesh.core.Contact>,
    onDismiss: () -> Unit,
    onCreate: (String, List<String>) -> Unit,
) {
    val colors = LocalRelayColors.current
    var title by rememberSaveable { mutableStateOf("") }
    val selected = remember { mutableStateListOf<String>() }
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = MaterialTheme.colorScheme.surface,
        title = { Text("Новая группа", style = MaterialTheme.typography.titleLarge) },
        text = {
            Column {
                OutlinedTextField(
                    value = title,
                    onValueChange = { if (it.length <= 48) title = it },
                    placeholder = { Text("Название группы") },
                    singleLine = true,
                    shape = RoundedCornerShape(14.dp),
                    colors = OutlinedTextFieldDefaults.colors(
                        focusedBorderColor = colors.accent,
                        unfocusedBorderColor = Color.White.copy(alpha = 0.12f),
                    ),
                    modifier = Modifier.fillMaxWidth(),
                )
                Spacer(Modifier.height(12.dp))
                if (contacts.isEmpty()) {
                    Text(
                        text = "Сначала добавьте собеседника через QR. Группа собирается из контактов.",
                        color = colors.muted,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                } else {
                    LazyColumn(Modifier.height(260.dp)) {
                        items(contacts, key = { it.id }) { contact ->
                            val checked = contact.id in selected
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(12.dp))
                                    .clickable {
                                        if (checked) selected.remove(contact.id) else selected.add(contact.id)
                                    }
                                    .padding(vertical = 4.dp, horizontal = 2.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                MeshAvatar(contact.nickname, contact.id, size = 38.dp)
                                Spacer(Modifier.width(10.dp))
                                Text(
                                    contact.nickname,
                                    color = MaterialTheme.colorScheme.onSurface,
                                    style = MaterialTheme.typography.bodyMedium,
                                    modifier = Modifier.weight(1f),
                                )
                                Checkbox(checked = checked, onCheckedChange = {
                                    if (it) selected.add(contact.id) else selected.remove(contact.id)
                                })
                            }
                        }
                    }
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = { onCreate(title.trim(), selected.toList()) },
                enabled = title.trim().isNotEmpty() && selected.isNotEmpty(),
            ) {
                Text("Создать")
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Отмена", color = colors.muted) } },
    )
}

private fun pluralNodes(count: Int): String = when {
    count % 10 == 1 && count % 100 != 11 -> "узел"
    count % 10 in 2..4 && count % 100 !in 12..14 -> "узла"
    else -> "узлов"
}
