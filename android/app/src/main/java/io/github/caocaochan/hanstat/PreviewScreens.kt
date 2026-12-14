package io.github.caocaochan.hanstat

import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.ScrollableDefaults
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
import androidx.compose.ui.text.style.TextAlign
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
            .einkPageJumpScroll(scrollState, enabled = jumpScroll)
            .verticalScroll(
                state = scrollState,
                enabled = !jumpScroll,
                flingBehavior = if (BuildConfig.EREADER_BUILD) EInkZeroFling else ScrollableDefaults.flingBehavior(),
            )
            .padding(
                horizontal = if (BuildConfig.EREADER_BUILD) 14.dp else 22.dp,
                vertical = if (BuildConfig.EREADER_BUILD) 10.dp else 22.dp,
            ),
        verticalArrangement = Arrangement.spacedBy(if (BuildConfig.EREADER_BUILD) 6.dp else 16.dp),
        content = { content() },
    )
}

@Composable
internal fun SettingsPreview(
    appearance: Appearance,
    onAppearance: (Appearance) -> Unit,
    uiScale: Float,
    onUiScale: (Float) -> Unit,
    onSync: () -> Unit,
    onDropbox: () -> Unit,
    onLastingTales: () -> Unit = {},
    lastingTalesDetail: String = "Track reading progress, journeys & chapter counts",
    onUpdates: () -> Unit,
    onDetail: (SettingsGroup) -> Unit,
    onCatalogues: () -> Unit,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val fontStore = remember(context) { ReaderFontStore(context) }
    var chineseFonts by remember { mutableStateOf<List<InstalledFont>?>(null) }
    LaunchedEffect(FontDownloads.finished) {
        chineseFonts = withContext(Dispatchers.IO) {
            fontStore.scan().filter { fitsScript(it.info, korean = false) }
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
    val liveGroups = if (BuildConfig.EREADER_BUILD) {
        listOf(
            SettingsGroup.EInk,
            SettingsGroup.Reader,
            SettingsGroup.Dictionary,
            SettingsGroup.Goals,
            SettingsGroup.Storage,
            SettingsGroup.Shortcuts,
            SettingsGroup.HowAnalysisWorks,
            SettingsGroup.SystemInfo,
        )
    } else {
        listOf(
            SettingsGroup.Reader,
            SettingsGroup.Dictionary,
            SettingsGroup.Goals,
            SettingsGroup.Mascot,
            SettingsGroup.Analysis,
            SettingsGroup.Voices,
            SettingsGroup.Storage,
            SettingsGroup.Shortcuts,
            SettingsGroup.EInk,
            SettingsGroup.HowAnalysisWorks,
            SettingsGroup.SystemInfo,
        )
    }
    val scalePct = (uiScale * 100f).roundToInt()
    PreviewPanel {
        SectionHeading("Appearance")
        if (!BuildConfig.EREADER_BUILD) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Appearance.entries.forEach { mode -> FilterChip(appearance == mode, { onAppearance(mode) }, { Text(mode.title) }) }
            }
        }
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text("Interface scale", style = MaterialTheme.typography.titleSmall)
                Text(
                    "Scale menus, lists and controls (75%–150%)",
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                )
            }
            OutlinedButton(
                onClick = { onUiScale((uiScale - 0.05f).coerceAtLeast(0.75f)) },
                enabled = uiScale > 0.76f,
                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp),
            ) { Text("−") }
            Text(
                "$scalePct%",
                style = MaterialTheme.typography.titleSmall,
                textAlign = TextAlign.Center,
                modifier = Modifier.widthIn(min = 46.dp),
            )
            OutlinedButton(
                onClick = { onUiScale((uiScale + 0.05f).coerceAtMost(1.50f)) },
                enabled = uiScale < 1.49f,
                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp),
            ) { Text("+") }
            if (scalePct != 100) {
                TextButton(
                    onClick = { onUiScale(1f) },
                    contentPadding = PaddingValues(horizontal = 6.dp, vertical = 4.dp),
                ) { Text("Reset") }
            }
        }
        YeduDropdown(
            label = "Chinese UI font",
            options = zhFontEntries.map { it.first },
            selected = selectedZhLabel,
            onSelect = { label ->
                val picked = zhFontEntries.firstOrNull { it.first == label }?.second
                ReaderTypefaces.chooseChineseUi(
                    context,
                    picked?.let { ChosenFont(it.info.name, it.info.faces) },
                )
            },
        )
        Text(
            if (chineseFonts == null) "Scanning Chinese fonts…"
            else "Used for Chinese book titles and chapter lists; other UI keeps its current font.",
            style = MaterialTheme.typography.bodySmall,
            color = p.muted,
        )
        AppIconPicker()
        HorizontalDivider(color = p.border.copy(alpha = 0.6f))
        liveGroups.forEach { group -> ActionRow(group.title, group.detail) { onDetail(group) } }
        HorizontalDivider(color = p.border.copy(alpha = 0.6f))
        ActionRow("Catalogues", "DuChinese, Slow Chinese and 두루책방", Glyph.Books, onClick = onCatalogues)
        val compact = BuildConfig.EREADER_BUILD
        Row(
            Modifier
                .fillMaxWidth()
                .clip(androidx.compose.foundation.shape.RoundedCornerShape(if (compact) 8.dp else 12.dp))
                .clickable(onClick = onLastingTales)
                .padding(horizontal = if (compact) 10.dp else 14.dp, vertical = if (compact) 6.dp else 13.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(if (compact) 10.dp else 14.dp),
        ) {
            LastingTalesIcon(if (compact) 18.dp else 21.dp, p.mauve)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(if (compact) 1.dp else 3.dp)) {
                Text("LastingTales", style = MaterialTheme.typography.titleSmall, color = p.text)
                Text(lastingTalesDetail, style = MaterialTheme.typography.bodySmall, color = p.muted)
            }
            Symbol(Glyph.Next, p.muted, 18)
        }
        ActionRow("Sync with desktop", "Books, settings, vocabulary and reading progress", Glyph.Sync, onClick = onSync)
        ActionRow("Sync with Dropbox", "Automatic cloud sync across devices", Glyph.Sync, onClick = onDropbox)
        ActionRow("About & updates", "Check for updates and view What's New", Glyph.Info, onClick = onUpdates)
    }
}
