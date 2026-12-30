package io.github.caocaochan.hanstat

import android.content.Context
import java.io.File

/**
 * E-Reader build stub: Kiwi's native AAR (`libKiwiJava.so`) is stripped from the
 * `ereader` flavor to keep APK size and RAM low on E-Ink hardware. Korean books
 * rely on synced desktop analysis and lightweight built-in matching.
 */
internal class KiwiModelStore(context: Context) {
    val version = "0.26.0"
    val dir = File(File(context.filesDir, "models"), "kiwi-cong-$version")
    val sizeBytes: Long = 0L
    val unpackedBytes: Long = 0L

    fun isDownloaded(): Boolean = false

    fun isOutdated(): Boolean = false

    fun isLoaded(): Boolean = false

    fun isSupported(): Boolean = false

    fun load() = Unit

    fun diskSizeBytes(): Long = 0L

    fun remove() {
        dir.deleteRecursively()
    }

    suspend fun download(onProgress: (Float) -> Unit) {
        throw UnsupportedOperationException("Kiwi neural morphology is excluded from the E-Ink build.")
    }
}
