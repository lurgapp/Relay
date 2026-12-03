# Changelog

Все заметные изменения проекта. Формат — [Keep a Changelog](https://keepachangelog.com/ru/1.1.0/), версии — [SemVer](https://semver.org/lang/ru/).

## [1.0.0] — 2026-12-03

Первый публичный релиз.

### Добавлено

- Офлайн mesh-ядро на Rust с Ed25519, X25519, Noise_XX и ChaCha20-Poly1305.
- Store-Carry-Forward: durable outbox, relay pool, TTL и двухпрыжковый «Локальный эфир».
- Личные, групповые чаты и Sender Keys; QR-обмен подписанной идентичностью.
- Текст, фото WebP, голосовые AAC-LC и файлы чанками 4/32 КиБ с SHA-256.
- Android-клиент на Jetpack Compose с BLE GATT и Wi-Fi Direct.
- Foreground service, тактильный отклик, swipe-to-reply и hold-to-record.
- Раздел обновлений: проверка манифеста, загрузка APK, проверка SHA-256 и установка.
- Фоновые уведомления об обновлениях через WorkManager и серверный SSE-канал.
- Сайт [relay.lurg.pro](https://relay.lurg.pro) и self-hosted release API.
