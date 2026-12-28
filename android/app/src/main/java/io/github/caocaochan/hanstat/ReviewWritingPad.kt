package io.github.caocaochan.hanstat

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.caocaochan.hanstat.readerbridge.reviewCheckStroke
import io.github.caocaochan.hanstat.readerbridge.reviewDrawableChars
import io.github.caocaochan.hanstat.readerbridge.reviewLookupStrokesJson
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray

private const val GRID = 1024f

private fun parseStrokesJson(raw: String): List<List<Pair<Float, Float>>> {
    val arr = JSONArray(raw)
    return buildList(arr.length()) {
        for (i in 0 until arr.length()) {
            val s = arr.optJSONArray(i) ?: continue
            val pts = buildList(s.length()) {
                for (j in 0 until s.length()) {
                    val pt = s.optJSONArray(j) ?: continue
                    add(pt.optDouble(0).toFloat() to pt.optDouble(1).toFloat())
                }
            }
            if (pts.isNotEmpty()) add(pts)
        }
    }
}

private fun encodeStrokeJson(pts: List<Pair<Float, Float>>): String {
    val arr = JSONArray()
    for ((x, y) in pts) {
        arr.put(JSONArray().put(x.toDouble()).put(y.toDouble()))
    }
    return arr.toString()
}

private fun extractPrompt(card: ShownCard?, word: String): Pair<String, String> {
    if (card == null) return "" to ""
    var meaning = ""
    var reading = ""
    val blocks = card.question + card.answer
    for (b in blocks) {
        when (b) {
            is CardBlock.Word -> if (reading.isEmpty()) {
                val r = b.reading.joinToString("") { it.text }.trim()
                if (r.isNotEmpty()) reading = r
                else {
                    val ruby = b.lines.flatMap { it.spans }.mapNotNull { it.ruby }.joinToString(" ").trim()
                    if (ruby.isNotEmpty()) reading = ruby
                }
            }
            is CardBlock.Words -> {
                val txt = b.lines.joinToString(" ") { l -> l.spans.joinToString("") { it.text } }.trim()
                if (txt.isEmpty() || txt == word) continue
                if (meaning.isEmpty() && (b.style == CardStyle.Lead || b.style == CardStyle.Body)) {
                    meaning = txt.take(80)
                }
            }
            else -> Unit
        }
    }
    return meaning to reading
}

private class CharPadState {
    var expected by mutableStateOf<List<List<Pair<Float, Float>>>?>(null)
    var loaded by mutableStateOf(false)
    var doneStrokes by mutableIntStateOf(0)
    val drawn = mutableStateListOf<List<Pair<Float, Float>>>()
    var misses by mutableIntStateOf(0)
    var showHint by mutableStateOf(false)
    var feedback by mutableStateOf<String?>(null)

    val guided get() = expected != null
    val total get() = expected?.size ?: 0
    val complete get() = if (guided) doneStrokes >= total else drawn.isNotEmpty()
    val guidedComplete get() = guided && doneStrokes >= total
}

/**
 * Writing pad on a Review card (`docs/review-mockups/writing.png`) and
 * standalone Writing card front (`Own::Write`, `docs/review-plan.md` §9).
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun ReviewWritingPad(
    round: ReviewRound,
    word: String,
    card: ShownCard?,
    writingPrompt: WritingPromptData?,
    popup: PopupSettings,
    preferJa: Boolean,
    snapStrokes: Boolean,
    onPlaySound: (Int) -> Unit,
    onHintsChanged: (Int) -> Unit,
    close: () -> Unit,
    typography: ResolvedCardTypographyData? = null,
    readerFont: ReaderFont = ReaderFont.Serif,
    modifier: Modifier = Modifier,
) {
    val p = LocalYedu.current
    val scope = rememberCoroutineScope()
    val still = BuildConfig.EREADER_BUILD || p.isEInk || !LocalYeduMotion.current.enabled
    val standalone = writingPrompt != null
    val sessionKey = remember(round.turn, word, standalone) { "${round.turn}:$word:$standalone" }
    val chars = remember(sessionKey, writingPrompt) {
        if (writingPrompt != null) writingPrompt.targets else reviewDrawableChars(word)
    }
    var charIdx by remember(sessionKey) { mutableIntStateOf(0) }
    var hintsUsed by remember(sessionKey) { mutableIntStateOf(0) }
    val currentChar = chars.getOrNull(charIdx)
    val (fallbackMeaning, fallbackReading) = remember(card, word) { extractPrompt(card, word) }

    // Preserve drawn strokes & progress per character when switching slots.
    val slots = remember(sessionKey) { mutableStateMapOf<Int, CharPadState>() }
    val slot = slots.getOrPut(charIdx) { CharPadState() }
    val activeStroke = remember(sessionKey, charIdx) { ArrayList<Pair<Float, Float>>(64) }
    var activeStrokeVersion by remember(sessionKey, charIdx) { mutableIntStateOf(0) }

    LaunchedEffect(currentChar, preferJa, slot) {
        if (slot.loaded) return@LaunchedEffect
        if (currentChar == null) {
            slot.expected = null
            slot.loaded = true
            return@LaunchedEffect
        }
        val raw = withContext(Dispatchers.IO) {
            reviewLookupStrokesJson(currentChar, preferJa)
        }
        slot.expected = raw?.let(::parseStrokesJson)?.takeIf { it.isNotEmpty() }
        slot.loaded = true
    }

    val expected = slot.expected
    val doneStrokes = slot.doneStrokes
    val drawn = slot.drawn
    val showHint = slot.showHint
    val feedback = slot.feedback
    val guided = slot.guided
    val total = slot.total
    val complete = slot.guidedComplete
    val hintStroke = if (showHint && guided && !complete) expected?.getOrNull(doneStrokes) else null
    val remaining = if (showHint && guided && doneStrokes + 1 < total) expected?.drop(doneStrokes + 1).orEmpty() else emptyList()

    fun isSlotDone(idx: Int): Boolean = slots[idx]?.complete == true
    val allDone = chars.isNotEmpty() && chars.indices.all(::isSlotDone)
    fun nextIncomplete(): Int? {
        if (chars.size <= 1) return null
        val order = ((charIdx + 1) until chars.size) + (0 until charIdx)
        return order.firstOrNull { !isSlotDone(it) }
    }

    fun recordHint() {
        hintsUsed += 1
        onHintsChanged(hintsUsed)
    }

    var padSize by remember { mutableStateOf(IntSize.Zero) }

    fun toGrid(offset: Offset): Pair<Float, Float> {
        val w = padSize.width.coerceAtLeast(1).toFloat()
        val h = padSize.height.coerceAtLeast(1).toFloat()
        return (offset.x / w * GRID).coerceIn(0f, GRID) to (offset.y / h * GRID).coerceIn(0f, GRID)
    }

    fun submitStroke(pts: List<Pair<Float, Float>>) {
        if (pts.size < 2) return
        val exp = slot.expected
        if (exp == null) {
            slot.drawn.add(pts)
            slot.feedback = null
            return
        }
        val target = exp.getOrNull(slot.doneStrokes) ?: return
        when (reviewCheckStroke(encodeStrokeJson(pts), encodeStrokeJson(target))) {
            "matched" -> {
                slot.drawn.add(if (snapStrokes) target else pts)
                slot.doneStrokes += 1
                slot.misses = 0
                slot.showHint = false
                if (slot.doneStrokes >= exp.size) {
                    slot.feedback = "Complete!"
                    val next = if (standalone) nextIncomplete() else null
                    if (next != null) {
                        val fromIdx = charIdx
                        if (still) {
                            charIdx = next
                        } else {
                            scope.launch {
                                delay(450)
                                if (charIdx == fromIdx && slots[fromIdx]?.guidedComplete == true) {
                                    charIdx = next
                                }
                            }
                        }
                    }
                } else {
                    slot.feedback = null
                }
            }
            "backwards" -> {
                slot.misses += 1
                if (slot.misses >= 2 && !slot.showHint) {
                    slot.showHint = true
                    recordHint()
                }
                slot.feedback = "Try the other direction."
            }
            else -> {
                slot.misses += 1
                if (slot.misses >= 2 && !slot.showHint) {
                    slot.showHint = true
                    recordHint()
                }
                slot.feedback = if (slot.misses >= 2) "Follow the highlighted stroke." else "Try that stroke again."
            }
        }
    }

    val cardShape = RoundedCornerShape(18.dp)
    val padShape = RoundedCornerShape(14.dp)

    Column(
        modifier
            .widthIn(max = 460.dp)
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 6.dp)
            .clip(cardShape)
            .background(p.base)
            .border(1.dp, p.border, cardShape)
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        if (writingPrompt != null) {
            // Standalone Writing Card front header: badge + clozed sentence + reading/audio + meaning.
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                val badgeShape = RoundedCornerShape(999.dp)
                Text(
                    "Write it",
                    Modifier
                        .clip(badgeShape)
                        .background(if (p.isEInk) p.base else p.accent.copy(alpha = if (p.dark) 0.18f else 0.12f))
                        .border(1.dp, if (p.isEInk) p.text else p.accent.copy(alpha = 0.35f), badgeShape)
                        .padding(horizontal = 10.dp, vertical = 3.dp),
                    style = MaterialTheme.typography.labelSmall,
                    color = p.accentText,
                    fontWeight = FontWeight.Medium,
                )
                if (chars.size > 1) {
                    Text(
                        "Character ${charIdx + 1} of ${chars.size}",
                        style = MaterialTheme.typography.labelSmall,
                        color = p.muted,
                    )
                }
            }

            // Clozed sentence (or standalone blank slots when there is no sentence).
            FlowRow(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(2.dp, Alignment.CenterHorizontally),
                verticalArrangement = Arrangement.spacedBy(4.dp, Alignment.CenterVertically),
            ) {
                @Composable
                fun SlotPill(idx: Int, ch: String) {
                    val active = idx == charIdx
                    val done = isSlotDone(idx)
                    val slotShape = RoundedCornerShape(7.dp)
                    Box(
                        Modifier
                            .padding(horizontal = 2.dp)
                            .clip(slotShape)
                            .background(
                                when {
                                    p.isEInk -> p.base
                                    active -> p.accent.copy(alpha = if (p.dark) 0.22f else 0.14f)
                                    done -> p.green.copy(alpha = if (p.dark) 0.16f else 0.10f)
                                    else -> p.mantle
                                },
                            )
                            .border(
                                if (active) 1.5.dp else 1.dp,
                                when {
                                    p.isEInk && active -> p.text
                                    active -> p.accent
                                    done -> p.green.copy(alpha = 0.55f)
                                    else -> p.border
                                },
                                slotShape,
                            )
                            .clickable(role = Role.Button) { charIdx = idx }
                            .semantics {
                                selected = active
                                contentDescription = "Character ${idx + 1} of ${chars.size}, ${if (done) "completed $ch" else "blank"}"
                            }
                            .padding(horizontal = 7.dp, vertical = 2.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            if (done) ch else "＿",
                            fontSize = 20.sp,
                            fontWeight = FontWeight.SemiBold,
                            color = when {
                                active -> p.accentText
                                done -> if (p.isEInk) p.text else p.green
                                else -> p.muted
                            },
                        )
                    }
                }

                val sentSp = typography?.let { (it.part(CardPart.Sentence).size * it.scale).coerceIn(14f, 48f) } ?: 20f
                val sentFamily = typography?.let { t ->
                    val lang = card?.language ?: if (preferJa) BookLanguage.Japanese else BookLanguage.Simplified
                    when (val f = t.part(CardPart.Sentence).font) {
                        CardFontChoice.Auto, CardFontChoice.Reader -> androidx.compose.ui.text.font.FontFamily(NativeReaderLayoutEngine.typefaceFor(readerFont, false, lang))
                        CardFontChoice.Ui -> null
                        is CardFontChoice.Family -> ReaderTypefaces.typefaceForFamily(f.name, t.part(CardPart.Sentence).weight)?.let { androidx.compose.ui.text.font.FontFamily(it) }
                    }
                }
                if (writingPrompt.sentence.isNotEmpty()) {
                    for (piece in writingPrompt.sentence) {
                        when (piece) {
                            is PromptPieceData.Text -> Text(
                                piece.text,
                                fontSize = sentSp.sp,
                                lineHeight = (sentSp * 1.5f).sp,
                                fontFamily = sentFamily,
                                color = p.text,
                            )
                            is PromptPieceData.Slot -> SlotPill(piece.index, piece.ch)
                        }
                    }
                } else {
                    writingPrompt.targets.forEachIndexed { idx, ch -> SlotPill(idx, ch) }
                }
            }

            // Tone-coloured reading + word audio / TTS replay button.
            val canSpeak = writingPrompt.sounds.isNotEmpty() || writingPrompt.word.isNotBlank()
            if (writingPrompt.reading.isNotEmpty() || canSpeak) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    if (writingPrompt.reading.isNotEmpty()) {
                        val styled = buildAnnotatedString {
                            for (t in writingPrompt.reading) {
                                val col = if (!p.isEInk && t.tone > 0 && popup.toneColors) {
                                    popup.toneColor(t.tone, p)
                                } else {
                                    p.accentText
                                }
                                withStyle(SpanStyle(color = col)) { append(t.text) }
                            }
                        }
                        val readSp = typography?.let { (it.part(CardPart.Reading).size * it.scale).coerceIn(12f, 44f) } ?: 17f
                        Text(
                            styled,
                            fontSize = readSp.sp,
                            fontWeight = FontWeight.Medium,
                            textAlign = TextAlign.Center,
                        )
                    }
                    val firstSound = writingPrompt.sounds.firstOrNull()
                    if (firstSound != null) {
                        GlyphButton(Glyph.Sound, "Play pronunciation") { onPlaySound(firstSound) }
                    } else if (writingPrompt.word.isNotBlank()) {
                        GlyphButton(Glyph.Sound, "Play pronunciation") { round.play(true) }
                    }
                }
            }

            if (writingPrompt.meaning.isNotEmpty()) {
                val meanSp = typography?.let { (it.part(CardPart.Meaning).size * 0.85f * it.scale).coerceIn(12f, 36f) } ?: 14f
                Text(
                    writingPrompt.meaning,
                    style = MaterialTheme.typography.bodyMedium.copy(fontSize = meanSp.sp, lineHeight = (meanSp * 1.4f).sp),
                    color = p.muted,
                    textAlign = TextAlign.Center,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        } else {
            // On-demand practice pad header on any non-Writing card.
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.Top,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    if (fallbackMeaning.isNotEmpty()) {
                        Text(
                            fallbackMeaning,
                            style = MaterialTheme.typography.titleSmall,
                            color = p.text,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    if (fallbackReading.isNotEmpty()) {
                        Text(fallbackReading, style = MaterialTheme.typography.bodyMedium, color = p.accentText)
                    }
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    val badgeShape = RoundedCornerShape(999.dp)
                    Text(
                        "Write it",
                        Modifier
                            .clip(badgeShape)
                            .background(if (p.isEInk) p.base else p.accent.copy(alpha = if (p.dark) 0.18f else 0.12f))
                            .border(1.dp, if (p.isEInk) p.text else p.accent.copy(alpha = 0.35f), badgeShape)
                            .padding(horizontal = 10.dp, vertical = 3.dp),
                        style = MaterialTheme.typography.labelSmall,
                        color = p.accentText,
                        fontWeight = FontWeight.Medium,
                    )
                    GlyphButton(Glyph.Close, "Close writing pad", onClick = close)
                }
            }
        }

        if (chars.size > 1) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                chars.forEachIndexed { idx, ch ->
                    val selected = idx == charIdx
                    val slotDone = isSlotDone(idx)
                    val chipShape = RoundedCornerShape(8.dp)
                    Box(
                        Modifier
                            .clip(chipShape)
                            .background(
                                when {
                                    p.isEInk -> p.base
                                    selected -> p.accent.copy(alpha = if (p.dark) 0.2f else 0.14f)
                                    slotDone -> p.green.copy(alpha = if (p.dark) 0.14f else 0.10f)
                                    else -> p.surface
                                },
                            )
                            .border(
                                if (selected) 1.5.dp else 1.dp,
                                when {
                                    p.isEInk && selected -> p.text
                                    selected -> p.accent
                                    slotDone -> p.green.copy(alpha = 0.55f)
                                    else -> p.border
                                },
                                chipShape,
                            )
                            .clickable(role = Role.Button) { charIdx = idx }
                            .semantics {
                                this.selected = selected
                                contentDescription = "Character ${idx + 1} of ${chars.size}, ${if (slotDone) "completed $ch" else "not yet written"}"
                            }
                            .padding(horizontal = 10.dp, vertical = 5.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        val fg = when {
                            selected -> p.accentText
                            slotDone -> if (p.isEInk) p.text else p.green
                            else -> p.muted
                        }
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(3.dp),
                        ) {
                            if (slotDone) Symbol(Glyph.Confirm, fg, 13)
                            Text(
                                when {
                                    slotDone -> ch
                                    round.state.answered -> ch
                                    else -> "${idx + 1}"
                                },
                                style = MaterialTheme.typography.labelMedium,
                                color = fg,
                                fontWeight = if (selected || slotDone) FontWeight.SemiBold else FontWeight.Normal,
                            )
                        }
                    }
                }
            }
        }

        val ink = p.text
        val accent = if (p.isEInk) p.text else p.accent
        val ghost = if (p.isEInk) p.muted.copy(alpha = 0.22f) else p.accent.copy(alpha = if (p.dark) 0.22f else 0.16f)
        val gridCol = p.border.copy(alpha = if (p.isEInk) 0.7f else 0.55f)

        val canvasDesc = when {
            complete -> "Writing canvas, character complete"
            guided -> "Writing canvas, stroke ${doneStrokes + 1} of $total"
            else -> "Writing canvas, freehand practice"
        }
        Box(
            Modifier
                .fillMaxWidth()
                .widthIn(max = 320.dp)
                .aspectRatio(1f)
                .clip(padShape)
                .background(if (p.isEInk) p.base else p.mantle)
                .border(1.dp, p.border, padShape)
                .semantics { contentDescription = canvasDesc }
                .onSizeChanged { padSize = it }
                .pointerInput(sessionKey, charIdx, expected, doneStrokes, snapStrokes) {
                    detectDragGestures(
                        onDragStart = { start ->
                            activeStroke.clear()
                            activeStroke.add(toGrid(start))
                            activeStrokeVersion++
                        },
                        onDrag = { change, _ ->
                            change.consume()
                            val pt = toGrid(change.position)
                            val last = activeStroke.lastOrNull()
                            if (last == null || (pt.first - last.first) * (pt.first - last.first) + (pt.second - last.second) * (pt.second - last.second) >= 36f) {
                                activeStroke.add(pt)
                                activeStrokeVersion++
                            }
                        },
                        onDragEnd = {
                            val finished = activeStroke.toList()
                            activeStroke.clear()
                            activeStrokeVersion++
                            submitStroke(finished)
                        },
                        onDragCancel = {
                            activeStroke.clear()
                            activeStrokeVersion++
                        },
                    )
                },
        ) {
            fun buildSmoothedPath(pts: List<Pair<Float, Float>>, w: Float, h: Float): Path? {
                if (pts.size < 2 || w <= 0f || h <= 0f) return null
                val clean = ArrayList<Pair<Float, Float>>(pts.size)
                for ((gx, gy) in pts) {
                    val sx = gx / GRID * w
                    val sy = gy / GRID * h
                    val last = clean.lastOrNull()
                    if (last == null || (sx - last.first) * (sx - last.first) + (sy - last.second) * (sy - last.second) >= 1.5f) {
                        clean.add(sx to sy)
                    }
                }
                if (clean.size < 2) return null
                val path = Path()
                path.moveTo(clean[0].first, clean[0].second)
                if (clean.size == 2) {
                    path.lineTo(clean[1].first, clean[1].second)
                } else {
                    for (k in 1 until clean.size - 1) {
                        val prev = clean[k - 1]
                        val curr = clean[k]
                        val next = clean[k + 1]
                        val ux = curr.first - prev.first
                        val uy = curr.second - prev.second
                        val vx = next.first - curr.first
                        val vy = next.second - curr.second
                        val ulen = kotlin.math.hypot(ux, uy).coerceAtLeast(1e-4f)
                        val vlen = kotlin.math.hypot(vx, vy).coerceAtLeast(1e-4f)
                        val cosTurn = (ux * vx + uy * vy) / (ulen * vlen)
                        if (cosTurn < 0.30f) {
                            path.lineTo(curr.first, curr.second)
                        } else {
                            val tx = if (k == clean.size - 2) next.first else (curr.first + next.first) * 0.5f
                            val ty = if (k == clean.size - 2) next.second else (curr.second + next.second) * 0.5f
                            path.quadraticTo(curr.first, curr.second, tx, ty)
                        }
                    }
                    path.lineTo(clean.last().first, clean.last().second)
                }
                return path
            }
            val padW = padSize.width.toFloat()
            val padH = padSize.height.toFloat()
            val remainingPaths = remember(remaining, padW, padH) { remaining.mapNotNull { buildSmoothedPath(it, padW, padH) } }
            val drawnPaths = remember(drawn, drawn.size, padW, padH) { drawn.mapNotNull { buildSmoothedPath(it, padW, padH) } }
            val hintPath = remember(hintStroke, padW, padH) { hintStroke?.let { buildSmoothedPath(it, padW, padH) } }
            Canvas(Modifier.fillMaxSize()) {
                @Suppress("UNUSED_EXPRESSION")
                activeStrokeVersion // subscribe Canvas draw pass to in-place activeStroke appends
                val w = size.width
                val h = size.height
                val dash = PathEffect.dashPathEffect(floatArrayOf(6.dp.toPx(), 6.dp.toPx()))
                drawLine(gridCol, Offset(8.dp.toPx(), h / 2f), Offset(w - 8.dp.toPx(), h / 2f), 1.dp.toPx(), pathEffect = dash)
                drawLine(gridCol, Offset(w / 2f, 8.dp.toPx()), Offset(w / 2f, h - 8.dp.toPx()), 1.dp.toPx(), pathEffect = dash)

                val strokePx = (w * 0.034f).coerceIn(6.5.dp.toPx(), 13.dp.toPx())
                val style = Stroke(width = strokePx, cap = StrokeCap.Round, join = StrokeJoin.Round)
                for (path in remainingPaths) drawPath(path, ghost, style = style)
                for (path in drawnPaths) drawPath(path, ink, style = style)
                hintPath?.let { drawPath(it, accent, style = style) }
                if (activeStroke.size >= 2) {
                    buildSmoothedPath(activeStroke, w, h)?.let { drawPath(it, accent, style = style) }
                }
            }

            hintStroke?.firstOrNull()?.let { (gx, gy) ->
                if (padSize.width > 0 && padSize.height > 0) {
                    val num = doneStrokes + 1
                    Box(
                        Modifier
                            .align(Alignment.TopStart)
                            .padding(
                                start = ((gx / GRID) * (padSize.width / androidx.compose.ui.platform.LocalDensity.current.density) - 11f).coerceAtLeast(2f).dp,
                                top = ((gy / GRID) * (padSize.height / androidx.compose.ui.platform.LocalDensity.current.density) - 11f).coerceAtLeast(2f).dp,
                            )
                            .size(22.dp)
                            .clip(CircleShape)
                            .background(p.base)
                            .border(1.dp, accent, CircleShape),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text("$num", fontSize = 11.sp, fontWeight = FontWeight.SemiBold, color = p.accentText)
                    }
                }
            }
        }

        val status = when {
            standalone && allDone -> "Ready — tap Show answer"
            guided && complete -> "All $total strokes done"
            guided -> "Stroke ${doneStrokes + 1} of $total"
            else -> "Freehand pad"
        }
        Text(
            feedback ?: status,
            style = MaterialTheme.typography.bodySmall,
            color = when {
                standalone && allDone -> if (p.isEInk) p.text else p.green
                feedback != null -> p.accentText
                else -> p.muted
            },
            fontWeight = FontWeight.Medium,
        )

        // Compact icon row matching `writing.png` phone mockup.
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            if (guided) {
                GlyphButton(Glyph.Hint, "Show next stroke", enabled = !complete) {
                    if (!slot.showHint) {
                        slot.showHint = true
                        recordHint()
                    }
                    slot.feedback = null
                }
            } else {
                nextIncomplete()?.let { nextIdx ->
                    ReviewButton("Next (${nextIdx + 1}/${chars.size})") { charIdx = nextIdx }
                }
            }
            GlyphButton(Glyph.Undo, "Undo stroke", enabled = drawn.isNotEmpty()) {
                if (slot.drawn.isNotEmpty()) {
                    slot.drawn.removeAt(slot.drawn.lastIndex)
                    if (slot.guided) slot.doneStrokes = (slot.doneStrokes - 1).coerceAtLeast(0)
                    slot.misses = 0
                    slot.showHint = false
                    slot.feedback = null
                }
            }
            GlyphButton(Glyph.Eraser, "Clear", enabled = drawn.isNotEmpty()) {
                slot.drawn.clear()
                slot.doneStrokes = 0
                slot.misses = 0
                slot.showHint = false
                slot.feedback = null
            }
        }
    }
}
