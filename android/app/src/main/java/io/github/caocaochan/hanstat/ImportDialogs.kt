package io.github.caocaochan.hanstat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.imePadding
import androidx.compose.ui.Modifier
import androidx.compose.material3.Button
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.unit.dp

internal sealed interface IncomingRead {
    data class Document(val uri: android.net.Uri) : IncomingRead
    data class Text(val body: String, val subject: String?) : IncomingRead
}

internal fun sharedTitle(subject: String?, text: String): String =
    (subject?.trim()?.takeIf(String::isNotEmpty) ?: text.lineSequence().firstOrNull { it.isNotBlank() }?.trim()
        ?: "Shared text").lineSequence().first().take(80)

@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
internal fun SharedTextSheet(input: IncomingRead.Text, model: OfflineLibraryModel) {
    var title by rememberSaveable(input) { mutableStateOf(sharedTitle(input.subject, input.body)) }
    var language by rememberSaveable(input) { mutableStateOf(ImportLanguage.Auto) }
    val name = title.trim().map { if (it in "/\\:*?\"<>|" || it.isISOControl()) '_' else it }.joinToString("")
    YeduSheet(close = { model.incoming = null }, color = LocalYedu.current.base) {
        PagedColumn(
            modifier = Modifier.fillMaxWidth().imePadding(),
            inner = Modifier.padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            SheetTitle("Shared text", style = MaterialTheme.typography.titleLarge)
            Text(input.body.take(240), maxLines = 3, color = LocalYedu.current.muted)
            OutlinedTextField(
                title, { title = it.take(100) }, label = { Text("Title") },
                singleLine = true, modifier = Modifier.fillMaxWidth(),
            )
            val visCodes = LocalVisibleLangCodes.current
            val importLangOptions = remember(visCodes, language) {
                ImportLanguage.entries.filter { opt ->
                    opt == ImportLanguage.Auto || opt == language || opt.language?.dictCode in visCodes
                }
            }
            YeduDropdown(
                label = "Language", options = importLangOptions.map { it.label }, selected = language.label,
                onSelect = { label -> language = ImportLanguage.entries.first { it.label == label } },
            )
            Button(
                onClick = { model.readShared(input.body, name, language, true) },
                enabled = name.isNotEmpty(), modifier = Modifier.fillMaxWidth(),
            ) { Text("Save to Library & Read") }
            TextButton(
                onClick = { model.readShared(input.body, name, language, false) },
                enabled = name.isNotEmpty(), modifier = Modifier.fillMaxWidth(),
            ) { Text("Quick read") }
        }
    }
}

@Composable
internal fun BookOptionsDialog(
    filename: String,
    format: ImportFormat,
    existingOptions: ImportOptions?,
    onConfirm: (ImportOptions) -> Unit,
    onCancel: () -> Unit,
    onComic: (() -> Unit)? = null,
) {
    var language by rememberSaveable(filename, existingOptions) { mutableStateOf(existingOptions?.language ?: ImportLanguage.Auto) }
    var encoding by rememberSaveable(filename, existingOptions) { mutableStateOf(existingOptions?.encoding ?: ImportEncoding.Auto) }
    AlertDialog(
        title = { Text(if (existingOptions == null) "Add book" else "Reading options") },
        onDismissRequest = onCancel,
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(filename, color = LocalYedu.current.muted, style = MaterialTheme.typography.bodySmall)
                if (onComic != null) {
                    Text("This EPUB is made of pictures. As a comic, 夜读 can read the text in them.")
                    FilledTonalButton(onClick = onComic, modifier = Modifier.fillMaxWidth()) { Text("Open as comic") }
                }
                val visCodes = LocalVisibleLangCodes.current
                val importLangOptions = remember(visCodes, language) {
                    ImportLanguage.entries.filter { opt ->
                        opt == ImportLanguage.Auto || opt == language || opt.language?.dictCode in visCodes
                    }
                }
                YeduDropdown(
                    label = "Language",
                    options = importLangOptions.map { it.label },
                    selected = language.label,
                    onSelect = { label ->
                        language = ImportLanguage.entries.first { it.label == label }
                    },
                )
                if (format == ImportFormat.TXT) {
                    YeduDropdown(
                        label = "Text encoding",
                        options = ImportEncoding.entries.map { it.label },
                        selected = encoding.label,
                        onSelect = { label ->
                            encoding = ImportEncoding.entries.first { it.label == label }
                        },
                    )
                    if (existingOptions != null && encoding != existingOptions.encoding) {
                        Text(
                            "Each encoding keeps its own reading position and saved passages.",
                            color = LocalYedu.current.muted,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = { onConfirm(ImportOptions(language, encoding)) }) {
                Text(if (existingOptions == null) "Import" else "Save")
            }
        },
        dismissButton = { TextButton(onClick = onCancel) { Text("Cancel") } },
    )
}
