package io.github.caocaochan.hanstat

import android.util.Log
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.TimeoutCancellationException

/**
 * Does something the user won't miss if it fails, such as closing, stopping or caching. A failure only goes to the log.
 * What the user would miss has to be told instead.
 *
 * Unlike with [runCatching], a cancelled coroutine stops here. A time limit that ran out is a failure like any other.
 */
internal inline fun <T> quietly(work: () -> T) {
    try {
        val _ = work()
    } catch (failure: Throwable) {
        failedQuietly(failure)
    }
}

/** Apart from [quietly], which is copied to every place that uses it. */
internal fun failedQuietly(failure: Throwable) {
    if (failure is CancellationException && failure !is TimeoutCancellationException) throw failure
    Log.w("Yedu", "Went on without it", failure)
}
