package io.github.caocaochan.hanstat

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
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
        is LanState.Review -> ReviewTransfer(state.offers, books, places, model::send, model::reset)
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
        TextButton(onClick = onPreview) { Text("Try sample sync") }
    }
}

@Composable
private fun ReviewTransfer(
    remote: List<LanOffer>,
    local: List<ImportedBook>,
    places: Map<String, ImportedPlace>,
    onConfirm: (List<LanChoice>, List<LanChoice>) -> Unit,
    onCancel: () -> Unit,
) {
    val installed = remember(local) { local.mapTo(hashSetOf()) { it.id } }
    var incoming by remember(remote, installed) { mutableStateOf(remote.associate { offer ->
        val file = offer.bytes != null && offer.id !in installed
        val comparison = offer.place?.let { comparePlaces(places[offer.id]?.portable, it) }
        val place = (file || offer.id in installed) && comparison in listOf(LanPlaceChange.Apply, LanPlaceChange.Same)
        offer.id to LanChoice(offer.id, file, place)
    }) }
    var outgoing by remember(remote) { mutableStateOf(emptyMap<String, LanChoice>()) }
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
                val selection = incoming.getValue(offer.id)
                val localPosition = places[offer.id]?.portable
                val comparison = offer.place?.let { comparePlaces(localPosition, it) }
                val hasBook = offer.id in installed
                Text(offer.title)
                if (offer.bytes != null && !hasBook) {
                    AnalysisCheckRow("Book file", null, selection.file) { checked ->
                        incoming = incoming + (offer.id to selection.copy(file = checked, place = checked && selection.place, options = checked && selection.options))
                    }
                }
                if ((hasBook || selection.file) && offer.options != null) {
                    AnalysisCheckRow("Reading options", null, selection.options) { checked ->
                        incoming = incoming + (offer.id to selection.copy(options = checked))
                    }
                }
                if ((hasBook || selection.file) && offer.place != null) {
                    if (comparison == LanPlaceChange.Older) {
                        Text("Phone already has a newer position.", color = LocalYedu.current.muted)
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
                            Text(it, color = LocalYedu.current.muted)
                        }
                    }
                }
            }
            if (local.isNotEmpty()) item { SectionHeading("Offer to desktop") }
            items(local, key = { "offer/${it.id}" }) { book ->
                val selection = outgoing[book.id] ?: LanChoice(book.id)
                val conflict = incoming[book.id]?.place == true
                Text(book.title)
                AnalysisCheckRow("Book file", null, selection.file) { checked ->
                    outgoing = outgoing + (book.id to selection.copy(file = checked))
                }
                if (places.containsKey(book.id) && !conflict) {
                    AnalysisCheckRow("Reading position", null, selection.place) { checked ->
                        outgoing = outgoing + (book.id to selection.copy(place = checked))
                    }
                }
                if (incoming[book.id]?.options != true) {
                    AnalysisCheckRow("Reading options", null, selection.options) { checked ->
                        outgoing = outgoing + (book.id to selection.copy(options = checked))
                    }
                }
            }
        }
        val confirmedUploads = uploads.map {
            it.copy(place = it.place && incoming[it.id]?.place != true, options = it.options && incoming[it.id]?.options != true)
        }.filter { it.selected }
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceEvenly,
        ) {
            TextButton(onClick = onCancel) { Text("Cancel") }
            Button(
                enabled = (downloads.isNotEmpty() || confirmedUploads.isNotEmpty()) && confirmedUploads.size <= MaxLanBooks,
                onClick = { onConfirm(downloads, confirmedUploads) },
            ) { Text("Review on desktop") }
        }
    }
}
