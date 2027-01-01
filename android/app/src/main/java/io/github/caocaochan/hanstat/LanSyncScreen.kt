package io.github.caocaochan.hanstat

import androidx.compose.ui.text.style.TextAlign
import androidx.compose.material3.LinearProgressIndicator
import android.os.Build
import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import io.github.caocaochan.hanstat.readerbridge.syncChoicesMissing
import io.github.caocaochan.hanstat.readerbridge.syncWire
import org.json.JSONObject

@Composable
internal fun LanSyncScreen(
    model: LanSyncModel,
    books: List<ImportedBook>,
    places: Map<String, ImportedPlace>,
    previewBooks: List<LibraryBook>,
    dictionaries: Int,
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
        LanState.Scan -> SyncHomeScreen(model, books.size, installedDictionaries(dictionaries)) { preview = true }
        LanState.Connecting -> PreviewPanel {
            CircularProgressIndicator()
            Text("Connecting with the computer…")
            TextButton(onClick = model::reset) { Text("Cancel") }
        }
        is LanState.Review -> ReviewTransfer(
            review = state,
            local = books,
            places = places,
            onConfirm = model::send,
            onCancel = model::reset,
        )
        is LanState.Transferring -> PreviewPanel {
            val job = SyncJobs.of("")
            SyncProgressBar(job)
            Text(job?.text ?: "Preparing…", textAlign = TextAlign.Center)
            TextButton(onClick = model::reset) { Text("Cancel") }
        }
        is LanState.Finished -> SyncFinishedScreen(state, onDone = model::reset)
        is LanState.Failed -> PreviewPanel {
            SectionHeading("Sync stopped")
            OperationStatus(state.message, failed = true)
            Button(onClick = model::reset) { Text("Back to Sync") }
        }
    }
}

@Composable
private fun SyncHomeScreen(
    model: LanSyncModel,
    books: Int,
    dictionaries: String?,
    onPreview: () -> Unit,
) {
    val p = LocalYedu.current
    val appDark = p.dark
    val paired = model.pairedDesktops
    val discovered = model.discoveredDesktops
    val conflicts = model.pendingConflicts
    val leftPlaces = model.leftPlaces
    val notice = model.notice
    var forgetTarget by remember { mutableStateOf<PairedDesktop?>(null) }

    forgetTarget?.let { target ->
        AlertDialog(
            onDismissRequest = { forgetTarget = null },
            title = { Text("Unpair ${target.desktopName}?") },
            text = {
                Text("It no longer syncs with this phone. Nothing is deleted on either, and you can pair them again at any time.")
            },
            confirmButton = {
                Button(onClick = {
                    model.forgetDesktop(target)
                    forgetTarget = null
                }) { Text("Unpair") }
            },
            dismissButton = {
                TextButton(onClick = { forgetTarget = null }) { Text("Cancel") }
            },
        )
    }

    PagedLazyColumn(
        modifier = Modifier.fillMaxWidth(),
        contentPadding = PaddingValues(horizontal = 20.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        if (notice != null) {
            item(key = "notice") {
                SyncCard {
                    Row(
                        Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Text(
                            notice,
                            style = MaterialTheme.typography.bodyMedium,
                            modifier = Modifier.weight(1f),
                        )
                        TextButton(onClick = model::dismissNotice) { Text("Dismiss") }
                    }
                }
            }
        }

        if (conflicts.isNotEmpty()) {
            item(key = "conflicts-heading") {
                SectionHeading("Read on both devices: where do you want to continue?")
            }
            items(conflicts, key = { "conflict/${it.bookId}" }) { conflict ->
                ConflictCard(
                    conflict = conflict,
                    onKeepPhone = { model.resolveConflict(conflict.bookId, useDesktop = false) },
                    onUseDesktop = { model.resolveConflict(conflict.bookId, useDesktop = true) },
                )
            }
        }

        if (leftPlaces.isNotEmpty()) {
            val hereLabel = if (BuildConfig.EREADER_BUILD) "This e-reader" else "This phone"
            item(key = "left-places-heading") {
                SectionHeading("Moved by another device")
            }
            items(leftPlaces, key = { "left/${it.bookId}" }) { left ->
                SyncCard {
                    Text(
                        "《${left.title}》: now at chapter ${left.chapter}, from ${left.device}. $hereLabel was at chapter ${left.place.position.spine.toInt() + 1}.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = p.text,
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        Button(onClick = { model.goBackToLeftPlace(left.bookId) }) { Text("Go back") }
                        OutlinedButton(onClick = { model.dismissLeftPlace(left.bookId) }) { Text("Dismiss") }
                    }
                }
            }
        }

        if (paired.isNotEmpty()) {
            item(key = "paired-heading") {
                SectionHeading("Paired computers")
            }
            items(paired, key = { "peer/${it.desktopId}" }) { desktop ->
                val live = discovered[desktop.desktopId]
                PairedDesktopCard(
                    desktop = desktop,
                    online = live != null,
                    job = SyncJobs.of(desktop.desktopId),
                    last = SyncResults.all[desktop.desktopId],
                    dictionaries = dictionaries,
                    error = model.peerErrors[desktop.desktopId],
                    onSyncNow = { model.syncNow(desktop, appDark) },
                    onToggleAuto = { model.setPeerAutoSync(desktop.desktopId, it) },
                    onUpdatePrefs = { transform -> model.updatePeerPrefs(desktop.desktopId, transform) },
                    onForget = { forgetTarget = desktop },
                )
            }
        }

        item(key = "pair-card") {
            PairComputerCard(
                compact = paired.isNotEmpty(),
                pairingDesktops = model.pairingDesktops,
                onScanCode = { scanned -> model.pair(scanned) },
                onManualConnect = { codeText, manualHost, chosenDesktop ->
                    model.pair(codeText, manualHost = manualHost, selectedDesktop = chosenDesktop)
                },
                onPreview = onPreview,
            )
        }
        item(key = "report") { CopySyncReport(books, model.peerErrors) }
    }
}

@Composable
private fun PairedDesktopCard(
    desktop: PairedDesktop,
    online: Boolean,
    job: SyncJob?,
    last: SyncResult?,
    dictionaries: String?,
    error: String?,
    onSyncNow: () -> Unit,
    onToggleAuto: (Boolean) -> Unit,
    onUpdatePrefs: ((LanPeerSyncPrefs) -> LanPeerSyncPrefs) -> Unit,
    onForget: () -> Unit,
) {
    val p = LocalYedu.current
    SyncCard {
        Row(
            Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Column(Modifier.weight(1f)) {
                Text(
                    desktop.desktopName,
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Spacer(Modifier.width(8.dp))
            StatusBadge(
                label = if (online) "Found on Wi-Fi" else "Not found",
                active = online,
            )
        }

        if (job != null) SyncRunning(job) else SyncLast(last)
        if (!error.isNullOrBlank()) OperationStatus(error, failed = true)
        desktop.differed?.let { other ->
            val missing = remember(desktop.prefs, other) {
                syncChoicesMissing(desktop.prefs.json().toString(), other.json().toString())
            }
            SyncAsk("Only one of the two devices had this on, so it didn’t sync: ${missing.names.joinToString(", ")}. Turn it on for both?") {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(onClick = { onUpdatePrefs { LanPeerSyncPrefs.fromJson(JSONObject(missing.both)) } }) { Text("Turn on") }
                    OutlinedButton(onClick = { onUpdatePrefs { it } }) { Text("Leave off") }
                }
            }
        }
        if (desktop.lastSyncMs > 0L && desktop.wire < syncWire().toInt()) {
            Text(
                "${desktop.desktopName} has an older 夜读. Update it. " +
                    if (desktop.prefs.dictBundles) "Also turn on Dictionaries for this phone there, or they won’t sync."
                    else "What you change here has to be changed there too.",
                style = MaterialTheme.typography.bodySmall,
                color = p.muted,
            )
        }

        Row(
            Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Button(
                onClick = onSyncNow,
                enabled = job == null,
                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp),
            ) { Text(if (job == null) "Sync now" else "Syncing…") }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Sync by itself", style = MaterialTheme.typography.bodySmall, color = p.muted)
                Spacer(Modifier.width(8.dp))
                YeduSwitch(checked = desktop.autoSync, onCheckedChange = onToggleAuto)
            }
        }

        HorizontalDivider(color = p.border.soft(0.45f))
        SyncChoices(desktop.prefs, onUpdatePrefs, dictionaries, syncing = job != null)
        TextButton(
            onClick = onForget,
            contentPadding = PaddingValues(horizontal = 4.dp, vertical = 2.dp),
        ) { Text("Unpair", color = p.muted) }
    }
}

@Composable
private fun ConflictCard(
    conflict: LanPositionConflict,
    onKeepPhone: () -> Unit,
    onUseDesktop: () -> Unit,
) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(14.dp)
    Column(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(p.mantle)
            .border(1.dp, p.yellow.soft(0.65f), shape)
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text(
            conflict.bookTitle,
            style = MaterialTheme.typography.titleSmall,
            fontWeight = FontWeight.SemiBold,
        )
        Text(
            "This phone: chapter ${conflict.phoneChapter} · ${conflict.desktopName}: chapter ${conflict.desktopChapter}",
            style = MaterialTheme.typography.bodySmall,
            color = p.muted,
        )
        if (conflict.desktopExcerpt.isNotBlank()) {
            Text(
                "“${conflict.desktopExcerpt.take(80)}”",
                style = MaterialTheme.typography.bodySmall,
                color = p.muted,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            OutlinedButton(onClick = onKeepPhone, modifier = Modifier.weight(1f)) {
                Text("This phone")
            }
            Button(onClick = onUseDesktop, modifier = Modifier.weight(1f)) {
                Text("The computer")
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PairComputerCard(
    compact: Boolean,
    pairingDesktops: List<PairingDesktop>,
    onScanCode: (String) -> Unit,
    onManualConnect: (code: String, manualHost: String?, chosenDesktop: PairingDesktop?) -> Unit,
    onPreview: () -> Unit,
) {
    val context = LocalContext.current
    val p = LocalYedu.current
    val hasCamera = remember(context) {
        !BuildConfig.EREADER_BUILD &&
            context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)
    }
    var camera by rememberSaveable { mutableStateOf(false) }
    var cameraMessage by rememberSaveable { mutableStateOf<String?>(null) }
    var manual by rememberSaveable(hasCamera) { mutableStateOf(!hasCamera) }
    var codeField by rememberSaveable(stateSaver = TextFieldValue.Saver) {
        mutableStateOf(TextFieldValue(""))
    }
    val code = codeField.text
    var showIpField by rememberSaveable { mutableStateOf(false) }
    var manualHost by rememberSaveable { mutableStateOf("") }
    var selectedDesktopId by rememberSaveable { mutableStateOf<String?>(null) }
    var ipHintMessage by rememberSaveable { mutableStateOf<String?>(null) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { allowed ->
        camera = allowed
        if (!allowed) {
            cameraMessage = "Camera access was denied. Allow it in Android Settings or enter the three-word code."
            manual = true
        }
    }

    val chosenDesktop = remember(pairingDesktops, selectedDesktopId) {
        pairingDesktops.firstOrNull { it.desktopId == selectedDesktopId } ?: pairingDesktops.firstOrNull()
    }
    val trimmedCode = code.trim()
    val isUriInput = trimmedCode.startsWith("yedu://", ignoreCase = true)
    val wordTokens = remember(trimmedCode) { LanPairingWords.splitTokens(trimmedCode) }
    val wordParse = remember(trimmedCode, isUriInput) {
        if (trimmedCode.isEmpty() || isUriInput) null else LanPairingWords.parse(trimmedCode)
    }
    val suggestions = remember(code) { LanPairingWords.suggestionsForInput(code) }

    fun submitManual() {
        ipHintMessage = null
        if (isUriInput) {
            onManualConnect(trimmedCode, null, null)
            return
        }
        if (manualHost.isBlank() && chosenDesktop == null) {
            showIpField = true
            ipHintMessage = "The computer was not found on this Wi-Fi. Enter the address shown under the three words on the computer."
            return
        }
        onManualConnect(trimmedCode, manualHost.trim().ifEmpty { null }, chosenDesktop)
    }

    SyncCard {
        Text(
            if (compact) "Pair another computer" else "Pair with a computer",
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
        )
        Text(
            when {
                !hasCamera ->
                    "On the computer, open Sync → Phones on Wi-Fi, and type the three words shown there. After that, both sync by themselves while 夜读 is open on the same Wi-Fi."
                compact ->
                    "On the other computer, open Sync → Phones on Wi-Fi. Scan the code there, or type its three words."
                else ->
                    "On the computer, open Sync → Phones on Wi-Fi. Scan the code there, or type its three words. After that, both sync by themselves while 夜读 is open on the same Wi-Fi."
            },
            style = MaterialTheme.typography.bodySmall,
            color = p.muted,
        )
        if (hasCamera && camera) {
            PairingCamera(onScanCode) { message ->
                camera = false
                cameraMessage = message
                manual = true
            }
            TextButton(onClick = { camera = false }) { Text("Close camera") }
        } else if (hasCamera) {
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (compact) {
                    OutlinedButton(onClick = {
                        cameraMessage = null
                        if (ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
                            camera = true
                        } else {
                            permission.launch(Manifest.permission.CAMERA)
                        }
                    }) { Text("Scan QR code") }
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
                TextButton(onClick = { manual = !manual; if (manual) camera = false }) {
                    Text(if (manual) "Hide code" else "Enter code")
                }
            }
        }
        cameraMessage?.let { OperationStatus(it, failed = true) }
        if (manual) {
            if (!isUriInput) {
                when {
                    pairingDesktops.size == 1 -> {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            StatusBadge(label = "On Wi-Fi", active = true)
                            Text(
                                "Found ${pairingDesktops[0].desktopName}",
                                style = MaterialTheme.typography.bodySmall,
                                color = p.muted,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                    pairingDesktops.size > 1 -> {
                        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text(
                                "Choose the computer",
                                style = MaterialTheme.typography.labelMedium,
                                color = p.muted,
                            )
                            FlowRow(
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                verticalArrangement = Arrangement.spacedBy(4.dp),
                            ) {
                                for (desk in pairingDesktops) {
                                    FilterChip(
                                        selected = chosenDesktop?.desktopId == desk.desktopId,
                                        onClick = { selectedDesktopId = desk.desktopId },
                                        label = { Text(desk.desktopName) },
                                    )
                                }
                            }
                        }
                    }
                    !showIpField -> {
                        Text(
                            "Looking for the computer on Wi-Fi…",
                            style = MaterialTheme.typography.bodySmall,
                            color = p.muted,
                        )
                    }
                }
            }

            OutlinedTextField(
                value = codeField,
                onValueChange = { next ->
                    codeField = if (next.text.length <= 1024) {
                        next
                    } else {
                        val clipped = next.text.take(1024)
                        next.copy(
                            text = clipped,
                            selection = TextRange(
                                next.selection.start.coerceAtMost(clipped.length),
                                next.selection.end.coerceAtMost(clipped.length),
                            ),
                        )
                    }
                    ipHintMessage = null
                },
                modifier = Modifier.fillMaxWidth(),
                singleLine = true,
                label = { Text("The three words") },
                placeholder = { Text("e.g. jade lotus shizun") },
                keyboardOptions = KeyboardOptions(
                    keyboardType = KeyboardType.Ascii,
                    autoCorrectEnabled = false,
                    imeAction = ImeAction.Done,
                ),
                keyboardActions = KeyboardActions(
                    onDone = {
                        if (trimmedCode.isNotEmpty()) submitManual()
                    },
                ),
            )

            if (suggestions.isNotEmpty()) {
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    for (word in suggestions) {
                        FilterChip(
                            selected = false,
                            onClick = {
                                val updated = LanPairingWords.applySuggestion(code, word)
                                codeField = TextFieldValue(updated, selection = TextRange(updated.length))
                                ipHintMessage = null
                            },
                            label = { Text(word) },
                        )
                    }
                }
            }

            if (wordParse is LanPairingWords.ParseResult.Valid) {
                Text(
                    "3/3 words ready",
                    style = MaterialTheme.typography.bodySmall,
                    color = p.green,
                )
            } else if (wordParse is LanPairingWords.ParseResult.Invalid && wordTokens.size >= 3) {
                Text(
                    wordParse.message,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error,
                )
            }

            if (showIpField) {
                OutlinedTextField(
                    value = manualHost,
                    onValueChange = {
                        manualHost = it.take(64)
                        ipHintMessage = null
                    },
                    modifier = Modifier.fillMaxWidth(),
                    singleLine = true,
                    label = { Text("Address of the computer") },
                    placeholder = { Text("e.g. 192.168.1.42") },
                    keyboardOptions = KeyboardOptions(
                        keyboardType = KeyboardType.Ascii,
                        autoCorrectEnabled = false,
                        imeAction = ImeAction.Done,
                    ),
                    keyboardActions = KeyboardActions(
                        onDone = {
                            if (trimmedCode.isNotEmpty()) submitManual()
                        },
                    ),
                )
            }

            ipHintMessage?.let { OperationStatus(it, failed = false) }

            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Button(
                    onClick = ::submitManual,
                    enabled = trimmedCode.isNotEmpty() &&
                        (isUriInput || wordParse is LanPairingWords.ParseResult.Valid),
                ) { Text("Connect") }
                if (!isUriInput) {
                    TextButton(onClick = { showIpField = !showIpField; ipHintMessage = null }) {
                        Text(if (showIpField) "Hide address" else "Enter address")
                    }
                }
            }
        }
        if (!compact && BuildConfig.SAMPLE_BOOKS) {
            TextButton(onClick = onPreview) { Text("Try sample sync") }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ReviewTransfer(
    review: LanState.Review,
    local: List<ImportedBook>,
    places: Map<String, ImportedPlace>,
    onConfirm: (List<LanChoice>, List<LanChoice>, LanSettingsChoice, LanSettingsChoice, Boolean, Boolean, Boolean, Boolean, LanPeerSyncPrefs) -> Unit,
    onCancel: () -> Unit,
) {
    val p = LocalYedu.current
    val appDark = p.dark
    val remote = review.offers
    val remoteSettings = review.settings
    val installedIds = remember(local) { local.mapTo(hashSetOf()) { it.id } }
    val remoteById = remember(remote) { remote.associateBy { it.id } }

    // Starts with what this pair syncs already, or with the defaults for a new one.
    val start = review.prefs
    var rememberDesktop by rememberSaveable(review.grant) { mutableStateOf(review.grant != null) }
    var prefsJson by rememberSaveable { mutableStateOf(start.json().toString()) }
    val prefs = remember(prefsJson) { LanPeerSyncPrefs.fromJson(JSONObject(prefsJson)) }

    // File transfers: default to syncing ALL missing books in both directions!
    var chosenDownloads by remember(remote, installedIds) {
        mutableStateOf(
            remote.filter { it.bytes != null && it.id !in installedIds }
                .mapTo(linkedSetOf()) { it.id } as Set<String>,
        )
    }
    var chosenUploads by remember(local, remoteById) {
        mutableStateOf(
            local.filter { remoteById[it.id]?.bytes == null }
                .mapTo(linkedSetOf()) { it.id } as Set<String>,
        )
    }

    val downloadFiles = if (prefs.bookFiles) chosenDownloads else emptySet()
    val uploadFiles = if (prefs.bookFiles) chosenUploads else emptySet()

    // Reading position conflicts: explicit per-book choice (false = keep phone, true = use desktop).
    val conflictOffers = remember(remote, places, installedIds) {
        remote.filter { offer ->
            offer.id in installedIds && offer.place != null &&
                comparePlaces(places[offer.id]?.portable, offer.place) == LanPlaceChange.Conflict
        }
    }
    var useDesktopOnConflict by remember(conflictOffers) { mutableStateOf<Map<String, Boolean>>(emptyMap()) }

    val downloadableBooks = remember(remote, installedIds) {
        remote.filter { it.bytes != null && it.id !in installedIds }
    }
    val uploadableBooks = remember(local, remoteById) {
        local.filter { remoteById[it.id]?.bytes == null }
    }
    var showBooks by rememberSaveable {
        mutableStateOf(downloadableBooks.size + uploadableBooks.size in 1..6)
    }
    var bookSearch by rememberSaveable { mutableStateOf("") }

    // Build concrete transfer choices from the clean category toggles + file selections.
    val downloads = buildList {
        for (offer in remote) {
            val file = offer.id in downloadFiles && offer.bytes != null && offer.id !in installedIds
            val hasBook = file || offer.id in installedIds
            val localPos = places[offer.id]?.portable
            val comparison = offer.place?.let { comparePlaces(localPos, it) }
            val place = prefs.places && hasBook && offer.place != null && when (comparison) {
                LanPlaceChange.Apply, LanPlaceChange.Same -> true
                LanPlaceChange.Conflict -> useDesktopOnConflict[offer.id] == true
                LanPlaceChange.Older, null -> false
            }
            val shelf = prefs.shelf && hasBook && offer.shelf != null
            val options = prefs.shelf && hasBook && offer.options != null
            val savedItems = prefs.savedItems && !offer.savedItems.isNullOrEmpty()
            val dlAudio = if (prefs.audio && hasBook && offer.audioFiles.isNotEmpty()) {
                val existing = review.localAudioFiles[offer.id].orEmpty()
                offer.audioFiles.filter { af -> existing[af.path] != af.bytes }.map(LanAudioFileOffer::path)
            } else emptyList()
            val choice = LanChoice(offer.id, file = file, place = place, options = options, shelf = shelf, savedItems = savedItems, audioFiles = dlAudio)
            if (choice.selected) add(choice)
        }
    }
    val downloadById = downloads.associateBy { it.id }
    val uploads = buildList {
        for (book in local) {
            val file = book.id in uploadFiles
            val dl = downloadById[book.id]
            val remoteOffer = remoteById[book.id]
            val localPos = places[book.id]?.portable
            val comparison = remoteOffer?.place?.let { comparePlaces(localPos, it) }
            val sendPlace = prefs.places && localPos != null && dl?.place != true && when (comparison) {
                null, LanPlaceChange.Older -> true
                LanPlaceChange.Conflict -> useDesktopOnConflict[book.id] == false
                LanPlaceChange.Apply, LanPlaceChange.Same -> false
            }
            val sendShelf = prefs.shelf && dl?.shelf != true
            val sendOptions = prefs.shelf && dl?.options != true && book.options != ImportOptions()
            val sendSaved = prefs.savedItems && (review.localSavedCounts[book.id] ?: 0) > 0
            val ulAudio = if (prefs.audio) {
                val remoteAudio = remoteOffer?.audioFiles?.associate { it.path to it.bytes }.orEmpty()
                review.localAudioFiles[book.id].orEmpty()
                    .filter { (rel, sz) -> remoteAudio[rel] != sz }
                    .keys
                    .toList()
            } else emptyList()
            val choice = LanChoice(book.id, file = file, place = sendPlace, options = sendOptions, shelf = sendShelf, savedItems = sendSaved, audioFiles = ulAudio)
            if (choice.selected) add(choice)
        }
    }
    val incomingSettings = LanSettingsChoice(
        direction = prefs.direction && remoteSettings.direction != null,
        typography = prefs.typography && remoteSettings.typography != null,
        theme = !BuildConfig.EREADER_BUILD && prefs.theme && remoteSettings.theme != null,
        dictOrder = prefs.dictOrder && remoteSettings.dictionaries != null,
        dictEnabled = prefs.dictEnabled && remoteSettings.dictionaries != null,
        vocabulary = prefs.vocabulary && remoteSettings.vocabulary != null,
        tracker = prefs.tracker && remoteSettings.tracker != null,
        customColumns = prefs.customColumns && remoteSettings.customColumns != null,
        skipHapax = prefs.skipHapax && remoteSettings.skipHapax != null,
        lastingtales = prefs.lastingtales && remoteSettings.lastingtales != null,
        studiedLanguages = prefs.studiedLanguages && !remoteSettings.studiedLanguages.isNullOrEmpty(),
    )
    val outgoingSettings = LanSettingsChoice(
        vocabulary = prefs.vocabulary,
        customColumns = prefs.customColumns,
        lastingtales = prefs.lastingtales,
        studiedLanguages = prefs.studiedLanguages,
    )
    val dlSessions = prefs.sessions && review.sessions.isNotEmpty()
    val ulSessions = prefs.sessions && review.localSessionsCount > 0
    val dictBytes = review.dictionaries.sumOf { it.bytes }
    val sendsDictionaries = prefs.dictBundles && review.dictionaries.isNotEmpty()
    val totalBytes = (if (sendsDictionaries) dictBytes else 0L) +
        downloads.sumOf { c ->
            val offer = remoteById.getValue(c.id)
            (if (c.file) offer.bytes ?: 0L else 0L) + offer.audioFiles.filter { it.path in c.audioFiles }.sumOf { it.bytes }
        } +
        uploads.sumOf { c ->
            val audio = review.localAudioFiles[c.id].orEmpty()
            (if (c.file) review.localBookBytes[c.id] ?: 0L else 0L) + c.audioFiles.sumOf { audio[it] ?: 0L }
        }
    val context = LocalContext.current
    // Only for the progress of a long sync. It runs without it too.
    val askNotifications = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {}
    val hasSelection = sendsDictionaries || downloads.isNotEmpty() || uploads.isNotEmpty() ||
        incomingSettings.any || outgoingSettings.any || dlSessions || ulSessions

    Column {
        PagedLazyColumn(
            modifier = Modifier.weight(1f).fillMaxWidth(),
            contentPadding = PaddingValues(horizontal = 20.dp, vertical = 14.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            // 1. Clean Summary Card
            item(key = "summary") {
                SyncCard {
                    Text(
                        review.grant?.desktopName ?: "Your computer",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                    )
                    val summaryBits = buildList {
                        val fileCount = downloadFiles.size + uploadFiles.size
                        if (fileCount > 0) add("$fileCount ${if (fileCount == 1) "book file" else "book files"}")
                        val placeCount = downloads.count { it.place } + uploads.count { it.place }
                        if (placeCount > 0) add("$placeCount ${if (placeCount == 1) "position" else "positions"}")
                        if (dlSessions || ulSessions) add("reading time")
                        if (sendsDictionaries) {
                            add(review.dictionaries.size.let { "$it ${if (it == 1) "dictionary" else "dictionaries"}" })
                        }
                        if (prefs.vocabulary) add("known words")
                        if (incomingSettings.count > 0) add("settings")
                    }
                    Text(
                        if (summaryBits.isEmpty()) "Choose at least one thing below."
                        else "Ready to sync: " + summaryBits.joinToString(" · ") +
                            if (totalBytes > 0L) ". ${syncSize(totalBytes)} in total." else "",
                        style = MaterialTheme.typography.bodySmall,
                        color = p.muted,
                    )
                    for (note in review.notes) {
                        Text(note, style = MaterialTheme.typography.bodySmall, color = p.muted)
                    }
                    if (review.grant != null) {
                        HorizontalDivider(color = p.border.soft(0.45f))
                        Row(
                            Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.SpaceBetween,
                        ) {
                            Column(Modifier.weight(1f)) {
                                Text("Remember this computer", style = MaterialTheme.typography.bodyMedium)
                                Text(
                                    "Sync automatically over Wi-Fi without scanning again",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = p.muted,
                                )
                            }
                            Spacer(Modifier.width(8.dp))
                            YeduSwitch(checked = rememberDesktop, onCheckedChange = { rememberDesktop = it })
                        }
                    }
                }
            }

            // 2. Prominent Conflict Resolution (only when conflicts exist)
            if (conflictOffers.isNotEmpty()) {
                item(key = "conflicts-header") {
                    SectionHeading("Read on both devices (${conflictOffers.size}): where do you want to continue?")
                }
                items(conflictOffers, key = { "review-conflict/${it.id}" }) { offer ->
                    val localPos = places[offer.id]?.portable
                    val pickDesktop = useDesktopOnConflict[offer.id]
                    val shape = RoundedCornerShape(14.dp)
                    Column(
                        Modifier
                            .fillMaxWidth()
                            .clip(shape)
                            .background(p.mantle)
                            .border(1.dp, p.yellow.soft(0.65f), shape)
                            .padding(14.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Text(offer.title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                        Text(
                            "This phone: chapter ${(localPos?.position?.spine ?: 0u) + 1u} · The computer: chapter ${(offer.place?.position?.spine ?: 0u) + 1u}",
                            style = MaterialTheme.typography.bodySmall,
                            color = p.muted,
                        )
                        offer.place?.passage?.excerpt?.takeIf(String::isNotBlank)?.let {
                            Text("“${it.take(80)}”", style = MaterialTheme.typography.bodySmall, color = p.muted)
                        }
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            SyncOptionChip("This phone", pickDesktop == false) {
                                useDesktopOnConflict = useDesktopOnConflict + (offer.id to false)
                            }
                            SyncOptionChip("The computer", pickDesktop == true) {
                                useDesktopOnConflict = useDesktopOnConflict + (offer.id to true)
                            }
                        }
                    }
                }
            }

            // 3. The same choices as later, in Sync
            item(key = "categories") {
                SyncCard {
                    val names = review.dictionaries.size
                    SyncChoices(
                        prefs,
                        onChange = { change -> prefsJson = change(prefs).json().toString() },
                        dictionaries = if (names > 0) "$names, ${syncSize(dictBytes)}" else null,
                    )
                    if (review.wire == 0 && prefs.dictBundles) {
                        Text(
                            "This computer has an older 夜读. Also turn on Dictionaries for this phone there.",
                            style = MaterialTheme.typography.bodySmall,
                            color = p.muted,
                        )
                    }
                }
            }

            // 4. Collapsible Book File Picker (compact 1-line rows)
            if (prefs.bookFiles && (downloadableBooks.isNotEmpty() || uploadableBooks.isNotEmpty())) {
                item(key = "books-picker") {
                    SyncCard {
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .clickable { showBooks = !showBooks },
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.SpaceBetween,
                        ) {
                            Column(Modifier.weight(1f)) {
                                Text(
                                    "Book files",
                                    style = MaterialTheme.typography.titleSmall,
                                    fontWeight = FontWeight.SemiBold,
                                )
                                Text(
                                    "${downloadFiles.size} from the computer · ${uploadFiles.size} from this phone",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = p.muted,
                                )
                            }
                            Text(
                                if (showBooks) "Hide" else "Choose",
                                style = MaterialTheme.typography.labelLarge,
                                color = p.accent,
                            )
                        }

                        if (showBooks) {
                            val totalBookChoices = downloadableBooks.size + uploadableBooks.size
                            if (totalBookChoices > 6) {
                                OutlinedTextField(
                                    value = bookSearch,
                                    onValueChange = { bookSearch = it },
                                    modifier = Modifier.fillMaxWidth(),
                                    singleLine = true,
                                    placeholder = { Text("Filter books…") },
                                )
                            }
                            val query = bookSearch.trim()
                            val filteredDownloads = remember(downloadableBooks, query) {
                                if (query.isEmpty()) downloadableBooks
                                else downloadableBooks.filter { it.title.contains(query, ignoreCase = true) }
                            }
                            val filteredUploads = remember(uploadableBooks, query) {
                                if (query.isEmpty()) uploadableBooks
                                else uploadableBooks.filter { it.title.contains(query, ignoreCase = true) }
                            }

                            if (filteredDownloads.isNotEmpty()) {
                                Row(
                                    Modifier.fillMaxWidth(),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                ) {
                                    Text("From the computer (${filteredDownloads.size})", style = MaterialTheme.typography.labelMedium, color = p.muted)
                                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        TextButton(
                                            onClick = { chosenDownloads = downloadFiles + filteredDownloads.map { it.id } },
                                            contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp),
                                        ) { Text("All") }
                                        TextButton(
                                            onClick = { chosenDownloads = downloadFiles - filteredDownloads.mapTo(hashSetOf()) { it.id } },
                                            contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp),
                                        ) { Text("None") }
                                    }
                                }
                                for (offer in filteredDownloads) {
                                    CompactBookPickRow(
                                        title = offer.title,
                                        meta = "${offer.format.extension.uppercase()} · ${syncSize(offer.bytes ?: 0L)}",
                                        checked = offer.id in downloadFiles,
                                        onToggle = { checked ->
                                            chosenDownloads = if (checked) downloadFiles + offer.id else downloadFiles - offer.id
                                        },
                                    )
                                }
                            }

                            if (filteredUploads.isNotEmpty()) {
                                if (filteredDownloads.isNotEmpty()) HorizontalDivider(color = p.border.soft(0.45f))
                                Row(
                                    Modifier.fillMaxWidth(),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                ) {
                                    Text("From this phone (${filteredUploads.size})", style = MaterialTheme.typography.labelMedium, color = p.muted)
                                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        TextButton(
                                            onClick = { chosenUploads = uploadFiles + filteredUploads.map { it.id } },
                                            contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp),
                                        ) { Text("All") }
                                        TextButton(
                                            onClick = { chosenUploads = uploadFiles - filteredUploads.mapTo(hashSetOf()) { it.id } },
                                            contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp),
                                        ) { Text("None") }
                                    }
                                }
                                for (book in filteredUploads) {
                                    CompactBookPickRow(
                                        title = book.title,
                                        meta = book.format.extension.uppercase(),
                                        checked = book.id in uploadFiles,
                                        onToggle = { checked ->
                                            chosenUploads = if (checked) uploadFiles + book.id else uploadFiles - book.id
                                        },
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }

        // Sticky Bottom Action Bar
        HorizontalDivider(color = p.border.soft(0.5f))
        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 20.dp, vertical = 12.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TextButton(onClick = onCancel) { Text("Cancel") }
            Button(
                enabled = hasSelection,
                onClick = {
                    val chosenPeerPrefs = prefs.copy(
                        bookFiles = prefs.bookFiles && ((downloadableBooks.isEmpty() && uploadableBooks.isEmpty()) ||
                            downloadFiles.isNotEmpty() || uploadFiles.isNotEmpty()),
                    )
                    if (Build.VERSION.SDK_INT >= 33 && totalBytes >= 20_000_000L &&
                        ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
                    ) {
                        askNotifications.launch(Manifest.permission.POST_NOTIFICATIONS)
                    }
                    onConfirm(
                        downloads, uploads, incomingSettings, outgoingSettings,
                        dlSessions, ulSessions, appDark, rememberDesktop, chosenPeerPrefs,
                    )
                },
            ) { Text("Sync") }
        }
    }
}

@Composable
private fun SyncFinishedScreen(
    state: LanState.Finished,
    onDone: () -> Unit,
) {
    val p = LocalYedu.current
    PagedLazyColumn(
        modifier = Modifier.fillMaxWidth(),
        contentPadding = PaddingValues(horizontal = 20.dp, vertical = 18.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            SyncCard {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Symbol(Glyph.Confirm, p.teal, 28)
                    Column {
                        Text(
                            "Sync finished",
                            style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.SemiBold,
                        )
                        if (state.pairedPersistently) {
                            Text(
                                "${state.desktopName ?: "The computer"} is paired. From now on they sync by themselves while 夜读 is open on both.",
                                style = MaterialTheme.typography.bodySmall,
                                color = p.muted,
                            )
                        }
                    }
                }
                HorizontalDivider(color = p.border.soft(0.45f))
                val summary = summarizeReceipts(state.phone, state.desktop)
                Text(summary, style = MaterialTheme.typography.bodyMedium)
                SyncProblems((state.phone.errors + state.desktop.errors).distinct())
                Spacer(Modifier.height(4.dp))
                Button(onClick = onDone, modifier = Modifier.fillMaxWidth()) { Text("Done") }
            }
        }
    }
}

/** Filled where the size is known, else moving. */
@Composable
internal fun SyncProgressBar(job: SyncJob?) {
    val progress = job?.progress
    if (progress != null && progress.total > 0L) {
        LinearProgressIndicator(
            progress = { (progress.done.toFloat() / progress.total).coerceIn(0f, 1f) },
            modifier = Modifier.fillMaxWidth(),
        )
    } else {
        LinearProgressIndicator(Modifier.fillMaxWidth())
    }
}

@Composable
private fun SyncCard(content: @Composable () -> Unit) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(16.dp)
    Column(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(p.mantle)
            .border(1.dp, p.border.soft(0.6f), shape)
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        content()
    }
}

@Composable
private fun StatusBadge(label: String, active: Boolean) {
    val p = LocalYedu.current
    val dotColor = if (active) p.teal else p.muted
    val bg = if (active) p.teal.copy(alpha = 0.14f) else p.border.copy(alpha = 0.25f)
    Row(
        Modifier
            .clip(RoundedCornerShape(999.dp))
            .tile(bg, RoundedCornerShape(999.dp))
            .padding(horizontal = 10.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Box(
            Modifier
                .size(7.dp)
                .clip(CircleShape)
                .background(dotColor),
        )
        Text(
            label,
            style = MaterialTheme.typography.labelSmall,
            color = if (active) p.teal else p.muted,
        )
    }
}

@Composable
internal fun SyncOptionChip(label: String, selected: Boolean, onClick: () -> Unit) {
    val p = LocalYedu.current
    val activeAccent = if (BuildConfig.EREADER_BUILD) p.text else p.mauve
    FilterChip(
        selected = selected,
        onClick = onClick,
        label = {
            Text(
                label,
                style = MaterialTheme.typography.labelMedium,
                fontWeight = if (selected) FontWeight.Medium else FontWeight.Normal,
            )
        },
        leadingIcon = if (selected) {
            {
                Symbol(
                    Glyph.Confirm,
                    if (BuildConfig.EREADER_BUILD) p.onAccent else p.mauve,
                    14,
                )
            }
        } else null,
        colors = FilterChipDefaults.filterChipColors(
            containerColor = Color.Transparent,
            labelColor = p.muted,
            selectedContainerColor = if (BuildConfig.EREADER_BUILD) {
                p.text
            } else {
                p.mauve.copy(alpha = if (p.dark) 0.18f else 0.14f)
            },
            selectedLabelColor = if (BuildConfig.EREADER_BUILD) p.onAccent else p.text,
            selectedLeadingIconColor = if (BuildConfig.EREADER_BUILD) p.onAccent else p.mauve,
        ),
        border = FilterChipDefaults.filterChipBorder(
            enabled = true,
            selected = selected,
            borderColor = p.border.soft(0.7f),
            borderWidth = 1.dp,
            selectedBorderColor = activeAccent,
            selectedBorderWidth = 1.5.dp,
        ),
    )
}

@Composable
private fun CompactBookPickRow(
    title: String,
    meta: String,
    checked: Boolean,
    onToggle: (Boolean) -> Unit,
) {
    val p = LocalYedu.current
    Row(
        Modifier
            .fillMaxWidth()
            .clickable { onToggle(!checked) }
            .padding(vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Checkbox(checked = checked, onCheckedChange = onToggle)
        Column(Modifier.weight(1f)) {
            Text(
                title,
                style = MaterialTheme.typography.bodyMedium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(meta, style = MaterialTheme.typography.labelSmall, color = p.muted)
        }
    }
}
