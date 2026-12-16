package io.github.caocaochan.hanstat

import android.graphics.Canvas
import android.graphics.Paint
import android.icu.lang.UCharacter
import android.icu.lang.UCharacter.VerticalOrientation
import android.icu.lang.UProperty
import android.icu.text.BreakIterator
import android.text.TextPaint
import androidx.core.graphics.withRotation
import androidx.core.graphics.withTranslation
import java.util.Locale

private fun verticalFormFor(text: String): String? {
    if (text.isEmpty() || text.codePointCount(0, text.length) != 1) return null
    val mapped = NativeTypeset.verticalPunctForm(text.codePointAt(0), includeStops = true)
    return if (mapped != 0) String(Character.toChars(mapped)) else null
}

private data class VerticalRun(val text: String, val sideways: Boolean, val canBreakAfter: Boolean)

internal class VerticalQuote(text: String, language: BookLanguage) {
    private val locale = Locale.forLanguageTag(language.tag)
    private val lines = text.lineSequence().map { paragraph ->
        val graphemes = BreakIterator.getCharacterInstance(locale).apply { setText(paragraph) }
        val breaks = BreakIterator.getLineInstance(locale).apply { setText(paragraph) }
        buildList<VerticalRun> {
            var start = graphemes.first()
            var end = graphemes.next()
            while (end != BreakIterator.DONE) {
                val value = paragraph.substring(start, end)
                val orientation = UCharacter.getIntPropertyValue(value.codePointAt(0), UProperty.VERTICAL_ORIENTATION)
                val sideways = orientation == VerticalOrientation.ROTATED || orientation == VerticalOrientation.TRANSFORMED_ROTATED
                val breakAfter = breaks.isBoundary(end)
                val previous = lastOrNull()
                if (sideways && previous?.sideways == true && !previous.canBreakAfter &&
                    verticalFormFor(previous.text) == null && verticalFormFor(value) == null
                ) {
                    this[lastIndex] = VerticalRun(previous.text + value, true, breakAfter)
                } else {
                    add(VerticalRun(value, sideways, breakAfter))
                }
                start = end
                end = graphemes.next()
            }
        }
    }.toList()

    fun layout(sourcePaint: TextPaint, width: Int, height: Int): ((Canvas) -> Unit)? {
        val paint = TextPaint(sourcePaint)
        val cell = paint.textSize * 1.1f
        val spacing = paint.textSize * 1.42f
        val maxColumns = (width / spacing).toInt()
        val columns = mutableListOf<List<Cell>>()
        lines.forEach { runs ->
            val cells = runs.map { run ->
                val form = verticalFormFor(run.text)?.takeIf(paint::hasGlyph)
                if (form != null) Cell(form, false, cell)
                else Cell(run.text, run.sideways, if (run.sideways) paint.measureText(run.text) else cell)
            }
            if (cells.isEmpty()) columns.add(emptyList())
            var start = 0
            while (start < cells.size) {
                var end = start
                var breakAt = start
                var used = 0f
                while (end < cells.size && used + cells[end].advance <= height) {
                    used += cells[end].advance
                    if (runs[end++].canBreakAfter) breakAt = end
                }
                if (end == start) return null
                if (end < cells.size && breakAt > start) end = breakAt
                columns.add(cells.subList(start, end))
                if (columns.size > maxColumns) return null
                start = end
            }
        }
        if (columns.size > maxColumns) return null
        val baseline = -(paint.ascent() + paint.descent()) / 2f
        val firstX = (width + (columns.size - 1) * spacing) / 2f
        return { canvas ->
            columns.forEachIndexed { index, column ->
                val x = firstX - index * spacing
                var y = 0f
                column.forEach { cell ->
                    if (cell.sideways) {
                        paint.textAlign = Paint.Align.LEFT
                        canvas.withTranslation(x, y) {
                            withRotation(90f) { drawText(cell.text, 0f, baseline, paint) }
                        }
                    } else {
                        paint.textAlign = Paint.Align.CENTER
                        canvas.drawText(cell.text, x, y + cell.advance / 2f + baseline, paint)
                    }
                    y += cell.advance
                }
            }
        }
    }

    private data class Cell(val text: String, val sideways: Boolean, val advance: Float)
}
