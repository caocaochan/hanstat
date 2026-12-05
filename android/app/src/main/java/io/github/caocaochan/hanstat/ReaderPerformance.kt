package io.github.caocaochan.hanstat

import android.os.SystemClock
import android.os.Trace
import android.util.Log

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

    fun cancel() {
        val span = pending ?: return
        if (span.traced) Trace.endAsyncSection(span.name, span.id)
        pending = null
    }
}
