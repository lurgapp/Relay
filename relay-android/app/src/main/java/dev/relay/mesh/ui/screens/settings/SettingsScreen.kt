package dev.relay.mesh.ui.screens.settings

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.view.WindowManager
import android.content.ContextWrapper
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.border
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
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Code
import androidx.compose.material.icons.rounded.ContentCopy
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.ErrorOutline
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.KeyboardArrowRight
import androidx.compose.material.icons.rounded.OpenInNew
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Security
import androidx.compose.material.icons.rounded.SystemUpdate
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.ui.components.MeshAvatar
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.ui.theme.RelayThemeMode
import dev.relay.mesh.ui.theme.ThemeController
import dev.relay.mesh.ui.viewmodel.SettingsViewModel
import dev.relay.mesh.update.UpdateNotifications
import dev.relay.mesh.util.Haptics
import dev.relay.mesh.util.formatBytes
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private const val PREFS = "relay_privacy"

@Composable
fun SettingsScreen(onBack: () -> Unit) {
    val vm: SettingsViewModel = viewModel()
    val repository = RelayRuntime.repository
    val context = LocalContext.current
    val view = LocalView.current
    val colors = LocalRelayColors.current
    val uriHandler = LocalUriHandler.current
    val clipboard = LocalClipboardManager.current
    val scope = rememberCoroutineScope()
    val prefs = remember { context.getSharedPreferences(PREFS, Context.MODE_PRIVATE) }

    val identity by repository.identity.collectAsStateWithLifecycle()
    val stats by repository.stats.collectAsStateWithLifecycle()
    val fingerprint by vm.fingerprint.collectAsStateWithLifecycle()
    val revocationBundle by vm.revocationBundle.collectAsStateWithLifecycle()
    val securityBackend by vm.securityBackend.collectAsStateWithLifecycle()
    val checking by vm.checking.collectAsStateWithLifecycle()
    val manifest by vm.manifest.collectAsStateWithLifecycle()
    val downloaded by vm.downloaded.collectAsStateWithLifecycle()
    val progress by vm.progress.collectAsStateWithLifecycle()
    val updateMessage by vm.message.collectAsStateWithLifecycle()
    val notifications by vm.notifications.collectAsStateWithLifecycle()
    val themeMode by ThemeController.mode.collectAsStateWithLifecycle()
    val amoled by ThemeController.amoled.collectAsStateWithLifecycle()

    var relayEnabled by rememberSaveable { mutableStateOf(prefs.getBoolean("relay_enabled", true)) }
    var broadcastVisible by rememberSaveable { mutableStateOf(prefs.getBoolean("broadcast_visible", true)) }
    var ackEnabled by rememberSaveable { mutableStateOf(prefs.getBoolean("ack_enabled", true)) }
    var screenSecurity by rememberSaveable { mutableStateOf(prefs.getBoolean("screen_security", false)) }
    var name by rememberSaveable { mutableStateOf(identity?.nickname.orEmpty()) }
    var showWipe by rememberSaveable { mutableStateOf(false) }
    var showRevocationDialog by rememberSaveable { mutableStateOf(false) }

    val notificationPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        vm.setNotificationsEnabled(granted)
    }

    LaunchedEffect(identity?.nickname) {
        if (name.isBlank()) name = identity?.nickname.orEmpty()
    }
    LaunchedEffect(updateMessage) {
        val msg = updateMessage ?: return@LaunchedEffect
        if (msg.contains("Ключ") || msg.contains("ключ") || msg.contains("Cross-Signing") || msg.contains("Ed25519")) {
            android.widget.Toast.makeText(context, msg, android.widget.Toast.LENGTH_SHORT).show()
        }
    }
    LaunchedEffect(Unit) {
        repository.setRelayEnabled(relayEnabled)
        repository.setBroadcastVisible(broadcastVisible)
        repository.setAckEnabled(ackEnabled)
        applyScreenSecurity(context, screenSecurity)
    }
    LaunchedEffect(screenSecurity) {
        applyScreenSecurity(context, screenSecurity)
        prefs.edit().putBoolean("screen_security", screenSecurity).apply()
    }

    fun saveName() {
        val value = name.trim()
        if (value.isNotEmpty() && value != identity?.nickname) {
            scope.launch { runCatching { repository.updateNickname(value) } }
        }
    }

    fun close() {
        saveName()
        onBack()
    }

    Box(
        Modifier
            .fillMaxSize()
            .background(colors.grouped)
            .windowInsetsPadding(WindowInsets.safeDrawing),
    ) {
        Column(Modifier.fillMaxSize()) {
            Row(
                Modifier
                    .fillMaxWidth()
                    .height(54.dp)
                    .background(colors.surface)
                    .padding(horizontal = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(onClick = { Haptics.tick(view); close() }) {
                    Icon(Icons.Rounded.ArrowBack, contentDescription = "Назад", tint = colors.accent)
                }
                Text("Настройки", style = MaterialTheme.typography.titleLarge, color = colors.text)
            }

            Column(
                Modifier
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 14.dp)
                    .padding(top = 8.dp)
                    .navigationBarsPadding(),
            ) {
                ProfileHero(
                    nickname = identity?.nickname ?: "Relay",
                    userId = identity?.userId ?: "",
                    fingerprint = fingerprint,
                    size = 74.dp,
                )

                SectionTitle("Профиль без аккаунта")
                SettingsGroup {
                    SettingsRow(title = "Имя в эфире") {
                        BasicTextField(
                            value = name,
                            onValueChange = { if (it.length <= 24) name = it },
                            singleLine = true,
                            textStyle = MaterialTheme.typography.bodyMedium.copy(
                                color = colors.accent,
                                fontWeight = FontWeight.SemiBold,
                                textAlign = TextAlign.End,
                            ),
                            cursorBrush = SolidColor(colors.accent),
                            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                            keyboardActions = KeyboardActions(onDone = { saveName() }),
                            modifier = Modifier
                                .width(150.dp)
                                .onFocusChanged { if (!it.isFocused) saveName() },
                        )
                    }
                    SettingsRow(
                        title = "Отпечаток ключа",
                        subtitle = "Нажмите, чтобы скопировать публичный ID",
                        onClick = {
                            Haptics.click(view)
                            clipboard.setText(AnnotatedString(cleanFingerprint(fingerprint)))
                        },
                    ) {
                        Text(
                            shortFingerprint(fingerprint),
                            style = MaterialTheme.typography.labelSmall.copy(fontFamily = FontFamily.Monospace),
                            color = colors.muted,
                        )
                    }
                }

                SectionTitle("Криптография")
                SettingsGroup {
                    SettingsRow(
                        title = "Быстрая смена ключей",
                        subtitle = "Мгновенная ротация Ed25519 / X25519 с Cross-Signing",
                        titleColor = colors.accent,
                        onClick = {
                            Haptics.heavy(view)
                            vm.regenerateKeys(name.ifBlank { identity?.nickname ?: "Relay" })
                        },
                    ) {
                        Icon(Icons.Rounded.Refresh, contentDescription = null, tint = colors.accent, modifier = Modifier.size(18.dp))
                    }
                    Divider()
                    SettingsRow(
                        title = "Ключ экстренного отзыва",
                        subtitle = "Оффлайн-бэкап или отзыв украденного ключа",
                        onClick = {
                            Haptics.click(view)
                            vm.loadRevocationKey()
                            showRevocationDialog = true
                        },
                    ) {
                        Icon(Icons.Rounded.Security, contentDescription = null, tint = colors.accent, modifier = Modifier.size(18.dp))
                    }
                    Divider()
                    SettingsRow(
                        title = "Аппаратная защита",
                        subtitle = securityBackend,
                    ) {
                        Text(
                            "AES-256-GCM",
                            style = MaterialTheme.typography.labelSmall.copy(fontFamily = FontFamily.Monospace),
                            color = colors.online,
                        )
                    }
                }
                Caption("Смена ключей происходит в одно нажатие: новый ключ подписывается старым (Cross-Signing), а собеседники обновляют его автоматически без потери доверия.")

                SectionTitle("Приватность и радиосеть")
                SettingsGroup {
                    SettingsRow(title = "Ретрансляция пакетов", subtitle = "Помогать передавать зашифрованный трафик") {
                        TgSwitch(relayEnabled) {
                            relayEnabled = it
                            prefs.edit().putBoolean("relay_enabled", it).apply()
                            Haptics.tick(view)
                            scope.launch { repository.setRelayEnabled(it) }
                        }
                    }
                    SettingsRow(title = "Видимость в эфире «Рядом»", subtitle = "Показывать имя в открытом канале") {
                        TgSwitch(broadcastVisible) {
                            broadcastVisible = it
                            prefs.edit().putBoolean("broadcast_visible", it).apply()
                            Haptics.tick(view)
                            scope.launch { repository.setBroadcastVisible(it) }
                        }
                    }
                    SettingsRow(title = "Квитанции доставки (ACK)", subtitle = "Отправлять подтверждение ✓✓ собеседнику") {
                        TgSwitch(ackEnabled) {
                            ackEnabled = it
                            prefs.edit().putBoolean("ack_enabled", it).apply()
                            Haptics.tick(view)
                            scope.launch { repository.setAckEnabled(it) }
                        }
                    }
                    SettingsRow(title = "Защита экрана (FLAG_SECURE)", subtitle = "Запретить скриншоты и превью в меню") {
                        TgSwitch(screenSecurity) { screenSecurity = it; Haptics.tick(view) }
                    }
                }

                SectionTitle("Оформление")
                ThemePicker(
                    mode = themeMode,
                    amoled = amoled,
                    onMode = { ThemeController.setMode(context, it); Haptics.tick(view) },
                    onAmoled = { ThemeController.setAmoled(context, it); Haptics.tick(view) },
                )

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
                    SettingsRow(title = "Новые версии", subtitle = "Уведомлять, когда выходит обновление") {
                        TgSwitch(notifications) { enabled ->
                            if (enabled && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                                ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
                            ) notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
                            else { vm.setNotificationsEnabled(enabled); Haptics.tick(view) }
                        }
                    }
                }

                SectionTitle("Хранилище и экстренный сброс")
                SettingsGroup {
                    SettingsRow(
                        title = "Транзитный буфер mesh",
                        subtitle = "Чужие зашифрованные пакеты в очереди",
                        onClick = { Haptics.click(view); scope.launch { vm.clearRelayPool() } },
                    ) {
                        Text(
                            "${formatBytes(stats?.relayPoolBytes?.toLong() ?: 0L)} • Очистить",
                            style = MaterialTheme.typography.labelSmall,
                            color = colors.muted,
                        )
                    }
                    SettingsRow(
                        title = "Удалить ключи и все чаты",
                        titleColor = colors.danger,
                        onClick = { showWipe = true },
                    ) { }
                }

                SectionTitle("О приложении")
                SettingsGroup {
                    SettingsRow(title = "Исходный код", subtitle = "github.com/lurgapp/Relay", onClick = { uriHandler.openUri(vm.githubUrl) }) {
                        Icon(Icons.Rounded.Code, contentDescription = null, tint = colors.accent, modifier = Modifier.size(18.dp))
                    }
                    SettingsRow(title = "relay.lurg.pro", subtitle = "Сайт и загрузка APK", onClick = { uriHandler.openUri(vm.websiteUrl) }) {
                        Icon(Icons.Rounded.OpenInNew, contentDescription = null, tint = colors.accent, modifier = Modifier.size(18.dp))
                    }
                    SettingsRow(title = "Безопасность", subtitle = "Ed25519 · X25519 · Noise XX · Hash Ratchet") {
                        Icon(Icons.Rounded.Security, contentDescription = null, tint = colors.accent, modifier = Modifier.size(18.dp))
                    }
                }

                Text(
                    "Relay не отправляет сообщения через серверы. Интернет используется только для проверки и загрузки обновлений.",
                    style = MaterialTheme.typography.labelSmall,
                    color = colors.muted,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.fillMaxWidth().padding(vertical = 22.dp, horizontal = 16.dp),
                )
            }
        }
    }

    if (showRevocationDialog) {
        var revokeInput by remember { mutableStateOf("") }
        var revokeReason by remember { mutableStateOf("Устройство утеряно или украдено") }
        AlertDialog(
            onDismissRequest = { showRevocationDialog = false },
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
                    androidx.compose.material3.OutlinedTextField(
                        value = revokeInput,
                        onValueChange = { revokeInput = it },
                        placeholder = { Text("relay://revoke-key/v1/…") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    androidx.compose.material3.OutlinedTextField(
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
                        showRevocationDialog = false
                        Haptics.heavy(view)
                        vm.revokeWithOfflineKey(revokeInput.trim(), revokeReason.trim())
                    },
                ) { Text("Отозвать ключ", color = colors.danger) }
            },
            dismissButton = {
                TextButton(onClick = { showRevocationDialog = false }) { Text("Закрыть", color = colors.muted) }
            },
        )
    }

    if (showWipe) {
        AlertDialog(
            onDismissRequest = { showWipe = false },
            containerColor = colors.surface,
            title = { Text("Удалить всё?", color = colors.text) },
            text = { Text("Будут удалены ключи Ed25519/X25519, контакты, чаты, медиа и транзитный буфер. Это действие необратимо.", color = colors.muted) },
            confirmButton = {
                TextButton(onClick = {
                    showWipe = false
                    Haptics.heavy(view)
                    vm.panicWipe { onBack() }
                }) { Text("Удалить", color = colors.danger) }
            },
            dismissButton = { TextButton(onClick = { showWipe = false }) { Text("Отмена", color = colors.muted) } },
        )
    }
}

@Composable
private fun ProfileHero(nickname: String, userId: String, fingerprint: String, size: androidx.compose.ui.unit.Dp) {
    val colors = LocalRelayColors.current
    Column(
        Modifier.fillMaxWidth().padding(top = 10.dp, bottom = 20.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        MeshAvatar(name = nickname, id = userId.ifBlank { nickname }, size = size)
        Spacer(Modifier.height(10.dp))
        Text(nickname, style = MaterialTheme.typography.titleLarge, color = colors.text)
        Text(
            if (cleanFingerprint(fingerprint).length >= 12) {
                "ed25519: ${cleanFingerprint(fingerprint).take(8)}...${cleanFingerprint(fingerprint).takeLast(6)}"
            } else "ed25519: …",
            style = MaterialTheme.typography.labelSmall.copy(fontFamily = FontFamily.Monospace),
            color = colors.muted,
            modifier = Modifier.padding(top = 3.dp),
        )
    }
}

@Composable
private fun SectionTitle(text: String) {
    Text(
        text.uppercase(),
        style = MaterialTheme.typography.labelSmall,
        color = LocalRelayColors.current.muted,
        fontWeight = FontWeight.SemiBold,
        letterSpacing = 0.3.sp,
        modifier = Modifier.padding(start = 12.dp, top = 14.dp, bottom = 6.dp),
    )
}

@Composable
private fun SettingsGroup(content: @Composable () -> Unit) {
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(LocalRelayColors.current.card)
            .border(1.dp, LocalRelayColors.current.cardLine, RoundedCornerShape(14.dp)),
    ) { content() }
}

@Composable
private fun SettingsRow(
    title: String,
    subtitle: String? = null,
    titleColor: Color? = null,
    onClick: (() -> Unit)? = null,
    trailing: @Composable () -> Unit = {},
) {
    val colors = LocalRelayColors.current
    val view = LocalView.current
    Row(
        Modifier
            .fillMaxWidth()
            .then(if (onClick != null) Modifier.clickable { Haptics.tick(view); onClick() } else Modifier)
            .padding(horizontal = 14.dp, vertical = 11.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyLarge, color = titleColor ?: colors.text, fontWeight = FontWeight.Medium)
            if (subtitle != null) {
                Text(subtitle, style = MaterialTheme.typography.labelSmall, color = colors.muted, modifier = Modifier.padding(top = 2.dp))
            }
        }
        trailing()
    }
}

@Composable
private fun Caption(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.labelSmall,
        color = LocalRelayColors.current.muted,
        modifier = Modifier.padding(start = 12.dp, end = 12.dp, top = 6.dp),
    )
}

@Composable
private fun Divider() {
    Box(Modifier.fillMaxWidth().height(0.5.dp).background(LocalRelayColors.current.line))
}

@Composable
private fun TgSwitch(checked: Boolean, onChange: (Boolean) -> Unit) {
    val colors = LocalRelayColors.current
    val thumbOffset by androidx.compose.animation.core.animateDpAsState(
        targetValue = if (checked) 18.dp else 0.dp,
        animationSpec = androidx.compose.animation.core.spring(dampingRatio = 0.72f, stiffness = 500f),
        label = "tg-thumb",
    )
    Box(
        Modifier
            .width(46.dp)
            .height(28.dp)
            .clip(RoundedCornerShape(999.dp))
            .background(if (checked) colors.online else colors.line)
            .clickable { onChange(!checked) }
            .padding(3.dp),
        contentAlignment = Alignment.CenterStart,
    ) {
        Box(
            Modifier
                .padding(start = thumbOffset.coerceAtLeast(0.dp))
                .size(22.dp)
                .clip(RoundedCornerShape(50))
                .background(Color.White),
        )
    }
}

@Composable
private fun ThemePicker(
    mode: RelayThemeMode,
    amoled: Boolean,
    onMode: (RelayThemeMode) -> Unit,
    onAmoled: (Boolean) -> Unit,
) {
    val colors = LocalRelayColors.current
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(colors.card)
            .border(1.dp, colors.cardLine, RoundedCornerShape(14.dp))
            .padding(12.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            RelayThemeMode.entries.forEach { item ->
                val selected = item == mode
                Box(
                    Modifier
                        .weight(1f)
                        .clip(RoundedCornerShape(10.dp))
                        .background(if (selected) colors.accent else colors.surfaceAlt)
                        .clickable { onMode(item) }
                        .padding(vertical = 9.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        when (item) {
                            RelayThemeMode.System -> "Система"
                            RelayThemeMode.Light -> "Светлая"
                            RelayThemeMode.Dark -> "Тёмная"
                        },
                        color = if (selected) Color.White else colors.muted,
                        style = MaterialTheme.typography.labelMedium,
                        fontWeight = FontWeight.SemiBold,
                    )
                }
            }
        }
        Row(Modifier.padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("AMOLED-тёмная", style = MaterialTheme.typography.bodyMedium, color = colors.text)
                Text("Чёрный фон и минимальная подсветка", style = MaterialTheme.typography.labelSmall, color = colors.muted)
            }
            TgSwitch(amoled, onAmoled)
        }
    }
}

private fun shortFingerprint(fingerprint: String): String {
    val clean = fingerprint.filter { it.isLetterOrDigit() }.lowercase()
    return if (clean.length >= 8) "${clean.take(4)}...${clean.takeLast(4)}" else "—"
}

private fun cleanFingerprint(fingerprint: String): String =
    fingerprint.filter { it.isLetterOrDigit() }.lowercase()

private fun applyScreenSecurity(context: Context, enabled: Boolean) {
    var current: Context? = context
    while (current is ContextWrapper) {
        if (current is Activity) break
        current = current.baseContext
    }
    val activity = current as? Activity ?: return
    if (enabled) activity.window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
    else activity.window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
}
