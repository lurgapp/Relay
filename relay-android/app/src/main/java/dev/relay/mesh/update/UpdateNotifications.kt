package dev.relay.mesh.update

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import dev.relay.mesh.MainActivity
import dev.relay.mesh.R

object UpdateNotifications {
    const val CHANNEL_ID = "relay_updates"
    private const val NOTIFICATION_ID = 0x524550
    const val PREFS = "relay_updates"
    const val KEY_BACKGROUND_CHECKS = "background_checks_enabled"
    const val KEY_LAST_NOTIFIED = "last_notified_version"

    fun ensureChannel(context: Context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val manager = context.getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(
                CHANNEL_ID,
                "Обновления Relay",
                NotificationManager.IMPORTANCE_DEFAULT,
            ).apply {
                description = "Новые версии приложения и важные исправления"
                setShowBadge(true)
            },
        )
    }

    fun enabled(context: Context): Boolean =
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .getBoolean(KEY_BACKGROUND_CHECKS, false)

    fun setEnabled(context: Context, enabled: Boolean) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit().putBoolean(KEY_BACKGROUND_CHECKS, enabled).apply()
    }

    fun notifyAvailable(context: Context, manifest: UpdateManifest) {
        if (!enabled(context)) return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) return
        ensureChannel(context)
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        if (prefs.getInt(KEY_LAST_NOTIFIED, 0) >= manifest.versionCode) return
        prefs.edit().putInt(KEY_LAST_NOTIFIED, manifest.versionCode).apply()

        val open = PendingIntent.getActivity(
            context,
            10,
            Intent(context, MainActivity::class.java).apply {
                putExtra("route", "settings")
                addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
            },
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val builder = NotificationCompat.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("Relay ${manifest.versionName}")
            .setContentText(manifest.changelog.firstOrNull() ?: "Доступно новое обновление")
            .setStyle(
                NotificationCompat.BigTextStyle().bigText(
                    manifest.changelog.joinToString("\n").ifBlank { "Доступно обновление Relay" },
                ),
            )
            .setContentIntent(open)
            .setAutoCancel(true)
            .setCategory(NotificationCompat.CATEGORY_STATUS)
            .setPriority(NotificationCompat.PRIORITY_DEFAULT)
            .setWhen(System.currentTimeMillis())
        if (manifest.mandatory) {
            builder.setOngoing(true)
        }
        NotificationManagerCompat.from(context).notify(NOTIFICATION_ID + manifest.versionCode, builder.build())
    }
}
