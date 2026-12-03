package dev.relay.mesh.ui.screens.settings

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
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
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowBack
import androidx.compose.material.icons.rounded.CheckCircle
import androidx.compose.material.icons.rounded.Code
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.ErrorOutline
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.OpenInNew
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Security
import androidx.compose.material.icons.rounded.SystemUpdate
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.ui.components.MeshAvatar
import dev.relay.mesh.ui.components.glassSurface
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.ui.viewmodel.SettingsViewModel
import dev.relay.mesh.update.UpdateNotifications
import dev.relay.mesh.util.Haptics
import dev.relay.mesh.util.formatBytes

@Composable
fun SettingsScreen(onBack: () -> Unit) {
    val vm: SettingsViewModel = viewModel()
    val context = LocalContext.current
    val view = LocalView.current
    val colors = LocalRelayColors.current
    val uriHandler = LocalUriHandler.current
    val identity by RelayRuntime.repository.identity.collectAsStateWithLifecycle()
    val stats by RelayRuntime.repository.stats.collectAsStateWithLifecycle()
    val checking by vm.checking.collectAsStateWithLifecycle()
    val manifest by vm.manifest.collectAsStateWithLifecycle()
    val downloaded by vm.downloaded.collectAsStateWithLifecycle()
    val progress by vm.progress.collectAsStateWithLifecycle()
    val message by vm.message.collectAsStateWithLifecycle()
    val notifications by vm.notifications.collectAsStateWithLifecycle()

    val notificationPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        vm.setNotificationsEnabled(granted)
    }

    Box(
        Modifier
            .fillMaxSize()
            .background(MaterialTheme.colorScheme.background)
            .windowInsetsPadding(WindowInsets.safeDrawing),
    ) {
        Column(
            Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp)
                .navigationBarsPadding(),
        ) {
            Spacer(Modifier.height(8.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                IconButton(onClick = { Haptics.tick(view); onBack() }) {
                    Icon(Icons.Rounded.ArrowBack, contentDescription = "Назад", tint = MaterialTheme.colorScheme.onBackground)
                }
                Text(
                    "Настройки",
                    style = MaterialTheme.typography.headlineMedium,
                    color = MaterialTheme.colorScheme.onBackground,
                    modifier = Modifier.weight(1f),
                )
            }

            Spacer(Modifier.height(12.dp))
            Row(
                Modifier
                    .fillMaxWidth()
                    .glassSurface(RoundedCornerShape(24.dp))
                    .padding(18.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                MeshAvatar(identity?.nickname ?: "Relay", identity?.userId ?: "self", size = 58.dp)
                Spacer(Modifier.width(14.dp))
                Column(Modifier.weight(1f)) {
                    Text(
                        identity?.nickname ?: "Локальный профиль",
                        style = MaterialTheme.typography.titleLarge,
                        color = MaterialTheme.colorScheme.onBackground,
                    )
                    Text(
                        identity?.userId?.chunked(4)?.take(6)?.joinToString(" ") ?: "ключи создаются локально",
                        style = MaterialTheme.typography.labelSmall,
                        color = colors.muted,
                    )
                }
                Icon(Icons.Rounded.Security, contentDescription = null, tint = colors.accent, modifier = Modifier.size(22.dp))
            }

            Spacer(Modifier.height(24.dp))
            SectionTitle("Обновления")
            Column(
                Modifier
                    .fillMaxWidth()
                    .glassSurface(RoundedCornerShape(24.dp))
                    .padding(18.dp),
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Box(
                        Modifier.size(46.dp).clip(RoundedCornerShape(14.dp)).background(colors.accent.copy(alpha = 0.13f)),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(Icons.Rounded.SystemUpdate, contentDescription = null, tint = colors.accent, modifier = Modifier.size(24.dp))
                    }
                    Spacer(Modifier.width(12.dp))
                    Column(Modifier.weight(1f)) {
                        Text("Relay ${vm.currentVersion}", style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.onSurface)
                        Text(
                            if (manifest != null) "Доступна ${manifest!!.versionName}" else "Установленная версия",
                            style = MaterialTheme.typography.labelSmall,
                            color = if (manifest != null) colors.accent else colors.muted,
                        )
                    }
                    if (checking) {
                        CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp, color = colors.accent)
                    } else {
                        TextButton(onClick = { Haptics.click(view); vm.checkForUpdates() }) {
                            Icon(Icons.Rounded.Refresh, contentDescription = null, modifier = Modifier.size(16.dp))
                            Spacer(Modifier.width(6.dp))
                            Text("Проверить")
                        }
                    }
                }

                manifest?.let { update ->
                    Spacer(Modifier.height(14.dp))
                    Box(Modifier.fillMaxWidth().height(1.dp).background(Color.White.copy(alpha = 0.07f)))
                    Spacer(Modifier.height(14.dp))
                    Text(update.title, style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.onSurface)
                    Text(
                        "${formatBytes(update.sizeBytes)} · SHA-256 ${update.sha256.take(16)}…",
                        style = MaterialTheme.typography.labelSmall,
                        color = colors.muted,
                        modifier = Modifier.padding(top = 4.dp),
                    )
                    update.changelog.forEach { line ->
                        Row(Modifier.padding(top = 8.dp), verticalAlignment = Alignment.Top) {
                            Box(
                                Modifier.padding(top = 7.dp).size(4.dp).clip(RoundedCornerShape(50)).background(colors.accent),
                            )
                            Spacer(Modifier.width(8.dp))
                            Text(line, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    progress?.let { value ->
                        Spacer(Modifier.height(14.dp))
                        LinearProgressIndicator(
                            progress = { value },
                            color = colors.accent,
                            trackColor = colors.accent.copy(alpha = 0.14f),
                            modifier = Modifier.fillMaxWidth().height(4.dp).clip(RoundedCornerShape(50)),
                        )
                        Text(
                            "Загрузка ${(value * 100).toInt()}%",
                            style = MaterialTheme.typography.labelSmall,
                            color = colors.muted,
                            modifier = Modifier.padding(top = 6.dp),
                        )
                    }
                    Spacer(Modifier.height(14.dp))
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        if (downloaded != null) {
                            Button(
                                onClick = { Haptics.click(view); vm.installDownloaded() },
                                colors = ButtonDefaults.buttonColors(containerColor = colors.accent, contentColor = Color(0xFF04221C)),
                                shape = RoundedCornerShape(14.dp),
                            ) {
                                Icon(Icons.Rounded.Download, contentDescription = null, modifier = Modifier.size(17.dp))
                                Spacer(Modifier.width(6.dp))
                                Text("Установить")
                            }
                        } else {
                            Button(
                                onClick = { Haptics.heavy(view); vm.downloadAndInstall() },
                                enabled = progress == null,
                                colors = ButtonDefaults.buttonColors(containerColor = colors.accent, contentColor = Color(0xFF04221C)),
                                shape = RoundedCornerShape(14.dp),
                            ) {
                                Icon(Icons.Rounded.Download, contentDescription = null, modifier = Modifier.size(17.dp))
                                Spacer(Modifier.width(6.dp))
                                Text("Скачать APK")
                            }
                        }
                        if (update.githubUrl != null) {
                            TextButton(onClick = { uriHandler.openUri(update.githubUrl) }) {
                                Text("Релиз на GitHub")
                            }
                        }
                    }
                }

                message?.let {
                    Spacer(Modifier.height(10.dp))
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Icon(
                            if (manifest == null && !checking) Icons.Rounded.CheckCircle else Icons.Rounded.Info,
                            contentDescription = null,
                            tint = colors.accent,
                            modifier = Modifier.size(16.dp),
                        )
                        Spacer(Modifier.width(8.dp))
                        Text(it, style = MaterialTheme.typography.labelSmall, color = colors.muted, modifier = Modifier.weight(1f))
                    }
                }
            }

            Spacer(Modifier.height(24.dp))
            SectionTitle("Уведомления")
            Row(
                Modifier
                    .fillMaxWidth()
                    .glassSurface(RoundedCornerShape(20.dp))
                    .clickable(enabled = false) {}
                    .padding(horizontal = 16.dp, vertical = 14.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    Text("Новые версии", style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.onSurface)
                    Text("Уведомлять, когда выходит обновление", style = MaterialTheme.typography.labelSmall, color = colors.muted)
                }
                Switch(
                    checked = notifications,
                    onCheckedChange = { enabled ->
                        if (enabled && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
                        ) {
                            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
                        } else {
                            Haptics.click(view)
                            vm.setNotificationsEnabled(enabled)
                        }
                    },
                )
            }

            Spacer(Modifier.height(24.dp))
            SectionTitle("О приложении")
            Column(
                Modifier
                    .fillMaxWidth()
                    .glassSurface(RoundedCornerShape(20.dp))
                    .padding(8.dp),
            ) {
                LinkRow(Icons.Rounded.Code, "Исходный код", "github.com/lurgapp/Relay") { uriHandler.openUri(vm.githubUrl) }
                LinkRow(Icons.Rounded.OpenInNew, "relay.lurg.pro", "Сайт и загрузка APK") { uriHandler.openUri(vm.websiteUrl) }
                LinkRow(Icons.Rounded.Code, "Технологии", "Rust · UniFFI · Compose · BLE · Wi-Fi Direct") {}
                LinkRow(Icons.Rounded.Security, "Безопасность", "Ed25519 · X25519 · Noise XX · ChaCha20") {}
                if (!stats?.userId.isNullOrBlank()) {
                    LinkRow(Icons.Rounded.Info, "Ретрансляция", "${stats?.relayPoolPackets} пакетов · ${stats?.activeSessions} сессий") {}
                }
            }

            Text(
                text = "Relay не отправляет сообщения через серверы. Интернет используется только для проверки и загрузки обновлений.",
                style = MaterialTheme.typography.labelSmall,
                color = colors.muted,
                textAlign = TextAlign.Center,
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(vertical = 22.dp)
                    .padding(horizontal = 18.dp),
            )
        }
    }

    LaunchedEffect(notifications) {
        if (notifications && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            // The switch stays truthful: system permission can be revoked outside the app.
            vm.setNotificationsEnabled(false)
        }
    }
}

@Composable
private fun SectionTitle(text: String) {
    Text(
        text.uppercase(),
        style = MaterialTheme.typography.labelSmall,
        color = LocalRelayColors.current.muted,
        modifier = Modifier.padding(start = 6.dp, bottom = 8.dp),
        fontWeight = FontWeight.SemiBold,
    )
}

@Composable
private fun LinkRow(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    title: String,
    subtitle: String,
    onClick: () -> Unit,
) {
    val colors = LocalRelayColors.current
    val view = LocalView.current
    Row(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .clickable {
                Haptics.tick(view)
                onClick()
            }
            .padding(horizontal = 12.dp, vertical = 11.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(icon, contentDescription = null, tint = colors.accent, modifier = Modifier.size(19.dp))
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurface)
            Text(subtitle, style = MaterialTheme.typography.labelSmall, color = colors.muted)
        }
    }
}
