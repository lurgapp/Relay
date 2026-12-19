# Relay 1.8.1

Релизная полировка перед публичным запуском: UX рукопожатия, разрешения, CI и актуализация документации.

## Изменения
- **UX-обработка `SessionMissing`:** немедленный `notifyOutbound()` для отправки `NoiseHandshake`, понятное сообщение *«Устанавливается защищённая сессия… Попробуйте через пару секунд»* и восстановление черновика/ответа в поле ввода.
- **Облегчение первого входа:** разрешение `RECORD_AUDIO` убрано из стартового запроса на `ChatsScreen` и запрашивается только при нажатии на кнопку записи голосового сообщения.
- **Статусы и константы UI:** честный статус в шапке личного чата вместо захардкоженного «1 прыжок (BLE)», исправлено склонение «узел/узла/узлов» в `BROADCAST` и синхронизирована константа `BROADCAST_CHAT_ID = "nearby"`.
- **Инфраструктура и CI:** убран личный fallback-путь из `scripts/build-android.sh`, в `.github/workflows/ci.yml` добавлена сборка Rust/NDK с проверкой актуальности UniFFI-биндингов и запуском `:app:testDebugUnitTest`, приведено форматирование `cargo fmt --all` и исправлен плавающий hex-тест `qr_roundtrip_and_tamper`.
- **Документация и лендинг:** актуализированы `README.md`, `SECURITY.md`, `docs/ARCHITECTURE.md`, `docs/PROTOCOL.md` и `website/index.html` под фактическое состояние протокола (`wire_version = 2`, `StrongBox/TEE`, `SQLCipher`, Hash Ratchet, пассивный статус Wi-Fi Direct).

## Установка и проверка
- **Файл:** `relay-15-c1c9a10ae546bc7e9490e5ed8bdc01fc548791d3cbbdab3b85d9e50628b92a97.apk` (`40559382` байт)
- **SHA-256:** `c1c9a10ae546bc7e9490e5ed8bdc01fc548791d3cbbdab3b85d9e50628b92a97`
- **Прямая загрузка:** https://relay.lurg.pro/download/relay-latest.apk
