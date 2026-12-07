package io.github.caocaochan.hanstat

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat

@Composable
internal fun LanSyncScreen(
    model: LanSyncModel,
    books: List<ImportedBook>,
    places: Map<String, ImportedPlace>,
    previewBooks: List<LibraryBook>,
) {
    var preview by rememberSaveable { mutableStateOf(false) }
    val state = model.state
    BackHandler(enabled = preview || state != LanState.Scan) {
        if (preview) preview = false else model.reset()
    }
    if (preview) {
        SyncPreview(previewBooks)
        return
    }
    when (state) {
        LanState.Scan -> ScanScreen(model::pair) { preview = true }
        LanState.Connecting -> PreviewPanel {
            CircularProgressIndicator()
            Text("Connecting to desktop…")
            TextButton(onClick = model::reset) { Text("Cancel") }
        }
        is LanState.Review -> ReviewTransfer(
            state.offers,
            state.settings,
            state.sessions.size,
            state.localSessionsCount,
            state.localSavedCounts,
            books,
            places,
            model::send,
            model::reset,
        )
        is LanState.Transferring -> PreviewPanel {
            CircularProgressIndicator()
            Text(state.message)
            TextButton(onClick = model::reset) { Text("Cancel") }
        }
        is LanState.Finished -> PreviewPanel {
            Symbol(Glyph.Check, LocalYedu.current.teal, 35)
            SectionHeading("Sync finished")
            Text("Phone received ${state.phone.stored.size} files and ${state.phone.places.size} positions.")
            Text("Desktop received ${state.desktop.stored.size} files and ${state.desktop.places.size} positions.")
            val options = state.phone.options.size + state.desktop.options.size
            if (options > 0) Text("Reading options updated for $options books across both devices.")
            val shelfCount = state.phone.shelf.size + state.desktop.shelf.size
            if (shelfCount > 0) Text("Shelf metadata updated for $shelfCount books across both devices.")
            val savedCount = state.phone.savedItems.size + state.desktop.savedItems.size
            if (savedCount > 0) Text("Saved passages & notes synced for $savedCount books across both devices.")
            val settingsCount = state.phone.settings.count + state.desktop.settings.count
            if (settingsCount > 0) Text("Portable settings synced ($settingsCount groups).")
            val sessionsCount = state.phone.sessions + state.desktop.sessions
            if (sessionsCount > 0) Text("Reading sessions synced ($sessionsCount records).")
            (state.phone.errors + state.desktop.errors).take(20).forEach { OperationStatus(it, failed = true) }
            Button(onClick = model::reset) { Text("Pair again") }
        }
        is LanState.Failed -> PreviewPanel {
            SectionHeading("Sync interrupted")
            OperationStatus(state.message, failed = true)
            Button(onClick = model::reset) { Text("Scan a new code") }
        }
    }
}

@Composable
private fun ScanScreen(onCode: (String) -> Unit, onPreview: () -> Unit) {
    val context = LocalContext.current
    var camera by rememberSaveable { mutableStateOf(false) }
    var cameraMessage by rememberSaveable { mutableStateOf<String?>(null) }
    var manual by rememberSaveable { mutableStateOf(false) }
    var code by remember { mutableStateOf("") }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { allowed ->
        camera = allowed
        if (!allowed) {
            cameraMessage = "Camera access was denied. Allow it in Android Settings or paste the pairing code."
            manual = true
        }
    }
    PreviewPanel {
        Text("On desktop, open Settings and choose Sync with Android. Keep both devices on the same local network.")
        if (camera) {
            PairingCamera(onCode) { message ->
                camera = false
                cameraMessage = message
                manual = true
            }
        } else {
            Button(onClick = {
                cameraMessage = null
                if (ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
                    camera = true
                } else {
                    permission.launch(Manifest.permission.CAMERA)
                }
            }) { Text("Scan QR code") }
        }
        cameraMessage?.let { OperationStatus(it, failed = true) }
        TextButton(onClick = { manual = !manual; if (manual) camera = false }) {
            Text(if (manual) "Hide pairing code field" else "Enter pairing code")
        }
        if (manual) {
            OutlinedTextField(code, { code = it.take(1024) }, Modifier.fillMaxWidth(), label = { Text("Pairing code") })
            Button(onClick = { onCode(code) }, enabled = code.isNotBlank()) { Text("Connect") }
        }
        if (BuildConfig.SAMPLE_BOOKS) TextButton(onClick = onPreview) { Text("Try sample sync") }
    }
}

@Composable
private fun ReviewTransfer(
    remote: List<LanOffer>,
    remoteSettings: LanPortableSettings,
    remoteSessionsCount: Int,
    localSessionsCount: Int,
    localSavedCounts: Map<String, Int>,
    local: List<ImportedBook>,
    places: Map<String, ImportedPlace>,
    onConfirm: (List<LanChoice>, List<LanChoice>, LanSettingsChoice, LanSettingsChoice, Boolean, Boolean, Boolean) -> Unit,
    onCancel: () -> Unit,
) {
    val appDark = LocalYedu.current.dark
    val installed = remember(local) { local.mapTo(hashSetOf()) { it.id } }
    var incoming by remember(remote, installed) { mutableStateOf(remote.associate { offer ->
        val file = offer.bytes != null && offer.id !in installed
        val comparison = offer.place?.let { comparePlaces(places[offer.id]?.portable, it) }
        val place = (file || offer.id in installed) && comparison in listOf(LanPlaceChange.Apply, LanPlaceChange.Same)
        val shelf = (file || offer.id in installed) && offer.shelf != null
        val savedItems = !offer.savedItems.isNullOrEmpty()
        offer.id to LanChoice(offer.id, file, place, options = false, shelf = shelf, savedItems = savedItems)
    }) }
    var outgoing by remember(remote) { mutableStateOf(emptyMap<String, LanChoice>()) }
    var incomingSettings by remember(remoteSettings) {
        mutableStateOf(LanSettingsChoice(
            direction = remoteSettings.direction != null,
            typography = remoteSettings.typography != null,
            theme = false,
            dictOrder = remoteSettings.dictionaries != null,
            dictEnabled = false,
            vocabulary = remoteSettings.vocabulary != null,
        ))
    }
    var outgoingSettings by remember(remoteSettings) { mutableStateOf(LanSettingsChoice(vocabulary = true)) }
    var downloadSessions by remember(remoteSessionsCount) { mutableStateOf(remoteSessionsCount > 0) }
    var uploadSessions by remember(localSessionsCount) { mutableStateOf(localSessionsCount > 0) }
    val downloads = incoming.values.filter { it.selected }
    val uploads = outgoing.values.filter { it.selected }
    Column {
        LazyColumn(
            Modifier.weight(1f).fillMaxWidth(),
            contentPadding = PaddingValues(horizontal = 22.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            if (remote.isNotEmpty()) item { SectionHeading("Receive from desktop") }
            items(remote, key = { "receive/${it.id}" }) { offer ->
                val p = LocalYedu.current
                val cardShape = RoundedCornerShape(14.dp)
                val selection = incoming.getValue(offer.id)
                val localPosition = places[offer.id]?.portable
                val comparison = offer.place?.let { comparePlaces(localPosition, it) }
                val hasBook = offer.id in installed
                Column(
                    Modifier
                        .fillMaxWidth()
                        .clip(cardShape)
                        .background(p.mantle)
                        .border(1.dp, p.border.copy(alpha = 0.6f), cardShape)
                        .padding(14.dp),
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    Text(offer.title, style = MaterialTheme.typography.titleSmall)
                    if (offer.bytes != null && !hasBook) {
                        AnalysisCheckRow("Book file", null, selection.file) { checked ->
                            incoming = incoming + (offer.id to selection.copy(
                                file = checked,
                                place = checked && selection.place,
                                options = checked && selection.options,
                                shelf = checked && selection.shelf,
                            ))
                        }
                    }
                    if ((hasBook || selection.file) && offer.shelf != null) {
                        val shelfDetail = listOfNotNull(
                            offer.shelf.series?.takeIf(String::isNotBlank)?.let { "Series: $it" },
                            if (offer.shelf.read == true) "Marked read" else null,
                        ).joinToString(" · ").ifEmpty { null }
                        AnalysisCheckRow("Shelf metadata", shelfDetail, selection.shelf) { checked ->
                            incoming = incoming + (offer.id to selection.copy(shelf = checked))
                        }
                    }
                    if (!offer.savedItems.isNullOrEmpty()) {
                        AnalysisCheckRow(
                            "Saved passages & notes",
                            "${offer.savedItems.size} item${if (offer.savedItems.size == 1) "" else "s"}",
                            selection.savedItems,
                        ) { checked ->
                            incoming = incoming + (offer.id to selection.copy(savedItems = checked))
                        }
                    }
                    if ((hasBook || selection.file) && offer.options != null) {
                        AnalysisCheckRow("Reading options", null, selection.options) { checked ->
                            incoming = incoming + (offer.id to selection.copy(options = checked))
                        }
                    }
                    if ((hasBook || selection.file) && offer.place != null) {
                        if (comparison == LanPlaceChange.Older) {
                            Text("Phone already has a newer position.", color = p.muted)
                        } else {
                            val detail = if (comparison == LanPlaceChange.Conflict && localPosition != null) {
                                "Both devices moved. Phone chapter ${localPosition.position.spine + 1u}, desktop chapter ${offer.place.position.spine + 1u}."
                            } else offer.place.passage?.chapter ?: "Chapter ${offer.place.position.spine + 1u}"
                            AnalysisCheckRow(
                                if (comparison == LanPlaceChange.Conflict) "Use desktop position" else "Reading position",
                                detail, selection.place,
                            ) { checked ->
                                incoming = incoming + (offer.id to selection.copy(place = checked))
                            }
                            offer.place.passage?.excerpt?.takeIf(String::isNotBlank)?.let {
                                Text(it, color = p.muted, style = MaterialTheme.typography.bodySmall)
                            }
                        }
                    }
                }
            }
            if (remoteSettings.any) {
                item(key = "receive-settings") {
                    SectionHeading("Receive settings from desktop")
                    remoteSettings.direction?.let { dir ->
                        val detail = when {
                            dir.continuousScroll -> "Continuous scroll"
                            dir.vertical -> "Vertical · Single page"
                            dir.spread -> "Horizontal · Two-page spreads"
                            else -> "Horizontal · Single page"
                        }
                        AnalysisCheckRow("Reading direction", detail, incomingSettings.direction) { checked ->
                            incomingSettings = incomingSettings.copy(direction = checked)
                            if (checked) outgoingSettings = outgoingSettings.copy(direction = false)
                        }
                    }
                    remoteSettings.typography?.let { typo ->
                        val detail = "${if (typo.sansDefault) "Sans serif" else "Serif"} · ${typo.fontSize} pt"
                        AnalysisCheckRow("Typography and spacing", detail, incomingSettings.typography) { checked ->
                            incomingSettings = incomingSettings.copy(typography = checked)
                            if (checked) outgoingSettings = outgoingSettings.copy(typography = false)
                        }
                    }
                    remoteSettings.theme?.let { th ->
                        AnalysisCheckRow("Active reader theme", "${th.id} (stays local by default)", incomingSettings.theme) { checked ->
                            incomingSettings = incomingSettings.copy(theme = checked)
                            if (checked) outgoingSettings = outgoingSettings.copy(theme = false)
                        }
                    }
                    remoteSettings.dictionaries?.let { dicts ->
                        AnalysisCheckRow(
                            "Dictionary list and order",
                            "${dicts.orderedTitles.size} dictionaries",
                            incomingSettings.dictOrder,
                        ) { checked ->
                            incomingSettings = incomingSettings.copy(dictOrder = checked)
                            if (checked) outgoingSettings = outgoingSettings.copy(dictOrder = false)
                        }
                        AnalysisCheckRow(
                            "Dictionary enablement",
                            "Stays local by default",
                            incomingSettings.dictEnabled,
                        ) { checked ->
                            incomingSettings = incomingSettings.copy(dictEnabled = checked)
                            if (checked) outgoingSettings = outgoingSettings.copy(dictEnabled = false)
                        }
                    }
                    remoteSettings.vocabulary?.let { vocab ->
                        val itemCount = vocab.markedZh.size + vocab.markedKo.size + vocab.lists.size
                        AnalysisCheckRow(
                            "Vocabulary & known words",
                            if (itemCount > 0) "$itemCount custom items & levels" else "Levels and known words",
                            incomingSettings.vocabulary,
                        ) { checked ->
                            incomingSettings = incomingSettings.copy(vocabulary = checked)
                        }
                    }
                }
            }
            if (remoteSessionsCount > 0) {
                item(key = "receive-sessions") {
                    AnalysisCheckRow(
                        "Receive reading sessions from desktop",
                        "$remoteSessionsCount sessions (idempotent merge)",
                        downloadSessions,
                    ) { downloadSessions = it }
                }
            }
            if (local.isNotEmpty()) item { SectionHeading("Offer to desktop") }
            items(local, key = { "offer/${it.id}" }) { book ->
                val p = LocalYedu.current
                val cardShape = RoundedCornerShape(14.dp)
                val selection = outgoing[book.id] ?: LanChoice(book.id)
                val conflict = incoming[book.id]?.place == true
                Column(
                    Modifier
                        .fillMaxWidth()
                        .clip(cardShape)
                        .background(p.mantle)
                        .border(1.dp, p.border.copy(alpha = 0.6f), cardShape)
                        .padding(14.dp),
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    Text(book.title, style = MaterialTheme.typography.titleSmall)
                    AnalysisCheckRow("Book file", null, selection.file) { checked ->
                        outgoing = outgoing + (book.id to selection.copy(file = checked))
                    }
                    if (incoming[book.id]?.shelf != true) {
                        val shelfDetail = book.series.takeIf(String::isNotBlank)?.let { "Series: $it" }
                        AnalysisCheckRow("Shelf metadata", shelfDetail, selection.shelf) { checked ->
                            outgoing = outgoing + (book.id to selection.copy(shelf = checked))
                        }
                    }
                    if (places.containsKey(book.id) && !conflict) {
                        AnalysisCheckRow("Reading position", null, selection.place) { checked ->
                            outgoing = outgoing + (book.id to selection.copy(place = checked))
                        }
                    }
                    val savedCount = localSavedCounts[book.id] ?: 0
                    if (savedCount > 0) {
                        AnalysisCheckRow(
                            "Saved passages & notes",
                            "$savedCount item${if (savedCount == 1) "" else "s"}",
                            selection.savedItems,
                        ) { checked ->
                            outgoing = outgoing + (book.id to selection.copy(savedItems = checked))
                        }
                    }
                    if (incoming[book.id]?.options != true) {
                        AnalysisCheckRow("Reading options", null, selection.options) { checked ->
                            outgoing = outgoing + (book.id to selection.copy(options = checked))
                        }
                    }
                }
            }
            item(key = "offer-settings") {
                SectionHeading("Offer settings to desktop")
                if (!incomingSettings.direction) {
                    AnalysisCheckRow("Reading direction", null, outgoingSettings.direction) { checked ->
                        outgoingSettings = outgoingSettings.copy(direction = checked)
                    }
                }
                if (!incomingSettings.typography) {
                    AnalysisCheckRow("Typography and spacing", null, outgoingSettings.typography) { checked ->
                        outgoingSettings = outgoingSettings.copy(typography = checked)
                    }
                }
                if (!incomingSettings.theme) {
                    AnalysisCheckRow("Active reader theme", "Stays local by default", outgoingSettings.theme) { checked ->
                        outgoingSettings = outgoingSettings.copy(theme = checked)
                    }
                }
                if (!incomingSettings.dictOrder) {
                    AnalysisCheckRow("Dictionary list and order", null, outgoingSettings.dictOrder) { checked ->
                        outgoingSettings = outgoingSettings.copy(dictOrder = checked)
                    }
                }
                if (!incomingSettings.dictEnabled) {
                    AnalysisCheckRow("Dictionary enablement", "Stays local by default", outgoingSettings.dictEnabled) { checked ->
                        outgoingSettings = outgoingSettings.copy(dictEnabled = checked)
                    }
                }
                AnalysisCheckRow("Vocabulary & known words", "Merge levels, lists and marked words", outgoingSettings.vocabulary) { checked ->
                    outgoingSettings = outgoingSettings.copy(vocabulary = checked)
                }
            }
            if (localSessionsCount > 0) {
                item(key = "offer-sessions") {
                    AnalysisCheckRow(
                        "Send reading sessions to desktop",
                        "$localSessionsCount sessions (idempotent merge)",
                        uploadSessions,
                    ) { uploadSessions = it }
                }
            }
        }
        val confirmedUploads = uploads.map {
            it.copy(
                place = it.place && incoming[it.id]?.place != true,
                options = it.options && incoming[it.id]?.options != true,
                shelf = it.shelf && incoming[it.id]?.shelf != true,
            )
        }.filter { it.selected }
        val confirmedUploadSettings = LanSettingsChoice(
            direction = outgoingSettings.direction && !incomingSettings.direction,
            typography = outgoingSettings.typography && !incomingSettings.typography,
            theme = outgoingSettings.theme && !incomingSettings.theme,
            dictOrder = outgoingSettings.dictOrder && !incomingSettings.dictOrder,
            dictEnabled = outgoingSettings.dictEnabled && !incomingSettings.dictEnabled,
            vocabulary = outgoingSettings.vocabulary,
        )
        val hasSelection = downloads.isNotEmpty() || confirmedUploads.isNotEmpty() ||
            incomingSettings.any || confirmedUploadSettings.any ||
            (downloadSessions && remoteSessionsCount > 0) ||
            (uploadSessions && localSessionsCount > 0)
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceEvenly,
        ) {
            TextButton(onClick = onCancel) { Text("Cancel") }
            Button(
                enabled = hasSelection && confirmedUploads.size <= MaxLanBooks,
                onClick = {
                    onConfirm(
                        downloads, confirmedUploads, incomingSettings, confirmedUploadSettings,
                        downloadSessions && remoteSessionsCount > 0,
                        uploadSessions && localSessionsCount > 0,
                        appDark,
                    )
                },
            ) { Text("Review on desktop") }
        }
    }
}
