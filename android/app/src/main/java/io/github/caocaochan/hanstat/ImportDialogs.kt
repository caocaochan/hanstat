package io.github.caocaochan.hanstat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.unit.dp

@Composable
internal fun BookOptionsDialog(
    filename: String,
    format: ImportFormat,
    existingOptions: ImportOptions?,
    onConfirm: (ImportOptions) -> Unit,
    onCancel: () -> Unit,
) {
    var language by rememberSaveable(filename, existingOptions) { mutableStateOf(existingOptions?.language ?: ImportLanguage.Auto) }
    var encoding by rememberSaveable(filename, existingOptions) { mutableStateOf(existingOptions?.encoding ?: ImportEncoding.Auto) }
    AlertDialog(
        title = { Text(if (existingOptions == null) "Add book" else "Reading options") },
        onDismissRequest = onCancel,
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(filename, color = LocalYedu.current.muted, style = MaterialTheme.typography.bodySmall)
                YeduDropdown(
                    label = "Language",
                    options = ImportLanguage.entries.map { it.label },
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
