package io.github.caocaochan.hanstat

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layoutId
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import java.util.Locale
import kotlin.math.roundToInt

// The panels of the reader and the E-Ink settings as the e-reader edition shows them: in tabs, by pages,
// with buttons instead of sliders. docs/eink-paging-plan.md has the rules.

// ---- E-Ink settings ----

@Composable
internal fun EInkSettingsTabs(
    settings: EInkSettings,
    onUpdate: ((EInkSettings) -> EInkSettings) -> Unit,
    caps: BooxCapabilities,
    onRefreshNow: () -> Unit,
    onArrangeBars: () -> Unit,
) {
    PageSection("Screen", 0.dp) {
        EInkLines(
            { EInkToggleRow("Night mode", "White text on black", settings.invertNight) { v -> onUpdate { it.copy(invertNight = v) } } },
            { BoldEnhancementControl(settings.boldEnhancement, { level -> onUpdate { it.copy(boldEnhancement = level) } }) },
            { EInkToggleRow("Greyscale pictures", "Covers and pictures without colour, with more contrast", settings.grayscaleImages) { v -> onUpdate { it.copy(grayscaleImages = v) } } },
            { EInkToggleRow("Keep screen on while reading", null, settings.keepScreenOn) { v -> onUpdate { it.copy(keepScreenOn = v) } } },
            { EInkToggleRow("Pages instead of scrolling", "Turn settings, lists and lookup page by page", settings.paginatedLists) { v -> onUpdate { it.copy(paginatedLists = v) } } },
            { EInkToggleRow("Open last book on start", "Go straight to the book and page where you left off", settings.openLastBookOnStart) { v -> onUpdate { it.copy(openLastBookOnStart = v) } } },
        )
    }
    PageSection("Page turns", 0.dp) {
        EInkLines(
            { EInkToggleRow("Tap to turn pages", null, settings.tapZonesEnabled) { v -> onUpdate { it.copy(tapZonesEnabled = v) } } },
            { TapSides(settings) { preset -> onUpdate { it.copy(tapZonePreset = preset) } } },
            {
                EInkToggleRow("Only on empty space", "Tapping a word looks it up. Off: hold a word to look it up", settings.tapWordBeforeTurn, settings.tapZonesEnabled) { v ->
                    onUpdate { it.copy(tapWordBeforeTurn = v) }
                }
            },
            { EInkToggleRow("Swipe to turn pages", null, settings.swipeToTurn) { v -> onUpdate { it.copy(swipeToTurn = v) } } },
            { EInkToggleRow("Page-turn buttons", "Side buttons, volume keys and Bluetooth page turners", settings.hardwareKeysEnabled) { v -> onUpdate { it.copy(hardwareKeysEnabled = v) } } },
            {
                EInkToggleRow("Buttons also work in menus", "Turn pages in settings, lists and lookup", settings.menuKeysEnabled, settings.hardwareKeysEnabled && settings.paginatedLists) { v ->
                    onUpdate { it.copy(menuKeysEnabled = v) }
                }
            },
            { EInkToggleRow("Swap previous and next", "For holding the reader the other way round", settings.swapHardwareKeys, settings.hardwareKeysEnabled) { v -> onUpdate { it.copy(swapHardwareKeys = v) } } },
        )
    }
    PageSection("Full screen", 0.dp) {
        EInkLines(
            { EInkToggleRow("Open books in full screen", "Tap the full-screen button or a status bar to leave", settings.openReaderFullscreen) { v -> onUpdate { it.copy(openReaderFullscreen = v) } } },
            { EInkToggleRow("Top status bar", null, settings.fullscreenTopBar) { v -> onUpdate { it.copy(fullscreenTopBar = v) } } },
            { EInkToggleRow("Bottom status bar", null, settings.fullscreenBottomBar) { v -> onUpdate { it.copy(fullscreenBottomBar = v) } } },
            {
                fun count(bar: StatusBarPosition) = settings.fullscreenItemSlots.values.count { it.bar == bar }
                ActionRow(
                    "Arrange status bars",
                    "Top: ${if (settings.fullscreenTopBar) count(StatusBarPosition.Top) else "off"} · Bottom: ${if (settings.fullscreenBottomBar) count(StatusBarPosition.Bottom) else "off"}",
                    Glyph.PageLayout, onClick = onArrangeBars,
                )
            },
            { EInkToggleRow("Hide timer button", "In full screen", settings.fullscreenHideTrackingButton) { v -> onUpdate { it.copy(fullscreenHideTrackingButton = v) } } },
        )
    }
    PageSection("Refresh", 0.dp) {
        EInkLines(
            {
                EInkChoices("Full refresh every", listOf(0 to "Off", 5 to "5 pages", 10 to "10 pages", 20 to "20 pages"), settings.fullRefreshCadence) { pages ->
                    onUpdate { it.copy(fullRefreshCadence = pages) }
                }
            },
            { EInkToggleRow("Refresh at each new chapter", null, settings.refreshOnChapter) { v -> onUpdate { it.copy(refreshOnChapter = v) } } },
            { EInkToggleRow("Refresh after pictures", null, settings.refreshAfterIllustration) { v -> onUpdate { it.copy(refreshAfterIllustration = v) } } },
            { ActionRow("Clear ghosting now", "One full refresh of the screen", Glyph.EInkRefresh, showChevron = false, onClick = onRefreshNow) },
        )
    }
    PageSection("Boox") {
        EInkToggleRow(
            "Use the Boox screen driver",
            if (caps.isBooxDevice) "Found ${caps.deviceLabel}" else "This device is not a Boox. Refreshing works by a short flash instead",
            settings.useOnyxEpd,
        ) { v -> onUpdate { it.copy(useOnyxEpd = v) } }
        if (settings.useOnyxEpd && caps.isBooxDevice) BooxHardwareControls(settings, caps, onUpdate)
    }
}

/** Rows with a black line between them. */
@Composable
private fun EInkLines(vararg rows: @Composable () -> Unit) {
    val p = LocalYedu.current
    rows.forEachIndexed { i, row ->
        if (i > 0) Box(Modifier.fillMaxWidth().height(1.dp).background(p.border))
        row()
    }
}

/** Where a tap goes to the next page, drawn from the rule the reader itself uses. */
@Composable
private fun TapSides(settings: EInkSettings, choose: (EInkTapZonePreset) -> Unit) {
    val p = LocalYedu.current
    val ink = if (settings.tapZonesEnabled) p.text else p.muted
    val shape = RoundedCornerShape(8.dp)
    Column(Modifier.fillMaxWidth().pageRow().padding(vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("Where to tap: the filled side is next", style = MaterialTheme.typography.titleSmall, color = ink)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for ((preset, name) in listOf(
                EInkTapZonePreset.Standard to "Left / right", EInkTapZonePreset.RightHanded to "Right hand", EInkTapZonePreset.LeftHanded to "Left hand",
            )) {
                val on = settings.tapZonePreset == preset
                Column(
                    Modifier.weight(1f).clip(shape).border(if (on) 3.dp else 1.dp, if (on) ink else p.border, shape)
                        .clickable(settings.tapZonesEnabled, role = Role.RadioButton) { choose(preset) }.semantics { selected = on }.padding(8.dp),
                    Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally,
                ) {
                    Canvas(Modifier.size(42.dp, 56.dp).border(1.5.dp, ink)) {
                        val cells = 25
                        val cell = Size(size.width / cells, size.height / cells)
                        for (y in 0 until cells) {
                            // Each stretch of the line in one piece, so that no seams show.
                            var from = -1
                            for (x in 0..cells) {
                                val next = x < cells && resolveEInkTapZone(x + .5f, y + .5f, cells.toFloat(), cells.toFloat(), false, preset) == EInkTapAction.Next
                                if (next && from < 0) from = x
                                if (!next && from >= 0) {
                                    drawRect(ink, Offset(from * cell.width, y * cell.height), Size((x - from) * cell.width, cell.height + 1f))
                                    from = -1
                                }
                            }
                        }
                    }
                    Text(name, style = MaterialTheme.typography.labelMedium, color = ink, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
    }
}

// ---- Reading appearance ----

@Composable
internal fun EInkAppearanceTabs(
    layout: ReaderLayout,
    onLayout: (ReaderLayout) -> Unit,
    /** The open book's language; null in Settings, which have the tab for languages. */
    language: BookLanguage?,
    onFonts: () -> Unit,
    onVnSettings: (() -> Unit)?,
    script: @Composable () -> Unit,
    bold: Int?,
    onBold: ((Int) -> Unit)?,
    /** The row for marking words, when a book is open. */
    marking: @Composable () -> Unit,
    /** Named reader presets tab content (monochrome paged cards). */
    presets: (@Composable () -> Unit)? = null,
) {
    fun two(value: Float) = String.format(Locale.ROOT, "%.2f", value)
    if (presets != null) {
        PageSection("Presets") {
            presets()
        }
    }
    PageSection("Text") {
        EInkStepper("Text size", layout.fontSize, ReaderTextSizes, 1f, { "${it.roundToInt()}" }, next = ::nextTextSize) { onLayout(layout.copy(fontSize = it)) }
        if (bold != null && onBold != null) BoldEnhancementControl(bold, onBold)
        ActionRow("Font", readerFontLabel(layout.font, language), Glyph.Type, onClick = onFonts)
        script()
    }
    PageSection("Layout") {
        val mode = when {
            layout.visualNovel -> 3
            layout.vertical -> 2
            layout.continuousScroll -> 1
            else -> 0
        }
        EInkChoices("Reading mode", listOf(0 to "Pages", 1 to "Scroll", 2 to "Vertical", 3 to "Visual Novel"), mode) {
            onLayout(
                if (it == 3) layout.copy(visualNovel = true, continuousScroll = false)
                else layout.copy(continuousScroll = it == 1, vertical = it == 2, visualNovel = false),
            )
        }
        if (layout.visualNovel && onVnSettings != null) {
            ActionRow("Visual Novel options", if (layout.vertical) "Vertical cards" else "Horizontal cards", Glyph.VisualNovel, onClick = onVnSettings)
        }
        EInkChoices("Spacing", ReaderSpacing.entries.map { it to it.title }, layout.spacing) {
            onLayout(layout.copy(spacing = it, lineSpacing = it.lines, paragraphSpacing = it.paragraphs))
        }
        EInkChoices("Margins", ReaderMargins.entries.map { it to it.title }, layout.margins) {
            onLayout(layout.copy(margins = it, marginH = it.horizontal, marginV = it.vertical))
        }
        val paged = !layout.vertical && !layout.continuousScroll && !layout.visualNovel
        EInkToggleRow("Two pages on wide screens", null, layout.spread, paged) { onLayout(layout.copy(spread = it)) }
        if (layout.spread && paged) EInkToggleRow("Two pages on narrow screens too", null, layout.forceSpread) { onLayout(layout.copy(forceSpread = it)) }
    }
    PageSection("Fine-tune") {
        EInkStepper("Line spacing", layout.effectiveLineSpacing, 1.2f..2.6f, 0.05f, { "${two(it)}×" }) { onLayout(layout.copy(lineSpacing = it)) }
        EInkToggleRow("Use book's paragraph spacing", null, layout.bookDefaultParagraphSpacing) {
            onLayout(layout.copy(paragraphSpacing = if (it) -1f else layout.spacing.paragraphs))
        }
        if (!layout.bookDefaultParagraphSpacing) {
            EInkStepper("Paragraph spacing", layout.effectiveParagraphSpacing, 0f..2f, 0.05f, { "${two(it)} em" }) { onLayout(layout.copy(paragraphSpacing = it)) }
        }
        EInkToggleRow("Remove paragraph indent", null, layout.noParagraphIndent) { onLayout(layout.copy(noParagraphIndent = it)) }
        EInkStepper("Side margins", layout.effectiveMarginH.toFloat(), 4f..64f, 1f, { "${it.roundToInt()} dp" }) { onLayout(layout.copy(marginH = it.roundToInt())) }
        EInkStepper("Top and bottom margins", layout.effectiveMarginV.toFloat(), 4f..48f, 1f, { "${it.roundToInt()} dp" }) { onLayout(layout.copy(marginV = it.roundToInt())) }
        // One step below the shortest line stands for no limit.
        val longest = layout.effectiveMaxLineWidthDp.let { if (it < 360) 340f else it.toFloat() }
        EInkStepper("Longest line", longest, 340f..960f, 20f, { if (it < 350f) "Auto" else "${it.roundToInt()} dp" }) {
            onLayout(layout.copy(maxLineWidthDp = if (it < 350f) 0 else it.roundToInt()))
        }
    }
    val visFlags = visibleLanguageFlags(LocalVisibleLangCodes.current)
    val furigana = @Composable {
        EInkChoices("Japanese furigana", JapaneseFuriganaMode.entries.map { it to it.title }, layout.furiganaMode, enabled = layout.showRuby) { onLayout(layout.copy(furiganaMode = it)) }
    }
    val latin = @Composable {
        EInkChoices("Latin hyphenation", LatinHyphenationMode.entries.map { it to it.title }, layout.latinHyphenation) { onLayout(layout.copy(latinHyphenation = it)) }
        EInkToggleRow("Hanging punctuation", "Marks stand in the margin of Latin-script books", layout.latinOpticalMargins) { onLayout(layout.copy(latinOpticalMargins = it)) }
    }
    val korean = @Composable {
        EInkChoices("Korean line breaks", KoreanLineBreaks.entries.map { it to it.shortTitle }, layout.koBreaks) { onLayout(layout.copy(koBreaks = it)) }
        EInkChoices("Korean paragraph indent", KoreanParagraphIndent.entries.map { it to it.shortTitle }, layout.koIndent) { onLayout(layout.copy(koIndent = it)) }
    }
    PageSection("Words") {
        if (language == null && visFlags.hasZhOrJa || language?.isChinese == true || language == BookLanguage.Japanese) {
            EInkToggleRow("Pronunciation guides", null, layout.showRuby) { onLayout(layout.copy(showRuby = it)) }
        }
        if (language == BookLanguage.Japanese) furigana()
        marking()
        if (language?.isLatin == true) latin()
        if (language != null && !language.isLatin || (language == null && visFlags.hasCjk)) {
            EInkToggleRow(if (language == BookLanguage.Korean) "Bracket and middle-dot spacing" else "Squeeze marks side by side", null, layout.squeezePunct) { onLayout(layout.copy(squeezePunct = it)) }
        }
        if ((language != null && !language.isLatin && language != BookLanguage.Korean) || (language == null && visFlags.hasZhOrJa)) {
            EInkToggleRow("Space around Latin and digits", null, layout.latinGap) { onLayout(layout.copy(latinGap = it)) }
        }
        if (language == BookLanguage.Korean) korean()
    }
    if (language == null && (visFlags.hasJa || visFlags.hasLatin || visFlags.hasKo)) PageSection("Languages") {
        if (visFlags.hasJa) furigana()
        if (visFlags.hasLatin) latin()
        if (visFlags.hasKo) korean()
    }
}

// ---- Reading tools ----

/** The tools of the reader: a list, or in the e-reader edition all of them at once as tiles. */
@Composable
internal fun ReaderTools(content: @Composable () -> Unit) {
    if (!BuildConfig.EREADER_BUILD) return content()
    Layout(content, Modifier.fillMaxWidth()) { tiles, constraints ->
        val gap = 8.dp.roundToPx()
        val across = if (constraints.maxWidth < 380.dp.roundToPx()) 3 else 4
        val wide = (constraints.maxWidth - gap * (across - 1)) / across
        val high = 92.dp.roundToPx()
        val placed = tiles.sortedBy { it.layoutId as? Int ?: Int.MAX_VALUE }.map { it.measure(Constraints.fixed(wide, high)) }
        val lines = (placed.size + across - 1) / across
        layout(constraints.maxWidth, (lines * (high + gap) - gap).coerceAtLeast(0)) {
            placed.forEachIndexed { i, tile -> tile.placeRelative(i % across * (wide + gap), i / across * (high + gap)) }
        }
    }
}

/** One of [ReaderTools]. [place] orders the tiles, [short] is their name. */
@Composable
internal fun ReaderTool(
    title: String,
    detail: String? = null,
    glyph: Glyph? = null,
    place: Int,
    short: String = title,
    picture: (@Composable () -> Unit)? = null,
    filled: Boolean = false,
    onClick: () -> Unit,
) {
    if (!BuildConfig.EREADER_BUILD) return ActionRow(title, detail, glyph, picture = picture, filled = filled, onClick = onClick)
    val p = LocalYedu.current
    val shape = RoundedCornerShape(8.dp)
    Column(
        Modifier.layoutId(place).clip(shape).border(1.5.dp, p.border, shape).clickable(role = Role.Button, onClick = onClick).padding(horizontal = 4.dp, vertical = 8.dp),
        Arrangement.spacedBy(6.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
    ) {
        if (picture != null) picture() else if (glyph != null) Symbol(glyph, p.text, 26, filled = filled)
        Text(short, color = p.text, style = MaterialTheme.typography.labelMedium, textAlign = TextAlign.Center, minLines = 2, maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
}
