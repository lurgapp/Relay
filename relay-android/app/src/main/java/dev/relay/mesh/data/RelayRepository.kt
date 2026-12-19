package dev.relay.mesh.data

import android.content.Context
import android.util.Log
import dev.relay.mesh.core.ChatSummary
import dev.relay.mesh.core.Contact
import dev.relay.mesh.core.DeliveryReceipt
import dev.relay.mesh.core.EngineEvents
import dev.relay.mesh.core.GroupInfo
import dev.relay.mesh.core.IdentityInfo
import dev.relay.mesh.core.MediaProgress
import dev.relay.mesh.core.MediaType
import dev.relay.mesh.core.Message
import dev.relay.mesh.core.MessageStatus
import dev.relay.mesh.core.OutboundPacket
import dev.relay.mesh.core.PeerReputationInfo
import dev.relay.mesh.core.QrInspection
import dev.relay.mesh.core.RelayEngine
import dev.relay.mesh.core.RelayException
import dev.relay.mesh.core.RelayStats
import dev.relay.mesh.security.HardwareKeystore
import dev.relay.mesh.service.MessageNotifications
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.ExperimentalCoroutinesApi
import java.io.File

/**
 * All Rust FFI calls are serialized on a single IO-limited dispatcher. This
 * keeps the engine's internal invariants deterministic and guarantees that the
 * main thread never touches UniFFI.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class RelayRepository(private val context: Context) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val ffi = Dispatchers.IO.limitedParallelism(1)
    private val initLock = Mutex()

    @Volatile
    internal var engine: RelayEngine? = null
        private set

    internal val backupMutex = Mutex()

    private val _ready = MutableStateFlow(false)
    val ready: StateFlow<Boolean> = _ready.asStateFlow()

    private val _identity = MutableStateFlow<IdentityInfo?>(null)
    val identity: StateFlow<IdentityInfo?> = _identity.asStateFlow()

    private val _chats = MutableStateFlow<List<ChatSummary>>(emptyList())
    val chats: StateFlow<List<ChatSummary>> = _chats.asStateFlow()

    private val _contacts = MutableStateFlow<List<Contact>>(emptyList())
    val contacts: StateFlow<List<Contact>> = _contacts.asStateFlow()

    private val _messages = MutableStateFlow<Map<String, List<Message>>>(emptyMap())
    val messages: StateFlow<Map<String, List<Message>>> = _messages.asStateFlow()

    private val _events = MutableSharedFlow<EngineEvents>(extraBufferCapacity = 64)
    val events: SharedFlow<EngineEvents> = _events.asSharedFlow()

    private val _stats = MutableStateFlow<RelayStats?>(null)
    val stats: StateFlow<RelayStats?> = _stats.asStateFlow()

    private val _statuses = MutableStateFlow<Map<String, MessageStatus>>(emptyMap())
    val statuses: StateFlow<Map<String, MessageStatus>> = _statuses.asStateFlow()

    private val _lastError = MutableStateFlow<String?>(null)
    val lastError: StateFlow<String?> = _lastError.asStateFlow()

    private val _outboundSignal = MutableSharedFlow<Unit>(
        extraBufferCapacity = 1,
        onBufferOverflow = BufferOverflow.DROP_OLDEST,
    )
    val outboundSignal: SharedFlow<Unit> = _outboundSignal.asSharedFlow()

    fun notifyOutbound() {
        _outboundSignal.tryEmit(Unit)
    }

    init {
        scope.launch {
            initLock.withLock {
                if (engine != null) return@withLock
                val base = File(context.filesDir, "relay").apply { mkdirs() }
                val media = File(base, "media").apply { mkdirs() }
                val masterKey = HardwareKeystore.loadOrCreateMasterKey(context)
                try {
                    withContext(ffi) {
                        val created = RelayEngine(
                            File(base, "relay.sqlite").absolutePath,
                            media.absolutePath,
                            masterKey,
                        )
                        engine = created
                        _identity.value = created.getIdentity()
                        refreshChatsLocked()
                        _contacts.value = created.listContacts()
                        _stats.value = created.getStats()
                    }
                } finally {
                    HardwareKeystore.zeroize(masterKey)
                }
                _ready.value = true
            }
            while (true) {
                delay(3_000)
                if (_ready.value) {
                    runCatching { collectEventsLocked() }
                }
            }
        }
    }

    internal suspend fun <T> onEngine(block: (RelayEngine) -> T): T = withContext(ffi) {
        val current = engine ?: throw IllegalStateException("Relay core is still starting")
        block(current)
    }

    suspend fun initIdentity(nickname: String): IdentityInfo {
        val info = onEngine { engine ->
            val masterKey = HardwareKeystore.loadOrCreateMasterKey(context)
            try {
                engine.unlockSession(masterKey)
            } finally {
                HardwareKeystore.zeroize(masterKey)
            }
            engine.initIdentity(nickname)
        }
        _identity.value = info
        refreshChats()
        return info
    }

    suspend fun updateNickname(nickname: String): IdentityInfo {
        val info = onEngine { it.updateNickname(nickname) }
        _identity.value = info
        refreshChats()
        return info
    }

    suspend fun qrPayload(): String = onEngine { it.qrPayload() }

    suspend fun fingerprint(): String = onEngine { it.fingerprint() }

    suspend fun setRelayEnabled(enabled: Boolean) = onEngine { it.setRelayEnabled(enabled) }
    suspend fun setAckEnabled(enabled: Boolean) = onEngine { it.setAckEnabled(enabled) }
    suspend fun setBroadcastVisible(visible: Boolean) = onEngine { it.setBroadcastVisible(visible) }
    suspend fun clearRelayPool() {
        onEngine { it.clearRelayPool() }
        _stats.value = onEngine { it.getStats() }
    }
    suspend fun regenerateIdentity(nickname: String): IdentityInfo = rotateIdentity(nickname)

    suspend fun rotateIdentity(nickname: String? = null): IdentityInfo {
        val info = onEngine { it.rotateIdentity(nickname) }
        _identity.value = info
        withContext(ffi) {
            _contacts.value = engine?.listContacts().orEmpty()
            refreshChatsLocked()
        }
        notifyOutbound()
        return info
    }

    suspend fun exportRevocationKey(): String = onEngine { it.exportRevocationKey() }

    suspend fun revokeIdentityWithKey(bundle: String, reason: String): IdentityInfo {
        val info = onEngine { it.revokeIdentityWithKey(bundle, reason) }
        _identity.value = info
        withContext(ffi) {
            _contacts.value = engine?.listContacts().orEmpty()
            refreshChatsLocked()
        }
        notifyOutbound()
        return info
    }

    suspend fun inspectQrPayload(qrPayload: String): QrInspection =
        onEngine { it.inspectQrPayload(qrPayload) }

    suspend fun verifyContactQr(
        contactUserId: String,
        qrPayload: String,
        confirmKeyChange: Boolean,
    ): Contact {
        val contact = onEngine { it.verifyContactQr(contactUserId, qrPayload, confirmKeyChange) }
        withContext(ffi) {
            _contacts.value = engine?.listContacts().orEmpty()
            refreshChatsLocked()
        }
        notifyOutbound()
        return contact
    }

    suspend fun rotateGroupKeys(groupId: String) {
        onEngine { it.rotateGroupKeys(groupId) }
        refreshChats()
        notifyOutbound()
    }

    suspend fun peerReputations(): List<PeerReputationInfo> =
        onEngine { it.getPeerReputations() }

    fun hardwareSecurityBackend(): String = HardwareKeystore.backendLabel(context)
    suspend fun panicWipe() {
        onEngine { engine ->
            engine.panicWipe()
            File(context.filesDir, "relay/media").listFiles()?.forEach { it.delete() }
            val freshKey = HardwareKeystore.rotateMasterKey(context)
            try {
                // Re-encrypt the SQLCipher file under the fresh Keystore-wrapped key,
                // otherwise the next app start could not open the database.
                engine.rekeyDatabase(freshKey)
            } finally {
                HardwareKeystore.zeroize(freshKey)
            }
        }
        _identity.value = null
        _chats.value = emptyList()
        _contacts.value = emptyList()
        _messages.value = emptyMap()
        _statuses.value = emptyMap()
        refreshChats()
    }

    suspend fun addContact(qrPayload: String): Contact {
        val contact = onEngine { it.addContactFromQr(qrPayload) }
        refreshChats()
        _contacts.value = onEngine { it.listContacts() }
        return contact
    }

    suspend fun refreshChats() {
        withContext(ffi) { refreshChatsLocked() }
    }

    internal fun refreshChatsLocked() {
        val current = engine ?: return
        _chats.value = current.listChats()
        _stats.value = current.getStats()
    }

    suspend fun loadMessages(chatId: String, limit: UInt = 80u) {
        val page = onEngine { it.getMessages(chatId, limit, null) }
        _messages.value = _messages.value.toMutableMap().apply {
            this[chatId] = page
        }
    }

    suspend fun markChatRead(chatId: String) {
        onEngine { it.markChatRead(chatId) }
        withContext(ffi) { refreshChatsLocked() }
    }

    suspend fun sendText(chatId: String, text: String, replyTo: String?): Message {
        val message = runCatching { onEngine { it.sendTextMessage(chatId, text, replyTo) } }
            .onFailure { if (it is RelayException.SessionMissing) notifyOutbound() }.getOrThrow()
        mergeMessages(listOf(message)); refreshChats(); notifyOutbound(); return message
    }

    suspend fun sendMedia(chatId: String, path: String, type: MediaType, chunkSize: UInt = 4096u): Message {
        val message = runCatching { onEngine { it.sendMediaMessageChunked(chatId, path, type, chunkSize) } }
            .onFailure { if (it is RelayException.SessionMissing) notifyOutbound() }.getOrThrow()
        mergeMessages(listOf(message)); refreshChats(); notifyOutbound(); return message
    }

    suspend fun popOutbound(
        maxMtu: UInt,
        limit: UInt,
        connectedPeers: List<String> = emptyList(),
    ): List<OutboundPacket> {
        if (!ready.value) return emptyList()
        val packets = onEngine { it.popOutboundForPeers(maxMtu, limit, connectedPeers) }
        if (packets.isNotEmpty()) {
            collectEventsLocked()
            // Outbox drain itself produces no EngineEvents, so refresh the
            // counters explicitly. Otherwise a stale outbox size keeps the
            // Wi-Fi Direct fallback retrying after the packet is already gone.
            _stats.value = onEngine { it.getStats() }
        }
        return packets
    }

    suspend fun onInbound(peerId: String, bytes: ByteArray) {
        if (!ready.value) return
        val events = onEngine { it.onBytesReceived(peerId, bytes) }
        applyEvents(events)
        notifyOutbound()
    }

    suspend fun onLinkUp(peerId: String) {
        if (!ready.value) return
        runCatching { onEngine { it.onLinkUp(peerId) } }
        notifyOutbound()
    }

    suspend fun collectEvents() {
        if (!ready.value) return
        collectEventsLocked()
    }

    internal suspend fun collectEventsLocked() {
        val events = onEngine { it.drainEvents() }
        applyEvents(events)
    }

    private suspend fun applyEvents(events: EngineEvents) {
        if (events.messages.isNotEmpty()) mergeMessages(events.messages)
        if (events.migratedChats.isNotEmpty()) {
            val next = _messages.value.toMutableMap()
            for (migration in events.migratedChats) {
                val moved = next.remove(migration.oldChatId)
                if (moved != null) {
                    next[migration.newChatId] = moved.map { it.copy(chatId = migration.newChatId) }
                }
            }
            _messages.value = next
            _contacts.value = onEngine { it.listContacts() }
        }
        if (events.deletedChatIds.isNotEmpty()) {
            val next = _messages.value.toMutableMap()
            for (chatId in events.deletedChatIds) {
                next.remove(chatId)
                MessageNotifications.clearChat(context, chatId)
            }
            _messages.value = next
        }
        if (events.revokedMessageIds.isNotEmpty()) {
            removeMessagesLocally(events.revokedMessageIds)
        }
        if (events.receipts.isNotEmpty()) applyReceipts(events.receipts)
        if (events.mediaProgress.isNotEmpty()) applyMediaProgress(events.mediaProgress)
        if (events.messages.isNotEmpty() || events.receipts.isNotEmpty() || events.mediaProgress.isNotEmpty() || events.peers.isNotEmpty() || events.deletedChatIds.isNotEmpty() || events.migratedChats.isNotEmpty() || events.revokedMessageIds.isNotEmpty()) {
            _contacts.value = onEngine { it.listContacts() }
            refreshChats()
        }
        if (events.warnings.isNotEmpty()) {
            events.warnings.forEach { Log.w("RelayCore", it) }
            _lastError.value = events.warnings.lastOrNull()
        }
        _events.tryEmit(events)
    }

    private fun mergeMessages(incoming: List<Message>) {
        if (incoming.isEmpty()) return
        val statuses = _statuses.value.toMutableMap()
        for (message in incoming) statuses.putIfAbsent(message.id, message.status)
        _statuses.value = statuses
        val next = _messages.value.toMutableMap()
        val byChat = incoming.groupBy { it.chatId }
        for ((chatId, additions) in byChat) {
            val existing = next[chatId].orEmpty()
            // Keep the arrival order. Sender clocks are not synchronized across
            // an offline mesh, so re-sorting by timestamp would push a just
            // arrived reply above messages the user already sent locally.
            val byId = existing.associateByTo(LinkedHashMap()) { it.id }
            val appended = ArrayList<Message>()
            for (message in additions) {
                if (byId.put(message.id, message) == null) {
                    appended += message
                }
            }
            val merged = existing.mapNotNull { byId[it.id] } + appended.mapNotNull { byId[it.id] }
            next[chatId] = merged
        }
        _messages.value = next
    }

    private fun applyReceipts(receipts: List<DeliveryReceipt>) {
        if (receipts.isEmpty()) return
        val next = _statuses.value.toMutableMap()
        for (receipt in receipts) next[receipt.messageId] = receipt.status
        _statuses.value = next
    }

    private fun applyMediaProgress(progress: List<MediaProgress>) {
        val byMessage = progress.associateBy { it.messageId }
        val next = _messages.value.toMutableMap()
        for ((chatId, list) in next) {
            var changed = false
            val updated = list.map { message ->
                val item = byMessage[message.id]
                val media = message.media
                if (item != null && media != null) {
                    changed = true
                    message.copy(
                        media = media.copy(
                            receivedChunks = item.receivedChunks,
                            totalChunks = item.totalChunks,
                            complete = item.complete,
                        ),
                    )
                } else {
                    message
                }
            }
            if (changed) next[chatId] = updated
        }
        _messages.value = next
    }

    suspend fun createGroup(name: String): GroupInfo {
        val group = onEngine { it.createGroup(name) }
        refreshChats()
        return group
    }

    suspend fun joinGroupFromQr(qrPayload: String): GroupInfo {
        val group = onEngine { it.joinGroupFromQr(qrPayload) }
        refreshChats()
        notifyOutbound()
        return group
    }

    suspend fun exportGroupQr(groupId: String): String =
        onEngine { it.exportGroupQr(groupId) }

    suspend fun deleteChat(chatId: String, forEveryone: Boolean) {
        onEngine { it.deleteChat(chatId, forEveryone) }
        _messages.value = _messages.value.toMutableMap().apply { remove(chatId) }
        MessageNotifications.clearChat(context, chatId)
        refreshChats()
        if (forEveryone) {
            notifyOutbound()
        }
    }

    suspend fun leaveGroup(groupId: String) {
        onEngine { it.leaveGroup(groupId) }
        _messages.value = _messages.value.toMutableMap().apply { remove(groupId) }
        MessageNotifications.clearChat(context, groupId)
        refreshChats()
        notifyOutbound()
    }

    suspend fun listStats(): RelayStats? = if (ready.value) {
        onEngine { it.getStats() }.also { _stats.value = it }
    } else {
        null
    }

    suspend fun contacts(): List<Contact> = onEngine { it.listContacts() }.also { _contacts.value = it }

    suspend fun refreshAll() {
        if (!ready.value) return
        val contactsNow = onEngine { it.listContacts() }
        _contacts.value = contactsNow
        withContext(ffi) { refreshChatsLocked() }
    }

    internal fun removeMessagesLocally(ids: Collection<String>) {
        if (ids.isEmpty()) return
        val idSet = ids.toSet()
        _messages.value = _messages.value.mapValues { (_, list) ->
            list.filterNot { it.id in idSet }
        }
        _statuses.value = _statuses.value.filterKeys { it !in idSet }
    }

    internal suspend fun resetAfterBackupImport(info: IdentityInfo) {
        _identity.value = info
        _messages.value = emptyMap()
        _statuses.value = emptyMap()
        withContext(ffi) {
            _contacts.value = engine?.listContacts().orEmpty()
            refreshChatsLocked()
        }
    }

    fun clearError() {
        _lastError.value = null
    }

    fun scope(): CoroutineScope = scope
}
