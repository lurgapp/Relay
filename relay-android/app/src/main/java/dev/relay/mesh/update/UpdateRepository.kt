package dev.relay.mesh.update

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.FileProvider
import dev.relay.mesh.BuildConfig
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.withContext
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.util.UUID

class UpdateRepository {
    private val _progress = MutableStateFlow<Float?>(null)
    val progress: StateFlow<Float?> = _progress.asStateFlow()

    suspend fun fetch(): UpdateManifest = withContext(Dispatchers.IO) {
        val connection = (URL(BuildConfig.UPDATE_MANIFEST_URL).openConnection() as HttpURLConnection).apply {
            connectTimeout = 15_000
            readTimeout = 20_000
            requestMethod = "GET"
            setRequestProperty("Accept", "application/json")
            setRequestProperty("Cache-Control", "no-cache")
            setRequestProperty("User-Agent", "Relay/${BuildConfig.VERSION_NAME} (Android)")
        }
        try {
            if (connection.responseCode != HttpURLConnection.HTTP_OK) {
                throw IllegalStateException("Сервер обновлений ответил ${connection.responseCode}")
            }
            val body = connection.inputStream.bufferedReader().use { it.readText() }
            val manifest = UpdateManifest.parse(body)
            require(manifest.platform == "android") { "Неверная платформа обновления" }
            require(manifest.packageName == BuildConfig.APPLICATION_ID) { "Обновление для другого приложения" }
            require(manifest.apkUrl.startsWith("https://")) { "Небезопасный URL обновления" }
            require(manifest.sha256.length == 64 && manifest.sha256.all { it in '0'..'9' || it in 'a'..'f' }) {
                "Некорректный SHA-256 в манифесте"
            }
            UpdateVerifier.verifyManifest(manifest)
            manifest
        } finally {
            connection.disconnect()
        }
    }

    suspend fun download(context: Context, manifest: UpdateManifest): File = withContext(Dispatchers.IO) {
        UpdateVerifier.verifyManifest(manifest)
        require(manifest.apkUrl.startsWith("https://")) { "Небезопасный URL загрузки APK" }
        val directory = File(context.getExternalFilesDir(null) ?: context.filesDir, "updates").apply { mkdirs() }
        directory.listFiles()?.forEach { it.delete() }
        val target = File(directory, "relay-${manifest.versionCode}-${UUID.randomUUID()}.apk")
        val temporary = File(target.absolutePath + ".part")
        _progress.value = 0f
        val connection = (URL(manifest.apkUrl).openConnection() as HttpURLConnection).apply {
            connectTimeout = 20_000
            readTimeout = 60_000
            requestMethod = "GET"
            setRequestProperty("Accept", "application/vnd.android.package-archive")
            setRequestProperty("User-Agent", "Relay/${BuildConfig.VERSION_NAME} (Android)")
        }
        try {
            if (connection.responseCode != HttpURLConnection.HTTP_OK) {
                throw IllegalStateException("Не удалось скачать APK: HTTP ${connection.responseCode}")
            }
            val expected = connection.contentLengthLong.takeIf { it > 0 } ?: manifest.sizeBytes
            val digest = MessageDigest.getInstance("SHA-256")
            var written = 0L
            connection.inputStream.use { input ->
                temporary.outputStream().buffered().use { output ->
                    val buffer = ByteArray(64 * 1024)
                    while (true) {
                        val read = input.read(buffer)
                        if (read < 0) break
                        output.write(buffer, 0, read)
                        digest.update(buffer, 0, read)
                        written += read
                        if (expected > 0) _progress.value = (written.toFloat() / expected).coerceIn(0f, 1f)
                    }
                }
            }
            val actual = digest.digest().joinToString("") { "%02x".format(it) }
            if (actual != manifest.sha256) {
                temporary.delete()
                throw SecurityException("SHA-256 APK не совпадает. Загрузка отклонена.")
            }
            if (manifest.sizeBytes > 0 && written != manifest.sizeBytes) {
                temporary.delete()
                throw IllegalStateException("Размер APK не совпадает с манифестом")
            }
            if (!temporary.renameTo(target)) {
                temporary.copyTo(target, overwrite = true)
                temporary.delete()
            }
            _progress.value = 1f
            target
        } catch (error: Throwable) {
            temporary.delete()
            _progress.value = null
            throw error
        } finally {
            connection.disconnect()
        }
    }

    fun install(context: Context, apk: File): InstallResult {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O &&
            !context.packageManager.canRequestPackageInstalls()
        ) {
            val settingsIntent = Intent(
                Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                Uri.parse("package:${context.packageName}"),
            ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            context.startActivity(settingsIntent)
            return InstallResult.NeedsPermission
        }
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.updates", apk)
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, "application/vnd.android.package-archive")
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        context.startActivity(intent)
        return InstallResult.Launched
    }

    fun currentVersion(): String = BuildConfig.VERSION_NAME
    fun currentVersionCode(): Int = BuildConfig.VERSION_CODE

    enum class InstallResult { Launched, NeedsPermission }
}
