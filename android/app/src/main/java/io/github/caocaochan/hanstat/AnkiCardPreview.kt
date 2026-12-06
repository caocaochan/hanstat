package io.github.caocaochan.hanstat

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

internal data class PreviewAnkiCard(val front: String, val back: String, val deck: String, val includeAudio: Boolean)

internal enum class AnkiPreviewAccess { Ready, Disconnected, Denied, Unavailable }

@Composable
internal fun AnkiDroidCardSheet(
    initialWord: String,
    initialMeaning: String,
    initialSentence: String,
    anki: AnkiDroidState,
    onRefreshAnki: () -> Unit,
    onCheckDuplicate: suspend (String) -> Boolean,
    onAddNote: suspend (frontWord: String, meaning: String, sentence: String) -> AnkiAddResult,
    onBack: () -> Unit,
) {
    val p = LocalYedu.current
    val scope = rememberCoroutineScope()
    val permissionLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        onRefreshAnki()
    }

    var front by rememberSaveable(initialWord) { mutableStateOf(initialWord) }
    var meaning by rememberSaveable(initialWord, initialMeaning) { mutableStateOf(initialMeaning) }
    var sentence by rememberSaveable(initialWord, initialSentence) { mutableStateOf(initialSentence) }
    var duplicate by rememberSaveable(initialWord) { mutableStateOf(false) }
    var busy by rememberSaveable { mutableStateOf(false) }
    var resultText by rememberSaveable { mutableStateOf<String?>(null) }
    var resultFailed by rememberSaveable { mutableStateOf(false) }

    LaunchedEffect(front, anki.connection, anki.config) {
        duplicate = if (anki.connection == AnkiConnectionState.Ready && front.isNotBlank()) {
            onCheckDuplicate(front)
        } else {
            false
        }
    }

    SectionHeading("Add to AnkiDroid", "Back", onBack)
    when (anki.connection) {
        AnkiConnectionState.Unavailable -> {
            OperationStatus("AnkiDroid unavailable", failed = true)
            Text(
                "Install AnkiDroid and open its collection once before creating cards from the reader.",
                color = p.muted,
            )
            Button(onClick = onRefreshAnki) { Text("Check again") }
        }
        AnkiConnectionState.PermissionNeeded -> {
            OperationStatus("AnkiDroid permission needed", failed = false)
            Text(
                "Allow 夜读 to read and add notes in your AnkiDroid collection.",
                color = p.muted,
            )
            Button(onClick = { permissionLauncher.launch(ANKI_READ_WRITE_PERMISSION) }) {
                Text("Grant AnkiDroid access")
            }
        }
        AnkiConnectionState.Ready -> {
            val activeDeck = anki.config.deckName.ifBlank { anki.decks.firstOrNull()?.name ?: "Default" }
            val activeModel = anki.models.firstOrNull { it.id == anki.config.modelId } ?: anki.models.firstOrNull()
            if (activeModel == null) {
                Text("No AnkiDroid note types found. Open AnkiDroid to initialize your collection.", color = p.muted)
                Button(onClick = onRefreshAnki) { Text("Reload collection") }
                return
            }
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    "Deck: $activeDeck · Note type: ${activeModel.name}",
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                )
                OutlinedTextField(
                    value = front,
                    onValueChange = { front = it; resultText = null },
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text(activeModel.fields.getOrNull(anki.config.wordFieldIndex) ?: "Front") },
                    singleLine = true,
                )
                OutlinedTextField(
                    value = meaning,
                    onValueChange = { meaning = it; resultText = null },
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text(activeModel.fields.getOrNull(anki.config.meaningFieldIndex) ?: "Meaning") },
                    minLines = 2,
                )
                if (anki.config.sentenceFieldIndex in activeModel.fields.indices) {
                    OutlinedTextField(
                        value = sentence,
                        onValueChange = { sentence = it },
                        modifier = Modifier.fillMaxWidth(),
                        label = { Text(activeModel.fields[anki.config.sentenceFieldIndex]) },
                        minLines = 2,
                    )
                }
                if (duplicate) {
                    Text("This deck already has a card for \"${front.trim()}\".", color = p.tealText)
                }
                resultText?.let { msg ->
                    OperationStatus(msg, failed = resultFailed)
                }
                Button(
                    enabled = !busy && !duplicate && front.isNotBlank(),
                    onClick = {
                        busy = true
                        resultText = null
                        scope.launch {
                            when (val res = onAddNote(front.trim(), meaning.trim(), sentence.trim())) {
                                AnkiAddResult.Added -> {
                                    duplicate = true
                                    resultFailed = false
                                    resultText = "Added \"${front.trim()}\" to $activeDeck."
                                }
                                AnkiAddResult.Duplicate -> {
                                    duplicate = true
                                    resultFailed = false
                                    resultText = "Already in $activeDeck."
                                }
                                is AnkiAddResult.Failed -> {
                                    resultFailed = true
                                    resultText = res.message
                                }
                            }
                            busy = false
                        }
                    },
                ) { Text(if (busy) "Adding…" else "Add note to AnkiDroid") }
            }
        }
    }
}
