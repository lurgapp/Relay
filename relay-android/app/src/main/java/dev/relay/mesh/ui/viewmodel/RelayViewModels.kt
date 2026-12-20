package dev.relay.mesh.ui.viewmodel

import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.core.ChatSummary
import dev.relay.mesh.core.Contact
import dev.relay.mesh.core.GroupInfo
import dev.relay.mesh.core.IdentityInfo
import dev.relay.mesh.core.MediaType
import dev.relay.mesh.core.MessageStatus
import dev.relay.mesh.core.Message
import dev.relay.mesh.core.RelayException
import dev.relay.mesh.core.RelayStats
import dev.relay.mesh.data.RelayRepository
import dev.relay.mesh.data.markMessagesRead
import dev.relay.mesh.data.revokeMessageForEveryone
import dev.relay.mesh.data.setChatAutoDelete
import dev.relay.mesh.transport.MeshPeer
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch

class OnboardingViewModel(private val repository: RelayRepository) : ViewModel() {
    private val _busy = MutableStateFlow(false)
    val busy: StateFlow<Boolean> = _busy.asStateFlow()
    private val _error = MutableStateFlow<String?>(null)
    val error: StateFlow<String?> = _error.asStateFlow()

    fun createIdentity(nickname: String, onCreated: () -> Unit) {
        if (_busy.value) return
        if (nickname.trim().length < 2) {
            _error.value = "Введите имя — хотя бы 2 символа"
            return
        }
        viewModelScope.launch {
            _busy.value = true
            _error.value = null
            runCatching { repository.initIdentity(nickname.trim()) }
                .onSuccess {
                    onCreated()
                }
                .onFailure {
                    _error.value = it.message ?: "Не удалось создать идентичность"
                }
            _busy.value = false
        }
    }

    fun dismissError() {
        _error.value = null
    }
}

class ChatsViewModel(private val repository: RelayRepository) : ViewModel() {
    val identity: StateFlow<IdentityInfo?> = repository.identity
    val chats: StateFlow<List<ChatSummary>> = repository.chats
    val contacts: StateFlow<List<Contact>> = repository.contacts
    val stats: StateFlow<RelayStats?> = repository.stats
    val peers: StateFlow<Set<MeshPeer>> = RelayRuntime.coordinator.peers
    val nodeCount: StateFlow<Int> = RelayRuntime.coordinator.nodeCount

    private val _query = MutableStateFlow("")
    val query: StateFlow<String> = _query.asStateFlow()
    val filtered = combine(chats, _query) { list, query ->
        if (query.isBlank()) list else list.filter {
            it.title.contains(query, ignoreCase = true) ||
                it.lastMessagePreview.contains(query, ignoreCase = true)
        }
    }.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5000), emptyList())

    init {
        viewModelScope.launch {
            repository.awaitReady()
            repository.refreshAll()
        }
    }

    fun setQuery(value: String) {
        _query.value = value
    }

    fun refresh() {
        viewModelScope.launch { repository.refreshAll() }
    }

    fun updateNickname(nickname: String) {
        viewModelScope.launch { runCatching { repository.updateNickname(nickname) } }
    }

    fun createGroup(name: String, onCreated: (GroupInfo) -> Unit, onError: (String) -> Unit = {}) {
        viewModelScope.launch {
            runCatching { repository.createGroup(name) }
                .onSuccess(onCreated)
                .onFailure { onError(it.message ?: "Не удалось создать группу") }
        }
    }

    fun deleteChat(chatId: String, forEveryone: Boolean, onError: (String) -> Unit = {}) {
        viewModelScope.launch {
            runCatching { repository.deleteChat(chatId, forEveryone) }
                .onFailure { onError(it.message ?: "Не удалось удалить чат") }
        }
    }

    fun leaveGroup(groupId: String, onError: (String) -> Unit = {}) {
        viewModelScope.launch {
            runCatching { repository.leaveGroup(groupId) }
                .onFailure { onError(it.message ?: "Не удалось покинуть группу") }
        }
    }
}

class ChatViewModel(
    private val repository: RelayRepository,
    val chatId: String,
) : ViewModel() {
    val messages: StateFlow<List<Message>> = repository.messages
        .map { it[chatId].orEmpty() }
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5000), emptyList())

    val statuses: StateFlow<Map<String, MessageStatus>> = repository.statuses

    val chat: StateFlow<ChatSummary?> = repository.chats
        .map { chats -> chats.firstOrNull { it.id == chatId } }
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5000), null)

    private val _sending = MutableStateFlow(false)
    val sending: StateFlow<Boolean> = _sending.asStateFlow()
    private val _error = MutableStateFlow<String?>(null)
    val error: StateFlow<String?> = _error.asStateFlow()
    private val _replyTo = MutableStateFlow<Message?>(null)
    val replyTo: StateFlow<Message?> = _replyTo.asStateFlow()
    private val markedReadIds = HashSet<String>()

    init {
        viewModelScope.launch {
            repository.awaitReady()
            repository.loadMessages(chatId)
            repository.markChatRead(chatId)
        }
        viewModelScope.launch {
            repository.events.collect { event ->
                if (event.messages.any { it.chatId == chatId }) {
                    repository.markChatRead(chatId)
                }
            }
        }
        viewModelScope.launch {
            messages.collect { list ->
                val toMark = list
                    .filter {
                        !it.isOutgoing &&
                            it.ttlAfterReadSec != null &&
                            it.deleteAtMs == null &&
                            markedReadIds.add(it.id)
                    }
                    .map { it.id }
                if (toMark.isNotEmpty()) {
                    runCatching { repository.markMessagesRead(chatId, toMark) }
                }
            }
        }
    }

    fun setReply(message: Message?) {
        _replyTo.value = message
    }

    fun sendText(text: String, onSessionMissing: (String) -> Unit = {}) {
        val value = text.trim()
        if (value.isEmpty()) return
        val reply = _replyTo.value?.id
        _replyTo.value = null
        viewModelScope.launch {
            runCatching { repository.sendText(chatId, value, reply) }
                .onFailure { error ->
                    if (error is RelayException.SessionMissing) {
                        _replyTo.value = _replyTo.value ?: reply?.let { id -> messages.value.firstOrNull { it.id == id } }
                        _error.value = "Устанавливается защищённая сессия… Попробуйте через пару секунд"
                        onSessionMissing(value)
                    } else {
                        _error.value = error.message ?: "Сообщение не отправлено"
                    }
                }
        }
    }

    fun sendMedia(path: String, type: MediaType, chunkSize: UInt = 15360u) {
        viewModelScope.launch {
            _sending.value = true
            runCatching { repository.sendMedia(chatId, path, type, chunkSize) }
                .onFailure { error ->
                    _error.value = if (error is RelayException.SessionMissing) {
                        "Устанавливается защищённая сессия… Попробуйте через пару секунд"
                    } else {
                        error.message ?: "Медиа не отправлено"
                    }
                }
            _sending.value = false
        }
    }

    fun clearError() {
        _error.value = null
    }

    fun deleteChat(forEveryone: Boolean, onDeleted: () -> Unit) {
        viewModelScope.launch {
            runCatching { repository.deleteChat(chatId, forEveryone) }
                .onSuccess { onDeleted() }
                .onFailure { _error.value = it.message ?: "Не удалось удалить чат" }
        }
    }

    fun leaveGroup(onLeft: () -> Unit) {
        viewModelScope.launch {
            runCatching { repository.leaveGroup(chatId) }
                .onSuccess { onLeft() }
                .onFailure { _error.value = it.message ?: "Не удалось покинуть группу" }
        }
    }

    fun rotateGroupKeys(onRotated: () -> Unit = {}) {
        viewModelScope.launch {
            runCatching { repository.rotateGroupKeys(chatId) }
                .onSuccess { onRotated() }
                .onFailure { _error.value = it.message ?: "Не удалось обновить ключи группы" }
        }
    }

    fun setAutoDelete(seconds: UInt?) {
        viewModelScope.launch {
            runCatching { repository.setChatAutoDelete(chatId, seconds) }
                .onFailure {
                    _error.value = (it as? RelayException.InvalidInput)?.detail
                        ?: it.message
                        ?: "Не удалось настроить автоудаление"
                }
        }
    }

    fun revokeMessageForEveryone(messageId: String) {
        viewModelScope.launch {
            runCatching { repository.revokeMessageForEveryone(chatId, messageId) }
                .onFailure { _error.value = it.message ?: "Не удалось удалить сообщение" }
        }
    }
}

class QrViewModel(private val repository: RelayRepository) : ViewModel() {
    private val _payload = MutableStateFlow<String?>(null)
    val payload: StateFlow<String?> = _payload.asStateFlow()
    private val _contact = MutableStateFlow<Contact?>(null)
    val contact: StateFlow<Contact?> = _contact.asStateFlow()
    private val _error = MutableStateFlow<String?>(null)
    val error: StateFlow<String?> = _error.asStateFlow()

    init {
        viewModelScope.launch {
            repository.awaitReady()
            _payload.value = runCatching { repository.qrPayload() }.getOrNull()
        }
    }

    fun accept(payload: String, onAdded: (Contact) -> Unit) {
        viewModelScope.launch {
            runCatching { repository.addContact(payload) }
                .onSuccess {
                    _contact.value = it
                    onAdded(it)
                }
                .onFailure {
                    _error.value = (it as? RelayException.InvalidInput)?.detail
                        ?: it.message
                        ?: "QR не распознан"
                }
        }
    }

    fun clearError() {
        _error.value = null
    }
}

class RelayViewModelFactory(
    private val repository: RelayRepository,
    private val chatId: String? = null,
) : ViewModelProvider.Factory {
    @Suppress("UNCHECKED_CAST")
    override fun <T : ViewModel> create(modelClass: Class<T>): T = when {
        modelClass.isAssignableFrom(OnboardingViewModel::class.java) -> OnboardingViewModel(repository) as T
        modelClass.isAssignableFrom(ChatsViewModel::class.java) -> ChatsViewModel(repository) as T
        modelClass.isAssignableFrom(ChatViewModel::class.java) ->
            ChatViewModel(repository, requireNotNull(chatId)) as T
        modelClass.isAssignableFrom(QrViewModel::class.java) -> QrViewModel(repository) as T
        else -> throw IllegalArgumentException("Unknown ViewModel ${modelClass.name}")
    }
}

suspend fun RelayRepository.awaitReady() {
    if (!ready.value) ready.first { it }
}
