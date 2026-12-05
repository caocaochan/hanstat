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
    PreviewPanel {
        SectionHeading("Appearance")
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Appearance.entries.forEach { mode -> FilterChip(appearance == mode, { onAppearance(mode) }, { Text(mode.title) }) }
        }
        HorizontalDivider()
        SettingsGroup.entries.forEach { group -> ActionRow(group.title, group.detail) { onDetail(group) } }
        ActionRow("Catalogues", "Catalogue sources and sample accounts", Glyph.Books, onCatalogues)
        HorizontalDivider()
        ActionRow("Sync with desktop", "Books, settings and reading positions", Glyph.Sync, onSync)
        ActionRow("Sync with Dropbox", "Automatic sync across devices", Glyph.Sync, onDropbox)
        ActionRow("About & updates", "Check for a new version of 夜读", Glyph.Info, onUpdates)
    }
}
