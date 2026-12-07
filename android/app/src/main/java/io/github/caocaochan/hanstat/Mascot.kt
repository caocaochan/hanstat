package io.github.caocaochan.hanstat

import android.content.Context
import android.graphics.BitmapFactory
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import java.time.LocalTime
import kotlin.math.PI
import kotlin.math.roundToInt
import kotlin.math.sin

/** Sprite sheet geometry (desktop `src/mascot.rs`): a row per expression, 12 frames of 70×78. */
private const val W = 70
private const val H = 78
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

/** Night (desktop default): 18:00 to 06:00, local clock. */
private fun isNight(now: LocalTime = LocalTime.now()) = now.hour >= 18 || now.hour < 6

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

internal fun mascotEnabled(context: Context) =
    context.getSharedPreferences("reader", Context.MODE_PRIVATE).getBoolean("mascot", true)

/**
 * The desktop's pixel flautist on Home: idles and blinks, plays the flute after two quiet
 * minutes, says one of the desktop's lines (with a hop and a bubble) when tapped. Night
 * look and lines from 18:00 to 06:00.
 */
@Composable
internal fun MascotOnHome(modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val p = LocalYedu.current
    val night = remember { isNight() }
    val sheet = remember(night) {
        BitmapFactory.decodeResource(context.resources, if (night) R.drawable.mascot_night else R.drawable.mascot_sheet)
            .asImageBitmap()
    }
    var now by remember { mutableLongStateOf(System.nanoTime()) }
    var quietSince by remember { mutableLongStateOf(System.nanoTime()) }
    var speech by remember { mutableStateOf<Pair<Int, Long>?>(null) }
    var player by remember { mutableStateOf<android.media.MediaPlayer?>(null) }
    DisposableEffect(Unit) { onDispose { player?.release() } }
    // 10 frames a second is the desktop's fastest; Home only, so cheap.
    LaunchedEffect(Unit) {
        while (true) {
            now = System.nanoTime()
            kotlinx.coroutines.delay(100)
        }
    }
    fun say() {
        if (speech != null) return
        val pool = if (night && Math.random() < 0.5) DAY_LINES until LINES.size else 0 until DAY_LINES
        val line = pool.random()
        val id = context.resources.getIdentifier("mascot_line_%02d".format(line + 1), "raw", context.packageName)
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
    }
    Column(modifier, horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        if (talking != null) {
            Text(
                LINES[talking.first],
                Modifier.background(p.surface, RoundedCornerShape(10.dp)).padding(horizontal = 10.dp, vertical = 6.dp),
                style = MaterialTheme.typography.bodyMedium,
            )
        }
        Canvas(
            Modifier.size((W * 1.5f).dp, (H * 1.5f).dp)
                .semantics { contentDescription = "Mascot" }
                .pointerInput(Unit) { detectTapGestures { say() } },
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
        }
    }
}
