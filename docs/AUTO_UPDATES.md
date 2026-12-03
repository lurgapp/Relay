# Обновления и release-инфраструктура

## Поток

```
Android → GET https://relay.lurg.pro/update.json
        → versionCode > BuildConfig.VERSION_CODE
        → GET APK URL (immutable /download/relay-<code>-<sha>.apk)
        → SHA-256 == manifest
        → FileProvider → system Package Installer
```

Манифест не кэшируется. APK с хэшем в имени неизменяем: новый билд получает
новое имя. `relay-latest.apk` — удобный алиас, сайт и GitHub Release содержат
один и тот же файл.

## Push

`relay-update-push` — маленький Node SSE-сервис. Он следит за
`/srv/releases/relay-update.json` и отправляет событие `release` каждому
подключённому клиенту.

`MeshForegroundService` держит SSE-соединение и показывает системное
уведомление, когда `version_code` становится больше установленного. Если
процесс усыплён, `UpdateWorker` проверяет манифест каждые 6 часов. Это
сознательный отказ от Firebase: никакой аккаунт и Google-зависимость не нужны,
но «доставка» работает только пока устройство в сети и приложение не
force-stopped.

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
