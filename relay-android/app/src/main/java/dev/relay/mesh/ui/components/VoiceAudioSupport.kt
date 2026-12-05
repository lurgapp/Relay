package dev.relay.mesh.ui.components

import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File
import java.nio.ByteOrder
import java.util.concurrent.ConcurrentHashMap
import kotlin.math.abs

internal object VoicePlaybackHub {
    private var activeId: String? = null
    private var onPauseActive: (() -> Unit)? = null

    fun claim(id: String, pauseCallback: () -> Unit) {
        if (activeId != null && activeId != id) {
            onPauseActive?.invoke()
        }
        activeId = id
        onPauseActive = pauseCallback
    }

    fun release(id: String) {
        if (activeId == id) {
            activeId = null
            onPauseActive = null
        }
    }
}

internal object VoiceWaveformCache {
    private val cache = ConcurrentHashMap<String, Pair<Long, FloatArray>>()

    suspend fun getOrExtract(path: String, seed: String): Pair<FloatArray, Long> = withContext(Dispatchers.IO) {
        val file = File(path)
        if (!file.exists() || file.length() <= 0L) {
            return@withContext fallbackWaveform(seed) to 0L
        }
        cache[path]?.let { (dur, bars) -> return@withContext bars to dur }
        val extracted = runCatching { decodePeaks(path) }.getOrNull()
        if (extracted != null) {
            cache[path] = extracted.second to extracted.first
            return@withContext extracted
        }
        fallbackWaveform(seed) to 0L
    }

    private fun decodePeaks(path: String): Pair<FloatArray, Long>? {
        val extractor = MediaExtractor()
        try {
            extractor.setDataSource(path)
            var audioTrack = -1
            var format: MediaFormat? = null
            for (i in 0 until extractor.trackCount) {
                val trackFormat = extractor.getTrackFormat(i)
                val mime = trackFormat.getString(MediaFormat.KEY_MIME).orEmpty()
                if (mime.startsWith("audio/")) {
                    audioTrack = i
                    format = trackFormat
                    break
                }
            }
            if (audioTrack < 0 || format == null) return null
            extractor.selectTrack(audioTrack)
            val durationUs = if (format.containsKey(MediaFormat.KEY_DURATION)) {
                format.getLong(MediaFormat.KEY_DURATION)
            } else 0L
            val mime = format.getString(MediaFormat.KEY_MIME) ?: return null
            val codec = MediaCodec.createDecoderByType(mime)
            val rawSamples = ArrayList<Float>(512)
            try {
                codec.configure(format, null, null, 0)
                codec.start()
                val info = MediaCodec.BufferInfo()
                var sawInputEos = false
                var sawOutputEos = false
                var peak = 0f
                var samplesInWindow = 0
                val windowSize = 320 // ~20ms at 16kHz
                while (!sawOutputEos) {
                    if (!sawInputEos) {
                        val inIdx = codec.dequeueInputBuffer(5_000)
                        if (inIdx >= 0) {
                            val buf = codec.getInputBuffer(inIdx)
                            val sampleSize = if (buf != null) extractor.readSampleData(buf, 0) else -1
                            if (sampleSize < 0) {
                                codec.queueInputBuffer(inIdx, 0, 0, 0L, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                                sawInputEos = true
                            } else {
                                codec.queueInputBuffer(inIdx, 0, sampleSize, extractor.sampleTime, 0)
                                extractor.advance()
                            }
                        }
                    }
                    val outIdx = codec.dequeueOutputBuffer(info, 5_000)
                    if (outIdx >= 0) {
                        val outBuf = codec.getOutputBuffer(outIdx)
                        if (info.size > 0 && outBuf != null) {
                            outBuf.position(info.offset)
                            outBuf.limit(info.offset + info.size)
                            val shorts = outBuf.order(ByteOrder.LITTLE_ENDIAN).asShortBuffer()
                            while (shorts.hasRemaining()) {
                                val amp = abs(shorts.get() / 32768f)
                                if (amp > peak) peak = amp
                                samplesInWindow++
                                if (samplesInWindow >= windowSize) {
                                    rawSamples.add(peak)
                                    peak = 0f
                                    samplesInWindow = 0
                                }
                            }
                        }
                        codec.releaseOutputBuffer(outIdx, false)
                        if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) {
                            sawOutputEos = true
                        }
                    }
                }
                if (samplesInWindow > 0) rawSamples.add(peak)
            } finally {
                runCatching { codec.stop() }
                runCatching { codec.release() }
            }
            if (rawSamples.isEmpty()) return null
            val targetBars = 40
            val maxPeak = (rawSamples.maxOrNull() ?: 1f).coerceAtLeast(0.08f)
            val bars = FloatArray(targetBars) { idx ->
                val start = idx * rawSamples.size / targetBars
                val end = ((idx + 1) * rawSamples.size / targetBars).coerceAtLeast(start + 1).coerceAtMost(rawSamples.size)
                var bucketMax = 0f
                for (j in start until end) {
                    if (rawSamples[j] > bucketMax) bucketMax = rawSamples[j]
                }
                ((bucketMax / maxPeak) * 0.92f + 0.08f).coerceIn(0.08f, 1f)
            }
            return bars to (durationUs / 1_000L)
        } finally {
            runCatching { extractor.release() }
        }
    }
}

internal fun fallbackWaveform(seed: String): FloatArray {
    var state = seed.hashCode().toLong() or 1L
    return FloatArray(40) {
        state = state * 6364136223846793005L + 1442695040888963407L
        val raw = ((state ushr 33) and 0xffff).toFloat() / 65535f
        (0.18f + abs(raw - 0.5f) * 1.45f).coerceIn(0.12f, 0.95f)
    }
}
