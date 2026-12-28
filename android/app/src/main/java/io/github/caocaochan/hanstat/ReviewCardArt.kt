package io.github.caocaochan.hanstat

import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.util.LruCache
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.produceState
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import io.github.caocaochan.hanstat.readerbridge.ReviewPicture
import io.github.caocaochan.hanstat.readerbridge.reviewDrawing
import io.github.caocaochan.hanstat.readerbridge.reviewFormula
import java.io.File
import java.nio.ByteBuffer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Pictures and formulas of flashcards, decoded at the size they are shown. */
internal object CardArt {
    class Formula(val image: ImageBitmap, val width: Int, val height: Int, val baseline: Float)
    private data class FormulaKey(val tex: String, val display: Boolean, val size: Float, val color: Int, val accent: Int)
    private data class PictureKey(val file: String, val width: Int, val blurred: Boolean)
    private class Made(val formula: Formula?)

    private val formulas = object : LruCache<FormulaKey, Made>(if (BuildConfig.EREADER_BUILD) 3 shl 20 else 6 shl 20) {
        override fun sizeOf(key: FormulaKey, value: Made) = 200 + (value.formula?.let { it.width * it.height * 4 } ?: 0)
    }
    private val pictures = object : LruCache<PictureKey, Bitmap>(if (BuildConfig.EREADER_BUILD) 8 shl 20 else 16 shl 20) {
        override fun sizeOf(key: PictureKey, value: Bitmap) = value.allocationByteCount
    }

    /** Releases cached card bitmaps when leaving a study round to keep memory low. */
    fun clearPictures() {
        pictures.evictAll()
    }

    fun trimAll() {
        pictures.evictAll()
        formulas.evictAll()
    }

    private fun bitmap(p: ReviewPicture): Bitmap =
        Bitmap.createBitmap(p.width.toInt(), p.height.toInt(), Bitmap.Config.ARGB_8888).apply { copyPixelsFromBuffer(ByteBuffer.wrap(p.pixels)) }

    /** Non-blocking cache lookup for [formula]. Returns null if not rendered yet. */
    fun readyFormula(tex: String, display: Boolean, size: Float, color: Int, accent: Int): Formula? {
        val key = FormulaKey(tex, display, size, color and 0xFFFFFF, accent and 0xFFFFFF)
        return formulas.get(key)?.formula
    }

    /** True if [formula] has already been attempted (success or failure) in cache. */
    fun hasFormula(tex: String, display: Boolean, size: Float, color: Int, accent: Int): Boolean {
        val key = FormulaKey(tex, display, size, color and 0xFFFFFF, accent and 0xFFFFFF)
        return formulas.get(key) != null
    }

    /** Renders a formula off the UI thread and caches it. */
    suspend fun formulaAsync(tex: String, display: Boolean, size: Float, color: Int, accent: Int): Formula? {
        val key = FormulaKey(tex, display, size, color and 0xFFFFFF, accent and 0xFFFFFF)
        formulas.get(key)?.let { return it.formula }
        return withContext(Dispatchers.IO) {
            formula(tex, display, size, color, accent)
        }
    }

    /** [size] in pixels. Null: it can't be read, the source is shown. */
    fun formula(tex: String, display: Boolean, size: Float, color: Int, accent: Int): Formula? {
        val key = FormulaKey(tex, display, size, color and 0xFFFFFF, accent and 0xFFFFFF)
        formulas.get(key)?.let { return it.formula }
        val made = reviewFormula(tex, display, size, key.color.toUInt(), key.accent.toUInt())
            ?.let { Formula(bitmap(it).asImageBitmap(), it.width.toInt(), it.height.toInt(), it.baseline) }
        formulas.put(key, Made(made))
        return made
    }

    /** How many pixels wide a picture is shown on a card, and whether it stands beside text. The card on the screen knows. */
    @Volatile var width: ((ShownPicture, Boolean) -> Int)? = null

    /** Reads the pictures of a card that comes soon. */
    suspend fun ahead(card: ShownCard) {
        // The first card is about to be drawn.
        val width = kotlinx.coroutines.withTimeoutOrNull(1_000) {
            while (width == null) kotlinx.coroutines.delay(20)
            width
        } ?: return
        fun of(blocks: List<CardBlock>): List<Pair<ShownPicture, Boolean>> = blocks.flatMap {
            when (it) {
                is CardBlock.Pictures -> it.pictures.map { x -> x to false }
                is CardBlock.Split -> it.pictures.map { x -> x to true } + of(it.blocks)
                else -> emptyList()
            }
        }
        for ((x, beside) in (of(card.question) + of(card.answer)).distinct()) if (x.file != null) picture(x.file, x.svg, width(x, beside), x.blurred)
    }

    /** What [picture] would return without waiting. */
    fun ready(p: String, width: Int, blurred: Boolean): Bitmap? = pictures.get(PictureKey(p, width, blurred))

    suspend fun picture(file: String, svg: Boolean, width: Int, blurred: Boolean): Bitmap? = withContext(Dispatchers.IO) {
        val key = PictureKey(file, width, blurred)
        pictures.get(key) ?: runCatching {
            // A blurred one is a tiny one, drawn large.
            val wide = if (blurred) minOf(width, 20) else width
            if (svg) reviewDrawing(file, wide.toUInt())?.let(::bitmap)
            else ImageDecoder.decodeBitmap(ImageDecoder.createSource(File(file))) { decoder, info, _ ->
                decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                val maxH = (wide * 2).coerceAtLeast(1600)
                val partW = wide.toFloat() / info.size.width.coerceAtLeast(1)
                val partH = maxH.toFloat() / info.size.height.coerceAtLeast(1)
                val part = minOf(partW, partH)
                if (part < 1f) decoder.setTargetSize(
                    (info.size.width * part).toInt().coerceAtLeast(1),
                    (info.size.height * part).toInt().coerceAtLeast(1),
                )
            }
        }.getOrNull()?.also { pictures.put(key, it) }
    }
}

internal class CardImage(val image: ImageBitmap?, val broken: Boolean)

@Composable
internal fun cardImage(file: String, svg: Boolean, width: Int, blurred: Boolean): State<CardImage> =
    produceState(CardImage(CardArt.ready(file, width, blurred)?.asImageBitmap(), false), file, svg, width, blurred) {
        val made = CardArt.picture(file, svg, width, blurred)
        value = CardImage(made?.asImageBitmap(), made == null)
    }
