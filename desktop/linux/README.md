# Relay Desktop (Linux / Ubuntu 24.04)

Нативный, лёгкий и быстрый десктопный клиент для мессенджера **Relay** под **Ubuntu 24.04 LTS** с поддержкой **Wayland** и **X11**.

Клиент напрямую переиспользует существующее Rust-ядро (`../../relay-core`) без изменения Android-приложения и точно воспроизводит визуальную систему Android-версии (цвета Light / Dark / AMOLED, радиусы, аватарки, пузыри сообщений, статусы доставки и диагностику сети).

## Почему Slint

- **Минимум ОЗУ (~15–30 МБ)** и мгновенный запуск без Chromium / Electron / GC.
- **60–144 FPS** за счёт декларативного UI и рендеринга `femtovg` (OpenGL/EGL) с программным fallback (`renderer-software`).
- **Wayland и X11** из коробки через `winit`.
- **Чисто-Rust интеграции с ОС** через `zbus` (D-Bus): трей (`ksni` StatusNotifierItem), уведомления (`notify-rust`), хранилище ключей (`oo7` Secret Service), диалоги файлов (`rfd` XDG Portal).

## Системные зависимости (Ubuntu 24.04)

```bash
sudo apt update
sudo apt install -y \
  build-essential \
  pkg-config \
  libssl-dev \
  libdbus-1-dev \
  libwayland-dev \
  libxkbcommon-dev \
  libxkbcommon-x11-dev \
  libxcb1-dev \
  libxcb-shape0-dev \
  libxcb-xfixes0-dev \
  libx11-dev \
  libfontconfig1-dev \
  libfreetype6-dev \
  libgl1-mesa-dev \
  gnome-keyring \
  xdg-desktop-portal \
  xdg-desktop-portal-gtk
```

> Примечание: благодаря pure-Rust бэкендам (`zbus` и runtime `dlopen`), базовая сборка проходит и без большинства `-dev` пакетов, но для полноценной работы Wayland/X11, шрифтов и порталов рекомендуется установить список выше.

## Сборка и запуск

```bash
cd desktop/linux

# Проверка без полной оптимизации
cargo check

# Релизная сборка
cargo build --release

# Запуск
./target/release/relay-desktop
```

## Интеграция в меню приложений Ubuntu (`.desktop`)

```bash
install -Dm755 target/release/relay-desktop ~/.local/bin/relay-desktop
install -Dm644 assets/relay.svg ~/.local/share/icons/hicolor/scalable/apps/relay.svg
install -Dm644 assets/dev.relay.desktop.desktop ~/.local/share/applications/dev.relay.desktop.desktop
update-desktop-database ~/.local/share/applications 2>/dev/null || true
```

## Горячие клавиши

- `Ctrl+K` / `Ctrl+F` — фокус на поиск чатов
- `Enter` — отправить сообщение
- `Shift+Enter` — новая строка
- `Esc` — закрыть модальное окно или текущий чат

## Данные и безопасность

- **База сообщений (SQLCipher):** `~/.local/share/relay/relay.db`
- **Медиафайлы:** `~/.local/share/relay/media/` (стриминговая отправка чанками по 32 КиБ с диска, лимит 64 МБ)
- **Настройки интерфейса:** `~/.config/relay/settings.json`
- **Мастер-ключ (32 байта):** хранится в **GNOME Keyring (Secret Service)**. Если служба недоступна, создаётся зашифрованный fallback-файл (`0600`, ChaCha20-Poly1305) в `~/.local/share/relay/.master.key.enc`.

## Транспорт и дальнейшее развитие

Сейчас реализован **LAN P2P/TCP транспорт** (совместимый по кадрированию `[u32 BE len][RF/RLY1]` с `WifiDirectTransport` из Android, порт `47471`) с автоматическим UDP-обнаружением узлов в локальной сети (порт `47472`).

Запланировано для следующих версий:
- **Bluetooth LE (BlueZ / `bluer`)** для прямого обмена с телефонами Android рядом без Wi-Fi/LAN.
- **Wi-Fi Direct (`wpa_supplicant` / NetworkManager D-Bus)**.
- **Распознавание QR с камеры** (`v4l2`/PipeWire) и drag-and-drop файлов напрямую через расширенные события winit.
