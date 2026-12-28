package io.github.caocaochan.hanstat

import android.content.Context
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.tween
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.semantics.heading
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.sp
import io.github.caocaochan.hanstat.readerbridge.TextAlign
import io.github.caocaochan.hanstat.readerbridge.VnBuiltSlide
import io.github.caocaochan.hanstat.readerbridge.VnChapterBlock
import io.github.caocaochan.hanstat.readerbridge.VnGroupingKind
import io.github.caocaochan.hanstat.readerbridge.vnBuildSlides
import io.github.caocaochan.hanstat.readerbridge.vnSpeaker as nativeVnSpeaker
import io.github.caocaochan.hanstat.readerbridge.vnSplitParagraph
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
import androidx.compose.foundation.gestures.detectDragGestures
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
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.BiasAbsoluteAlignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import kotlinx.coroutines.delay
import kotlin.math.abs
import kotlin.math.min
import kotlin.math.roundToInt

internal enum class VnGrouping(val label: String, val sentenceCount: Int?) {
    OneSentence("1 sentence", 1),
    TwoSentences("2 sentences", 2),
    ThreeSentences("3 sentences", 3),
    Paragraph("Whole paragraph", null),
}

private fun VnGrouping.toNative(): VnGroupingKind = when (this) {
    VnGrouping.OneSentence -> VnGroupingKind.ONE_SENTENCE
    VnGrouping.TwoSentences -> VnGroupingKind.TWO_SENTENCES
    VnGrouping.ThreeSentences -> VnGroupingKind.THREE_SENTENCES
    VnGrouping.Paragraph -> VnGroupingKind.PARAGRAPH
}

internal enum class VnPlacement(val label: String) {
    Center("Center"),
    Bottom("Bottom"),
}

/** Presentation choices are independent of sentence grouping and reading position. */
internal data class VnSettings(
    val grouping: VnGrouping = VnGrouping.OneSentence,
    val keepDialogue: Boolean = true,
    val placement: VnPlacement = VnPlacement.Bottom,
    val style: VnStyle = VnStyle.Wisteria,
    val nameplates: Boolean = true,
    val transitions: Boolean = true,
    val autoSeconds: Int = 5,
    val autoVoice: Boolean = false,
    val background: String = "",
    val contextLines: Int = 1,
    val typewriter: Boolean = !BuildConfig.EREADER_BUILD,
    val revealCps: Float = 50f,
    val clickToAdvance: Boolean = true,
    val sceneIllustrations: Boolean = true,
    val voiceOnStep: Boolean = false,
    /** Max VN text card width in dp (480–1100; default 720). */
    val cardWidthDp: Int = 720,
) {
    val backgroundId: String get() = background.ifEmpty { if (sceneIllustrations) "chapter" else "desk" }
}

internal class VnSettingsStore(context: Context, bookKey: String? = null) {
    private val backgroundKey = bookKey?.let { "vn_background.book.$it" } ?: "vn_background"
    private val prefs = context.getSharedPreferences("reader", Context.MODE_PRIVATE)

    fun gatePosition(art: String): Float =
        prefs.getFloat("$backgroundKey.gate.$art", .5f).coerceIn(0f, 1f)

    fun saveGatePosition(art: String, position: Float) {
        prefs.edit { putFloat("$backgroundKey.gate.$art", position.coerceIn(0f, 1f)) }
    }

    fun load(): VnSettings {
        val grouping = prefs.getString("vn_grouping", null)?.let { n -> VnGrouping.entries.firstOrNull { it.name == n } }
            ?: VnGrouping.OneSentence
        val placement = prefs.getString("vn_placement", null)?.let { n -> VnPlacement.entries.firstOrNull { it.name == n } }
            ?: VnPlacement.Bottom
        return VnSettings(
            grouping = grouping,
            keepDialogue = prefs.getBoolean("vn_keep_dialogue", true),
            placement = placement,
            style = VnStyle.entries.firstOrNull { it.name == prefs.getString("vn_style", null) } ?: VnStyle.Wisteria,
            background = prefs.getString(backgroundKey, null) ?: prefs.getString("vn_background", "").orEmpty(),
            nameplates = prefs.getBoolean("vn_nameplates", true),
            transitions = prefs.getBoolean("vn_transitions", true),
            autoSeconds = prefs.getInt("vn_seconds", 5).coerceIn(1, 30),
            autoVoice = prefs.getBoolean("vn_auto_voice", false),
            contextLines = prefs.getInt("vn_context_lines", 1).coerceIn(0, 2),
            typewriter = prefs.getBoolean("vn_typewriter", !BuildConfig.EREADER_BUILD),
            revealCps = prefs.getFloat("vn_reveal_cps", 50f).coerceIn(15f, 120f),
            clickToAdvance = prefs.getBoolean("vn_click_to_advance", true),
            sceneIllustrations = prefs.getBoolean("vn_scene_illustrations", true),
            voiceOnStep = prefs.getBoolean("vn_voice_on_step", false),
            cardWidthDp = prefs.getInt("vn_card_width_dp", 720).coerceIn(480, 1100),
        )
    }

    fun save(settings: VnSettings) {
        prefs.edit {
            putString("vn_grouping", settings.grouping.name)
            putBoolean("vn_keep_dialogue", settings.keepDialogue)
            putString("vn_placement", settings.placement.name)
            putString("vn_style", settings.style.name)
            putString(backgroundKey, settings.background)
            putBoolean("vn_nameplates", settings.nameplates)
            putBoolean("vn_transitions", settings.transitions)
            putInt("vn_seconds", settings.autoSeconds.coerceIn(1, 30))
            putBoolean("vn_auto_voice", settings.autoVoice)
            putInt("vn_context_lines", settings.contextLines.coerceIn(0, 2))
            putBoolean("vn_typewriter", settings.typewriter)
            putFloat("vn_reveal_cps", settings.revealCps.coerceIn(15f, 120f))
            putBoolean("vn_click_to_advance", settings.clickToAdvance)
            putBoolean("vn_scene_illustrations", settings.sceneIllustrations)
            putBoolean("vn_voice_on_step", settings.voiceOnStep)
            putInt("vn_card_width_dp", settings.cardWidthDp.coerceIn(480, 1100))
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
        // Consecutive source paragraphs have separate style and ruby offsets.
        val fragments: List<Text> = emptyList(),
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

/**
 * Splits a single paragraph into sentence-bounded UTF-16 local ranges via the shared
 * `hanstat_reading_core::vn` slicer, preserving quoted dialogue exchanges when [keepDialogue] is enabled.
 */
internal fun splitVnParagraphSentences(text: String, keepDialogue: Boolean): List<IntRange> =
    vnSplitParagraph(text, keepDialogue).mapNotNull { range ->
        val start = range.start.toInt()
        val end = range.end.toInt()
        if (end > start) start until end else null
    }

/** Slices a [ReaderChapter] into ordered [VnSlide]s via `hanstat_reading_core::vn`. */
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

    val paraStarts = IntArray(chapter.paragraphs.size)
    val blocks = mutableListOf<VnChapterBlock>()
    val images = mutableListOf<Pair<Bitmap, Int>>()
    var imgCursor = 0
    var ruleCursor = 0

    fun emitImagesBefore(offset: Int) {
        while (imgCursor < illustrations.size && illustrations[imgCursor].offset <= offset) {
            val art = illustrations[imgCursor++]
            if (!art.bitmap.isRecycled && !art.inline) {
                val imageIndex = images.size.toUInt()
                images.add(art.bitmap to art.offset)
                blocks.add(VnChapterBlock.Image(imageIndex))
            }
        }
    }

    fun emitRulesBefore(offset: Int) {
        while (ruleCursor < rules.size && rules[ruleCursor].offset <= offset) {
            ruleCursor++
            blocks.add(VnChapterBlock.Rule)
        }
    }

    chapter.forEachParagraph { index, paraStart, paragraph ->
        paraStarts[index] = paraStart
        emitImagesBefore(paraStart)
        emitRulesBefore(paraStart)
        if (paragraph.isBlank() || paragraph.all { it.isWhitespace() || it == '\u3000' || it == '\u00A0' }) {
            return@forEachParagraph
        }
        val paraEnd = paraStart + paragraph.length
        val spoilerIdx = spoilers.indexOfFirst { paraStart >= it.first && paraEnd <= it.last + 1 }
        if (spoilerIdx >= 0) {
            blocks.add(
                VnChapterBlock.Paragraph(
                    paragraphIndex = index.toUInt(),
                    spoiler = true,
                    spoilerIndex = spoilerIdx.toUInt(),
                ),
            )
            return@forEachParagraph
        }
        if (styles[index]?.heading == true) {
            blocks.add(VnChapterBlock.Heading(paragraphIndex = index.toUInt()))
        } else {
            blocks.add(
                VnChapterBlock.Paragraph(
                    paragraphIndex = index.toUInt(),
                    spoiler = false,
                    spoilerIndex = null,
                ),
            )
        }
    }
    emitImagesBefore(Int.MAX_VALUE)

    val built = vnBuildSlides(
        paragraphs = chapter.paragraphs,
        blocks = blocks,
        grouping = settings.grouping.toNative(),
        keepDialogue = settings.keepDialogue,
    )
    val slides = ArrayList<VnSlide>(built.size)
    var lastOffset = 0
    for (slide in built) {
        when (slide) {
            is VnBuiltSlide.Image -> {
                val (bitmap, offset) = images.getOrNull(slide.imageIndex.toInt()) ?: continue
                lastOffset = offset
                slides.add(VnSlide.Image(bitmap, offset, slide.sceneBreak, bitmap))
            }
            is VnBuiltSlide.Text -> {
                val sceneImg = slide.sceneImageIndex?.toInt()?.let { images.getOrNull(it)?.first }
                if (slide.fragments.isEmpty()) {
                    slides.add(
                        VnSlide.Text(
                            paragraphIndex = 0,
                            localStart = 0,
                            localEnd = 0,
                            utf16Start = lastOffset,
                            utf16End = lastOffset,
                            text = slide.text,
                            spoilerText = slide.spoilerText,
                            spoilerIndex = slide.spoilerIndex?.toInt(),
                            isHeading = slide.isHeading,
                            isDialogue = slide.isDialogue,
                            sceneBreak = slide.sceneBreak,
                            sceneImage = sceneImg,
                        ),
                    )
                } else {
                    val parts = slide.fragments.map { f ->
                        val pi = f.paragraphIndex.toInt()
                        val pStart = paraStarts.getOrElse(pi) { 0 }
                        val lStart = f.localStart.toInt()
                        val lEnd = f.localEnd.toInt()
                        VnSlide.Text(
                            paragraphIndex = pi,
                            localStart = lStart,
                            localEnd = lEnd,
                            utf16Start = pStart + lStart,
                            utf16End = pStart + lEnd,
                            text = f.text,
                            isHeading = slide.isHeading,
                            isDialogue = slide.isDialogue,
                            sceneBreak = slide.sceneBreak,
                            sceneImage = sceneImg,
                        )
                    }
                    val first = parts.first()
                    val last = parts.last()
                    lastOffset = last.utf16End
                    slides.add(
                        if (parts.size == 1) {
                            first.copy(
                                text = slide.text,
                                spoilerText = slide.spoilerText,
                                spoilerIndex = slide.spoilerIndex?.toInt(),
                            )
                        } else {
                            first.copy(
                                utf16End = last.utf16End,
                                text = slide.text,
                                spoilerText = slide.spoilerText,
                                spoilerIndex = slide.spoilerIndex?.toInt(),
                                fragments = parts,
                            )
                        },
                    )
                }
            }
        }
    }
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
 * Maps a slide-wide typewriter character count (`revealChars` in UTF-16 code units of `slide.text`)
 * to the chapter-wide UTF-16 cutoff offset for paint-time reveal (`Int.MAX_VALUE` when fully revealed).
 * Never slices mid-surrogate.
 */
internal fun vnRevealEndOffset(slide: VnSlide.Text, revealChars: Int): Int {
    if (revealChars >= slide.text.length) return Int.MAX_VALUE
    if (revealChars <= 0) return slide.utf16Start
    var remaining = revealChars
    for (part in slide.fragments.ifEmpty { listOf(slide) }) {
        if (remaining <= part.text.length) {
            var take = remaining.coerceIn(0, part.text.length)
            if (take > 0 && take < part.text.length && part.text[take - 1].isHighSurrogate()) {
                take -= 1
            }
            return part.utf16Start + take
        }
        remaining -= part.text.length + 1 // newline in the joined display text
        if (remaining <= 0) return part.utf16End
    }
    return Int.MAX_VALUE
}

/**
 * Creates a [ReaderChapter] slice for a [VnSlide.Text] that preserves exact
 * chapter-wide UTF-16 offsets, ruby annotations, inline EPUB styles, and links so
 * [ReaderViewport] renders it with full native typography, vocab highlights, and lookup.
 */
internal fun sliceChapterForVnSlide(
    chapter: ReaderChapter,
    slide: VnSlide.Text,
    revealChars: Int = Int.MAX_VALUE,
    centered: Boolean = false,
): ReaderChapter {
    val visibleLen = if (revealChars >= slide.text.length) {
        slide.text.length
    } else {
        // Never slice mid-surrogate.
        val clamped = revealChars.coerceIn(0, slide.text.length)
        if (clamped > 0 && clamped < slide.text.length && slide.text[clamped - 1].isHighSurrogate()) clamped - 1 else clamped
    }
    val texts = mutableListOf<String>()
    val starts = mutableListOf<Int>()
    val ruby = mutableMapOf<Int, List<ReaderRuby>>()
    val styles = mutableMapOf<Int, ParagraphLayout>()
    var remaining = visibleLen
    for (part in slide.fragments.ifEmpty { listOf(slide) }) {
        if (remaining <= 0 && texts.isNotEmpty()) break
        val length = minOf(part.text.length, remaining)
        val index = texts.size
        texts.add(part.text.take(length))
        starts.add(part.utf16Start)
        val annotations = sliceVnRuby(chapter, part, length)
        if (annotations.isNotEmpty()) ruby[index] = annotations
        styles[index] = sliceVnStyle(chapter, part, length, centered)
        remaining -= length + 1 // newline in the joined display text
    }
    val end = starts.last() + texts.last().length
    return ReaderChapter(
        title = chapter.title,
        paragraphs = texts,
        rubyByParagraph = ruby,
        source = ImportedChapter(
            starts = starts,
            raw = chapter.source?.raw.orEmpty(),
            original = chapter.source?.original ?: chapter.source?.raw.orEmpty(),
            illustration = null,
            paragraphStyles = styles,
            links = chapter.source?.links.orEmpty().filter { it.end > slide.utf16Start && it.start < end },
        ),
    )
}

private fun sliceVnRuby(chapter: ReaderChapter, slide: VnSlide.Text, visibleLen: Int): List<ReaderRuby> {
    val origRuby = chapter.rubyByParagraph[slide.paragraphIndex].orEmpty()
    return origRuby.mapNotNull { r ->
        val origOff = r.offset ?: return@mapNotNull null
        val relStart = origOff - slide.localStart
        val relEnd = relStart + r.base.length
        if (relStart >= 0 && relEnd <= visibleLen) {
            r.copy(offset = relStart)
        } else null
    }
}

private fun sliceVnStyle(chapter: ReaderChapter, slide: VnSlide.Text, visibleLen: Int, centered: Boolean): ParagraphLayout {
    val origStyle = chapter.source?.paragraphStyles?.get(slide.paragraphIndex)
    val slicedRuns = origStyle?.runs.orEmpty().mapNotNull { span ->
        val s = (span.start - slide.localStart).coerceAtLeast(0)
        val e = (span.end - slide.localStart).coerceAtMost(visibleLen)
        if (e > s) StyledSpan(s, e, span.look) else null
    }
    return (origStyle ?: ParagraphLayout()).copy(
        align = if (centered) TextAlign.CENTER else origStyle?.align ?: TextAlign.START,
        indent = false,
        indentEm = 0f,
        ownIndent = true,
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
}

internal fun vnSpeaker(text: String, previous: String?): String? =
    nativeVnSpeaker(text, previous)

@Composable
private fun VnScene(
    bitmap: Bitmap?, chapter: String, animate: Boolean, modifier: Modifier, fit: Boolean,
    alignment: Alignment = Alignment.Center,
) {
    val frame = Triple(bitmap, chapter, if (fit) ContentScale.Fit else ContentScale.Crop)
    val draw: @Composable (Triple<Bitmap?, String, ContentScale>) -> Unit = { (art, _, scale) ->
        val img = remember(art) { art?.takeUnless { it.isRecycled }?.asImageBitmap() }
        if (img != null) Image(img, null, Modifier.fillMaxSize(),
            contentScale = scale, alignment = alignment)
    }
    if (animate) {
        Crossfade(frame, modifier, animationSpec = tween(380), label = "VN scene", content = draw)
    } else Box(modifier) { draw(frame) }
}

internal class VnViewportController {
    var autoRunning by mutableStateOf(false)
    var cardHidden by mutableStateOf(false)
    var stepForward: (() -> Unit)? = null
    var stepBackward: (() -> Unit)? = null
    var toggleCardHidden: (() -> Unit)? = null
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
    lookupHighlights: List<IntRange>,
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
    isBookRead: Boolean = false,
    onMarkBookRead: (() -> Unit)? = null,
    controller: VnViewportController? = null,
    autoPaused: Boolean = false,
    speakAndWait: (suspend (VnSlide.Text) -> Boolean)? = null,
    gateStore: VnSettingsStore? = null,
    chapterIndex: Int = 0,
) {
    val safeIndex = slideIndex.coerceIn(0, (slides.size - 1).coerceAtLeast(0))
    val current = slides.getOrNull(safeIndex)
    var cardHidden by remember(chapter) { mutableStateOf(false) }
    LaunchedEffect(cardHidden) { controller?.cardHidden = cardHidden }
    SideEffect {
        controller?.toggleCardHidden = { cardHidden = !cardHidden }
    }
    val effectiveTypewriter = settings.typewriter && !BuildConfig.EREADER_BUILD
    var revealChars by remember(safeIndex, current, effectiveTypewriter, chapter) {
        mutableIntStateOf(
            if (current is VnSlide.Text && effectiveTypewriter) 0 else Int.MAX_VALUE,
        )
    }
    val totalChars = (current as? VnSlide.Text)?.text?.length ?: 0
    val fullyRevealed = current !is VnSlide.Text || !effectiveTypewriter || revealChars >= totalChars
    val atEndOfBook = !hasNextChapter && slides.isNotEmpty() && safeIndex == slides.lastIndex

    LaunchedEffect(safeIndex, current, effectiveTypewriter, settings.revealCps, chapter) {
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

    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val advance by rememberUpdatedState { stepForward() }
    val running = controller?.autoRunning == true
    var movingGate by remember(chapter, settings.style, settings.backgroundId, current) { mutableStateOf(false) }
    val paused = movingGate || cardHidden || coveredByLookup || autoPaused || !fullyRevealed
    LaunchedEffect(lifecycle, chapter, current, running, paused, settings.autoVoice, settings.autoSeconds) {
        if (!running || current == null || paused) return@LaunchedEffect
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            if (settings.autoVoice && current is VnSlide.Text) {
                if (speakAndWait?.invoke(current) != true) {
                    controller.autoRunning = false
                    return@repeatOnLifecycle
                }
                delay(250)
            } else {
                delay(settings.autoSeconds.coerceIn(1, 30) * 1000L)
            }
            if (atEndOfBook) controller.autoRunning = false else advance()
        }
    }
    val toggleAuto: () -> Unit = { controller?.autoRunning = !running }
    val animate = settings.transitions && !BuildConfig.EREADER_BUILD && android.animation.ValueAnimator.areAnimatorsEnabled()
    val prevSlideText = (slides.getOrNull(safeIndex - 1) as? VnSlide.Text)?.text
    val speaker = remember(settings.nameplates, current, prevSlideText) {
        if (settings.nameplates && current is VnSlide.Text && current.fragments.isEmpty()) {
            vnSpeaker(current.text, prevSlideText)
        } else null
    }
    val plate = speaker ?: chapter.title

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
            controller?.autoRunning = false
            controller?.stepForward = null
            controller?.stepBackward = null
        }
    }

    var dragAccum by remember { mutableFloatStateOf(0f) }

    val background = settings.backgroundId
    val solid = when (background) {
        // Grey would be shown as dots on e-ink.
        "chapter" -> if (BuildConfig.EREADER_BUILD) palette.base else palette.crust
        "page" -> palette.base
        "bar" -> palette.surface
        else -> palette.crust
    }
    val framed = settings.style == VnStyle.Wisteria
    val subtitles = settings.style == VnStyle.Afterglow
    val moon = settings.style == VnStyle.MoonGate
    val accent = when (settings.style) {
        VnStyle.Wisteria -> palette.mauve
        VnStyle.Afterglow -> if (palette.dark) palette.yellow else palette.peach
        VnStyle.MoonGate -> palette.teal
    }
    BoxWithConstraints(
        modifier
            .fillMaxSize()
            .background(solid)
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
        val chapterArt = current?.sceneImage?.takeIf { background == "chapter" && !it.isRecycled }
        val fallback = if (background == "chapter" && !BuildConfig.EREADER_BUILD) "moon" else background
        val stageImage = chapterArt ?: rememberVnArt(fallback)
        val wide = maxWidth > maxHeight && maxWidth >= 520.dp
        val compact = maxHeight < 500.dp
        val illustration = current is VnSlide.Image
        val backdrop = when {
            current is VnSlide.Image -> current.bitmap
            moon && !cardHidden -> null
            else -> stageImage
        }
        // Keep one crossfade alive when an illustration replaces the text backdrop.
        Column(Modifier.fillMaxSize().padding(if (illustration) 20.dp else 0.dp),
            horizontalAlignment = Alignment.CenterHorizontally) {
            VnScene(backdrop, chapter.title, animate, Modifier.weight(1f).fillMaxWidth(), illustration || cardHidden)
            if (illustration) {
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
                    autoRunning = running,
                    onAuto = toggleAuto,
                    onSettings = onOpenVnSettings,
                )
            }
        }
        if (current is VnSlide.Text && stageImage != null && subtitles && !cardHidden) {
            val shortBottom = settings.placement == VnPlacement.Bottom && !compact && current.text.length < 65
            val fade = remember(shortBottom, palette.base) {
                if (shortBottom) {
                    Brush.verticalGradient(0f to Color.Transparent, 0.34f to Color.Transparent,
                        0.66f to palette.base.copy(alpha = 0.90f), 1f to palette.base)
                } else Brush.verticalGradient(listOf(palette.base.copy(alpha = .77f), palette.base))
            }
            Box(Modifier.fillMaxSize().background(fade))
        }

        if (current == null) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Text("No text in this chapter.", color = palette.muted)
            }
            return@BoxWithConstraints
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
            return@BoxWithConstraints
        }

        when (current) {
            is VnSlide.Image -> Unit
            is VnSlide.Text -> {
                val contextSlides = remember(slides, safeIndex, settings.contextLines) {
                    if (settings.contextLines > 0) {
                        ((safeIndex - settings.contextLines).coerceAtLeast(0) until safeIndex)
                            .mapNotNull { slides.getOrNull(it) as? VnSlide.Text }
                    } else emptyList()
                }
                val centered = subtitles && !layout.vertical
                // Lay out the full slide once up front; typewriter reveals via paint cutoff so lines never jump.
                val slicedChapter = remember(chapter, current, centered) {
                    sliceChapterForVnSlide(chapter, current, centered = centered)
                }
                val revealEndOffset = if (fullyRevealed) Int.MAX_VALUE else vnRevealEndOffset(current, revealChars)
                val vnCardLayout = remember(layout) {
                    layout.copy(
                        continuousScroll = !layout.vertical,
                        paragraphSpacing = 0f,
                        spread = false,
                        marginH = 8,
                        marginV = 8,
                    )
                }

                val split = moon && wide && stageImage != null
                val maxCardW = settings.cardWidthDp.coerceIn(480, 1100).dp
                val panelWidth = if (split) maxWidth * .52f else minOf(maxCardW, maxWidth)
                val screenHeight = maxHeight
                val panelShape = RoundedCornerShape(6.dp, 23.dp, 6.dp, 23.dp)
                val lineHeight = layout.fontSize * layout.effectiveLineSpacing
                val columns = ((panelWidth.value - 74f) / layout.fontSize).toInt().coerceAtLeast(1)
                val lines = current.text.lines().sumOf { (it.length + columns - 1) / columns }.coerceIn(2, 9)
                val textHeight = if (layout.vertical) (screenHeight * .48f).coerceAtMost(400.dp)
                    else (lines * lineHeight + 24f).dp.coerceAtMost(screenHeight * .51f)
                val gateSize = if (split) minOf(maxWidth * .39f, screenHeight * .76f)
                    else minOf(maxWidth * .75f, screenHeight * .40f, (screenHeight - textHeight - 237.dp).coerceAtLeast(0.dp))
                if (moon && stageImage != null && gateSize > 75.dp) {
                    Box(Modifier.align(if (split) Alignment.CenterEnd else Alignment.TopCenter)
                        .padding(top = if (split) 0.dp else 40.dp, end = if (split) maxWidth * .04f else 0.dp)
                        .size(gateSize).border(1.dp, accent.copy(alpha = .55f), CircleShape).padding(7.dp)
                        .border(1.dp, accent, CircleShape).padding(4.dp)) {
                        val art = remember(chapterArt, fallback, chapterIndex) {
                            if (chapterArt == null) fallback else {
                                val index = chapter.source?.illustrations?.indexOfFirst { it.bitmap === chapterArt }
                                "chapter:$chapterIndex:$index"
                            }
                        }
                        var position by remember(gateStore, art) {
                            mutableFloatStateOf(gateStore?.gatePosition(art) ?: .5f)
                        }
                        val horizontal = stageImage.width > stageImage.height
                        val excess = abs(stageImage.width - stageImage.height)
                        val gate = Modifier.fillMaxSize().clip(CircleShape)
                        val pan = if (excess == 0) gate else gate
                            .semantics { contentDescription = "Drag to frame the Moon Gate image" }
                            .pointerInput(stageImage, art, gateStore, current) {
                                val travel = min(size.width, size.height).toFloat() * excess / min(stageImage.width, stageImage.height)
                                if (travel <= 0f) return@pointerInput
                                try {
                                    detectDragGestures(
                                        onDragStart = { movingGate = true },
                                        onDragEnd = {
                                            gateStore?.saveGatePosition(art, position)
                                            movingGate = false
                                        },
                                        onDragCancel = { movingGate = false },
                                    ) { change, delta ->
                                        change.consume()
                                        val distance = if (horizontal) delta.x else delta.y
                                        position = (position - distance / travel).coerceIn(0f, 1f)
                                    }
                                } finally {
                                    movingGate = false
                                }
                            }
                        val bias = 2f * position - 1f
                        VnScene(stageImage, chapter.title, animate, pan, false,
                            if (horizontal) BiasAbsoluteAlignment(bias, 0f) else BiasAbsoluteAlignment(0f, bias))
                    }
                }
                val panelAlign = when {
                    split -> Alignment.CenterStart
                    moon && stageImage != null && gateSize > 75.dp -> Alignment.BottomCenter
                    settings.placement == VnPlacement.Bottom -> Alignment.BottomCenter
                    else -> Alignment.Center
                }
                val reserved = if (moon && !split && stageImage != null && gateSize > 75.dp) gateSize + 48.dp else 0.dp
                Column(
                    Modifier.align(panelAlign).widthIn(max = panelWidth).fillMaxWidth()
                        .heightIn(
                            min = if (reserved > 0.dp) (screenHeight - reserved) * (if (settings.placement == VnPlacement.Center) .95f else .85f) else 0.dp,
                            max = screenHeight - reserved,
                        )
                        .padding(horizontal = if (framed) 12.dp else 18.dp, vertical = if (compact) 5.dp else 16.dp)
                        .then(if (framed) Modifier.background(palette.base.copy(alpha = .94f), panelShape)
                            .border(1.dp, accent.copy(alpha = .78f), panelShape).padding(5.dp)
                            .border(1.dp, accent.copy(alpha = .23f), panelShape) else Modifier)
                        .padding(horizontal = if (framed) 9.dp else 0.dp),
                    horizontalAlignment = if (subtitles) Alignment.CenterHorizontally else Alignment.Start,
                ) {
                    if (!compact || (!layout.vertical && contextSlides.isEmpty())) {
                        Text(
                            if (framed) "✿   $plate" else plate,
                            color = if (framed) palette.base else accent,
                            style = MaterialTheme.typography.titleMedium,
                            maxLines = 1, overflow = TextOverflow.Ellipsis,
                            modifier = if (framed) Modifier.offset(y = (-19).dp)
                                .background(accent, RoundedCornerShape(4.dp, 14.dp, 4.dp, 14.dp))
                                .padding(horizontal = 16.dp, vertical = 6.dp)
                            else Modifier.padding(horizontal = 8.dp, vertical = 8.dp),
                        )
                    }
                    if (current.sceneBreak) Text("•   •   •", color = accent, modifier = Modifier.align(Alignment.CenterHorizontally))
                    if (contextSlides.isNotEmpty()) {
                        Column(Modifier.fillMaxWidth().padding(horizontal = 9.dp),
                            horizontalAlignment = if (subtitles) Alignment.CenterHorizontally else Alignment.Start) {
                            contextSlides.forEachIndexed { idx, ctx ->
                                Text(ctx.text, color = palette.text.copy(alpha = if (idx == 0 && contextSlides.size == 2) .53f else .77f),
                                    style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            }
                        }
                    }
                    if (subtitles && !compact) Text("────   ✦   ────", color = accent, fontSize = 13.sp)
                    Box(Modifier.fillMaxWidth().weight(1f, fill = reserved > 0.dp).height(textHeight)) {
                        ReaderViewport(
                            language = language,
                            chapter = slicedChapter,
                            offset = current.utf16Start,
                            match = match,
                            lookupHighlights = lookupHighlights,
                            savedHighlights = savedHighlights,
                            spokenHighlight = null,
                            vocabulary = vocabulary,
                            links = slicedChapter.source?.links.orEmpty(),
                            onLinkTap = onLinkTap,
                            layout = vnCardLayout,
                            vnPanel = true,
                            revealEndOffset = revealEndOffset,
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
                    if (atEndOfBook && (isBookRead || onMarkBookRead != null)) {
                        VnEndOfBookBanner(isBookRead, palette, onMarkBookRead)
                    }
                    Box(Modifier.fillMaxWidth().height(2.dp).background(accent.copy(alpha = .22f))) {
                        Box(Modifier.fillMaxWidth((safeIndex + 1f) / slides.size).height(2.dp).background(accent))
                    }
                    VnFooterBar(
                        index = safeIndex,
                        count = slides.size,
                        palette = palette,
                        canPrev = safeIndex > 0 || hasPreviousChapter,
                        canNext = safeIndex + 1 < slides.size || hasNextChapter,
                        onPrev = ::stepBackward,
                        onNext = ::stepForward,
                        onBacklog = onOpenBacklog,
                        autoRunning = running,
                        onAuto = toggleAuto,
                        onHideCard = { cardHidden = true },
                        hideCardLabel = "Hide text",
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

internal fun computeVnSpoilerBlobsFromLayout(
    text: String,
    layoutResult: TextLayoutResult,
    fontSizePx: Float,
    darkTheme: Boolean,
): List<VnSpoilerBlob> {
    if (text.isEmpty() || fontSizePx <= 1f || layoutResult.lineCount <= 0) return emptyList()
    val baseAlpha = if (darkTheme) 0.42f else 0.38f
    val padX = fontSizePx * 0.45f
    val padY = fontSizePx * 0.42f
    val blobs = mutableListOf<VnSpoilerBlob>()

    for (lineIdx in 0 until layoutResult.lineCount) {
        val lineStart = layoutResult.getLineStart(lineIdx).coerceIn(0, text.length)
        val lineEnd = layoutResult.getLineEnd(lineIdx, visibleEnd = true).coerceIn(lineStart, text.length)
        if (lineEnd <= lineStart) continue
        val baseline = layoutResult.getLineBaseline(lineIdx)

        var i = lineStart
        while (i < lineEnd) {
            while (i < lineEnd) {
                val cp = text.codePointAt(i)
                if (cp != ' '.code && cp != '\u3000'.code && !Character.isWhitespace(cp)) break
                i += Character.charCount(cp)
            }
            if (i >= lineEnd) break
            val wordStart = i
            while (i < lineEnd) {
                val cp = text.codePointAt(i)
                if (cp == ' '.code || cp == '\u3000'.code || Character.isWhitespace(cp)) break
                i += Character.charCount(cp)
            }
            val wordEnd = i

            var s = wordStart
            while (s < wordEnd) {
                var e = s + Character.charCount(text.codePointAt(s))
                val x0 = layoutResult.getBoundingBox(s).left
                while (e < wordEnd) {
                    val prevRight = layoutResult.getBoundingBox(e - 1).right
                    if (prevRight - x0 >= fontSizePx * 1.9f) break
                    e += Character.charCount(text.codePointAt(e))
                }
                if (e < wordEnd && e + Character.charCount(text.codePointAt(e)) >= wordEnd) {
                    e = wordEnd
                }
                val x1 = layoutResult.getBoundingBox(e - 1).right
                if (x1 > x0) {
                    var hasTall = false
                    var hasDesc = false
                    var k = s
                    while (k < e) {
                        val ch = text[k]
                        if (!hasTall && (ch.isUpperCase() || ch in "bdfhklt")) hasTall = true
                        if (!hasDesc && ch in "gjpqy") hasDesc = true
                        if (hasTall && hasDesc) break
                        k++
                    }
                    val y0 = baseline - fontSizePx * if (hasTall) 0.68f else 0.54f
                    val y1 = baseline + fontSizePx * if (hasDesc) 0.14f else 0.02f
                    val alpha = (baseAlpha * SpoilerBlur.wordWeight(text, s, e)).coerceIn(0.12f, 0.72f)
                    blobs += VnSpoilerBlob(
                        left = x0 - padX,
                        top = y0 - padY,
                        right = x1 + padX,
                        bottom = y1 + padY,
                        alpha = alpha,
                    )
                }
                s = e
            }
        }
    }
    return blobs
}

@Composable
internal fun VnSpoilerBlurPill(
    text: String,
    revealed: Boolean,
    palette: YeduPalette,
    onToggle: () -> Unit,
) {
    val shape = RoundedCornerShape(10.dp)
    val style = MaterialTheme.typography.bodySmall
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
                style = style,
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
    val textMeasurer = rememberTextMeasurer()
    val density = LocalDensity.current
    Box(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(palette.muted.copy(alpha = if (palette.dark) 0.08f else 0.06f))
            .border(1.dp, palette.border.copy(alpha = 0.35f), shape)
            .semantics { contentDescription = "Hidden translation. Tap to reveal." }
            .clickable(onClick = onToggle)
            .padding(horizontal = 12.dp, vertical = 8.dp),
    ) {
        BoxWithConstraints(Modifier.fillMaxWidth()) {
            val maxW = constraints.maxWidth.coerceAtLeast(1)
            val layoutResult = remember(text, style, maxW) {
                textMeasurer.measure(
                    text = text,
                    style = style,
                    constraints = Constraints(maxWidth = maxW),
                )
            }
            val heightDp = with(density) { layoutResult.size.height.toDp() }
            val fontSizePx = with(density) {
                val sp = style.fontSize
                if (sp.value > 0f) sp.toPx() else 12.sp.toPx()
            }
            val blobs = remember(text, layoutResult, fontSizePx, palette.dark) {
                computeVnSpoilerBlobsFromLayout(text, layoutResult, fontSizePx, palette.dark)
            }
            Canvas(Modifier.fillMaxWidth().height(heightDp)) {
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
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Symbol(Glyph.Complete, androidx.compose.material3.LocalContentColor.current, 16)
                    Text("Mark as read")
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
    autoRunning: Boolean,
    onAuto: () -> Unit,
    onHideCard: (() -> Unit)? = null,
    hideCardLabel: String = "Hide",
    onSettings: () -> Unit,
) {
    Row(
        Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        GlyphButton(Glyph.Backlog, "Backlog", onClick = onBacklog)
        if (onHideCard != null) GlyphButton(Glyph.Hidden, hideCardLabel, onClick = onHideCard)
        GlyphButton(Glyph.Settings, "VN settings", onClick = onSettings)
        TextButton(onClick = onAuto, contentPadding = PaddingValues(horizontal = 3.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Symbol(
                    if (autoRunning) Glyph.Stop else Glyph.AutoAdvance,
                    if (autoRunning) palette.tealText else palette.accentText,
                    18,
                    filled = autoRunning,
                )
                Text(if (autoRunning) "Stop" else "Auto", color = if (autoRunning) palette.tealText else palette.accentText)
            }
        }
        Spacer(Modifier.weight(1f))
        GlyphButton(Glyph.Previous, "Previous slide", enabled = canPrev, onClick = onPrev)
        Text("${index + 1} / $count", color = palette.text, style = MaterialTheme.typography.labelMedium,
            maxLines = 1, softWrap = false, modifier = Modifier.weight(2f, fill = false))
        GlyphButton(Glyph.Next, "Next slide", enabled = canNext, onClick = onNext)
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
    autoRunning: Boolean = false,
    onToggleAuto: ((Boolean) -> Unit)? = null,
) {
    val p = LocalYedu.current
    SectionHeading("Visual Novel options", "Back", onBack)
    VnArtworkPicker(settings, onChange)
    VnToggleRow("Speaker nameplates", settings.nameplates) { onChange(settings.copy(nameplates = it)) }
    if (!BuildConfig.EREADER_BUILD) {
        VnToggleRow("Scene transitions", settings.transitions) { onChange(settings.copy(transitions = it)) }
    }
    if (onToggleAuto != null) {
        VnToggleRow("Auto-advance active", autoRunning) { onToggleAuto(it) }
    }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Symbol(Glyph.AutoAdvance, p.muted, 16)
        Text("Auto-advance", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.labelLarge, color = p.muted)
    }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        FilterChip(!settings.autoVoice, { onChange(settings.copy(autoVoice = false)) }, { Text("Reading delay") })
        FilterChip(settings.autoVoice, { onChange(settings.copy(autoVoice = true)) }, { Text("After speech") })
    }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text((if (settings.autoVoice) "Image delay" else "Reading delay") + " · ${settings.autoSeconds} s",
            color = p.text, modifier = Modifier.weight(1f))
        GlyphButton(Glyph.Remove, "Decrease delay", enabled = settings.autoSeconds > 1) {
            onChange(settings.copy(autoSeconds = settings.autoSeconds - 1))
        }
        GlyphButton(Glyph.Add, "Increase delay", enabled = settings.autoSeconds < 30) {
            onChange(settings.copy(autoSeconds = settings.autoSeconds + 1))
        }
    }
    Text("Tap Auto in the reader to start. Tap Stop to pause.", color = p.muted, style = MaterialTheme.typography.bodySmall)
    Text("Text per slide", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.labelLarge, color = p.muted)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        VnGrouping.entries.forEach { g ->
            FilterChip(settings.grouping == g, { onChange(settings.copy(grouping = g)) }, { Text(g.label) })
        }
    }
    VnToggleRow("Keep quoted dialogue together", settings.keepDialogue) { onChange(settings.copy(keepDialogue = it)) }
    Text("Card placement", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.labelLarge, color = p.muted)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        VnPlacement.entries.forEach { pl ->
            FilterChip(settings.placement == pl, { onChange(settings.copy(placement = pl)) }, { Text(pl.label) })
        }
        FilterChip(vertical, { onVertical(!vertical) }, { Text("Vertical text") })
    }
    Text("Previous slides above text", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.labelLarge, color = p.muted)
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
            YeduSlider(
                state = rememberSyncedSliderState(cps, 15f..120f),
                onValueChange = { cps = (kotlin.math.round(it / 5f) * 5f).coerceIn(15f, 120f) },
                onValueChangeFinished = { onChange(settings.copy(revealCps = cps)) },
            )
        }
    }
    VnToggleRow("Tap card or stage to advance", settings.clickToAdvance) { onChange(settings.copy(clickToAdvance = it)) }
    VnToggleRow("Speak each line and pause", settings.voiceOnStep) { onChange(settings.copy(voiceOnStep = it)) }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text("Card width · ${settings.cardWidthDp} dp", color = p.text, modifier = Modifier.weight(1f))
        GlyphButton(Glyph.Remove, "Decrease card width", enabled = settings.cardWidthDp > 480) {
            onChange(settings.copy(cardWidthDp = (settings.cardWidthDp - 40).coerceAtLeast(480)))
        }
        GlyphButton(Glyph.Add, "Increase card width", enabled = settings.cardWidthDp < 1100) {
            onChange(settings.copy(cardWidthDp = (settings.cardWidthDp + 40).coerceAtMost(1100)))
        }
    }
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
        YeduSwitch(checked, onCheckedChange = null)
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
        PagedLazyColumn(
            modifier = Modifier.fillMaxWidth().heightIn(max = 460.dp),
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
                        GlyphButton(Glyph.Replay, "Replay slide ${actualIdx + 1}") {
                            onReplaySlide(slide)
                        }
                    }
                }
            }
        }
    }
}
