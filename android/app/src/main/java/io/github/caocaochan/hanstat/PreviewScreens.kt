package io.github.caocaochan.hanstat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.ScrollableDefaults
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt

@Composable
internal fun PreviewPanel(content: @Composable () -> Unit) {
    val scrollState = rememberScrollState()
    val jumpScroll = BuildConfig.EREADER_BUILD && LocalEInkSettings.current.paginatedLists
    Column(
        Modifier
            .fillMaxSize()
            .imePadding()
            .einkPageJumpScroll(scrollState, enabled = jumpScroll)
            .verticalScroll(
                state = scrollState,
                enabled = !jumpScroll,
                flingBehavior = if (BuildConfig.EREADER_BUILD) EInkZeroFling else ScrollableDefaults.flingBehavior(),
            )
            .padding(
                horizontal = if (BuildConfig.EREADER_BUILD) 14.dp else 20.dp,
                vertical = if (BuildConfig.EREADER_BUILD) 10.dp else 16.dp,
            ),
        verticalArrangement = Arrangement.spacedBy(if (BuildConfig.EREADER_BUILD) 8.dp else 16.dp),
        content = { content() },
    )
}

internal data class SettingsLiveBadges(
    val readingGoalMinutes: Int = 25,
    val dictBadge: String? = null,
    val dictHasUpdates: Boolean = false,
    val analysisBadge: String? = null,
    val dropboxBadge: String? = null,
    val dropboxError: Boolean = false,
    val ankiBadge: String? = null,
    val ankiBadgeWarning: Boolean = false,
    val ankiDetail: String = SettingsGroup.Anki.detail,
    val lastingTalesConnected: Boolean = false,
    val lastingTalesDetail: String = "Track reading progress, journeys & chapter counts",
)

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
internal fun SettingsPreview(
    appearance: Appearance,
    onAppearance: (Appearance) -> Unit,
    uiScale: Float,
    onUiScale: (Float) -> Unit,
    seasonal: Boolean,
    onSeasonal: (Boolean) -> Unit,
    onSync: () -> Unit,
    onDropbox: () -> Unit,
    onLastingTales: () -> Unit = {},
    badges: SettingsLiveBadges = SettingsLiveBadges(),
    onUpdates: () -> Unit,
    onDetail: (SettingsGroup) -> Unit,
    selectedGroup: SettingsGroup? = null,
    studiedLanguages: List<String> = emptyList(),
    onStudiedLanguages: (List<String>) -> Unit = {},
    onRunSetupWizard: () -> Unit = {},
) {
    val p = LocalYedu.current
    val openGuide = LocalOpenGuide.current
    val surface = LocalYeduSurface.current
    val context = LocalContext.current
    val fontStore = remember(context) { ReaderFontStore(context) }
    var chineseFonts by remember { mutableStateOf<List<InstalledFont>?>(null) }
    var showFontSheet by remember { mutableStateOf(false) }
    var showIconSheet by remember { mutableStateOf(false) }
    var showStudiedSheet by remember { mutableStateOf(false) }
    var currentIcon by remember(context, showIconSheet) { mutableStateOf(AppIcon.current(context)) }
    LaunchedEffect(FontDownloads.finished) {
        chineseFonts = withContext(Dispatchers.IO) {
            fontStore.scan().filter { fitsLanguage(it.info, BookLanguage.Simplified) }
        }
    }
    val chosenZhUi = ReaderTypefaces.chosenChineseUi()
    val zhFontEntries = remember(chineseFonts) {
        buildList {
            add("Default" to null)
            chineseFonts.orEmpty().forEach { installed ->
                add(installed.label to installed)
            }
        }
    }
    val selectedZhLabel = remember(chosenZhUi, zhFontEntries) {
        if (chosenZhUi == null) {
            "Default"
        } else {
            zhFontEntries.firstOrNull { (_, f) -> f?.name.equals(chosenZhUi.family, ignoreCase = true) }?.first
                ?: chosenZhUi.family
        }
    }
    val scalePct = (uiScale * 100f).roundToInt()

    PreviewPanel {
        if (!BuildConfig.EREADER_BUILD) {
            AppearancePicker(appearance, onAppearance)
        }

        // 1. Appearance
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            PreferenceSectionHeader("Appearance")
            PreferenceGroupCard {
                // Compact inline interface scale stepper row (aligned with PreferenceRow icon tiles)
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = if (surface.eink) 52.dp else 60.dp)
                        .padding(
                            horizontal = if (surface.eink) 12.dp else 14.dp,
                            vertical = if (surface.eink) 8.dp else 10.dp,
                        ),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(if (surface.eink) 10.dp else 12.dp),
                ) {
                    val tileShape = RoundedCornerShape(if (surface.eink) 7.dp else 9.dp)
                    Box(
                        modifier = Modifier
                            .size(if (surface.eink) 30.dp else 34.dp)
                            .clip(tileShape)
                            .background(if (surface.eink) p.base else p.accent.copy(alpha = if (p.dark) 0.16f else 0.11f))
                            .let { m -> if (surface.eink) m.border(1.dp, p.border, tileShape) else m },
                        contentAlignment = Alignment.Center,
                    ) {
                        Symbol(Glyph.Settings, p.accentText, if (surface.eink) 16 else 18)
                    }
                    // The buttons go below the title when both don't fit. "Reset" stands in the
                    // title, so that + and − stay where they are.
                    FlowRow(
                        Modifier.weight(1f),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        itemVerticalAlignment = Alignment.CenterVertically,
                    ) {
                        val changed = scalePct != 100
                        Column(
                            Modifier.clip(RoundedCornerShape(8.dp))
                                .clickable(enabled = changed, onClickLabel = "Reset to 100%", role = Role.Button) { onUiScale(1f) }
                                .padding(vertical = 4.dp),
                            verticalArrangement = Arrangement.spacedBy(2.dp),
                        ) {
                            Text("Interface scale", style = MaterialTheme.typography.titleSmall, color = p.text)
                            Text(
                                if (changed) "Reset to 100%" else "75%–150%",
                                style = MaterialTheme.typography.bodySmall.tabular(),
                                color = if (changed) p.accentText else p.muted,
                            )
                        }
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                            OutlinedButton(
                                onClick = { onUiScale((uiScale - 0.05f).coerceAtLeast(0.75f)) },
                                enabled = uiScale > 0.76f,
                                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                                modifier = Modifier.minimumInteractiveComponentSize(),
                            ) { Text("−") }
                            Text(
                                "$scalePct%",
                                style = MaterialTheme.typography.titleSmall.tabular(),
                                textAlign = TextAlign.Center,
                                modifier = Modifier.widthIn(min = 42.dp),
                            )
                            OutlinedButton(
                                onClick = { onUiScale((uiScale + 0.05f).coerceAtMost(1.50f)) },
                                enabled = uiScale < 1.49f,
                                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                                modifier = Modifier.minimumInteractiveComponentSize(),
                            ) { Text("+") }
                        }
                    }
                }
                PreferenceDivider()
                PreferenceRow(
                    title = "Chinese UI font",
                    detail = if (chineseFonts == null) "Scanning fonts…" else "$selectedZhLabel · Book titles & chapters",
                    glyph = Glyph.Type,
                    onClick = { showFontSheet = true },
                )
                PreferenceDivider()
                PreferenceRow(
                    title = "App icon",
                    detail = "${currentIcon.label} · Launcher icon design",
                    glyph = Glyph.AppIcon,
                    onClick = { showIconSheet = true },
                )
                PreferenceDivider()
                PreferenceRow(
                    title = "Achievement emblems",
                    detail = "${(Emblems.style ?: Emblems.load(context)).label} · Look of the achievements in Progress",
                    glyph = Glyph.Medal,
                    onClick = { Emblems.asked = true },
                )
                if (!surface.eink) {
                    PreferenceDivider()
                    Row(
                        Modifier.fillMaxWidth()
                            .toggleable(seasonal, role = Role.Switch, onValueChange = onSeasonal)
                            .padding(end = 14.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Box(Modifier.weight(1f)) {
                            PreferenceRow(
                                title = "Seasonal effects",
                                detail = "Snow on Home and a Santa hat all December",
                                glyph = Glyph.Seasonal,
                            )
                        }
                        YeduSwitch(checked = seasonal, onCheckedChange = null)
                    }
                    val reduced = LocalReducedMotion.current
                    PreferenceDivider()
                    Row(
                        Modifier.fillMaxWidth().toggleable(reduced.value, role = Role.Switch) { enabled ->
                            reduced.value = enabled
                            context.getSharedPreferences("reader", 0).edit().putBoolean("reduced_motion", enabled).apply()
                        }.padding(end = 14.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Box(Modifier.weight(1f)) {
                            PreferenceRow(title = "Reduced motion", detail = "Limit transitions and seasonal animation", glyph = Glyph.ReducedMotion)
                        }
                        YeduSwitch(checked = reduced.value, onCheckedChange = null)
                    }
                }
            }
        }

        // 2. Reading & Dictionary
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            PreferenceSectionHeader("Reading & dictionary")
            PreferenceGroupCard {
                PreferenceRow(
                    title = SettingsGroup.Reader.title,
                    detail = SettingsGroup.Reader.detail,
                    glyph = Glyph.Reader,
                    selected = selectedGroup == SettingsGroup.Reader,
                    onClick = { onDetail(SettingsGroup.Reader) },
                )
                PreferenceDivider()
                PreferenceRow(
                    title = SettingsGroup.Dictionary.title,
                    detail = SettingsGroup.Dictionary.detail,
                    glyph = Glyph.Dictionary,
                    badge = badges.dictBadge,
                    badgeColor = if (badges.dictHasUpdates) p.peach else p.accentText,
                    selected = selectedGroup == SettingsGroup.Dictionary,
                    onClick = { onDetail(SettingsGroup.Dictionary) },
                )
                if (!BuildConfig.EREADER_BUILD) {
                    PreferenceDivider()
                    PreferenceRow(
                        title = SettingsGroup.Voices.title,
                        detail = SettingsGroup.Voices.detail,
                        glyph = Glyph.ReadAloud,
                        selected = selectedGroup == SettingsGroup.Voices,
                        onClick = { onDetail(SettingsGroup.Voices) },
                    )
                }
                PreferenceDivider()
                PreferenceRow(
                    title = SettingsGroup.Shortcuts.title,
                    detail = SettingsGroup.Shortcuts.detail,
                    glyph = Glyph.Shortcuts,
                    selected = selectedGroup == SettingsGroup.Shortcuts,
                    onClick = { onDetail(SettingsGroup.Shortcuts) },
                )
            }
        }

        // 3. Learning & Analysis
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            PreferenceSectionHeader("Learning & analysis")
            PreferenceGroupCard {
                PreferenceRow(
                    title = SettingsGroup.Goals.title,
                    detail = if (badges.readingGoalMinutes > 0) "${badges.readingGoalMinutes} min/day goal · speed, listening & timer"
                    else SettingsGroup.Goals.detail,
                    glyph = Glyph.Goal,
                    selected = selectedGroup == SettingsGroup.Goals,
                    onClick = { onDetail(SettingsGroup.Goals) },
                )
                PreferenceDivider()
                PreferenceRow(
                    title = SettingsGroup.Analysis.title,
                    detail = SettingsGroup.Analysis.detail,
                    glyph = Glyph.BookAnalysis,
                    badge = badges.analysisBadge,
                    badgeColor = p.green,
                    selected = selectedGroup == SettingsGroup.Analysis,
                    onClick = { onDetail(SettingsGroup.Analysis) },
                )
                PreferenceDivider()
                PreferenceRow(
                    title = SettingsGroup.HowAnalysisWorks.title,
                    detail = SettingsGroup.HowAnalysisWorks.detail,
                    glyph = Glyph.Help,
                    selected = selectedGroup == SettingsGroup.HowAnalysisWorks,
                    onClick = { onDetail(SettingsGroup.HowAnalysisWorks) },
                )
                PreferenceDivider()
                PreferenceRow(
                    title = SettingsGroup.Comics.title,
                    detail = SettingsGroup.Comics.detail,
                    glyph = Glyph.Comics,
                    selected = selectedGroup == SettingsGroup.Comics,
                    onClick = { onDetail(SettingsGroup.Comics) },
                )
                PreferenceDivider()
                PreferenceRow(
                    title = SettingsGroup.Review.title,
                    detail = SettingsGroup.Review.detail,
                    glyph = Glyph.Review,
                    selected = selectedGroup == SettingsGroup.Review,
                    onClick = { onDetail(SettingsGroup.Review) },
                )
            }
        }

        // 4. Sync & Services
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            PreferenceSectionHeader("Sync & services")
            PreferenceGroupCard {
                PreferenceRow(
                    title = "Sync with Dropbox",
                    detail = "Syncs also when your computer is off",
                    glyph = Glyph.Cloud,
                    badge = badges.dropboxBadge,
                    badgeColor = if (badges.dropboxError) p.red else p.tealText,
                    onClick = onDropbox,
                )
                PreferenceDivider()
                PreferenceRow(
                    title = "Sync with a computer",
                    detail = "Over Wi-Fi, without an account",
                    glyph = Glyph.LocalLink,
                    onClick = onSync,
                )
                PreferenceDivider()
                PreferenceRow(
                    title = SettingsGroup.Anki.title,
                    detail = badges.ankiDetail,
                    leadingCustomIcon = { AnkiIcon(if (surface.eink) 16.dp else 18.dp, p.accentText) },
                    badge = badges.ankiBadge,
                    badgeColor = if (badges.ankiBadgeWarning) p.peach else p.green,
                    selected = selectedGroup == SettingsGroup.Anki,
                    onClick = { onDetail(SettingsGroup.Anki) },
                )
                PreferenceDivider()
                PreferenceRow(
                    title = "LastingTales",
                    detail = badges.lastingTalesDetail,
                    leadingCustomIcon = { LastingTalesIcon(if (surface.eink) 16.dp else 18.dp, p.accentText) },
                    badge = if (badges.lastingTalesConnected) "Connected" else null,
                    badgeColor = p.accentText,
                    onClick = onLastingTales,
                )
            }
        }

        // 5. System
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            PreferenceSectionHeader("System")
            PreferenceGroupCard {
                PreferenceRow(
                    title = "Studied languages",
                    detail = if (studiedLanguages.isEmpty()) {
                        "All 7 languages shown · synced across devices"
                    } else {
                        studiedLanguages.joinToString(", ") { BookLanguage.fromTag(it).groupLabel }
                    },
                    glyph = Glyph.Languages,
                    onClick = { showStudiedSheet = true },
                )
                PreferenceDivider()
                PreferenceRow(
                    title = "Run setup wizard…",
                    detail = "Choose languages, models, starter dictionaries, fonts & Anki",
                    glyph = Glyph.Setup,
                    onClick = onRunSetupWizard,
                )
                PreferenceDivider()
                PreferenceRow(
                    title = SettingsGroup.EInk.title,
                    detail = SettingsGroup.EInk.detail,
                    glyph = Glyph.EInkRefresh,
                    selected = selectedGroup == SettingsGroup.EInk,
                    onClick = { onDetail(SettingsGroup.EInk) },
                )
                if (!BuildConfig.EREADER_BUILD) {
                    PreferenceDivider()
                    PreferenceRow(
                        title = SettingsGroup.Mascot.title,
                        detail = SettingsGroup.Mascot.detail,
                        glyph = Glyph.Mascot,
                        selected = selectedGroup == SettingsGroup.Mascot,
                        onClick = { onDetail(SettingsGroup.Mascot) },
                    )
                }
                PreferenceDivider()
                PreferenceRow(
                    title = SettingsGroup.Storage.title,
                    detail = SettingsGroup.Storage.detail,
                    glyph = Glyph.Storage,
                    selected = selectedGroup == SettingsGroup.Storage,
                    onClick = { onDetail(SettingsGroup.Storage) },
                )
                PreferenceDivider()
                PreferenceRow(
                    title = "Icons & buttons",
                    detail = "Find a control and see what it does",
                    glyph = Glyph.Help,
                    onClick = { openGuide("") },
                )
                PreferenceDivider()
                PreferenceRow(
                    title = "About & updates",
                    detail = "Check for updates and view What's New",
                    glyph = Glyph.Info,
                    onClick = onUpdates,
                )
                PreferenceDivider()
                PreferenceRow(
                    title = SettingsGroup.SystemInfo.title,
                    detail = SettingsGroup.SystemInfo.detail,
                    glyph = Glyph.Info,
                    selected = selectedGroup == SettingsGroup.SystemInfo,
                    onClick = { onDetail(SettingsGroup.SystemInfo) },
                )
            }
        }
    }

    if (showStudiedSheet) {
        ModalBottomSheet(
            onDismissRequest = { showStudiedSheet = false },
            sheetState = rememberBottomSheetState(SheetValue.Hidden, setOf(SheetValue.Hidden, SheetValue.Expanded)),
            containerColor = p.base,
        ) {
            Column(
                Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 20.dp, vertical = 12.dp)
                    .padding(bottom = 24.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text("Studied languages", style = MaterialTheme.typography.titleMedium, color = p.text)
                Text(
                    "Prioritized in language pickers across Library, Vocabulary, Dictionaries, and Fonts (synced across devices).",
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                )
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    BookLanguage.languageGroups.forEach { lang ->
                        val on = lang.dictCode in studiedLanguages
                        FilterChip(
                            selected = on,
                            onClick = {
                                val next = if (on) studiedLanguages - lang.dictCode else studiedLanguages + lang.dictCode
                                onStudiedLanguages(next)
                            },
                            label = { Text("${SetupWizardLogic.languageNativeName(lang)} · ${lang.groupLabel}") },
                        )
                    }
                }
            }
        }
    }

    if (showFontSheet) {
        ModalBottomSheet(
            onDismissRequest = { showFontSheet = false },
            sheetState = rememberBottomSheetState(SheetValue.Hidden, setOf(SheetValue.Hidden, SheetValue.Expanded)),
            containerColor = p.base,
            contentColor = p.text,
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .navigationBarsPadding()
                    .padding(horizontal = 20.dp)
                    .padding(bottom = 20.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text("Chinese UI font", style = MaterialTheme.typography.titleLarge)
                Text(
                    "Used for Chinese book titles and chapter lists; other UI keeps its current font.",
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                )
                LazyColumn(
                    modifier = Modifier.fillMaxWidth().heightIn(max = 360.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    items(zhFontEntries, key = { it.first }) { (label, installed) ->
                        val isSelected = label == selectedZhLabel
                        val itemShape = RoundedCornerShape(12.dp)
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .heightIn(min = 48.dp)
                                .clip(itemShape)
                                .background(if (isSelected) p.accent.copy(alpha = 0.14f) else p.mantle)
                                .clickable(role = Role.RadioButton) {
                                    ReaderTypefaces.chooseChineseUi(
                                        context,
                                        installed?.let { ChosenFont(it.info.name, it.info.faces) },
                                    )
                                    showFontSheet = false
                                }
                                .padding(horizontal = 14.dp, vertical = 10.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            Text(
                                label,
                                modifier = Modifier.weight(1f),
                                style = MaterialTheme.typography.titleSmall,
                                color = if (isSelected) p.accentText else p.text,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            if (isSelected) Symbol(Glyph.Confirm, p.accentText, 18)
                        }
                    }
                }
            }
        }
    }

    if (Emblems.asked) ModalBottomSheet(
        onDismissRequest = { Emblems.asked = false },
        sheetState = rememberBottomSheetState(SheetValue.Hidden, setOf(SheetValue.Hidden, SheetValue.Expanded)),
        containerColor = p.base,
        contentColor = p.text,
    ) { EmblemPicker(Modifier.navigationBarsPadding().padding(horizontal = 20.dp).padding(bottom = 24.dp)) }
    if (showIconSheet) {
        ModalBottomSheet(
            onDismissRequest = {
                currentIcon = AppIcon.current(context)
                showIconSheet = false
            },
            sheetState = rememberBottomSheetState(SheetValue.Hidden, setOf(SheetValue.Hidden, SheetValue.Expanded)),
            containerColor = p.base,
            contentColor = p.text,
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .navigationBarsPadding()
                    .padding(horizontal = 20.dp)
                    .padding(bottom = 24.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                AppIconPicker()
                Spacer(Modifier.height(4.dp))
            }
        }
    }
}
