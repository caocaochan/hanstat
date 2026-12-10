package io.github.caocaochan.hanstat

import androidx.compose.foundation.gestures.ScrollableDefaults
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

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
    appearance: Appearance, onAppearance: (Appearance) -> Unit, onSync: () -> Unit,
    onDropbox: () -> Unit, onUpdates: () -> Unit, onDetail: (SettingsGroup) -> Unit,
    onCatalogues: () -> Unit,
) {
    val p = LocalYedu.current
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
    PreviewPanel {
        if (!BuildConfig.EREADER_BUILD) {
            SectionHeading("Appearance")
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Appearance.entries.forEach { mode -> FilterChip(appearance == mode, { onAppearance(mode) }, { Text(mode.title) }) }
            }
            HorizontalDivider(color = p.border.copy(alpha = 0.6f))
        }
        liveGroups.forEach { group -> ActionRow(group.title, group.detail) { onDetail(group) } }
        HorizontalDivider(color = p.border.copy(alpha = 0.6f))
        ActionRow("Catalogues", "DuChinese, Slow Chinese and 두루책방", Glyph.Books, onClick = onCatalogues)
        ActionRow("Sync with desktop", "Books, settings, vocabulary and reading progress", Glyph.Sync, onClick = onSync)
        ActionRow("Sync with Dropbox", "Automatic cloud sync across devices", Glyph.Sync, onClick = onDropbox)
        ActionRow("About & updates", "Check for updates and view What's New", Glyph.Info, onClick = onUpdates)
    }
}
