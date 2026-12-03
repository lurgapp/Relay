# Relay 1.0.0

Первый публичный релиз офлайн mesh-мессенджера.

Relay передаёт сообщения напрямую между Android-устройствами по Bluetooth LE и
Wi-Fi Direct. Интернет, серверы, SIM-карты и регистрация не нужны.

## Что внутри

- Криптографическая идентичность Ed25519/X25519 и QR-обмен ключами.
- Noise_XX для прямых сессий, ChaCha20-Poly1305 для bootstrap-трафика.
- Store-Carry-Forward: relay pool, TTL 2 для «Локального эфира», ACK и две галочки.
- Текст, фото WebP, голосовые AAC-LC и файлы чанками.
- Личные и групповые чаты на Sender Keys.
- Android-клиент на Jetpack Compose: Material You, AMOLED, swipe-to-reply, hold-to-record.
- Встроенные обновления с проверкой SHA-256 и установкой через FileProvider.
- Уведомления о новых версиях через SSE и WorkManager.

## Установка

Скачайте APK из вложений. Разрешите установку из этого источника. Минимальная
версия — Android 8.0 (API 26).

## Проверка файла

SHA-256 указан в `SHA256SUMS` рядом с APK, в манифесте
[relay.lurg.pro/update.json](https://relay.lurg.pro/update.json) и на сайте.

## Ограничения

Это не аудированный мессенджер. «Локальный эфир» публичен; ключи не обёрнуты в
Android Keystore; групповой sender key пока общий на эпоху. Подробности —
[docs/SECURITY.md](docs/SECURITY.md).
