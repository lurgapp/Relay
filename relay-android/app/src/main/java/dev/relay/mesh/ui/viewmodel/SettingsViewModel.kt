package dev.relay.mesh.ui.viewmodel

import android.app.Application
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import dev.relay.mesh.BuildConfig
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.update.UpdateManifest
import dev.relay.mesh.update.UpdateNotifications
import dev.relay.mesh.update.UpdateRepository
import dev.relay.mesh.update.UpdateWorker
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import java.io.File

class SettingsViewModel(application: Application) : AndroidViewModel(application) {
    private val repository = UpdateRepository()

    private val _checking = MutableStateFlow(false)
    val checking: StateFlow<Boolean> = _checking.asStateFlow()
    private val _manifest = MutableStateFlow<UpdateManifest?>(null)
    val manifest: StateFlow<UpdateManifest?> = _manifest.asStateFlow()
    private val _downloaded = MutableStateFlow<File?>(null)
    val downloaded: StateFlow<File?> = _downloaded.asStateFlow()
    private val _progress = repository.progress
    val progress: StateFlow<Float?> = _progress
    private val _message = MutableStateFlow<String?>(null)
    val message: StateFlow<String?> = _message.asStateFlow()
    private val _notifications = MutableStateFlow(UpdateNotifications.enabled(application))
    val notifications: StateFlow<Boolean> = _notifications.asStateFlow()
    private val _fingerprint = MutableStateFlow("")
    val fingerprint: StateFlow<String> = _fingerprint.asStateFlow()
    private val _revocationBundle = MutableStateFlow<String?>(null)
    val revocationBundle: StateFlow<String?> = _revocationBundle.asStateFlow()
    private val _securityBackend = MutableStateFlow(RelayRuntime.repository.hardwareSecurityBackend())
    val securityBackend: StateFlow<String> = _securityBackend.asStateFlow()
    private val _busy = MutableStateFlow(false)
    val busy: StateFlow<Boolean> = _busy.asStateFlow()

    val currentVersion: String = BuildConfig.VERSION_NAME
    val currentVersionCode: Int = BuildConfig.VERSION_CODE
    val githubUrl: String = BuildConfig.GITHUB_URL
    val websiteUrl: String = BuildConfig.WEBSITE_URL

    init {
        viewModelScope.launch {
            runCatching { RelayRuntime.repository.fingerprint() }.onSuccess { _fingerprint.value = it }
        }
    }

    fun checkForUpdates(manual: Boolean = true) {
        if (_checking.value) return
        viewModelScope.launch {
            _checking.value = true
            if (manual) _message.value = null
            runCatching { repository.fetch() }
                .onSuccess { update ->
                    if (update.versionCode > BuildConfig.VERSION_CODE) {
                        _manifest.value = update
                        _message.value = "Доступна версия ${update.versionName}"
                    } else {
                        _manifest.value = null
                        if (manual) _message.value = "У вас последняя версия Relay"
                    }
                }
                .onFailure {
                    if (manual) _message.value = it.message ?: "Не удалось проверить обновления"
                }
            _checking.value = false
        }
    }

    fun downloadAndInstall() {
        val update = _manifest.value ?: return
        if (_progress.value != null) return
        viewModelScope.launch {
            _message.value = "Скачиваем ${update.versionName}…"
            runCatching { repository.download(getApplication(), update) }
                .onSuccess { file ->
                    _downloaded.value = file
                    _message.value = "APK проверен по SHA-256"
                    install(file)
                }
                .onFailure { _message.value = it.message ?: "Загрузка не удалась" }
        }
    }

    fun installDownloaded() {
        _downloaded.value?.let(::install)
    }

    private fun install(file: File) {
        runCatching { repository.install(getApplication(), file) }
            .onSuccess { result ->
                _message.value = if (result == UpdateRepository.InstallResult.NeedsPermission) {
                    "Разрешите установку из этого приложения и нажмите «Установить» снова"
                } else {
                    "Открыт системный установщик"
                }
            }
            .onFailure { _message.value = it.message ?: "Не удалось открыть установщик" }
    }

    fun setNotificationsEnabled(enabled: Boolean) {
        val context = getApplication<Application>()
        UpdateNotifications.setEnabled(context, enabled)
        if (enabled) {
            UpdateWorker.schedule(context)
        } else {
            UpdateWorker.cancel(context)
        }
        _notifications.value = enabled
    }

    fun regenerateKeys(nickname: String) {
        if (_busy.value) return
        viewModelScope.launch {
            _busy.value = true
            runCatching { RelayRuntime.repository.rotateIdentity(nickname) }
                .onSuccess {
                    _fingerprint.value = runCatching { RelayRuntime.repository.fingerprint() }.getOrDefault("")
                    _message.value = "Ключи обновлены · сертификат Cross-Signing отправлен в чаты"
                }
                .onFailure { _message.value = it.message ?: "Не удалось обновить ключи" }
            _busy.value = false
        }
    }

    fun loadRevocationKey() {
        viewModelScope.launch {
            runCatching { RelayRuntime.repository.exportRevocationKey() }
                .onSuccess { _revocationBundle.value = it }
                .onFailure { _message.value = it.message ?: "Ключ отзыва недоступен" }
        }
    }

    fun revokeWithOfflineKey(bundle: String, reason: String, onDone: () -> Unit = {}) {
        if (_busy.value) return
        viewModelScope.launch {
            _busy.value = true
            runCatching { RelayRuntime.repository.revokeIdentityWithKey(bundle, reason) }
                .onSuccess {
                    _fingerprint.value = runCatching { RelayRuntime.repository.fingerprint() }.getOrDefault("")
                    _message.value = "Старый ключ отозван, создана новая пара Ed25519 / X25519"
                    onDone()
                }
                .onFailure { _message.value = it.message ?: "Не удалось выполнить отзыв ключа" }
            _busy.value = false
        }
    }

    fun clearRelayPool() {
        viewModelScope.launch {
            runCatching { RelayRuntime.repository.clearRelayPool() }
                .onSuccess { _message.value = "Транзитный буфер очищен" }
                .onFailure { _message.value = it.message ?: "Не удалось очистить буфер" }
        }
    }

    fun panicWipe(onDone: () -> Unit) {
        viewModelScope.launch {
            runCatching { RelayRuntime.repository.panicWipe() }
                .onSuccess { onDone() }
                .onFailure { _message.value = it.message ?: "Сброс не удался" }
        }
    }

    fun clearMessage() {
        _message.value = null
    }
}
