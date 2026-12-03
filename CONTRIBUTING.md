# Contributing

Спасибо, что хотите помочь Relay.

## Перед PR

1. Для изменений протокола сначала откройте issue: совместимость важнее
   локальной оптимизации.
2. Rust: `cd relay-core && cargo fmt --all && cargo test`.
3. Android: `cd relay-android && ./gradlew :app:testDebugUnitTest :app:assembleDebug`.
4. Не коммитьте ключи, keystore, `local.properties`, `target/`, `build/` и
   пользовательские базы.

## Стиль

- Rust — `cargo fmt`, без паник на недоверенном вводе.
- Kotlin — официальный стиль Kotlin, Compose без блокирующих вызовов на main.
- UI — сдержанный Telegram/Apple-подход: меньше декора, больше читаемости.
- Комментарии — только там, где объясняют неочевидное решение.

## Коммиты

Короткое императивное сообщение, например:
`core: reject expired relay packets before decryption`.
