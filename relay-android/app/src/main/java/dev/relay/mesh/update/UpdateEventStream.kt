package dev.relay.mesh.update

import android.content.Context
import dev.relay.mesh.BuildConfig
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withContext
import java.net.HttpURLConnection
import java.net.URL

/**
 * SSE fallback for push-less Android. The foreground mesh service keeps this
 * stream open while it is alive; WorkManager remains the fallback when the OS
 * freezes the service.
 */
object UpdateEventStream {
    suspend fun run(context: Context) {
        if (!UpdateNotifications.enabled(context)) return
        var backoff = 30_000L
        while (kotlinx.coroutines.currentCoroutineContext().isActive && UpdateNotifications.enabled(context)) {
            var clean = false
            try {
                val manifest = connectAndRead(context)
                if (manifest != null && manifest.versionCode > BuildConfig.VERSION_CODE) {
                    UpdateNotifications.notifyAvailable(context, manifest)
                }
                clean = true
                backoff = 60_000L
            } catch (_: Exception) {
                backoff = (backoff * 2).coerceAtMost(900_000L)
            }
            delay(if (clean) 60_000L else backoff)
        }
    }

    private suspend fun connectAndRead(context: Context): UpdateManifest? = withContext(Dispatchers.IO) {
        val eventsUrl = BuildConfig.UPDATE_MANIFEST_URL.removeSuffix("/update.json") + "/events"
        val connection = (URL(eventsUrl).openConnection() as HttpURLConnection).apply {
            connectTimeout = 20_000
            readTimeout = 90_000
            requestMethod = "GET"
            setRequestProperty("Accept", "text/event-stream")
            setRequestProperty("Cache-Control", "no-cache")
            setRequestProperty("User-Agent", "Relay/${BuildConfig.VERSION_NAME} (Android)")
        }
        try {
            if (connection.responseCode != HttpURLConnection.HTTP_OK) return@withContext null
            var data = StringBuilder()
            // readLine() blocks on the IO dispatcher, so the SSE socket does not
            // spin a 100 ms polling loop while it waits for the next release.
            val reader = connection.inputStream.bufferedReader()
            while (true) {
                val line = reader.readLine() ?: break
                if (line.isEmpty()) {
                    if (data.isNotEmpty()) {
                        val manifest = runCatching {
                            UpdateManifest.parse(data.toString()).also {
                                UpdateVerifier.verifyManifest(it)
                            }
                        }.getOrNull()
                        if (manifest != null && manifest.versionCode > BuildConfig.VERSION_CODE) {
                            return@withContext manifest
                        }
                        data = StringBuilder()
                    }
                } else if (line.startsWith("data:")) {
                    data.append(line.removePrefix("data:").trim())
                }
            }
            null
        } finally {
            connection.disconnect()
        }
    }
}
