# relay-update-push

Минимальный SSE-сервис, который сообщает уже запущенным Android-клиентам о
публикации новой версии. Он не принимает сообщения и не имеет пользовательских
данных: только читает `/srv/releases/relay-update.json` и отдаёт `text/event-stream`.

```bash
docker build -t relay-update-push:1.0.0 .
docker compose up -d
curl http://127.0.0.1:8080/health
```

Nginx проксирует `https://relay.lurg.pro/events` на этот контейнер. Приложение
держит SSE в foreground service; WorkManager проверяет манифест как fallback.
