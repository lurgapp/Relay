package dev.relay.mesh.service

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.Shader
import android.graphics.Typeface
import android.media.AudioAttributes
import android.media.RingtoneManager
import android.os.Build
import android.util.LruCache
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.Person
import androidx.core.app.RemoteInput
import androidx.core.content.ContextCompat
import androidx.core.graphics.drawable.IconCompat
import dev.relay.mesh.MainActivity
import dev.relay.mesh.R
import dev.relay.mesh.core.ChatKind
import dev.relay.mesh.core.ChatSummary
import dev.relay.mesh.core.Message
import dev.relay.mesh.core.MessageKind
import dev.relay.mesh.util.initials
import java.util.Collections
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

object ActiveChatTracker {
    private val foreground = AtomicBoolean(false)
    private val activeChatId = AtomicReference<String?>(null)

    fun setForeground(isForeground: Boolean) {
        foreground.set(isForeground)
    }

    fun setActiveChat(chatId: String?) {
        activeChatId.set(chatId)
    }

    fun clearActiveChatIf(chatId: String) {
        activeChatId.compareAndSet(chatId, null)
    }

    fun isViewingChat(chatId: String): Boolean =
        foreground.get() && activeChatId.get() == chatId
}

object MessageNotifications {
    const val CHANNEL_ID = "relay_messages"
    const val ACTION_REPLY = "dev.relay.mesh.ACTION_NOTIFICATION_REPLY"
    const val ACTION_MARK_READ = "dev.relay.mesh.ACTION_NOTIFICATION_MARK_READ"
    const val EXTRA_CHAT_ID = "chat_id"
    const val EXTRA_MESSAGE_ID = "message_id"
    const val KEY_TEXT_REPLY = "key_text_reply"

    private const val MAX_MESSAGES_PER_CHAT = 10
    private const val MAX_SEEN_IDS = 512

    private val unreadByChat = ConcurrentHashMap<String, MutableList<Message>>()
    private val seenIdsOrder = Collections.synchronizedList(mutableListOf<String>())
    private val seenMessageIds = Collections.synchronizedSet(HashSet<String>())
    private val avatarCache = LruCache<String, IconCompat>(64)

    private val avatarGradients = listOf(
        0xFF2AAE9B.toInt() to 0xFF0E5F58.toInt(),
        0xFF7A6BFF.toInt() to 0xFF3B2D9C.toInt(),
        0xFFFF9A5A.toInt() to 0xFFB44E28.toInt(),
        0xFF58A6FF.toInt() to 0xFF1D4E96.toInt(),
        0xFFE874C8.toInt() to 0xFF8B286E.toInt(),
        0xFFC9D75B.toInt() to 0xFF6D7B16.toInt(),
    )

    fun ensureChannel(context: Context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        if (manager.getNotificationChannel(CHANNEL_ID) != null) return
        val soundUri = RingtoneManager.getDefaultUri(RingtoneManager.TYPE_NOTIFICATION)
        val audioAttributes = AudioAttributes.Builder()
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .setUsage(AudioAttributes.USAGE_NOTIFICATION)
            .build()
        val channel = NotificationChannel(
            CHANNEL_ID,
            "Сообщения",
            NotificationManager.IMPORTANCE_HIGH,
        ).apply {
            description = "Уведомления о входящих личных и групповых сообщениях"
            enableLights(true)
            enableVibration(true)
            vibrationPattern = longArrayOf(0L, 120L, 80L, 120L)
            setShowBadge(true)
            setSound(soundUri, audioAttributes)
        }
        manager.createNotificationChannel(channel)
    }

    fun onIncomingMessages(
        context: Context,
        messages: List<Message>,
        chats: List<ChatSummary>,
        myUserId: String?,
        myNickname: String?,
    ) {
        if (messages.isEmpty()) return
        val touchedChats = LinkedHashSet<String>()
        for (message in messages) {
            if (message.isOutgoing) continue
            if (message.kind == MessageKind.SYSTEM || message.kind == MessageKind.BROADCAST) continue
            if (message.chatId == "nearby" || message.chatId == "broadcast") continue
            if (!markSeen(message.id)) continue
            if (ActiveChatTracker.isViewingChat(message.chatId)) continue

            val queue = unreadByChat.computeIfAbsent(message.chatId) {
                Collections.synchronizedList(mutableListOf())
            }
            synchronized(queue) {
                if (queue.none { it.id == message.id }) {
                    queue.add(message)
                    while (queue.size > MAX_MESSAGES_PER_CHAT) {
                        queue.removeAt(0)
                    }
                }
            }
            touchedChats.add(message.chatId)
        }
        for (chatId in touchedChats) {
            postChatNotification(context, chatId, chats, myUserId, myNickname)
        }
    }

    fun clearChat(context: Context, chatId: String) {
        unreadByChat.remove(chatId)
        context.getSystemService(NotificationManager::class.java)?.cancel(chatId.hashCode())
    }

    private fun markSeen(messageId: String): Boolean {
        synchronized(seenMessageIds) {
            if (!seenMessageIds.add(messageId)) return false
            seenIdsOrder.add(messageId)
            while (seenIdsOrder.size > MAX_SEEN_IDS) {
                val oldest = seenIdsOrder.removeAt(0)
                seenMessageIds.remove(oldest)
            }
            return true
        }
    }

    private fun postChatNotification(
        context: Context,
        chatId: String,
        chats: List<ChatSummary>,
        myUserId: String?,
        myNickname: String?,
    ) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            return
        }
        val queue = unreadByChat[chatId] ?: return
        val snapshot = synchronized(queue) { queue.toList() }
        if (snapshot.isEmpty()) return

        ensureChannel(context)

        val chatSummary = chats.firstOrNull { it.id == chatId }
        val isGroup = chatSummary?.kind == ChatKind.GROUP || !chatId.startsWith("dm:")
        val mePerson = Person.Builder()
            .setKey(myUserId ?: "me")
            .setName(myNickname?.takeIf { it.isNotBlank() } ?: "Вы")
            .build()

        val style = NotificationCompat.MessagingStyle(mePerson)
            .setGroupConversation(isGroup)
        if (isGroup) {
            style.setConversationTitle(chatSummary?.title ?: "Группа")
        }

        for (msg in snapshot) {
            val senderPerson = Person.Builder()
                .setKey(msg.senderId)
                .setName(msg.senderName)
                .setIcon(personIcon(msg.senderName, msg.senderId))
                .build()
            style.addMessage(formatPreview(msg), msg.timestampMs, senderPerson)
        }

        val lastMessage = snapshot.last()
        val openIntent = Intent(context, MainActivity::class.java).apply {
            putExtra(EXTRA_CHAT_ID, chatId)
            putExtra(EXTRA_MESSAGE_ID, lastMessage.id)
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val contentIntent = PendingIntent.getActivity(
            context,
            chatId.hashCode(),
            openIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

        val remoteInput = RemoteInput.Builder(KEY_TEXT_REPLY)
            .setLabel("Ответить…")
            .build()
        val replyIntent = Intent(context, MessageNotificationReceiver::class.java).apply {
            action = ACTION_REPLY
            putExtra(EXTRA_CHAT_ID, chatId)
        }
        val replyPendingIntent = PendingIntent.getBroadcast(
            context,
            chatId.hashCode() * 31 + 1,
            replyIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE,
        )
        val replyAction = NotificationCompat.Action.Builder(
            R.drawable.ic_notification,
            "Ответить",
            replyPendingIntent,
        )
            .addRemoteInput(remoteInput)
            .setAllowGeneratedReplies(true)
            .build()

        val readIntent = Intent(context, MessageNotificationReceiver::class.java).apply {
            action = ACTION_MARK_READ
            putExtra(EXTRA_CHAT_ID, chatId)
        }
        val readPendingIntent = PendingIntent.getBroadcast(
            context,
            chatId.hashCode() * 31 + 2,
            readIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val readAction = NotificationCompat.Action.Builder(
            0,
            "Прочитано",
            readPendingIntent,
        ).build()

        val notification = NotificationCompat.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_notification)
            .setStyle(style)
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setDefaults(NotificationCompat.DEFAULT_ALL)
            .setAutoCancel(true)
            .setContentIntent(contentIntent)
            .addAction(replyAction)
            .addAction(readAction)
            .setWhen(lastMessage.timestampMs)
            .setShowWhen(true)
            .build()

        NotificationManagerCompat.from(context).notify(chatId.hashCode(), notification)
    }

    private fun formatPreview(message: Message): String = when (message.kind) {
        MessageKind.VOICE -> "🎤 Голосовое сообщение"
        MessageKind.IMAGE -> if (message.text.isNotBlank()) "🖼 ${message.text}" else "🖼 Фотография"
        MessageKind.FILE -> "📎 ${message.media?.fileName ?: "Файл"}"
        else -> message.text.ifBlank { "Сообщение" }
    }

    private fun personIcon(name: String, id: String): IconCompat {
        val key = "$id:$name"
        avatarCache.get(key)?.let { return it }
        val bitmap = createAvatarBitmap(name, id)
        val icon = IconCompat.createWithBitmap(bitmap)
        avatarCache.put(key, icon)
        return icon
    }

    private fun createAvatarBitmap(name: String, id: String, sizePx: Int = 128): Bitmap {
        val hash = (id.hashCode() and Int.MAX_VALUE) % avatarGradients.size
        val (startColor, endColor) = avatarGradients[hash]
        val bitmap = Bitmap.createBitmap(sizePx, sizePx, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        val radius = sizePx / 2f
        val bgPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            shader = LinearGradient(
                0f,
                0f,
                sizePx.toFloat(),
                sizePx.toFloat(),
                startColor,
                endColor,
                Shader.TileMode.CLAMP,
            )
        }
        canvas.drawCircle(radius, radius, radius, bgPaint)

        val label = initials(name)
        val textPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = Color.WHITE
            textSize = sizePx * 0.38f
            typeface = Typeface.create(Typeface.DEFAULT, Typeface.BOLD)
            textAlign = Paint.Align.CENTER
        }
        val bounds = Rect()
        textPaint.getTextBounds(label, 0, label.length, bounds)
        val y = radius - bounds.exactCenterY()
        canvas.drawText(label, radius, y, textPaint)
        return bitmap
    }
}
