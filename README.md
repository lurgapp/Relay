# Relay

**Автономный офлайн mesh-мессенджер.** Без интернета, серверов, SIM-карт и
регистрации. Устройства находят друг друга по Bluetooth LE и Wi-Fi Direct,
обмениваются подписанными и зашифрованными пакетами и умеют хранить чужие
пакеты, чтобы доставить их следующему узлу.

```
relay-core   Rust + UniFFI   криптография, протокол, SQLite, маршрутизация
relay-android Kotlin/Compose нативный клиент, BLE, Wi-Fi Direct, UI
```

**Сайт и загрузка:** [relay.lurg.pro](https://relay.lurg.pro) · **Релизы:** [GitHub Releases](https://github.com/lurgapp/Relay/releases)

Проект собран и проверен в этом репозитории:

- `cargo test` — 13 тестов протокола (Noise, ACK, группы, медиа, фрагментация,
  store-carry-forward, двухпрыжковый broadcast).
- `./gradlew :app:assembleDebug` — APK собирается.
- APK запускался на Android 15 / API 35: онбординг, создание Ed25519/X25519
  ключей, отправка сообщения в «Локальный эфир», QR-экран, foreground service.

## Экраны

| Онбординг | Чаты | Чат | QR |
| --- | --- | --- | --- |
| ![Онбординг](docs/screenshots/onboarding.png) | ![Чаты](docs/screenshots/chats.png) | ![Чат](docs/screenshots/chat.png) | ![QR](docs/screenshots/qr.png) |

## Что уже работает

| Область | Реализация |
| --- | --- |
| Идентичность | Ed25519 подпись + X25519 DH, ключи генерируются локально, QR с подписью |
| Пакеты | bincode wire format, Ed25519-подпись, Hashcash PoW, TTL, expiry |
| Транспорт | BLE GATT central/server, Wi-Fi Direct TCP, MTU-фрагментация по смещениям |
| Приватность | одноразовый X25519 `routing_tag` на каждый пакет, скрывает получателя |
| Сессии | Noise_XX + ChaCha20-Poly1305; bootstrap-режим до завершения рукопожатия |
| Группы | Sender Key, доставка ключа pairwise, шифрование `GroupText` |
| Медиа | WebP/AAC на клиенте; чанки 4 КиБ (BLE) или 32 КиБ (Wi-Fi), SHA-256, сборка и освобождение чанков |
| Доставка | durable outbox → один ACK от адресата → две галочки |
| Ретрансляция | `relay_pool` с квотой 150 МиБ, TTL 2 для «Локального эфира» |
| Анти-спам | Bloom-фильтр packet_id, PoW, token bucket, SQLite unique replay guard |
| UI | Compose Material You/AMOLED, spring-анимации, swipe-reply, голосовые с lock |
| Обновления | `/update.json`, проверка SHA-256, FileProvider, установщик, WorkManager + SSE push |

## Структура монорепозитория

```
Relay/
├── relay-core/
│   ├── Cargo.toml
│   ├── uniffi.toml
│   └── src/
│       ├── lib.rs            UniFFI scaffolding
│       ├── models.rs         wire-формат, FFI-модели, фрагментация
│       ├── identity.rs       Ed25519/X25519, QR-пейлоад
│       ├── crypto.rs         AEAD, HKDF, Noise, PoW, SHA-256
│       ├── db.rs             SQLite, outbox, relay_pool, медиа-чанки
│       ├── engine.rs         RelayEngine и весь протокол
│       ├── error.rs          типизированные ошибки через FFI
│       └── bin/uniffi-bindgen.rs
├── relay-android/
│   ├── app/src/main/java/dev/relay/mesh/
│   │   ├── core/relay_core.kt        сгенерированные UniFFI-биндинги
│   │   ├── data/RelayRepository.kt   единственная точка вызова Rust (Dispatchers.IO)
│   │   ├── transport/BleTransport.kt
│   │   ├── transport/WifiDirectTransport.kt
│   │   ├── transport/TransportCoordinator.kt
│   │   ├── service/MeshForegroundService.kt
│   │   ├── media/MediaPipeline.kt
│   │   ├── media/VoiceRecorder.kt
│   │   └── ui/...
│   └── app/src/main/jniLibs/         .so для arm64-v8a, armeabi-v7a, x86_64
├── website/                 статический сайт relay.lurg.pro
├── server/                  SSE-уведомления о релизах
├── deploy/nginx.relay.conf
├── scripts/
│   ├── build-android.sh
│   └── publish-release.sh
├── docs/ARCHITECTURE.md
├── docs/PROTOCOL.md
├── docs/SECURITY.md
├── docs/AUTO_UPDATES.md
├── docs/RELEASE.md
└── README.md
```

## Быстрый старт

### 1. Ядро

```bash
cd relay-core
cargo test
cargo clippy --all-targets
```

### 2. Android-библиотеки и биндинги

Нужны Rust, Android SDK, NDK 26+, `cargo-ndk`, три Android target'а.

```bash
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
cargo install cargo-ndk
export ANDROID_HOME="$HOME/Android/Sdk"          # ваш путь
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/26.1.10909125"
./scripts/build-android.sh
```

Скрипт делает всё детерминированно: собирает `cdylib` под три ABI через
`cargo-ndk`, генерирует Kotlin-биндинги из готового `.so` и кладёт библиотеки в
`relay-android/app/src/main/jniLibs/`.

### 3. APK

```bash
cd relay-android
echo "sdk.dir=$ANDROID_HOME" > local.properties
./gradlew :app:assembleDebug
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

## Как проверить два устройства без интернета

1. Установите APK на два телефона, включите Bluetooth и Wi-Fi (интернет и
   мобильная сеть не нужны).
2. На первом устройстве введите имя. На втором — то же самое.
3. На первом нажмите QR-кнопку → «Мой QR». На втором откройте QR → «Сканировать».
4. Отправьте сообщение в закреплённый чат **«Локальный эфир (Рядом)»** — его
   увидят все в радиусе двух прыжков, добавлять в друзья никого не надо.
5. Для личного чата откройте контакт из QR и напишите текст. Одна галочка —
   пакет ушёл соседу, две — вернулся криптографический ACK от адресата.

## Обновления

Приложение проверяет `https://relay.lurg.pro/update.json`, скачивает только
APK с совпадающим SHA-256 и отдаёт его системному установщику. Настройки →
«Обновления». Уведомления о новых версиях приходят через foreground-service
SSE-канал и WorkManager; FCM и аккаунты не используются.

Публикация: [`scripts/publish-release.sh`](scripts/publish-release.sh) и
[`docs/AUTO_UPDATES.md`](docs/AUTO_UPDATES.md).

## Ограничения (осознанные)

- Это не audited messenger. Протокол и код — рабочая база, а не замена Signal.
- Нет истории переписки на новом устройстве и нет ротации ключей после
  компрометации. Идентичность хранится в приватном каталоге приложения.
- Android ограничивает BLE-рекламу и фоновую работу; конкретные OEM-прошивки
  могут агрессивно убивать foreground service.
- Wi-Fi Direct и BLE нельзя проверить в CI; транспортные тесты ядра
  эмулируют радиоканал через байты. APK проверен на эмуляторе API 35.
- Групповой Sender Key в этой версии общий на эпоху, а не полноценная
  ratchet-схема каждого отправителя.

## Документация

- [Архитектура](docs/ARCHITECTURE.md)
- [Wire protocol](docs/PROTOCOL.md)
- [Модель угроз и ограничения](docs/SECURITY.md)
