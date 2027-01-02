package io.github.caocaochan.hanstat

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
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
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt

@Composable
internal fun PreviewPanel(content: @Composable () -> Unit) {
    PagedColumn(
        Modifier.fillMaxSize().imePadding(),
        inner = Modifier.padding(
            horizontal = if (BuildConfig.EREADER_BUILD) 14.dp else 20.dp,
            vertical = if (BuildConfig.EREADER_BUILD) 10.dp else 16.dp,
        ),
        verticalArrangement = Arrangement.spacedBy(if (BuildConfig.EREADER_BUILD) 8.dp else 16.dp),
    ) { content() }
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

/** One tab of the settings in the e-reader edition. */
@Composable
private fun SettingsTab(title: String, vararg rows: @Composable () -> Unit) = PageSection(title, 0.dp) {
    rows.forEachIndexed { i, row ->
        if (i > 0) PreferenceDivider()
        row()
    }
}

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

    // Both editions show the same rows, in groups or in tabs.
    val readerRow = @Composable {
        PreferenceRow(
            title = SettingsGroup.Reader.title,
            detail = SettingsGroup.Reader.detail,
            glyph = Glyph.Reader,
            selected = selectedGroup == SettingsGroup.Reader,
            onClick = { onDetail(SettingsGroup.Reader) },
        )
    }
    val dictionaryRow = @Composable {
        PreferenceRow(
            title = SettingsGroup.Dictionary.title,
            detail = SettingsGroup.Dictionary.detail,
            glyph = Glyph.Dictionary,
            badge = badges.dictBadge,
            badgeColor = if (badges.dictHasUpdates) p.peach else p.accentText,
            selected = selectedGroup == SettingsGroup.Dictionary,
            onClick = { onDetail(SettingsGroup.Dictionary) },
        )
    }
    val voicesRow = @Composable {
        PreferenceRow(
            title = SettingsGroup.Voices.title,
            detail = SettingsGroup.Voices.detail,
            glyph = Glyph.ReadAloud,
            selected = selectedGroup == SettingsGroup.Voices,
            onClick = { onDetail(SettingsGroup.Voices) },
        )
    }
    val shortcutsRow = @Composable {
        PreferenceRow(
            title = SettingsGroup.Shortcuts.title,
            detail = SettingsGroup.Shortcuts.detail,
            glyph = Glyph.Shortcuts,
            selected = selectedGroup == SettingsGroup.Shortcuts,
            onClick = { onDetail(SettingsGroup.Shortcuts) },
        )
    }
    val goalsRow = @Composable {
        PreferenceRow(
            title = SettingsGroup.Goals.title,
            detail = if (badges.readingGoalMinutes > 0) "${badges.readingGoalMinutes} min/day goal · speed, listening & timer"
            else SettingsGroup.Goals.detail,
            glyph = Glyph.Goal,
            selected = selectedGroup == SettingsGroup.Goals,
            onClick = { onDetail(SettingsGroup.Goals) },
        )
    }
    val visFlags = visibleLanguageFlags(LocalVisibleLangCodes.current)
    val analysisDetail = remember(visFlags) {
        if (BuildConfig.EREADER_BUILD) {
            "Coverage and word matching rules"
        } else {
            val models = buildList {
                if (visFlags.hasZh) add("Chinese (LTP)")
                if (visFlags.hasKo) add("Korean (Kiwi)")
                if (visFlags.hasJa) add("Japanese (Sudachi)")
            }
            if (models.isEmpty()) "Coverage and word matching rules"
            else "Coverage, matching rules, ${models.joinToString(" and ")}"
        }
    }
    val analysisRow = @Composable {
        PreferenceRow(
            title = SettingsGroup.Analysis.title,
            detail = analysisDetail,
            glyph = Glyph.BookAnalysis,
            badge = badges.analysisBadge,
            badgeColor = p.green,
            selected = selectedGroup == SettingsGroup.Analysis,
            onClick = { onDetail(SettingsGroup.Analysis) },
        )
    }
    val howRow = @Composable {
        PreferenceRow(
            title = SettingsGroup.HowAnalysisWorks.title,
            detail = SettingsGroup.HowAnalysisWorks.detail,
            glyph = Glyph.Help,
            selected = selectedGroup == SettingsGroup.HowAnalysisWorks,
            onClick = { onDetail(SettingsGroup.HowAnalysisWorks) },
        )
    }
    val comicsRow = @Composable {
        PreferenceRow(
            title = SettingsGroup.Comics.title,
            detail = SettingsGroup.Comics.detail,
            glyph = Glyph.Comics,
            selected = selectedGroup == SettingsGroup.Comics,
            onClick = { onDetail(SettingsGroup.Comics) },
        )
    }
    val reviewRow = @Composable {
        PreferenceRow(
            title = SettingsGroup.Review.title,
            detail = SettingsGroup.Review.detail,
            glyph = Glyph.Review,
            selected = selectedGroup == SettingsGroup.Review,
            onClick = { onDetail(SettingsGroup.Review) },
        )
    }
    val dropboxRow = @Composable {
        PreferenceRow(
            title = "Sync with Dropbox",
            detail = "Syncs also when your computer is off",
            glyph = Glyph.Cloud,
            badge = badges.dropboxBadge,
            badgeColor = if (badges.dropboxError) p.red else p.tealText,
            onClick = onDropbox,
        )
    }
    val computerRow = @Composable {
        PreferenceRow(
            title = "Sync with a computer",
            detail = "Over Wi-Fi, without an account",
            glyph = Glyph.LocalLink,
            onClick = onSync,
        )
    }
    val ankiRow = @Composable {
        PreferenceRow(
            title = SettingsGroup.Anki.title,
            detail = badges.ankiDetail,
            leadingCustomIcon = { AnkiIcon(if (surface.eink) 16.dp else 18.dp, p.accentText) },
            badge = badges.ankiBadge,
            badgeColor = if (badges.ankiBadgeWarning) p.peach else p.green,
            selected = selectedGroup == SettingsGroup.Anki,
            onClick = { onDetail(SettingsGroup.Anki) },
        )
    }
    val lastingTalesRow = @Composable {
        PreferenceRow(
            title = "LastingTales",
            detail = badges.lastingTalesDetail,
            leadingCustomIcon = { LastingTalesIcon(if (surface.eink) 16.dp else 18.dp, p.accentText) },
            badge = if (badges.lastingTalesConnected) "Connected" else null,
            badgeColor = p.accentText,
            onClick = onLastingTales,
        )
    }
    val languagesRow = @Composable {
        PreferenceRow(
            title = "Studied languages",
            detail = if (studiedLanguages.isEmpty()) {
                "All languages shown · synced across devices"
            } else {
                studiedLanguages.joinToString(", ") { BookLanguage.fromTag(it).groupLabel }
            },
            glyph = Glyph.Languages,
            onClick = { showStudiedSheet = true },
        )
    }
    val setupRow = @Composable {
        PreferenceRow(
            title = "Run setup wizard…",
            detail = "Choose languages, models, starter dictionaries, fonts & Anki",
            glyph = Glyph.Setup,
            onClick = onRunSetupWizard,
        )
    }
    val einkRow = @Composable {
        PreferenceRow(
            title = SettingsGroup.EInk.title,
            detail = SettingsGroup.EInk.detail,
            glyph = Glyph.EInkRefresh,
            selected = selectedGroup == SettingsGroup.EInk,
            onClick = { onDetail(SettingsGroup.EInk) },
        )
    }
    val storageRow = @Composable {
        PreferenceRow(
            title = SettingsGroup.Storage.title,
            detail = SettingsGroup.Storage.detail,
            glyph = Glyph.Storage,
            selected = selectedGroup == SettingsGroup.Storage,
            onClick = { onDetail(SettingsGroup.Storage) },
        )
    }
    val guideRow = @Composable {
        PreferenceRow(
            title = "Icons & buttons",
            detail = "Find a control and see what it does",
            glyph = Glyph.Help,
            onClick = { openGuide("") },
        )
    }
    val aboutRow = @Composable {
        PreferenceRow(
            title = "About & updates",
            detail = "Check for updates and view What's New",
            glyph = Glyph.WhatsNew,
            onClick = onUpdates,
        )
    }
    val systemRow = @Composable {
        PreferenceRow(
            title = SettingsGroup.SystemInfo.title,
            detail = SettingsGroup.SystemInfo.detail,
            glyph = Glyph.Info,
            selected = selectedGroup == SettingsGroup.SystemInfo,
            onClick = { onDetail(SettingsGroup.SystemInfo) },
        )
    }
    val fontRow = @Composable {
        PreferenceRow(
            title = "Chinese UI font",
            detail = if (chineseFonts == null) "Scanning fonts…" else "$selectedZhLabel · Book titles & chapters",
            glyph = Glyph.Type,
            onClick = { showFontSheet = true },
        )
    }
    val iconRow = @Composable {
        PreferenceRow(
            title = "App icon",
            detail = "${currentIcon.label} · Launcher icon design",
            glyph = Glyph.AppIcon,
            onClick = { showIconSheet = true },
        )
    }
    val emblemsRow = @Composable {
        PreferenceRow(
            title = "Achievement emblems",
            detail = "${(Emblems.style ?: Emblems.load(context)).label} · Look of the achievements in Progress",
            glyph = Glyph.Medal,
            onClick = { Emblems.asked = true },
        )
    }

    if (BuildConfig.EREADER_BUILD) {
        PreviewPanel {
            SettingsTab("Reading", readerRow, einkRow, dictionaryRow, voicesRow, shortcutsRow)
            SettingsTab("Learning", goalsRow, analysisRow, howRow, comicsRow, reviewRow)
            SettingsTab("Sync", dropboxRow, computerRow, ankiRow, lastingTalesRow)
            val displayRows = buildList<@Composable () -> Unit> {
                add {
                    EInkStepper(
                        "Interface size", scalePct.toFloat(), 75f..200f, 5f, { "${it.roundToInt()}%" },
                        detail = if (scalePct != 100) "Tap here for 100%" else "75%–200%",
                        onTitle = if (scalePct != 100) ({ onUiScale(1f) }) else null,
                    ) { onUiScale(it / 100f) }
                }
                if (visFlags.hasZh) add(fontRow)
                add(iconRow)
                add(emblemsRow)
            }
            SettingsTab("Display", *displayRows.toTypedArray())
            SettingsTab("System", languagesRow, setupRow, storageRow, guideRow, aboutRow, systemRow)
        }
    } else PreviewPanel {
        AppearancePicker(appearance, onAppearance)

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
                        Symbol(Glyph.UiScale, p.accentText, if (surface.eink) 16 else 18)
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
                                if (changed) "Reset to 100%" else "75%–200%",
                                style = MaterialTheme.typography.bodySmall.tabular(),
                                color = if (changed) p.accentText else p.muted,
                            )
                        }
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                            OutlinedButton(
                                onClick = { onUiScale((uiScale - 0.05f).coerceAtLeast(0.75f)) },
                                enabled = uiScale > 0.76f,
                                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                                modifier = Modifier.minimumInteractiveComponentSize().semantics { contentDescription = "Decrease interface scale" },
                            ) { Symbol(Glyph.Remove, if (uiScale > 0.76f) p.accentText else p.muted.copy(alpha = 0.45f), 16) }
                            Text(
                                "$scalePct%",
                                style = MaterialTheme.typography.titleSmall.tabular(),
                                textAlign = TextAlign.Center,
                                modifier = Modifier.widthIn(min = 42.dp),
                            )
                            OutlinedButton(
                                onClick = { onUiScale((uiScale + 0.05f).coerceAtMost(2.00f)) },
                                enabled = uiScale < 1.99f,
                                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                                modifier = Modifier.minimumInteractiveComponentSize().semantics { contentDescription = "Increase interface scale" },
                            ) { Symbol(Glyph.Add, if (uiScale < 1.99f) p.accentText else p.muted.copy(alpha = 0.45f), 16) }
                        }
                    }
                }
                if (visFlags.hasZh) {
                    PreferenceDivider()
                    fontRow()
                }
                PreferenceDivider()
                iconRow()
                PreferenceDivider()
                emblemsRow()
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
                                detail = "Decorations on Home and for the mascot that change through the year",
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
                readerRow()
                PreferenceDivider()
                dictionaryRow()
                PreferenceDivider()
                voicesRow()
                PreferenceDivider()
                shortcutsRow()
            }
        }

        // 3. Learning & Analysis
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            PreferenceSectionHeader("Learning & analysis")
            PreferenceGroupCard {
                goalsRow()
                PreferenceDivider()
                analysisRow()
                PreferenceDivider()
                howRow()
                PreferenceDivider()
                comicsRow()
                PreferenceDivider()
                reviewRow()
            }
        }

        // 4. Sync & Services
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            PreferenceSectionHeader("Sync & services")
            PreferenceGroupCard {
                dropboxRow()
                PreferenceDivider()
                computerRow()
                PreferenceDivider()
                ankiRow()
                PreferenceDivider()
                lastingTalesRow()
            }
        }

        // 5. System
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            PreferenceSectionHeader("System")
            PreferenceGroupCard {
                languagesRow()
                PreferenceDivider()
                setupRow()
                PreferenceDivider()
                einkRow()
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
                storageRow()
                PreferenceDivider()
                guideRow()
                PreferenceDivider()
                aboutRow()
                PreferenceDivider()
                systemRow()
            }
        }
    }

    if (showStudiedSheet) {
        YeduSheet(
            close = { showStudiedSheet = false },
            color = p.base,
            whole = true,
        ) {
            Column(
                Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 20.dp, vertical = 12.dp)
                    .padding(bottom = 24.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                SheetTitle("Studied languages", style = MaterialTheme.typography.titleMedium, color = p.text)
                Text(
                    "Controls which languages appear across the app (synced across devices).",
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
        YeduSheet(
            close = { showFontSheet = false },
            color = p.base,
            whole = true,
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
                SheetTitle("Chinese UI font", style = MaterialTheme.typography.titleLarge)
                Text(
                    "Used for Chinese book titles and chapter lists; other UI keeps its current font.",
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                )
                PagedLazyColumn(
                    modifier = Modifier.fillMaxWidth().then(if (BuildConfig.EREADER_BUILD) Modifier else Modifier.heightIn(max = 360.dp)),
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
                                .background(if (isSelected) p.accent.tint(0.14f) else p.mantle)
                                .inkEdge(itemShape, isSelected)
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

    if (Emblems.asked) YeduSheet(
        close = { Emblems.asked = false },
        color = p.base,
        whole = true,
        contentColor = p.text,
    ) { EmblemPicker(Modifier.navigationBarsPadding().padding(horizontal = 20.dp).padding(bottom = 24.dp)) }
    if (showIconSheet) {
        YeduSheet(
            close = {
                currentIcon = AppIcon.current(context)
                showIconSheet = false
            },
            color = p.base,
            whole = true,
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
