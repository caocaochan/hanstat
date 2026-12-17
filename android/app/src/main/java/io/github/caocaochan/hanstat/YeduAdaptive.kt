package io.github.caocaochan.hanstat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.adaptive.currentWindowAdaptiveInfoV2
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

/**
 * Adaptive two-pane List-Detail layout powered by `androidx.compose.material3.adaptive`.
 *
 * - On **foldables** with a vertical physical hinge (`windowPosture.hingeList`), splits cleanly
 *   around the hinge bounds so neither pane straddles the crease.
 * - On **tablets & wide landscape** (`Expanded >= 840dp`), displays both panes side-by-side with
 *   a draggable center resize handle (`36%..64%`).
 * - On **Compact / Medium** widths, shows [detailPane] when [showDetail] is true, otherwise [listPane].
 */
@Composable
internal fun YeduListDetailLayout(
    isExpanded: Boolean,
    showDetail: Boolean,
    listPane: @Composable () -> Unit,
    detailPane: @Composable () -> Unit,
    emptyDetailPane: @Composable () -> Unit,
    modifier: Modifier = Modifier,
) {
    if (!isExpanded) {
        Box(modifier.fillMaxSize()) {
            if (showDetail) detailPane() else listPane()
        }
        return
    }
    val p = LocalYedu.current
    val surface = LocalYeduSurface.current
    val density = LocalDensity.current
    val adaptiveInfo = currentWindowAdaptiveInfoV2()
    val verticalHinge = remember(adaptiveInfo.windowPosture) {
        adaptiveInfo.windowPosture.hingeList.firstOrNull { hinge ->
            hinge.isVertical && hinge.bounds.width > 0f
        }
    }
    var splitFraction by rememberSaveable { mutableFloatStateOf(0.45f) }

    BoxWithConstraints(modifier.fillMaxSize()) {
        val totalPx = with(density) { maxWidth.toPx() }.coerceAtLeast(1f)
        if (verticalHinge != null) {
            val leftWidthDp = with(density) { verticalHinge.bounds.left.coerceAtLeast(0f).toDp() }
            val hingeWidthDp = with(density) { verticalHinge.bounds.width.coerceAtLeast(12f).toDp() }
            Row(Modifier.fillMaxSize()) {
                Box(Modifier.width(leftWidthDp).fillMaxHeight()) { listPane() }
                Box(
                    Modifier
                        .width(hingeWidthDp)
                        .fillMaxHeight()
                        .background(if (surface.eink) p.base else p.crust),
                    contentAlignment = Alignment.Center,
                ) {
                    Box(
                        Modifier
                            .width(if (surface.eink) 1.5.dp else 1.dp)
                            .fillMaxHeight()
                            .background(p.border.copy(alpha = if (surface.eink) 1f else 0.5f)),
                    )
                }
                Box(Modifier.weight(1f).fillMaxHeight()) {
                    if (showDetail) detailPane() else emptyDetailPane()
                }
            }
        } else {
            val clampedSplit = splitFraction.coerceIn(0.36f, 0.64f)
            Row(Modifier.fillMaxSize()) {
                Box(Modifier.weight(clampedSplit).fillMaxHeight()) { listPane() }
                // Tactile draggable divider handle (wide hit area, slim visual hairline + pill grip).
                Box(
                    modifier = Modifier
                        .width(16.dp)
                        .fillMaxHeight()
                        .semantics { contentDescription = "Resize panes" }
                        .draggable(
                            orientation = Orientation.Horizontal,
                            state = rememberDraggableState { deltaPx ->
                                splitFraction = (splitFraction + deltaPx / totalPx).coerceIn(0.36f, 0.64f)
                            },
                        ),
                    contentAlignment = Alignment.Center,
                ) {
                    Box(
                        Modifier
                            .width(if (surface.eink) 1.5.dp else 1.dp)
                            .fillMaxHeight()
                            .background(p.border.copy(alpha = if (surface.eink) 1f else 0.55f)),
                    )
                    Box(
                        Modifier
                            .width(4.dp)
                            .height(36.dp)
                            .clip(CircleShape)
                            .background(if (surface.eink) p.text else p.border)
                            .let { m ->
                                if (surface.eink) m.border(1.dp, p.border, CircleShape) else m
                            },
                    )
                }
                Box(Modifier.weight(1f - clampedSplit).fillMaxHeight().padding(end = 2.dp)) {
                    if (showDetail) detailPane() else emptyDetailPane()
                }
            }
        }
    }
}
