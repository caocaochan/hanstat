package io.github.caocaochan.hanstat

import android.os.SystemClock
import android.os.Trace
import android.util.Log
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalView

/** The steps of a start, for android/benchmarks/measure-startup.ps1. Does nothing in a release. */
internal object StartSteps {
    private val seen = HashSet<String>()

    fun mark(step: String) {
        if (!BuildConfig.PERFORMANCE_BENCHMARK) return
        val now = SystemClock.elapsedRealtime()
        if (synchronized(seen) { seen.add(step) }) Log.i("YeduStart", "$step ${now - android.os.Process.getStartElapsedRealtime()}")
    }
}

// Each instance has one in-flight interaction on the UI thread.
internal class ReaderPerformance {
    private data class Span(val name: String, val id: Int, val started: Long, val traced: Boolean)

    private var pending: Span? = null
    private var nextId = 0
    val pendingId: Int? get() = pending?.id

    fun begin(section: String) {
        cancel()
        val trace = Trace.isEnabled()
        if (trace || BuildConfig.PERFORMANCE_BENCHMARK) {
            val span = Span(section, ++nextId, SystemClock.elapsedRealtimeNanos(), trace)
            pending = span
            if (trace) Trace.beginAsyncSection(section, span.id)
        }
    }

    fun finish(id: Int) {
        val span = pending?.takeIf { it.id == id } ?: return
        val elapsed = SystemClock.elapsedRealtimeNanos() - span.started
        cancel()
        if (BuildConfig.PERFORMANCE_BENCHMARK) Log.i("YeduPerf", "${span.name} $elapsed")
    }

    fun mark(id: Int, stage: String) {
        if (!BuildConfig.PERFORMANCE_BENCHMARK) return
        val span = pending?.takeIf { it.id == id } ?: return
        val elapsed = SystemClock.elapsedRealtimeNanos() - span.started
        Log.i("YeduPerf", "${span.name}.$stage $elapsed")
    }

    fun cancel() {
        val span = pending ?: return
        if (span.traced) Trace.endAsyncSection(span.name, span.id)
        pending = null
    }
}

/** Time the first result row through submission of a frame showing the row. */
@Composable
internal fun Modifier.measureLookupResult(performance: ReaderPerformance, id: Int?): Modifier {
    if (id == null) return this
    val view = LocalView.current
    val frameRequested = remember(id) { booleanArrayOf(false) }
    return onSizeChanged { performance.mark(id, "layout") }
        .onGloballyPositioned { coordinates ->
            if (frameRequested[0] || performance.pendingId != id) return@onGloballyPositioned
            val bounds = coordinates.boundsInWindow()
            if (bounds.height + 0.5f < coordinates.size.height || bounds.width <= 0f) return@onGloballyPositioned
            frameRequested[0] = true
            if (view.isHardwareAccelerated) {
                view.viewTreeObserver.registerFrameCommitCallback { performance.finish(id) }
            } else {
                view.post { performance.finish(id) }
            }
        }
}
