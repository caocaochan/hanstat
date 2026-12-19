package io.github.caocaochan.hanstat

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Bitmap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import io.github.caocaochan.hanstat.readerbridge.MascotHat
import io.github.caocaochan.hanstat.readerbridge.SeasonalEffects
import io.github.caocaochan.hanstat.readerbridge.mascotHat
import io.github.caocaochan.hanstat.readerbridge.seasonalEffects
import io.github.caocaochan.hanstat.readerbridge.snowFrame
import io.github.caocaochan.hanstat.readerbridge.snowRidge
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.time.LocalDate
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive

internal const val SEASONAL_EFFECTS = "seasonal_effects"
internal val LocalSeason = compositionLocalOf<SeasonalEffects?> { null }

@Composable
internal fun rememberSeason(enabled: Boolean): SeasonalEffects? {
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
    return remember(date) { seasonalEffects(date.monthValue.toUByte(), date.dayOfMonth.toUByte(), true) }
}

internal class HomeSnow(private val dark: Boolean, private val animate: Boolean, private val base: Color) {
    // Read only during drawing. The list, book covers and heatmap don't recompose per tick.
    private var seconds by mutableFloatStateOf(0f)

    @Composable
    fun Background() {
        if (!animate) return
        val lifecycle = LocalLifecycleOwner.current.lifecycle
        LaunchedEffect(this, lifecycle) {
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
        val color = if (dark) Color(0xffeff8ff) else Color(0xff94afd2)
        Canvas(Modifier.fillMaxSize().graphicsLayer()) {
            val data = snowFrame(size.width / density, size.height / density, seconds)
            val buffer = ByteBuffer.wrap(data).order(ByteOrder.LITTLE_ENDIAN)
            while (buffer.remaining() >= 16) {
                val center = Offset(buffer.float * density, buffer.float * density)
                drawCircle(color, buffer.float * density, center, alpha = buffer.float)
            }
        }
    }

    fun ridge(index: Int): Modifier = Modifier.drawWithCache {
        val inset = 12.dp.toPx()
        val width = (size.width - 2 * inset).coerceAtLeast(0f)
        val heights = snowRidge(width / density, index.toUByte())
        val path = Path().apply {
            moveTo(inset, 0f)
            for (i in 1..heights.lastIndex) {
                lineTo(inset + width * i / heights.lastIndex, -heights[i] * density)
            }
            close()
        }
        val color = if (dark) Color(0xf5dceafb) else Color(0xf5adcae7)
        val strip = 8.dp.toPx()
        onDrawWithContent {
            drawContent()
            // Give the anti-aliased edge a fixed backdrop as flakes pass behind it.
            drawRect(base, Offset(inset, -strip), Size(width, strip))
            drawPath(path, color)
        }
    }
}

@Composable
internal fun rememberHomeSnow(): HomeSnow? {
    val season = LocalSeason.current
    if (BuildConfig.EREADER_BUILD || season?.snow != true) return null
    val palette = LocalYedu.current
    val animate = LocalYeduMotion.current.enabled
    return remember(palette, animate) { HomeSnow(palette.dark, animate, palette.base) }
}

@Composable
internal fun rememberHat(design: Int): HatOverlay? {
    if (LocalSeason.current?.hat != true || BuildConfig.EREADER_BUILD) return null
    return remember(design) { HatOverlay(mascotHat(design.toUByte())) }
}

internal class HatOverlay(private val art: MascotHat) {
    private val image = Bitmap.createBitmap(art.width, art.height, Bitmap.Config.ARGB_8888).apply {
        copyPixelsFromBuffer(ByteBuffer.wrap(art.rgba))
    }.asImageBitmap()

    fun draw(scope: DrawScope, frame: Int, up: Int, scale: Float) = with(scope) {
        drawImage(
            image,
            dstOffset = IntOffset((art.left * scale).roundToInt(), ((art.tops[frame] - up) * scale).roundToInt()),
            dstSize = IntSize((art.width * scale).roundToInt(), (art.height * scale).roundToInt()),
            filterQuality = FilterQuality.None,
        )
    }
}
