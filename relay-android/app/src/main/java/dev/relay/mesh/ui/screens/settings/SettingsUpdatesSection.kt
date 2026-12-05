package dev.relay.mesh.ui.screens.settings

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.Security
import androidx.compose.material.icons.rounded.SystemUpdate
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.ui.viewmodel.SettingsViewModel
import dev.relay.mesh.util.Haptics
import dev.relay.mesh.util.formatBytes

@Composable
internal fun UpdatesSection(
    vm: SettingsViewModel,
    updateMessage: String?,
) {
    val context = LocalContext.current
    val view = LocalView.current
    val colors = LocalRelayColors.current
    val uriHandler = LocalUriHandler.current
    val checking by vm.checking.collectAsStateWithLifecycle()
    val manifest by vm.manifest.collectAsStateWithLifecycle()
    val downloaded by vm.downloaded.collectAsStateWithLifecycle()
    val progress by vm.progress.collectAsStateWithLifecycle()
    val notifications by vm.notifications.collectAsStateWithLifecycle()
    val notificationPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        vm.setNotificationsEnabled(granted)
    }

    SectionTitle("Обновления")
    SettingsGroup {
        Row(
            Modifier.fillMaxWidth().padding(14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                Modifier.size(44.dp).clip(RoundedCornerShape(13.dp)).background(colors.accentSoft),
                contentAlignment = Alignment.Center,
            ) {
                Icon(Icons.Rounded.SystemUpdate, contentDescription = null, tint = colors.accent, modifier = Modifier.size(22.dp))
            }
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Text("Relay ${vm.currentVersion}", style = MaterialTheme.typography.titleMedium, color = colors.text)
                Text(
                    if (manifest != null) "Доступна ${manifest!!.versionName}" else "Установленная версия",
                    style = MaterialTheme.typography.labelSmall,
                    color = if (manifest != null) colors.accent else colors.muted,
                )
            }
            if (checking) {
                CircularProgressIndicator(Modifier.size(22.dp), strokeWidth = 2.dp, color = colors.accent)
            } else {
                TextButton(onClick = { Haptics.click(view); vm.checkForUpdates() }) {
                    Text("Проверить", color = colors.accent)
                }
            }
        }
        manifest?.let { update ->
            Divider()
            Column(Modifier.padding(14.dp)) {
                Text(update.title, style = MaterialTheme.typography.titleMedium, color = colors.text)
                Text(
                    "${formatBytes(update.sizeBytes)} · SHA-256 ${update.sha256.take(16)}…",
                    style = MaterialTheme.typography.labelSmall,
                    color = colors.muted,
                    modifier = Modifier.padding(top = 3.dp, bottom = 9.dp),
                )
                update.changelog.forEach { line ->
                    Row(Modifier.padding(top = 5.dp), verticalAlignment = Alignment.Top) {
                        Box(Modifier.padding(top = 7.dp).size(4.dp).clip(RoundedCornerShape(50)).background(colors.accent))
                        Spacer(Modifier.width(8.dp))
                        Text(line, style = MaterialTheme.typography.bodyMedium, color = colors.text)
                    }
                }
                progress?.let { value ->
                    Spacer(Modifier.height(10.dp))
                    LinearProgressIndicator(
                        progress = { value },
                        color = colors.accent,
                        trackColor = colors.accentSoft,
                        modifier = Modifier.fillMaxWidth().height(4.dp).clip(RoundedCornerShape(50)),
                    )
                }
                Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (downloaded != null) {
                        Button(
                            onClick = { vm.installDownloaded() },
                            shape = RoundedCornerShape(12.dp),
                            colors = ButtonDefaults.buttonColors(containerColor = colors.accent, contentColor = Color.White),
                        ) {
                            Icon(Icons.Rounded.Download, contentDescription = null, modifier = Modifier.size(16.dp))
                            Spacer(Modifier.width(6.dp))
                            Text("Установить")
                        }
                    } else {
                        Button(
                            onClick = { Haptics.heavy(view); vm.downloadAndInstall() },
                            enabled = progress == null,
                            shape = RoundedCornerShape(12.dp),
                            colors = ButtonDefaults.buttonColors(containerColor = colors.accent, contentColor = Color.White),
                        ) {
                            Icon(Icons.Rounded.Download, contentDescription = null, modifier = Modifier.size(16.dp))
                            Spacer(Modifier.width(6.dp))
                            Text("Скачать APK")
                        }
                    }
                    if (update.githubUrl != null) {
                        TextButton(onClick = { uriHandler.openUri(update.githubUrl) }) { Text("GitHub") }
                    }
                }
            }
        }
        updateMessage?.let {
            Divider()
            Row(Modifier.fillMaxWidth().padding(14.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(
                    if (manifest == null && !checking) Icons.Rounded.Security else Icons.Rounded.Info,
                    contentDescription = null,
                    tint = colors.muted,
                    modifier = Modifier.size(15.dp),
                )
                Spacer(Modifier.width(8.dp))
                Text(it, style = MaterialTheme.typography.labelSmall, color = colors.muted)
            }
        }
        Divider()
        SettingsRow(
            title = "Фоновая проверка обновлений",
            subtitle = "По умолчанию отключена, чтобы не раскрывать IP при подключении к relay.lurg.pro",
        ) {
            TgSwitch(notifications) { enabled ->
                if (enabled && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                    ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
                ) notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
                else { vm.setNotificationsEnabled(enabled); Haptics.tick(view) }
            }
        }
    }
}
