# Relay 1.9.0

Нативный десктопный клиент для Linux (Ubuntu 24.04) и бесшовное обнаружение по локальной Wi-Fi/LAN сети между Android и ПК.

## Изменения
- **Android `LanTransport` (`TransportKind.LAN`):** автоматическое обнаружение узлов в локальной Wi-Fi/Ethernet сети через UDP-маяк (`47472`, глобальный и `/24`-подсетевой broadcast, `WifiManager.MulticastLock`) и прямой TCP-обмен (`47471`, фрейминг `[u32 BE len][RF/RLY1]`). Работает параллельно с Bluetooth LE и Wi-Fi Direct; добавлена строка «Локальная сеть (LAN)» в «Диагностику эфира».
- **Linux Desktop клиент (`desktop/linux/`):** нативный лёгкий клиент на Rust + Slint (`femtovg`, Wayland и X11) с общим ядром `relay-core`, дизайном 1-в-1 с Android (Light / Dark / AMOLED), системным треем (`ksni`), D-Bus уведомлениями (`notify-rust`), GNOME Keyring (`oo7`) с зашифрованным fallback и потоковой передачей файлов.
- **Linux BlueZ Bluetooth LE транспорт:** полноценная поддержка BLE GATT-сервера, LE-рекламы (`ManufacturerData[0xFFFF]`, 17 байт) и сканера для прямой офлайн-связи Linux ↔ Android с совместимым протоколом `RF/RLY1` и E2EE-рукопожатием `Noise_XX`.
- **Исправления UI и E2EE на Linux:** убраны сдвиги вёрстки, размытие текста в настройках и нулевая высота пузырей сообщений в «Локальном эфире»; добавлены мгновенное пробуждение исходящей очереди, буферизация сообщений при `SessionMissing`, прямое подключение по `IP:ПОРТ` (`--connect` и поле в диагностике) и `/24`-подсетевой broadcast.

## Установка и проверка
- **Android APK:** `relay-16-c46da952516b9e8e4b6bac7e6036b6305f8dd39a047626d4dbbbc74ad57b7cdb.apk` (`40559418` байт)
- **Android SHA-256:** `c46da952516b9e8e4b6bac7e6036b6305f8dd39a047626d4dbbbc74ad57b7cdb`
- **Прямая загрузка:** https://relay.lurg.pro/download/relay-latest.apk
- **Linux (Ubuntu 24.04 x86_64):** `relay-desktop-linux-x86_64.tar.gz` (прикреплён к релизу вместе с `SHA256SUMS` и Ed25519 подписью)
