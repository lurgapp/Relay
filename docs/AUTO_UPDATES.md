# Обновления и release-инфраструктура

## Поток

```
Android (по нажатию кнопки) → GET https://relay.lurg.pro/update.json
        → versionCode > BuildConfig.VERSION_CODE
        → GET APK URL (immutable /download/relay-<code>-<sha>.apk)
        → Ed25519(manifest) == RELEASE_VERIFY_KEY_ED25519
        → SHA-256 == manifest
        → FileProvider → system Package Installer
```

Манифест не кэшируется. APK с хэшем в имени неизменяем: новый билд получает
новое имя. `relay-latest.apk` — удобный алиас, сайт и GitHub Release содержат
один и тот же файл.

## Ручная проверка и приватность

Фоновых соединений с `relay.lurg.pro` по умолчанию **нет**: SSE-поток и
`UpdateWorker` включаются только если пользователь явно включил переключатель
«Фоновая проверка обновлений» в Настройках. Основной сценарий — кнопка
«Проверить» в Настройках: приложение не раскрывает IP-адрес без явного действия.

## Подпись манифеста (Supply Chain)

`update.json` содержит поле `signature_ed25519` (hex, 64 байта) — подпись
Ed25519 над каноническим представлением манифеста
(`relay-update-manifest-v1` + length-prefixed поля: platform, package_name,
version_code, version_name, title, apk_url, sha256, size_bytes,
minimum_supported_version_code, mandatory, github_url, released_at, changelog).

Клиент проверяет подпись публичным ключом `RELEASE_VERIFY_KEY_ED25519`
(`UpdateVerifier.kt`) **до** скачивания и повторно сверяет SHA-256 файла после
загрузки. Любое несовпадение → `SecurityException`, обновление отклоняется.
Приватный ключ Ed25519 хранится в `/opt/lurg/secrets/relay-release/release-signing-ed25519.pem`
(и у сборщика, вне git) и передаётся в `scripts/publish-release.sh` через
`RELAY_RELEASE_SIGNING_KEY`.

## Публикация

Скрипт `scripts/publish-release.sh <apk>`:

1. проверяет подпись и `versionCode`;
2. кладёт неизменяемый APK и `relay-latest.apk` в `/srv/releases`;
3. обновляет `relay-update.json`;
4. обновляет сайт и проверяет SHA по HTTPS;
5. SSE-сервис автоматически рассылает событие;
6. напоминает команду `gh release create` для GitHub.

Keystore и `keystore.properties` не входят в git. Они лежат в
`/opt/lurg/secrets/relay-release/` на production-хосте и в приватном каталоге
сборщика.
