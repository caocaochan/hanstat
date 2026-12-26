package io.github.caocaochan.hanstat

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.asComposePath
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.sp
import androidx.core.graphics.PathParser

// Glyph is generated from assets/icons/reed. Parse once, only for icons actually shown.
internal class ReedPath(data: String, val width: Float) {
    val path by lazy {
        PathParser.createPathFromPathData(data).asComposePath().apply { fillType = PathFillType.EvenOdd }
    }
    val stroke = Stroke(width, cap = StrokeCap.Round, join = StrokeJoin.Round)
}

private val activeStroke = Stroke(2.55f, cap = StrokeCap.Round, join = StrokeJoin.Round)

@Composable
internal fun Symbol(glyph: Glyph, color: Color, size: Int = 22, filled: Boolean = false, modifier: Modifier = Modifier) {
    val side = with(LocalDensity.current) { size.sp.toDp() }
    Canvas(modifier.size(side)) {
        drawReed(glyph, color, filled)
    }
}

internal fun DrawScope.drawReed(glyph: Glyph, color: Color, active: Boolean) {
    val solid = active && (glyph == Glyph.Bookmark || glyph == Glyph.Rating)
    val factor = size.minDimension / 24f
    scale(factor, pivot = Offset.Zero) {
        for (part in glyph.paths) {
            if (part.width == 0f || solid) drawPath(part.path, color)
            if (part.width > 0f) {
                val bold = active && !solid && part.width == 1.95f
                drawPath(part.path, color, style = if (bold) activeStroke else part.stroke)
            }
        }
    }
}
