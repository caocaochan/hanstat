package io.github.caocaochan.hanstat

import android.media.AudioFormat
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import java.io.File
import java.nio.ByteOrder
import java.nio.ShortBuffer
import kotlin.math.abs

/** Quieter than this is silence, as on desktop (`VOICE_SILENCE`, about -46 dBFS). */
private const val VoiceSilence = 0.005f * 32768f

/**
 * Decodes the audio track of [extractor] to 16-bit samples from [fromUs] on. [onSamples] gets each
 * block with its time in µs, the sample rate and the channel count, and returns false to stop.
 * False if there is no audio track or it decodes to something else.
 */
internal fun decodePcm16(
    extractor: MediaExtractor,
    fromUs: Long = 0L,
    onSamples: (samples: ShortBuffer, timeUs: Long, rate: Int, channels: Int) -> Boolean,
): Boolean {
    val track = (0 until extractor.trackCount).firstOrNull {
        extractor.getTrackFormat(it).getString(MediaFormat.KEY_MIME)?.startsWith("audio/") == true
    } ?: return false
    val format = extractor.getTrackFormat(track)
    extractor.selectTrack(track)
    if (fromUs > 0L) extractor.seekTo(fromUs, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
    fun MediaFormat.int(key: String, fallback: Int) = if (containsKey(key)) getInteger(key) else fallback
    var rate = format.int(MediaFormat.KEY_SAMPLE_RATE, 24_000)
    var channels = format.int(MediaFormat.KEY_CHANNEL_COUNT, 1)
    val codec = MediaCodec.createDecoderByType(format.getString(MediaFormat.KEY_MIME)!!)
    try {
        codec.configure(format, null, null, 0)
        codec.start()
        val info = MediaCodec.BufferInfo()
        var inputDone = false
        // A decoder that gives nothing for this many turns (some 10 s) is stuck.
        var idle = 0
        while (idle < 1_000) {
            idle++
            if (!inputDone) {
                val index = codec.dequeueInputBuffer(5_000L)
                if (index >= 0) {
                    val read = codec.getInputBuffer(index)?.let { extractor.readSampleData(it, 0) } ?: -1
                    if (read < 0) {
                        codec.queueInputBuffer(index, 0, 0, 0L, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                        inputDone = true
                    } else {
                        codec.queueInputBuffer(index, 0, read, extractor.sampleTime, 0)
                        extractor.advance()
                    }
                }
            }
            val index = codec.dequeueOutputBuffer(info, 5_000L)
            if (index == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                val out = codec.outputFormat
                rate = out.int(MediaFormat.KEY_SAMPLE_RATE, rate)
                channels = out.int(MediaFormat.KEY_CHANNEL_COUNT, channels)
                if (out.int(MediaFormat.KEY_PCM_ENCODING, AudioFormat.ENCODING_PCM_16BIT) != AudioFormat.ENCODING_PCM_16BIT) {
                    return false
                }
            }
            if (index < 0) continue
            idle = 0
            val buffer = codec.getOutputBuffer(index)
            var more = true
            if (buffer != null && info.size > 0) {
                buffer.position(info.offset)
                buffer.limit(info.offset + info.size)
                val samples = buffer.order(ByteOrder.LITTLE_ENDIAN).asShortBuffer()
                more = onSamples(samples, info.presentationTimeUs, rate.coerceAtLeast(1), channels.coerceAtLeast(1))
            }
            codec.releaseOutputBuffer(index, false)
            if (!more || info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) return true
        }
        return false
    } finally {
        runCatching { codec.stop() }
        codec.release()
    }
}

/**
 * Where the voice is in [file] between [fromMs] and [toMs] (the end if null): after the silence
 * before it and before the silence after it. Null if the file can't be decoded or is all silent.
 */
internal fun voicedRangeMs(file: File, fromMs: Long = 0L, toMs: Long? = null): LongRange? = runCatching {
    val extractor = MediaExtractor()
    try {
        extractor.setDataSource(file.path)
        val fromUs = fromMs * 1_000L
        val toUs = toMs?.let { it * 1_000L } ?: Long.MAX_VALUE
        var first = -1L
        var last = -1L
        val decoded = decodePcm16(extractor, fromUs) { samples, timeUs, rate, channels ->
            val start = samples.position()
            for (i in start until samples.limit()) {
                if (abs(samples.get(i).toInt()) <= VoiceSilence) continue
                val at = timeUs + (i - start) / channels * 1_000_000L / rate
                if (at < fromUs) continue
                if (at >= toUs) break
                if (first < 0L) first = at
                last = at
            }
            timeUs < toUs
        }
        if (decoded && last > first) first / 1_000L..last / 1_000L else null
    } finally {
        extractor.release()
    }
}.getOrNull()
