package io.github.caocaochan.hanstat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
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
            Column(
                Modifier.heightIn(max = 430.dp).verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(filename)
                AnalysisChoices("Language", ImportLanguage.entries.map { it.label }, language.label) { label ->
                    language = ImportLanguage.entries.first { it.label == label }
                }
                if (format == ImportFormat.TXT) {
                    AnalysisChoices("Text encoding", ImportEncoding.entries.map { it.label }, encoding.label) { label ->
                        encoding = ImportEncoding.entries.first { it.label == label }
                    }
                    if (existingOptions != null && encoding != existingOptions.encoding) {
                        Text("Each encoding keeps its own reading position and saved passages.", color = LocalYedu.current.muted)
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
