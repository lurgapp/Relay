package dev.relay.mesh.util

import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.TimeUnit

private val locale = Locale("ru", "RU")

fun formatClock(timestampMs: Long): String =
    SimpleDateFormat("HH:mm", locale).format(Date(timestampMs))

fun formatDay(timestampMs: Long): String {
    val now = System.currentTimeMillis()
    val day = TimeUnit.MILLISECONDS.toDays(now - timestampMs)
    return when {
        day == 0L -> "Сегодня"
        day == 1L -> "Вчера"
        else -> SimpleDateFormat("d MMMM", locale).format(Date(timestampMs))
    }
}

fun formatChatTime(timestampMs: Long): String {
    if (timestampMs <= 0) return ""
    val now = System.currentTimeMillis()
    val day = TimeUnit.MILLISECONDS.toDays(now - timestampMs)
    return if (day == 0L) formatClock(timestampMs) else SimpleDateFormat("dd.MM", locale).format(Date(timestampMs))
}

fun formatBytes(bytes: Long): String = when {
    bytes < 1024 -> "$bytes Б"
    bytes < 1024 * 1024 -> String.format(locale, "%.1f КБ", bytes / 1024.0)
    else -> String.format(locale, "%.1f МБ", bytes / (1024.0 * 1024.0))
}

fun formatDuration(ms: Long): String {
    val total = (ms / 1000).coerceAtLeast(0)
    return String.format(locale, "%d:%02d", total / 60, total % 60)
}

fun initials(name: String): String {
    val parts = name.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }
    return when {
        parts.isEmpty() -> "?"
        parts.size == 1 -> parts[0].take(1).uppercase(locale)
        else -> (parts[0].take(1) + parts[1].take(1)).uppercase(locale)
    }
}

fun nodeFingerprint(publicKey: ByteArray?): String {
    if (publicKey == null || publicKey.isEmpty()) return "—"
    val digest = java.security.MessageDigest.getInstance("SHA-256").digest(publicKey)
    return digest.take(4).joinToString(" ") { "%02X".format(it) }
}
