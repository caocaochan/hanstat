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
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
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
    cardContext: AnkiCardContext,
    anki: AnkiDroidState,
    onRefreshAnki: () -> Unit,
    onCheckDuplicate: suspend (String, BookLanguage) -> Boolean,
    onAddNoteFields: suspend (korean: Boolean, fields: List<String>, headword: String, ctx: AnkiCardContext?, forceDuplicate: Boolean) -> AnkiAddResult,
    onBack: () -> Unit,
) {
    val p = LocalYedu.current
    val scope = rememberCoroutineScope()
    val permissionLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        onRefreshAnki()
    }

    val korean = cardContext.korean
    val cardLanguage = when {
        cardContext.japanese -> BookLanguage.Japanese
        cardContext.korean -> BookLanguage.Korean
        else -> BookLanguage.Simplified
    }
    val destination = remember(anki, cardLanguage) { anki.resolveCardDestination(cardLanguage) }
    val profile = destination?.profile ?: anki.config.profile(cardLanguage)
    val activeModel = destination?.model
    val initialFields = remember(cardContext, profile, activeModel) {
        if (activeModel != null) buildAnkiFields(profile, activeModel, cardContext) else emptyList()
    }
    val fieldValues = remember(cardContext, activeModel?.id, profile.fields) {
        mutableStateListOf<String>().apply { addAll(initialFields) }
    }
    var showEmptyFields by rememberSaveable { mutableStateOf(false) }
    var duplicate by rememberSaveable(cardContext.word, cardLanguage.name) { mutableStateOf(false) }
    var busy by rememberSaveable { mutableStateOf(false) }
    var resultText by rememberSaveable { mutableStateOf<String?>(null) }
    var resultFailed by rememberSaveable { mutableStateOf(false) }

    val firstFieldValue = fieldValues.firstOrNull().orEmpty()
    LaunchedEffect(firstFieldValue, anki.connection, profile, cardLanguage) {
        duplicate = if (anki.connection == AnkiConnectionState.Ready && firstFieldValue.isNotBlank()) {
            onCheckDuplicate(firstFieldValue, cardLanguage)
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
            val activeDeck = destination?.deck?.name.orEmpty()
            val langName = when (cardLanguage) {
                BookLanguage.Korean -> "Korean"
                BookLanguage.Japanese -> "Japanese"
                else -> "Chinese"
            }
            if (activeModel == null || activeDeck.isBlank()) {
                Text(
                    "Set up your $langName deck and note type in Vocabulary → Anki → New cards first.",
                    color = p.muted,
                )
                Button(onClick = onRefreshAnki) { Text("Reload collection") }
                return
            }
            val templatedNames = remember(profile.fields, activeModel.fields) {
                val map = if (profile.fields.isEmpty()) ankiDefaultFields(activeModel.fields).toMap() else profile.fields.toMap()
                map.filterValues { it.isNotBlank() }.keys
            }
            val hiddenEmptyCount = activeModel.fields.indices.count { idx ->
                val name = activeModel.fields[idx]
                idx > 0 && name !in templatedNames && fieldValues.getOrNull(idx).isNullOrBlank()
            }
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    "$langName · Deck: $activeDeck · Note type: ${activeModel.name}",
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                )
                activeModel.fields.forEachIndexed { idx, fieldName ->
                    val valNow = fieldValues.getOrElse(idx) { "" }
                    val visible = showEmptyFields || idx == 0 || fieldName in templatedNames || valNow.isNotBlank()
                    if (visible) {
                        OutlinedTextField(
                            value = valNow,
                            onValueChange = { next ->
                                while (fieldValues.size <= idx) fieldValues.add("")
                                fieldValues[idx] = next
                                resultText = null
                            },
                            modifier = Modifier.fillMaxWidth(),
                            label = { Text(fieldName) },
                            singleLine = idx == 0,
                            minLines = if (idx == 0) 1 else 2,
                        )
                    }
                }
                if (hiddenEmptyCount > 0) {
                    TextButton(onClick = { showEmptyFields = !showEmptyFields }) {
                        Text(if (showEmptyFields) "Hide empty fields" else "Show $hiddenEmptyCount more fields")
                    }
                }
                if (duplicate) {
                    val scopeLocation = if (profile.duplicateScope == AnkiDuplicateScope.Collection) "Your collection" else "This deck"
                    Text("$scopeLocation already has a card for \"${firstFieldValue.trim()}\".", color = p.tealText)
                }
                resultText?.let { msg ->
                    OperationStatus(msg, failed = resultFailed)
                }
                Button(
                    enabled = !busy && firstFieldValue.isNotBlank(),
                    onClick = {
                        busy = true
                        resultText = null
                        scope.launch {
                            val fieldsToSave = fieldValues.toList()
                            val forceDup = duplicate || profile.allowDuplicates
                            when (val res = onAddNoteFields(korean, fieldsToSave, cardContext.word, cardContext, forceDup)) {
                                AnkiAddResult.Added -> {
                                    duplicate = true
                                    resultFailed = false
                                    resultText = "Added \"${firstFieldValue.trim()}\" to $activeDeck."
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
                ) {
                    Text(
                        when {
                            busy -> "Adding…"
                            duplicate -> "Add duplicate to AnkiDroid"
                            else -> "Add note to AnkiDroid"
                        },
                    )
                }
            }
        }
    }
}
