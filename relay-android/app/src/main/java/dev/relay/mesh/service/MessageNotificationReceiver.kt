package dev.relay.mesh.service

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import androidx.core.app.RemoteInput
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.ui.viewmodel.awaitReady
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

class MessageNotificationReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val chatId = intent.getStringExtra(MessageNotifications.EXTRA_CHAT_ID) ?: return
        val action = intent.action ?: return
        val replyText = if (action == MessageNotifications.ACTION_REPLY) {
            RemoteInput.getResultsFromIntent(intent)
                ?.getCharSequence(MessageNotifications.KEY_TEXT_REPLY)
                ?.toString()
                ?.trim()
        } else {
            null
        }

        val pending = goAsync()
        val appContext = context.applicationContext
        CoroutineScope(SupervisorJob() + Dispatchers.IO).launch {
            try {
                RelayRuntime.repository.awaitReady()
                when (action) {
                    MessageNotifications.ACTION_REPLY -> {
                        if (!replyText.isNullOrEmpty()) {
                            MeshForegroundService.start(appContext)
                            runCatching {
                                RelayRuntime.repository.sendText(chatId, replyText, null)
                                RelayRuntime.repository.markChatRead(chatId)
                            }
                        }
                        MessageNotifications.clearChat(appContext, chatId)
                    }
                    MessageNotifications.ACTION_MARK_READ -> {
                        runCatching { RelayRuntime.repository.markChatRead(chatId) }
                        MessageNotifications.clearChat(appContext, chatId)
                    }
                }
            } finally {
                pending.finish()
            }
        }
    }
}
