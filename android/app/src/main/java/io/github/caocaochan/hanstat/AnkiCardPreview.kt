package io.github.caocaochan.hanstat

import android.graphics.BitmapFactory
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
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
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal data class PreviewAnkiCard(val front: String, val back: String, val deck: String, val includeAudio: Boolean)

internal enum class AnkiPreviewAccess { Ready, Disconnected, Denied, Unavailable }

@Composable
internal fun AnkiDroidCardSheet(
    cardContext: AnkiCardContext,
    anki: AnkiDroidState,
    onRefreshAnki: () -> Unit,
    onCheckDuplicate: suspend (String, BookLanguage) -> Boolean,
    onAddNoteFields: suspend (language: BookLanguage, fields: List<String>, headword: String, ctx: AnkiCardContext?, forceDuplicate: Boolean) -> AnkiAddResult,
    onBack: () -> Unit,
) {
    val p = LocalYedu.current
    val scope = rememberCoroutineScope()
    val permissionLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        onRefreshAnki()
    }

    val cardLanguage = cardContext.language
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
        AnkiConnectionState.Ready, AnkiConnectionState.NotAnswering -> {
            val waits = anki.connection == AnkiConnectionState.NotAnswering
            if (waits) AnkiNotAnswering(onRefreshAnki)
            val activeDeck = destination?.deck?.name.orEmpty()
            val langName = cardLanguage.groupLabel
            if (waits && anki.models.isEmpty()) return
            if (activeModel == null || activeDeck.isBlank()) {
                Text(
                    "Set up your $langName deck and note type in Settings → Anki → New cards first.",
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
                cardContext.picture?.takeIf { fieldValues.any { PICTURE_TAG in it } }?.let { CardPicturePreview(it) }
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
                            when (val res = onAddNoteFields(cardLanguage, fieldsToSave, cardContext.word, cardContext, forceDup)) {
                                is AnkiAddResult.Added -> {
                                    duplicate = true
                                    resultFailed = false
                                    resultText = "Added \"${firstFieldValue.trim()}\" to $activeDeck" + res.warning?.let { " ($it)" }.orEmpty() + "."
                                }
                                AnkiAddResult.Duplicate -> {
                                    duplicate = true
                                    resultFailed = false
                                    resultText = "Already in $activeDeck."
                                }
                                AnkiAddResult.Waiting -> {
                                    resultFailed = false
                                    resultText = "\"${firstFieldValue.trim()}\" waits for AnkiDroid."
                                }
                                AnkiAddResult.Settled -> {}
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
                            waits -> "Add when AnkiDroid answers"
                            duplicate -> "Add duplicate to AnkiDroid"
                            else -> "Add note to AnkiDroid"
                        },
                    )
                }
            }
        }
    }
}

@Composable
private fun CardPicturePreview(picture: CardPicture) {
    val shown by produceState<Result<ImageBitmap>?>(null, picture) {
        value = picture.jpeg().mapCatching { withContext(Dispatchers.Default) { BitmapFactory.decodeByteArray(it, 0, it.size).asImageBitmap() } }
    }
    val image = shown?.getOrNull()
    if (image != null) {
        Image(image, "The panel on the card", Modifier.fillMaxWidth().heightIn(max = 220.dp), contentScale = ContentScale.Fit)
    } else if (shown != null) {
        Text("The picture of the panel could not be made.", color = LocalYedu.current.muted)
    }
}
