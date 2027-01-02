package io.github.caocaochan.hanstat

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.DuruEditionEntry
import io.github.caocaochan.hanstat.readerbridge.SlowChineseEpisodeEntry
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

private enum class LiveCatalogueSource(val label: String) {
    DuChinese("DuChinese"),
    SlowChinese("Slow Chinese"),
    Duru("두루책방"),
}

@Composable
internal fun CataloguesScreen(
    offlineLibrary: OfflineLibraryModel,
    visibleBooks: List<LibraryBook>,
    onOpenBook: (LibraryBook) -> Unit,
    onOpenJjwxc: (() -> Unit)? = null,
    onOpenGongzicp: (() -> Unit)? = null,
    onOpenMyrics: (() -> Unit)? = null,
) {
    val p = LocalYedu.current
    val scope = rememberCoroutineScope()
    val uriHandler = LocalUriHandler.current
    val visFlags = visibleLanguageFlags(LocalVisibleLangCodes.current)
    val availableLiveSources = remember(visFlags.hasZh, visFlags.hasKo) {
        buildList {
            if (visFlags.hasZh) {
                add(LiveCatalogueSource.DuChinese)
                add(LiveCatalogueSource.SlowChinese)
            }
            if (visFlags.hasKo) {
                add(LiveCatalogueSource.Duru)
            }
        }
    }
    val initialPrefs = remember { offlineLibrary.loadCataloguePrefs() }
    val defaultSource = availableLiveSources.firstOrNull() ?: LiveCatalogueSource.DuChinese
    var source by rememberSaveable {
        mutableStateOf(
            LiveCatalogueSource.entries
                .firstOrNull { it.name == initialPrefs.source && it in availableLiveSources }
                ?: defaultSource,
        )
    }
    val activeSource = if (source in availableLiveSources) source else defaultSource
    var query by rememberSaveable { mutableStateOf("") }

    // DuChinese options & state (multi-level filter + persistent prefs)
    var duSelectedLevels by rememberSaveable { mutableStateOf(initialPrefs.duLevels.toList()) }
    var duKindFilter by rememberSaveable { mutableStateOf(initialPrefs.duKind) }
    var duSort by rememberSaveable { mutableStateOf(initialPrefs.duSort) }
    var duHideImported by rememberSaveable { mutableStateOf(initialPrefs.duHideImported) }
    var duTraditional by rememberSaveable { mutableStateOf(initialPrefs.duTraditional) }
    var duTranslations by rememberSaveable { mutableStateOf(initialPrefs.duTranslations) }
    var duIncludeAudio by rememberSaveable { mutableStateOf(initialPrefs.duIncludeAudio) }
    var duEstimateAll by rememberSaveable { mutableStateOf(initialPrefs.duEstimateAll) }
    var duCourses by remember { mutableStateOf(offlineLibrary.cachedDuChinese()?.second.orEmpty()) }
    var duLoading by remember { mutableStateOf(false) }
    var duError by remember { mutableStateOf<String?>(null) }
    var showDuSignIn by rememberSaveable { mutableStateOf(false) }
    val duEstimates = remember { mutableStateMapOf<ULong, DuChineseEstimate>() }
    var duEstimateKey by remember { mutableStateOf("") }
    var duHasKnowledge by remember { mutableStateOf(false) }
    var duEstimateRemaining by remember { mutableStateOf<Int?>(null) }
    var duEstimatePaused by remember { mutableStateOf<String?>(null) }
    var duEstimateResumeNonce by remember { mutableIntStateOf(0) }
    var estimatingDuId by remember { mutableStateOf<ULong?>(null) }
    val duEstimateErrors = remember { mutableStateMapOf<ULong, String>() }

    // Slow Chinese options & state
    var slowIncludeAudio by rememberSaveable { mutableStateOf(initialPrefs.slowIncludeAudio) }
    var slowEpisodes by remember { mutableStateOf(offlineLibrary.cachedSlowChinese()) }
    var slowLoading by remember { mutableStateOf(false) }
    var slowError by remember { mutableStateOf<String?>(null) }
    val slowSyncedPaths = remember { offlineLibrary.slowChineseSyncedPaths() }

    // 두루책방 state (bundled verified catalogue of 124 Korean editions)
    var duruTierFilter by rememberSaveable { mutableIntStateOf(initialPrefs.duruTier) }
    var duruHideImported by rememberSaveable { mutableStateOf(initialPrefs.duruHideImported) }
    var selectedDuruIds by remember { mutableStateOf<Set<UInt>>(emptySet()) }
    val duruEstimates = remember { mutableStateMapOf<UInt, DuruCoverageEstimate>() }
    var estimatingDuruId by remember { mutableStateOf<UInt?>(null) }
    val duruEntries = remember { offlineLibrary.duruEntries() }

    LaunchedEffect(
        activeSource, duSelectedLevels, duKindFilter, duSort, duHideImported, duTraditional,
        duTranslations, duIncludeAudio, duEstimateAll, slowIncludeAudio, duruTierFilter, duruHideImported,
    ) {
        offlineLibrary.saveCataloguePrefs(
            CataloguePrefs(
                source = activeSource.name,
                duLevels = duSelectedLevels.toSet(),
                duKind = duKindFilter,
                duSort = duSort,
                duHideImported = duHideImported,
                duTraditional = duTraditional,
                duTranslations = duTranslations,
                duIncludeAudio = duIncludeAudio,
                duEstimateAll = duEstimateAll,
                slowIncludeAudio = slowIncludeAudio,
                duruTier = duruTierFilter,
                duruHideImported = duruHideImported,
            ),
        )
    }

    // Shared active download state
    var activeJob by remember { mutableStateOf<Job?>(null) }
    var activeKey by remember { mutableStateOf<String?>(null) }
    var progressLabel by remember { mutableStateOf<String?>(null) }
    var statusMessage by remember { mutableStateOf<String?>(null) }
    var statusFailed by remember { mutableStateOf(false) }

    val editions = offlineLibrary.catalogueEditions
    val shelfSummaries = offlineLibrary.shelfSummaries
    val booksById = remember(visibleBooks) { visibleBooks.associateBy { it.id } }
    val importedIds = remember(offlineLibrary.books) { offlineLibrary.books.map { it.id }.toSet() }
    val duAccount = offlineLibrary.duChineseAccount

    fun effectiveDuCoverage(course: DuChineseCourse): Pair<Float, String>? {
        val primaryRec = editions[course.catalogueKey(duTraditional)]?.takeIf { it.bookId in importedIds }
        val otherRec = editions[course.catalogueKey(!duTraditional)]?.takeIf { it.bookId in importedIds }
        val libCov = primaryRec?.let { shelfSummaries[it.bookId]?.coveragePercent }
            ?: otherRec?.let { shelfSummaries[it.bookId]?.coveragePercent }
        if (libCov != null) return libCov to "whole book"
        val est = duEstimates[course.id]?.takeIf { it.matches(duEstimateKey) } ?: return null
        val note = if (course.articleLessonId != null) "whole article" else "ch. ${est.chapter}"
        return est.coveragePercent to note
    }

    fun refreshDuChinese() {
        if (duLoading) return
        duLoading = true
        duError = null
        scope.launch {
            try {
                val (_, list) = offlineLibrary.fetchDuChinese()
                duCourses = list
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (err: Exception) {
                duError = err.localizedMessage ?: "Could not load the DuChinese catalogue."
            } finally {
                duLoading = false
            }
        }
    }

    fun refreshSlowChinese() {
        if (slowLoading) return
        slowLoading = true
        slowError = null
        scope.launch {
            try {
                slowEpisodes = offlineLibrary.fetchSlowChinese()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (err: Exception) {
                slowError = err.localizedMessage ?: "Could not load the Slow Chinese archive."
            } finally {
                slowLoading = false
            }
        }
    }

    LaunchedEffect(activeSource, availableLiveSources) {
        if (activeSource !in availableLiveSources) return@LaunchedEffect
        when (activeSource) {
            LiveCatalogueSource.DuChinese -> if (duCourses.isEmpty() && !duLoading) refreshDuChinese()
            LiveCatalogueSource.SlowChinese -> if (slowEpisodes.isEmpty() && !slowLoading) refreshSlowChinese()
            LiveCatalogueSource.Duru -> Unit
        }
    }

    fun startImport(key: String, initialLabel: String, work: suspend ((String) -> Unit) -> String) {
        if (activeJob != null) return
        activeKey = key
        progressLabel = initialLabel
        statusMessage = null
        statusFailed = false
        activeJob = scope.launch {
            try {
                val doneMessage = work { msg -> progressLabel = msg }
                statusMessage = doneMessage
                statusFailed = false
            } catch (_: CancellationException) {
                statusMessage = "Import cancelled."
                statusFailed = false
            } catch (err: Exception) {
                statusMessage = err.localizedMessage ?: "Catalogue import failed."
                statusFailed = true
            } finally {
                activeJob = null
                activeKey = null
                progressLabel = null
            }
        }
    }

    fun openImportedById(bookId: String) {
        val found = booksById[bookId]
            ?: offlineLibrary.books.firstOrNull { it.id == bookId }?.libraryEntry(
                progress = offlineLibrary.places[bookId]?.progress ?: 0,
                summary = offlineLibrary.shelfSummaries[bookId],
            )
        if (found != null) onOpenBook(found)
    }

    val cleanQuery = query.trim()

    val duLevelSet = remember(duSelectedLevels) { duSelectedLevels.toSet() }
    val duEstimateCount = duEstimates.size
    val filteredDu = remember(
        duCourses, cleanQuery, duLevelSet, duKindFilter, duSort, duHideImported,
        duTraditional, editions, importedIds, shelfSummaries, duEstimateKey, duEstimateCount,
    ) {
        val base = duCourses.filter { c ->
            val levelMatch = duLevelSet.isEmpty() || duLevelSet.any { sel ->
                c.level.label.equals(sel, ignoreCase = true) ||
                    c.levels.any { DuChineseLevel.parse(it).label.equals(sel, ignoreCase = true) }
            }
            val kindMatch = when (duKindFilter) {
                "Stories" -> c.groupLabel.contains("Story", ignoreCase = true) || c.groupLabel.contains("Stories", ignoreCase = true)
                "Courses" -> c.groupLabel.contains("Course", ignoreCase = true) || c.groupLabel.contains("Collection", ignoreCase = true)
                "Articles" -> c.articleLessonId != null || c.groupLabel.contains("Article", ignoreCase = true) || c.groupLabel.contains("Lesson", ignoreCase = true)
                else -> true
            }
            val importedMatch = if (!duHideImported) true else {
                val rec = editions[c.catalogueKey(duTraditional)]
                rec == null || rec.bookId !in importedIds
            }
            val queryMatch = cleanQuery.isEmpty() ||
                c.title.contains(cleanQuery, ignoreCase = true) ||
                c.description.contains(cleanQuery, ignoreCase = true) ||
                c.groupLabel.contains(cleanQuery, ignoreCase = true)
            levelMatch && kindMatch && importedMatch && queryMatch
        }
        when (duSort) {
            "Best fit" -> base.sortedWith(
                compareByDescending<DuChineseCourse> { effectiveDuCoverage(it) != null }
                    .thenByDescending { effectiveDuCoverage(it)?.first ?: -1f }
                    .thenBy { it.level.ordinal }
                    .thenBy { it.title.lowercase() },
            )
            "Title" -> base.sortedBy { it.title.lowercase() }
            "Chapters" -> base.sortedWith(compareByDescending<DuChineseCourse> { it.lessonCount }.thenBy { it.title.lowercase() })
            "Newest" -> base.sortedWith(
                compareByDescending<DuChineseCourse> { it.releaseAt.orEmpty() }
                    .thenByDescending { it.id },
            )
            else -> base.sortedWith(compareBy<DuChineseCourse> { it.level.ordinal }.thenBy { it.title.lowercase() })
        }
    }

    LaunchedEffect(
        activeSource, duCourses, duTraditional, duEstimateAll, duSelectedLevels, duKindFilter,
        duSort, duAccount.signedIn, duEstimateResumeNonce,
    ) {
        if (activeSource != LiveCatalogueSource.DuChinese || duCourses.isEmpty()) {
            duEstimateRemaining = null
            return@LaunchedEffect
        }
        val (key, hasKnowledge) = offlineLibrary.duChineseEstimateContext(duTraditional)
        duEstimateKey = key
        duHasKnowledge = hasKnowledge
        val loaded = offlineLibrary.loadCachedDuChineseEstimates()
        loaded.forEach { (id, est) ->
            if (duEstimates[id] == null || est.matches(key)) {
                duEstimates[id] = est
            }
        }
        if (!hasKnowledge) {
            duEstimateRemaining = null
            return@LaunchedEffect
        }

        // Phase 1: zero-network pass over already cached `.crd` files so vocabulary
        // updates recompute existing estimates immediately.
        var diskChanged = false
        for (course in duCourses) {
            if (effectiveDuCoverage(course) != null) continue
            val fresh = runCatching {
                offlineLibrary.estimateDuChineseCourse(
                    course = course,
                    traditional = duTraditional,
                    allowNetwork = false,
                    background = true,
                    existing = duEstimates[course.id],
                )
            }.getOrNull()
            if (fresh != null) {
                duEstimates[course.id] = fresh
                diskChanged = true
            }
        }
        if (diskChanged) {
            offlineLibrary.saveDuChineseEstimates(duEstimates.toMap())
        }

        if (duEstimatePaused != null) {
            duEstimateRemaining = null
            return@LaunchedEffect
        }

        // Phase 2: gentle spaced background fetch for currently shown non-premium-article
        // courses (first 40 estimable), or the entire catalogue when "Estimate all" is enabled.
        val queue = LinkedHashMap<ULong, DuChineseCourse>()
        filteredDu.asSequence()
            .filter { c ->
                val premiumArticle = c.articleLessonId != null && !c.articleFree
                effectiveDuCoverage(c) == null && !premiumArticle
            }
            .take(40)
            .forEach { c -> queue[c.id] = c }
        if (duEstimateAll) {
            duCourses.forEach { c ->
                val premiumArticle = c.articleLessonId != null && !c.articleFree
                if (effectiveDuCoverage(c) == null && (!premiumArticle || duAccount.signedIn)) {
                    queue.putIfAbsent(c.id, c)
                }
            }
        }
        val pending = queue.values.toList()
        if (pending.isEmpty()) {
            duEstimateRemaining = null
            return@LaunchedEffect
        }

        var unsaved = 0
        try {
            pending.forEachIndexed { idx, course ->
                if (effectiveDuCoverage(course) != null) return@forEachIndexed
                duEstimateRemaining = pending.size - idx
                try {
                    val est = offlineLibrary.estimateDuChineseCourse(
                        course = course,
                        traditional = duTraditional,
                        allowNetwork = true,
                        background = true,
                        existing = duEstimates[course.id],
                    )
                    if (est != null) {
                        duEstimates[course.id] = est
                        duEstimateErrors.remove(course.id)
                        unsaved++
                        if (unsaved >= 5) {
                            offlineLibrary.saveDuChineseEstimates(duEstimates.toMap())
                            unsaved = 0
                        }
                    }
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (err: Exception) {
                    val msg = err.localizedMessage ?: "Could not reach DuChinese."
                    duEstimatePaused = msg
                    return@LaunchedEffect
                }
            }
        } finally {
            duEstimateRemaining = null
            if (unsaved > 0) {
                offlineLibrary.saveDuChineseEstimates(duEstimates.toMap())
            }
        }
    }

    val filteredSlow = remember(slowEpisodes, cleanQuery) {
        slowEpisodes.filter { ep ->
            cleanQuery.isEmpty() ||
                ep.title.contains(cleanQuery, ignoreCase = true) ||
                ep.path.contains(cleanQuery, ignoreCase = true)
        }
    }

    val filteredDuru = remember(duruEntries, cleanQuery, duruTierFilter, duruHideImported, editions, importedIds) {
        duruEntries.filter { entry ->
            val tierMatch = duruTierFilter == 0 || entry.tier.toInt() == duruTierFilter
            val editionBookId = editions["duru:${entry.id}"]?.bookId
            val isImp = entry.sha256 in importedIds || (editionBookId != null && editionBookId in importedIds)
            val impMatch = !duruHideImported || !isImp
            val queryMatch = cleanQuery.isEmpty() ||
                entry.title.contains(cleanQuery, ignoreCase = true) ||
                entry.credits.contains(cleanQuery, ignoreCase = true)
            tierMatch && impMatch && queryMatch
        }
    }

    val allSourceTabs: List<Pair<String, (() -> Unit)?>> = buildList {
        availableLiveSources.forEach { option ->
            add(option.label to null)
        }
        if (visFlags.hasZh && onOpenJjwxc != null) add("晋江 JJWXC" to onOpenJjwxc)
        if (visFlags.hasZh && onOpenGongzicp != null) add("长佩 Gongzicp" to onOpenGongzicp)
        if (visFlags.hasZh && onOpenMyrics != null) add("米國度 Myrics" to onOpenMyrics)
    }
    val selectedTabItem = allSourceTabs.firstOrNull { it.first == activeSource.label } ?: allSourceTabs.firstOrNull()
    Column(Modifier.fillMaxSize()) {
        if (allSourceTabs.isNotEmpty() && selectedTabItem != null) {
        YeduTabRow(
            tabs = allSourceTabs,
            selectedTab = selectedTabItem,
            label = { it.first },
            onSelect = { (tabLabel, externalOpen) ->
                if (externalOpen != null) {
                    externalOpen()
                } else {
                    val next = LiveCatalogueSource.entries.first { it.label == tabLabel }
                    source = next
                    query = ""
                    statusMessage = null
                }
            },
            enabled = activeJob == null,
            scrollable = allSourceTabs.size > 3,
            trailingIcon = { (_, externalOpen), _ ->
                if (externalOpen != null) {
                    Symbol(Glyph.GoToSource, p.muted, 14)
                }
            },
        )
        }
        PagedLazyColumn(
            modifier = Modifier.weight(1f).fillMaxWidth(),
            contentPadding = PaddingValues(horizontal = 22.dp, vertical = 14.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            item(key = "header") {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {

                AnalysisSearch(
                    label = when (activeSource) {
                        LiveCatalogueSource.DuChinese -> "Search DuChinese (${duCourses.size})"
                        LiveCatalogueSource.SlowChinese -> "Search Slow Chinese (${slowEpisodes.size})"
                        LiveCatalogueSource.Duru -> "Search 두루책방 (${duruEntries.size})"
                    },
                    text = query,
                    onChange = { query = it },
                )

                if (progressLabel != null) {
                    Column(
                        Modifier
                            .fillMaxWidth()
                            .pageGroup()
                            .clip(RoundedCornerShape(12.dp))
                            .background(p.mantle)
                            .border(1.dp, p.border, RoundedCornerShape(12.dp))
                            .padding(14.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Text(progressLabel.orEmpty(), style = MaterialTheme.typography.bodyMedium)
                        LinearProgressIndicator(Modifier.fillMaxWidth())
                        TextButton(onClick = { activeJob?.cancel() }) { Text("Cancel import") }
                    }
                }

                statusMessage?.let { OperationStatus(it, failed = statusFailed) }

                when (activeSource) {
                    LiveCatalogueSource.DuChinese -> {
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .pageGroup()
                                .clip(RoundedCornerShape(12.dp))
                                .background(p.mantle)
                                .border(1.dp, p.border.soft(0.6f), RoundedCornerShape(12.dp))
                                .padding(horizontal = 14.dp, vertical = 10.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            Column(Modifier.weight(1f)) {
                                Text(
                                    if (duAccount.signedIn) "DuChinese account" else "DuChinese free & subscriber readings",
                                    style = MaterialTheme.typography.titleSmall,
                                )
                                Text(
                                    if (duAccount.signedIn) "Signed in as ${duAccount.email.ifBlank { "member" }}"
                                    else "Free chapters work signed out; sign in to import subscriber chapters.",
                                    color = p.muted,
                                    style = MaterialTheme.typography.bodySmall,
                                )
                            }
                            if (duAccount.signedIn) {
                                TextButton(
                                    enabled = activeJob == null,
                                    onClick = { offlineLibrary.signOutDuChinese() },
                                ) {
                                    Symbol(Glyph.SignOut, if (activeJob == null) p.accentText else p.muted.copy(alpha = 0.45f), 16)
                                    Spacer(Modifier.width(6.dp))
                                    Text("Sign out")
                                }
                            } else {
                                OutlinedButton(
                                    enabled = activeJob == null,
                                    onClick = { showDuSignIn = true },
                                ) {
                                    Symbol(Glyph.Account, if (activeJob == null) p.accentText else p.muted.copy(alpha = 0.45f), 16)
                                    Spacer(Modifier.width(6.dp))
                                    Text("Sign in")
                                }
                            }
                        }

                        ChipRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            FilterChip(
                                selected = duLevelSet.isEmpty(),
                                onClick = { duSelectedLevels = emptyList() },
                                label = { Text("All levels", maxLines = 1) },
                            )
                            listOf("Newbie", "Elementary", "Intermediate", "Upper intermediate", "Advanced", "Master")
                                .forEach { level ->
                                    val chosen = level in duLevelSet
                                    FilterChip(
                                        selected = chosen,
                                        onClick = {
                                            duSelectedLevels = if (chosen) {
                                                duSelectedLevels - level
                                            } else {
                                                duSelectedLevels + level
                                            }
                                        },
                                        label = { Text(level, maxLines = 1) },
                                        showCheckmark = true,
                                    )
                                }
                        }

                        ChipRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            listOf("All", "Stories", "Courses", "Articles").forEach { kind ->
                                FilterChip(
                                    selected = duKindFilter == kind,
                                    onClick = { duKindFilter = kind },
                                    label = { Text(kind, maxLines = 1) },
                                )
                            }
                            FilterChip(
                                selected = duHideImported,
                                onClick = { duHideImported = !duHideImported },
                                label = { Text("Hide imported", maxLines = 1) },
                                showCheckmark = true,
                            )
                        }

                        AnalysisChoices("Sort by", listOf("Best fit", "Level", "Newest", "Title", "Chapters"), duSort) { duSort = it }

                        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            if (duHasKnowledge && duCourses.isNotEmpty()) {
                                FilterChip(
                                    selected = duEstimateAll,
                                    onClick = {
                                        duEstimateAll = !duEstimateAll
                                        if (duEstimateAll) {
                                            duEstimatePaused = null
                                            offlineLibrary.clearDuChineseEstimateHold()
                                            duEstimateResumeNonce++
                                        }
                                    },
                                    label = { Text(if (duEstimateAll) "Stop estimating all" else "Estimate all") },
                                )
                            }
                            val rem = duEstimateRemaining
                            if (rem != null) {
                                Text(
                                    "Estimating fit: $rem left…",
                                    color = p.muted,
                                    style = MaterialTheme.typography.bodySmall,
                                    modifier = Modifier.align(Alignment.CenterVertically),
                                )
                            } else if (!duHasKnowledge && duCourses.isNotEmpty()) {
                                Text(
                                    "Set up known words or Anki to see difficulty ratings",
                                    color = p.muted,
                                    style = MaterialTheme.typography.bodySmall,
                                    modifier = Modifier.align(Alignment.CenterVertically),
                                )
                            }
                        }
                        duEstimatePaused?.let { pauseMsg ->
                            Row(
                                Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(10.dp))
                                    .background(p.mantle)
                                    .border(1.dp, p.border.soft(0.6f), RoundedCornerShape(10.dp))
                                    .padding(horizontal = 12.dp, vertical = 8.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                Text(
                                    "Difficulty estimates paused: $pauseMsg",
                                    color = p.muted,
                                    style = MaterialTheme.typography.bodySmall,
                                    modifier = Modifier.weight(1f),
                                )
                                TextButton(
                                    onClick = {
                                        duEstimatePaused = null
                                        offlineLibrary.clearDuChineseEstimateHold()
                                        duEstimateResumeNonce++
                                    },
                                ) { Text("Resume") }
                            }
                        }

                        AnalysisCheckRow(
                            "Include native narration audio",
                            "Downloads DuChinese MP3s with sentence-level timing",
                            duIncludeAudio,
                        ) { duIncludeAudio = it }
                        AnalysisCheckRow(
                            "Traditional Chinese",
                            "Build EPUB with Traditional characters (繁體)",
                            duTraditional,
                        ) { duTraditional = it }
                        AnalysisCheckRow(
                            "Include English translations",
                            "Append sentence translations under each paragraph",
                            duTranslations,
                        ) { duTranslations = it }

                        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                            OutlinedButton(
                                enabled = !duLoading && activeJob == null,
                                onClick = { refreshDuChinese() },
                            ) {
                                Symbol(Glyph.Refresh, if (!duLoading && activeJob == null) p.accentText else p.muted.copy(alpha = 0.45f), 16)
                                Spacer(Modifier.width(6.dp))
                                Text(if (duLoading) "Refreshing…" else "Refresh catalogue")
                            }
                            Text("${filteredDu.size} shown", color = p.muted, style = MaterialTheme.typography.bodySmall)
                        }
                        if (duLoading && duCourses.isEmpty() && !BuildConfig.EREADER_BUILD) LinearProgressIndicator(Modifier.fillMaxWidth())
                        duError?.let { OperationStatus(it, failed = true) }
                    }

                    LiveCatalogueSource.SlowChinese -> {
                        Text(
                            "Cultural podcasts in slow Mandarin with transcripts and bundled sentence-level timing overlays.",
                            color = p.muted,
                            style = MaterialTheme.typography.bodySmall,
                        )
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            listOf(
                                "Archive" to "https://kitchenknif.github.io/SlowChinese/",
                                "About" to "https://kitchenknif.github.io/SlowChinese/menu/about.html",
                                "CC BY-NC-ND 4.0" to "https://creativecommons.org/licenses/by-nc-nd/4.0/",
                            ).forEach { (label, url) ->
                                Row(
                                    modifier = Modifier
                                        .clip(RoundedCornerShape(6.dp))
                                        .clickable(role = Role.Button) { quietly { uriHandler.openUri(url) } }
                                        .padding(vertical = 2.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(3.dp),
                                ) {
                                    Text(
                                        label,
                                        color = p.accentText,
                                        style = MaterialTheme.typography.labelMedium,
                                    )
                                    Symbol(Glyph.GoToSource, p.accentText, 13)
                                }
                            }
                        }
                        AnalysisCheckRow(
                            "Include podcast audio (SMIL synced)",
                            "Embeds the episode MP3 from archive.org for read-aloud highlighting",
                            slowIncludeAudio,
                        ) { slowIncludeAudio = it }
                        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                            OutlinedButton(
                                enabled = !slowLoading && activeJob == null,
                                onClick = { refreshSlowChinese() },
                            ) {
                                Symbol(Glyph.Refresh, if (!slowLoading && activeJob == null) p.accentText else p.muted.copy(alpha = 0.45f), 16)
                                Spacer(Modifier.width(6.dp))
                                Text(if (slowLoading) "Refreshing…" else "Refresh archive")
                            }
                            Text("${filteredSlow.size} episodes", color = p.muted, style = MaterialTheme.typography.bodySmall)
                        }
                        if (slowLoading && slowEpisodes.isEmpty() && !BuildConfig.EREADER_BUILD) LinearProgressIndicator(Modifier.fillMaxWidth())
                        slowError?.let { OperationStatus(it, failed = true) }
                    }

                    LiveCatalogueSource.Duru -> {
                        Text(
                            "124 verified Korean graded picture books (Enuma / 두루책방) with embedded Korean narration (EPUB 3 SMIL). Every download is SHA-256 verified.",
                            color = p.muted,
                            style = MaterialTheme.typography.bodySmall,
                        )
                        Row(
                            modifier = Modifier
                                .clip(RoundedCornerShape(6.dp))
                                .clickable(role = Role.Button) {
                                    quietly { uriHandler.openUri("http://xn--hu1b40go5ck8x.com") }
                                }
                                .padding(vertical = 2.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(3.dp),
                        ) {
                            Text(
                                "Publisher: 두루책방.com (CC BY-NC-SA)",
                                color = p.accentText,
                                style = MaterialTheme.typography.labelMedium,
                            )
                            Symbol(Glyph.GoToSource, p.accentText, 13)
                        }
                        ChipRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            FilterChip(
                                selected = duruTierFilter == 0,
                                onClick = { duruTierFilter = 0 },
                                label = { Text("All levels", maxLines = 1) },
                            )
                            (1..6).forEach { tier ->
                                FilterChip(
                                    selected = duruTierFilter == tier,
                                    onClick = { duruTierFilter = tier },
                                    label = { Text("${tier}단계", maxLines = 1) },
                                )
                            }
                            FilterChip(
                                selected = duruHideImported,
                                onClick = { duruHideImported = !duruHideImported },
                                label = { Text("Hide imported", maxLines = 1) },
                                showCheckmark = true,
                            )
                        }
                        val selectableShown = filteredDuru.filter { entry ->
                            val editionBookId = editions["duru:${entry.id}"]?.bookId
                            entry.sha256 !in importedIds && (editionBookId == null || editionBookId !in importedIds)
                        }
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text("${filteredDuru.size} books", color = p.muted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.align(Alignment.CenterVertically))
                            if (selectableShown.isNotEmpty()) {
                                TextButton(
                                    enabled = activeJob == null,
                                    onClick = { selectedDuruIds = selectedDuruIds + selectableShown.map { it.id } },
                                ) { Text("Select shown (${selectableShown.size})") }
                            }
                            if (selectedDuruIds.isNotEmpty()) {
                                TextButton(
                                    enabled = activeJob == null,
                                    onClick = { selectedDuruIds = emptySet() },
                                ) { Text("Clear (${selectedDuruIds.size})") }
                                Button(
                                    enabled = activeJob == null,
                                    onClick = {
                                        val batch = duruEntries.filter { it.id in selectedDuruIds }
                                        if (batch.isNotEmpty()) {
                                            startImport("duru:batch", "Downloading ${batch.size} books…") { onProgress ->
                                                var okCount = 0
                                                val failures = mutableListOf<String>()
                                                batch.forEachIndexed { idx, item ->
                                                    onProgress("(${idx + 1}/${batch.size}) ${item.title}…")
                                                    try {
                                                        offlineLibrary.importDuruEdition(item) { step ->
                                                            onProgress("(${idx + 1}/${batch.size}) $step")
                                                        }
                                                        okCount++
                                                        selectedDuruIds = selectedDuruIds - item.id
                                                    } catch (cancelled: CancellationException) {
                                                        throw cancelled
                                                    } catch (err: Exception) {
                                                        failures += "${item.title}: ${err.localizedMessage ?: "failed"}"
                                                    }
                                                }
                                                if (failures.isEmpty()) {
                                                    "Imported $okCount 두루책방 books (verified SHA-256)."
                                                } else {
                                                    "Imported $okCount of ${batch.size} books (${failures.size} failed)."
                                                }
                                            }
                                        }
                                    },
                                ) {
                                    Symbol(Glyph.Download, if (activeJob == null) p.onAccent else p.muted, 16)
                                    Spacer(Modifier.width(6.dp))
                                    Text("Download selected (${selectedDuruIds.size})")
                                }
                            }
                        }
                    }
                }
            }
        }

        when (activeSource) {
            LiveCatalogueSource.DuChinese -> {
                if (filteredDu.isEmpty() && !duLoading) {
                    item(key = "du-empty") { Text("No matching DuChinese readings.", color = p.muted) }
                }
                items(filteredDu, key = { "du-${it.id}" }) { course ->
                    val editionKey = course.catalogueKey(duTraditional)
                    val record = editions[editionKey]?.takeIf { it.bookId in importedIds }
                    val isBusy = activeKey == editionKey
                    val effCoverage = effectiveDuCoverage(course)
                    val premiumArticle = course.articleLessonId != null && !course.articleFree
                    val canEstimate = duHasKnowledge && effCoverage == null && (!premiumArticle || duAccount.signedIn)
                    DuChineseCourseRow(
                        course = course,
                        importedRecord = record,
                        otherScript = editions[course.catalogueKey(!duTraditional)]
                            ?.takeIf { it.bookId in importedIds }
                            ?.let { if (duTraditional) "简" else "繁" },
                        coverage = effCoverage,
                        estimateError = duEstimateErrors[course.id],
                        estimating = estimatingDuId == course.id,
                        canEstimate = canEstimate,
                        busy = isBusy,
                        anyBusy = activeJob != null || estimatingDuId != null,
                        loadCover = offlineLibrary::loadDuCoverBitmap,
                        onOpen = { record?.let { openImportedById(it.bookId) } },
                        onEstimate = {
                            if (estimatingDuId == null && activeJob == null) {
                                estimatingDuId = course.id
                                duEstimateErrors.remove(course.id)
                                offlineLibrary.clearDuChineseEstimateHold()
                                scope.launch {
                                    try {
                                        val est = offlineLibrary.estimateDuChineseCourse(
                                            course = course,
                                            traditional = duTraditional,
                                            allowNetwork = true,
                                            background = false,
                                            existing = duEstimates[course.id],
                                        )
                                        if (est != null) {
                                            duEstimates[course.id] = est
                                            offlineLibrary.saveDuChineseEstimates(duEstimates.toMap())
                                        } else {
                                            duEstimateErrors[course.id] = "Requires a DuChinese subscription"
                                        }
                                    } catch (cancelled: CancellationException) {
                                        throw cancelled
                                    } catch (err: Exception) {
                                        duEstimateErrors[course.id] =
                                            err.localizedMessage ?: "Could not estimate coverage."
                                    } finally {
                                        estimatingDuId = null
                                    }
                                }
                            }
                        },
                        onDownloadAudio = if (record != null && !record.hasAudio) {
                            {
                                startImport(editionKey, "Downloading audio for ${course.title}…") { onProgress ->
                                    val count = offlineLibrary.downloadDuChineseAudioForBook(
                                        course = course,
                                        editionKey = editionKey,
                                        bookId = record.bookId,
                                        onProgress = onProgress,
                                    )
                                    if (count > 0) "Downloaded audio for $count chapter(s) of ${course.title}."
                                    else "All available chapter audio is already cached for ${course.title}."
                                }
                            }
                        } else null,
                        onImport = {
                            startImport(editionKey, "Fetching ${course.title}…") { onProgress ->
                                val (book, res) = offlineLibrary.importDuChineseCourse(
                                    course = course,
                                    traditional = duTraditional,
                                    includeTranslations = duTranslations,
                                    includeAudio = duIncludeAudio,
                                    onProgress = onProgress,
                                )
                                val audioNote = if (res.nativeChapters.isNotEmpty()) {
                                    " with ${res.nativeChapters.size} narrated chapter(s)"
                                } else ""
                                "Downloaded ${book.title} (${res.importedChapters}/${res.totalChapters} chapters$audioNote)."
                            }
                        },
                    )
                }
            }

            LiveCatalogueSource.SlowChinese -> {
                if (filteredSlow.isEmpty() && !slowLoading) {
                    item(key = "slow-empty") { Text("No matching Slow Chinese episodes.", color = p.muted) }
                }
                items(filteredSlow, key = { "slow-${it.path}" }) { episode ->
                    val editionKey = "slow_chinese:${episode.path}"
                    val record = editions[editionKey]?.takeIf { it.bookId in importedIds }
                    val isBusy = activeKey == editionKey
                    SlowChineseEpisodeRow(
                        episode = episode,
                        hasSentenceSync = episode.path in slowSyncedPaths,
                        importedRecord = record,
                        busy = isBusy,
                        anyBusy = activeJob != null,
                        onOpen = { record?.let { openImportedById(it.bookId) } },
                        onImport = {
                            startImport(editionKey, "Fetching ${episode.title}…") { onProgress ->
                                val (book, res) = offlineLibrary.importSlowChineseEpisode(
                                    episode = episode,
                                    includeAudio = slowIncludeAudio,
                                    onProgress = onProgress,
                                )
                                val detail = when {
                                    res.hasAudio && res.hasExactTimings -> "with synced narration"
                                    res.hasAudio -> "with podcast audio"
                                    else -> "as transcript"
                                }
                                "Imported ${book.title} $detail."
                            }
                        },
                    )
                }
            }

            LiveCatalogueSource.Duru -> {
                if (filteredDuru.isEmpty()) {
                    item(key = "duru-empty") { Text("No matching 두루책방 books.", color = p.muted) }
                }
                items(filteredDuru, key = { "duru-${it.id}" }) { entry ->
                    val editionKey = "duru:${entry.id}"
                    val importedBookId = entry.sha256.takeIf { it in importedIds }
                        ?: editions[editionKey]?.bookId?.takeIf { it in importedIds }
                    val isBusy = activeKey == editionKey
                    DuruEditionRow(
                        entry = entry,
                        isImported = importedBookId != null,
                        selected = entry.id in selectedDuruIds,
                        onToggleSelected = { checked ->
                            selectedDuruIds = if (checked) selectedDuruIds + entry.id else selectedDuruIds - entry.id
                        },
                        estimate = duruEstimates[entry.id],
                        estimating = estimatingDuruId == entry.id,
                        busy = isBusy,
                        anyBusy = activeJob != null || estimatingDuruId != null,
                        onEstimate = {
                            if (estimatingDuruId == null && activeJob == null) {
                                estimatingDuruId = entry.id
                                statusMessage = null
                                scope.launch {
                                    try {
                                        duruEstimates[entry.id] = offlineLibrary.estimateDuruCoverage(entry)
                                    } catch (cancelled: CancellationException) {
                                        throw cancelled
                                    } catch (err: Exception) {
                                        statusMessage = err.localizedMessage ?: "Could not estimate coverage."
                                        statusFailed = true
                                    } finally {
                                        estimatingDuruId = null
                                    }
                                }
                            }
                        },
                        onOpen = { importedBookId?.let(::openImportedById) },
                        onImport = {
                            startImport(editionKey, "Downloading ${entry.title}…") { onProgress ->
                                val book = offlineLibrary.importDuruEdition(entry, onProgress)
                                "Imported ${book.title} (verified SHA-256, embedded Korean narration)."
                            }
                        },
                    )
                }
            }
        }
    }
    }

    if (showDuSignIn) {
        DuChineseSignInDialog(
            offlineLibrary = offlineLibrary,
            onDismiss = { showDuSignIn = false },
            onSignedIn = { msg ->
                showDuSignIn = false
                statusMessage = msg
                statusFailed = false
            },
        )
    }
}

@Composable
private fun DuChineseCourseRow(
    course: DuChineseCourse,
    importedRecord: CatalogueEditionRecord?,
    otherScript: String?,
    coverage: Pair<Float, String>?,
    estimateError: String?,
    estimating: Boolean,
    canEstimate: Boolean,
    busy: Boolean,
    anyBusy: Boolean,
    loadCover: suspend (String) -> android.graphics.Bitmap?,
    onOpen: () -> Unit,
    onEstimate: () -> Unit,
    onDownloadAudio: (() -> Unit)? = null,
    onImport: () -> Unit,
) {
    val p = LocalYedu.current
    val coverUrl = course.imageUrl?.takeIf { it.isNotBlank() }
    val coverBitmap by produceState<ImageBitmap?>(null, coverUrl) {
        value = if (coverUrl != null) loadCover(coverUrl)?.asImageBitmap() else null
    }
    val meta = buildList {
        add(course.level.label)
        add(course.groupLabel)
        val chCount = course.lessonCount.coerceAtLeast(1)
        add(if (chCount == 1) "1 chapter" else "$chCount chapters")
        if (course.articleFree) add("Free")
    }.joinToString(" · ")
    Column(
        Modifier
            .fillMaxWidth()
            .pageGroup()
            .clip(RoundedCornerShape(12.dp))
            .background(p.mantle)
            .border(1.dp, p.border.soft(0.5f), RoundedCornerShape(12.dp))
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.Top) {
            if (coverUrl != null) {
                Box(
                    Modifier
                        .width(56.dp)
                        .height(74.dp)
                        .clip(RoundedCornerShape(8.dp))
                        .background(p.surface)
                        .border(1.dp, p.border.soft(0.5f), RoundedCornerShape(8.dp)),
                    contentAlignment = Alignment.Center,
                ) {
                    val bmp = coverBitmap
                    if (bmp != null) {
                        Image(
                            bitmap = bmp,
                            contentDescription = course.title,
                            contentScale = ContentScale.Crop,
                            modifier = Modifier.fillMaxSize(),
                        )
                    } else {
                        Text(
                            course.title.take(2),
                            color = p.muted,
                            style = MaterialTheme.typography.labelSmall,
                        )
                    }
                }
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(course.title, style = MaterialTheme.typography.titleMedium)
                Text(meta, color = p.muted, style = MaterialTheme.typography.bodySmall)
                if (coverage != null) {
                    val (pct, note) = coverage
                    val (bandLabel, bandIdx) = remember(pct) { difficultyBandForCoverage(pct) }
                    val bandColor = when (bandIdx) {
                        0 -> p.green
                        1 -> p.tealText
                        2 -> p.yellow
                        3 -> p.peach
                        else -> p.red
                    }
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        StatusBadge(
                            text = "${"%.1f%%".format(pct)} · $bandLabel",
                            accent = bandColor,
                        )
                        Text(note, color = p.muted, style = MaterialTheme.typography.labelSmall)
                    }
                } else if (!estimateError.isNullOrBlank()) {
                    Text(estimateError, color = p.muted, style = MaterialTheme.typography.bodySmall)
                }
                if (otherScript != null) {
                    StatusBadge(text = "In Library ($otherScript)", accent = p.green)
                }
                if (course.description.isNotBlank()) {
                    Text(course.description, color = p.muted, style = MaterialTheme.typography.bodySmall, maxLines = 3)
                }
            }
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            if (importedRecord != null) {
                Button(enabled = !anyBusy, onClick = onOpen) {
                    Symbol(Glyph.Reader, if (!anyBusy) p.onAccent else p.muted, 16)
                    Spacer(Modifier.width(6.dp))
                    Text("Open book")
                }
                if (onDownloadAudio != null) {
                    OutlinedButton(enabled = !anyBusy, onClick = onDownloadAudio) {
                        Symbol(Glyph.Audiobook, if (!anyBusy) p.accentText else p.muted.copy(alpha = 0.45f), 16)
                        Spacer(Modifier.width(6.dp))
                        Text(if (busy) "Downloading…" else "Download audio")
                    }
                }
                OutlinedButton(enabled = !anyBusy, onClick = onImport) {
                    Symbol(Glyph.Refresh, if (!anyBusy) p.accentText else p.muted.copy(alpha = 0.45f), 16)
                    Spacer(Modifier.width(6.dp))
                    Text(if (busy) "Updating…" else "Update edition")
                }
            } else {
                Button(enabled = !anyBusy, onClick = onImport) {
                    Symbol(Glyph.Download, if (!anyBusy) p.onAccent else p.muted, 16)
                    Spacer(Modifier.width(6.dp))
                    Text(if (busy) "Downloading…" else "Download")
                }
                if (canEstimate) {
                    OutlinedButton(enabled = !anyBusy, onClick = onEstimate) {
                        Text(if (estimating) "Estimating…" else "Estimate")
                    }
                }
            }
        }
    }
}

@Composable
private fun SlowChineseEpisodeRow(
    episode: SlowChineseEpisodeEntry,
    hasSentenceSync: Boolean,
    importedRecord: CatalogueEditionRecord?,
    busy: Boolean,
    anyBusy: Boolean,
    onOpen: () -> Unit,
    onImport: () -> Unit,
) {
    val p = LocalYedu.current
    val category = episode.path.substringBefore('/', "").replace('-', ' ')
        .replaceFirstChar { it.uppercase() }
    Column(
        Modifier
            .fillMaxWidth()
            .pageGroup()
            .clip(RoundedCornerShape(12.dp))
            .background(p.mantle)
            .border(1.dp, p.border.soft(0.5f), RoundedCornerShape(12.dp))
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(
            Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(episode.title, style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
            if (hasSentenceSync) {
                Box(
                    Modifier
                        .clip(RoundedCornerShape(8.dp))
                        .background(p.teal.tint(0.16f))
                        .border(1.dp, p.teal.soft(0.45f), RoundedCornerShape(8.dp))
                        .padding(horizontal = 8.dp, vertical = 3.dp),
                ) {
                    Text("Sentence sync", color = p.tealText, style = MaterialTheme.typography.labelSmall)
                }
            }
        }
        if (category.isNotBlank()) {
            Text(category, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if (importedRecord != null) {
                Button(enabled = !anyBusy, onClick = onOpen) {
                    Symbol(Glyph.Reader, if (!anyBusy) p.onAccent else p.muted, 16)
                    Spacer(Modifier.width(6.dp))
                    Text("Open book")
                }
                OutlinedButton(enabled = !anyBusy, onClick = onImport) {
                    Symbol(Glyph.Refresh, if (!anyBusy) p.accentText else p.muted.copy(alpha = 0.45f), 16)
                    Spacer(Modifier.width(6.dp))
                    Text(if (busy) "Updating…" else "Re-import")
                }
            } else {
                Button(enabled = !anyBusy, onClick = onImport) {
                    Symbol(Glyph.Download, if (!anyBusy) p.onAccent else p.muted, 16)
                    Spacer(Modifier.width(6.dp))
                    Text(if (busy) "Importing…" else "Import")
                }
            }
        }
    }
}

@Composable
private fun DuruEditionRow(
    entry: DuruEditionEntry,
    isImported: Boolean,
    selected: Boolean,
    onToggleSelected: (Boolean) -> Unit,
    estimate: DuruCoverageEstimate?,
    estimating: Boolean,
    busy: Boolean,
    anyBusy: Boolean,
    onEstimate: () -> Unit,
    onOpen: () -> Unit,
    onImport: () -> Unit,
) {
    val p = LocalYedu.current
    val sizeMb = "%.1f MB".format(entry.bytes.toDouble() / (1024.0 * 1024.0))
    val meta = buildList {
        add("${entry.tier}단계")
        add(sizeMb)
        add("Narrated EPUB")
    }.joinToString(" · ")
    Column(
        Modifier
            .fillMaxWidth()
            .pageGroup()
            .clip(RoundedCornerShape(12.dp))
            .background(if (selected) p.accent.tint(0.08f) else p.mantle)
            .border(1.dp, if (selected) p.accent.soft(0.55f) else p.border.soft(0.5f), RoundedCornerShape(12.dp))
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            if (!isImported) {
                Checkbox(
                    checked = selected,
                    enabled = !anyBusy,
                    onCheckedChange = onToggleSelected,
                )
            }
            Column(Modifier.weight(1f)) {
                Text(entry.title, style = MaterialTheme.typography.titleMedium)
                Text(meta, color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
        }
        if (entry.credits.isNotBlank()) {
            Text(entry.credits, color = p.muted, style = MaterialTheme.typography.bodySmall, maxLines = 2)
        }
        if (estimate != null) {
            val (bandLabel, _) = difficultyBandForCoverage(estimate.coveragePercent)
            Text(
                "${"%.1f%%".format(estimate.coveragePercent)} known · $bandLabel · ${formatCount(estimate.totalCharacters.toInt())} syllables · ${formatCount(estimate.unknownUniqueWords)} unknown words",
                color = p.tealText,
                style = MaterialTheme.typography.labelMedium,
            )
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if (isImported) {
                Button(enabled = !anyBusy, onClick = onOpen) {
                    Symbol(Glyph.Reader, if (!anyBusy) p.onAccent else p.muted, 16)
                    Spacer(Modifier.width(6.dp))
                    Text("Open book")
                }
            } else {
                Button(enabled = !anyBusy, onClick = onImport) {
                    Symbol(Glyph.Download, if (!anyBusy) p.onAccent else p.muted, 16)
                    Spacer(Modifier.width(6.dp))
                    Text(if (busy) "Downloading…" else "Download")
                }
            }
            OutlinedButton(enabled = !anyBusy, onClick = onEstimate) {
                Text(if (estimating) "Estimating…" else if (estimate != null || isImported) "Re-estimate" else "Estimate coverage")
            }
        }
    }
}

@Composable
private fun DuChineseSignInDialog(
    offlineLibrary: OfflineLibraryModel,
    onDismiss: () -> Unit,
    onSignedIn: (String) -> Unit,
) {
    val scope = rememberCoroutineScope()
    var useCookie by rememberSaveable { mutableStateOf(false) }
    var email by rememberSaveable { mutableStateOf("") }
    val passwordState = rememberTextFieldState()
    var cookieText by rememberSaveable { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var errText by remember { mutableStateOf<String?>(null) }

    AlertDialog(
        onDismissRequest = { if (!busy) onDismiss() },
        title = { Text("Sign in to DuChinese") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                YeduSegmentedControl(
                    options = listOf(false, true),
                    selectedOption = useCookie,
                    label = { if (it) "Session cookie" else "Email & password" },
                    onSelect = { useCookie = it },
                )
                if (!useCookie) {
                    OutlinedTextField(
                        value = email,
                        onValueChange = { email = it },
                        label = { Text("Email") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    OutlinedSecureTextField(
                        state = passwordState,
                        label = { Text("Password") },
                        modifier = Modifier.fillMaxWidth(),
                    )
                } else {
                    OutlinedTextField(
                        value = cookieText,
                        onValueChange = { cookieText = it },
                        label = { Text("_reader-server_session or Cookie header") },
                        maxLines = 4,
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
                Text(
                    "Your session cookie stays on this device and is only sent to duchinese.net.",
                    style = MaterialTheme.typography.bodySmall,
                    color = LocalYedu.current.muted,
                )
                if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
                errText?.let { OperationStatus(it, failed = true) }
            }
        },
        confirmButton = {
            Button(
                enabled = !busy && (if (useCookie) cookieText.isNotBlank() else email.isNotBlank() && passwordState.text.isNotBlank()),
                onClick = {
                    busy = true
                    errText = null
                    scope.launch {
                        try {
                            val state = if (useCookie) {
                                offlineLibrary.signInDuChineseCookie(cookieText)
                            } else {
                                offlineLibrary.signInDuChinesePassword(email, passwordState.text.toString())
                            }
                            onSignedIn("Signed in to DuChinese (${state.email.ifBlank { "active session" }}).")
                        } catch (e: Exception) {
                            errText = e.localizedMessage ?: "Sign-in failed."
                        } finally {
                            busy = false
                        }
                    }
                },
            ) { Text("Sign in") }
        },
        dismissButton = {
            TextButton(enabled = !busy, onClick = onDismiss) { Text("Cancel") }
        },
    )
}
