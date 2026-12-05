# Relay Wire Protocol v1

Все числа big-endian там, где это указано. Основной пакет сериализуется
`bincode` (little-endian, fixint). Размер ограничен 1 МиБ.

## 1. Packet

```
MeshPacket {
  header: PacketHeader,
  payload: Vec<u8>,        // зашифрованный Envelope либо подписанный plaintext
  ttl: u8,                 // НЕ входит в подпись, уменьшается ретранслятором
  signature: [u8;64],      // Ed25519 над b"RLY1" + header + payload
  pow_nonce: u64,
}
```

```
PacketHeader {
  version: u8 = 1,
  kind: WireKind u8,
  packet_id: [u8;16],      // UUIDv4, replay key
  sender_id: String,       // hex(ed25519_public)
  sender_ed25519: [u8;32],
  sender_x25519: [u8;32],
  ephemeral_x25519: [u8;32],
  recipient_tag: [u8;16],
  created_at_ms: i64,
  expires_at_ms: i64,
  crypto: CryptoMode,      // 0 bootstrap, 1 Noise, 2 signed-cleartext, 3 group-key
  nonce: [u8;12],          // bootstrap AEAD nonce
  payload_len: u32,        // длина ciphertext
}
```

`PacketHeader.payload_len` участвует в AAD и подписи. Для ChaCha20-Poly1305 и
Noise ciphertext всегда длиннее plaintext на 16 байт, поэтому sender заполняет
длину до шифрования.

### WireKind

| value | kind | priority |
| --- | --- | --- |
| 0 | ACK | 0 |
| 1 | TEXT | 1 |
| 2 | MEDIA_MANIFEST | 2 |
| 3 | MEDIA_CHUNK | 3 |
| 4 | NOISE | 0 |
| 5 | SENDER_KEY | 1 |
| 6 | BROADCAST | 1 |
| 7 | GROUP_TEXT | 1 |
| 8 | GROUP_MESSAGE | 1 (2/3 для медиа, 0 для удаления/выхода) |
| 9 | DELETE_CHAT | 0 |
| 10 | KEY_ROTATION | 0 |
| 11 | KEY_REVOCATION | 0 |

`recipient_tag`:

- обычный пакет — первые 16 байт `BLAKE3::keyed_hash(ECDH(ephemeral, recipient_x), "relay ephemeral routing tag v1")`;
- broadcast — константа `RELAY-NEARBY-v01`;
- `GROUP_MESSAGE` — открытый 16-байтовый `group_id` (для фильтрации на узлах без раскрытия состава и содержимого).

`expires_at_ms` не даёт пакету жить в чужом relay pool дольше 48 часов, для
broadcast — 24 часа.

## 2. Транспортный кадр

```
magic       "RF"            2
version     1               1
packet_id   [u8;16]        16
offset      u32             4   // смещение в полном MeshPacket
total_len   u32             4   // длина полного MeshPacket
data        [u8]            ...
```

`total_len` и `offset` позволяют разбивать один пакет разными MTU (BLE 512,
Wi-Fi 32 КиБ), не смешивая куски. Сборщик проверяет перекрытия, лимит
`total_len <= 1 МиБ` и склеивает диапазоны. Кадр не имеет собственной подписи:
он лишь транспорт для уже подписанного пакета.

## 3. Envelope

Внутренний конверт шифруется pairwise-ключом (bootstrap или Noise).

```
Envelope {
  version: u8,
  sender_id: String,
  sender_name: String,
  message_id: String,       // UUID
  chat_id: String,
  timestamp_ms: i64,
  body: EnvelopeBody,
}
```

Варианты body:

```
Ack { ack_for_message_id }
Text { text, reply_to }
MediaManifest { manifest, caption, reply_to }
MediaChunk { media_id, index, total, data }
Noise { step, data }
SenderKey { chat_id, title, epoch, key, members }
GroupText { chat_id, nonce, ciphertext }
Broadcast { text, reply_to }
```

## 4. Доставка и ACK

1. Получатель проверяет подпись, PoW, expiry, отсутствие packet_id.
2. Если `recipient_tag` ему не принадлежит, кладёт пакет в relay pool с
   `ttl-1` и не пытается расшифровывать.
3. Если пакет его, расшифровывает, проверяет `Envelope.sender_id`.
4. Текст сохраняется и порождает ACK.
5. Медиа сохраняет чанки; ACK отправляется только после успешной сборки.
6. ACK — такой же прямой пакет с TTL 7, шифруется текущей сессией.

`acknowledge_message` удаляет outbox-пакеты этого сообщения для пира и меняет
статус на `delivered`. Пока ACK нет, outbox повторяет пакет с экспоненциальной
паузой; повторный packet_id отбрасывается получателем.

## 5. Noise_XX

Handshake:

```
I → R: Noise msg 1
R → I: Noise msg 2
I → R: Noise msg 3
```

Все три сообщения едут как `WireKind::NoiseHandshake` внутри bootstrap-конверта.
После `into_transport_mode()` приложение шлёт ACK на handshake-сообщения; это
позволяет удалить их из outbox и не пересылать рукопожатие вечно. В отсутствие
сессии сообщения всё равно доставляются bootstrap-ключом, поэтому мессенджер не
теряет сообщения, пока идёт рукопожатие.

## 6. QR identity

```
relay://id/v1/<base64url(JSON)>
```

JSON: `{ v, nickname, ed25519_public_key(hex), x25519_public_key(hex),
created_at_ms, signature(hex) }`.

Подпись: Ed25519 над

```
relay-identity-v1|<nickname>|<hex ed>|<hex x>|<created_at_ms>
```

## 7. PoW

```
BLAKE3("relay-pow-v1" || bincode(header) || BLAKE3(payload) ||
       signature || pow_nonce_be)
```

Требуется 14 ведущих нулевых бит (базовая сложность), для транзитных пакетов
при всплеске трафика порог адаптивно повышается до 18–20 бит. ACK освобождён
от PoW. Такая конструкция делает подделку заголовка дорогой, но не заставляет
телефон перехешировать 32-килобайтный чанк на каждом nonce.

Перед шифрованием/инкапсуляцией полезная нагрузка выравнивается по стандарту
ISO/IEC 7816-4 до фиксированных корзин (`256`, `1024`, `4096`, `8192`, `16384`,
`32768`, `65536` байт).
