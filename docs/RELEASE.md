# Release checklist

1. Обновить `versionCode`/`versionName` в `relay-android/app/build.gradle.kts` и `CHANGELOG.md`.
2. `cd relay-core && cargo test`
3. `ANDROID_NDK_HOME=... ./scripts/build-android.sh`
4. `cd relay-android && ./gradlew :app:assembleRelease`
5. `apksigner verify --print-certs app/build/outputs/apk/release/app-release.apk`
6. `./scripts/publish-release.sh app/build/outputs/apk/release/app-release.apk`
7. Создать GitHub Release с тем же APK и `SHA256SUMS`.
8. Проверить `https://relay.lurg.pro/update.json` и скачивание.
9. Проверить, что SSE `/events` отдаёт новый `version_code`.

Секреты:<br>
`RELAY_KEYSTORE_BASE64`, `RELAY_KEYSTORE_PASSWORD`, `RELAY_KEY_ALIAS`,
`RELAY_KEY_PASSWORD` — для CI. На сервере — `/opt/lurg/secrets/relay-release/`.
