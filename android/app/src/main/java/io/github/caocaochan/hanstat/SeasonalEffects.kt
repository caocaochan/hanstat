package io.github.caocaochan.hanstat

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Bitmap
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Shader
import androidx.annotation.VisibleForTesting
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.neverEqualPolicy
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.toSize
import androidx.core.content.ContextCompat
import androidx.core.graphics.withScale
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import io.github.caocaochan.hanstat.readerbridge.MascotHat
import io.github.caocaochan.hanstat.readerbridge.SeasonNow
import io.github.caocaochan.hanstat.readerbridge.SeasonStage
import io.github.caocaochan.hanstat.readerbridge.mascotHat
import io.github.caocaochan.hanstat.readerbridge.mascotSourceDensity
import io.github.caocaochan.hanstat.readerbridge.seasonBehind
import io.github.caocaochan.hanstat.readerbridge.seasonLive
import io.github.caocaochan.hanstat.readerbridge.seasonOn
import io.github.caocaochan.hanstat.readerbridge.seasonTop
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.time.LocalDate
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive

internal const val SEASONAL_EFFECTS = "seasonal_effects"
internal val LocalSeason = compositionLocalOf<SeasonNow?> { null }

/** The whole pane that Home lies in, up to the top of the screen, so that things hang from its edges. */
internal class SceneryPane {
    var place by mutableStateOf<LayoutCoordinates?>(null, neverEqualPolicy())
}
internal val LocalSceneryPane = staticCompositionLocalOf<SceneryPane?> { null }

/** Another day than today, for tests. */
@VisibleForTesting
internal var seasonDay by mutableStateOf<LocalDate?>(null)

@Composable
internal fun rememberSeason(enabled: Boolean): SeasonNow? {
    if (BuildConfig.EREADER_BUILD || !enabled) return null
    val context = LocalContext.current
    var date by remember { mutableStateOf(LocalDate.now()) }
    DisposableEffect(context) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                date = LocalDate.now()
            }
        }
        val filter = IntentFilter(Intent.ACTION_DATE_CHANGED).apply {
            addAction(Intent.ACTION_TIME_CHANGED)
            addAction(Intent.ACTION_TIMEZONE_CHANGED)
        }
        ContextCompat.registerReceiver(context, receiver, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
        onDispose { context.unregisterReceiver(receiver) }
    }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) { date = LocalDate.now() }
    }
    val day = seasonDay ?: date
    return remember(day) { seasonOn(day) }
}

internal fun seasonOn(date: LocalDate): SeasonNow? =
    seasonOn(date.year.toShort(), date.monthValue.toUByte(), date.dayOfMonth.toUByte())

internal class HomeScenery(
    private val season: SeasonNow,
    private val dark: Boolean,
    private val animate: Boolean,
    private val list: LazyListState,
    private val density: Float,
    private val pane: SceneryPane?,
) {
    // Read only during drawing. The list, book covers and heatmap don't recompose per tick.
    private var seconds by mutableFloatStateOf(0f)
    private var area: LayoutCoordinates? = null
    private val cards = mutableStateListOf<Rect?>(null, null, null, null)
    private var margin by mutableFloatStateOf(0f)
    // Where the first card begins before scrolling. Right away for a list that comes back scrolled.
    private var header by mutableFloatStateOf(43f)
    private val live = if (dark) season.liveDark else season.liveLight

    @Composable
    fun Background() {
        val lifecycle = LocalLifecycleOwner.current.lifecycle
        if (animate) LaunchedEffect(this, lifecycle) {
            lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
                var last = withFrameNanos { it }
                while (isActive) {
                    delay(23)
                    val now = withFrameNanos { it }
                    if (now - last < 32_000_000L) continue
                    seconds += (now - last).coerceAtMost(100_000_000L) * 1e-9f
                    last = now
                }
            }
        }
        val painter = remember { SceneryPainter() }
        Canvas(Modifier.fillMaxSize().onGloballyPositioned { area = it }.graphicsLayer()) {
            // The scene fills the pane; cards are measured from the page, which lies inside it.
            val whole = pane?.place?.takeIf { it.isAttached }
            val page = area?.takeIf { it.isAttached }
            val inset = if (whole == null || page == null) Offset.Zero else whole.localPositionOf(page, Offset.Zero)
            val room = whole?.size?.toSize() ?: size
            val left = inset.x / density
            val above = inset.y / density
            val stage = SeasonStage(
                width = room.width / density,
                height = room.height / density,
                dark = dark,
                animate = animate,
                margin = margin + left,
                bar = above,
                header = header + above,
                cards = if (!season.followsCards) emptyList() else cards.flatMap { card ->
                    if (card == null) List(4) { Float.NaN }
                    else listOf(card.left + left, card.top + above, card.width, card.height)
                },
                seconds = seconds,
            )
            translate(-inset.x, -inset.y) {
                clipRect(0f, 0f, room.width, room.height) { painter.draw(this, seasonBehind(season, stage)) }
            }
        }
    }

    /** For card [index]: 0 Continue reading, 1 Today, 2 Activity, 3 Totals. */
    @Composable
    fun card(index: Int): Modifier {
        DisposableEffect(this, index) { onDispose { cards[index] = null } }
        val painter = remember { SceneryPainter() }
        return Modifier
            .onGloballyPositioned { place(index, it) }
            .drawWithCache {
                val width = size.width / density
                val top = seasonTop(season, index.toUByte(), width, dark)
                onDrawWithContent {
                    drawContent()
                    painter.draw(this, top)
                    if (live) painter.draw(this, seasonLive(season, index.toUByte(), width, seconds, dark, animate))
                }
            }
    }

    private fun place(index: Int, card: LayoutCoordinates) {
        val area = area?.takeIf { it.isAttached } ?: return
        val box = area.localBoundingBoxOf(card, clipBounds = false)
        val placed = Rect(box.left / density, box.top / density, box.right / density, box.bottom / density)
        if (cards[index] != placed) cards[index] = placed
        if (index == 0) {
            margin = placed.left
            if (list.firstVisibleItemIndex == 0) header = placed.top + list.firstVisibleItemScrollOffset / density
        }
    }
}

/** Paints what the shared scenes pack: glows, then dots, then shapes in their order. */
private class SceneryPainter {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG).apply {
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
    }
    private val path = Path()
    private val square = RectF()

    fun draw(scope: DrawScope, packed: ByteArray) = scope.drawIntoCanvas { target ->
        val canvas = target.nativeCanvas
        val data = ByteBuffer.wrap(packed).order(ByteOrder.LITTLE_ENDIAN)
        val glows = data.int
        val dots = data.int
        val shapes = data.int
        val points = packed.size - data.int * 8
        canvas.withScale(scope.density, scope.density) {
            paint.style = Paint.Style.FILL
            repeat(glows) {
                val x = data.float
                val y = data.float
                val radius = data.float
                paint.color = data.int
                square.set(x - radius, y - radius, x + radius, y + radius)
                drawBitmap(glow, null, square, paint)
            }
            repeat(dots) {
                val x = data.float
                val y = data.float
                val radius = data.float
                paint.color = data.int
                drawCircle(x, y, radius, paint)
            }
            var point = 0
            repeat(shapes) {
                val top = data.int
                val bottom = data.int
                val width = data.float
                path.rewind()
                repeat(data.int) {
                    val end = data.int
                    path.moveTo(data.getFloat(points + point * 8), data.getFloat(points + point * 8 + 4))
                    while (++point < end) {
                        path.lineTo(data.getFloat(points + point * 8), data.getFloat(points + point * 8 + 4))
                    }
                    if (width < 0f) path.close()
                }
                paint.style = if (width < 0f) Paint.Style.FILL else Paint.Style.STROKE
                paint.strokeWidth = width.coerceAtLeast(0f)
                if (top == bottom) {
                    paint.color = top
                } else {
                    path.computeBounds(square, true)
                    paint.color = android.graphics.Color.BLACK
                    paint.shader = LinearGradient(0f, square.top, 0f, square.bottom, top, bottom, Shader.TileMode.CLAMP)
                }
                drawPath(path, paint)
                paint.shader = null
            }
        }
    }

    companion object {
        /** Light that fades out at the edge; as a mask it takes the paint's colour. */
        private val glow: Bitmap by lazy {
            val side = 256
            val mask = ByteArray(side * side) { i ->
                val x = (i % side + 0.5f) * 2 / side - 1
                val y = (i / side + 0.5f) * 2 / side - 1
                val inside = (1 - x * x - y * y).coerceAtLeast(0f)
                (inside * inside * inside * inside * 255).roundToInt().toByte()
            }
            Bitmap.createBitmap(side, side, Bitmap.Config.ALPHA_8).apply { copyPixelsFromBuffer(ByteBuffer.wrap(mask)) }
        }
    }
}

@Composable
internal fun rememberHomeScenery(list: LazyListState): HomeScenery? {
    val season = LocalSeason.current
    if (BuildConfig.EREADER_BUILD || season == null) return null
    val dark = LocalYedu.current.dark
    val animate = LocalYeduMotion.current.enabled
    val density = LocalDensity.current.density
    val pane = LocalSceneryPane.current
    return remember(season, dark, animate, list, density, pane) { HomeScenery(season, dark, animate, list, density, pane) }
}

@Composable
internal fun rememberHat(design: Int): HatOverlay? {
    val season = LocalSeason.current
    if (season == null || BuildConfig.EREADER_BUILD) return null
    return remember(season, design) { HatOverlay(mascotHat(season, design.toUByte()), mascotSourceDensity(design.toUByte()).toInt()) }
}

/** [sheetDensity] is the sheet's pixels for each unit of the mascot's layout. */
internal class HatOverlay(private val art: MascotHat, private val sheetDensity: Int) {
    private val image = Bitmap.createBitmap(art.width, art.height, Bitmap.Config.ARGB_8888).apply {
        copyPixelsFromBuffer(ByteBuffer.wrap(art.rgba))
    }.asImageBitmap()

    fun draw(scope: DrawScope, row: Int, frame: Int, up: Int, scale: Float) = with(scope) {
        val pixel = scale / sheetDensity
        val top = art.tops[row * FRAMES + frame] - up * sheetDensity
        drawImage(
            image,
            dstOffset = IntOffset((art.left * pixel).roundToInt(), (top * pixel).roundToInt()),
            dstSize = IntSize((art.width * pixel).roundToInt(), (art.height * pixel).roundToInt()),
            filterQuality = FilterQuality.None,
        )
    }
}
