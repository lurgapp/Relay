package dev.relay.mesh.data

import android.content.Context
import android.net.Uri
import dev.relay.mesh.core.BackupMetadata
import dev.relay.mesh.core.IdentityInfo
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File

suspend fun RelayRepository.exportBackupToUri(
    context: Context,
    destUri: Uri,
    password: String,
    includeHistory: Boolean,
): Long = backupMutex.withLock {
    val current = engine ?: throw IllegalStateException("Relay core is still starting")
    val cacheFile = File(context.cacheDir, "relay-export-${System.nanoTime()}.relaybackup")
    try {
        val writtenBytes = withContext(Dispatchers.Default) {
            current.exportBackup(cacheFile.absolutePath, password, includeHistory).toLong()
        }
        withContext(Dispatchers.IO) {
            val out = context.contentResolver.openOutputStream(destUri)
                ?: throw IllegalStateException("Не удалось открыть файл для записи")
            out.use { stream ->
                cacheFile.inputStream().use { input ->
                    input.copyTo(stream)
                }
                stream.flush()
            }
        }
        writtenBytes
    } finally {
        runCatching { cacheFile.delete() }
    }
}

suspend fun RelayRepository.inspectBackupFromUri(
    context: Context,
    srcUri: Uri,
): BackupMetadata = backupMutex.withLock {
    val current = engine ?: throw IllegalStateException("Relay core is still starting")
    val cacheFile = File(context.cacheDir, "relay-inspect-${System.nanoTime()}.relaybackup")
    try {
        copyUriToTempFile(context, srcUri, cacheFile)
        withContext(Dispatchers.Default) {
            current.inspectBackupHeader(cacheFile.absolutePath)
        }
    } finally {
        runCatching { cacheFile.delete() }
    }
}

suspend fun RelayRepository.importBackupFromUri(
    context: Context,
    srcUri: Uri,
    password: String,
): IdentityInfo = backupMutex.withLock {
    val current = engine ?: throw IllegalStateException("Relay core is still starting")
    val cacheFile = File(context.cacheDir, "relay-import-${System.nanoTime()}.relaybackup")
    try {
        copyUriToTempFile(context, srcUri, cacheFile)
        val info = withContext(Dispatchers.Default) {
            current.inspectBackupHeader(cacheFile.absolutePath)
            current.importBackup(cacheFile.absolutePath, password)
        }
        resetAfterBackupImport(info)
        info
    } finally {
        runCatching { cacheFile.delete() }
    }
}

private suspend fun copyUriToTempFile(context: Context, uri: Uri, dest: File) {
    withContext(Dispatchers.IO) {
        val input = context.contentResolver.openInputStream(uri)
            ?: throw IllegalStateException("Не удалось прочитать выбранный файл")
        input.use { src ->
            dest.outputStream().use { out ->
                src.copyTo(out)
                out.flush()
            }
        }
    }
}

suspend fun RelayRepository.setChatAutoDelete(chatId: String, seconds: UInt?) {
    onEngine { it.setChatAutoDelete(chatId, seconds) }
    collectEventsLocked()
    refreshChats()
    notifyOutbound()
}

suspend fun RelayRepository.markMessagesRead(chatId: String, messageIds: List<String>) {
    onEngine { it.markMessagesRead(chatId, messageIds) }
    collectEventsLocked()
    refreshChats()
    if (messageIds.isNotEmpty()) {
        notifyOutbound()
    }
}

suspend fun RelayRepository.revokeMessageForEveryone(chatId: String, messageId: String) {
    onEngine { it.revokeMessageForEveryone(chatId, messageId) }
    removeMessagesLocally(listOf(messageId))
    collectEventsLocked()
    refreshChats()
    notifyOutbound()
}
