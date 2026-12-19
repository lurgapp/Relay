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

Проект проверен тестами в этом репозитории (`v1.8.1`):

- `cargo test --all-targets` (`relay-core`) — **53 теста** (Noise_XX, TLV-совместимость, `FutureTransitPacket`, ACK, группы с Hash Ratchet, медиа, фрагментация, store-carry-forward, квоты `relay_pool`, SQLCipher + rekey, `.relaybackup`, disappearing messages, `REVOKE_MSG`, cross-signing ротация и отзыв ключей).
- `./gradlew :app:testDebugUnitTest` (`relay-android`) — **12 unit-тестов** (`RichTextParserTest`, `UpdateVerifierTest`).
- Подписанный релизный APK собирается через GitHub Actions ([`.github/workflows/release.yml`](.github/workflows/release.yml)) под `arm64-v8a`, `armeabi-v7a`, `x86_64`.

## Экраны

| Онбординг | Чаты | Чат | QR |
| --- | --- | --- | --- |
| ![Онбординг](docs/screenshots/onboarding.png) | ![Чаты](docs/screenshots/chats.png) | ![Чат](docs/screenshots/chat.png) | ![QR](docs/screenshots/qr.png) |

## Что работает прямо сейчас (`v1.8.1`)

| Область | Реализация |
| --- | --- |
| Идентичность и ключи | Ed25519 + X25519, QR `relay://peer?v=2&…` (совместимость с `v1`), cross-signing ротация (`KeyRotationCert`) и оффлайн-ключ экстренного отзыва (`relay://revoke-key/v1/…`) |
| Хранилище | Android Keystore (`StrongBox` / `TEE`), полное шифрование БД `SQLCipher` (`bundled-sqlcipher-vendored-openssl`), шифрование секретных полей (`RKE1`), `Zeroizing<T>` в RAM, `panicWipe` с ротацией ключа |
| Протокол | Тегированный TLV-кодек (`wire_version = 2`, `relay-core/src/codec/`), `FutureTransitPacket` (прозрачная ретрансляция новых версий), согласование `capabilities` в `Noise_XX` |
| Транспорт | BLE GATT central/server (основной активный транспорт; маяк без метаданных пользователя: случайный `route_id`, флаги = 0), пассивный Wi-Fi Direct TCP (`47471`), MTU-фрагментация `"RF"` по смещениям |
| Приватность и трафик | Одноразовый X25519 `routing_tag`, ISO/IEC 7816-4 padding (`256..65536` Б), случайный джиттер `50–400 мс`, адаптивный BLAKE3 PoW (`14–20` бит) |
| Сессии (1-на-1) | `Noise_XX_25519_ChaChaPoly_BLAKE2s`; строгая изоляция рукопожатия (прикладные кадры не отправляются по `Bootstrap`) |
| Группы | QR-приглашения `relay://group?v=2&…`, `ChaCha20-Poly1305` + **Symmetric Hash Ratchet** (`BLAKE3_KDF`, пропущенные ключи до 512), ротация эпох, выход и удаление создателем |
| Эфемерность и отзыв | Исчезающие сообщения (`ttl_after_read_sec`, старт по прочтению + `READ_RECEIPT`) и криптографический отзыв сообщений (`REVOKE_MSG`) с вычищением `relay_pool` |
| Бэкапы | Зашифрованный оффлайн-контейнер `.relaybackup` (`Argon2id` + `zstd` + `ChaCha20-Poly1305`), восстановление с экрана онбординга |
| Медиа | Фото (WebP ≤ 960 px) и голосовые (AAC-LC 16 кбит/с, волна, lock, `1×/1.5×/2×`), чанки `4 КиБ`, проверка SHA-256 и атомарная сборка |
| Доставка и ретрансляция | Durable outbox → криптографический ACK → 2 галочки; `relay_pool` **150 МиБ** с квотой **5% (7.5 МиБ)** на `sender_key`/`routing_tag`, K-disjoint spray (`K = 3`) по репутации соседей |
| Анти-спам | Bloom-фильтр `packet_id`, персистентный `seen_packets`, token bucket на отправителя и линк, адаптивный PoW |
| UI и уведомления | Compose Material 3 / AMOLED, локальные `MessagingStyle` уведомления с Direct Reply, диагностика эфира, inline-форматирование (`**жирный**`, `*курсив*`, `` `моно` ``, `||спойлер||`), свайпы в стиле Telegram |
| Обновления | Ручная проверка `relay.lurg.pro/update.json` (фон отключён по умолчанию для приватности IP), проверка подписи **Ed25519** + **SHA-256**, `FileProvider` |

## Структура монорепозитория

```
Relay/
├── relay-core/               Rust + UniFFI
│   ├── Cargo.toml
│   ├── uniffi.toml
│   └── src/
│       ├── lib.rs            UniFFI scaffolding
│       ├── backup.rs         .relaybackup (Argon2id + zstd + ChaCha20-Poly1305)
│       ├── crypto.rs         AEAD, HKDF, BLAKE3 KDF/PoW, padding, RKE1, SHA-256
│       ├── error.rs          типизированные ошибки через FFI
│       ├── group.rs          групповые QR и валидация
│       ├── codec/            TLV-кодек (wire, envelope, cert, group, backup)
│       ├── db/               SQLCipher, outbox, relay_pool, группы, бэкапы, репутация
│       ├── engine/           RelayEngine (noise, inbound, outbound, ratchet, revoke, tests/)
│       ├── identity/         Ed25519/X25519, cross-signing, revocation, QR v1/v2
│       ├── models/           доменные и wire-модели, capabilities
│       └── bin/uniffi-bindgen.rs
├── relay-android/            Kotlin / Jetpack Compose (Android 8.0+ / API 26–35)
│   └── app/src/main/java/dev/relay/mesh/
│       ├── core/relay_core.kt        сгенерированные UniFFI-биндинги
│       ├── data/                     RelayRepository и FFI-очередь (Dispatchers.IO)
│       ├── security/                 HardwareKeystore (StrongBox / TEE)
│       ├── transport/                Ble* (discovery, GATT client/server, registry), WifiDirectTransport
│       ├── service/                  MeshForegroundService и локальные уведомления
│       ├── media/                    MediaPipeline (WebP), VoiceRecorder (AAC-LC)
│       ├── update/                   проверка Ed25519 + SHA-256, WorkManager, SSE
│       └── ui/                       Compose-экраны, компоненты, ViewModel, темы
├── website/                  статический сайт relay.lurg.pro
├── server/                   SSE-сервис уведомлений о новых релизах APK (не релей сообщений!)
├── scripts/                  build-android.sh, openssl-perl-wrapper.sh, publish-release.sh
├── docs/                     ARCHITECTURE.md, PROTOCOL.md, SECURITY.md, AUTO_UPDATES.md, RELEASE.md
└── README.md
```

Примечание: `relay-android/app/src/main/jniLibs/` не хранится в git (в `.gitignore`) и собирается детерминированно скриптом `./scripts/build-android.sh` (локально и в CI).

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

По умолчанию фоновых сетевых соединений с `relay.lurg.pro` **нет** (IP не раскрывается без действия пользователя). Проверка обновлений запускается вручную в Настройках → «Обновления» (фоновый SSE-канал и `WorkManager` включаются только отдельным переключателем). Клиент проверяет подпись `Ed25519` манифеста `update.json` встроенным ключом (`UpdateVerifier.kt`) **до** загрузки APK и повторно сверяет SHA-256 после скачивания.

Публикация: [`scripts/publish-release.sh`](scripts/publish-release.sh) и
[`docs/AUTO_UPDATES.md`](docs/AUTO_UPDATES.md).

## Ограничения и статус (осознанные)

- **Независимого внешнего аудита не было.** Код и протокол — рабочая база для локальной связи, а не замена Signal.
- **Только Android** (API 26–35). iOS, Desktop и Web-клиентов пока нет (ядро `relay-core` платформонезависимо).
- **Wi-Fi Direct пока в пассивном режиме:** программный апгрейд `requestWifiUpgrade()` не подключён в UI (чтобы не вызывать непрошеные системные диалоги Android), поэтому основной транспорт сейчас — Bluetooth LE, а отправка медиа идёт чанками по `4 КиБ`.
- **Произвольные файлы не выведены в UI:** ядро поддерживает `MediaType::File` до `64 МиБ`, но на экране чата сейчас доступны только фото и голосовые.
- **Фон и дальность:** duty-cycle сканирование BLE при выключенном экране экономит батарею, но короткие встречи в кармане могут пропускаться; OEM-прошивки способны агрессивно останавливать foreground service.
- **Транзит будущих версий (`FutureTransitPacket`):** пакеты с `wire_version > 2` принимаются в `relay_pool` без проверки подписи и PoW (ограничены `TTL <= 16`, rate limit линка и вытесняются первыми при нехватке места).
- **Нет NACK** / выборочной повторной передачи битых медиа-чанков; для больших динамических групп в планах MLS.

## Документация

- [Архитектура](docs/ARCHITECTURE.md)
- [Wire protocol](docs/PROTOCOL.md)
- [Модель угроз и ограничения](docs/SECURITY.md)
