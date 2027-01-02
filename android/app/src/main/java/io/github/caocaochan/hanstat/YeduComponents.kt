package io.github.caocaochan.hanstat

import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenu
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SheetState
import androidx.compose.material3.SheetValue
import androidx.compose.material3.SliderState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

private val coverCache = object : LruCache<String, ImageBitmap>(
    if (BuildConfig.EREADER_BUILD) 4 * 1024 * 1024 else 12 * 1024 * 1024,
) {
    override fun sizeOf(key: String, value: ImageBitmap) = value.width * value.height * 4
}

internal fun trimBookCoverCache() {
    coverCache.evictAll()
}

/**
 * State for `Slider(state = …)` that follows [value] the way Material's deprecated `Slider(value = …)` did:
 * one state per [steps]/[valueRange] pair, re-synced to [value] on every recomposition, so the thumb tracks
 * values changed elsewhere (reset buttons, typed entries, sync). The caller's `onValueChange` must update [value].
 */
@Composable
internal fun rememberSyncedSliderState(value: Float, valueRange: ClosedFloatingPointRange<Float>, steps: Int = 0): SliderState {
    val state = remember(steps, valueRange) { SliderState(value, steps, valueRange) }
    state.value = value
    return state
}

@Composable
internal fun GlyphButton(glyph: Glyph, description: String, modifier: Modifier = Modifier, enabled: Boolean = true, onClick: () -> Unit) {
    val p = LocalYedu.current
    IconButton(
        onClick,
        enabled = enabled,
        modifier = modifier.minimumInteractiveComponentSize().semantics { contentDescription = description },
    ) {
        Symbol(glyph, if (enabled) p.text else p.muted.copy(alpha = 0.45f))
    }
}

/** Opens Settings from the top of a tab, when the bar below has no place for it. */
internal val LocalOpenSettings = androidx.compose.runtime.staticCompositionLocalOf<(() -> Unit)?> { null }

/** Active toggles use Reed's stronger weight and the accent colour. */
@Composable
internal fun GlyphToggle(glyph: Glyph, on: Boolean, description: String, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val p = LocalYedu.current
    IconButton(
        onClick,
        modifier = modifier.minimumInteractiveComponentSize().semantics {
            contentDescription = description
            stateDescription = if (on) "On" else "Off"
        },
    ) {
        Symbol(glyph, if (on) p.accentText else p.text, filled = on)
    }
}

@Composable
internal fun SectionHeading(title: String, action: String? = null, onAction: () -> Unit = {}) {
    SectionHeading(title = title, action = action, showChevron = false, onAction = onAction)
}

@Composable
internal fun SectionHeading(title: String, action: String?, showChevron: Boolean, onAction: () -> Unit) {
    if (titledByPanel(title, action, onAction)) return
    val p = LocalYedu.current
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(
            title,
            Modifier.weight(1f).semantics { heading() },
            style = MaterialTheme.typography.titleLarge,
        )
        if (action != null) {
            TextButton(
                onClick = onAction,
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
                modifier = Modifier.minimumInteractiveComponentSize(),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    Text(action, style = MaterialTheme.typography.labelLarge)
                    if (showChevron) Symbol(Glyph.Next, p.accentText, 14)
                }
            }
        }
    }
}

internal fun decodeSampledCover(path: String, maxDimPx: Int = 420): ImageBitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(path, bounds)
    val w = bounds.outWidth
    val h = bounds.outHeight
    if (w <= 0 || h <= 0) return null
    var sample = 1
    while (w / (sample * 2) >= maxDimPx || h / (sample * 2) >= maxDimPx) {
        sample *= 2
    }
    val opts = BitmapFactory.Options().apply { inSampleSize = sample }
    return BitmapFactory.decodeFile(path, opts)?.asImageBitmap()
}

@Composable
internal fun Cover(book: LibraryBook, modifier: Modifier = Modifier, shown: ShownCover? = null) {
    val image = when (book.coverName) {
        "cover_mist" -> R.drawable.cover_mist
        "cover_garden" -> R.drawable.cover_garden
        "cover_sea" -> R.drawable.cover_sea
        else -> null
    }
    val coverFile = book.imported?.coverFile
    val coverPath = coverFile?.path
    // Synchronous cache lookup avoids an IO dispatch and placeholder flash on cache hits.
    val cachedArt = remember(coverPath) { coverPath?.let { coverCache.get(it) } }
    val loadedCover by produceState(cachedArt?.let { coverPath!! to it }, coverPath) {
        if (coverPath == null) {
            value = null
        } else if (value?.first != coverPath) {
            value = FirstHome.loading {
                withContext(Dispatchers.IO) {
                    val bitmap = coverCache.get(coverPath) ?: decodeSampledCover(coverPath)?.also {
                        coverCache.put(coverPath, it)
                    }
                    bitmap?.let { coverPath to it }
                }
            }
        }
    }
    val art = if (shown != null) shown.image else cachedArt ?: loadedCover?.takeIf { it.first == coverPath }?.second
    val p = LocalYedu.current
    val eink = LocalEInkSettings.current
    val mono = eink.grayscaleImages
    val imgFilter = if (mono) EInkComposeGrayscaleFilter else null
    val bgTint = if (BuildConfig.EREADER_BUILD) p.base else book.coverTint
    val surface = LocalYeduSurface.current
    val coverRadius = if (surface.eink) 6.dp else 9.dp
    Box(
        modifier
            .aspectRatio(2f / 3f)
            .pageRow()
            .clip(RoundedCornerShape(coverRadius))
            .background(bgTint)
            .drawWithContent {
                drawContent()
                if (surface.useSpineCrease) {
                    val creaseWidth = 8.dp.toPx().coerceAtMost(size.width * 0.18f)
                    drawRect(
                        brush = Brush.horizontalGradient(
                            0.0f to Color.White.copy(alpha = 0.22f),
                            0.25f to Color.White.copy(alpha = 0.05f),
                            0.48f to Color.Black.copy(alpha = 0.26f),
                            0.72f to Color.White.copy(alpha = 0.08f),
                            1.0f to Color.Transparent,
                            startX = 0f,
                            endX = creaseWidth,
                        ),
                        topLeft = Offset.Zero,
                        size = Size(creaseWidth, size.height),
                    )
                }
            },
    ) {
        if (art != null) {
            CoverPart(shown ?: ShownCover(art), art, imgFilter)
        } else if (image != null) {
            Image(painterResource(image), null, Modifier.matchParentSize(), contentScale = ContentScale.Crop, colorFilter = imgFilter)
        }
        if (!BuildConfig.EREADER_BUILD) CoverVeil()
        if (art == null) CoverTitle(book.title, book.language.isChinese)
        val borderWidth = if (surface.eink) 1.5.dp else 1.dp
        val borderColor = if (surface.eink) p.border else Color.White.copy(alpha = 0.14f)
        Box(Modifier.matchParentSize().border(borderWidth, borderColor, RoundedCornerShape(coverRadius)))
    }
}

/** Behind the title of a cover that is drawn. */
internal val CoverTint = Color(0xFF415067)

@Composable
private fun BoxScope.CoverVeil() = Box(
    Modifier.matchParentSize().background(Brush.verticalGradient(listOf(Color(0x9E11111B), Color.Transparent, Color(0x4411111B)), endY = 260f)),
)

@Composable
private fun BoxScope.CoverTitle(title: String, chinese: Boolean) {
    // Latin titles wrap only between words ("Yedu-K/orean" on a small cover): allow one
    // line per word, at most three, and shrink until it fits. CJK titles break anywhere.
    val cjk = title.any { it.code >= 0x2E80 }
    val words = title.split(' ', '-', '_').count { it.isNotEmpty() }
    val font = if (chinese) LocalChineseUiFont.current ?: FontFamily.Serif else FontFamily.Serif
    Text(
        title,
        Modifier.align(Alignment.TopCenter).padding(horizontal = 8.dp, vertical = 13.dp),
        color = if (BuildConfig.EREADER_BUILD) LocalYedu.current.text else Color(0xFFF9E2AF),
        style = TextStyle(fontFamily = font, fontSize = 17.sp, lineHeight = 1.12.em),
        maxLines = if (cjk) 2 else words.coerceIn(1, 3),
        overflow = TextOverflow.Ellipsis,
        autoSize = if (cjk) null else TextAutoSize.StepBased(minFontSize = 9.sp, maxFontSize = 17.sp, stepSize = 0.5.sp),
    )
}

/** The drawn cover of what has no picture. */
@Composable
internal fun BoxScope.CoverCard(title: String, chinese: Boolean) {
    if (!BuildConfig.EREADER_BUILD) {
        Box(Modifier.matchParentSize().background(CoverTint))
        CoverVeil()
    }
    CoverTitle(title, chinese)
}

/** A cover with a pencil that opens its editor. */
@Composable
internal fun EditableCover(label: String, onEdit: (() -> Unit)?, cover: @Composable () -> Unit) {
    val p = LocalYedu.current
    Box(Modifier.clickable(enabled = onEdit != null, onClickLabel = label, role = Role.Button) { onEdit?.invoke() }) {
        cover()
        if (onEdit != null) Box(
            Modifier.align(Alignment.BottomEnd).padding(5.dp).size(26.dp).clip(CircleShape).background(p.base.copy(alpha = if (p.isEInk) 1f else 0.92f))
                .border(if (p.isEInk) 1.5.dp else 1.dp, p.border, CircleShape),
            Alignment.Center,
        ) { Symbol(Glyph.Edit, p.text, 14) }
    }
}

internal fun clampProgress(value: Float): Float = if (value.isNaN()) 0f else value.coerceIn(0f, 1f)

@Composable
internal fun ProgressLine(value: Float, color: Color, modifier: Modifier = Modifier) {
    val p = LocalYedu.current
    val progress = clampProgress(value)
    if (BuildConfig.EREADER_BUILD) {
        Box(
            modifier.height(6.dp).border(1.dp, p.border, CircleShape).clip(CircleShape).background(p.base).semantics {
                progressBarRangeInfo = ProgressBarRangeInfo(progress, 0f..1f)
            },
        ) {
            Box(Modifier.fillMaxWidth(progress).height(6.dp).background(p.text, CircleShape))
        }
        return
    }
    Box(modifier.height(4.dp).clip(CircleShape).background(p.border).semantics {
        progressBarRangeInfo = ProgressBarRangeInfo(progress, 0f..1f)
    }) {
        val fill = Modifier.fillMaxWidth(progress).height(4.dp)
        val end = p.gradientEnd
        Box(
            if (end != null && color == p.accent) {
                fill.background(Brush.horizontalGradient(listOf(color, end)), CircleShape)
            } else {
                fill.background(color, CircleShape)
            },
        )
    }
}

@Composable
internal fun ActionRow(
    title: String,
    detail: String? = null,
    glyph: Glyph? = null,
    showChevron: Boolean = true,
    titleFontFamily: FontFamily? = null,
    /** Stands in front instead of [glyph]. */
    picture: (@Composable () -> Unit)? = null,
    filled: Boolean = false,
    onClick: (() -> Unit)? = null,
) {
    val p = LocalYedu.current
    val compact = BuildConfig.EREADER_BUILD
    val base = Modifier.fillMaxWidth().clip(RoundedCornerShape(if (compact) 8.dp else 12.dp))
    val clickableMod = if (onClick != null) base.clickable(role = Role.Button, onClick = onClick) else base
    Row(
        clickableMod.padding(
            horizontal = if (compact) 12.dp else 14.dp,
            vertical = if (compact) 10.dp else 13.dp,
        ),
        horizontalArrangement = Arrangement.spacedBy(if (compact) 12.dp else 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (picture != null) picture() else if (glyph != null) Symbol(glyph, p.accent, if (compact) 20 else 21, filled = filled)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(if (compact) 2.dp else 3.dp)) {
            Text(
                title,
                style = if (titleFontFamily != null) {
                    MaterialTheme.typography.titleSmall.copy(fontFamily = titleFontFamily)
                } else {
                    MaterialTheme.typography.titleSmall
                },
            )
            if (detail != null) Text(detail, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        if (showChevron && onClick != null) Symbol(Glyph.Next, p.muted, if (compact) 17 else 17)
    }
}

@Composable
internal fun AppearancePicker(appearance: Appearance, onSelect: (Appearance) -> Unit) {
    val p = LocalYedu.current
    val scaledDensity = LocalDensity.current
    val shape = RoundedCornerShape(12.dp)
    var expanded by remember { mutableStateOf(false) }
    Box {
        Row(
            Modifier.fillMaxWidth().clip(shape).background(p.mantle).border(1.dp, p.border, shape)
                .clickable(role = Role.Button) { expanded = true }
                .heightIn(min = 52.dp).padding(horizontal = 14.dp, vertical = 10.dp),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Symbol(Glyph.Theme, p.accentText, 20)
            Text("App theme", color = p.text, style = MaterialTheme.typography.titleSmall)
            Text(appearance.title, Modifier.weight(1f), color = p.accentText, style = MaterialTheme.typography.labelLarge)
            Symbol(Glyph.Expand, p.muted, 16)
        }
        DropdownMenu(
            expanded = expanded,
            onDismissRequest = { expanded = false },
            containerColor = p.mantle,
            shape = shape,
        ) {
            CompositionLocalProvider(LocalDensity provides scaledDensity) {
                for (option in Appearance.entries) {
                    if (option == Appearance.Light || option == Appearance.YeduSystem) {
                        HorizontalDivider(color = p.border)
                    }
                    val active = option == appearance
                    DropdownMenuItem(
                        modifier = Modifier.semantics { selected = active },
                        text = { Text(option.title, color = if (active) p.accentText else p.text) },
                        leadingIcon = {
                            val light = option.palette(false)
                            val dark = option.palette(true)
                            Row(horizontalArrangement = Arrangement.spacedBy(3.dp)) {
                                for (color in listOf(light.base, dark.accent, dark.teal)) {
                                    Box(Modifier.size(12.dp).background(color, CircleShape)
                                        .border(1.dp, p.text.soft(0.18f), CircleShape))
                                }
                            }
                        },
                        trailingIcon = {
                            if (active) Symbol(Glyph.Confirm, p.accentText, 18) else Spacer(Modifier.size(18.dp))
                        },
                        onClick = {
                            expanded = false
                            onSelect(option)
                        },
                    )
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun YeduDropdown(
    label: String,
    options: List<String>,
    selected: String,
    onSelect: (String) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
) {
    if (BuildConfig.EREADER_BUILD) return EInkDropdown(label, options.map { it to it }, selected, enabled, modifier, onSelect)
    val p = LocalYedu.current
    val scaledDensity = LocalDensity.current
    var expanded by remember { mutableStateOf(false) }
    ExposedDropdownMenuBox(
        expanded = expanded && enabled,
        onExpandedChange = { if (enabled) expanded = it },
        modifier = modifier.fillMaxWidth(),
    ) {
        OutlinedTextField(
            value = selected,
            onValueChange = {},
            readOnly = true,
            enabled = enabled,
            singleLine = true,
            label = { Text(label) },
            trailingIcon = { Symbol(if (expanded && enabled) Glyph.Collapse else Glyph.Expand, if (enabled) p.muted else p.muted.copy(alpha = 0.45f), 16) },
            shape = RoundedCornerShape(12.dp),
            modifier = Modifier
                .fillMaxWidth()
                .menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable, enabled),
        )
        ExposedDropdownMenu(
            expanded = expanded && enabled,
            onDismissRequest = { expanded = false },
            containerColor = p.mantle,
        ) {
            CompositionLocalProvider(LocalDensity provides scaledDensity) {
                options.forEach { option ->
                    val isSelected = option == selected
                    DropdownMenuItem(
                        text = {
                            Text(
                                option,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                color = if (isSelected) p.accent else p.text,
                            )
                        },
                        trailingIcon = if (isSelected) {
                            { Symbol(Glyph.Confirm, p.accent, 18) }
                        } else {
                            null
                        },
                        onClick = {
                            expanded = false
                            onSelect(option)
                        },
                    )
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun <T> YeduKeyedDropdown(
    label: String,
    items: List<Pair<T, String>>,
    selectedKey: T?,
    onSelect: (T) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
) {
    if (BuildConfig.EREADER_BUILD) return EInkDropdown(label, items, selectedKey, enabled, modifier, onSelect)
    val p = LocalYedu.current
    val scaledDensity = LocalDensity.current
    var expanded by remember { mutableStateOf(false) }
    val selectedLabel = items.firstOrNull { it.first == selectedKey }?.second.orEmpty()
    ExposedDropdownMenuBox(
        expanded = expanded && enabled,
        onExpandedChange = { if (enabled) expanded = it },
        modifier = modifier.fillMaxWidth(),
    ) {
        OutlinedTextField(
            value = selectedLabel,
            onValueChange = {},
            readOnly = true,
            enabled = enabled,
            singleLine = true,
            label = { Text(label) },
            trailingIcon = { Symbol(if (expanded && enabled) Glyph.Collapse else Glyph.Expand, if (enabled) p.muted else p.muted.copy(alpha = 0.45f), 16) },
            shape = RoundedCornerShape(12.dp),
            modifier = Modifier
                .fillMaxWidth()
                .menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable, enabled),
        )
        ExposedDropdownMenu(
            expanded = expanded && enabled,
            onDismissRequest = { expanded = false },
            containerColor = p.mantle,
        ) {
            CompositionLocalProvider(LocalDensity provides scaledDensity) {
                items.forEach { (key, optionLabel) ->
                    val isSelected = key == selectedKey
                    DropdownMenuItem(
                        text = {
                            Text(
                                optionLabel,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                color = if (isSelected) p.accent else p.text,
                            )
                        },
                        trailingIcon = if (isSelected) {
                            { Symbol(Glyph.Confirm, p.accent, 18) }
                        } else {
                            null
                        },
                        onClick = {
                            expanded = false
                            onSelect(key)
                        },
                    )
                }
            }
        }
    }
}

/**
 * Languages the user already has data in (imported books, reading logs, word lists,
 * curriculum levels, manual marks, or saved names), keyed by [BookLanguage.dictCode].
 */
internal fun activeLanguageCodes(
    books: List<ImportedBook>,
    vocab: VocabularyState,
    studiedLanguages: List<String> = emptyList(),
): Set<String> = buildSet {
    addAll(studiedLanguages)
    books.forEach { add(it.language.dictCode) }
    vocab.readBooks.forEach { add(it.lang) }
    vocab.wordLists.forEach { add(it.lang) }
    vocab.markedKnownByLang.forEach { (k, v) -> if (v.isNotEmpty()) add(k) }
    vocab.markedUnknownByLang.forEach { (k, v) -> if (v.isNotEmpty()) add(k) }
    vocab.namesByLang.forEach { (k, v) -> if (v.isNotEmpty()) add(k) }
    vocab.acrossByLang.forEach { (k, v) -> if (v.words.isNotEmpty()) add(k) }
    if (vocab.hsk2025Levels.isNotEmpty() || vocab.hsk2021Levels.isNotEmpty() ||
        vocab.hsk2Levels.isNotEmpty() || vocab.tocflLevels.isNotEmpty()
    ) add("zh")
    if (vocab.koreanLevels.isNotEmpty()) add("ko")
    if (vocab.jlptLevels.isNotEmpty()) add("ja")
    if (vocab.cefrEnLevels.isNotEmpty()) add("en")
    if (vocab.cefrDeLevels.isNotEmpty()) add("de")
    if (vocab.cefrFrLevels.isNotEmpty()) add("fr")
    if (vocab.cefrEsLevels.isNotEmpty()) add("es")
    if (vocab.cefrIdLevels.isNotEmpty()) add("id")
}

internal fun partitionLanguages(
    languages: List<BookLanguage>,
    activeLangCodes: Set<String>,
): Pair<List<BookLanguage>, List<BookLanguage>> {
    if (activeLangCodes.isEmpty()) return languages to emptyList()
    val active = languages.filter { it.dictCode in activeLangCodes }
    val other = languages.filterNot { it.dictCode in activeLangCodes }
    return if (active.isNotEmpty() && other.isNotEmpty()) active to other else languages to emptyList()
}

/**
 * Languages visible in the UI: [studiedLanguages] (in user order) unioned with
 * [extraExistingCodes] (concrete existing data for the given scope, e.g. library books,
 * decks, configured Anki profiles, or installed models). Falls back to all supported
 * languages only when both are empty.
 */
internal fun visibleLanguageCodes(
    studiedLanguages: List<String>,
    extraExistingCodes: Collection<String> = emptyList(),
): List<String> {
    val allowed = BookLanguage.supportedCodeSet
    val out = ArrayList<String>()
    for (raw in studiedLanguages) {
        val code = raw.trim().lowercase()
        if (code in allowed && code !in out) out.add(code)
    }
    for (raw in extraExistingCodes) {
        val code = raw.trim().lowercase()
        if (code in allowed && code !in out) out.add(code)
    }
    if (out.isEmpty()) {
        return BookLanguage.languageGroups.map { it.dictCode }
    }
    return out
}

internal fun visibleBookLanguages(
    studiedLanguages: List<String>,
    extraExistingCodes: Collection<String> = emptyList(),
    languages: List<BookLanguage> = BookLanguage.languageGroups,
): List<BookLanguage> {
    val codes = visibleLanguageCodes(studiedLanguages, extraExistingCodes)
    val byCode = languages.groupBy { it.dictCode }
    val ordered = ArrayList<BookLanguage>()
    for (code in codes) {
        byCode[code]?.forEach { if (it !in ordered) ordered.add(it) }
    }
    return ordered.ifEmpty { languages }
}

internal fun defaultVisibleLanguage(
    studiedLanguages: List<String>,
    extraExistingCodes: Collection<String> = emptyList(),
): BookLanguage = visibleBookLanguages(studiedLanguages, extraExistingCodes).firstOrNull() ?: BookLanguage.Simplified

internal data class VisibleLanguageFlags(val codes: Set<String>) {
    val hasZh: Boolean get() = "zh" in codes
    val hasJa: Boolean get() = "ja" in codes
    val hasKo: Boolean get() = "ko" in codes
    val hasEs: Boolean get() = "es" in codes
    val hasCjk: Boolean get() = hasZh || hasJa || hasKo
    val hasZhOrJa: Boolean get() = hasZh || hasJa
    val hasLatin: Boolean get() = "en" in codes || "de" in codes || "fr" in codes || "es" in codes || "id" in codes
    val hasGenderLang: Boolean get() = "de" in codes || "fr" in codes || "es" in codes
    val hasCatalogues: Boolean get() = hasZh || hasKo
}

internal val LocalVisibleLangCodes = androidx.compose.runtime.staticCompositionLocalOf<List<String>> {
    BookLanguage.languageGroups.map { it.dictCode }
}

internal fun visibleLanguageFlags(codes: Collection<String>): VisibleLanguageFlags =
    VisibleLanguageFlags(codes.mapTo(LinkedHashSet()) { it.trim().lowercase() })

internal fun visibleLanguageFlags(
    studiedLanguages: List<String>,
    extraExistingCodes: Collection<String> = emptyList(),
): VisibleLanguageFlags = VisibleLanguageFlags(visibleLanguageCodes(studiedLanguages, extraExistingCodes).toSet())

/**
 * Compact Material 3 dropdown filter chip for selecting a reading language.
 * Shows only the user's visible languages (`activeLangCodes`, or all `languages`
 * when `activeLangCodes` is empty).
 */
@Composable
internal fun YeduLanguageChip(
    selected: BookLanguage,
    onSelect: (BookLanguage) -> Unit,
    modifier: Modifier = Modifier,
    languages: List<BookLanguage> = BookLanguage.languageGroups,
    activeLangCodes: Set<String> = emptySet(),
) {
    val p = LocalYedu.current
    val surface = LocalYeduSurface.current
    var expanded by remember { mutableStateOf(false) }
    val visible = remember(languages, activeLangCodes, selected) {
        val filtered = if (activeLangCodes.isEmpty()) {
            languages
        } else {
            val ordered = ArrayList<BookLanguage>()
            val byCode = languages.groupBy { it.dictCode }
            for (code in activeLangCodes) {
                byCode[code]?.forEach { if (it !in ordered) ordered.add(it) }
            }
            ordered.ifEmpty { languages }
        }
        if (filtered.any { it.dictCode == selected.dictCode }) filtered else listOf(selected) + filtered
    }
    Box(modifier) {
        FilterChip(
            selected = true,
            onClick = { if (visible.size > 1) expanded = true },
            label = {
                Text(
                    selected.groupLabel,
                    maxLines = 1,
                    softWrap = false,
                    overflow = TextOverflow.Ellipsis,
                )
            },
            trailingIcon = if (visible.size > 1) {
                {
                    Symbol(
                        if (expanded) Glyph.Collapse else Glyph.Expand,
                        if (surface.eink) p.onAccent else p.accentText,
                        14,
                    )
                }
            } else {
                null
            },
            shape = CircleShape,
            colors = FilterChipDefaults.filterChipColors(
                selectedContainerColor = if (surface.eink) p.text else p.mantle,
                selectedLabelColor = if (surface.eink) p.onAccent else p.text,
                selectedTrailingIconColor = if (surface.eink) p.onAccent else p.accentText,
            ),
            border = FilterChipDefaults.filterChipBorder(
                enabled = true,
                selected = true,
                selectedBorderColor = if (surface.eink) p.text else p.border.soft(0.75f),
                selectedBorderWidth = if (surface.eink) 1.5.dp else 1.dp,
            ),
            modifier = Modifier.semantics {
                contentDescription = "Language: ${selected.groupLabel}"
                if (visible.size > 1) {
                    stateDescription = if (expanded) "Expanded" else "Collapsed"
                }
            },
        )
        val scaledDensity = LocalDensity.current
        DropdownMenu(
            expanded = expanded && visible.size > 1,
            onDismissRequest = { expanded = false },
            containerColor = p.mantle,
            shape = RoundedCornerShape(12.dp),
            modifier = Modifier.heightIn(max = 360.dp),
        ) {
            CompositionLocalProvider(LocalDensity provides scaledDensity) {
            visible.forEach { lang ->
                val isSelected = lang.dictCode == selected.dictCode
                DropdownMenuItem(
                    text = {
                        Text(
                            lang.groupLabel,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            color = if (isSelected) p.accentText else p.text,
                        )
                    },
                    trailingIcon = if (isSelected) {
                        { Symbol(Glyph.Confirm, p.accentText, 18) }
                    } else {
                        null
                    },
                    onClick = {
                        expanded = false
                        onSelect(lang)
                    },
                )
            }
            }
        }
    }
}

/**
 * Full-width Material 3 exposed dropdown menu for choosing a reading language inside
 * forms, bottom sheets, and tool panels (Reading Path, Anki card destination, etc.).
 * Shows only the user's visible languages (`activeLangCodes`).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun YeduLanguageDropdown(
    label: String,
    selected: BookLanguage,
    onSelect: (BookLanguage) -> Unit,
    modifier: Modifier = Modifier,
    languages: List<BookLanguage> = BookLanguage.languageGroups,
    activeLangCodes: Set<String> = emptySet(),
    enabled: Boolean = true,
) {
    val p = LocalYedu.current
    var expanded by remember { mutableStateOf(false) }
    val visible = remember(languages, activeLangCodes, selected) {
        val filtered = if (activeLangCodes.isEmpty()) {
            languages
        } else {
            val ordered = ArrayList<BookLanguage>()
            val byCode = languages.groupBy { it.dictCode }
            for (code in activeLangCodes) {
                byCode[code]?.forEach { if (it !in ordered) ordered.add(it) }
            }
            ordered.ifEmpty { languages }
        }
        if (filtered.any { it.dictCode == selected.dictCode }) filtered else listOf(selected) + filtered
    }
    ExposedDropdownMenuBox(
        expanded = expanded && enabled && visible.size > 1,
        onExpandedChange = { if (enabled && visible.size > 1) expanded = it },
        modifier = modifier.fillMaxWidth(),
    ) {
        OutlinedTextField(
            value = selected.groupLabel,
            onValueChange = {},
            readOnly = true,
            enabled = enabled,
            singleLine = true,
            label = { Text(label) },
            trailingIcon = if (visible.size > 1) {
                { Symbol(if (expanded && enabled) Glyph.Collapse else Glyph.Expand, if (enabled) p.muted else p.muted.copy(alpha = 0.45f), 16) }
            } else {
                null
            },
            shape = RoundedCornerShape(12.dp),
            modifier = Modifier
                .fillMaxWidth()
                .menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable, enabled && visible.size > 1),
        )
        val scaledDensity = LocalDensity.current
        ExposedDropdownMenu(
            expanded = expanded && enabled && visible.size > 1,
            onDismissRequest = { expanded = false },
            containerColor = p.mantle,
            modifier = Modifier.heightIn(max = 360.dp),
        ) {
            CompositionLocalProvider(LocalDensity provides scaledDensity) {
            visible.forEach { lang ->
                val isSelected = lang.dictCode == selected.dictCode
                DropdownMenuItem(
                    text = {
                        Text(
                            lang.groupLabel,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            color = if (isSelected) p.accentText else p.text,
                        )
                    },
                    trailingIcon = if (isSelected) {
                        { Symbol(Glyph.Confirm, p.accentText, 18) }
                    } else {
                        null
                    },
                    onClick = {
                        expanded = false
                        onSelect(lang)
                    },
                )
            }
            }
        }
    }
}

private val integerNumberFormat = ThreadLocal.withInitial { java.text.NumberFormat.getIntegerInstance() }

internal fun formatCount(value: Number): String =
    integerNumberFormat.get()!!.format(value)

@Composable
internal fun OperationStatus(message: String, failed: Boolean) {
    val p = LocalYedu.current
    Text(message, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = if (failed) p.red else p.tealText)
}

@Composable
internal fun Metric(value: String, label: String, modifier: Modifier = Modifier, accent: Color = LocalYedu.current.text) {
    val p = LocalYedu.current
    Column(modifier, verticalArrangement = Arrangement.spacedBy(3.dp)) {
        FitText(value, MaterialTheme.typography.titleLarge.tabular(), color = accent)
        WordWrapText(label, MaterialTheme.typography.bodySmall, color = p.muted)
    }
}

/** Never smaller on the screen than 10.5 sp, whatever the interface scale. */
@Composable
private fun fitSize(style: TextStyle): TextAutoSize {
    val max: TextUnit = if (style.fontSize.isSp) style.fontSize else 14.sp
    val scale = (LocalDensity.current.density / LocalBaseDensity.current.density).coerceAtLeast(1f)
    val least = 10.5f / scale
    val min = if (max.value <= least) max else least.sp
    return TextAutoSize.StepBased(minFontSize = min, maxFontSize = max, stepSize = 0.5.sp)
}

/** A sheet from below in the size chosen in Settings: a window of its own forgets it. [whole]: never opens halfway. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun YeduSheet(
    close: () -> Unit,
    color: Color = LocalYedu.current.mantle,
    whole: Boolean = false,
    contentColor: Color = LocalYedu.current.text,
    scrimColor: Color? = null,
    dragHandle: (@Composable () -> Unit)? = null,
    /** E-reader edition: how much of the screen the docked panel may take; all of it makes a page of its own. */
    einkShare: Float = 0.92f,
    /** E-reader edition: stands beside the button that closes the panel. */
    einkTitle: String? = null,
    /** E-reader edition: goes to the panel this one was opened from. */
    einkBack: (() -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    if (BuildConfig.EREADER_BUILD) return EInkPanel(close, LocalYedu.current.base, contentColor, einkShare, einkTitle, einkBack, content)
    val resolvedScrim = scrimColor ?: if (BuildConfig.EREADER_BUILD) Color.Transparent else BottomSheetDefaults.ScrimColor
    val size = LocalDensity.current
    val inside: @Composable ColumnScope.() -> Unit = { CompositionLocalProvider(LocalDensity provides size) { content() } }
    val resolvedHandle: @Composable () -> Unit = dragHandle ?: { BottomSheetDefaults.DragHandle() }
    val scaledHandle: @Composable () -> Unit = { CompositionLocalProvider(LocalDensity provides size) { resolvedHandle() } }
    if (whole) {
        ModalBottomSheet(
            onDismissRequest = close,
            sheetState = rememberBottomSheetState(SheetValue.Hidden, setOf(SheetValue.Hidden, SheetValue.Expanded)),
            containerColor = color,
            contentColor = contentColor,
            scrimColor = resolvedScrim,
            dragHandle = scaledHandle,
            content = inside,
        )
    } else {
        ModalBottomSheet(
            onDismissRequest = close,
            containerColor = color,
            contentColor = contentColor,
            scrimColor = resolvedScrim,
            dragHandle = scaledHandle,
            content = inside,
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun YeduSheetWithState(
    close: () -> Unit,
    sheetState: SheetState,
    color: Color = LocalYedu.current.mantle,
    contentColor: Color = LocalYedu.current.text,
    scrimColor: Color = if (BuildConfig.EREADER_BUILD) Color.Transparent else BottomSheetDefaults.ScrimColor,
    dragHandle: (@Composable () -> Unit)? = { BottomSheetDefaults.DragHandle() },
    content: @Composable ColumnScope.() -> Unit,
) {
    if (BuildConfig.EREADER_BUILD) return EInkPanel(close, LocalYedu.current.base, contentColor, 0.92f, null, content = content)
    val size = LocalDensity.current
    val inside: @Composable ColumnScope.() -> Unit = { CompositionLocalProvider(LocalDensity provides size) { content() } }
    val scaledHandle: (@Composable () -> Unit)? = dragHandle?.let { handle ->
        { CompositionLocalProvider(LocalDensity provides size) { handle() } }
    }
    ModalBottomSheet(
        onDismissRequest = close,
        sheetState = sheetState,
        containerColor = color,
        contentColor = contentColor,
        scrimColor = scrimColor,
        dragHandle = scaledHandle,
        content = inside,
    )
}

/**
 * One line that shrinks to fit rather than wrap or clip: labels in tight rows (navigation, tabs,
 * metrics) at large system text sizes.
 */
@Composable
internal fun FitText(text: String, style: TextStyle, modifier: Modifier = Modifier, color: Color = Color.Unspecified) {
    Text(text, modifier, color = color, style = style, maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis, autoSize = fitSize(style))
}

/**
 * Wraps only between words: when a word is too long for the width, the text shrinks instead of
 * splitting it ("character/s"). A split word needs one more line than there are words.
 */
@Composable
internal fun WordWrapText(text: String, style: TextStyle, modifier: Modifier = Modifier, color: Color = Color.Unspecified) {
    val words = text.split(' ').count { it.isNotEmpty() }.coerceAtLeast(1)
    Text(text, modifier, color = color, style = style, maxLines = words, autoSize = fitSize(style))
}

@Composable
internal fun BrandedTitle() {
    val p = LocalYedu.current
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(35.dp).clip(RoundedCornerShape(11.dp)).tile(p.accent.copy(alpha = 0.15f), RoundedCornerShape(11.dp)), contentAlignment = Alignment.Center) {
            Symbol(Glyph.AppIcon, p.accent, 20)
        }
        Spacer(Modifier.width(10.dp))
        Text("夜读", style = MaterialTheme.typography.titleLarge, modifier = Modifier.semantics { heading() })
    }
}
