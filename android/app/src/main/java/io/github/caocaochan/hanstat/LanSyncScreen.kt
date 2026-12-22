package io.github.caocaochan.hanstat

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
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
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
        LanState.Scan -> SyncHomeScreen(model) { preview = true }
        LanState.Connecting -> PreviewPanel {
            CircularProgressIndicator()
            Text("Connecting to desktop…")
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
            CircularProgressIndicator()
            Text(state.message)
            TextButton(onClick = model::reset) { Text("Cancel") }
        }
        is LanState.Finished -> SyncFinishedScreen(state, onDone = model::reset)
        is LanState.Failed -> PreviewPanel {
            SectionHeading("Sync interrupted")
            OperationStatus(state.message, failed = true)
            Button(onClick = model::reset) { Text("Back to Sync") }
        }
    }
}

@Composable
private fun SyncHomeScreen(
    model: LanSyncModel,
    onPreview: () -> Unit,
) {
    val p = LocalYedu.current
    val appDark = p.dark
    val paired = model.pairedDesktops
    val discovered = model.discoveredDesktops
    val conflicts = model.pendingConflicts
    val notice = model.notice
    var forgetTarget by remember { mutableStateOf<PairedDesktop?>(null) }

    forgetTarget?.let { target ->
        AlertDialog(
            onDismissRequest = { forgetTarget = null },
            title = { Text("Forget ${target.desktopName}?") },
            text = {
                Text("Automatic sync with this computer will stop. Your local books and reading history stay untouched, and you can pair again anytime.")
            },
            confirmButton = {
                Button(onClick = {
                    model.forgetDesktop(target)
                    forgetTarget = null
                }) { Text("Forget") }
            },
            dismissButton = {
                TextButton(onClick = { forgetTarget = null }) { Text("Cancel") }
            },
        )
    }

    LazyColumn(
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
                SectionHeading("Reading position conflicts")
            }
            items(conflicts, key = { "conflict/${it.bookId}" }) { conflict ->
                ConflictCard(
                    conflict = conflict,
                    onKeepPhone = { model.resolveConflict(conflict.bookId, useDesktop = false) },
                    onUseDesktop = { model.resolveConflict(conflict.bookId, useDesktop = true) },
                )
            }
        }

        if (paired.isNotEmpty()) {
            item(key = "paired-heading") {
                SectionHeading("Paired computers")
            }
            items(paired, key = { "peer/${it.desktopId}" }) { desktop ->
                val live = discovered[desktop.desktopId]
                val syncing = desktop.desktopId in model.syncingDesktopIds
                PairedDesktopCard(
                    desktop = desktop,
                    online = live != null,
                    syncing = syncing,
                    status = model.peerStatus[desktop.desktopId],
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
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PairedDesktopCard(
    desktop: PairedDesktop,
    online: Boolean,
    syncing: Boolean,
    status: String?,
    error: String?,
    onSyncNow: () -> Unit,
    onToggleAuto: (Boolean) -> Unit,
    onUpdatePrefs: ((LanPeerSyncPrefs) -> LanPeerSyncPrefs) -> Unit,
    onForget: () -> Unit,
) {
    val p = LocalYedu.current
    var showOptions by rememberSaveable(desktop.desktopId) { mutableStateOf(false) }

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
                val subtitle = buildString {
                    if (desktop.lastSyncMs > 0L) {
                        append("Last synced ")
                        append(formatRelativeSyncAge(desktop.lastSyncMs))
                    } else {
                        append("Paired")
                    }
                    if (!status.isNullOrBlank()) {
                        append(" · ")
                        append(status)
                    }
                }
                Text(subtitle, style = MaterialTheme.typography.bodySmall, color = p.muted)
            }
            Spacer(Modifier.width(8.dp))
            StatusBadge(
                label = if (online) "On Wi-Fi" else "Offline",
                active = online,
            )
        }

        if (!error.isNullOrBlank()) {
            OperationStatus(error, failed = true)
        }

        Row(
            Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Button(
                onClick = onSyncNow,
                enabled = !syncing,
                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp),
            ) {
                if (syncing) {
                    CircularProgressIndicator(
                        modifier = Modifier.size(16.dp),
                        strokeWidth = 2.dp,
                        color = MaterialTheme.colorScheme.onPrimary,
                    )
                    Spacer(Modifier.width(8.dp))
                    Text("Syncing…")
                } else {
                    Text("Sync now")
                }
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Auto-sync", style = MaterialTheme.typography.bodySmall, color = p.muted)
                Spacer(Modifier.width(8.dp))
                Switch(checked = desktop.autoSync, onCheckedChange = onToggleAuto)
            }
        }

        HorizontalDivider(color = p.border.copy(alpha = 0.45f))

        Row(
            Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            TextButton(
                onClick = { showOptions = !showOptions },
                contentPadding = PaddingValues(horizontal = 4.dp, vertical = 2.dp),
            ) {
                Text(if (showOptions) "Hide sync options" else "Sync options")
            }
            TextButton(
                onClick = onForget,
                contentPadding = PaddingValues(horizontal = 4.dp, vertical = 2.dp),
            ) {
                Text("Forget", color = p.muted)
            }
        }

        if (showOptions) {
            val prefs = desktop.prefs
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Reading", style = MaterialTheme.typography.labelMedium, color = p.muted)
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    SyncOptionChip("Positions", prefs.places) { onUpdatePrefs { it.copy(places = !it.places) } }
                    SyncOptionChip("Sessions", prefs.sessions) { onUpdatePrefs { it.copy(sessions = !it.sessions) } }
                    SyncOptionChip("Saved notes", prefs.savedItems) { onUpdatePrefs { it.copy(savedItems = !it.savedItems) } }
                    SyncOptionChip("Shelf metadata", prefs.shelf) { onUpdatePrefs { it.copy(shelf = !it.shelf) } }
                    SyncOptionChip("Hidden recent", prefs.hiddenRecent) { onUpdatePrefs { it.copy(hiddenRecent = !it.hiddenRecent) } }
                    SyncOptionChip("Catalogues", prefs.catalogues) { onUpdatePrefs { it.copy(catalogues = !it.catalogues) } }
                }

                Text("Study & settings", style = MaterialTheme.typography.labelMedium, color = p.muted)
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    SyncOptionChip("Vocabulary", prefs.vocabulary) { onUpdatePrefs { it.copy(vocabulary = !it.vocabulary) } }
                    SyncOptionChip("Saved words", prefs.savedWords) { onUpdatePrefs { it.copy(savedWords = !it.savedWords) } }
                    SyncOptionChip("Reading plan", prefs.readingPlan) { onUpdatePrefs { it.copy(readingPlan = !it.readingPlan) } }
                    SyncOptionChip("Analysis overrides", prefs.analysisOverrides) { onUpdatePrefs { it.copy(analysisOverrides = !it.analysisOverrides) } }
                    SyncOptionChip("Languages", prefs.studiedLanguages) { onUpdatePrefs { it.copy(studiedLanguages = !it.studiedLanguages) } }
                    SyncOptionChip("Reader layout", prefs.direction || prefs.typography) {
                        onUpdatePrefs {
                            val next = !(it.direction || it.typography)
                            it.copy(direction = next, typography = next)
                        }
                    }
                    SyncOptionChip("Reader prefs", prefs.readerPrefs) { onUpdatePrefs { it.copy(readerPrefs = !it.readerPrefs) } }
                    SyncOptionChip("Dictionary order", prefs.dictOrder) { onUpdatePrefs { it.copy(dictOrder = !it.dictOrder) } }
                    SyncOptionChip("Dict enabled", prefs.dictEnabled) { onUpdatePrefs { it.copy(dictEnabled = !it.dictEnabled) } }
                    SyncOptionChip("Popup settings", prefs.popupSettings) { onUpdatePrefs { it.copy(popupSettings = !it.popupSettings) } }
                    SyncOptionChip("Anki config", prefs.ankiSettings) { onUpdatePrefs { it.copy(ankiSettings = !it.ankiSettings) } }
                    SyncOptionChip("Goals & timer", prefs.tracker) { onUpdatePrefs { it.copy(tracker = !it.tracker) } }
                    listOf(1 to "Progress goals", 2 to "Reading history", 4 to "Word history", 8 to "Anki history").forEach { (bit, title) ->
                        SyncOptionChip(title, (prefs.progress and bit) != 0) { onUpdatePrefs { it.copy(progress = it.progress xor bit) } }
                    }
                    Text("History can be large and reveal reading positions, lookups or Anki words. Reading needs Sessions. Word history needs Sessions, Vocabulary and Saved words. Anki history needs Vocabulary.", style = MaterialTheme.typography.bodySmall)
                    SyncOptionChip("Goal history", prefs.goalHistory) { onUpdatePrefs { it.copy(goalHistory = !it.goalHistory) } }
                    SyncOptionChip("Reading speeds", prefs.readingSpeeds) { onUpdatePrefs { it.copy(readingSpeeds = !it.readingSpeeds) } }
                    SyncOptionChip("Custom columns", prefs.customColumns) { onUpdatePrefs { it.copy(customColumns = !it.customColumns) } }
                    SyncOptionChip("Skip hapax", prefs.skipHapax) { onUpdatePrefs { it.copy(skipHapax = !it.skipHapax) } }
                    SyncOptionChip("TTS prefs", prefs.ttsPrefs) { onUpdatePrefs { it.copy(ttsPrefs = !it.ttsPrefs) } }
                    SyncOptionChip("Style ratings", prefs.bookStyleRatings) { onUpdatePrefs { it.copy(bookStyleRatings = !it.bookStyleRatings) } }
                    SyncOptionChip("User dict", prefs.userDictOverrides) { onUpdatePrefs { it.copy(userDictOverrides = !it.userDictOverrides) } }
                    SyncOptionChip("LastingTales", prefs.lastingtales) { onUpdatePrefs { it.copy(lastingtales = !it.lastingtales) } }
                    if (!BuildConfig.EREADER_BUILD) {
                        SyncOptionChip("Reader theme", prefs.theme) { onUpdatePrefs { it.copy(theme = !it.theme) } }
                        SyncOptionChip("Custom themes", prefs.customThemes) { onUpdatePrefs { it.copy(customThemes = !it.customThemes) } }
                    }
                }

                Text("Optional (opt-in)", style = MaterialTheme.typography.labelMedium, color = p.muted)
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    SyncOptionChip("Layout across devices", prefs.syncLayoutAcrossFormFactors) {
                        onUpdatePrefs { it.copy(syncLayoutAcrossFormFactors = !it.syncLayoutAcrossFormFactors) }
                    }
                    if (!BuildConfig.EREADER_BUILD) {
                        SyncOptionChip("App theme", prefs.appAppearance) { onUpdatePrefs { it.copy(appAppearance = !it.appAppearance) } }
                    }
                    SyncOptionChip("Mascot & sound", prefs.mascotSound) { onUpdatePrefs { it.copy(mascotSound = !it.mascotSound) } }
                    SyncOptionChip("Column layout", prefs.columnLayout) { onUpdatePrefs { it.copy(columnLayout = !it.columnLayout) } }
                    SyncOptionChip("Shortcuts", prefs.shortcuts) { onUpdatePrefs { it.copy(shortcuts = !it.shortcuts) } }
                    SyncOptionChip("Custom fonts", prefs.customFonts) { onUpdatePrefs { it.copy(customFonts = !it.customFonts) } }
                    SyncOptionChip("VN backgrounds", prefs.vnBackgrounds) { onUpdatePrefs { it.copy(vnBackgrounds = !it.vnBackgrounds) } }
                    SyncOptionChip("Dict bundles", prefs.dictBundles) { onUpdatePrefs { it.copy(dictBundles = !it.dictBundles) } }
                }

                Text("Files & audio", style = MaterialTheme.typography.labelMedium, color = p.muted)
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    SyncOptionChip("Book files", prefs.bookFiles) {
                        onUpdatePrefs { it.copy(bookFiles = !it.bookFiles) }
                    }
                    SyncOptionChip("Book audio", prefs.audio) {
                        onUpdatePrefs { it.copy(audio = !it.audio) }
                    }
                }
            }
        }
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
            .border(1.dp, p.yellow.copy(alpha = 0.65f), shape)
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text(
            conflict.bookTitle,
            style = MaterialTheme.typography.titleSmall,
            fontWeight = FontWeight.SemiBold,
        )
        Text(
            "Both devices moved · Phone Ch ${conflict.phoneChapter} · ${conflict.desktopName} Ch ${conflict.desktopChapter}",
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
                Text("Keep phone")
            }
            Button(onClick = onUseDesktop, modifier = Modifier.weight(1f)) {
                Text("Use desktop")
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
            cameraMessage = "Camera access was denied. Allow it in Android Settings or enter the 3-word pairing code."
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
            ipHintMessage = "Desktop not found automatically on Wi-Fi. Enter the IP address shown next to the pairing code on desktop."
            return
        }
        onManualConnect(trimmedCode, manualHost.trim().ifEmpty { null }, chosenDesktop)
    }

    SyncCard {
        Text(
            if (compact) "Pair another computer" else "Pair with desktop",
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
        )
        Text(
            when {
                !hasCamera ->
                    "Open Sync → Android LAN on desktop, then type the 3-word pairing code below. Future changes sync automatically whenever both apps are open on the same Wi-Fi."
                compact ->
                    "Scan the QR code from desktop Sync → Android LAN, or enter the 3-word pairing code to add another computer."
                else ->
                    "Open Sync → Android LAN on desktop, then scan the QR code or enter the 3-word pairing code. Future changes sync automatically whenever both apps are open on the same Wi-Fi."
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
                                "Choose desktop on Wi-Fi",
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
                            "Looking for desktop on Wi-Fi…",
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
                label = { Text("3-word pairing code") },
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
                    label = { Text("Desktop IP address") },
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
                        Text(if (showIpField) "Hide IP" else "Enter IP")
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
    onConfirm: (List<LanChoice>, List<LanChoice>, LanSettingsChoice, LanSettingsChoice, Boolean, Boolean, Boolean, Boolean, LanPeerSyncPrefs?) -> Unit,
    onCancel: () -> Unit,
) {
    val p = LocalYedu.current
    val appDark = p.dark
    val remote = review.offers
    val remoteSettings = review.settings
    val installedIds = remember(local) { local.mapTo(hashSetOf()) { it.id } }
    val remoteById = remember(remote) { remote.associateBy { it.id } }

    // Smart default category switches (everything enabled by default so devices stay completely in sync).
    var rememberDesktop by rememberSaveable(review.grant) { mutableStateOf(review.grant != null) }
    var syncPlaces by rememberSaveable { mutableStateOf(true) }
    var syncSessions by rememberSaveable { mutableStateOf(review.sessions.isNotEmpty() || review.localSessionsCount > 0) }
    var syncSavedNotes by rememberSaveable { mutableStateOf(true) }
    var syncShelf by rememberSaveable { mutableStateOf(true) }
    var syncVocab by rememberSaveable { mutableStateOf(true) }
    var syncLayout by rememberSaveable { mutableStateOf(remoteSettings.direction != null || remoteSettings.typography != null) }
    var syncDicts by rememberSaveable { mutableStateOf(remoteSettings.dictionaries != null) }
    var syncTracker by rememberSaveable { mutableStateOf(remoteSettings.tracker != null) }
    var syncColumns by rememberSaveable { mutableStateOf(true) }
    var syncTheme by rememberSaveable { mutableStateOf(!BuildConfig.EREADER_BUILD && remoteSettings.theme != null) }
    var syncAudio by rememberSaveable { mutableStateOf(true) }
    var syncLastingTales by rememberSaveable { mutableStateOf(true) }

    // File transfers: default to syncing ALL missing books in both directions!
    var downloadFiles by remember(remote, installedIds) {
        mutableStateOf(
            remote.filter { it.bytes != null && it.id !in installedIds }
                .mapTo(linkedSetOf()) { it.id } as Set<String>,
        )
    }
    var uploadFiles by remember(local, remoteById) {
        mutableStateOf(
            local.filter { remoteById[it.id]?.bytes == null }
                .mapTo(linkedSetOf()) { it.id } as Set<String>,
        )
    }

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
            val place = syncPlaces && hasBook && offer.place != null && when (comparison) {
                LanPlaceChange.Apply, LanPlaceChange.Same -> true
                LanPlaceChange.Conflict -> useDesktopOnConflict[offer.id] == true
                LanPlaceChange.Older, null -> false
            }
            val shelf = syncShelf && hasBook && offer.shelf != null
            val options = syncShelf && hasBook && offer.options != null
            val savedItems = syncSavedNotes && !offer.savedItems.isNullOrEmpty()
            val dlAudio = if (syncAudio && hasBook && offer.audioFiles.isNotEmpty()) {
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
            val sendPlace = syncPlaces && localPos != null && dl?.place != true && when (comparison) {
                null, LanPlaceChange.Older -> true
                LanPlaceChange.Conflict -> useDesktopOnConflict[book.id] == false
                LanPlaceChange.Apply, LanPlaceChange.Same -> false
            }
            val sendShelf = syncShelf && dl?.shelf != true
            val sendOptions = syncShelf && dl?.options != true && book.options != ImportOptions()
            val sendSaved = syncSavedNotes && (review.localSavedCounts[book.id] ?: 0) > 0
            val ulAudio = if (syncAudio) {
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
        direction = syncLayout && remoteSettings.direction != null,
        typography = syncLayout && remoteSettings.typography != null,
        theme = syncTheme && remoteSettings.theme != null,
        dictOrder = syncDicts && remoteSettings.dictionaries != null,
        dictEnabled = syncDicts && remoteSettings.dictionaries != null,
        vocabulary = syncVocab && remoteSettings.vocabulary != null,
        tracker = syncTracker && remoteSettings.tracker != null,
        customColumns = syncColumns && remoteSettings.customColumns != null,
        skipHapax = syncVocab && remoteSettings.skipHapax != null,
        lastingtales = syncLastingTales && remoteSettings.lastingtales != null,
        studiedLanguages = syncVocab && !remoteSettings.studiedLanguages.isNullOrEmpty(),
    )
    val outgoingSettings = LanSettingsChoice(
        vocabulary = syncVocab,
        customColumns = syncColumns,
        lastingtales = syncLastingTales,
        studiedLanguages = syncVocab,
    )
    val dlSessions = syncSessions && review.sessions.isNotEmpty()
    val ulSessions = syncSessions && review.localSessionsCount > 0
    val hasSelection = downloads.isNotEmpty() || uploads.isNotEmpty() ||
        incomingSettings.any || outgoingSettings.any || dlSessions || ulSessions

    Column {
        LazyColumn(
            Modifier.weight(1f).fillMaxWidth(),
            contentPadding = PaddingValues(horizontal = 20.dp, vertical = 14.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            // 1. Clean Summary Card
            item(key = "summary") {
                SyncCard {
                    Text(
                        review.grant?.desktopName ?: "Desktop sync",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                    )
                    val summaryBits = buildList {
                        val fileCount = downloadFiles.size + uploadFiles.size
                        if (fileCount > 0) add("$fileCount ${if (fileCount == 1) "book file" else "book files"}")
                        val placeCount = downloads.count { it.place } + uploads.count { it.place }
                        if (placeCount > 0) add("$placeCount ${if (placeCount == 1) "position" else "positions"}")
                        if (dlSessions || ulSessions) add("reading sessions")
                        if (syncVocab) add("vocabulary")
                        if (incomingSettings.count > 0) add("settings")
                    }
                    Text(
                        if (summaryBits.isEmpty()) "Select at least one category or book below."
                        else "Ready to sync: " + summaryBits.joinToString(" · "),
                        style = MaterialTheme.typography.bodySmall,
                        color = p.muted,
                    )
                    if (review.grant != null) {
                        HorizontalDivider(color = p.border.copy(alpha = 0.45f))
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
                            Switch(checked = rememberDesktop, onCheckedChange = { rememberDesktop = it })
                        }
                    }
                }
            }

            // 2. Prominent Conflict Resolution (only when conflicts exist)
            if (conflictOffers.isNotEmpty()) {
                item(key = "conflicts-header") {
                    SectionHeading("Resolve reading conflicts (${conflictOffers.size})")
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
                            .border(1.dp, p.yellow.copy(alpha = 0.65f), shape)
                            .padding(14.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Text(offer.title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                        Text(
                            "Phone Ch ${(localPos?.position?.spine ?: 0u) + 1u} · Desktop Ch ${(offer.place?.position?.spine ?: 0u) + 1u}",
                            style = MaterialTheme.typography.bodySmall,
                            color = p.muted,
                        )
                        offer.place?.passage?.excerpt?.takeIf(String::isNotBlank)?.let {
                            Text("“${it.take(80)}”", style = MaterialTheme.typography.bodySmall, color = p.muted)
                        }
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            SyncOptionChip("Keep phone", pickDesktop == false) {
                                useDesktopOnConflict = useDesktopOnConflict + (offer.id to false)
                            }
                            SyncOptionChip("Use desktop", pickDesktop == true) {
                                useDesktopOnConflict = useDesktopOnConflict + (offer.id to true)
                            }
                        }
                    }
                }
            }

            // 3. Compact Grouped Categories
            item(key = "categories") {
                SyncCard {
                    Text("What to sync", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        SyncOptionChip("Positions", syncPlaces) { syncPlaces = !syncPlaces }
                        if (review.sessions.isNotEmpty() || review.localSessionsCount > 0) {
                            SyncOptionChip("Sessions", syncSessions) { syncSessions = !syncSessions }
                        }
                        SyncOptionChip("Saved notes", syncSavedNotes) { syncSavedNotes = !syncSavedNotes }
                        SyncOptionChip("Shelf info", syncShelf) { syncShelf = !syncShelf }
                        SyncOptionChip("Vocabulary", syncVocab) { syncVocab = !syncVocab }
                        if (remoteSettings.direction != null || remoteSettings.typography != null) {
                            SyncOptionChip("Reader layout", syncLayout) { syncLayout = !syncLayout }
                        }
                        if (remoteSettings.dictionaries != null) {
                            SyncOptionChip("Dictionary order", syncDicts) { syncDicts = !syncDicts }
                        }
                        if (remoteSettings.tracker != null) {
                            SyncOptionChip("Goals & timer", syncTracker) { syncTracker = !syncTracker }
                        }
                        SyncOptionChip("Custom columns", syncColumns) { syncColumns = !syncColumns }
                        SyncOptionChip("Book audio", syncAudio) { syncAudio = !syncAudio }
                        SyncOptionChip("LastingTales", syncLastingTales) { syncLastingTales = !syncLastingTales }
                        if (!BuildConfig.EREADER_BUILD && remoteSettings.theme != null) {
                            SyncOptionChip("Reader theme", syncTheme) { syncTheme = !syncTheme }
                        }
                    }
                }
            }

            // 4. Collapsible Book File Picker (compact 1-line rows)
            if (downloadableBooks.isNotEmpty() || uploadableBooks.isNotEmpty()) {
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
                                    "${downloadFiles.size} from desktop · ${uploadFiles.size} from phone",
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
                                    Text("From desktop (${filteredDownloads.size})", style = MaterialTheme.typography.labelMedium, color = p.muted)
                                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        TextButton(
                                            onClick = { downloadFiles = downloadFiles + filteredDownloads.map { it.id } },
                                            contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp),
                                        ) { Text("All") }
                                        TextButton(
                                            onClick = { downloadFiles = downloadFiles - filteredDownloads.mapTo(hashSetOf()) { it.id } },
                                            contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp),
                                        ) { Text("None") }
                                    }
                                }
                                for (offer in filteredDownloads) {
                                    CompactBookPickRow(
                                        title = offer.title,
                                        meta = "${offer.format.extension.uppercase()} · ${formatFileSize(offer.bytes ?: 0L)}",
                                        checked = offer.id in downloadFiles,
                                        onToggle = { checked ->
                                            downloadFiles = if (checked) downloadFiles + offer.id else downloadFiles - offer.id
                                        },
                                    )
                                }
                            }

                            if (filteredUploads.isNotEmpty()) {
                                if (filteredDownloads.isNotEmpty()) HorizontalDivider(color = p.border.copy(alpha = 0.45f))
                                Row(
                                    Modifier.fillMaxWidth(),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                ) {
                                    Text("Send from phone (${filteredUploads.size})", style = MaterialTheme.typography.labelMedium, color = p.muted)
                                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        TextButton(
                                            onClick = { uploadFiles = uploadFiles + filteredUploads.map { it.id } },
                                            contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp),
                                        ) { Text("All") }
                                        TextButton(
                                            onClick = { uploadFiles = uploadFiles - filteredUploads.mapTo(hashSetOf()) { it.id } },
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
                                            uploadFiles = if (checked) uploadFiles + book.id else uploadFiles - book.id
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
        HorizontalDivider(color = p.border.copy(alpha = 0.5f))
        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 20.dp, vertical = 12.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TextButton(onClick = onCancel) { Text("Cancel") }
            Button(
                enabled = hasSelection && uploads.size <= MaxLanBooks,
                onClick = {
                    val hasSessionsOption = review.sessions.isNotEmpty() || review.localSessionsCount > 0
                    val chosenPeerPrefs = LanPeerSyncPrefs(
                        bookFiles = (downloadableBooks.isEmpty() && uploadableBooks.isEmpty()) ||
                            downloadFiles.isNotEmpty() || uploadFiles.isNotEmpty(),
                        audio = syncAudio,
                        places = syncPlaces,
                        shelf = syncShelf,
                        savedItems = syncSavedNotes,
                        sessions = if (hasSessionsOption) syncSessions else true,
                        vocabulary = syncVocab,
                        direction = syncLayout || remoteSettings.direction == null,
                        typography = syncLayout || remoteSettings.typography == null,
                        theme = !BuildConfig.EREADER_BUILD && (syncTheme || remoteSettings.theme == null),
                        dictOrder = syncDicts || remoteSettings.dictionaries == null,
                        dictEnabled = syncDicts || remoteSettings.dictionaries == null,
                        tracker = syncTracker || remoteSettings.tracker == null,
                        customColumns = syncColumns,
                        skipHapax = syncVocab || remoteSettings.skipHapax == null,
                        lastingtales = syncLastingTales,
                        studiedLanguages = syncVocab || remoteSettings.studiedLanguages == null,
                    )
                    onConfirm(
                        downloads, uploads, incomingSettings, outgoingSettings,
                        dlSessions, ulSessions, appDark, rememberDesktop, chosenPeerPrefs,
                    )
                },
            ) { Text("Review on desktop") }
        }
    }
}

@Composable
private fun SyncFinishedScreen(
    state: LanState.Finished,
    onDone: () -> Unit,
) {
    val p = LocalYedu.current
    LazyColumn(
        Modifier.fillMaxWidth(),
        contentPadding = PaddingValues(horizontal = 20.dp, vertical = 18.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            SyncCard {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Symbol(Glyph.Check, p.teal, 28)
                    Column {
                        Text(
                            "Sync finished",
                            style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.SemiBold,
                        )
                        if (state.pairedPersistently) {
                            Text(
                                "${state.desktopName ?: "Desktop"} remembered — changes will sync automatically when both apps are open on Wi-Fi.",
                                style = MaterialTheme.typography.bodySmall,
                                color = p.muted,
                            )
                        }
                    }
                }
                HorizontalDivider(color = p.border.copy(alpha = 0.45f))
                val summary = summarizeReceipts(state.phone, state.desktop)
                Text(summary, style = MaterialTheme.typography.bodyMedium)
                val details = buildList {
                    if (state.phone.stored.isNotEmpty()) add("Received ${state.phone.stored.size} book file(s)")
                    if (state.desktop.stored.isNotEmpty()) add("Sent ${state.desktop.stored.size} book file(s)")
                    val audioCount = state.phone.audioFiles + state.desktop.audioFiles
                    if (audioCount > 0) add("Synced $audioCount audio file(s)")
                    if (state.phone.places.isNotEmpty() || state.desktop.places.isNotEmpty()) {
                        add("Updated ${state.phone.places.size + state.desktop.places.size} reading position(s)")
                    }
                    val sessionsCount = state.phone.sessions + state.desktop.sessions
                    if (sessionsCount > 0) add("Merged $sessionsCount reading session(s)")
                    val savedCount = state.phone.savedItems.size + state.desktop.savedItems.size
                    if (savedCount > 0) add("Synced notes for $savedCount book(s)")
                    val settingsCount = state.phone.settings.count + state.desktop.settings.count
                    if (settingsCount > 0) add("Synced $settingsCount settings group(s)")
                }
                for (line in details) {
                    Text("• $line", style = MaterialTheme.typography.bodySmall, color = p.muted)
                }
                (state.phone.errors + state.desktop.errors).take(10).forEach {
                    OperationStatus(it, failed = true)
                }
                Spacer(Modifier.height(4.dp))
                Button(onClick = onDone, modifier = Modifier.fillMaxWidth()) { Text("Done") }
            }
        }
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
            .border(1.dp, p.border.copy(alpha = 0.6f), shape)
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
            .background(bg)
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
                    Glyph.Check,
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
            borderColor = p.border.copy(alpha = 0.7f),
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

private fun formatRelativeSyncAge(timestampMs: Long): String {
    val secs = ((System.currentTimeMillis() - timestampMs) / 1000L).coerceAtLeast(0L)
    return when {
        secs < 45L -> "just now"
        secs < 3600L -> "${secs / 60L}m ago"
        secs < 86_400L -> "${secs / 3600L}h ago"
        else -> "${secs / 86_400L}d ago"
    }
}

private fun formatFileSize(bytes: Long): String = when {
    bytes >= 1024L * 1024L -> String.format(java.util.Locale.US, "%.1f MB", bytes / (1024.0 * 1024.0))
    bytes >= 1024L -> "${bytes / 1024L} KB"
    else -> "$bytes B"
}
