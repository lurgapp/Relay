# Relay Desktop for Windows 10/11

Нативный десктопный клиент мессенджера **Relay** для Windows 10/11 (x64) на базе Rust + Slint и общего ядра `relay-core`. Дизайн и функциональность полностью повторяют `desktop/linux/` и Android-приложение: «Локальный эфир», E2EE (`Noise XX` / Sender Keys), передача и просмотр фото/видео, 3 темы (`Light`, `Dark`, `AMOLED`), системный трей, Toast-уведомления и хранение ключей в Windows Credential Manager.

## Структура

- `Cargo.toml`, `build.rs` — сборка `relay.exe`, вшивание иконки `assets/relay.ico` и метаданных (`winresource`).
- `assets/relay.svg`, `assets/relay.ico`, `assets/relay.png` — мульти-размерная иконка (16, 32, 48, 64, 256 px).
- `ui/` — декларативный интерфейс на Slint 1.9.2 (`theme.slint`, `chat_pane.slint`, `chat_composer.slint`, `media_viewer.slint`, `modals.slint` и др.).
- `src/` — backend, LAN TCP/UDP транспорт (`47471/TCP`, `47472/UDP`), Windows-адаптеры:
  - `keyring.rs` — Windows Credential Manager (`keyring` v3) + fallback `ChaCha20-Poly1305` в `%LOCALAPPDATA%\Relay\`.
  - `config.rs` — `%LOCALAPPDATA%\Relay\` (БД, медиа, логи) и `%APPDATA%\Relay\settings.json`.
  - `service/tray.rs` — нативный трей (`tray-icon` / `Shell_NotifyIconW`).
  - `service/notifications.rs` — Windows Toast уведомления (`winrt-notification`).
  - `service/files.rs` — нативные диалоги `rfd` и открытие файлов через `ShellExecuteW` (`open`).
  - `service/video_player.rs` — встроенное воспроизведение видео через `ffmpeg`/`ffprobe`/`ffplay` (без всплывающих консольных окон, `CREATE_NO_WINDOW`).
  - `transport/discovery.rs` — `SO_REUSEADDR` и рассылка UDP broadcast на все активные IPv4-интерфейсы (`if-addrs`).
- `installer/relay.iss` — скрипт установщика Inno Setup 6 (RU/EN, per-user / all-users, автозапуск, правила брандмауэра, интерактивное удаление данных).
- `installer/build-windows.ps1` — автоматическая упаковка `Relay-Portable-<version>-x64.zip`, `Relay-Setup-<version>-x64.exe` и `SHA256SUMS.txt`.

## Требования для сборки на Windows 10/11

1. **Rust (stable, MSVC):** [rustup.rs](https://rustup.rs/) + **Visual Studio Build Tools** с компонентом *Desktop development with C++* (Windows SDK + MSVC).
2. **Inno Setup 6** (для сборки установщика):
   ```powershell
   choco install innosetup -y
   ```
   или скачать с [jrsoftware.org](https://jrsoftware.org/isdl.php).
3. *(Опционально для встроенного видеоплеера во время работы приложения)* **FFmpeg** (`ffmpeg`, `ffprobe`, `ffplay` в `PATH`). Без него видео всё равно открывается системным плеером Windows.

## Локальная сборка

### Только бинарник (`relay.exe`)
```powershell
cd desktop\windows
cargo build --release
```
Готовый файл: `desktop\windows\target\release\relay.exe`.

### Инсталлятор + Portable ZIP
```powershell
powershell -ExecutionPolicy Bypass -File desktop\windows\installer\build-windows.ps1
```
Результаты появятся в `desktop\windows\dist\`:
- `Relay-Setup-<version>-x64.exe`
- `Relay-Portable-<version>-x64.zip`
- `SHA256SUMS.txt`

### Только инсталлятор (если `relay.exe` уже собран)
```powershell
iscc /DMyAppVersion=1.9.5 desktop\windows\installer\relay.iss
```

## Автоматическая сборка в GitHub Actions

Workflow: [`.github/workflows/relay-desktop-windows.yml`](../../.github/workflows/relay-desktop-windows.yml)

- Запускается на `windows-latest` при:
  - ручном запуске (`workflow_dispatch`),
  - пуше тегов `windows-v*`, `desktop-windows-v*`, `v*`,
  - изменениях в `desktop/windows/**` или `relay-core/**`.
- Собирает `relay.exe` (`x86_64-pc-windows-msvc`), упаковывает `Relay-Setup-<version>-x64.exe` и `Relay-Portable-<version>-x64.zip`.
- Публикует оба файла и `SHA256SUMS.txt` как GitHub Actions Artifacts (а при запуске по тегу автоматически прикрепляет к GitHub Release).

Чтобы скачать готовый `.exe` без локальной Windows-машины:
1. Откройте вкладку **Actions → Relay Desktop Windows** на GitHub.
2. Запустите workflow (`Run workflow`) или выберите последний успешный запуск.
3. Скачайте артефакт `Relay-Setup-<version>-x64` или `Relay-Portable-<version>-x64`.

## Настройка Windows Defender Firewall вручную

При установке с правами администратора инсталлятор сам предлагает добавить правила брандмауэра. Для **per-user** установки без прав администратора или portable-версии выполните в PowerShell **от имени администратора**:

```powershell
$exe = "$env:LOCALAPPDATA\Programs\Relay\relay.exe"  # или путь к portable relay.exe

netsh advfirewall firewall add rule name="Relay Mesh (TCP-In)"  dir=in  action=allow protocol=TCP localport=47471 program="$exe" enable=yes
netsh advfirewall firewall add rule name="Relay Mesh (TCP-Out)" dir=out action=allow protocol=TCP                 program="$exe" enable=yes
netsh advfirewall firewall add rule name="Relay Mesh (UDP-In)"  dir=in  action=allow protocol=UDP localport=47472 program="$exe" enable=yes
netsh advfirewall firewall add rule name="Relay Mesh (UDP-Out)" dir=out action=allow protocol=UDP                 program="$exe" enable=yes
```

Удалить правила:
```powershell
netsh advfirewall firewall delete rule name="Relay Mesh (TCP-In)"
netsh advfirewall firewall delete rule name="Relay Mesh (TCP-Out)"
netsh advfirewall firewall delete rule name="Relay Mesh (UDP-In)"
netsh advfirewall firewall delete rule name="Relay Mesh (UDP-Out)"
```

## Известные ограничения

- **SmartScreen / подпись кода:** без EV/OV-сертификата подписи Windows SmartScreen может показать предупреждение «Неизвестный издатель» при первом запуске `relay.exe` или `Relay-Setup.exe`.
- **Автообновления:** реализована только проверка наличия новой версии и переход на страницу GitHub Releases (автоматической тихой установки обновлений пока нет).
- **Bluetooth LE / Wi-Fi Direct:** на Windows используется LAN TCP/UDP (`47471/TCP` + `47472/UDP`). Нативный транспорт WinRT BLE GATT и Wi-Fi Direct пока не реализован; Android-устройства обнаруживаются в общей Wi-Fi/локальной сети.
- **Встроенный видеоплеер:** требует `ffmpeg`/`ffprobe`/`ffplay` в `PATH` (без них видео открывается через стандартный плеер Windows).
