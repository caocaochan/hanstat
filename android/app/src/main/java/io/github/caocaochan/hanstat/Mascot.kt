package io.github.caocaochan.hanstat

import android.content.Context
import android.graphics.BitmapFactory
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import java.time.LocalTime
import kotlin.math.PI
import kotlin.math.ceil
import kotlin.math.cos
import kotlin.math.roundToInt
import kotlin.math.sin

/** Logical frame size. High-resolution sheets have two source pixels per axis per unit. */
private const val W = 70
private const val H = 78
internal const val MASCOT_SCALE_MIN = 1
internal const val MASCOT_SCALE_MAX = 5
internal const val MASCOT_SCALE_DEFAULT = 2

internal fun mascotDpPerPixel(scaleStep: Int): Float = when (scaleStep.coerceIn(MASCOT_SCALE_MIN, MASCOT_SCALE_MAX)) {
    1 -> 1.0f
    2 -> 1.5f
    3 -> 2.0f
    4 -> 2.5f
    else -> 3.0f
}

private fun sourceDensity(design: Int) =
    io.github.caocaochan.hanstat.readerbridge.mascotSourceDensity(design.toUByte()).toInt()

internal fun mascotPixelScale(requested: Float, source: Int): Int =
    ceil(requested / source).toInt().coerceAtLeast(1) * source

@Composable
internal fun mascotSize(design: Int, scaleStep: Int): DpSize = with(LocalDensity.current) {
    val source = remember(design) { sourceDensity(design) }
    val scale = mascotPixelScale(mascotDpPerPixel(scaleStep) * density, source)
    DpSize((W * scale).toDp(), (H * scale).toDp())
}

@Composable
internal fun mascotThumbnailSize(design: Int, height: Dp): DpSize = with(LocalDensity.current) {
    val source = remember(design) { sourceDensity(design) }
    val scale = mascotPixelScale(height.toPx() / THUMB_H, source)
    DpSize((THUMB_W * scale).toDp(), (THUMB_H * scale).toDp())
}

internal data class MascotPickerSize(val frame: DpSize, val cardWidth: Dp)

/** Both 1× and 2× sheets need the same whole-pixel scale in a grid. Reserve the longest
 * label across tabs so neither the name nor the selected language changes the card size. */
@Composable
internal fun mascotPickerSize(cropped: Boolean): MascotPickerSize {
    val metrics = LocalDensity.current
    val style = MaterialTheme.typography.labelSmall
    val measurer = rememberTextMeasurer()
    return remember(metrics, style, measurer, cropped) {
        with(metrics) {
            val w = if (cropped) THUMB_W else W
            val h = if (cropped) THUMB_H else H
            val requested = if (cropped) 56.dp.toPx() / h else mascotDpPerPixel(1) * density
            val scale = mascotPixelScale(requested, source = 2)
            val frame = DpSize((w * scale).toDp(), (h * scale).toDp())
            val label = (1..MASCOT_DESIGNS).maxOf {
                measurer.measure(mascotDesignName(it), style, softWrap = false).size.width
            }.toDp()
            val padding = if (cropped) 8.dp else 28.dp
            MascotPickerSize(frame, maxOf(86.dp, maxOf(frame.width + 2.dp, label) + padding))
        }
    }
}
internal const val FRAMES = 12
private const val ROW_IDLE = 0
private const val ROW_BLINK = 1
internal const val ROW_TALK = 2
internal const val ROW_CHEER = 5
private const val ROW_FLUTE = 8
internal const val FAST_FPS = 10.0
private const val FLUTE_AFTER = 120.0
private const val FLUTE_FOR = 7.0
private const val BASE_LINES = 26

/** The desktop's designs (`MascotDesign`), with sheets `mascot_dN_day/night`. */
internal const val MASCOT_DESIGNS = 61
private fun isJapanese(design: Int) = io.github.caocaochan.hanstat.readerbridge.mascotIsJapanese(design.toUByte())
private fun isKorean(design: Int) = io.github.caocaochan.hanstat.readerbridge.mascotIsKorean(design.toUByte())
private fun isEnglish(design: Int) = io.github.caocaochan.hanstat.readerbridge.mascotIsEnglish(design.toUByte())
private fun isSpanish(design: Int) = io.github.caocaochan.hanstat.readerbridge.mascotIsSpanish(design.toUByte())
private fun isGerman(design: Int) = io.github.caocaochan.hanstat.readerbridge.mascotIsGerman(design.toUByte())
private fun isFrench(design: Int) = io.github.caocaochan.hanstat.readerbridge.mascotIsFrench(design.toUByte())
private fun isIndonesian(design: Int) = io.github.caocaochan.hanstat.readerbridge.mascotIsIndonesian(design.toUByte())
private fun isFemale(design: Int) = io.github.caocaochan.hanstat.readerbridge.mascotIsFemale(design.toUByte())
private fun isMusical(design: Int) = io.github.caocaochan.hanstat.readerbridge.mascotIsMusical(design.toUByte())

internal data class MascotLangTab(
    val tag: String,
    val name: String,
    val nativeName: String,
    val designs: List<Int>,
)

internal fun mascotLangTabs(): List<MascotLangTab> =
    io.github.caocaochan.hanstat.readerbridge.mascotLangGroups().map { g ->
        MascotLangTab(
            tag = g.tag,
            name = g.name,
            nativeName = g.nativeName,
            designs = g.designs.map { it.toInt() },
        )
    }

internal fun mascotDesignLangTag(design: Int): String =
    io.github.caocaochan.hanstat.readerbridge.mascotDesignLangTag(design.toUByte())

internal fun mascotDesignName(design: Int): String =
    io.github.caocaochan.hanstat.readerbridge.mascotDesignName(design.toUByte())

internal fun mascotPreviewGreeting(design: Int): String = lineText(design, 16)

private fun lineText(design: Int, i: Int): String =
    io.github.caocaochan.hanstat.readerbridge.mascotLineText(design.toUByte(), i.coerceAtLeast(0).toUInt())

/** Desktop thumbnail: the first idle frame, cropped to the figure. */
private const val THUMB_X = 4
private const val THUMB_Y = 5
private const val THUMB_W = 62
private const val THUMB_H = 71

private const val DAY_MINUTES = 24 * 60

/** Shared night-window check (`hanstat_reading_core::mascot::is_night`). */
internal fun isNight(start: Int, end: Int, now: LocalTime = LocalTime.now()): Boolean =
    io.github.caocaochan.hanstat.readerbridge.mascotIsNight(
        start.coerceAtLeast(0).toUShort(),
        end.coerceAtLeast(0).toUShort(),
        (now.hour * 60 + now.minute).toUShort(),
    )

/** Shared shuffle slider mapping (`hanstat_reading_core::mascot`). */
internal const val SHUFFLE_STEPS = 1 + 23 + 119
internal fun shuffleMinutes(step: Int): Int =
    io.github.caocaochan.hanstat.readerbridge.mascotShuffleMinutes(step.coerceAtLeast(0).toUInt()).toInt()
internal fun shuffleStep(minutes: Int): Int =
    io.github.caocaochan.hanstat.readerbridge.mascotShuffleStep(minutes.coerceAtLeast(0).toUInt()).toInt()
internal fun shuffleLabel(minutes: Int): String =
    io.github.caocaochan.hanstat.readerbridge.mascotShuffleLabel(minutes.coerceAtLeast(0).toUInt())

/** The mascot's settings (prefs "reader"), as the desktop's `settings.json` fields. */
internal data class MascotPrefs(
    val design: Int,
    val shuffle: Boolean,
    val every: Int,
    val nightStart: Int,
    val nightEnd: Int,
    val scaleStep: Int = MASCOT_SCALE_DEFAULT,
    val inReader: Boolean = false,
    val goalCheer: Boolean = true,
    val offsetXDp: Float = 0f,
    val offsetYDp: Float = 0f,
) {
    val hasCustomPosition: Boolean get() = offsetXDp != 0f || offsetYDp != 0f

    /** Where he stands, in tenths of the way from the upper left to the lower right corner, as the desktop has it. */
    fun positionTenths(room: Pair<Float, Float>): Pair<Int, Int> {
        fun tenths(offset: Float, room: Float) = ((1f + offset / room) * 10f).roundToInt().coerceIn(0, 10)
        return tenths(offsetXDp, room.first) to tenths(offsetYDp, room.second)
    }

    companion object {
        fun load(context: Context): MascotPrefs {
            val p = context.getSharedPreferences("reader", Context.MODE_PRIVATE)
            return MascotPrefs(
                design = p.getInt("mascot_design", 1).coerceIn(1, MASCOT_DESIGNS),
                shuffle = p.getBoolean("mascot_shuffle", false),
                every = p.getInt("mascot_shuffle_every", 0).coerceAtLeast(0),
                nightStart = p.getInt("mascot_night", 18 * 60).coerceIn(0, DAY_MINUTES - 1),
                nightEnd = p.getInt("mascot_night_end", 6 * 60).coerceIn(0, DAY_MINUTES - 1),
                scaleStep = p.getInt("mascot_scale", MASCOT_SCALE_DEFAULT).coerceIn(MASCOT_SCALE_MIN, MASCOT_SCALE_MAX),
                inReader = p.getBoolean("mascot_in_reader", false),
                goalCheer = p.getBoolean("mascot_goal_cheer", true),
                offsetXDp = p.getFloat("mascot_offset_x", 0f).coerceIn(-360f, 40f),
                offsetYDp = p.getFloat("mascot_offset_y", 0f).coerceIn(-560f, 40f),
            )
        }

        /** How far he can go to the left and up on Home, in dp; the same whichever way the phone is held. */
        fun room(context: Context, scaleStep: Int): Pair<Float, Float> {
            val screen = context.resources.configuration
            val (short, long) = screen.run { minOf(screenWidthDp, screenHeightDp) to maxOf(screenWidthDp, screenHeightDp) }
            val size = mascotDpPerPixel(scaleStep)
            // The margins, and the navigation bar.
            return (short - W * size - 24f).coerceIn(40f, 360f) to (long - H * size - 100f).coerceIn(40f, 560f)
        }

        fun offsetOf(tenths: Pair<Int, Int>, room: Pair<Float, Float>): Pair<Float, Float> =
            (tenths.first / 10f - 1f) * room.first to (tenths.second / 10f - 1f) * room.second

        fun savePosition(context: Context, offsetXDp: Float, offsetYDp: Float) {
            context.getSharedPreferences("reader", Context.MODE_PRIVATE).edit()
                .putFloat("mascot_offset_x", offsetXDp.coerceIn(-360f, 40f))
                .putFloat("mascot_offset_y", offsetYDp.coerceIn(-560f, 40f))
                .apply()
        }
    }
}

internal data class FireflySample(val normX: Float, val normY: Float, val alpha: Float, val radiusFactor: Float)

/** Computes deterministic organic night-firefly positions & glow alpha in 0..1 around the mascot. */
internal fun computeFireflySample(index: Int, tSeconds: Double): FireflySample {
    val phase = index * 1.17 + (index % 3) * 0.43
    val speedX = 0.38 + (index % 4) * 0.14
    val speedY = 0.48 + (index % 3) * 0.17
    val baseX = when (index % 11) {
        0 -> 0.12f; 1 -> 0.88f; 2 -> 0.22f; 3 -> 0.78f; 4 -> 0.48f
        5 -> 0.62f; 6 -> 0.16f; 7 -> 0.84f; 8 -> 0.34f; 9 -> 0.70f; else -> 0.52f
    }
    val baseY = when (index % 11) {
        0 -> 0.22f; 1 -> 0.28f; 2 -> 0.68f; 3 -> 0.62f; 4 -> 0.14f
        5 -> 0.44f; 6 -> 0.82f; 7 -> 0.78f; 8 -> 0.36f; 9 -> 0.18f; else -> 0.58f
    }
    val nx = (baseX + 0.11f * sin(tSeconds * speedX + phase).toFloat()).coerceIn(0.04f, 0.96f)
    val ny = (baseY + 0.10f * cos(tSeconds * speedY + phase * 1.3).toFloat()).coerceIn(0.05f, 0.92f)
    val pulse = (0.30f + 0.70f * ((sin(tSeconds * (1.55 + index * 0.27) + phase) + 1.0) * 0.5).toFloat()).coerceIn(0.14f, 1f)
    val radius = 0.72f + (index % 4) * 0.20f
    return FireflySample(nx, ny, pulse, radius)
}

internal enum class FireflyMode { Idle, Past, Scatter }

private fun DrawScope.drawNightFireflies(tSeconds: Double, mode: FireflyMode = FireflyMode.Idle) {
    val palette = arrayOf(
        Color(0xFFF9E2AF),
        Color(0xFFFFF3B0),
        Color(0xFFD9F99D),
    )
    val coreColor = Color(0xFFFFFCE6)
    val baseR = (size.minDimension * 0.020f).coerceIn(1.6.dp.toPx(), 4.2.dp.toPx())
    for (i in 0 until 11) {
        val f = computeFireflySample(i, tSeconds)
        val (nx, ny) = when (mode) {
            FireflyMode.Idle -> f.normX to f.normY
            FireflyMode.Past -> {
                val streamX = (((tSeconds * (0.22 + (i % 4) * 0.05) + i * 0.19) % 1.12) - 0.06).toFloat()
                val waveY = (f.normY + 0.06f * sin(tSeconds * 1.4 + i).toFloat()).coerceIn(0.06f, 0.90f)
                streamX.coerceIn(0.02f, 0.98f) to waveY
            }
            FireflyMode.Scatter -> {
                val dx = f.normX - 0.5f
                val dy = f.normY - 0.5f
                val burst = (0.26f + 0.14f * sin(tSeconds * 3.2 + i).toFloat())
                (f.normX + dx * burst).coerceIn(0.02f, 0.98f) to (f.normY + dy * burst).coerceIn(0.04f, 0.94f)
            }
        }
        val glowColor = palette[i % palette.size]
        val c = Offset(nx * size.width, ny * size.height)
        val r = baseR * f.radiusFactor
        drawCircle(glowColor.copy(alpha = f.alpha * 0.26f), radius = r * 2.7f, center = c)
        drawCircle(glowColor.copy(alpha = f.alpha * 0.54f), radius = r * 1.4f, center = c)
        drawCircle(coreColor.copy(alpha = f.alpha), radius = r * 0.65f, center = c)
    }
}

/** Crisp pixel-art weapon glints for non-musical designs during idle flourish (`ROW_FLUTE`). */
private fun DrawScope.drawWeaponGlints(tSeconds: Double, night: Boolean) {
    val tint = if (night) Color(0xFFE0F2FE) else Color(0xFFFFFBEB)
    val pxUnit = (size.width / W).coerceAtLeast(1.5f)
    for (i in 0 until 3) {
        val cycle = ((tSeconds * 1.15 + i * 0.37) % 1.0).toFloat()
        val pulse = sin(cycle * PI).toFloat().coerceIn(0f, 1f)
        if (pulse < 0.12f) continue
        val cx = size.width * (0.22f + i * 0.26f + 0.04f * sin(tSeconds * 2.0 + i).toFloat())
        val cy = size.height * (0.34f + (i % 2) * 0.18f - cycle * 0.08f)
        val arm = pxUnit * (1.2f + 2.4f * pulse)
        val col = tint.copy(alpha = pulse * 0.92f)
        drawLine(col, Offset(cx - arm, cy), Offset(cx + arm, cy), strokeWidth = pxUnit)
        drawLine(col, Offset(cx, cy - arm), Offset(cx, cy + arm), strokeWidth = pxUnit)
        drawRect(col, topLeft = Offset(cx - pxUnit * 0.5f, cy - pxUnit * 0.5f), size = androidx.compose.ui.geometry.Size(pxUnit, pxUnit))
    }
}

/** Celebration sparkles drifting upward during daily-goal cheer. */
private fun DrawScope.drawCheerSparks(tSeconds: Double) {
    val colors = arrayOf(Color(0xFFF9E2AF), Color(0xFF94E2D5), Color(0xFFF5C2E7), Color(0xFFFAB387))
    val pxUnit = (size.width / W).coerceAtLeast(1.5f)
    for (i in 0 until 8) {
        val cycle = ((tSeconds * 0.85 + i * 0.13) % 1.0).toFloat()
        val fade = sin(cycle * PI).toFloat().coerceIn(0f, 1f)
        val x = size.width * (0.10f + (i * 0.115f) + 0.05f * sin(tSeconds * 3.5 + i).toFloat())
        val y = size.height * (0.68f - cycle * 0.58f)
        val r = pxUnit * (0.9f + (i % 3) * 0.45f)
        val col = colors[i % colors.size].copy(alpha = fade * 0.92f)
        drawLine(col, Offset(x - r * 1.4f, y), Offset(x + r * 1.4f, y), strokeWidth = pxUnit * 0.85f)
        drawLine(col, Offset(x, y - r * 1.4f), Offset(x, y + r * 1.4f), strokeWidth = pxUnit * 0.85f)
    }
}

private val mascotRmsCache = android.util.LruCache<Int, FloatArray>(16)

/** Decodes a mascot raw audio resource into 50 Hz (20 ms) RMS buckets for real PCM lip-sync. */
internal fun decodeMascotRmsBuckets(context: Context, resId: Int): FloatArray? {
    mascotRmsCache.get(resId)?.let { return it }
    val buckets = runCatching {
        val extractor = android.media.MediaExtractor()
        val afd = context.resources.openRawResourceFd(resId)
        try {
            extractor.setDataSource(afd.fileDescriptor, afd.startOffset, afd.length)
        } finally {
            afd.close()
        }
        val rmsList = ArrayList<Float>(128)
        var sumSq = 0.0
        var count = 0
        try {
            decodePcm16(extractor) { samples, _, rate, channels ->
                val samplesPerBucket = (rate / 50).coerceAtLeast(160) * channels
                while (samples.hasRemaining()) {
                    val s = samples.get() / 32768.0
                    sumSq += s * s
                    count++
                    if (count >= samplesPerBucket) {
                        rmsList.add(kotlin.math.sqrt(sumSq / count).toFloat())
                        sumSq = 0.0
                        count = 0
                    }
                }
                true
            }
        } finally {
            extractor.release()
        }
        if (count > 0) rmsList.add(kotlin.math.sqrt(sumSq / count).toFloat())
        if (rmsList.isEmpty()) null else FloatArray(rmsList.size) { rmsList[it] }
    }.getOrNull()
    if (buckets != null) mascotRmsCache.put(resId, buckets)
    return buckets
}

internal fun rmsLipSyncMouth(buckets: FloatArray?, tSeconds: Double): Int {
    if (buckets == null || buckets.isEmpty()) return computeLipSyncMouth(tSeconds)
    val idx = (tSeconds * 50.0).toInt().coerceIn(0, buckets.lastIndex)
    val rms = buckets[idx]
    return when {
        rms > 0.11f -> 2
        rms > 0.032f -> 1
        else -> 0
    }
}

/** Floating musical note wisps drifting gently upward while the mascot plays the flute (`ROW_FLUTE`). */
private fun DrawScope.drawFluteNotes(tSeconds: Double, night: Boolean) {
    val tint = if (night) Color(0xFFF9E2AF) else Color(0xFFCBA6F7)
    val rBase = (size.minDimension * 0.024f).coerceIn(2.0.dp.toPx(), 4.5.dp.toPx())
    for (i in 0 until 3) {
        val cycle = ((tSeconds * 0.55 + i * 0.33) % 1.0).toFloat()
        val fade = sin(cycle * PI).toFloat().coerceIn(0f, 1f) * 0.85f
        val x = size.width * (0.64f + 0.14f * sin(cycle * 5.0 + i * 2.1).toFloat())
        val y = size.height * (0.44f - cycle * 0.34f)
        val head = Offset(x, y)
        drawCircle(tint.copy(alpha = fade), radius = rBase, center = head)
        drawLine(
            color = tint.copy(alpha = fade),
            start = Offset(x + rBase * 0.8f, y),
            end = Offset(x + rBase * 0.8f, y - rBase * 3.1f),
            strokeWidth = (rBase * 0.45f).coerceAtLeast(1.2f),
        )
        drawLine(
            color = tint.copy(alpha = fade),
            start = Offset(x + rBase * 0.8f, y - rBase * 3.1f),
            end = Offset(x + rBase * 2.3f, y - rBase * 2.1f),
            strokeWidth = (rBase * 0.45f).coerceAtLeast(1.2f),
        )
    }
}

/** Expressive speech-cadence mouth row offset (`0 = closed`, `1 = half`, `2 = open`). */
private fun computeLipSyncMouth(tSeconds: Double): Int {
    val phrase = sin(tSeconds * 3.4) * 0.5 + 0.5
    if (phrase < 0.14) return 0
    val syllable = (sin(tSeconds * 19.0) * 0.6 + sin(tSeconds * 31.0) * 0.4) * 0.5 + 0.5
    val energy = syllable * (0.45 + 0.55 * phrase)
    return when {
        energy > 0.62 -> 2
        energy > 0.30 -> 1
        else -> 0
    }
}

/** Switched once in this process ("only when the app starts" and every interval do that). */
private var shuffledThisRun = false

/** Desktop `Mascot::shuffle`: another design than `design` when one is due, else null. */
private fun shuffleDue(context: Context, prefs: MascotPrefs): Int? {
    if (!prefs.shuffle) return null
    val p = context.getSharedPreferences("reader", Context.MODE_PRIVATE)
    val now = System.currentTimeMillis()
    if (shuffledThisRun) {
        if (prefs.every == 0) return null
        if (now - p.getLong("mascot_shuffled_at", 0) < prefs.every * 60_000L) return null
    }
    shuffledThisRun = true
    val next = (1..MASCOT_DESIGNS).filter { it != prefs.design }.random()
    p.edit().putInt("mascot_design", next).putLong("mascot_shuffled_at", now).apply()
    return next
}

/** The raw resource of line `i` in `design`'s voice. */
internal fun lineResource(context: Context, design: Int, i: Int): Int {
    val name = when {
        i >= BASE_LINES -> io.github.caocaochan.hanstat.readerbridge.mascotExclusiveClip(
            design.toUByte(), i.toUInt(),
        ) ?: return 0
        isJapanese(design) && isFemale(design) -> "mascot_jp_female_%02d".format(i + 1)
        isJapanese(design) -> "mascot_jp_male_%02d".format(i + 1)
        isKorean(design) && isFemale(design) -> "mascot_kr_female_%02d".format(i + 1)
        isKorean(design) -> "mascot_kr_male_%02d".format(i + 1)
        isEnglish(design) && isFemale(design) -> "mascot_en_female_%02d".format(i + 1)
        isEnglish(design) -> "mascot_en_male_%02d".format(i + 1)
        isSpanish(design) && isFemale(design) -> "mascot_es_female_%02d".format(i + 1)
        isSpanish(design) -> "mascot_es_male_%02d".format(i + 1)
        isGerman(design) && isFemale(design) -> "mascot_de_female_%02d".format(i + 1)
        isGerman(design) -> "mascot_de_male_%02d".format(i + 1)
        isFrench(design) && isFemale(design) -> "mascot_fr_female_%02d".format(i + 1)
        isFrench(design) -> "mascot_fr_male_%02d".format(i + 1)
        isIndonesian(design) && isFemale(design) -> "mascot_id_female_%02d".format(i + 1)
        isIndonesian(design) -> "mascot_id_male_%02d".format(i + 1)
        isFemale(design) -> "mascot_female_%02d".format(i + 1)
        else -> "mascot_line_%02d".format(i + 1)
    }
    return context.resources.getIdentifier(name, "raw", context.packageName)
}

private fun sheetResource(context: Context, design: Int, night: Boolean): Int =
    context.resources.getIdentifier("mascot_d${design}_${if (night) "night" else "day"}", "drawable", context.packageName)

private val mascotSheetCache = android.util.LruCache<Pair<Int, Boolean>, ImageBitmap>(4)

private fun loadMascotSheetCached(context: Context, design: Int, night: Boolean): ImageBitmap? {
    val key = design to night
    mascotSheetCache.get(key)?.let { return it }
    val bmp = loadMascotSheet(context, design, night)?.asImageBitmap() ?: return null
    mascotSheetCache.put(key, bmp)
    return bmp
}

internal fun loadMascotSheet(context: Context, design: Int, night: Boolean): android.graphics.Bitmap? {
    val resource = sheetResource(context, design, night)
    if (resource == 0) return null
    val options = BitmapFactory.Options().apply { inScaled = false }
    val source = sourceDensity(design)
    return BitmapFactory.decodeResource(context.resources, resource, options)?.takeIf {
        it.width == W * FRAMES * source && it.height == H * 9 * source
    }
}

@Composable
private fun rememberMascotSheet(design: Int, night: Boolean): ImageBitmap? {
    val context = LocalContext.current
    // Reset the previous bitmap immediately on a shuffle or a day/night change.
    return androidx.compose.runtime.key(design, night) {
        androidx.compose.runtime.produceState(mascotSheetCache.get(design to night)) {
            if (value == null) value = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                loadMascotSheetCached(context, design, night)
            }
        }.value
    }
}

private fun DrawScope.drawMascotFrame(sheet: ImageBitmap, frame: Int, row: Int, hop: Int = 0, crop: Boolean = false) {
    val source = sheet.width / (W * FRAMES)
    val x = if (crop) THUMB_X else 0
    val y = if (crop) THUMB_Y else 0
    val width = if (crop) THUMB_W else W
    val height = if (crop) THUMB_H else H
    drawImage(
        sheet,
        srcOffset = IntOffset((frame * W + x) * source, (row * H + y) * source),
        srcSize = IntSize(width * source, height * source),
        dstOffset = IntOffset(0, -hop * (size.width / width).roundToInt()),
        dstSize = IntSize(size.width.roundToInt(), size.height.roundToInt()),
        filterQuality = FilterQuality.None,
    )
}

private val mascotThumbCache = android.util.LruCache<Int, ImageBitmap>(16)

internal fun trimMascotMemory() {
    mascotSheetCache.evictAll()
    mascotThumbCache.evictAll()
    mascotRmsCache.evictAll()
}

/** Already-decoded day-look thumbnails for `designs`, for instant tab switching. */
internal fun mascotCachedThumbnailsFor(designs: Iterable<Int>): Map<Int, ImageBitmap> =
    designs.mapNotNull { d -> mascotThumbCache.get(d)?.let { d to it } }.toMap()

/** Cached day-look thumbnails for `designs` (one language tab at a time). */
internal fun mascotThumbnailsFor(context: Context, designs: Iterable<Int>): Map<Int, ImageBitmap> =
    designs.mapNotNull { d ->
        val bmp = mascotThumbCache.get(d) ?: run {
            val sheet = loadMascotSheet(context, d, false) ?: return@mapNotNull null
            val s = sourceDensity(d)
            val thumb = android.graphics.Bitmap.createBitmap(sheet, THUMB_X * s, THUMB_Y * s, THUMB_W * s, THUMB_H * s)
            if (thumb !== sheet) sheet.recycle()
            thumb.asImageBitmap().also { mascotThumbCache.put(d, it) }
        }
        d to bmp
    }.toMap()

/** Shared idle pose (`hanstat_reading_core::mascot::idle_at`). */
private fun idleFrame(t: Double): Pair<Int, Int> {
    val pose = io.github.caocaochan.hanstat.readerbridge.mascotIdleAt(t)
    return pose.row.toInt() to pose.frame.toInt()
}

/** How long (ms) until [idleFrame] can visually change next, so idle Home sleeps instead of burning 10fps. */
private fun nextIdleChangeMs(t: Double): Long =
    io.github.caocaochan.hanstat.readerbridge.mascotIdleAt(t).nextChangeMs.toLong().coerceIn(80L, 2_500L)

internal fun mascotEnabled(context: Context) =
    !BuildConfig.EREADER_BUILD &&
        context.getSharedPreferences("reader", Context.MODE_PRIVATE).getBoolean("mascot", true)

/**
 * The desktop's mascot on Home, in the chosen design (or switching at random): idles and
 * blinks, plays the flute after two quiet minutes, says one of the desktop's lines in its
 * voice (with a hop and a bubble) when tapped. Night look and lines in the night window.
 */
@Composable
internal fun MascotOnHome(modifier: Modifier = Modifier) {
    if (BuildConfig.EREADER_BUILD) return
    val context = LocalContext.current
    val resources = LocalResources.current
    var prefs by remember { mutableStateOf(MascotPrefs.load(context)) }
    var design by remember { mutableIntStateOf(shuffleDue(context, prefs) ?: prefs.design) }
    var night by remember { mutableStateOf(isNight(prefs.nightStart, prefs.nightEnd)) }
    val sheet = rememberMascotSheet(design, night)
    val hat = rememberHat(design)
    val bags = remember {
        io.github.caocaochan.hanstat.readerbridge.MascotLineBags(kotlin.random.Random.nextLong().toULong())
    }
    DisposableEffect(bags) { onDispose { bags.destroy() } }
    var now by remember { mutableLongStateOf(System.nanoTime()) }
    var quietSince by remember { mutableLongStateOf(System.nanoTime()) }
    // A new design or the night coming: he hops (desktop `turned`).
    var turned by remember { mutableLongStateOf(0L) }
    var speech by remember { mutableStateOf<Triple<Int, Long, Int>?>(null) }
    var speechRms by remember { mutableStateOf<FloatArray?>(null) }
    var lingerBubble by remember { mutableStateOf<Pair<Int, Long>?>(null) }
    var player by remember { mutableStateOf<android.media.MediaPlayer?>(null) }
    DisposableEffect(Unit) { onDispose { player?.release() } }
    LaunchedEffect(speech?.third) {
        val resId = speech?.third ?: run { speechRms = null; return@LaunchedEffect }
        speechRms = mascotRmsCache.get(resId) ?: kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
            decodeMascotRmsBuckets(context, resId)
        }
    }
    // Sleep until the next real visual transition instead of burning 10fps when standing still.
    LaunchedEffect(Unit) {
        var lastPrefsCheck = System.nanoTime()
        while (true) {
            val cur = System.nanoTime()
            now = cur
            lingerBubble?.let { (_, until) -> if (cur >= until) lingerBubble = null }
            if (speech == null && (cur - lastPrefsCheck) >= 30_000_000_000L) {
                lastPrefsCheck = cur
                val loaded = MascotPrefs.load(context)
                val n = isNight(loaded.nightStart, loaded.nightEnd)
                val d = shuffleDue(context, loaded) ?: loaded.design
                if (loaded != prefs) prefs = loaded
                if (n != night || d != design) {
                    night = n
                    design = d
                    turned = cur
                }
            }
            val quiet = (cur - quietSince) / 1e9
            val hopActive = speech == null && turned != 0L && (cur - turned) < 800_000_000L
            val sleepMs = when {
                speech != null -> 40L // 25 fps for crisp 50 Hz PCM lip-sync
                hopActive || lingerBubble != null -> 100L
                quiet > FLUTE_AFTER -> 100L
                night && quiet < 15.0 -> 250L // gentle firefly pulse (~4 fps) briefly, then sleep until next blink
                else -> minOf(nextIdleChangeMs(quiet), ((FLUTE_AFTER - quiet) * 1000.0).toLong().coerceAtLeast(100L))
            }
            kotlinx.coroutines.delay(sleepMs)
        }
    }
    fun say() {
        if (speech != null) return
        val line = bags.nextFor(design.toUByte(), night).toInt()
        val id = lineResource(context, design, line)
        if (id == 0) return
        lingerBubble = null
        speech = Triple(line, System.nanoTime(), id)
        player?.release()
        player = runCatching {
            android.media.MediaPlayer().apply {
                setAudioAttributes(
                    android.media.AudioAttributes.Builder()
                        .setUsage(android.media.AudioAttributes.USAGE_MEDIA)
                        .setContentType(android.media.AudioAttributes.CONTENT_TYPE_SPEECH)
                        .build(),
                )
                resources.openRawResourceFd(id).use { setDataSource(it.fileDescriptor, it.startOffset, it.length) }
                setOnCompletionListener {
                    speech = null
                    lingerBubble = line to (System.nanoTime() + 1_400_000_000L)
                    quietSince = System.nanoTime()
                    it.release()
                    player = null
                }
                prepare()
                start()
            }
        }.getOrNull()
        if (player == null) speech = null
    }
    val quiet = (now - quietSince) / 1e9
    val talking = speech
    val (row, frame, up) = when {
        talking != null -> {
            val audioSec = runCatching { player?.takeIf { it.isPlaying }?.currentPosition?.div(1000.0) }.getOrNull()
            val t = audioSec ?: ((now - talking.second) / 1e9)
            val mouth = rmsLipSyncMouth(speechRms, t)
            val hop = if (t < 0.8) (sin(t / 0.8 * PI) * 3).roundToInt() else 0
            Triple(ROW_TALK + mouth, (t * FAST_FPS * 0.8).toInt() % FRAMES, hop)
        }
        quiet > FLUTE_AFTER -> {
            if (quiet > FLUTE_AFTER + FLUTE_FOR) quietSince = now
            Triple(ROW_FLUTE, ((quiet - FLUTE_AFTER) * FAST_FPS * 0.8).toInt() % FRAMES, 0)
        }
        else -> idleFrame(quiet).let { Triple(it.first, it.second, 0) }
    }.let { (r, f, u) ->
        val t = (now - turned) / 1e9
        if (talking == null && turned != 0L && t < 0.8) Triple(r, f, (sin(t / 0.8 * PI) * 3).roundToInt()) else Triple(r, f, u)
    }
    val density = LocalDensity.current
    var dragOffsetX by remember { mutableFloatStateOf(prefs.offsetXDp) }
    var dragOffsetY by remember { mutableFloatStateOf(prefs.offsetYDp) }
    LaunchedEffect(prefs.offsetXDp, prefs.offsetYDp) {
        dragOffsetX = prefs.offsetXDp
        dragOffsetY = prefs.offsetYDp
    }
    val bubbleLineIdx = talking?.first ?: lingerBubble?.takeIf { now < it.second }?.first
    val bubbleBelow = dragOffsetY < -360f
    val fireflyMode = when {
        talking != null -> FireflyMode.Scatter
        row == ROW_FLUTE -> FireflyMode.Past
        else -> FireflyMode.Idle
    }
    Column(
        modifier
            .offset {
                IntOffset(
                    with(density) { dragOffsetX.dp.roundToPx() },
                    with(density) { dragOffsetY.dp.roundToPx() },
                )
            }
            .pointerInput(Unit) {
                val save = {
                    MascotPrefs.savePosition(context, dragOffsetX, dragOffsetY)
                    SyncHooks.touchSettingTs(context, "app_appearance")
                }
                detectDragGestures(
                    onDragEnd = save,
                    onDragCancel = save,
                ) { change, dragAmount ->
                    change.consume()
                    dragOffsetX = (dragOffsetX + with(density) { dragAmount.x.toDp().value }).coerceIn(-360f, 40f)
                    dragOffsetY = (dragOffsetY + with(density) { dragAmount.y.toDp().value }).coerceIn(-560f, 40f)
                }
            },
        horizontalAlignment = Alignment.End,
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        if (bubbleLineIdx != null && !bubbleBelow) {
            MascotSpeechBubble(lineText(design, bubbleLineIdx), tailOnTop = false)
        }
        Canvas(
            Modifier.requiredSize(mascotSize(design, prefs.scaleStep))
                .semantics { contentDescription = "Mascot" }
                .clickable(
                    interactionSource = null, indication = null, role = Role.Button,
                    onClickLabel = "Play a voice line", onClick = ::say,
                ),
        ) {
            val scale = size.width / W
            if (night) {
                drawNightFireflies(now / 1e9, fireflyMode)
            }
            drawMascotFrame(sheet ?: return@Canvas, frame, row, up)
            hat?.draw(this, row, frame, up, scale)
            if (row == ROW_FLUTE) {
                if (isMusical(design)) drawFluteNotes(now / 1e9, night)
                else drawWeaponGlints(now / 1e9, night)
            }
        }
        if (bubbleLineIdx != null && bubbleBelow) {
            MascotSpeechBubble(lineText(design, bubbleLineIdx), tailOnTop = true)
        }
    }
}

/**
 * Shared slide-in mascot overlay used by both [MascotGoalCheerOverlay] (cheering rows + sparks)
 * and [BreakReminderOverlay] (talking rows + reminder icon + optional lip-synced audio).
 */
@Composable
internal fun MascotPopupOverlay(
    visible: Boolean,
    onDismiss: () -> Unit,
    text: String,
    rowBase: Int,
    mouth: Int,
    frame: Int,
    hop: Int,
    showSparks: Boolean,
    contentDescription: String,
    modifier: Modifier = Modifier,
    leadingBubbleContent: (@Composable () -> Unit)? = null,
) {
    if (BuildConfig.EREADER_BUILD) return
    val moves = LocalYeduMotion.current.enabled
    var everVisible by remember { mutableStateOf(false) }
    if (visible) everVisible = true
    if (!everVisible) return
    val context = LocalContext.current
    val prefs = remember(visible) { MascotPrefs.load(context) }
    val hat = rememberHat(prefs.design)
    val night = remember(visible, prefs) { isNight(prefs.nightStart, prefs.nightEnd) }
    val sheet = rememberMascotSheet(prefs.design, night)
    AnimatedVisibility(
        visible = visible && sheet != null,
        enter = if (moves) slideInHorizontally(initialOffsetX = { it }) + fadeIn() else androidx.compose.animation.EnterTransition.None,
        exit = if (moves) slideOutHorizontally(targetOffsetX = { it }) + fadeOut() else androidx.compose.animation.ExitTransition.None,
        modifier = modifier,
    ) {
        val bmp = sheet ?: return@AnimatedVisibility
        val t = if (moves) (System.nanoTime() / 1e9) else 0.0
        Column(
            Modifier
                .clickable(interactionSource = null, indication = null, onClick = onDismiss)
                .padding(end = 12.dp, bottom = 58.dp),
            horizontalAlignment = Alignment.End,
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            MascotSpeechBubble(text = text, leading = leadingBubbleContent)
            val spriteSize = mascotSize(prefs.design, prefs.scaleStep.coerceAtMost(3))
            Canvas(Modifier.requiredSize(spriteSize).semantics { this.contentDescription = contentDescription }) {
                val scale = size.width / W
                if (night) drawNightFireflies(t, if (showSparks) FireflyMode.Scatter else FireflyMode.Idle)
                val row = rowBase + mouth.coerceIn(0, 2)
                drawMascotFrame(bmp, frame, row, hop)
                hat?.draw(this, row, frame, hop, scale)
                if (showSparks && moves) drawCheerSparks(t)
            }
        }
    }
}

/**
 * Slides the user's mascot into the bottom-right corner of the Reader to cheer when
 * the daily reading goal is met, then slides back out (tappable to dismiss early).
 */
@Composable
internal fun MascotGoalCheerOverlay(
    visible: Boolean,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
    line: String? = null,
) {
    if (BuildConfig.EREADER_BUILD) return
    val moves = LocalYeduMotion.current.enabled
    val context = LocalContext.current
    val prefs = remember(visible) { MascotPrefs.load(context) }
    var tick by remember { mutableLongStateOf(System.nanoTime()) }
    LaunchedEffect(visible) {
        if (!visible) return@LaunchedEffect
        val start = System.nanoTime()
        while ((System.nanoTime() - start) < 5_000_000_000L) {
            tick = System.nanoTime()
            kotlinx.coroutines.delay(90)
        }
        onDismiss()
    }
    val t = if (moves) (tick / 1e9) else 0.0
    val mouth = if (moves) computeLipSyncMouth(t) else 0
    val frame = if (moves) (t * FAST_FPS * 0.8).toInt() % FRAMES else 0
    val hop = if (moves) (sin((t % 0.8) / 0.8 * PI) * 3).roundToInt() else 0
    val cheerLine = line ?: io.github.caocaochan.hanstat.readerbridge.mascotGoalMetText(prefs.design.toUByte())
    MascotPopupOverlay(
        visible = visible,
        onDismiss = onDismiss,
        text = cheerLine,
        rowBase = ROW_CHEER,
        mouth = mouth,
        frame = frame,
        hop = hop,
        showSparks = true,
        contentDescription = "Mascot goal cheer",
        modifier = modifier,
    )
}

/** Vector comic speech bubble with a curved pointer tail seamlessly merged into the rounded outline (desktop 2026.12.10.00 parity). */
@Composable
internal fun MascotSpeechBubble(
    text: String,
    modifier: Modifier = Modifier,
    tailOnTop: Boolean = false,
    leading: (@Composable () -> Unit)? = null,
) {
    val p = LocalYedu.current
    val fill = p.surface
    val stroke = p.border
    val tailHeight = 8.dp
    Box(
        modifier
            .widthIn(max = if (leading != null) 304.dp else 240.dp)
            .drawBehind {
                val r = 12.dp.toPx()
                val th = tailHeight.toPx()
                val w = size.width
                val tailRight = (w - r - 8.dp.toPx()).coerceAtLeast(r + 12.dp.toPx())
                val tailLeft = (tailRight - 13.dp.toPx()).coerceAtLeast(r)
                val tailTipX = (tailRight - 2.dp.toPx()).coerceAtMost(w - 4.dp.toPx())
                val path = Path().apply {
                    if (!tailOnTop) {
                        val bodyH = (size.height - th).coerceAtLeast(r * 2f)
                        moveTo(r, 0f)
                        lineTo(w - r, 0f)
                        arcTo(Rect(w - 2 * r, 0f, w, 2 * r), -90f, 90f, false)
                        lineTo(w, bodyH - r)
                        arcTo(Rect(w - 2 * r, bodyH - 2 * r, w, bodyH), 0f, 90f, false)
                        lineTo(tailRight, bodyH)
                        quadraticTo(tailRight - 1.dp.toPx(), bodyH + th * 0.65f, tailTipX, bodyH + th)
                        quadraticTo(tailLeft + 4.dp.toPx(), bodyH + th * 0.72f, tailLeft, bodyH)
                        lineTo(r, bodyH)
                        arcTo(Rect(0f, bodyH - 2 * r, 2 * r, bodyH), 90f, 90f, false)
                        lineTo(0f, r)
                        arcTo(Rect(0f, 0f, 2 * r, 2 * r), 180f, 90f, false)
                        close()
                    } else {
                        val topY = th
                        val botY = size.height.coerceAtLeast(topY + r * 2f)
                        moveTo(r, topY)
                        lineTo(tailLeft, topY)
                        quadraticTo(tailLeft + 4.dp.toPx(), topY - th * 0.72f, tailTipX, 0f)
                        quadraticTo(tailRight - 1.dp.toPx(), topY - th * 0.65f, tailRight, topY)
                        lineTo(w - r, topY)
                        arcTo(Rect(w - 2 * r, topY, w, topY + 2 * r), -90f, 90f, false)
                        lineTo(w, botY - r)
                        arcTo(Rect(w - 2 * r, botY - 2 * r, w, botY), 0f, 90f, false)
                        lineTo(r, botY)
                        arcTo(Rect(0f, botY - 2 * r, 2 * r, botY), 90f, 90f, false)
                        lineTo(0f, topY + r)
                        arcTo(Rect(0f, topY, 2 * r, topY + 2 * r), 180f, 90f, false)
                        close()
                    }
                }
                drawPath(path, color = fill)
                drawPath(path, color = stroke, style = Stroke(width = 1.2.dp.toPx()))
            }
            .padding(
                start = 12.dp,
                end = 12.dp,
                top = if (tailOnTop) 7.dp + tailHeight else 7.dp,
                bottom = if (tailOnTop) 7.dp else 7.dp + tailHeight,
            ),
    ) {
        if (leading != null) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                leading()
                Text(text, style = MaterialTheme.typography.bodyMedium, color = p.text, modifier = Modifier.weight(1f, fill = false))
            }
        } else {
            Text(text, style = MaterialTheme.typography.bodyMedium, color = p.text)
        }
    }
}

/** Static pixel-crisp preview sprite for Settings → Mascot so the user can judge size and design immediately. */
@Composable
internal fun MascotLivePreview(design: Int, night: Boolean, scaleStep: Int, modifier: Modifier = Modifier) {
    MascotLivePreview(design, night, mascotSize(design, scaleStep), modifier)
}

@Composable
internal fun MascotLivePreview(design: Int, night: Boolean, frame: DpSize, modifier: Modifier = Modifier) {
    val sheet = rememberMascotSheet(design, night)
    Canvas(modifier.requiredSize(frame)) {
        drawMascotFrame(sheet ?: return@Canvas, 0, ROW_IDLE)
        if (night) drawNightFireflies(1.5)
    }
}

/** The mascot standing still, as large as [height], if the user has one. */
@Composable
internal fun MascotPicture(height: Dp, cheer: Boolean = false, modifier: Modifier = Modifier, forceShow: Boolean = false) {
    val context = LocalContext.current
    if (!forceShow && !remember { mascotEnabled(context) }) return
    val look = remember { MascotPrefs.load(context).let { it.design to isNight(it.nightStart, it.nightEnd) } }
    val sheet = rememberMascotSheet(look.first, look.second)
    Canvas(modifier.requiredSize(mascotThumbnailSize(look.first, height))) {
        drawMascotFrame(sheet ?: return@Canvas, 0, if (cheer) ROW_CHEER else ROW_IDLE, crop = true)
    }
}
