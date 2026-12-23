package io.github.caocaochan.hanstat

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.caocaochan.hanstat.readerbridge.SpokenSentence
import io.github.caocaochan.hanstat.readerbridge.spokenFraction
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.PI
import kotlin.math.sin
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** The measurements behind turning the page while a sentence is read aloud. */
@RunWith(AndroidJUnit4::class)
class SpokenVoiceTest {
    /** A 24 kHz mono WAV, a tone from [voice] and silence elsewhere. */
    private fun wav(name: String, ms: Int, voice: IntRange?): File {
        val rate = 24_000
        val count = rate / 1_000 * ms
        val data = ByteBuffer.allocate(44 + count * 2).order(ByteOrder.LITTLE_ENDIAN)
        data.put("RIFF".toByteArray()).putInt(36 + count * 2).put("WAVEfmt ".toByteArray())
        data.putInt(16).putShort(1).putShort(1).putInt(rate).putInt(rate * 2).putShort(2).putShort(16)
        data.put("data".toByteArray()).putInt(count * 2)
        for (i in 0 until count) {
            val loud = voice != null && i / (rate / 1_000) in voice
            data.putShort(if (loud) (8_000 * sin(2 * PI * 440 * i / rate)).toInt().toShort() else 0)
        }
        val dir = InstrumentationRegistry.getInstrumentation().targetContext.cacheDir
        return File(dir, name).apply { writeBytes(data.array()) }
    }

    @Test
    fun voiceIsFoundBetweenSilences() {
        val file = wav("voice-test.wav", 2_000, 300 until 1_200)
        val silent = wav("silent-test.wav", 500, null)
        try {
            val whole = voicedRangeMs(file)!!
            assertEquals(300.0, whole.first.toDouble(), 5.0)
            assertEquals(1_200.0, whole.last.toDouble(), 5.0)
            // One clip of a longer recording.
            val part = voicedRangeMs(file, 500, 900)!!
            assertEquals(500.0, part.first.toDouble(), 5.0)
            assertEquals(900.0, part.last.toDouble(), 5.0)
            assertNull(voicedRangeMs(silent))
        } finally {
            file.delete()
            silent.delete()
        }
    }

    /** A sentence with a clip of its own, as Azure and the system voices make them. */
    @Test
    fun voiceFractionFollowsTheClipPlayed() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val file = wav("clip-test.wav", 2_000, 400 until 1_400)
        val book = ImportedBook(File(context.cacheDir, "voice-test"), "voice.txt", ImportFormat.TXT, ImportOptions(),
            "渡口", "", BookLanguage.Simplified, 1, emptyMap())
        val config = BookAudioStore(context).loadConfig()
        try {
            val heard = runBlocking(Dispatchers.Main) {
                ReadAloudEngine.startChapter(context, book, 0,
                    listOf(SpokenSentence(0u, 0u, 4u, "一二三四", file.path)), 0, 1f)
                withTimeout(10_000) {
                    buildList {
                        while (lastOrNull() != 1f) {
                            ReadAloudEngine.voiceFraction()?.let(::add)
                            delay(50)
                        }
                    }
                }
            }
            assertEquals("starts before the voice", 0f, heard.first(), 0f)
            assertEquals("only goes forward", heard.sorted(), heard)
            // One second of voice, looked at every 50 ms or so.
            val within = heard.count { it > 0f && it < 1f }
            assertTrue("$within looks within the voice: $heard", within in 8..22)
        } finally {
            InstrumentationRegistry.getInstrumentation().runOnMainSync { ReadAloudEngine.stop() }
            BookAudioStore(context).saveConfig(config)
            file.delete()
        }
    }

    @Test
    fun spokenFractionCountsUtf16() {
        assertEquals(0.5f, spokenFraction("一二三四", 2u), 0.001f)
        // 𠮷 is two UTF-16 units; quotes take no time.
        assertEquals(0.5f, spokenFraction("“𠮷二三四”", 4u), 0.001f)
        assertEquals(1f, spokenFraction("一二", 9u), 0.001f)
    }
}
