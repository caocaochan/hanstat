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
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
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
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import java.time.LocalTime
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.roundToInt
import kotlin.math.sin

/** Sprite sheet geometry (desktop `src/mascot.rs`): a row per expression, 12 frames of 70×78. */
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

internal fun mascotWidthDp(scaleStep: Int = MASCOT_SCALE_DEFAULT): Dp = (W * mascotDpPerPixel(scaleStep)).dp
internal fun mascotHeightDp(scaleStep: Int = MASCOT_SCALE_DEFAULT): Dp = (H * mascotDpPerPixel(scaleStep)).dp
internal val HomeMascotHeight = mascotHeightDp(MASCOT_SCALE_DEFAULT)
private const val FRAMES = 12
private const val ROW_IDLE = 0
private const val ROW_BLINK = 1
private const val ROW_TALK = 2
private const val ROW_FLUTE = 8
private const val CYCLE = 8.0
private const val SWAY_FPS = 5.0
private val BLINKS = doubleArrayOf(4.2, 6.7)
private const val BLINK = 0.16
private const val FAST_FPS = 10.0
private const val FLUTE_AFTER = 120.0
private const val FLUTE_FOR = 7.0

/** The desktop's lines (`assets/mascot/line-01..26`): 1–21 any time, 22–26 at night. */
private val LINES = listOf(
    "加油！", "你真棒！", "再读一页吧！", "坚持就是胜利！", "慢慢来，别着急。", "今天也要加油哦！",
    "你比昨天更厉害了！", "我相信你！", "别放弃，你可以的！", "你越来越厉害了！", "每天进步一点点！",
    "认真读书的你最好看！", "累了就休息一下吧。", "不认识的字，慢慢学。", "哇，太厉害了吧！", "有我陪着你呢。",
    "我们一起读书吧！", "好样的，继续！", "千里之行，始于足下。", "熟能生巧，加油哦！", "天天就是天天！",
    "今晚夜色真美，正好读书。", "萤火虫来陪你读书了！", "借着萤火，再读一章吧。", "夜里读书，别有一番滋味。", "别读太晚，早点休息哦。",
)
private const val DAY_LINES = 21

/** Wang Lin's own quotes (desktop `WANGLIN_LINES`, `assets/mascot/wanglin/line-01..05`), after [LINES]. */
private val WANGLIN_LINES = listOf(
    "顺为凡，逆则仙，只在心中一念间。", "我辈修士，何惜一战！", "不要动，我带你去杀人。",
    "三息内，还留在此地者，斩！", "求的是一颗逆心，修的是一根逆骨！",
)
private val TEXTS = LINES + WANGLIN_LINES

/** The desktop's designs 1–11 (`MascotDesign`): sheets `mascot_dN_day/night`. */
internal const val MASCOT_DESIGNS = 11
private fun isWanglin(design: Int) = design in 8..11
private fun isFemale(design: Int) = design == 2 || design == 6 || design == 7

/** Desktop thumbnail: the first idle frame, cropped to the figure. */
private const val THUMB_X = 4
private const val THUMB_Y = 5
private const val THUMB_W = 62
private const val THUMB_H = 71

private const val DAY_MINUTES = 24 * 60

/** Desktop `Settings::night_start`/`night_end`: night from `start` to `end` (minutes after
 * midnight), across midnight when `end` ≤ `start`, so equal ends mean night all day. */
internal fun isNight(start: Int, end: Int, now: LocalTime = LocalTime.now()): Boolean {
    val m = now.hour * 60 + now.minute
    return if (start < end) m in start until end else m >= start || m < end
}

/** Desktop `shuffle_minutes`: slider step → minutes between switches (0 = only at app
 * start), slowest on the left: start, 24…2 h by hours, 119…1 min by minutes. */
internal const val SHUFFLE_STEPS = 1 + 23 + 119
internal fun shuffleMinutes(step: Int): Int = when (step) {
    0 -> 0
    in 1..23 -> (25 - step) * 60
    else -> (143 - step).coerceAtLeast(1)
}
internal fun shuffleStep(minutes: Int): Int = (0 until SHUFFLE_STEPS).minBy { s ->
    val m = shuffleMinutes(s)
    when {
        m == 0 && minutes == 0 -> 0
        m == 0 || minutes == 0 -> Int.MAX_VALUE
        else -> kotlin.math.abs(m - minutes)
    }
}
internal fun shuffleLabel(minutes: Int) = when {
    minutes == 0 -> "Only when the app starts"
    minutes % 60 == 0 -> "Every ${minutes / 60} h"
    else -> "Every $minutes min"
}

/** The mascot's settings (prefs "reader"), as the desktop's `settings.json` fields. */
internal data class MascotPrefs(
    val design: Int,
    val shuffle: Boolean,
    val every: Int,
    val nightStart: Int,
    val nightEnd: Int,
    val scaleStep: Int = MASCOT_SCALE_DEFAULT,
    val inReader: Boolean = true,
    val offsetXDp: Float = 0f,
    val offsetYDp: Float = 0f,
) {
    val hasCustomPosition: Boolean get() = offsetXDp != 0f || offsetYDp != 0f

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
                inReader = p.getBoolean("mascot_in_reader", true),
                offsetXDp = p.getFloat("mascot_offset_x", 0f).coerceIn(-360f, 40f),
                offsetYDp = p.getFloat("mascot_offset_y", 0f).coerceIn(-560f, 40f),
            )
        }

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
    val phase = index * 1.37
    val speedX = 0.42 + (index % 3) * 0.14
    val speedY = 0.55 + (index % 2) * 0.19
    val baseX = when (index % 6) {
        0 -> 0.14f; 1 -> 0.86f; 2 -> 0.22f; 3 -> 0.78f; 4 -> 0.48f; else -> 0.62f
    }
    val baseY = when (index % 6) {
        0 -> 0.24f; 1 -> 0.30f; 2 -> 0.68f; 3 -> 0.62f; 4 -> 0.14f; else -> 0.46f
    }
    val nx = (baseX + 0.11f * sin(tSeconds * speedX + phase).toFloat()).coerceIn(0.04f, 0.96f)
    val ny = (baseY + 0.10f * cos(tSeconds * speedY + phase * 1.3).toFloat()).coerceIn(0.05f, 0.92f)
    val pulse = (0.35f + 0.65f * ((sin(tSeconds * (1.7 + index * 0.31) + phase) + 1.0) * 0.5).toFloat()).coerceIn(0.15f, 1f)
    val radius = 0.8f + (index % 3) * 0.25f
    return FireflySample(nx, ny, pulse, radius)
}

private fun DrawScope.drawNightFireflies(tSeconds: Double) {
    val glowColor = Color(0xFFF9E2AF)
    val coreColor = Color(0xFFFFF8DC)
    val baseR = (size.minDimension * 0.022f).coerceIn(1.8.dp.toPx(), 4.5.dp.toPx())
    for (i in 0 until 6) {
        val f = computeFireflySample(i, tSeconds)
        val c = Offset(f.normX * size.width, f.normY * size.height)
        val r = baseR * f.radiusFactor
        drawCircle(glowColor.copy(alpha = f.alpha * 0.28f), radius = r * 2.6f, center = c)
        drawCircle(glowColor.copy(alpha = f.alpha * 0.55f), radius = r * 1.4f, center = c)
        drawCircle(coreColor.copy(alpha = f.alpha), radius = r * 0.65f, center = c)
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

/** Desktop `next_line_for`: each line once per bag in a new order, never twice running; at
 * night heads or tails a night line; for Wang Lin about one in three his own quotes. */
private class LineBags {
    private val bags = Array(3) { ArrayList<Int>() }
    private var last = -1
    fun next(design: Int, night: Boolean): Int {
        val own = when {
            isWanglin(design) && (0..2).random() == 0 -> 2
            night && Math.random() < 0.5 -> 1
            else -> 0
        }
        val bag = bags[own]
        if (bag.isEmpty()) {
            bag += when (own) {
                1 -> DAY_LINES until LINES.size
                2 -> LINES.size until TEXTS.size
                else -> 0 until DAY_LINES
            }
            bag.shuffle()
            if (bag.size > 1 && bag.last() == last) java.util.Collections.swap(bag, 0, bag.size - 1)
        }
        return bag.removeAt(bag.size - 1).also { last = it }
    }
}

/** The raw resource of line `i` (index into [TEXTS]) in `design`'s voice. */
private fun lineResource(context: Context, design: Int, i: Int): Int {
    val name = when {
        i >= LINES.size -> "mascot_wanglin_%02d".format(i - LINES.size + 1)
        isFemale(design) -> "mascot_female_%02d".format(i + 1)
        else -> "mascot_line_%02d".format(i + 1)
    }
    return context.resources.getIdentifier(name, "raw", context.packageName)
}

private fun sheetResource(context: Context, design: Int, night: Boolean): Int =
    context.resources.getIdentifier("mascot_d${design}_${if (night) "night" else "day"}", "drawable", context.packageName)

private val mascotSheetCache = java.util.concurrent.ConcurrentHashMap<Pair<Int, Boolean>, ImageBitmap>()

private fun loadMascotSheetCached(context: Context, design: Int, night: Boolean): ImageBitmap? {
    val key = design to night
    mascotSheetCache[key]?.let { return it }
    val bmp = loadMascotSheet(context, design, night)?.asImageBitmap() ?: return null
    mascotSheetCache[key] = bmp
    return bmp
}

private fun loadMascotSheet(context: Context, design: Int, night: Boolean): android.graphics.Bitmap? {
    val resource = sheetResource(context, design, night)
    if (resource == 0) return null
    return BitmapFactory.decodeResource(context.resources, resource)
}

/** Thumbnails of every design's day look, for the picker. */
internal fun mascotThumbnails(context: Context): List<ImageBitmap?> =
    (1..MASCOT_DESIGNS).map { d ->
        val sheet = loadMascotSheet(context, d, false) ?: return@map null
        val thumb = android.graphics.Bitmap.createBitmap(sheet, THUMB_X, THUMB_Y, THUMB_W, THUMB_H)
        if (thumb !== sheet) sheet.recycle()
        thumb.asImageBitmap()
    }

/** Desktop `idle`: sway through the frames, then stand, blinking twice per cycle. */
private fun idleFrame(t: Double): Pair<Int, Int> {
    val c = ((t % CYCLE) + CYCLE) % CYCLE
    val sway = FRAMES / SWAY_FPS
    if (c < sway) return ROW_IDLE to (c * SWAY_FPS).toInt().coerceAtMost(FRAMES - 1)
    for (b in BLINKS) {
        if (c < b) return ROW_IDLE to 0
        if (c < b + BLINK) return ROW_BLINK to 0
    }
    return ROW_IDLE to 0
}

/** How long (ms) until [idleFrame] can visually change next, so idle Home sleeps instead of burning 10fps. */
private fun nextIdleChangeMs(t: Double): Long {
    val c = ((t % CYCLE) + CYCLE) % CYCLE
    val sway = FRAMES / SWAY_FPS
    if (c < sway) {
        val nextFrame = (kotlin.math.floor(c * SWAY_FPS) + 1.0) / SWAY_FPS
        return ((nextFrame - c) * 1000.0).toLong().coerceIn(80L, 400L)
    }
    for (b in BLINKS) {
        if (c < b) return ((b - c) * 1000.0).toLong().coerceIn(80L, 2_500L)
        if (c < b + BLINK) return ((b + BLINK - c) * 1000.0).toLong().coerceIn(80L, 400L)
    }
    return ((CYCLE - c) * 1000.0).toLong().coerceIn(80L, 2_500L)
}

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
    var prefs by remember { mutableStateOf(MascotPrefs.load(context)) }
    var design by remember { mutableIntStateOf(shuffleDue(context, prefs) ?: prefs.design) }
    var night by remember { mutableStateOf(isNight(prefs.nightStart, prefs.nightEnd)) }
    val cachedSheet = remember(design, night) { mascotSheetCache[design to night] }
    val loadedSheet by androidx.compose.runtime.produceState(cachedSheet, design, night) {
        if (value == null) {
            value = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                loadMascotSheetCached(context, design, night)
            }
        }
    }
    val sheet = loadedSheet ?: return
    val bags = remember { LineBags() }
    var now by remember { mutableLongStateOf(System.nanoTime()) }
    var quietSince by remember { mutableLongStateOf(System.nanoTime()) }
    // A new design or the night coming: he hops (desktop `turned`).
    var turned by remember { mutableLongStateOf(0L) }
    var speech by remember { mutableStateOf<Pair<Int, Long>?>(null) }
    var player by remember { mutableStateOf<android.media.MediaPlayer?>(null) }
    DisposableEffect(Unit) { onDispose { player?.release() } }
    // Sleep until the next real visual transition instead of burning 10fps when standing still.
    LaunchedEffect(Unit) {
        var lastPrefsCheck = System.nanoTime()
        while (true) {
            val cur = System.nanoTime()
            now = cur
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
                speech != null || hopActive -> 100L
                quiet > FLUTE_AFTER -> 100L
                night -> 160L // gentle firefly pulse (~6 fps) when in night mode
                else -> minOf(nextIdleChangeMs(quiet), ((FLUTE_AFTER - quiet) * 1000.0).toLong().coerceAtLeast(100L))
            }
            kotlinx.coroutines.delay(sleepMs)
        }
    }
    fun say() {
        if (speech != null) return
        val line = bags.next(design, night)
        val id = lineResource(context, design, line)
        if (id == 0) return
        speech = line to System.nanoTime()
        player?.release()
        player = runCatching {
            android.media.MediaPlayer().apply {
                setAudioAttributes(
                    android.media.AudioAttributes.Builder()
                        .setUsage(android.media.AudioAttributes.USAGE_MEDIA)
                        .setContentType(android.media.AudioAttributes.CONTENT_TYPE_SPEECH)
                        .build(),
                )
                context.resources.openRawResourceFd(id).use { setDataSource(it.fileDescriptor, it.startOffset, it.length) }
                setOnCompletionListener { speech = null; quietSince = System.nanoTime(); it.release(); player = null }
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
            val t = (now - talking.second) / 1e9
            // No loudness on Android: the mouth cycles closed → open.
            val mouth = ((t * 6).toInt() % 3)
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
    Column(
        modifier
            .offset {
                IntOffset(
                    with(density) { dragOffsetX.dp.roundToPx() },
                    with(density) { dragOffsetY.dp.roundToPx() },
                )
            }
            .pointerInput(Unit) {
                detectDragGestures(
                    onDragEnd = { MascotPrefs.savePosition(context, dragOffsetX, dragOffsetY) },
                    onDragCancel = { MascotPrefs.savePosition(context, dragOffsetX, dragOffsetY) },
                ) { change, dragAmount ->
                    change.consume()
                    dragOffsetX = (dragOffsetX + with(density) { dragAmount.x.toDp().value }).coerceIn(-360f, 40f)
                    dragOffsetY = (dragOffsetY + with(density) { dragAmount.y.toDp().value }).coerceIn(-560f, 40f)
                }
            },
        horizontalAlignment = Alignment.End,
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        if (talking != null) {
            MascotSpeechBubble(TEXTS[talking.first])
        }
        val mascotW = mascotWidthDp(prefs.scaleStep)
        val mascotH = mascotHeightDp(prefs.scaleStep)
        Canvas(
            Modifier.size(mascotW, mascotH)
                .semantics { contentDescription = "Mascot" }
                .clickable(
                    interactionSource = null, indication = null, role = Role.Button,
                    onClickLabel = "Play a voice line", onClick = ::say,
                ),
        ) {
            val scale = size.width / W
            drawImage(
                sheet,
                srcOffset = IntOffset(frame * W, row * H),
                srcSize = IntSize(W, H),
                dstOffset = IntOffset(0, (-up * scale).roundToInt()),
                dstSize = IntSize(size.width.roundToInt(), size.height.roundToInt()),
                filterQuality = FilterQuality.None,
            )
            if (night) {
                drawNightFireflies(now / 1e9)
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
) {
    if (BuildConfig.EREADER_BUILD) return
    var everVisible by remember { mutableStateOf(false) }
    if (visible) everVisible = true
    if (!everVisible) return
    val context = LocalContext.current
    val prefs = remember(visible) { MascotPrefs.load(context) }
    val night = remember(visible, prefs) { isNight(prefs.nightStart, prefs.nightEnd) }
    val cachedSheet = remember(prefs.design, night) { mascotSheetCache[prefs.design to night] }
    val sheet by androidx.compose.runtime.produceState(cachedSheet, prefs.design, night) {
        if (value == null) {
            value = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                loadMascotSheetCached(context, prefs.design, night)
            }
        }
    }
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
    AnimatedVisibility(
        visible = visible && sheet != null,
        enter = slideInHorizontally(initialOffsetX = { it }) + fadeIn(),
        exit = slideOutHorizontally(targetOffsetX = { it }) + fadeOut(),
        modifier = modifier,
    ) {
        val bmp = sheet ?: return@AnimatedVisibility
        val t = (tick / 1e9)
        val mouth = ((t * 6).toInt() % 3)
        val frame = (t * FAST_FPS * 0.8).toInt() % FRAMES
        val hop = (sin((t % 0.8) / 0.8 * PI) * 3).roundToInt()
        val cheerLine = if (night) "今晚目标达成！萤火虫都为你喝彩！" else "今日目标达成！你真棒！"
        Column(
            Modifier
                .clickable(interactionSource = null, indication = null, onClick = onDismiss)
                .padding(end = 12.dp, bottom = 58.dp),
            horizontalAlignment = Alignment.End,
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            MascotSpeechBubble(cheerLine)
            val mascotW = mascotWidthDp(prefs.scaleStep.coerceAtMost(3))
            val mascotH = mascotHeightDp(prefs.scaleStep.coerceAtMost(3))
            Canvas(Modifier.size(mascotW, mascotH).semantics { contentDescription = "Mascot goal cheer" }) {
                val scale = size.width / W
                drawImage(
                    bmp,
                    srcOffset = IntOffset(frame * W, (ROW_TALK + mouth) * H),
                    srcSize = IntSize(W, H),
                    dstOffset = IntOffset(0, (-hop * scale).roundToInt()),
                    dstSize = IntSize(size.width.roundToInt(), size.height.roundToInt()),
                    filterQuality = FilterQuality.None,
                )
                if (night) drawNightFireflies(t)
            }
        }
    }
}

/** Vector comic speech bubble with a curved pointer tail seamlessly merged into the rounded outline (desktop 2026.12.10.00 parity). */
@Composable
internal fun MascotSpeechBubble(text: String, modifier: Modifier = Modifier) {
    val p = LocalYedu.current
    val fill = p.surface
    val stroke = p.border
    val tailHeight = 8.dp
    Box(
        modifier
            .widthIn(max = 240.dp)
            .drawBehind {
                val r = 12.dp.toPx()
                val th = tailHeight.toPx()
                val bodyH = (size.height - th).coerceAtLeast(r * 2f)
                val w = size.width
                val tailRight = (w - r - 8.dp.toPx()).coerceAtLeast(r + 12.dp.toPx())
                val tailLeft = (tailRight - 13.dp.toPx()).coerceAtLeast(r)
                val tailTipX = (tailRight - 2.dp.toPx()).coerceAtMost(w - 4.dp.toPx())
                val path = Path().apply {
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
                }
                drawPath(path, color = fill)
                drawPath(path, color = stroke, style = Stroke(width = 1.2.dp.toPx()))
            }
            .padding(start = 12.dp, end = 12.dp, top = 7.dp, bottom = 7.dp + tailHeight),
    ) {
        Text(text, style = MaterialTheme.typography.bodyMedium, color = p.text)
    }
}

/** Static pixel-crisp preview sprite for Settings → Mascot so the user can judge size and design immediately. */
@Composable
internal fun MascotLivePreview(design: Int, night: Boolean, scaleStep: Int, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val sheet = remember(design, night) {
        loadMascotSheet(context, design, night)?.asImageBitmap()
    } ?: return
    val mascotW = mascotWidthDp(scaleStep)
    val mascotH = mascotHeightDp(scaleStep)
    Canvas(modifier.size(mascotW, mascotH)) {
        drawImage(
            sheet,
            srcOffset = IntOffset(0, ROW_IDLE * H),
            srcSize = IntSize(W, H),
            dstOffset = IntOffset.Zero,
            dstSize = IntSize(size.width.roundToInt(), size.height.roundToInt()),
            filterQuality = FilterQuality.None,
        )
        if (night) drawNightFireflies(1.5)
    }
}
