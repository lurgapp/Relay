package dev.relay.mesh.ui.screens.chat

import android.content.ContentValues
import android.content.Context
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.webkit.MimeTypeMap
import dev.relay.mesh.core.MediaType
import dev.relay.mesh.core.Message
import java.io.File
import java.util.Locale

private val videoExtensions = setOf("mp4", "mkv", "mov", "webm", "avi", "3gp", "m4v")
private val imageExtensions = setOf("png", "jpg", "jpeg", "webp", "gif", "bmp", "heic", "heif")

internal fun fileExtension(nameOrPath: String?): String =
    nameOrPath?.substringAfterLast('.', "")?.lowercase(Locale.ROOT).orEmpty()

internal fun isVideoFile(nameOrPath: String?, mimeType: String? = null): Boolean {
    if (mimeType?.startsWith("video/", ignoreCase = true) == true) return true
    return fileExtension(nameOrPath) in videoExtensions
}

internal fun isImageFile(nameOrPath: String?, mimeType: String? = null): Boolean {
    if (mimeType?.startsWith("image/", ignoreCase = true) == true) return true
    return fileExtension(nameOrPath) in imageExtensions
}

internal fun isVideoMessage(message: Message): Boolean {
    val media = message.media ?: return false
    return isVideoFile(media.fileName, media.mimeType) || isVideoFile(media.filePath, media.mimeType)
}

internal fun isImageMessage(message: Message): Boolean {
    val media = message.media ?: return false
    return media.mediaType == MediaType.IMAGE ||
        isImageFile(media.fileName, media.mimeType) ||
        isImageFile(media.filePath, media.mimeType)
}

internal fun isViewableMedia(message: Message): Boolean {
    val media = message.media ?: return false
    val path = media.filePath ?: return false
    if (!media.complete || !File(path).exists()) return false
    return isImageMessage(message) || isVideoMessage(message)
}

internal fun formatMediaDuration(ms: Int): String {
    val totalSec = (ms / 1000).coerceAtLeast(0)
    val h = totalSec / 3600
    val m = (totalSec % 3600) / 60
    val s = totalSec % 60
    return if (h > 0) {
        String.format(Locale.US, "%d:%02d:%02d", h, m, s)
    } else {
        String.format(Locale.US, "%d:%02d", m, s)
    }
}

internal fun resolveMimeType(file: File, declaredMime: String?): String {
    if (!declaredMime.isNullOrBlank() && declaredMime != "application/octet-stream") {
        return declaredMime
    }
    val ext = fileExtension(file.name)
    return MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)
        ?: when {
            ext in videoExtensions -> "video/$ext"
            ext in imageExtensions -> "image/${if (ext == "jpg") "jpeg" else ext}"
            else -> "application/octet-stream"
        }
}

internal fun saveMediaToDevice(
    context: Context,
    sourcePath: String,
    preferredName: String?,
    declaredMime: String?,
    isVideo: Boolean,
    isImage: Boolean,
): Result<String> = runCatching {
    val src = File(sourcePath)
    require(src.exists() && src.isFile) { "Файл не найден" }
    val rawName = preferredName?.takeIf { it.isNotBlank() } ?: src.name
    val cleanName = rawName.replace(Regex("[/\\\\:*?\"<>|]"), "_")
    val mime = resolveMimeType(src, declaredMime)

    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
        val (collection, relativePath) = when {
            isVideo -> MediaStore.Video.Media.EXTERNAL_CONTENT_URI to "${Environment.DIRECTORY_MOVIES}/Relay"
            isImage -> MediaStore.Images.Media.EXTERNAL_CONTENT_URI to "${Environment.DIRECTORY_PICTURES}/Relay"
            else -> MediaStore.Downloads.EXTERNAL_CONTENT_URI to "${Environment.DIRECTORY_DOWNLOADS}/Relay"
        }
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, cleanName)
            put(MediaStore.MediaColumns.MIME_TYPE, mime)
            put(MediaStore.MediaColumns.RELATIVE_PATH, relativePath)
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val resolver = context.contentResolver
        val uri = resolver.insert(collection, values)
            ?: error("Не удалось создать файл в хранилище")
        try {
            resolver.openOutputStream(uri)?.use { out ->
                src.inputStream().use { inp -> inp.copyTo(out) }
            } ?: error("Не удалось записать файл")
            values.clear()
            values.put(MediaStore.MediaColumns.IS_PENDING, 0)
            resolver.update(uri, values, null, null)
        } catch (e: Throwable) {
            resolver.delete(uri, null, null)
            throw e
        }
        if (isVideo) "Сохранено в Фильмы/Relay" else if (isImage) "Сохранено в Галерею/Relay" else "Сохранено в Загрузки/Relay"
    } else {
        val dirType = when {
            isVideo -> Environment.DIRECTORY_MOVIES
            isImage -> Environment.DIRECTORY_PICTURES
            else -> Environment.DIRECTORY_DOWNLOADS
        }
        val dir = File(context.getExternalFilesDir(dirType) ?: context.filesDir, "Relay").apply { mkdirs() }
        var dest = File(dir, cleanName)
        if (dest.exists()) {
            val base = dest.nameWithoutExtension
            val ext = dest.extension.let { if (it.isNotEmpty()) ".$it" else "" }
            dest = File(dir, "${base}_${System.currentTimeMillis()}$ext")
        }
        src.inputStream().use { inp -> dest.outputStream().use { out -> inp.copyTo(out) } }
        "Сохранено: ${dest.name}"
    }
}
