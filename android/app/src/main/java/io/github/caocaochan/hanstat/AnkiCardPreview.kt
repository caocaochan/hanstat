package io.github.caocaochan.hanstat

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier

internal data class PreviewAnkiCard(val front: String, val back: String, val deck: String, val includeAudio: Boolean)

internal enum class AnkiPreviewAccess { Ready, Disconnected, Denied, Unavailable }

@Composable
internal fun AnkiConnectionPreview(access: AnkiPreviewAccess, onAccess: (AnkiPreviewAccess) -> Unit) {
    val p = LocalYedu.current
    when (access) {
        AnkiPreviewAccess.Disconnected -> {
            Text("No collection connected", color = p.muted)
            Button(onClick = { onAccess(AnkiPreviewAccess.Ready) }) { Text("Use sample collection") }
            TextButton(onClick = { onAccess(AnkiPreviewAccess.Denied) }) { Text("Preview permission denied") }
            TextButton(onClick = { onAccess(AnkiPreviewAccess.Unavailable) }) { Text("Preview unavailable AnkiDroid") }
        }
        AnkiPreviewAccess.Denied -> {
            OperationStatus("Collection access denied", failed = true)
            Text("Allow collection access to read or create cards.", color = p.muted)
            Button(onClick = { onAccess(AnkiPreviewAccess.Ready) }) { Text("Grant sample access") }
            TextButton(onClick = { onAccess(AnkiPreviewAccess.Disconnected) }) { Text("Cancel") }
        }
        AnkiPreviewAccess.Unavailable -> {
            OperationStatus("AnkiDroid unavailable", failed = true)
            Text("Install AnkiDroid and open its collection before connecting.", color = p.muted)
            Button(onClick = { onAccess(AnkiPreviewAccess.Ready) }) { Text("Retry sample connection") }
            TextButton(onClick = { onAccess(AnkiPreviewAccess.Disconnected) }) { Text("Cancel") }
        }
        AnkiPreviewAccess.Ready -> Unit
    }
}

@Composable
internal fun AnkiCardPreview(
    selection: String,
    book: LibraryBook,
    cards: List<PreviewAnkiCard>,
    access: AnkiPreviewAccess,
    onAccess: (AnkiPreviewAccess) -> Unit,
    onAdd: (PreviewAnkiCard) -> Unit,
    onBack: () -> Unit,
) {
    val p = LocalYedu.current
    val gloss = PreviewWords.firstOrNull { it.language == book.language && it.term == selection }?.gloss.orEmpty()
    var front by rememberSaveable(selection) { mutableStateOf(selection) }
    var back by rememberSaveable(selection) { mutableStateOf(gloss) }
    var deck by rememberSaveable { mutableStateOf("Reading") }
    var includeAudio by rememberSaveable { mutableStateOf(false) }
    val card = PreviewAnkiCard(front.trim(), back.trim(), deck, includeAudio)
    val duplicate = cards.any { it.front == card.front && it.deck == card.deck }
    SectionHeading("Anki card preview", "Back", onBack)
    if (access != AnkiPreviewAccess.Ready) {
        AnkiConnectionPreview(access, onAccess)
        return
    }
    AnalysisChoices("Sample deck", listOf("Reading", "Vocabulary"), deck) { deck = it }
    OutlinedTextField(front, { front = it }, Modifier.fillMaxWidth(), label = { Text("Front") }, minLines = 2)
    OutlinedTextField(back, { back = it }, Modifier.fillMaxWidth(), label = { Text("Back") }, minLines = 2)
    AnalysisCheckRow("Include sample sentence audio", null, includeAudio) { includeAudio = it }
    if (duplicate) Text("This sample deck already has a card with that front.", color = p.tealText)
    Button(
        enabled = !duplicate && card.front.isNotBlank() && card.back.isNotBlank(),
        onClick = { onAdd(card) },
    ) { Text("Save sample card") }
}
