package io.github.caocaochan.hanstat

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BlendMode
import android.graphics.BlendModeColorFilter
import android.graphics.Paint
import android.graphics.RectF
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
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
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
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
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import kotlinx.coroutines.delay
import kotlin.math.abs
import kotlin.math.min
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
    val typewriter: Boolean = !BuildConfig.EREADER_BUILD,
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
            typewriter = prefs.getBoolean("vn_typewriter", !BuildConfig.EREADER_BUILD),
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

// An illustration has a position but no text. Adjacent text cards share a boundary.
internal fun VnSlide.containsOffset(offset: Int): Boolean =
    offset == utf16Start || offset in utf16Start until utf16End

internal fun VnSlide.Text.overlapsSpeech(start: UInt, end: UInt): Boolean =
    start.toInt() < utf16End && end.toInt() > utf16Start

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

internal class VnViewportController {
    var stepForward: (() -> Unit)? = null
    var stepBackward: (() -> Unit)? = null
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
    match: IntRange?,
    lookupHighlight: IntRange?,
    revealedSpoilers: Set<Int>,
    onToggleSpoiler: (Int) -> Unit,
    performance: ReaderPerformance,
    lookupPerformance: ReaderPerformance,
    coveredByLookup: Boolean,
    hasPreviousChapter: Boolean,
    hasNextChapter: Boolean,
    isBookRead: Boolean = false,
    onMarkBookRead: (() -> Unit)? = null,
    onStepSlide: (Int) -> Unit,
    onChapterAdvance: (Boolean) -> Unit,
    onWordTap: (ViewportSelection, Int?) -> Unit,
    onSelection: (ViewportSelection) -> Unit,
    onLinkTap: (ReaderLink) -> Unit,
    onBlankTap: (() -> Unit)?,
    onOpenBacklog: () -> Unit,
    onOpenVnSettings: () -> Unit,
    controller: VnViewportController? = null,
    modifier: Modifier = Modifier,
) {
    val safeIndex = slideIndex.coerceIn(0, (slides.size - 1).coerceAtLeast(0))
    val current = slides.getOrNull(safeIndex)
    var cardHidden by remember(chapter) { mutableStateOf(false) }
    val effectiveTypewriter = settings.typewriter && !BuildConfig.EREADER_BUILD
    var revealChars by remember(safeIndex, effectiveTypewriter, chapter) {
        mutableIntStateOf(
            if (current is VnSlide.Text && effectiveTypewriter) 0 else Int.MAX_VALUE,
        )
    }
    val totalChars = (current as? VnSlide.Text)?.text?.length ?: 0
    val fullyRevealed = current !is VnSlide.Text || !effectiveTypewriter || revealChars >= totalChars
    val atEndOfBook = !hasNextChapter && slides.isNotEmpty() && safeIndex == slides.lastIndex

    LaunchedEffect(safeIndex, effectiveTypewriter, settings.revealCps, chapter) {
        if (current is VnSlide.Text && effectiveTypewriter) {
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

    SideEffect {
        controller?.stepForward = {
            if (cardHidden) cardHidden = false else stepForward()
        }
        controller?.stepBackward = {
            if (cardHidden) cardHidden = false else stepBackward()
        }
    }
    DisposableEffect(controller) {
        onDispose {
            controller?.stepForward = null
            controller?.stepBackward = null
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
            .clickable(enabled = cardHidden || onBlankTap != null || settings.clickToAdvance) {
                when {
                    cardHidden -> cardHidden = false
                    onBlankTap != null -> onBlankTap()
                    settings.clickToAdvance -> stepForward()
                }
            },
    ) {
        // Scene illustration softly shown on the stage behind the dialogue card, or full-opacity when card is hidden.
        val stageImage = if (settings.sceneIllustrations && current is VnSlide.Text) current.sceneImage else null
        if (stageImage != null && !stageImage.isRecycled) {
            Image(
                bitmap = stageImage.asImageBitmap(),
                contentDescription = if (cardHidden) "Stage illustration" else null,
                contentScale = if (cardHidden) ContentScale.Fit else ContentScale.Crop,
                modifier = Modifier.fillMaxSize().alpha(if (cardHidden) 1f else if (palette.dark) 0.16f else 0.14f),
            )
        }

        if (current == null) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Text("No text in this chapter.", color = palette.muted)
            }
            return@Box
        }

        if (cardHidden && current is VnSlide.Text) {
            Box(
                Modifier
                    .align(Alignment.BottomCenter)
                    .padding(bottom = 96.dp)
                    .clip(RoundedCornerShape(999.dp))
                    .background(palette.base.copy(alpha = 0.88f))
                    .border(1.dp, palette.border.copy(alpha = 0.65f), RoundedCornerShape(999.dp))
                    .clickable { cardHidden = false }
                    .padding(horizontal = 16.dp, vertical = 8.dp),
            ) {
                Text(
                    "Tap anywhere to show card",
                    color = palette.text,
                    style = MaterialTheme.typography.labelMedium,
                )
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
                    if (atEndOfBook && (isBookRead || onMarkBookRead != null)) {
                        Spacer(Modifier.height(10.dp))
                        VnEndOfBookBanner(
                            isBookRead = isBookRead,
                            palette = palette,
                            onMarkBookRead = onMarkBookRead,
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
                            .clickable(
                                interactionSource = remember { MutableInteractionSource() },
                                indication = null,
                                enabled = settings.clickToAdvance || onBlankTap != null,
                            ) {
                                if (settings.clickToAdvance) stepForward() else onBlankTap?.invoke()
                            }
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
                                spokenHighlight = null,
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
                                onToggleControlsTap = onBlankTap,
                                onPageSwipe = { forward ->
                                    if (forward) stepForward() else stepBackward()
                                },
                                modifier = Modifier.fillMaxSize(),
                            )
                        }
                        // DuChinese translation spoiler pill attached to this slide (Gaussian cloud blur when hidden).
                        val spText = current.spoilerText
                        val spIdx = current.spoilerIndex
                        if (spText != null && spIdx != null) {
                            VnSpoilerBlurPill(
                                text = spText,
                                revealed = spIdx in revealedSpoilers,
                                palette = palette,
                                onToggle = { onToggleSpoiler(spIdx) },
                            )
                        }
                    }

                    if (atEndOfBook && (isBookRead || onMarkBookRead != null)) {
                        Spacer(Modifier.height(10.dp))
                        VnEndOfBookBanner(
                            isBookRead = isBookRead,
                            palette = palette,
                            onMarkBookRead = onMarkBookRead,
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
                        onHideCard = { cardHidden = true },
                        hideCardLabel = if (stageImage != null) "Art" else "Hide",
                        onSettings = onOpenVnSettings,
                    )
                }
            }
        }
    }
}

internal data class VnSpoilerBlob(
    val left: Float,
    val top: Float,
    val right: Float,
    val bottom: Float,
    val alpha: Float,
)

/**
 * Compute word-proportioned Gaussian cloud blob rectangles for a hidden VN translation spoiler.
 * Uses the same deterministic word-weight formula as `SpoilerBlur` so hidden translations look
 * like softly blurred lines of text without rendering any real glyphs.
 */
internal fun computeVnSpoilerBlobs(
    text: String,
    maxWidthPx: Float,
    fontSizePx: Float,
    lineHeightPx: Float,
    darkTheme: Boolean,
    maxLines: Int = 3,
): Pair<List<VnSpoilerBlob>, Int> {
    if (maxWidthPx <= 4f || fontSizePx <= 1f) return emptyList<VnSpoilerBlob>() to 1
    val clean = text.trim()
    if (clean.isEmpty()) return emptyList<VnSpoilerBlob>() to 1
    val words = clean.split(Regex("\\s+")).filter { it.isNotEmpty() }
    if (words.isEmpty()) return emptyList<VnSpoilerBlob>() to 1

    val baseAlpha = if (darkTheme) 0.44f else 0.40f
    val charAdvance = fontSizePx * 0.52f
    val spaceAdvance = fontSizePx * 0.36f
    val padX = fontSizePx * 0.42f
    val padY = fontSizePx * 0.36f
    val blobs = mutableListOf<VnSpoilerBlob>()

    var line = 0
    var x = padX
    val usableRight = (maxWidthPx - padX).coerceAtLeast(padX + fontSizePx)

    for (word in words) {
        val wordW = (word.length * charAdvance).coerceIn(fontSizePx * 0.9f, (usableRight - padX) * 0.65f)
        if (x > padX && x + wordW > usableRight) {
            line++
            if (line >= maxLines) break
            x = padX
        }
        val baseline = line * lineHeightPx + lineHeightPx * 0.72f
        val hasTall = word.any { it.isUpperCase() || it in "bdfhklt" }
        val hasDesc = word.any { it in "gjpqy" }
        val y0 = baseline - fontSizePx * if (hasTall) 0.66f else 0.52f
        val y1 = baseline + fontSizePx * if (hasDesc) 0.14f else 0.02f
        val alpha = (baseAlpha * SpoilerBlur.wordWeight(word, 0, word.length)).coerceIn(0.14f, 0.72f)
        val xEnd = min(x + wordW, usableRight)
        blobs += VnSpoilerBlob(
            left = x - padX,
            top = y0 - padY,
            right = xEnd + padX,
            bottom = y1 + padY,
            alpha = alpha,
        )
        x = xEnd + spaceAdvance
    }
    return blobs to (line + 1).coerceIn(1, maxLines)
}

@Composable
internal fun VnSpoilerBlurPill(
    text: String,
    revealed: Boolean,
    palette: YeduPalette,
    onToggle: () -> Unit,
) {
    val shape = RoundedCornerShape(10.dp)
    if (revealed) {
        Box(
            Modifier
                .fillMaxWidth()
                .clip(shape)
                .background(palette.muted.copy(alpha = 0.10f))
                .clickable(onClick = onToggle)
                .padding(horizontal = 12.dp, vertical = 8.dp),
        ) {
            Text(
                text,
                color = palette.muted,
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.fillMaxWidth(),
            )
        }
        return
    }

    val tintArgb = remember(palette.muted) { palette.muted.toArgb() or 0xFF000000.toInt() }
    val paint = remember(tintArgb) {
        Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG).apply {
            colorFilter = BlendModeColorFilter(tintArgb, BlendMode.SRC_IN)
        }
    }
    val estLines = remember(text) {
        ((text.trim().length / 44) + 1).coerceIn(1, 3)
    }
    Box(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(palette.muted.copy(alpha = if (palette.dark) 0.08f else 0.06f))
            .border(1.dp, palette.border.copy(alpha = 0.35f), shape)
            .semantics { contentDescription = "Hidden translation. Tap to reveal." }
            .clickable(onClick = onToggle)
            .padding(horizontal = 10.dp, vertical = 8.dp),
    ) {
        Canvas(Modifier.fillMaxWidth().height((estLines * 20).dp)) {
            val fontSizePx = 13.dp.toPx()
            val lineHeightPx = 20.dp.toPx()
            val (blobs, _) = computeVnSpoilerBlobs(
                text = text,
                maxWidthPx = size.width,
                fontSizePx = fontSizePx,
                lineHeightPx = lineHeightPx,
                darkTheme = palette.dark,
                maxLines = estLines,
            )
            val bitmap = SpoilerBlur.cloudBitmap
            val tmpRect = RectF()
            drawIntoCanvas { canvas ->
                val native = canvas.nativeCanvas
                for (blob in blobs) {
                    paint.alpha = (blob.alpha * 255f).roundToInt().coerceIn(0, 255)
                    tmpRect.set(blob.left, blob.top, blob.right, blob.bottom)
                    native.drawBitmap(bitmap, null, tmpRect, paint)
                }
            }
        }
    }
}

@Composable
private fun VnEndOfBookBanner(
    isBookRead: Boolean,
    palette: YeduPalette,
    onMarkBookRead: (() -> Unit)?,
) {
    val shape = RoundedCornerShape(14.dp)
    Row(
        Modifier
            .widthIn(max = 720.dp)
            .fillMaxWidth()
            .clip(shape)
            .background(palette.base.copy(alpha = 0.94f))
            .border(1.dp, (if (isBookRead) palette.green else palette.accent).copy(alpha = 0.45f), shape)
            .padding(horizontal = 14.dp, vertical = 10.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(
                if (isBookRead) "Finished · Marked as read" else "End of book",
                color = if (isBookRead) palette.green else palette.text,
                style = MaterialTheme.typography.titleSmall,
            )
            if (!isBookRead) {
                Text(
                    "Mark this book read to add its words to your known vocabulary.",
                    color = palette.muted,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }
        if (!isBookRead && onMarkBookRead != null) {
            FilledTonalButton(onClick = onMarkBookRead, contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp)) {
                Text("Mark as read")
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
    onHideCard: (() -> Unit)? = null,
    hideCardLabel: String = "Hide",
    onSettings: () -> Unit,
) {
    val compactPadding = PaddingValues(horizontal = 6.dp, vertical = 4.dp)
    Row(
        Modifier.widthIn(max = 720.dp).fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        TextButton(onClick = onPrev, enabled = canPrev, contentPadding = compactPadding) {
            Text("‹ Prev", maxLines = 1, softWrap = false)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(2.dp), verticalAlignment = Alignment.CenterVertically) {
            TextButton(onClick = onBacklog, contentPadding = compactPadding) {
                Text("Backlog", maxLines = 1, softWrap = false)
            }
            Text("${index + 1}/$count", color = palette.muted, style = MaterialTheme.typography.labelSmall, maxLines = 1, softWrap = false)
            if (onHideCard != null) {
                TextButton(onClick = onHideCard, contentPadding = compactPadding) {
                    Text(hideCardLabel, maxLines = 1, softWrap = false)
                }
            }
            TextButton(onClick = onSettings, contentPadding = compactPadding) {
                Text("VN", maxLines = 1, softWrap = false)
            }
        }
        TextButton(onClick = onNext, enabled = canNext, contentPadding = compactPadding) {
            Text("Next ›", maxLines = 1, softWrap = false)
        }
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
    if (!BuildConfig.EREADER_BUILD) {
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
    }
    VnToggleRow("Tap card or stage to advance", settings.clickToAdvance) { onChange(settings.copy(clickToAdvance = it)) }
    VnToggleRow("Show scene illustrations on stage", settings.sceneIllustrations) { onChange(settings.copy(sceneIllustrations = it)) }
    VnToggleRow("Speak each line and pause", settings.voiceOnStep) { onChange(settings.copy(voiceOnStep = it)) }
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
    onReplaySlide: ((VnSlide.Text) -> Unit)? = null,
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
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(10.dp))
                        .background(if (active) p.accent.copy(alpha = 0.14f) else p.crust)
                        .clickable { onJump(actualIdx) }
                        .padding(start = 12.dp, end = 6.dp, top = 8.dp, bottom = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Column(Modifier.weight(1f)) {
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
                    if (onReplaySlide != null && slide is VnSlide.Text) {
                        GlyphButton(Glyph.Play, "Replay slide ${actualIdx + 1}") {
                            onReplaySlide(slide)
                        }
                    }
                }
            }
        }
    }
}
