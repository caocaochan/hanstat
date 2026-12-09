package io.github.caocaochan.hanstat

import android.content.Context
import android.graphics.Bitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign as ComposeTextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import kotlinx.coroutines.delay
import kotlin.math.abs
import kotlin.math.roundToInt

internal const val VN_DIALOGUE_CAP = 240

internal enum class VnGrouping(val label: String, val sentenceCount: Int?) {
    OneSentence("1 sentence", 1),
    TwoSentences("2 sentences", 2),
    ThreeSentences("3 sentences", 3),
    Paragraph("Paragraph", null),
}

internal enum class VnPlacement(val label: String) {
    Center("Center"),
    Bottom("Bottom"),
}

/** All 9 desktop Visual Novel settings (`src/reader/vn.rs` `VnSettings`). */
internal data class VnSettings(
    val grouping: VnGrouping = VnGrouping.OneSentence,
    val keepDialogue: Boolean = true,
    val placement: VnPlacement = VnPlacement.Center,
    val contextLines: Int = 1,
    val typewriter: Boolean = true,
    val revealCps: Float = 50f,
    val clickToAdvance: Boolean = true,
    val sceneIllustrations: Boolean = true,
    val voiceOnStep: Boolean = false,
)

internal class VnSettingsStore(context: Context) {
    private val prefs = context.getSharedPreferences("reader", Context.MODE_PRIVATE)

    fun load(): VnSettings {
        val grouping = prefs.getString("vn_grouping", null)?.let { n -> VnGrouping.entries.firstOrNull { it.name == n } }
            ?: VnGrouping.OneSentence
        val placement = prefs.getString("vn_placement", null)?.let { n -> VnPlacement.entries.firstOrNull { it.name == n } }
            ?: VnPlacement.Center
        return VnSettings(
            grouping = grouping,
            keepDialogue = prefs.getBoolean("vn_keep_dialogue", true),
            placement = placement,
            contextLines = prefs.getInt("vn_context_lines", 1).coerceIn(0, 2),
            typewriter = prefs.getBoolean("vn_typewriter", true),
            revealCps = prefs.getFloat("vn_reveal_cps", 50f).coerceIn(15f, 120f),
            clickToAdvance = prefs.getBoolean("vn_click_to_advance", true),
            sceneIllustrations = prefs.getBoolean("vn_scene_illustrations", true),
            voiceOnStep = prefs.getBoolean("vn_voice_on_step", false),
        )
    }

    fun save(settings: VnSettings) {
        prefs.edit {
            putString("vn_grouping", settings.grouping.name)
            putBoolean("vn_keep_dialogue", settings.keepDialogue)
            putString("vn_placement", settings.placement.name)
            putInt("vn_context_lines", settings.contextLines.coerceIn(0, 2))
            putBoolean("vn_typewriter", settings.typewriter)
            putFloat("vn_reveal_cps", settings.revealCps.coerceIn(15f, 120f))
            putBoolean("vn_click_to_advance", settings.clickToAdvance)
            putBoolean("vn_scene_illustrations", settings.sceneIllustrations)
            putBoolean("vn_voice_on_step", settings.voiceOnStep)
        }
    }
}

internal sealed class VnSlide {
    abstract val utf16Start: Int
    abstract val utf16End: Int
    abstract val sceneBreak: Boolean
    abstract val sceneImage: Bitmap?
    abstract val previewText: String

    data class Text(
        val paragraphIndex: Int,
        val localStart: Int,
        val localEnd: Int,
        override val utf16Start: Int,
        override val utf16End: Int,
        val text: String,
        val spoilerText: String? = null,
        val spoilerIndex: Int? = null,
        val isHeading: Boolean = false,
        val isDialogue: Boolean = false,
        override val sceneBreak: Boolean = false,
        override val sceneImage: Bitmap? = null,
    ) : VnSlide() {
        override val previewText: String get() = text
    }

    data class Image(
        val bitmap: Bitmap,
        override val utf16Start: Int,
        override val sceneBreak: Boolean = false,
        override val sceneImage: Bitmap? = bitmap,
    ) : VnSlide() {
        override val utf16End: Int get() = utf16Start
        override val previewText: String get() = "[Illustration]"
    }
}

private val VnSentenceEnders = setOf('。', '！', '？', '!', '?', '…', '．')
private val VnClosingQuotes = setOf('」', '』', '”', '’', '》', '）', '】', '"', '\'', ')')
private val VnOpeningQuotes = setOf('「', '『', '“', '‘', '"')

/**
 * Splits a single paragraph into sentence-bounded UTF-16 local ranges, preserving quoted dialogue
 * exchanges up to [VN_DIALOGUE_CAP] when [keepDialogue] is enabled (matching desktop `src/reader/vn.rs`).
 */
internal fun splitVnParagraphSentences(text: String, keepDialogue: Boolean): List<IntRange> {
    if (text.isBlank()) return emptyList()
    val sentences = mutableListOf<IntRange>()
    var quoteDepth = 0
    var sawEndInQuote = false
    var start = 0
    var i = 0
    while (i < text.length) {
        val ch = text[i]
        var closedQuoteToZero = false
        when (ch) {
            '「', '『', '“', '‘' -> {
                if (quoteDepth == 0) sawEndInQuote = false
                quoteDepth++
            }
            '」', '』', '”', '’' -> if (quoteDepth > 0) {
                quoteDepth--
                if (quoteDepth == 0) closedQuoteToZero = true
            }
            '"' -> if (quoteDepth > 0) {
                quoteDepth = 0
                closedQuoteToZero = true
            } else {
                sawEndInQuote = false
                quoteDepth = 1
            }
        }
        val isEnd = ch in VnSentenceEnders ||
            (ch == '.' && i + 1 < text.length && text[i + 1] == ' ')
        if (isEnd && quoteDepth > 0) sawEndInQuote = true
        val canCutHere = (isEnd && (!keepDialogue || quoteDepth == 0 || (i - start) >= VN_DIALOGUE_CAP)) ||
            (closedQuoteToZero && sawEndInQuote)
        if (canCutHere) {
            var end = i + 1
            // Consume consecutive end punctuation (e.g. ？！, ……) and closing quotes.
            while (end < text.length && (text[end] in VnSentenceEnders || text[end] in VnClosingQuotes)) {
                val c2 = text[end]
                if (c2 == '」' || c2 == '』' || c2 == '”' || c2 == '’') {
                    if (quoteDepth > 0) quoteDepth--
                }
                end++
            }
            val trimmedStart = (start until end).firstOrNull { !text[it].isWhitespace() }
            if (trimmedStart != null) {
                var trimmedEnd = end
                while (trimmedEnd > trimmedStart && text[trimmedEnd - 1].isWhitespace()) trimmedEnd--
                if (trimmedEnd > trimmedStart) sentences.add(trimmedStart until trimmedEnd)
            }
            sawEndInQuote = false
            start = end
            i = end
            continue
        }
        i++
    }
    if (start < text.length) {
        val trimmedStart = (start until text.length).firstOrNull { !text[it].isWhitespace() }
        if (trimmedStart != null) {
            var trimmedEnd = text.length
            while (trimmedEnd > trimmedStart && text[trimmedEnd - 1].isWhitespace()) trimmedEnd--
            if (trimmedEnd > trimmedStart) sentences.add(trimmedStart until trimmedEnd)
        }
    }
    return sentences
}

/** Slices a [ReaderChapter] into ordered [VnSlide]s (text + image + scene breaks + spoilers). */
internal fun buildVnSlides(chapter: ReaderChapter, settings: VnSettings): List<VnSlide> {
    val imported = chapter.source
    val fullBmp = imported?.illustration
    if (chapter.paragraphs.isEmpty() && fullBmp != null) {
        return listOf(VnSlide.Image(fullBmp, 0))
    }
    val illustrations = imported?.illustrations.orEmpty()
    val rules = imported?.rules.orEmpty()
    val styles = imported?.paragraphStyles.orEmpty()
    val spoilers = imported?.spoilerRanges.orEmpty()
    val slides = mutableListOf<VnSlide>()
    var imgCursor = 0
    var ruleCursor = 0
    var currentSceneImg: Bitmap? = null
    var pendingBreak = false

    fun emitImagesBefore(offset: Int) {
        while (imgCursor < illustrations.size && illustrations[imgCursor].offset <= offset) {
            val art = illustrations[imgCursor++]
            if (!art.bitmap.isRecycled && !art.inline) {
                currentSceneImg = art.bitmap
                slides.add(VnSlide.Image(art.bitmap, art.offset, pendingBreak, art.bitmap))
                pendingBreak = false
            }
        }
    }

    fun checkRulesBefore(offset: Int) {
        while (ruleCursor < rules.size && rules[ruleCursor].offset <= offset) {
            ruleCursor++
            pendingBreak = true
        }
    }

    val groupCount = settings.grouping.sentenceCount
    chapter.forEachParagraph { index, paraStart, paragraph ->
        emitImagesBefore(paraStart)
        checkRulesBefore(paraStart)
        if (paragraph.isBlank() || paragraph.all { it.isWhitespace() || it == '\u3000' || it == '\u00A0' }) {
            return@forEachParagraph
        }
        val paraEnd = paraStart + paragraph.length
        // If this entire paragraph is a DuChinese translation spoiler, attach it to the previous slide!
        val spoilerIdx = spoilers.indexOfFirst { paraStart >= it.first && paraEnd <= it.last + 1 }
        if (spoilerIdx >= 0) {
            val prev = slides.lastOrNull() as? VnSlide.Text
            if (prev != null && prev.spoilerText == null) {
                slides[slides.lastIndex] = prev.copy(spoilerText = paragraph.trim(), spoilerIndex = spoilerIdx)
                return@forEachParagraph
            }
        }

        val pStyle = styles[index]
        val isHeading = pStyle?.heading == true
        val ranges = if (groupCount == null || isHeading) {
            val s = paragraph.indexOfFirst { !it.isWhitespace() }.coerceAtLeast(0)
            val e = paragraph.indexOfLast { !it.isWhitespace() } + 1
            if (e > s) listOf(s until e) else emptyList()
        } else {
            val raw = splitVnParagraphSentences(paragraph, settings.keepDialogue)
            if (groupCount == 1) raw else raw.chunked(groupCount).map { chunk ->
                chunk.first().first..chunk.last().last
            }
        }
        for (range in ranges) {
            val sliceText = paragraph.substring(range.first, range.last + 1)
            val isDialogue = sliceText.firstOrNull()?.let { it in VnOpeningQuotes } == true
            slides.add(
                VnSlide.Text(
                    paragraphIndex = index,
                    localStart = range.first,
                    localEnd = range.last + 1,
                    utf16Start = paraStart + range.first,
                    utf16End = paraStart + range.last + 1,
                    text = sliceText,
                    isHeading = isHeading,
                    isDialogue = isDialogue,
                    sceneBreak = pendingBreak,
                    sceneImage = currentSceneImg,
                ),
            )
            pendingBreak = false
        }
    }
    emitImagesBefore(Int.MAX_VALUE)
    return slides
}

/** Find the slide index closest to a chapter UTF-16 offset. */
internal fun List<VnSlide>.indexForOffset(offset: Int): Int {
    if (isEmpty()) return 0
    val idx = indexOfLast { it.utf16Start <= offset }
    return if (idx >= 0) idx else 0
}

/**
 * Creates a single-paragraph [ReaderChapter] slice for a [VnSlide.Text] that preserves exact
 * chapter-wide UTF-16 offsets, ruby annotations, inline EPUB styles, and links so
 * [ReaderViewport] renders it with full native typography, vocab highlights, and lookup.
 */
internal fun sliceChapterForVnSlide(
    chapter: ReaderChapter,
    slide: VnSlide.Text,
    revealChars: Int = Int.MAX_VALUE,
): ReaderChapter {
    val visibleLen = if (revealChars >= slide.text.length) {
        slide.text.length
    } else {
        // Never slice mid-surrogate.
        val clamped = revealChars.coerceIn(0, slide.text.length)
        if (clamped > 0 && clamped < slide.text.length && slide.text[clamped - 1].isHighSurrogate()) clamped - 1 else clamped
    }
    val shownText = slide.text.substring(0, visibleLen)
    val origRuby = chapter.rubyByParagraph[slide.paragraphIndex].orEmpty()
    val slicedRuby = origRuby.mapNotNull { r ->
        val origOff = r.offset ?: return@mapNotNull null
        val relStart = origOff - slide.localStart
        val relEnd = relStart + r.base.length
        if (relStart >= 0 && relEnd <= visibleLen) {
            r.copy(offset = relStart)
        } else null
    }
    val origStyle = chapter.source?.paragraphStyles?.get(slide.paragraphIndex)
    val slicedRuns = origStyle?.runs.orEmpty().mapNotNull { span ->
        val s = (span.start - slide.localStart).coerceAtLeast(0)
        val e = (span.end - slide.localStart).coerceAtMost(visibleLen)
        if (e > s) StyledSpan(s, e, span.look) else null
    }
    val vnStyle = (origStyle ?: ParagraphLayout()).copy(
        indent = false,
        quote = false,
        breakBefore = false,
        breakAfter = false,
        spaceBefore = 0f,
        spaceBeforePct = 0f,
        insetStart = 0f,
        insetEnd = 0f,
        background = null,
        borderTop = 0f,
        borderRight = 0f,
        borderBottom = 0f,
        borderLeft = 0f,
        runs = slicedRuns,
    )
    val origLinks = chapter.source?.links.orEmpty().filter {
        it.end > slide.utf16Start && it.start < slide.utf16Start + visibleLen
    }
    return ReaderChapter(
        title = chapter.title,
        paragraphs = listOf(shownText),
        rubyByParagraph = if (slicedRuby.isEmpty()) emptyMap() else mapOf(0 to slicedRuby),
        source = ImportedChapter(
            starts = listOf(slide.utf16Start),
            raw = chapter.source?.raw.orEmpty(),
            illustration = null,
            paragraphStyles = mapOf(0 to vnStyle),
            links = origLinks,
        ),
    )
}

@Composable
internal fun VisualNovelViewport(
    language: BookLanguage,
    chapter: ReaderChapter,
    slides: List<VnSlide>,
    slideIndex: Int,
    settings: VnSettings,
    layout: ReaderLayout,
    palette: YeduPalette,
    vocabulary: VocabularyOverlay,
    savedHighlights: List<IntRange>,
    spokenHighlight: IntRange?,
    match: IntRange?,
    lookupHighlight: IntRange?,
    revealedSpoilers: Set<Int>,
    onToggleSpoiler: (Int) -> Unit,
    performance: ReaderPerformance,
    lookupPerformance: ReaderPerformance,
    coveredByLookup: Boolean,
    hasPreviousChapter: Boolean,
    hasNextChapter: Boolean,
    onStepSlide: (Int) -> Unit,
    onChapterAdvance: (Boolean) -> Unit,
    onWordTap: (ViewportSelection, Int?) -> Unit,
    onSelection: (ViewportSelection) -> Unit,
    onLinkTap: (ReaderLink) -> Unit,
    onBlankTap: (() -> Unit)?,
    onOpenBacklog: () -> Unit,
    onOpenVnSettings: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val safeIndex = slideIndex.coerceIn(0, (slides.size - 1).coerceAtLeast(0))
    val current = slides.getOrNull(safeIndex)
    var revealChars by remember(safeIndex, settings.typewriter, chapter) {
        mutableIntStateOf(
            if (current is VnSlide.Text && settings.typewriter) 0 else Int.MAX_VALUE,
        )
    }
    val totalChars = (current as? VnSlide.Text)?.text?.length ?: 0
    val fullyRevealed = current !is VnSlide.Text || !settings.typewriter || revealChars >= totalChars

    LaunchedEffect(safeIndex, settings.typewriter, settings.revealCps, chapter) {
        if (current is VnSlide.Text && settings.typewriter) {
            val len = current.text.length
            val startNs = System.nanoTime()
            while (revealChars < len) {
                val elapsedSec = (System.nanoTime() - startNs) / 1_000_000_000.0
                val target = (elapsedSec * settings.revealCps).roundToInt().coerceIn(1, len)
                revealChars = target
                if (target >= len) break
                delay(16L)
            }
        }
    }

    fun stepForward() {
        if (!fullyRevealed) {
            revealChars = totalChars
            return
        }
        if (safeIndex + 1 < slides.size) {
            onStepSlide(safeIndex + 1)
        } else if (hasNextChapter) {
            onChapterAdvance(true)
        }
    }

    fun stepBackward() {
        if (safeIndex > 0) {
            onStepSlide(safeIndex - 1)
        } else if (hasPreviousChapter) {
            onChapterAdvance(false)
        }
    }

    var dragAccum by remember { mutableFloatStateOf(0f) }

    Box(
        modifier
            .fillMaxSize()
            .background(palette.crust)
            .pointerInput(safeIndex, slides.size, layout.vertical, hasNextChapter, hasPreviousChapter) {
                detectHorizontalDragGestures(
                    onDragStart = { dragAccum = 0f },
                    onHorizontalDrag = { _, dragAmount -> dragAccum += dragAmount },
                    onDragEnd = {
                        val threshold = 72f
                        if (abs(dragAccum) >= threshold) {
                            val swipeLeft = dragAccum < 0f
                            val goNext = if (layout.vertical) !swipeLeft else swipeLeft
                            if (goNext) stepForward() else stepBackward()
                        }
                        dragAccum = 0f
                    },
                )
            }
            .clickable(enabled = settings.clickToAdvance) { stepForward() },
    ) {
        // Scene illustration softly shown on the stage behind the dialogue card.
        val stageImage = if (settings.sceneIllustrations && current is VnSlide.Text) current.sceneImage else null
        if (stageImage != null && !stageImage.isRecycled) {
            Image(
                bitmap = stageImage.asImageBitmap(),
                contentDescription = null,
                contentScale = ContentScale.Crop,
                modifier = Modifier.fillMaxSize().alpha(if (palette.dark) 0.16f else 0.14f),
            )
        }

        if (current == null) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Text("No text in this chapter.", color = palette.muted)
            }
            return@Box
        }

        when (current) {
            is VnSlide.Image -> {
                Column(
                    Modifier.fillMaxSize().padding(20.dp),
                    verticalArrangement = Arrangement.Center,
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    if (!current.bitmap.isRecycled) {
                        Image(
                            bitmap = current.bitmap.asImageBitmap(),
                            contentDescription = "Chapter illustration",
                            contentScale = ContentScale.Fit,
                            modifier = Modifier.weight(1f).fillMaxWidth(),
                        )
                    }
                    Spacer(Modifier.height(10.dp))
                    VnFooterBar(
                        index = safeIndex,
                        count = slides.size,
                        palette = palette,
                        canPrev = safeIndex > 0 || hasPreviousChapter,
                        canNext = safeIndex + 1 < slides.size || hasNextChapter,
                        onPrev = ::stepBackward,
                        onNext = ::stepForward,
                        onBacklog = onOpenBacklog,
                        onSettings = onOpenVnSettings,
                    )
                }
            }
            is VnSlide.Text -> {
                val contextSlides = if (settings.contextLines > 0) {
                    ((safeIndex - settings.contextLines).coerceAtLeast(0) until safeIndex)
                        .mapNotNull { slides.getOrNull(it) as? VnSlide.Text }
                } else emptyList()
                val slicedChapter = remember(chapter, current, revealChars) {
                    sliceChapterForVnSlide(chapter, current, revealChars)
                }
                val vnCardLayout = remember(layout) {
                    layout.copy(
                        continuousScroll = false,
                        spread = false,
                        marginH = 8,
                        marginV = 8,
                    )
                }

                Column(
                    Modifier
                        .fillMaxSize()
                        .padding(horizontal = 16.dp, vertical = 14.dp),
                    verticalArrangement = if (settings.placement == VnPlacement.Bottom) Arrangement.Bottom else Arrangement.Center,
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    if (current.sceneBreak) {
                        Text(
                            "※",
                            color = palette.muted,
                            style = MaterialTheme.typography.titleMedium,
                            modifier = Modifier.padding(bottom = 10.dp),
                        )
                    }
                    // Softly dimmed preceding context lines above the dialogue card.
                    if (contextSlides.isNotEmpty()) {
                        Column(
                            Modifier.widthIn(max = 700.dp).fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp),
                            verticalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            contextSlides.forEachIndexed { idx, ctx ->
                                val fade = if (contextSlides.size == 2 && idx == 0) 0.34f else 0.56f
                                Text(
                                    ctx.text,
                                    color = palette.text.copy(alpha = fade),
                                    style = MaterialTheme.typography.bodyMedium,
                                    maxLines = 2,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                        }
                    }

                    // Main Dialogue Card backed by the native Canvas reader viewport.
                    Column(
                        Modifier
                            .widthIn(max = 720.dp)
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(18.dp))
                            .background(palette.base)
                            .border(
                                width = if (current.isDialogue) 1.5.dp else 1.dp,
                                color = if (current.isDialogue) palette.accent.copy(alpha = 0.55f) else palette.border.copy(alpha = 0.5f),
                                shape = RoundedCornerShape(18.dp),
                            )
                            .padding(horizontal = 14.dp, vertical = 12.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        val cardMinH = if (layout.vertical) 240.dp else 120.dp
                        val cardMaxH = if (layout.vertical) 420.dp else 340.dp
                        Box(Modifier.fillMaxWidth().heightIn(min = cardMinH, max = cardMaxH)) {
                            ReaderViewport(
                                language = language,
                                chapter = slicedChapter,
                                offset = current.utf16Start,
                                match = match,
                                lookupHighlight = lookupHighlight,
                                savedHighlights = savedHighlights,
                                spokenHighlight = spokenHighlight,
                                vocabulary = vocabulary,
                                links = slicedChapter.source?.links.orEmpty(),
                                onLinkTap = onLinkTap,
                                layout = vnCardLayout,
                                palette = palette,
                                performance = performance,
                                coveredByLookup = coveredByLookup,
                                onPage = {},
                                lookupPerformance = lookupPerformance,
                                onWordTap = { sel, perfId ->
                                    if (!fullyRevealed) {
                                        revealChars = totalChars
                                    } else {
                                        onWordTap(sel, perfId)
                                    }
                                },
                                onSelection = onSelection,
                                onBlankTap = if (settings.clickToAdvance) ({ stepForward() }) else onBlankTap,
                                onPageSwipe = { forward ->
                                    val goNext = if (layout.vertical) !forward else forward
                                    if (goNext) stepForward() else stepBackward()
                                },
                                modifier = Modifier.fillMaxSize(),
                            )
                        }
                        // DuChinese translation spoiler pill attached to this slide.
                        val spText = current.spoilerText
                        val spIdx = current.spoilerIndex
                        if (spText != null && spIdx != null) {
                            val revealed = spIdx in revealedSpoilers
                            Box(
                                Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(10.dp))
                                    .background(palette.muted.copy(alpha = if (revealed) 0.10f else 0.22f))
                                    .clickable { onToggleSpoiler(spIdx) }
                                    .padding(horizontal = 12.dp, vertical = 8.dp),
                            ) {
                                Text(
                                    if (revealed) spText else "Tap to reveal translation",
                                    color = if (revealed) palette.muted else palette.text.copy(alpha = 0.6f),
                                    style = MaterialTheme.typography.bodySmall,
                                    textAlign = if (revealed) ComposeTextAlign.Start else ComposeTextAlign.Center,
                                    modifier = Modifier.fillMaxWidth(),
                                )
                            }
                        }
                    }

                    Spacer(Modifier.height(10.dp))
                    VnFooterBar(
                        index = safeIndex,
                        count = slides.size,
                        palette = palette,
                        canPrev = safeIndex > 0 || hasPreviousChapter,
                        canNext = safeIndex + 1 < slides.size || hasNextChapter,
                        onPrev = ::stepBackward,
                        onNext = ::stepForward,
                        onBacklog = onOpenBacklog,
                        onSettings = onOpenVnSettings,
                    )
                }
            }
        }
    }
}

@Composable
private fun VnFooterBar(
    index: Int,
    count: Int,
    palette: YeduPalette,
    canPrev: Boolean,
    canNext: Boolean,
    onPrev: () -> Unit,
    onNext: () -> Unit,
    onBacklog: () -> Unit,
    onSettings: () -> Unit,
) {
    Row(
        Modifier.widthIn(max = 720.dp).fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        TextButton(onClick = onPrev, enabled = canPrev) { Text("‹ Prev") }
        Row(horizontalArrangement = Arrangement.spacedBy(2.dp), verticalAlignment = Alignment.CenterVertically) {
            TextButton(onClick = onBacklog) { Text("Backlog") }
            Text("${index + 1} / $count", color = palette.muted, style = MaterialTheme.typography.labelSmall)
            TextButton(onClick = onSettings) { Text("VN") }
        }
        TextButton(onClick = onNext, enabled = canNext) { Text("Next ›") }
    }
}

@Composable
internal fun VnSettingsPanel(
    settings: VnSettings,
    vertical: Boolean,
    onVertical: (Boolean) -> Unit,
    onChange: (VnSettings) -> Unit,
    onExitVn: () -> Unit,
    onBack: () -> Unit,
) {
    val p = LocalYedu.current
    SectionHeading("Visual Novel options", "Back", onBack)
    Text("Slide grouping", style = MaterialTheme.typography.labelLarge, color = p.muted)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        VnGrouping.entries.forEach { g ->
            FilterChip(settings.grouping == g, { onChange(settings.grouping.let { settings.copy(grouping = g) }) }, { Text(g.label) })
        }
    }
    VnToggleRow("Keep quoted dialogue together", settings.keepDialogue) { onChange(settings.copy(keepDialogue = it)) }
    Text("Card placement", style = MaterialTheme.typography.labelLarge, color = p.muted)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        VnPlacement.entries.forEach { pl ->
            FilterChip(settings.placement == pl, { onChange(settings.copy(placement = pl)) }, { Text(pl.label) })
        }
        FilterChip(vertical, { onVertical(!vertical) }, { Text("Vertical text") })
    }
    Text("Context lines above card", style = MaterialTheme.typography.labelLarge, color = p.muted)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        listOf(0, 1, 2).forEach { count ->
            FilterChip(settings.contextLines == count, { onChange(settings.copy(contextLines = count)) }, { Text(if (count == 0) "Off" else "$count") })
        }
    }
    VnToggleRow("Typewriter reveal", settings.typewriter) { onChange(settings.copy(typewriter = it)) }
    if (settings.typewriter) {
        var cps by remember(settings.revealCps) { mutableFloatStateOf(settings.revealCps) }
        Text("Reveal speed · ${cps.roundToInt()} chars/sec", style = MaterialTheme.typography.labelMedium, color = p.muted)
        Slider(
            value = cps,
            onValueChange = { cps = (kotlin.math.round(it / 5f) * 5f).coerceIn(15f, 120f) },
            onValueChangeFinished = { onChange(settings.copy(revealCps = cps)) },
            valueRange = 15f..120f,
        )
    }
    VnToggleRow("Tap card or stage to advance", settings.clickToAdvance) { onChange(settings.copy(clickToAdvance = it)) }
    VnToggleRow("Show scene illustrations on stage", settings.sceneIllustrations) { onChange(settings.copy(sceneIllustrations = it)) }
    VnToggleRow("Speak slide on step (Read aloud)", settings.voiceOnStep) { onChange(settings.copy(voiceOnStep = it)) }
    Button(onClick = onExitVn, modifier = Modifier.fillMaxWidth()) { Text("Switch back to Pages") }
}

@Composable
private fun VnToggleRow(label: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Switch) { onChange(!checked) }.padding(vertical = 6.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, Modifier.weight(1f))
        Switch(checked, onCheckedChange = null)
    }
}

@Composable
internal fun VnChapterBacklogSheet(
    chapterTitle: String,
    slides: List<VnSlide>,
    currentIndex: Int,
    onJump: (Int) -> Unit,
    onClose: () -> Unit,
) {
    val p = LocalYedu.current
    Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 8.dp)) {
        SectionHeading("Chapter backlog · $chapterTitle", "Close", onClose)
        val visibleCount = (currentIndex + 1).coerceAtMost(slides.size)
        if (visibleCount <= 0) {
            Text("No lines shown yet.", color = p.muted, modifier = Modifier.padding(vertical = 12.dp))
            return
        }
        val history = slides.subList(0, visibleCount).asReversed()
        LazyColumn(
            Modifier.fillMaxWidth().heightIn(max = 460.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            itemsIndexed(history) { revIdx, slide ->
                val actualIdx = visibleCount - 1 - revIdx
                val active = actualIdx == currentIndex
                Column(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(10.dp))
                        .background(if (active) p.accent.copy(alpha = 0.14f) else p.crust)
                        .clickable { onJump(actualIdx) }
                        .padding(horizontal = 12.dp, vertical = 9.dp),
                ) {
                    Text(
                        slide.previewText,
                        color = if (active) p.accentText else p.text,
                        style = MaterialTheme.typography.bodyMedium,
                        maxLines = 3,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        "Slide ${actualIdx + 1}" + if (active) " · Current" else "",
                        color = p.muted,
                        style = MaterialTheme.typography.labelSmall,
                    )
                }
            }
        }
    }
}
