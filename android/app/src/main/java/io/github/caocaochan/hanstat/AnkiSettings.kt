package io.github.caocaochan.hanstat

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

@Composable
internal fun AnkiIcon(
    size: Dp,
    tint: Color,
    modifier: Modifier = Modifier,
) {
    Image(
        painter = painterResource(R.drawable.anki_icon),
        contentDescription = null,
        colorFilter = ColorFilter.tint(tint),
        contentScale = ContentScale.Fit,
        modifier = modifier.size(size),
    )
}

/** Settings → Anki: AnkiDroid connection, card status sync, counted decks/note types and card templates. */
@Composable
internal fun AnkiSettingsScreen(
    offlineLibrary: OfflineLibraryModel,
    activeLangCodes: Set<String> = emptySet(),
) {
    val p = LocalYedu.current
    val anki = offlineLibrary.anki
    val ankiPermissionLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        offlineLibrary.refreshAnkiConnection()
    }
    LaunchedEffect(Unit) {
        offlineLibrary.refreshAnkiConnection()
    }

    Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
        if (offlineLibrary.ankiWaiting.isNotEmpty()) {
            AnkiWaitingCards(offlineLibrary.ankiWaiting, offlineLibrary::refreshAnkiConnection, offlineLibrary::deleteWaitingAnkiCard)
        }
        val syncedSum = anki.syncedKnown.summary
        if (syncedSum.totalCount > 0) {
            val cardShape = RoundedCornerShape(16.dp)
            SectionHeading("Synced Anki words")
            if (anki.connection != AnkiConnectionState.Ready) {
                AnalysisCheckRow(
                    "Count synced Anki words as known",
                    "Use Anki word statuses synced from another device for book coverage and reader highlights",
                    anki.config.enabled,
                ) { on -> offlineLibrary.updateAnkiConfig { it.copy(enabled = on) } }
            }
            Column(
                Modifier
                    .fillMaxWidth()
                    .clip(cardShape)
                    .background(p.mantle)
                    .border(1.dp, p.border.soft(0.6f), cardShape)
                    .padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                val via = syncedSum.sourceName.takeIf { it.isNotBlank() }?.let { " from $it" }.orEmpty()
                Text(
                    "Synced$via across ${syncedSum.langCount} ${if (syncedSum.langCount == 1) "language" else "languages"}",
                    color = p.muted,
                    style = MaterialTheme.typography.bodySmall,
                )
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Metric(formatCount(syncedSum.matureCount), "Mature", Modifier.weight(1f), p.green)
                    Metric(formatCount(syncedSum.youngCount), "Young", Modifier.weight(1f), p.tealText)
                    Metric(formatCount(syncedSum.learningCount), "Learning", Modifier.weight(1f), p.yellow)
                    Metric(formatCount(syncedSum.newCount), "New", Modifier.weight(1f), p.accentText)
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    var clearing by remember { mutableStateOf(false) }
                    TextButton(onClick = { clearing = true }) { Text("Clear synced") }
                    if (clearing) {
                        AlertDialog(
                            onDismissRequest = { clearing = false },
                            title = { Text("Clear synced Anki words?") },
                            text = {
                                Text("Words from the Anki collections of your other devices no longer count here, until Anki is read there again.")
                            },
                            confirmButton = {
                                TextButton(onClick = {
                                    clearing = false
                                    offlineLibrary.clearSyncedAnkiKnown()
                                }) { Text("Clear", color = p.red) }
                            },
                            dismissButton = { TextButton(onClick = { clearing = false }) { Text("Cancel") } },
                        )
                    }
                }
            }
        }
        SectionHeading("AnkiDroid")
        when (anki.connection) {
            AnkiConnectionState.Unavailable -> {
                OperationStatus("AnkiDroid not detected", failed = true)
                Text(
                    "Install AnkiDroid and open its collection once to sync card maturity and create cards while reading.",
                    color = p.muted,
                )
                Button(onClick = offlineLibrary::refreshAnkiConnection) { Text("Check again") }
            }
            AnkiConnectionState.PermissionNeeded -> {
                OperationStatus("Permission required", failed = false)
                Text(
                    "Allow 夜读 to access AnkiDroid decks, note types, and card review statuses.",
                    color = p.muted,
                )
                Button(onClick = { ankiPermissionLauncher.launch(ANKI_READ_WRITE_PERMISSION) }) {
                    Text("Grant AnkiDroid access")
                }
            }
            AnkiConnectionState.NotAnswering -> AnkiNotAnswering(offlineLibrary::refreshAnkiConnection)
            AnkiConnectionState.Ready -> {
                val cardShape = RoundedCornerShape(16.dp)
                AnalysisCheckRow(
                    "Enable AnkiDroid integration",
                    "Count AnkiDroid review statuses toward known words and enable + card creation in the dictionary popup",
                    anki.config.enabled,
                ) { on -> offlineLibrary.updateAnkiConfig { it.copy(enabled = on) } }
                Column(
                    Modifier
                        .fillMaxWidth()
                        .clip(cardShape)
                        .background(p.mantle)
                        .border(1.dp, p.border.soft(0.6f), cardShape)
                        .padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    OperationStatus("Connected to AnkiDroid", failed = false)
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        Metric(formatCount(anki.snapshot.count { it.matureWords }), "Mature", Modifier.weight(1f), p.green)
                        Metric(formatCount(anki.snapshot.count { it.youngWords }), "Young", Modifier.weight(1f), p.tealText)
                        Metric(formatCount(anki.snapshot.count { it.learningWords }), "Learning", Modifier.weight(1f), p.yellow)
                        Metric(formatCount(anki.snapshot.count { it.newWords }), "New", Modifier.weight(1f), p.accentText)
                    }
                    anki.statusMessage?.let { Text(it, color = p.tealText, style = MaterialTheme.typography.bodySmall) }
                    anki.error?.let { Text(it, color = p.red, style = MaterialTheme.typography.bodySmall) }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        Button(
                            enabled = !anki.syncing,
                            onClick = offlineLibrary::syncAnkiStatuses,
                        ) {
                            Symbol(Glyph.Sync, if (!anki.syncing) p.onAccent else p.muted, 16)
                            Spacer(Modifier.width(6.dp))
                            Text(if (anki.syncing) "Syncing…" else "Sync card statuses")
                        }
                        if (anki.snapshot.totalCount > 0) {
                            TextButton(onClick = offlineLibrary::clearAnkiCache) { Text("Clear cache") }
                        }
                    }
                }

                AnkiSourcesAndDestination(anki, offlineLibrary, activeLangCodes)
            }
        }
    }
}

/**
 * Settings → Anki, once connected: which decks and note types count as vocabulary (desktop
 * `anki::Settings.sources`) and where new cards go, both per language: card
 * destinations with Yomitan field templates (desktop `src/reader/anki.rs::CardSettings`).
 */
@Composable
internal fun AnkiSourcesAndDestination(
    anki: AnkiDroidState,
    offlineLibrary: OfflineLibraryModel,
    activeLangCodes: Set<String> = emptySet(),
) {
    val p = LocalYedu.current
    var pickDecks by remember { mutableStateOf(false) }
    var pickTypes by remember { mutableStateOf(false) }
    val config = anki.config
    val configuredAnkiLangs = remember(config) {
        BookLanguage.languageGroups
            .filter { lang ->
                val s = config.source(lang.dictCode)
                s.decks.isNotEmpty() || s.noteTypes.isNotEmpty() || !config.profile(lang).isEmpty
            }
            .map { it.dictCode }
    }
    val ankiVisibleCodes = remember(activeLangCodes, offlineLibrary.studiedLanguages, offlineLibrary.books, configuredAnkiLangs) {
        visibleLanguageCodes(
            studiedLanguages = offlineLibrary.studiedLanguages,
            extraExistingCodes = buildList {
                addAll(activeLangCodes)
                addAll(offlineLibrary.books.map { it.language.dictCode })
                addAll(configuredAnkiLangs)
            },
        )
    }
    val ankiVisibleSet = remember(ankiVisibleCodes) { linkedSetOf<String>().apply { addAll(ankiVisibleCodes) } }
    val defaultAnkiLang = ankiVisibleCodes.firstOrNull() ?: "zh"
    var editingLang by rememberSaveable { mutableStateOf(defaultAnkiLang) }
    val effectiveEditingLang = if (editingLang in ankiVisibleSet) editingLang else defaultAnkiLang
    val editingBookLang = when (effectiveEditingLang) {
        "ko" -> BookLanguage.Korean
        "ja" -> BookLanguage.Japanese
        "en" -> BookLanguage.English
        "de" -> BookLanguage.German
        "fr" -> BookLanguage.French
        "es" -> BookLanguage.Spanish
        "id" -> BookLanguage.Indonesian
        else -> BookLanguage.Simplified
    }
    var markerTargetField by remember { mutableStateOf<String?>(null) }
    var showMarkerRef by rememberSaveable { mutableStateOf(false) }
    var pickDestDeck by rememberSaveable { mutableStateOf(false) }
    var pickDestModel by rememberSaveable { mutableStateOf(false) }
    var pickerQuery by remember { mutableStateOf("") }
    val source = config.source(effectiveEditingLang)
    val langName = editingBookLang.groupLabel

    SectionHeading("All languages")
    AnalysisCheckRow(
        "Include suspended cards",
        "Count suspended cards alongside active ones when syncing statuses",
        config.includeSuspended,
    ) { on -> offlineLibrary.updateAnkiConfig { it.copy(includeSuspended = on) } }
    AnalysisCheckRow(
        "Judge maturity by FSRS stability",
        "Use FSRS stability (prop:s) instead of 21-day interval",
        config.matureByStability,
    ) { on -> offlineLibrary.updateAnkiConfig { it.copy(matureByStability = on) } }
    if (config.matureByStability) {
        val dayChoices = listOf(14, 21, 30, 60, 90)
        AnalysisChoices(
            "Mature stability (days)",
            dayChoices.map { "$it d" },
            "${config.matureStabilityDays} d",
        ) { chosen ->
            val days = chosen.removeSuffix(" d").toIntOrNull() ?: 21
            offlineLibrary.updateAnkiConfig { it.copy(matureStabilityDays = days) }
        }
    }

    YeduLanguageDropdown(
        label = "Language",
        selected = editingBookLang,
        onSelect = { editingLang = it.dictCode },
        activeLangCodes = ankiVisibleSet,
    )

    SectionHeading("Words to count")
    Text(
        "Card statuses for highlights, coverage and the popup come from these notes. Each language has its own decks and note types. A deck includes its subdecks. Sync again after a change.",
        color = p.muted,
        style = MaterialTheme.typography.bodySmall,
    )
    if (config.sources == null) {
        Text("Your decks are sorted by language at the next sync.", color = p.muted, style = MaterialTheme.typography.bodySmall)
    } else {
        ActionRow(
            title = "Decks",
            detail = when {
                source.decks.isNotEmpty() -> source.decks.joinToString(", ") { it.name }
                source.noteTypes.isNotEmpty() -> "All decks"
                else -> "None: no Anki cards count as known $langName words"
            },
            glyph = Glyph.Decks,
            onClick = { pickDecks = true },
        )
        ActionRow(
            title = "Note types",
            detail = when {
                source.noteTypes.isNotEmpty() -> source.noteTypes.joinToString(", ") { it.name }
                source.decks.isNotEmpty() -> "All note types (sort field)"
                else -> "None"
            },
            glyph = Glyph.CardType,
            onClick = { pickTypes = true },
        )
    }
    source.noteTypes.forEach { sel ->
        val model = anki.models.firstOrNull { it.id == sel.id } ?: anki.models.firstOrNull { it.name == sel.name }
        if (model != null) {
            Column(Modifier.fillMaxWidth().padding(horizontal = 14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("${model.name}: word fields", style = MaterialTheme.typography.labelLarge)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    model.fields.forEach { field ->
                        val on = field in sel.fields
                        FilterChip(on, {
                            offlineLibrary.updateAnkiConfig { c ->
                                c.withSource(effectiveEditingLang) { src ->
                                    src.copy(noteTypes = src.noteTypes.map { s ->
                                        if (s.name != sel.name) s
                                        else {
                                            val next = if (on) s.fields - field else s.fields + field
                                            // Keep at least one field, in the note type's own order.
                                            s.copy(fields = model.fields.filter { it in next }.ifEmpty { s.fields })
                                        }
                                    })
                                }
                            }
                        }, { Text(field, maxLines = 1) })
                    }
                }
            }
        }
    }
    SectionHeading("New cards")
    Text(
        "Tap + in the dictionary popup to add a card immediately, or long-press + to customize fields first. Each language has its own deck, note type, and field templates.",
        color = p.muted,
        style = MaterialTheme.typography.bodySmall,
    )
    val profile = config.profile(editingBookLang)
    val copyCandidates = listOf(
        BookLanguage.Simplified to "Chinese",
        BookLanguage.Korean to "Korean",
        BookLanguage.Japanese to "Japanese",
        BookLanguage.English to "English",
        BookLanguage.German to "German",
        BookLanguage.French to "French",
        BookLanguage.Spanish to "Spanish",
        BookLanguage.Indonesian to "Indonesian",
    ).filter { (langOpt, _) -> langOpt != editingBookLang && !config.profile(langOpt).isEmpty }
    if (copyCandidates.isNotEmpty()) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            for ((srcLang, srcLabel) in copyCandidates) {
                TextButton(onClick = {
                    val src = config.profile(srcLang)
                    offlineLibrary.updateAnkiConfig { c ->
                        c.withProfile(editingBookLang) { cur ->
                            // Preserve destination language's own deck if already set.
                            src.copy(
                                deckId = cur.deckId.takeIf { it > 0L } ?: src.deckId,
                                deckName = cur.deckName.ifBlank { src.deckName },
                            )
                        }
                    }
                }) { Text("Copy from $srcLabel") }
            }
        }
    }

    if (anki.decks.isNotEmpty()) {
        val selectedDeck = anki.decks.firstOrNull { it.id == profile.deckId }?.name
            ?: profile.deckName.ifBlank { "Not set" }
        ActionRow("Deck", selectedDeck, Glyph.Decks) {
            pickerQuery = ""
            pickDestDeck = true
        }
    }

    if (anki.models.isNotEmpty()) {
        val selectedModel = anki.models.firstOrNull { it.id == profile.modelId }
            ?: anki.models.firstOrNull { it.name == profile.modelName }
        ActionRow("Note type", selectedModel?.name ?: "Not set", Glyph.CardType) {
            pickerQuery = ""
            pickDestModel = true
        }

        if (selectedModel != null && selectedModel.fields.isNotEmpty()) {
            val fieldMap = remember(profile.fields, selectedModel.fields) {
                if (profile.fields.isEmpty()) ankiDefaultFields(selectedModel.fields).toMap()
                else profile.fields.toMap()
            }
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text("Field templates", Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
                TextButton(onClick = {
                    offlineLibrary.updateAnkiConfig { c ->
                        c.withProfile(editingBookLang) { it.copy(fields = ankiDefaultFields(selectedModel.fields)) }
                    }
                }) { Text("Reset defaults") }
            }
            selectedModel.fields.forEach { fieldName ->
                val value = fieldMap[fieldName].orEmpty()
                Row(
                    Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    OutlinedTextField(
                        value = value,
                        onValueChange = { updated ->
                            offlineLibrary.updateAnkiConfig { c ->
                                c.withProfile(editingBookLang) { cur ->
                                    val base = if (cur.fields.isEmpty()) ankiDefaultFields(selectedModel.fields) else cur.fields
                                    val byName = base.toMap().toMutableMap().apply { put(fieldName, updated) }
                                    cur.copy(fields = selectedModel.fields.map { f -> f to byName[f].orEmpty() })
                                }
                            }
                        },
                        modifier = Modifier.weight(1f),
                        label = { Text(fieldName) },
                        singleLine = true,
                    )
                    TextButton(onClick = { markerTargetField = fieldName }) {
                        Symbol(Glyph.Add, p.accentText, 15)
                        Spacer(Modifier.width(4.dp))
                        Text("Marker")
                    }
                }
            }
        }
    }

    OutlinedTextField(
        value = profile.tags,
        onValueChange = { next ->
            offlineLibrary.updateAnkiConfig { c -> c.withProfile(editingBookLang) { it.copy(tags = next) } }
        },
        modifier = Modifier.fillMaxWidth(),
        label = { Text("Tags (space-separated)") },
        singleLine = true,
    )
    AnalysisChoices(
        "Duplicate check",
        AnkiDuplicateScope.entries.map { it.label },
        profile.duplicateScope.label,
    ) { chosen ->
        val scope = AnkiDuplicateScope.entries.firstOrNull { it.label == chosen } ?: AnkiDuplicateScope.Deck
        offlineLibrary.updateAnkiConfig { c -> c.withProfile(editingBookLang) { it.copy(duplicateScope = scope) } }
    }
    AnalysisCheckRow(
        "Check duplicates across all note types",
        if (profile.duplicateScope == AnkiDuplicateScope.Collection) {
            "Match the first field against any note type in your collection"
        } else {
            "Match the first field against any note type in this deck"
        },
        profile.checkAllModels,
    ) { on ->
        offlineLibrary.updateAnkiConfig { c -> c.withProfile(editingBookLang) { it.copy(checkAllModels = on) } }
    }
    AnalysisCheckRow(
        "Allow duplicate cards",
        "Allow adding a card even when it already exists (long-press + to customize or add anyway)",
        profile.allowDuplicates,
    ) { on ->
        offlineLibrary.updateAnkiConfig { c -> c.withProfile(editingBookLang) { it.copy(allowDuplicates = on) } }
    }
    AnalysisCheckRow(
        "Quick-add from dictionary popup",
        "Tap + in the popup to create a card directly using this template (long-press to edit fields)",
        profile.quickAdd,
    ) { on ->
        offlineLibrary.updateAnkiConfig { c -> c.withProfile(editingBookLang) { it.copy(quickAdd = on) } }
    }

    val compact = BuildConfig.EREADER_BUILD
    Row(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(if (compact) 8.dp else 12.dp))
            .clickable(role = Role.Button) { showMarkerRef = !showMarkerRef }
            .padding(
                horizontal = if (compact) 12.dp else 14.dp,
                vertical = if (compact) 10.dp else 13.dp,
            ),
        horizontalArrangement = Arrangement.spacedBy(if (compact) 12.dp else 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Symbol(Glyph.Info, p.accent, if (compact) 20 else 21)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(if (compact) 2.dp else 3.dp)) {
            Text(
                if (showMarkerRef) "Hide marker reference" else "Marker reference",
                style = MaterialTheme.typography.titleSmall,
            )
            Text("${ANKI_STANDARD_MARKERS.size} placeholders", color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        Symbol(if (showMarkerRef) Glyph.Collapse else Glyph.Expand, p.muted, 17)
    }
    if (showMarkerRef) {
        Column(
            Modifier
                .fillMaxWidth()
                .pageGroup()
                .clip(RoundedCornerShape(12.dp))
                .background(p.mantle)
                .border(1.dp, p.border.soft(0.5f), RoundedCornerShape(12.dp))
                .padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            for (info in ANKI_STANDARD_MARKERS) {
                Text(info.marker, style = MaterialTheme.typography.labelMedium, color = p.accentText)
                Text(info.description, style = MaterialTheme.typography.bodySmall, color = p.muted)
            }
        }
    }

    if (pickDestDeck) {
        val q = pickerQuery.trim().lowercase()
        val filtered = anki.decks.filter { q.isEmpty() || it.name.lowercase().contains(q) }
        AlertDialog(
            onDismissRequest = { pickDestDeck = false },
            title = { Text("Choose deck") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = pickerQuery,
                        onValueChange = { pickerQuery = it },
                        placeholder = { Text("Filter decks…") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    PagedLazyColumn(
                        modifier = Modifier.heightIn(max = 320.dp),
                    ) {
                        item {
                            Text(
                                "Not set",
                                modifier = Modifier.fillMaxWidth().clickable {
                                    offlineLibrary.updateAnkiConfig { c ->
                                        c.withProfile(editingBookLang) { it.copy(deckId = -1L, deckName = "") }
                                    }
                                    pickDestDeck = false
                                }.padding(vertical = 10.dp),
                                color = p.muted,
                            )
                        }
                        items(filtered, key = { it.id }) { deck ->
                            Text(
                                deck.name,
                                modifier = Modifier.fillMaxWidth().clickable {
                                    offlineLibrary.updateAnkiConfig { c ->
                                        c.withProfile(editingBookLang) { it.copy(deckId = deck.id, deckName = deck.name) }
                                    }
                                    pickDestDeck = false
                                }.padding(vertical = 10.dp),
                                color = if (deck.id == profile.deckId) p.accentText else p.text,
                            )
                            HorizontalDivider(color = p.border.soft(0.35f))
                        }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { pickDestDeck = false }) { Text("Close") } },
        )
    }

    if (pickDestModel) {
        val q = pickerQuery.trim().lowercase()
        val filtered = anki.models.filter { q.isEmpty() || it.name.lowercase().contains(q) }
        AlertDialog(
            onDismissRequest = { pickDestModel = false },
            title = { Text("Choose note type") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = pickerQuery,
                        onValueChange = { pickerQuery = it },
                        placeholder = { Text("Filter note types…") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    PagedLazyColumn(
                        modifier = Modifier.heightIn(max = 320.dp),
                    ) {
                        item {
                            Text(
                                "Not set",
                                modifier = Modifier.fillMaxWidth().clickable {
                                    offlineLibrary.updateAnkiConfig { c ->
                                        c.withProfile(editingBookLang) { it.copy(modelId = -1L, modelName = "", fields = emptyList()) }
                                    }
                                    pickDestModel = false
                                }.padding(vertical = 10.dp),
                                color = p.muted,
                            )
                        }
                        items(filtered, key = { it.id }) { model ->
                            Text(
                                model.name,
                                modifier = Modifier.fillMaxWidth().clickable {
                                    offlineLibrary.updateAnkiConfig { c ->
                                        c.withProfile(editingBookLang) {
                                            it.copy(
                                                modelId = model.id,
                                                modelName = model.name,
                                                fields = ankiDefaultFields(model.fields),
                                            )
                                        }
                                    }
                                    pickDestModel = false
                                }.padding(vertical = 10.dp),
                                color = if (model.id == profile.modelId) p.accentText else p.text,
                            )
                            HorizontalDivider(color = p.border.soft(0.35f))
                        }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { pickDestModel = false }) { Text("Close") } },
        )
    }

    markerTargetField?.let { targetField ->
        val selectedModel = anki.models.firstOrNull { it.id == profile.modelId }
            ?: anki.models.firstOrNull { it.name == profile.modelName }
        val freqMarkers = offlineLibrary.dictionaries
            .filter { it.freqCount > 0 && !it.isPronunciationDict }
            .map { dict ->
                val slug = ankiFreqMarkerName(dict.title)
                AnkiMarkerInfo("{single-frequency-$slug}", "Rank from ${dict.title} (empty if unranked)")
            }
        val allMarkers = ANKI_STANDARD_MARKERS + freqMarkers
        AlertDialog(
            onDismissRequest = { markerTargetField = null },
            title = { Text("Insert marker into $targetField") },
            text = {
                PagedLazyColumn(
                    modifier = Modifier.heightIn(max = 420.dp),
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    items(allMarkers) { info ->
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .clickable {
                                    markerTargetField = null
                                    if (selectedModel != null) {
                                        offlineLibrary.updateAnkiConfig { c ->
                                            c.withProfile(editingBookLang) { cur ->
                                                val base = if (cur.fields.isEmpty()) ankiDefaultFields(selectedModel.fields) else cur.fields
                                                val byName = base.toMap().toMutableMap()
                                                byName[targetField] = byName[targetField].orEmpty() + info.marker
                                                cur.copy(fields = selectedModel.fields.map { f -> f to byName[f].orEmpty() })
                                            }
                                        }
                                    }
                                }
                                .padding(vertical = 8.dp),
                        ) {
                            Text(info.marker, style = MaterialTheme.typography.labelLarge, color = p.accentText)
                            Text(info.description, style = MaterialTheme.typography.bodySmall, color = p.muted)
                        }
                        HorizontalDivider(color = p.border.soft(0.4f))
                    }
                }
            },
            confirmButton = { TextButton(onClick = { markerTargetField = null }) { Text("Close") } },
        )
    }

    if (pickDecks) {
        ChecklistDialog(
            title = "$langName decks to count",
            emptyMeaning = if (source.noteTypes.isEmpty()) "None ticked: no Anki cards count" else "None ticked: all decks",
            options = anki.decks.map { it.id to it.name },
            initial = source.decks.mapNotNull { sel -> (anki.decks.firstOrNull { it.id == sel.id } ?: anki.decks.firstOrNull { it.name == sel.name })?.id }.toSet(),
            onDismiss = { pickDecks = false },
            onConfirm = { ids ->
                pickDecks = false
                offlineLibrary.updateAnkiConfig { c ->
                    c.withSource(effectiveEditingLang) { it.copy(decks = anki.decks.filter { d -> d.id in ids }) }
                }
            },
        )
    }
    if (pickTypes) {
        ChecklistDialog(
            title = "$langName note types to count",
            emptyMeaning = if (source.decks.isEmpty()) "None ticked: no Anki cards count" else "None ticked: every note type, by its sort field",
            options = anki.models.map { it.id to it.name },
            initial = source.noteTypes.mapNotNull { sel -> (anki.models.firstOrNull { it.id == sel.id } ?: anki.models.firstOrNull { it.name == sel.name })?.id }.toSet(),
            onDismiss = { pickTypes = false },
            onConfirm = { ids ->
                pickTypes = false
                offlineLibrary.updateAnkiConfig { c ->
                    c.withSource(effectiveEditingLang) { src ->
                        src.copy(noteTypes = anki.models.filter { it.id in ids }.map { m ->
                            // Keep fields already chosen; a newly ticked type starts with its first field.
                            val kept = src.noteTypes.firstOrNull { it.name == m.name }?.fields?.filter { it in m.fields }.orEmpty()
                            AnkiScanNoteType(m.id, m.name, kept.ifEmpty { listOf(m.fields.first()) })
                        })
                    }
                }
            },
        )
    }
}

@Composable
private fun ChecklistDialog(
    title: String,
    emptyMeaning: String,
    options: List<Pair<Long, String>>,
    initial: Set<Long>,
    onDismiss: () -> Unit,
    onConfirm: (Set<Long>) -> Unit,
) {
    val p = LocalYedu.current
    var ticked by remember { mutableStateOf(initial) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(emptyMeaning, color = p.muted, style = MaterialTheme.typography.bodySmall)
                PagedLazyColumn(
                    modifier = Modifier.heightIn(max = 420.dp),
                ) {
                    items(options, key = { it.first }) { (id, name) ->
                        val on = id in ticked
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .toggleable(on, role = Role.Checkbox) { ticked = if (on) ticked - id else ticked + id }
                                .padding(vertical = 4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Checkbox(on, null)
                            Text(name, Modifier.padding(start = 8.dp))
                        }
                    }
                }
            }
        },
        confirmButton = { TextButton({ onConfirm(ticked) }) { Text("Done") } },
        dismissButton = {
            Row {
                if (ticked.isNotEmpty()) TextButton({ ticked = emptySet() }) { Text("Untick all") }
                TextButton(onDismiss) { Text("Cancel") }
            }
        },
    )
}
