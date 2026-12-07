package io.github.caocaochan.hanstat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

@Composable
internal fun PreviewPanel(content: @Composable () -> Unit) {
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(22.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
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
    val liveGroups = listOf(SettingsGroup.Reader, SettingsGroup.Dictionary, SettingsGroup.Goals, SettingsGroup.Mascot, SettingsGroup.Analysis, SettingsGroup.Voices, SettingsGroup.Shortcuts)
    val previewGroups = listOf(SettingsGroup.Storage)
    PreviewPanel {
        SectionHeading("Appearance")
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Appearance.entries.forEach { mode -> FilterChip(appearance == mode, { onAppearance(mode) }, { Text(mode.title) }) }
        }
        HorizontalDivider(color = p.border.copy(alpha = 0.6f))
        liveGroups.forEach { group -> ActionRow(group.title, group.detail) { onDetail(group) } }
        HorizontalDivider(color = p.border.copy(alpha = 0.6f))
        ActionRow("Catalogues", "DuChinese, Slow Chinese and 두루책방", Glyph.Books, onClick = onCatalogues)
        ActionRow("Sync with desktop", "Books, settings, vocabulary and reading progress", Glyph.Sync, onClick = onSync)
        ActionRow("About & updates", "Check for a new version of 夜读", Glyph.Info, onClick = onUpdates)
        // Mock screens of unfinished features: test builds only.
        if (BuildConfig.SAMPLE_BOOKS) {
            HorizontalDivider(color = p.border.copy(alpha = 0.6f))
            Text("Preview & upcoming", style = MaterialTheme.typography.titleSmall, color = p.muted)
            ActionRow("Sync with Dropbox", "Preview · Automatic sync across devices", Glyph.Sync, onClick = onDropbox)
            previewGroups.forEach { group -> ActionRow(group.title, "Preview · ${group.detail}") { onDetail(group) } }
        }
    }
}
