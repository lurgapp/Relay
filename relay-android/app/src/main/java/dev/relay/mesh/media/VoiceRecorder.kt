package dev.relay.mesh.media

import android.content.Context
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.MediaMuxer
import android.media.MediaRecorder
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull
import java.io.File
import java.nio.ByteBuffer
import java.util.UUID
import kotlin.math.sqrt

/**
 * 16 kbps AAC-LC voice notes using AudioRecord + MediaCodec + MediaMuxer.
 * Unlike MediaRecorder, this path exposes the PCM stream for a truthful live
 * waveform and lets us cap the encoder at 16 kbit/s.
 */
class VoiceRecorder(private val context: Context) {
    companion object {
        private const val SAMPLE_RATE = 16_000
        private const val BITRATE = 16_000
        private const val MAX_DURATION_MS = 180_000L
        private const val CHANNEL_COUNT = 1
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var job: Job? = null
    @Volatile private var running = false
    private var target: File? = null
    private var startedAt = 0L

    private val _active = MutableStateFlow(false)
    val active: StateFlow<Boolean> = _active.asStateFlow()
    private val _waveform = MutableSharedFlow<FloatArray>(extraBufferCapacity = 48)
    val waveform: SharedFlow<FloatArray> = _waveform.asSharedFlow()
    private val _elapsedMs = MutableStateFlow(0L)
    val elapsedMs: StateFlow<Long> = _elapsedMs.asStateFlow()

    fun start(): Boolean {
        if (_active.value) return true
        val minBuffer = AudioRecord.getMinBufferSize(
            SAMPLE_RATE,
            AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT,
        )
        if (minBuffer <= 0) return false
        val bufferBytes = maxOf(minBuffer, SAMPLE_RATE / 5 * 2)
        val record = runCatching {
            AudioRecord.Builder()
                .setAudioSource(MediaRecorder.AudioSource.MIC)
                .setAudioFormat(
                    AudioFormat.Builder()
                        .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                        .setSampleRate(SAMPLE_RATE)
                        .setChannelMask(AudioFormat.CHANNEL_IN_MONO)
                        .build(),
                )
                .setBufferSizeInBytes(bufferBytes)
                .build()
        }.getOrNull() ?: return false
        if (record.state != AudioRecord.STATE_INITIALIZED) {
            runCatching { record.release() }
            return false
        }

        val codec = runCatching {
            MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_AUDIO_AAC)
        }.getOrNull() ?: run {
            runCatching { record.release() }
            return false
        }
        val format = MediaFormat.createAudioFormat(
            MediaFormat.MIMETYPE_AUDIO_AAC,
            SAMPLE_RATE,
            CHANNEL_COUNT,
        ).apply {
            setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC)
            setInteger(MediaFormat.KEY_BIT_RATE, BITRATE)
            setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 16 * 1024)
        }
        val muxerFile = File(context.cacheDir, "relay_voice_${UUID.randomUUID()}.m4a")
        val muxer = runCatching {
            MediaMuxer(muxerFile.absolutePath, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
        }.getOrNull() ?: run {
            runCatching { codec.release() }
            runCatching { record.release() }
            return false
        }
        val configured = runCatching {
            codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            codec.start()
            record.startRecording()
        }.isSuccess
        if (!configured) {
            runCatching { record.release() }
            runCatching { codec.release() }
            runCatching { muxer.release() }
            muxerFile.delete()
            return false
        }

        target = muxerFile
        startedAt = System.currentTimeMillis()
        running = true
        _active.value = true
        _elapsedMs.value = 0L
        job = scope.launch { encodeLoop(record, codec, muxer) }
        return true
    }

    private fun encodeLoop(record: AudioRecord, codec: MediaCodec, muxer: MediaMuxer) {
        val pcm = ShortArray(SAMPLE_RATE / 50) // 20 ms
        var totalSamples = 0L
        var trackIndex = -1
        var muxerStarted = false
        val info = MediaCodec.BufferInfo()
        try {
            while (running && System.currentTimeMillis() - startedAt < MAX_DURATION_MS) {
                val read = record.read(pcm, 0, pcm.size)
                if (read <= 0) continue
                totalSamples += read
                _elapsedMs.value = System.currentTimeMillis() - startedAt
                emitWaveform(pcm, read)
                val ptsUs = totalSamples * 1_000_000L / SAMPLE_RATE
                var queued = false
                while (!queued && running) {
                    val index = codec.dequeueInputBuffer(5_000)
                    if (index >= 0) {
                        val input = codec.getInputBuffer(index) ?: break
                        input.clear()
                        input.asShortBuffer().put(pcm, 0, read)
                        input.position(0)
                        input.limit(read * 2)
                        codec.queueInputBuffer(index, 0, read * 2, ptsUs, 0)
                        queued = true
                    } else {
                        val res = drain(codec, muxer, info, trackIndex, muxerStarted, false)
                        trackIndex = res.track
                        muxerStarted = res.started
                    }
                }
                val res = drain(codec, muxer, info, trackIndex, muxerStarted, false)
                trackIndex = res.track
                muxerStarted = res.started
            }
            runCatching { record.stop() }
            val eosIdx = codec.dequeueInputBuffer(10_000)
            if (eosIdx >= 0) {
                val ptsUs = totalSamples * 1_000_000L / SAMPLE_RATE
                codec.queueInputBuffer(eosIdx, 0, 0, ptsUs, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
            }
            for (attempt in 0 until 20) {
                val res = drain(codec, muxer, info, trackIndex, muxerStarted, true)
                trackIndex = res.track
                muxerStarted = res.started
                if (res.eos) break
            }
        } catch (_: Exception) {
            // A truncated note is deleted by stop()/cancel().
        } finally {
            runCatching { if (running) record.stop() }
            runCatching { record.release() }
            runCatching { codec.stop() }
            runCatching { codec.release() }
            if (muxerStarted && trackIndex >= 0) {
                runCatching { muxer.stop() }
            }
            runCatching { muxer.release() }
        }
    }

    private data class DrainResult(val track: Int, val started: Boolean, val eos: Boolean)

    private fun drain(
        codec: MediaCodec,
        muxer: MediaMuxer,
        info: MediaCodec.BufferInfo,
        currentTrack: Int,
        currentStarted: Boolean,
        endOfStream: Boolean,
    ): DrainResult {
        var track = currentTrack
        var started = currentStarted
        var eos = false
        while (true) {
            when (val index = codec.dequeueOutputBuffer(info, if (endOfStream) 10_000 else 0)) {
                MediaCodec.INFO_TRY_AGAIN_LATER -> break
                MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {
                    if (!started) {
                        track = muxer.addTrack(codec.outputFormat)
                        muxer.start()
                        started = true
                    }
                }
                else -> {
                    if (index >= 0) {
                        val buffer: ByteBuffer? = codec.getOutputBuffer(index)
                        val isConfig = (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0
                        if (info.size > 0 && !isConfig && started && track >= 0 && buffer != null) {
                            buffer.position(info.offset)
                            buffer.limit(info.offset + info.size)
                            runCatching { muxer.writeSampleData(track, buffer, info) }
                        }
                        codec.releaseOutputBuffer(index, false)
                        if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) {
                            eos = true
                            break
                        }
                    }
                }
            }
        }
        return DrainResult(track, started, eos)
    }

    private fun emitWaveform(pcm: ShortArray, count: Int) {
        if (count <= 0) return
        var sum = 0.0
        val bars = FloatArray(24)
        val bucket = (count / bars.size).coerceAtLeast(1)
        for (i in 0 until count) {
            val sample = pcm[i] / 32768f
            sum += sample * sample
            if (i / bucket < bars.size) {
                bars[i / bucket] = maxOf(bars[i / bucket], kotlin.math.abs(sample))
            }
        }
        val rms = sqrt(sum / count).toFloat()
        if (rms < 0.004f) bars.fill(0.04f)
        _waveform.tryEmit(bars)
    }

    /**
     * Stops and finalizes on the calling thread. Recording jobs are short and
     * bounded, so a 5 s join keeps the UI responsive without leaking encoders.
     */
    fun stop(): File? {
        if (!_active.value) return null
        running = false
        _active.value = false
        val current = job
        job = null
        runBlocking {
            withTimeoutOrNull(5_000) { current?.join() }
        }
        current?.cancel()
        _elapsedMs.value = 0L
        val file = target
        target = null
        return if (file != null && file.length() > 0 && System.currentTimeMillis() - startedAt >= 250L) {
            file
        } else {
            file?.delete()
            null
        }
    }

    fun cancel() {
        running = false
        _active.value = false
        val current = job
        job = null
        runBlocking {
            withTimeoutOrNull(3_000) { current?.join() }
        }
        current?.cancel()
        target?.delete()
        target = null
        _elapsedMs.value = 0L
    }

    fun tick() {
        if (_active.value) _elapsedMs.value = System.currentTimeMillis() - startedAt
    }
}
