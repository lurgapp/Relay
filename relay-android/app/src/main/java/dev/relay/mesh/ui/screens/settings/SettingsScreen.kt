package dev.relay.mesh.ui.screens.settings

import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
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
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Backup
import androidx.compose.material.icons.rounded.Code
import androidx.compose.material.icons.rounded.OpenInNew
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Security
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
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
import androidx.compose.ui.focus.onFocusChanged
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
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.ui.theme.ThemeController
import dev.relay.mesh.ui.viewmodel.SettingsViewModel
import dev.relay.mesh.util.Haptics
import dev.relay.mesh.util.formatBytes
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
    val updateMessage by vm.message.collectAsStateWithLifecycle()
    val themeMode by ThemeController.mode.collectAsStateWithLifecycle()
    val amoled by ThemeController.amoled.collectAsStateWithLifecycle()

    var relayEnabled by rememberSaveable { mutableStateOf(prefs.getBoolean("relay_enabled", true)) }
    var broadcastVisible by rememberSaveable { mutableStateOf(prefs.getBoolean("broadcast_visible", true)) }
    var ackEnabled by rememberSaveable { mutableStateOf(prefs.getBoolean("ack_enabled", true)) }
    var screenSecurity by rememberSaveable { mutableStateOf(prefs.getBoolean("screen_security", false)) }
    var name by rememberSaveable { mutableStateOf(identity?.nickname.orEmpty()) }
    var showWipe by rememberSaveable { mutableStateOf(false) }
    var showRevocationDialog by rememberSaveable { mutableStateOf(false) }
    var showBackupSheet by rememberSaveable { mutableStateOf(false) }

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

                UpdatesSection(vm = vm, updateMessage = updateMessage)

                SectionTitle("Хранилище и экстренный сброс")
                SettingsGroup {
                    SettingsRow(
                        title = "Резервная копия (.relaybackup)",
                        subtitle = "Зашифрованный оффлайн-архив (Argon2id)",
                        onClick = { Haptics.click(view); showBackupSheet = true },
                    ) {
                        Icon(Icons.Rounded.Backup, contentDescription = null, tint = colors.accent, modifier = Modifier.size(18.dp))
                    }
                    Divider()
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
        RevocationDialog(
            revocationBundle = revocationBundle,
            onDismiss = { showRevocationDialog = false },
            onRevoke = { key, reason ->
                showRevocationDialog = false
                vm.revokeWithOfflineKey(key, reason)
            },
        )
    }

    if (showWipe) {
        WipeConfirmDialog(
            onDismiss = { showWipe = false },
            onConfirm = {
                showWipe = false
                vm.panicWipe { onBack() }
            },
        )
    }

    if (showBackupSheet) {
        BackupBottomSheet(
            onDismiss = { showBackupSheet = false },
            onRestored = {
                name = RelayRuntime.repository.identity.value?.nickname.orEmpty()
            },
        )
    }
}
