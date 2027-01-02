package io.github.caocaochan.hanstat

import androidx.activity.BackEventCompat
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.lerp
import androidx.compose.ui.zIndex
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.launch

/**
 * Material 3 predictive-back progress curve (matches Android's `MaterialBackAnimationHelper`
 * `PathInterpolator(0.1f, 0.1f, 0f, 1f)`): quick initial touch response with gentle resistance.
 */
internal val PredictiveBackProgressEasing = CubicBezierEasing(0.1f, 0.1f, 0f, 1f)

/** Material 3 Emphasized Decelerate curve for entering and settling screen transitions. */
internal val EmphasizedDecelerateEasing = CubicBezierEasing(0.05f, 0.7f, 0.1f, 1.0f)

internal enum class ScreenTransitionKind {
    Push,
    Pop,
    TabSwitch,
    Instant,
}

internal sealed interface ActiveScreenTransition<S> {
    val from: S
    val to: S

    /** Seamless post-commit continuation from the exact release point of a predictive back drag. */
    data class PredictiveCommit<S>(
        override val from: S,
        override val to: S,
        val swipeEdge: Int,
        val startProgress: Float,
        val startTouchYNorm: Float,
    ) : ActiveScreenTransition<S>

    /** Non-gesture navigation transition (forward push, back button tap, or tab switch). */
    data class Programmatic<S>(
        override val from: S,
        override val to: S,
        val kind: ScreenTransitionKind,
    ) : ActiveScreenTransition<S>
}

/**
 * Drives interactive Material 3 predictive-back scaling/sliding (pre-commit drag, smooth cancel,
 * seamless post-commit continuation) alongside programmatic Shared Axis X / Fade Through transitions.
 *
 * All per-frame motion values are read strictly inside `graphicsLayer` / `drawWithContent` so
 * dragging and animating never recompose either screen.
 */
@Stable
internal class ScreenTransitionController<S>(
    initialScreen: S,
    private val hostScope: CoroutineScope,
) {
    internal var settledScreen: S = initialScreen
    internal var peekTarget by mutableStateOf<S?>(null)
    internal var peekEdge by mutableIntStateOf(BackEventCompat.EDGE_LEFT)
    internal val dragProgress = Animatable(0f)
    internal val dragTouchYNorm = Animatable(0f)

    internal var activeTransition by mutableStateOf<ActiveScreenTransition<S>?>(null)
    internal var transitionSeq by mutableIntStateOf(0)
    internal var animStartedSeq by mutableIntStateOf(0)
    internal val animProgress = Animatable(0f)

    internal var containerHeightPx: Float = 1f
    private var cancelJob: Job? = null

    /**
     * Reconciles the committed [target] screen synchronously during composition (before Frame 0
     * draws) so programmatic transitions start cleanly at progress 0 with zero 1-frame flash.
     */
    internal fun syncTarget(
        target: S,
        classify: (from: S, to: S) -> ScreenTransitionKind,
    ) {
        if (target == settledScreen) return
        val prev = settledScreen
        settledScreen = target

        val current = activeTransition
        if (current is ActiveScreenTransition.PredictiveCommit && current.to == target) {
            // Already handed off seamlessly from handlePredictiveBack().
            return
        }

        cancelJob?.cancel()
        cancelJob = null
        peekTarget = null

        val kind = if (current is ActiveScreenTransition.PredictiveCommit) {
            // Predicted target differed from actual commit target; fall back to clean pop.
            ScreenTransitionKind.Pop
        } else {
            classify(prev, target)
        }

        if (kind == ScreenTransitionKind.Instant) {
            activeTransition = null
        } else {
            transitionSeq++
            activeTransition = ActiveScreenTransition.Programmatic(
                from = prev,
                to = target,
                kind = kind,
            )
        }
    }

    /** Snaps immediately to [target], clearing any active drag or animation. */
    internal fun snapImmediate(target: S) {
        cancelJob?.cancel()
        cancelJob = null
        settledScreen = target
        peekTarget = null
        activeTransition = null
        hostScope.launch {
            dragProgress.snapTo(0f)
            dragTouchYNorm.snapTo(0f)
        }
    }

    /**
     * Collects a [PredictiveBackHandler] progress flow, animating the outgoing screen interactively
     * in the swipe direction while revealing [predictTarget] underneath, then continuing smoothly
     * on commit or settling smoothly back to full screen on cancel.
     */
    internal suspend fun handlePredictiveBack(
        progressFlow: Flow<BackEventCompat>,
        predictTarget: () -> S?,
        onCommit: () -> Unit,
    ) {
        cancelJob?.cancel()
        cancelJob = null

        val target = predictTarget()
        var initialTouchY: Float? = null
        var lastEdge = BackEventCompat.EDGE_LEFT
        var lastTouchYNorm = 0f

        try {
            progressFlow.collect { event ->
                if (activeTransition != null) {
                    activeTransition = null
                }
                if (target != null && target != settledScreen) {
                    peekTarget = target
                }
                lastEdge = event.swipeEdge
                peekEdge = lastEdge
                val startY = initialTouchY ?: event.touchY.also { initialTouchY = it }
                val denom = (containerHeightPx * 0.45f).coerceAtLeast(1f)
                lastTouchYNorm = ((event.touchY - startY) / denom).coerceIn(-1f, 1f)
                dragTouchYNorm.snapTo(lastTouchYNorm)
                val eased = PredictiveBackProgressEasing.transform(event.progress.coerceIn(0f, 1f))
                dragProgress.snapTo(eased)
            }

            // Gesture committed: hand off from the exact release point with zero snap.
            val releaseProgress = dragProgress.value
            val outgoing = settledScreen
            if (target != null && target != outgoing && releaseProgress > 0.001f) {
                transitionSeq++
                activeTransition = ActiveScreenTransition.PredictiveCommit(
                    from = outgoing,
                    to = target,
                    swipeEdge = lastEdge,
                    startProgress = releaseProgress,
                    startTouchYNorm = lastTouchYNorm,
                )
                peekTarget = null
                dragProgress.snapTo(0f)
                dragTouchYNorm.snapTo(0f)
                onCommit()
            } else {
                // Committed with zero drag progress (e.g. 3-button or hardware back).
                peekTarget = null
                dragProgress.snapTo(0f)
                dragTouchYNorm.snapTo(0f)
                onCommit()
            }
        } catch (_: CancellationException) {
            // Cancelled gesture: smoothly spring the card back to full-screen on hostScope
            // (PredictiveBackHandler's own coroutine is already cancelled here).
            if (dragProgress.value > 0.001f) {
                cancelJob = hostScope.launch {
                    val settleSpec = spring<Float>(
                        dampingRatio = Spring.DampingRatioNoBouncy,
                        stiffness = Spring.StiffnessMediumLow,
                    )
                    coroutineScope {
                        launch { dragProgress.animateTo(0f, settleSpec) }
                        launch { dragTouchYNorm.animateTo(0f, settleSpec) }
                    }
                    peekTarget = null
                }
            } else {
                peekTarget = null
            }
        }
    }
}

@Composable
internal fun <S> rememberScreenTransitionController(
    initialScreen: S,
): ScreenTransitionController<S> {
    val scope = rememberCoroutineScope()
    return remember { ScreenTransitionController(initialScreen, scope) }
}

private const val PREDICTIVE_MIN_SCALE = 0.90f
private const val PREDICTIVE_EXIT_SCALE = 0.84f
private const val PREDICTIVE_UNDER_SCRIM_START = 0.20f
private const val PREDICTIVE_UNDER_SCRIM_MID = 0.08f

private val PREDICTIVE_EDGE_MARGIN = 8.dp
private val PREDICTIVE_MAX_CORNER_RADIUS = 28.dp
private val PREDICTIVE_MAX_SHADOW = 16.dp
private val PREDICTIVE_VERTICAL_SHIFT = 8.dp
private val PREDICTIVE_UNDER_PARALLAX = 16.dp
private val PREDICTIVE_COMMIT_SLIDE_OUT = 72.dp

private val SHARED_AXIS_ENTER_OFFSET = 40.dp
private val SHARED_AXIS_EXIT_OFFSET = 48.dp
private val SHARED_AXIS_UNDER_OFFSET = 22.dp

/**
 * Renders [targetScreen] with interactive Material 3 predictive-back scaling/sliding and smooth
 * Shared Axis X / Fade Through transitions.
 *
 * Uses stable `key(screen)` slots inside a single `Box` so screens never remount between the
 * predictive-back drag phase and the post-commit exit phase.
 */
@Composable
internal fun <S> ScreenTransitionHost(
    targetScreen: S,
    controller: ScreenTransitionController<S>,
    classify: (from: S, to: S) -> ScreenTransitionKind,
    backdropColor: Color,
    cardOutlineColor: Color,
    modifier: Modifier = Modifier,
    content: @Composable (screen: S, isCurrent: Boolean) -> Unit,
) {
    controller.syncTarget(targetScreen, classify)

    LaunchedEffect(controller.transitionSeq) {
        val active = controller.activeTransition ?: return@LaunchedEffect
        val seq = controller.transitionSeq
        controller.animProgress.snapTo(0f)
        controller.animStartedSeq = seq
        val spec = when (active) {
            is ActiveScreenTransition.PredictiveCommit -> tween<Float>(
                durationMillis = 220,
                easing = EmphasizedDecelerateEasing,
            )
            is ActiveScreenTransition.Programmatic -> when (active.kind) {
                ScreenTransitionKind.Push -> tween<Float>(260, easing = EmphasizedDecelerateEasing)
                ScreenTransitionKind.Pop -> tween<Float>(240, easing = EmphasizedDecelerateEasing)
                ScreenTransitionKind.TabSwitch -> tween<Float>(180, easing = FastOutSlowInEasing)
                ScreenTransitionKind.Instant -> snap<Float>()
            }
        }
        controller.animProgress.animateTo(1f, spec)
        if (controller.transitionSeq == seq) {
            controller.activeTransition = null
        }
    }

    val active = controller.activeTransition
    val peek = controller.peekTarget

    // Ordered bottom-to-top, preserving identical screen key order across drag -> commit!
    val layers: List<S> = when {
        peek != null && peek != targetScreen -> listOf(peek, targetScreen)
        active != null && active.from != active.to -> when (active) {
            is ActiveScreenTransition.PredictiveCommit -> listOf(active.to, active.from)
            is ActiveScreenTransition.Programmatic -> when (active.kind) {
                ScreenTransitionKind.Pop -> listOf(active.to, active.from)
                ScreenTransitionKind.Push,
                ScreenTransitionKind.TabSwitch,
                ScreenTransitionKind.Instant,
                -> listOf(active.from, active.to)
            }
        }
        else -> listOf(targetScreen)
    }

    Box(
        modifier = modifier
            .fillMaxSize()
            .background(backdropColor)
            .onSizeChanged { size ->
                if (size.height > 0) controller.containerHeightPx = size.height.toFloat()
            },
    ) {
        layers.forEachIndexed { index, screen ->
            val isTopLayer = index == layers.lastIndex
            val isMultiLayer = layers.size > 1
            key(screen) {
                val layerModifier = if (!isMultiLayer) {
                    Modifier.fillMaxSize()
                } else {
                    Modifier
                        .fillMaxSize()
                        .zIndex(if (isTopLayer) 1f else 0f)
                        .graphicsLayer {
                            val q = if (controller.animStartedSeq == controller.transitionSeq) {
                                controller.animProgress.value
                            } else {
                                0f
                            }
                            when {
                                peek != null && peek != targetScreen -> {
                                    val p = controller.dragProgress.value
                                    val fromLeft = controller.peekEdge == BackEventCompat.EDGE_LEFT
                                    val marginPx = PREDICTIVE_EDGE_MARGIN.toPx()
                                    val parallaxPx = PREDICTIVE_UNDER_PARALLAX.toPx()
                                    if (isTopLayer) {
                                        val s = lerp(1f, PREDICTIVE_MIN_SCALE, p)
                                        scaleX = s
                                        scaleY = s
                                        // Pivot on the edge opposite to the swipe so the screen moves
                                        // in the exact direction of the finger while scaling to 90%.
                                        transformOrigin = TransformOrigin(if (fromLeft) 1f else 0f, 0.5f)
                                        translationX = (if (fromLeft) -marginPx else marginPx) * p
                                        translationY = controller.dragTouchYNorm.value * PREDICTIVE_VERTICAL_SHIFT.toPx() * p
                                        val cornerPx = PREDICTIVE_MAX_CORNER_RADIUS.toPx() * p
                                        if (cornerPx > 0.5f) {
                                            shape = RoundedCornerShape(cornerPx)
                                            clip = true
                                            shadowElevation = PREDICTIVE_MAX_SHADOW.toPx() * p
                                        } else {
                                            clip = false
                                            shadowElevation = 0f
                                        }
                                        alpha = 1f
                                    } else {
                                        // Keep the revealed screen full-bleed so its top/bottom bars stay flush.
                                        scaleX = 1f
                                        scaleY = 1f
                                        transformOrigin = TransformOrigin.Center
                                        // Gentle parallax entering in the same direction as the finger.
                                        translationX = (if (fromLeft) -parallaxPx else parallaxPx) * (1f - p * 0.6f)
                                        translationY = 0f
                                        clip = false
                                        shadowElevation = 0f
                                        alpha = 1f
                                    }
                                }
                                active is ActiveScreenTransition.PredictiveCommit -> {
                                    val startP = active.startProgress
                                    val fromLeft = active.swipeEdge == BackEventCompat.EDGE_LEFT
                                    val marginPx = PREDICTIVE_EDGE_MARGIN.toPx()
                                    val slideOutPx = PREDICTIVE_COMMIT_SLIDE_OUT.toPx()
                                    val parallaxPx = PREDICTIVE_UNDER_PARALLAX.toPx()
                                    if (isTopLayer) {
                                        val startScale = lerp(1f, PREDICTIVE_MIN_SCALE, startP)
                                        val s = lerp(startScale, PREDICTIVE_EXIT_SCALE, q)
                                        scaleX = s
                                        scaleY = s
                                        transformOrigin = TransformOrigin(if (fromLeft) 1f else 0f, 0.5f)
                                        val startTx = (if (fromLeft) -marginPx else marginPx) * startP
                                        val targetTx = if (fromLeft) slideOutPx else -slideOutPx
                                        translationX = lerp(startTx, targetTx, q)
                                        val startTy = active.startTouchYNorm * PREDICTIVE_VERTICAL_SHIFT.toPx() * startP
                                        translationY = lerp(startTy, 0f, q)
                                        val startCornerPx = PREDICTIVE_MAX_CORNER_RADIUS.toPx() * startP
                                        val cornerPx = lerp(startCornerPx, PREDICTIVE_MAX_CORNER_RADIUS.toPx(), q)
                                        if (cornerPx > 0.5f) {
                                            shape = RoundedCornerShape(cornerPx)
                                            clip = true
                                            shadowElevation = lerp(PREDICTIVE_MAX_SHADOW.toPx() * startP, 0f, q)
                                        } else {
                                            clip = false
                                            shadowElevation = 0f
                                        }
                                        alpha = (1f - q / 0.85f).coerceIn(0f, 1f)
                                    } else {
                                        scaleX = 1f
                                        scaleY = 1f
                                        transformOrigin = TransformOrigin.Center
                                        val startTx = (if (fromLeft) -parallaxPx else parallaxPx) * (1f - startP * 0.6f)
                                        translationX = lerp(startTx, 0f, q)
                                        translationY = 0f
                                        clip = false
                                        shadowElevation = 0f
                                        alpha = 1f
                                    }
                                }
                                active is ActiveScreenTransition.Programmatic -> {
                                    when (active.kind) {
                                        ScreenTransitionKind.Pop -> {
                                            if (isTopLayer) {
                                                val s = lerp(1f, 0.93f, q)
                                                scaleX = s
                                                scaleY = s
                                                transformOrigin = TransformOrigin.Center
                                                translationX = lerp(0f, SHARED_AXIS_EXIT_OFFSET.toPx(), q)
                                                translationY = 0f
                                                val cornerPx = lerp(0f, 20.dp.toPx(), q)
                                                if (cornerPx > 0.5f) {
                                                    shape = RoundedCornerShape(cornerPx)
                                                    clip = true
                                                    shadowElevation = lerp(10.dp.toPx(), 0f, q)
                                                } else {
                                                    clip = false
                                                    shadowElevation = 0f
                                                }
                                                alpha = (1f - q / 0.75f).coerceIn(0f, 1f)
                                            } else {
                                                scaleX = 1f
                                                scaleY = 1f
                                                transformOrigin = TransformOrigin.Center
                                                translationX = lerp(-SHARED_AXIS_UNDER_OFFSET.toPx(), 0f, q)
                                                translationY = 0f
                                                clip = false
                                                shadowElevation = 0f
                                                alpha = 1f
                                            }
                                        }
                                        ScreenTransitionKind.Push -> {
                                            if (isTopLayer) {
                                                scaleX = 1f
                                                scaleY = 1f
                                                transformOrigin = TransformOrigin.Center
                                                translationX = lerp(SHARED_AXIS_ENTER_OFFSET.toPx(), 0f, q)
                                                translationY = 0f
                                                clip = false
                                                shadowElevation = 0f
                                                alpha = (q / 0.55f).coerceIn(0f, 1f)
                                            } else {
                                                scaleX = 1f
                                                scaleY = 1f
                                                transformOrigin = TransformOrigin.Center
                                                translationX = lerp(0f, -SHARED_AXIS_UNDER_OFFSET.toPx(), q)
                                                translationY = 0f
                                                clip = false
                                                shadowElevation = 0f
                                                alpha = 1f
                                            }
                                        }
                                        ScreenTransitionKind.TabSwitch -> {
                                            scaleX = 1f
                                            scaleY = 1f
                                            transformOrigin = TransformOrigin.Center
                                            translationX = 0f
                                            translationY = 0f
                                            clip = false
                                            shadowElevation = 0f
                                            alpha = if (isTopLayer) q else 1f
                                        }
                                        ScreenTransitionKind.Instant -> {
                                            scaleX = 1f
                                            scaleY = 1f
                                            translationX = 0f
                                            translationY = 0f
                                            clip = false
                                            shadowElevation = 0f
                                            alpha = 1f
                                        }
                                    }
                                }
                            }
                        }
                        .drawWithContent {
                            drawContent()
                            val q = if (controller.animStartedSeq == controller.transitionSeq) {
                                controller.animProgress.value
                            } else {
                                0f
                            }
                            if (!isTopLayer) {
                                val scrimAlpha = when {
                                    peek != null && peek != targetScreen ->
                                        lerp(PREDICTIVE_UNDER_SCRIM_START, PREDICTIVE_UNDER_SCRIM_MID, controller.dragProgress.value)
                                    active is ActiveScreenTransition.PredictiveCommit -> {
                                        val startScrim = lerp(
                                            PREDICTIVE_UNDER_SCRIM_START,
                                            PREDICTIVE_UNDER_SCRIM_MID,
                                            active.startProgress,
                                        )
                                        lerp(startScrim, 0f, q)
                                    }
                                    active is ActiveScreenTransition.Programmatic && active.kind == ScreenTransitionKind.Pop ->
                                        lerp(0.12f, 0f, q)
                                    active is ActiveScreenTransition.Programmatic && active.kind == ScreenTransitionKind.Push ->
                                        lerp(0f, 0.12f, q)
                                    else -> 0f
                                }
                                if (scrimAlpha > 0.002f) {
                                    drawRect(Color.Black.copy(alpha = scrimAlpha))
                                }
                            } else {
                                // Crisp subtle rim on the detached rounded card so dark/OLED themes keep a clear edge.
                                val rimStrength = when {
                                    peek != null && peek != targetScreen -> controller.dragProgress.value
                                    active is ActiveScreenTransition.PredictiveCommit ->
                                        lerp(active.startProgress, 0f, q)
                                    else -> 0f
                                }
                                if (rimStrength > 0.02f) {
                                    val cornerPx = when {
                                        peek != null && peek != targetScreen ->
                                            PREDICTIVE_MAX_CORNER_RADIUS.toPx() * controller.dragProgress.value
                                        active is ActiveScreenTransition.PredictiveCommit ->
                                            lerp(
                                                PREDICTIVE_MAX_CORNER_RADIUS.toPx() * active.startProgress,
                                                PREDICTIVE_MAX_CORNER_RADIUS.toPx(),
                                                q,
                                            )
                                        else -> 0f
                                    }
                                    drawRoundRect(
                                        color = cardOutlineColor.copy(alpha = 0.28f * rimStrength),
                                        cornerRadius = CornerRadius(cornerPx, cornerPx),
                                        style = Stroke(width = 1.dp.toPx()),
                                    )
                                }
                            }
                        }
                }
                Box(layerModifier) {
                    content(screen, screen == targetScreen && peek == null)
                }
            }
        }
    }
}
