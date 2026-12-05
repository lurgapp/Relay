package dev.relay.mesh.service

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import dev.relay.mesh.MainActivity
import dev.relay.mesh.R
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.ui.viewmodel.awaitReady
import dev.relay.mesh.update.UpdateEventStream
import dev.relay.mesh.update.UpdateNotifications
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking

class MeshForegroundService : Service() {
    companion object {
        private const val CHANNEL_ID = "relay_mesh"
        private const val NOTIFICATION_ID = 0x52454C
        private const val ACTION_STOP = "dev.relay.mesh.STOP"

        fun start(context: Context) {
            val intent = Intent(context, MeshForegroundService::class.java)
            ContextCompat.startForegroundService(context, intent)
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, MeshForegroundService::class.java))
        }
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private var observeJob: Job? = null
    private var notificationsJob: Job? = null
    private var updatePushJob: Job? = null

    override fun onCreate() {
        super.onCreate()
        createChannel()
        MessageNotifications.ensureChannel(this)
        startForeground(NOTIFICATION_ID, buildNotification(0))
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            stopSelf()
            return START_NOT_STICKY
        }
        startForeground(NOTIFICATION_ID, buildNotification(0))
        UpdateNotifications.ensureChannel(this)
        if (UpdateNotifications.enabled(this) && updatePushJob == null) {
            updatePushJob = scope.launch {
                delay(3_000)
                UpdateEventStream.run(applicationContext)
            }
        } else if (!UpdateNotifications.enabled(this)) {
            updatePushJob?.cancel()
            updatePushJob = null
        }
        if (notificationsJob == null) {
            notificationsJob = scope.launch {
                runCatching { RelayRuntime.repository.awaitReady() }
                RelayRuntime.repository.events.collect { events ->
                    if (events.messages.isNotEmpty()) {
                        val identity = RelayRuntime.repository.identity.value
                        MessageNotifications.onIncomingMessages(
                            context = applicationContext,
                            messages = events.messages,
                            chats = RelayRuntime.repository.chats.value,
                            myUserId = identity?.userId,
                            myNickname = identity?.nickname,
                        )
                    }
                }
            }
        }
        if (observeJob == null) {
            observeJob = scope.launch {
                runCatching { RelayRuntime.repository.awaitReady() }
                RelayRuntime.coordinator.start()
                observeJob = scope.launch {
                    RelayRuntime.coordinator.nodeCount.collectLatest { nodes ->
                        updateNotification(nodes)
                    }
                }
            }
        }
        return START_STICKY
    }

    override fun onDestroy() {
        observeJob?.cancel()
        notificationsJob?.cancel()
        updatePushJob?.cancel()
        scope.cancel()
        runBlocking { runCatching { RelayRuntime.coordinator.stop() } }
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private fun createChannel() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val manager = getSystemService(NotificationManager::class.java)
        val channel = NotificationChannel(
            CHANNEL_ID,
            getString(R.string.notification_channel_name),
            NotificationManager.IMPORTANCE_LOW,
        ).apply {
            description = getString(R.string.notification_channel_description)
            setShowBadge(false)
            enableLights(false)
            enableVibration(false)
        }
        manager.createNotificationChannel(channel)
    }

    private fun buildNotification(nodes: Int): Notification {
        val open = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java).apply {
                flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
            },
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val stop = PendingIntent.getService(
            this,
            1,
            Intent(this, MeshForegroundService::class.java).setAction(ACTION_STOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setContentTitle(getString(R.string.notification_title))
            .setContentText(getString(R.string.notification_text, nodes))
            .setSmallIcon(R.drawable.ic_notification)
            .setOngoing(true)
            .setSilent(true)
            .setOnlyAlertOnce(true)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .setContentIntent(open)
            .addAction(0, "Остановить", stop)
            .build()
    }

    private fun updateNotification(nodes: Int) {
        getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, buildNotification(nodes))
    }
}
