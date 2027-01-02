package io.github.caocaochan.hanstat

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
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
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.sp
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.AnkiBreakdown
import io.github.caocaochan.hanstat.readerbridge.AnalyzedGrammarRow
import io.github.caocaochan.hanstat.readerbridge.BookAnalysisReport
import io.github.caocaochan.hanstat.readerbridge.BookAnalysisSession
import io.github.caocaochan.hanstat.readerbridge.CoverageMilestone
import io.github.caocaochan.hanstat.readerbridge.EuropeanReadability
import io.github.caocaochan.hanstat.readerbridge.ReadingWordRow
import io.github.caocaochan.hanstat.readerbridge.SuggestedWord
import io.github.caocaochan.hanstat.readerbridge.WordKnowledgeStatus
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt

internal data class PreviewWord(val term: String, val gloss: String, val language: BookLanguage, val initiallyKnown: Boolean = false) {
    val id get() = "${language.tag}:$term"
}

internal val PreviewWords = listOf(
    PreviewWord("渡口", "ferry crossing", BookLanguage.Simplified, true),
    PreviewWord("灯笼", "paper lantern", BookLanguage.Simplified, true),
    PreviewWord("石阶", "stone steps", BookLanguage.Simplified),
    PreviewWord("竹篙", "bamboo pole", BookLanguage.Simplified),
    PreviewWord("河堤", "river embankment", BookLanguage.Simplified),
    PreviewWord("缆桩", "mooring post", BookLanguage.Simplified),
    PreviewWord("竹篮", "bamboo basket", BookLanguage.Simplified, true),
    PreviewWord("清晨", "early morning", BookLanguage.Simplified, true),
    PreviewWord("桂花", "osmanthus", BookLanguage.Traditional, true),
    PreviewWord("窗紙", "paper covering a window", BookLanguage.Traditional),
    PreviewWord("書店", "bookshop", BookLanguage.Traditional, true),
    PreviewWord("矮凳", "low stool", BookLanguage.Traditional),
    PreviewWord("등대", "lighthouse", BookLanguage.Korean, true),
    PreviewWord("발자국", "footprint", BookLanguage.Korean),
    PreviewWord("우체국", "post office", BookLanguage.Korean, true),
    PreviewWord("봉투", "envelope", BookLanguage.Korean),
    PreviewWord("새벽", "dawn", BookLanguage.Korean, true),
)

private enum class AnalysisTab(val title: String) {
    Overview("Overview"), Characters("Characters"), Words("Words"), Sections("Sections"), Names("Names"), Grammar("Grammar"), FromReading("From reading"), Notes("Notes"),
}

private enum class AnalysisWordFilter(val label: String) {
    All("All"),
    Unknown("Unknown"),
    Known("Known"),
    Listed("Listed"),
    AnkiMature("Mature"),
    AnkiYoung("Young"),
    AnkiLearning("Learning"),
    AnkiNew("New"),
}

private enum class AnalysisExportKind(val label: String, val mime: String, val ext: String) {
    OverviewPng("Book overview card (.png)", "image/png", "overview.png"),
    StudyTsv("Study list (.tsv)", "text/tab-separated-values", "study.tsv"),
    WordsCsv("Words (.csv)", "text/csv", "words.csv"),
    SavedWordsCsv("Saved words (.csv)", "text/csv", "saved-words.csv"),
    MasterSavedWordsCsv("Master word list (.csv)", "text/csv", "master-saved-words.csv"),
    CharsCsv("Characters (.csv)", "text/csv", "characters.csv"),
    UnknownTxt("Unknown words (.txt)", "text/plain", "unknown.txt"),
    ReportJson("Full report (.json)", "application/json", "report.json"),
    EpubCopy("EPUB copy (.epub)", "application/epub+zip", "epub"),
}

internal fun difficultyBandForCoverage(coveragePercent: Float): Pair<String, Int> {
    val info = io.github.caocaochan.hanstat.readerbridge.difficultyBandForCoverage(coveragePercent)
    return info.label to info.index.toInt()
}

private data class SectionCount(val index: Int, val title: String, val characters: Int)
private data class WordCount(val word: PreviewWord, val count: Int)
private data class NameCount(val name: String, val count: Int)
private data class SampleAnalysis(
    val characters: List<Pair<String, Int>>,
    val words: List<WordCount>,
    val sections: List<SectionCount>,
    val names: List<NameCount>,
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun BookAnalysisScreen(
    book: LibraryBook,
    offlineLibrary: OfflineLibraryModel,
    known: Set<String>,
    names: Set<String>,
    onKnown: (PreviewWord, Boolean) -> Unit,
    onSelectSession: ((io.github.caocaochan.hanstat.readerbridge.MergedBookSessionRecord) -> Unit)? = null,
    onRemoveSession: ((io.github.caocaochan.hanstat.readerbridge.MergedBookSessionRecord) -> Unit)? = null,
    onOpenReaderAtChapter: ((Int) -> Unit)? = null,
    onOpenAudioExports: (() -> Unit)? = null,
    onAddNames: (Set<String>) -> Unit,
) {
    val imported = book.imported
    if (imported != null) {
        RealBookAnalysisScreen(book, imported, offlineLibrary, onSelectSession, onRemoveSession, onOpenReaderAtChapter, onOpenAudioExports)
    } else {
        SampleBookAnalysisScreen(book, known, names, onKnown, onAddNames)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun RealBookAnalysisScreen(
    book: LibraryBook,
    imported: ImportedBook,
    offlineLibrary: OfflineLibraryModel,
    onSelectSession: ((io.github.caocaochan.hanstat.readerbridge.MergedBookSessionRecord) -> Unit)? = null,
    onRemoveSession: ((io.github.caocaochan.hanstat.readerbridge.MergedBookSessionRecord) -> Unit)? = null,
    onOpenReaderAtChapter: ((Int) -> Unit)? = null,
    onOpenAudioExports: (() -> Unit)? = null,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val vocabVersion = offlineLibrary.vocabVersion
    val vocabState = offlineLibrary.vocabulary

    val savedOverrides = remember(imported.id) { offlineLibrary.analysisOverridesFor(imported.id) }
    var tab by rememberSaveable { mutableStateOf(AnalysisTab.Overview) }
    var query by rememberSaveable { mutableStateOf("") }
    var wordFilter by rememberSaveable { mutableStateOf(AnalysisWordFilter.All) }
    var excluded by rememberSaveable(imported.id) { mutableStateOf(savedOverrides.excludedSections.toIntArray()) }
    var optionsOpen by rememberSaveable { mutableStateOf(false) }
    var inlineLookupWord by remember { mutableStateOf<String?>(null) }
    var exportOpen by rememberSaveable { mutableStateOf(false) }
    var pngPreviewOpen by rememberSaveable { mutableStateOf(false) }
    var pngMode by rememberSaveable { mutableStateOf(BookReportMode.Personal) }
    var pngTheme by rememberSaveable { mutableStateOf(BookReportTheme.Dark) }
    var pendingExport by remember { mutableStateOf<AnalysisExportKind?>(null) }
    var override by rememberSaveable(imported.id) {
        mutableStateOf(savedOverrides.languageOverride?.let { name -> BookLanguage.entries.firstOrNull { it.name == name } })
    }
    var segmenterOverride by rememberSaveable(imported.id) { mutableStateOf(savedOverrides.segmenterOverride) }
    var encodingOverride by rememberSaveable(imported.id) {
        mutableStateOf(savedOverrides.encodingOverride ?: imported.options.encoding.wire.takeIf { imported.options.encoding != ImportEncoding.Auto })
    }
    var reanalyzeNonce by remember { mutableIntStateOf(0) }
    var exportStatus by rememberSaveable { mutableStateOf<String?>(null) }
    var exportFailed by rememberSaveable { mutableStateOf(false) }

    fun persistOverrides(
        nextLang: BookLanguage? = override,
        nextSeg: String? = segmenterOverride,
        nextExcluded: IntArray = excluded,
        nextEnc: String? = encodingOverride,
    ) {
        offlineLibrary.updateBookAnalysisOverrides(
            imported.id,
            BookAnalysisOverrides(
                languageOverride = nextLang?.name,
                segmenterOverride = nextSeg,
                excludedSections = nextExcluded.toList().distinct().sorted(),
                encodingOverride = nextEnc,
            ),
        )
    }

    val ltpState = offlineLibrary.ltpState
    val ltpReady = ltpState == LtpModelState.Ready
    val kiwiState = offlineLibrary.kiwiState
    val kiwiReady = kiwiState == LtpModelState.Ready
    val sudachiState = offlineLibrary.sudachiState
    val sudachiReady = sudachiState == LtpModelState.Ready
    // Names and word lists change the cut; known marks don't.
    val segmentationDigest = remember(vocabVersion) { offlineLibrary.currentVocabMatcher()?.segmentationDigest() }
    val session by produceState<BookAnalysisSession?>(
        null,
        imported.positionKey,
        override,
        segmenterOverride,
        encodingOverride,
        offlineLibrary.preferJieba,
        ltpReady,
        kiwiReady,
        sudachiReady,
        segmentationDigest,
        reanalyzeNonce,
    ) {
        value = offlineLibrary.openBookAnalysis(imported, override, segmenterOverride, encodingOverride)
    }
    // Word discovery: seconds on a novel, so separate from the report.
    val suggestions by produceState<List<SuggestedWord>?>(null, session, excluded) {
        value = null
        val activeSession = session
        val matcher = offlineLibrary.currentVocabMatcher()
        if (activeSession != null && matcher != null) {
            value = withContext(Dispatchers.Default) {
                activeSession.suggestWords(matcher, excluded.map(Int::toUInt))
            }
        }
    }
    val readingWords by produceState<List<ReadingWordRow>?>(null, session, excluded, vocabVersion) {
        val activeSession = session
        val matcher = offlineLibrary.currentVocabMatcher()
        value = if (activeSession == null || matcher == null) null else withContext(Dispatchers.Default) {
            activeSession.readingWords(matcher, excluded.map(Int::toUInt))
        }
    }
    var ticked by remember(suggestions) {
        mutableStateOf(suggestions.orEmpty().filter { it.recommended }.map { it.word }.toSet())
    }
    val report by produceState<BookAnalysisReport?>(null, session, excluded, vocabVersion) {
        val activeSession = session
        val matcher = offlineLibrary.currentVocabMatcher()
        value = if (activeSession == null || matcher == null) {
            null
        } else {
            withContext(Dispatchers.Default) {
                activeSession.report(matcher, excluded.map(Int::toUInt), 0u)
            }
        }
    }
    val effectiveBookLang = report?.let { BookLanguage.fromTag(it.lang) } ?: override ?: book.language
    val europeanReadability by produceState<EuropeanReadability?>(null, session, excluded, effectiveBookLang) {
        val activeSession = session
        value = if (activeSession == null || !effectiveBookLang.isLatin) {
            null
        } else {
            withContext(Dispatchers.Default) {
                activeSession.europeanReadability(excluded.map(Int::toUInt))
            }
        }
    }
    val languageTotals by produceState<LanguageReadingTotals?>(null, report?.lang, offlineLibrary.statsVersion) {
        val langTag = report?.lang ?: return@produceState
        value = offlineLibrary.loadLanguageTotals(BookLanguage.fromTag(langTag))
    }
    val bookTotals by produceState(BookReadingTotals(), imported.id, offlineLibrary.statsVersion) {
        value = offlineLibrary.loadBookTotals(imported.id)
    }
    val mergedSessions by produceState(
        emptyList<io.github.caocaochan.hanstat.readerbridge.MergedBookSessionRecord>(),
        imported.id,
        offlineLibrary.statsVersion,
        offlineLibrary.trackerSettings.sessionMergeGapMinutes,
    ) {
        value = offlineLibrary.loadMergedBookSessions(imported.id)
    }
    val duruCredit = remember(imported.id, offlineLibrary.catalogueEditions) {
        val entries = offlineLibrary.duruEntries()
        entries.firstOrNull { it.sha256.equals(imported.id, ignoreCase = true) }
            ?: offlineLibrary.catalogueEditions.entries
                .firstOrNull { (k, v) -> v.bookId == imported.id && k.startsWith("duru:") }
                ?.let { (k, _) -> entries.firstOrNull { "duru:${it.id}" == k } }
    }
    var customSimCpm by rememberSaveable(imported.id) { mutableStateOf<Int?>(null) }
    val uriHandler = LocalUriHandler.current

    val exportLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("*/*"),
    ) { uri: Uri? ->
        val kind = pendingExport
        pendingExport = null
        val activeSession = session ?: return@rememberLauncherForActivityResult
        val matcher = offlineLibrary.currentVocabMatcher() ?: return@rememberLauncherForActivityResult
        if (uri == null || kind == null) return@rememberLauncherForActivityResult
        scope.launch {
            val result = withContext(Dispatchers.IO) {
                runCatching {
                    val excl = excluded.map(Int::toUInt)
                    if (kind == AnalysisExportKind.OverviewPng) {
                        val rep = report ?: throw IOException("Analysis report is not ready yet.")
                        val repLang = BookLanguage.fromTag(rep.lang)
                        val ts = offlineLibrary.trackerSettings
                        val manualCpm = ts.manualCpm(repLang)
                        val measuredCpm = languageTotals?.measuredCpm30d ?: languageTotals?.speedCpm(ts.speedAudio)
                        val cpm = (manualCpm.takeIf { it > 0 } ?: measuredCpm ?: ts.fallbackSpeed(repLang)).coerceAtLeast(30)
                        val bmp = withContext(Dispatchers.Default) {
                            val bars = io.github.caocaochan.hanstat.readerbridge.computeBookLevelBars(
                                rep.lang,
                                rep.words,
                                rep.characters,
                            )
                            renderBookOverviewImage(book, rep, cpm, p, pngMode, pngTheme, bars)
                        }
                        try {
                            writePng(context.contentResolver, uri, bmp)
                        } finally {
                            bmp.recycle()
                        }
                        "Exported Book overview PNG."
                    } else if (kind == AnalysisExportKind.EpubCopy) {
                        val tmp = java.io.File.createTempFile("yedu-export-", ".epub", context.cacheDir)
                        try {
                            offlineLibrary.exportBookEpub(imported, tmp) {
                                renderTitleCardJpeg(imported.title, imported.language, p)
                            }
                            tmp.inputStream().use { input ->
                                context.contentResolver.openOutputStream(uri)?.use { out ->
                                    input.copyTo(out)
                                } ?: throw IOException("Could not write to the selected file.")
                            }
                        } finally {
                            tmp.delete()
                        }
                        "Exported EPUB copy."
                    } else if (kind == AnalysisExportKind.SavedWordsCsv) {
                        val csv = offlineLibrary.exportSavedWordsCsv(imported.id)
                            ?: throw IOException("No saved words in this book yet.")
                        context.contentResolver.openOutputStream(uri)?.use { out ->
                            out.write(csv.toByteArray(Charsets.UTF_8))
                        } ?: throw IOException("Could not write to the selected file.")
                        "Exported saved words CSV."
                    } else if (kind == AnalysisExportKind.MasterSavedWordsCsv) {
                        val csv = offlineLibrary.exportSavedWordsCsv(null)
                            ?: throw IOException("No saved words across your library yet.")
                        context.contentResolver.openOutputStream(uri)?.use { out ->
                            out.write(csv.toByteArray(Charsets.UTF_8))
                        } ?: throw IOException("Could not write to the selected file.")
                        "Exported master saved words CSV."
                    } else {
                        val content = when (kind) {
                            AnalysisExportKind.StudyTsv -> offlineLibrary.studyListTsv(activeSession, BookLanguage.fromTag(report?.lang ?: imported.language.dictCode), excl)
                            AnalysisExportKind.WordsCsv -> activeSession.wordsCsv(matcher, excl)
                            AnalysisExportKind.CharsCsv -> activeSession.charactersCsv(matcher, excl)
                            AnalysisExportKind.UnknownTxt -> activeSession.unknownWordsTxt(matcher, excl)
                            AnalysisExportKind.ReportJson -> activeSession.fullReportJson(book.title, matcher, excl)
                            AnalysisExportKind.OverviewPng, AnalysisExportKind.EpubCopy, AnalysisExportKind.SavedWordsCsv, AnalysisExportKind.MasterSavedWordsCsv -> ""
                        }
                        context.contentResolver.openOutputStream(uri)?.use { out ->
                            out.write(content.toByteArray(Charsets.UTF_8))
                        } ?: throw IOException("Could not write to the selected file.")
                        "Exported ${kind.label}."
                    }
                }
            }
            result.fold(
                onSuccess = { msg ->
                    exportFailed = false
                    exportStatus = msg
                },
                onFailure = { err ->
                    exportFailed = true
                    exportStatus = err.localizedMessage ?: "Export failed."
                },
            )
        }
    }

    fun launchExport(kind: AnalysisExportKind) {
        exportOpen = false
        exportStatus = null
        pendingExport = kind
        val stem = book.title.replace(Regex("""[\\/:*?"<>|]"""), "_").take(36).ifBlank { "book" }
        val fileName = if (kind == AnalysisExportKind.EpubCopy) "$stem.epub" else "$stem-${kind.ext}"
        try {
            exportLauncher.launch(fileName)
        } catch (_: ActivityNotFoundException) {
            pendingExport = null
            exportFailed = true
            exportStatus = "No Android file picker is available."
        }
    }

    val term = query.trim()
    val current = report
    val levelBars by produceState(
        emptyList<io.github.caocaochan.hanstat.readerbridge.BookLevelBar>(),
        current?.lang,
        current?.words?.size,
        current?.characters?.size,
    ) {
        val rep = current
        value = if (rep == null) emptyList() else withContext(Dispatchers.Default) {
            io.github.caocaochan.hanstat.readerbridge.computeBookLevelBars(
                rep.lang,
                rep.words,
                rep.characters,
            )
        }
    }
    val indexedChars = remember(current?.characters, current?.totalCharacters) {
        val rep = current ?: return@remember emptyList<QuadCharRow>()
        val totalChars = rep.totalCharacters.toDouble().coerceAtLeast(1.0)
        var cum = 0L
        rep.characters.mapIndexed { idx, row ->
            cum += row.count.toLong()
            QuadCharRow(
                rank = idx + 1,
                char = row.character,
                count = row.count.toInt(),
                pct = (row.count.toDouble() / totalChars) * 100.0,
                cumPct = (cum.toDouble() / totalChars) * 100.0,
            )
        }
    }
    val filteredChars = remember(indexedChars, term) {
        if (term.isEmpty()) indexedChars else indexedChars.filter { it.char.contains(term) }
    }
    val indexedWords = remember(current?.words, current?.totalWords) {
        val rep = current ?: return@remember emptyList<IndexedWordRow>()
        val totalW = rep.totalWords.toDouble().coerceAtLeast(1.0)
        var cum = 0L
        rep.words.mapIndexed { idx, row ->
            cum += row.count.toLong()
            IndexedWordRow(
                rank = idx + 1,
                row = row,
                pct = (row.count.toDouble() / totalW) * 100.0,
                cumPct = (cum.toDouble() / totalW) * 100.0,
            )
        }
    }
    val filteredWords = remember(indexedWords, term, wordFilter) {
        indexedWords.filter { entry ->
            val st = entry.row.status
            val statusOk = when (wordFilter) {
                AnalysisWordFilter.All -> true
                AnalysisWordFilter.Unknown -> st == WordKnowledgeStatus.UNKNOWN || st == WordKnowledgeStatus.ANKI_NEW || st == WordKnowledgeStatus.ANKI_LEARNING
                AnalysisWordFilter.Known -> st == WordKnowledgeStatus.KNOWN_LISTED || st == WordKnowledgeStatus.ANKI_YOUNG || st == WordKnowledgeStatus.ANKI_MATURE
                AnalysisWordFilter.Listed -> st == WordKnowledgeStatus.KNOWN_LISTED
                AnalysisWordFilter.AnkiMature -> st == WordKnowledgeStatus.ANKI_MATURE
                AnalysisWordFilter.AnkiYoung -> st == WordKnowledgeStatus.ANKI_YOUNG
                AnalysisWordFilter.AnkiLearning -> st == WordKnowledgeStatus.ANKI_LEARNING
                AnalysisWordFilter.AnkiNew -> st == WordKnowledgeStatus.ANKI_NEW
            }
            statusOk && (term.isEmpty() ||
                entry.row.word.contains(term) ||
                entry.row.badges.any { b -> b.contains(term, ignoreCase = true) })
        }
    }

    val availableTabs = remember(report?.lang, effectiveBookLang) {
        AnalysisTab.entries.filter {
            (it != AnalysisTab.Grammar || report?.lang == "ko") && (it != AnalysisTab.Characters || !effectiveBookLang.isLatin)
        }
    }
    Column(Modifier.fillMaxSize()) {
        YeduTabRow(
            tabs = availableTabs,
            selectedTab = tab,
            label = { it.title },
            onSelect = { tab = it; query = "" },
        )
        PagedLazyColumn(
            modifier = Modifier.weight(1f).fillMaxWidth(),
            contentPadding = PaddingValues(horizontal = 22.dp, vertical = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            if (current == null) {
                item { Text("Analyzing ${book.title}…", color = p.muted) }
                return@PagedLazyColumn
            }
        val reportLang = BookLanguage.fromTag(current.lang)
                val isKorean = reportLang == BookLanguage.Korean
                val isJapanese = reportLang == BookLanguage.Japanese
                val isChinese = reportLang.isChinese
                val activeNames = vocabState.names(reportLang.dictCode).toSet()

        when (tab) {
            AnalysisTab.Overview -> {
                item { SectionHeading(book.title, "Options") { optionsOpen = true } }
                if (!BuildConfig.EREADER_BUILD && isChinese && !ltpReady && current.isFallback) {
                    item {
                        LtpModelPanel(ltpState, offlineLibrary.ltpStore.sizeBytes, offlineLibrary::downloadLtpModel)
                    }
                }
                if (BuildConfig.EREADER_BUILD && isChinese && current.isFallback) {
                    item {
                        Text(
                            "Using fast built-in Chinese matching (${current.analyzerLabel}). Sync this book from desktop 夜读 over LAN or Dropbox for full LTP analysis.",
                            color = p.muted,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
                if (isKorean && !kiwiReady && current.isFallback) {
                    item {
                        KiwiModelPanel(
                            state = kiwiState,
                            sizeBytes = offlineLibrary.kiwiStore.sizeBytes,
                            unpackedBytes = offlineLibrary.kiwiStore.unpackedBytes,
                            onDownload = offlineLibrary::downloadKiwiModel,
                            unsupportedReason = offlineLibrary.kiwiStore.unsupportedReason(),
                        )
                    }
                }
                if (isJapanese && !sudachiReady && current.isFallback) {
                    item {
                        SudachiModelPanel(sudachiState, offlineLibrary.sudachiStore.zipSizeBytes, offlineLibrary.sudachiStore.unpackedSizeBytes, offlineLibrary::downloadSudachiModel)
                    }
                }
                val bestGuessRows = suggestions.orEmpty().filter { it.recommended && it.word !in activeNames }
                val bestGuesses = bestGuessRows.size
                if (bestGuesses > 0) {
                    item {
                        val msg = if (bestGuesses == 1) "1 likely name is" else "${formatCount(bestGuesses)} likely names are"
                        val guessOcc = bestGuessRows.sumOf { it.occurrences.toLong() }
                        val projCov = projectedCoverageExcludingNames(
                            current.totalWords.toLong(),
                            current.knownWordOccurrences.toLong(),
                            guessOcc,
                        )
                        val baseCov = if (current.totalWords > 0u) {
                            (current.knownWordOccurrences.toFloat() / current.totalWords.toFloat()) * 100f
                        } else 0f
                        val liftNote = if (projCov > baseCov + 0.05f) {
                            " (excluding them lifts coverage to ${"%.1f%%".format(projCov)})"
                        } else ""
                        // Not a TextButton: its pill shape clips the ends of a two-line label.
                        Text(
                            "$msg cut wrongly in this book$liftNote. Review them in Names.",
                            color = p.peach,
                            style = MaterialTheme.typography.labelLarge,
                            modifier = Modifier
                                .clip(RoundedCornerShape(8.dp))
                                .clickable(role = Role.Button) { tab = AnalysisTab.Names; query = "" }
                                .padding(vertical = 6.dp),
                        )
                    }
                }
                item {
                    val totalW = current.totalWords.toInt()
                    val knownOcc = current.knownWordOccurrences.toInt()
                    val covPct = if (totalW > 0) (knownOcc.toFloat() / totalW) * 100f else 0f
                    val styleInfo = remember(imported.id, offlineLibrary.statsVersion) {
                        offlineLibrary.loadBookStyleRatingInfos()[imported.id]
                    }
                    val styleW = remember(offlineLibrary.statsVersion) { offlineLibrary.styleWeight() }
                    val effBand = effectiveDifficultyBand(covPct, styleInfo?.styleOffset ?: 0.0)
                    val (bandLabel, bandIdx) = if (effBand != null) {
                        effBand.label to effBand.ordinal
                    } else {
                        difficultyBandForCoverage(covPct)
                    }
                    val bandColor = when (bandIdx) {
                        0 -> p.green
                        1 -> p.teal
                        2 -> p.yellow
                        3 -> p.peach
                        else -> p.red
                    }
                    val langLabel = if (override != null) {
                        override!!.label
                    } else if (reportLang.isChinese && book.language.isChinese) {
                        book.language.label
                    } else {
                        reportLang.label
                    }
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        val analyzerNote = if (current.syncedFrom != null) {
                            "${current.analyzerLabel} (synced from ${current.syncedFrom})"
                        } else {
                            current.analyzerLabel
                        }
                        Row(
                            Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Text(
                                "${book.format} · $langLabel · ${current.includedSections} of ${current.sections.size} sections · $analyzerNote",
                                Modifier.weight(1f),
                                color = p.muted,
                                style = MaterialTheme.typography.bodySmall,
                            )
                            Box(
                                Modifier
                                    .clip(RoundedCornerShape(8.dp))
                                    .background(bandColor.tint(0.16f))
                                    .border(1.dp, bandColor.soft(0.4f), RoundedCornerShape(8.dp))
                                    .padding(horizontal = 8.dp, vertical = 3.dp),
                            ) {
                                Text(bandLabel, style = MaterialTheme.typography.labelSmall, color = bandColor)
                            }
                        }
                        if (styleInfo != null) {
                            val sign = if (styleInfo.styleOffset >= 0.0) "+" else ""
                            Text(
                                "AI Writing Style: ${"%.2f".format(styleInfo.score)} / 9 · style offset ${sign}${"%.1f".format(styleInfo.styleOffset)} pts${styleW?.let { " (weight ${"%.1f".format(it)}×)" }.orEmpty()}",
                                color = p.muted,
                                style = MaterialTheme.typography.bodySmall,
                            )
                        }
                    }
                }
                item {
                    val ts = offlineLibrary.trackerSettings
                    val manualCpm = ts.manualCpm(reportLang)
                    val measuredCpm = languageTotals?.measuredCpm30d ?: languageTotals?.speedCpm(ts.speedAudio)
                    val defaultCpm = (manualCpm.takeIf { it > 0 } ?: measuredCpm ?: ts.fallbackSpeed(reportLang)).coerceIn(50, 800)
                    val cpm = (customSimCpm ?: defaultCpm).coerceIn(50, 800)
                    val estSeconds = ((current.totalCharacters.toDouble() / cpm.toDouble()) * 60.0).roundToInt()
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        if (reportLang.isLatin) {
                            // Its letters say nothing about a book.
                            europeanReadability?.let {
                                Metric(formatCount(it.sentences.toInt()), "Sentences", Modifier.weight(1f))
                                Metric("%.1f".format(it.avgSentenceLen), "Words / sentence", Modifier.weight(1f))
                            }
                        } else {
                            Metric(formatCount(current.totalCharacters.toInt()), reportLang.countUnitPlural.replaceFirstChar { it.uppercase() }, Modifier.weight(1f))
                            Metric(formatCount(current.uniqueCharacters.toInt()), "Unique ${reportLang.countUnitShort}", Modifier.weight(1f))
                        }
                        Metric(formatReadingDuration(estSeconds), "At $cpm ${reportLang.speedUnitShort}", Modifier.weight(1f))
                    }
                }
                item {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Metric(formatCount(current.totalWords.toInt()), "Total words", Modifier.weight(1f))
                        Metric(formatCount(current.uniqueWords.toInt()), "Unique words", Modifier.weight(1f))
                        Metric(formatCount(current.knownUniqueWords.toInt()), "Known unique", Modifier.weight(1f), p.tealText)
                    }
                }
                item {
                    val totalW = current.totalWords.toInt()
                    val knownOcc = current.knownWordOccurrences.toInt()
                    val fraction = if (totalW > 0) knownOcc.toFloat() / totalW else 0f
                    val covPct = fraction * 100f
                    val pctText = "%.1f%%".format(covPct)
                    val (_, bandIdx) = difficultyBandForCoverage(covPct)
                    Text("$pctText word coverage (${formatCount(knownOcc)} of ${formatCount(totalW)} occurrences known)", style = MaterialTheme.typography.titleSmall)
                    Text(
                        "${formatCount(current.knownUniqueWords.toInt())} of ${formatCount(current.uniqueWords.toInt())} unique words known",
                        color = p.muted,
                        style = MaterialTheme.typography.bodySmall,
                    )
                    ProgressLine(fraction, p.teal, Modifier.fillMaxWidth().padding(top = 8.dp))
                    Text(
                        difficultyExplanation(bandIdx, current.coverageMilestones),
                        color = p.muted,
                        style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.padding(top = 6.dp),
                    )
                }
                item {
                    val ts = offlineLibrary.trackerSettings
                    val manualCpm = ts.manualCpm(reportLang)
                    val measuredCpm = languageTotals?.measuredCpm30d ?: languageTotals?.speedCpm(ts.speedAudio)
                    val defaultCpm = (manualCpm.takeIf { it > 0 } ?: measuredCpm ?: ts.fallbackSpeed(reportLang)).coerceIn(50, 800)
                    val activeCpm = (customSimCpm ?: defaultCpm).coerceIn(50, 800)
                    ReadingSpeedAndProgressCard(
                        language = reportLang,
                        totalCharacters = current.totalCharacters.toLong(),
                        progressPct = if (imported.read) 100 else book.progress,
                        bookTotals = bookTotals,
                        goalListening = ts.goalListening,
                        activeCpm = activeCpm,
                        defaultCpm = defaultCpm,
                        onCpmChange = { customSimCpm = it },
                        onResetCpm = { customSimCpm = null },
                    )
                }
                if (mergedSessions.isNotEmpty() && onSelectSession != null) {
                    item {
                        BookReadingSessionsCard(
                            sessions = mergedSessions,
                            language = reportLang,
                            bookTotalChars = current.totalCharacters.toInt(),
                            trackerSettings = offlineLibrary.trackerSettings,
                            onSelectSession = onSelectSession,
                            onRemoveSession = onRemoveSession,
                        )
                    }
                }
                if (current.coverageMilestones.isNotEmpty()) {
                    item { CoverageMilestonesCard(current.coverageMilestones) }
                }
                if (current.words.isNotEmpty() && current.totalWords > 0u) {
                    item { CumulativeCoverageCurveCard(current.words, current.totalWords.toLong()) }
                }
                item {
                    val ab = current.ankiBreakdown
                    val matureOcc = ab.matureOcc.toLong()
                    val youngOcc = ab.youngOcc.toLong()
                    val listedOcc = (current.knownWordOccurrences.toLong() - matureOcc - youngOcc).coerceAtLeast(0L)
                    val learningOcc = ab.learningOcc.toLong()
                    val newOcc = ab.newOcc.toLong()
                    val unknownOcc = (current.totalWords.toLong() - matureOcc - youngOcc - listedOcc - learningOcc - newOcc).coerceAtLeast(0L)
                    if (current.totalWords > 0u) {
                        RunningKnownBreakdownCard(
                            matureOcc = matureOcc,
                            youngOcc = youngOcc,
                            listedOcc = listedOcc,
                            learningOcc = learningOcc,
                            newOcc = newOcc,
                            unknownOcc = unknownOcc,
                        )
                    }
                }
                if (levelBars.isNotEmpty()) {
                    items(levelBars, key = { it.title }) { bar ->
                        BookLevelStackedBarCard(bar)
                    }
                }
                europeanReadability?.let { readMetrics ->
                    item { EuropeanReadabilityCard(readMetrics) }
                }
                item {
                    BookCompositionCard(
                        includedSections = current.includedSections.toInt(),
                        totalSections = current.sections.size,
                        totalCharacters = current.totalCharacters.toLong(),
                        totalWords = current.totalWords.toLong(),
                        uniqueWords = current.uniqueWords.toLong(),
                        language = reportLang,
                    )
                }
                val ankiTotal = current.ankiBreakdown.matureUnique + current.ankiBreakdown.youngUnique +
                    current.ankiBreakdown.learningUnique + current.ankiBreakdown.newUnique
                if (ankiTotal > 0u) {
                    item { AnkiBreakdownCard(current.ankiBreakdown) }
                }
                if (current.wordLengthCounts.sum() > 0u) {
                    item { WordLengthCard(reportLang.wordLengthLabels, current.wordLengthTokens, current.wordLengthCounts, current.totalWords) }
                }
                if (isKorean && current.grammar.isNotEmpty()) {
                    item {
                        KoreanGrammarSummaryCard(
                            grammar = current.grammar,
                            onViewAll = { tab = AnalysisTab.Grammar; query = "" },
                        )
                    }
                }
                if (duruCredit != null) {
                    item {
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .pageGroup()
                                .clip(RoundedCornerShape(14.dp))
                                .background(p.mantle)
                                .border(1.dp, p.border.soft(0.65f), RoundedCornerShape(14.dp))
                                .padding(14.dp),
                            verticalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Text("두루책방 · ${duruCredit.tier}단계", style = MaterialTheme.typography.titleSmall)
                            if (duruCredit.credits.isNotBlank()) {
                                Text(duruCredit.credits, color = p.muted, style = MaterialTheme.typography.bodySmall)
                            }
                            Row(
                                modifier = Modifier
                                    .clip(RoundedCornerShape(6.dp))
                                    .clickable(role = Role.Button) {
                                        quietly { uriHandler.openUri("http://xn--hu1b40go5ck8x.com") }
                                    }
                                    .padding(vertical = 2.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(4.dp),
                            ) {
                                Text(
                                    "Published by Enuma / 두루책방 (CC BY-NC-SA)",
                                    color = p.accentText,
                                    style = MaterialTheme.typography.labelMedium,
                                )
                                Symbol(Glyph.GoToSource, p.accentText, 14)
                            }
                        }
                    }
                }
                item { ActionRow("Review words", "${formatCount(current.words.size)} unique words", Glyph.Words) { tab = AnalysisTab.Words } }
                item {
                    ActionRow("Export…", "PNG card, CSV, TSV, TXT, JSON, EPUB copy & clipboard", Glyph.Export) {
                        exportOpen = true
                    }
                }
                exportStatus?.let { msg ->
                    item { OperationStatus(msg, failed = exportFailed) }
                }
            }

            AnalysisTab.Characters -> {
                val matches = filteredChars
                item { AnalysisSearch("Search ${formatCount(indexedChars.size)} characters", query, { query = it }) }
                item {
                    Text(
                        "${formatCount(matches.size)} character${if (matches.size == 1) "" else "s"}",
                        color = p.muted,
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
                if (matches.isEmpty()) item { Text("No matching characters", color = p.muted) }
                items(matches, key = { it.char }) { row ->
                    val cp = row.char.codePointAt(0)
                    val charSt = offlineLibrary.wordStatus(row.char, reportLang)
                    val charKnown = charSt == WordKnowledgeStatus.KNOWN_LISTED ||
                        charSt == WordKnowledgeStatus.ANKI_YOUNG ||
                        charSt == WordKnowledgeStatus.ANKI_MATURE
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                                Text(row.char, style = MaterialTheme.typography.titleMedium)
                                Text("U+%04X".format(cp), color = p.muted, style = MaterialTheme.typography.labelSmall)
                                StatusBadge(
                                    if (charKnown) "Known" else "Unknown",
                                    accent = if (charKnown) p.tealText else p.red,
                                )
                            }
                            Text(
                                "#${row.rank} · ${"%.2f%%".format(row.pct)} · cum ${"%.1f%%".format(row.cumPct)}",
                                color = p.muted,
                                style = MaterialTheme.typography.bodySmall,
                            )
                        }
                        Text("${formatCount(row.count)}×", style = MaterialTheme.typography.labelLarge, color = p.accentText)
                    }
                    HorizontalDivider(color = p.border)
                }
            }

            AnalysisTab.Words -> {
                val matches = filteredWords
                item { AnalysisSearch("Search ${formatCount(indexedWords.size)} words", query, { query = it }) }
                item {
                    ChipRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        AnalysisWordFilter.entries.forEach { option ->
                            FilterChip(wordFilter == option, { wordFilter = option }, { Text(option.label, maxLines = 1) })
                        }
                    }
                }
                item {
                    Text(
                        "${formatCount(matches.size)} word${if (matches.size == 1) "" else "s"}",
                        color = p.muted,
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
                if (matches.isEmpty()) item { Text("No matching words", color = p.muted) }
                items(matches, key = { it.row.word }) { entry ->
                    val row = entry.row
                    val isKnown = row.status == WordKnowledgeStatus.KNOWN_LISTED ||
                        row.status == WordKnowledgeStatus.ANKI_YOUNG ||
                        row.status == WordKnowledgeStatus.ANKI_MATURE
                    val subtitle = buildList {
                        add("#${entry.rank}")
                        add("${formatCount(row.count.toInt())}× (${"%.2f%%".format(entry.pct)} · cum ${"%.1f%%".format(entry.cumPct)})")
                        addAll(row.badges)
                        when (row.status) {
                            WordKnowledgeStatus.ANKI_MATURE -> add("Anki Mature")
                            WordKnowledgeStatus.ANKI_YOUNG -> add("Anki Young")
                            WordKnowledgeStatus.ANKI_LEARNING -> add("Anki Learning")
                            WordKnowledgeStatus.ANKI_NEW -> add("Anki New")
                            else -> Unit
                        }
                    }.joinToString(" · ")
                    val maker = LocalCardMaker.current
                    val cardScope = rememberCoroutineScope()
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .clickable { inlineLookupWord = row.word },
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Text(row.word, style = MaterialTheme.typography.titleMedium)
                            Text(subtitle, color = p.muted, style = MaterialTheme.typography.bodySmall)
                        }
                        if (maker != null) {
                            GlyphButton(Glyph.AddCard, "Make a card") {
                                cardScope.launch {
                                    val group = offlineLibrary.lookupWord(row.word, reportLang)
                                        .firstOrNull { it.term == row.word }
                                    maker.make(
                                        AnkiCardContext(
                                            word = row.word,
                                            language = reportLang,
                                            bookTitle = book.title,
                                            group = group,
                                            bookId = imported.id,
                                        ),
                                        reportLang,
                                    )
                                }
                            }
                        }
                        if (!isKnown && row.word !in activeNames) {
                            TextButton(onClick = { offlineLibrary.addNames(listOf(row.word), reportLang) }) {
                                Symbol(Glyph.ProperName, p.accentText, 15)
                                Spacer(Modifier.width(4.dp))
                                Text("Name")
                            }
                        }
                        TextButton(onClick = { offlineLibrary.setWordKnown(row.word, reportLang, !isKnown) }) {
                            if (isKnown) {
                                Symbol(Glyph.KnownWord, p.accentText, 15)
                                Spacer(Modifier.width(4.dp))
                            }
                            Text(if (isKnown) "Known" else "Mark known")
                        }
                    }
                    HorizontalDivider(color = p.border)
                }
            }

            AnalysisTab.Sections -> {
                item { SectionHeading("Include in analysis") }
                items(current.sections, key = { it.spine.toInt() }) { section ->
                    val spine = section.spine.toInt()
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Box(Modifier.weight(1f)) {
                            AnalysisCheckRow(
                                title = section.title,
                                detail = if (reportLang.isLatin) "${formatCount(section.characters.toInt())} words"
                                else "${formatCount(section.characters.toInt())} ${reportLang.countUnitPlural} · ${formatCount(section.words.toInt())} words",
                                checked = spine !in excluded,
                            ) { checked ->
                                val next = if (checked) excluded.filter { it != spine }.toIntArray() else excluded + spine
                                excluded = next
                                persistOverrides(nextExcluded = next)
                            }
                        }
                        if (onOpenReaderAtChapter != null) {
                            TextButton(onClick = { onOpenReaderAtChapter(spine) }) {
                                Text("Read", color = p.accentText)
                            }
                        }
                    }
                }
            }

            AnalysisTab.Names -> {
                item { SectionHeading("Name suggestions") }
                item {
                    Text(
                        when {
                            isKorean -> "Proper nouns Kiwi found in the included sections. Saved names count as one word and are left out of difficulty in every book."
                            reportLang == BookLanguage.Japanese -> "Proper nouns Sudachi found in the included sections. Saved names count as one word and are left out of difficulty in every book."
                            reportLang.isLatin -> "Proper nouns found in the included sections. Saved names count as one word and are left out of difficulty in every book."
                            else -> "Words the analyser seems to cut wrongly in this book, mostly names. Saved names count as one word and are left out of difficulty in every book."
                        },
                        color = p.muted,
                    )
                }
                val found = suggestions
                if (found == null) {
                    item { Text("Looking for names in this book…", color = p.muted) }
                } else {
                    val rows = found.filter { it.word !in activeNames }
                    val visible = if (term.isEmpty()) rows else rows.filter { it.word.contains(term) }
                    val selected = ticked.intersect(rows.map { it.word }.toSet())
                    val guesses = rows.count { it.recommended }
                    item {
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Button(
                                onClick = { offlineLibrary.addNames(selected, reportLang) },
                                enabled = selected.isNotEmpty(),
                            ) { Text("Add to names (${selected.size})") }
                            if (guesses > 0) {
                                OutlinedButton(onClick = { ticked = rows.filter { it.recommended }.map { it.word }.toSet() }) {
                                    Text("Tick best guesses")
                                }
                            }
                            OutlinedButton(onClick = { ticked = emptySet() }, enabled = selected.isNotEmpty()) { Text("Untick all") }
                        }
                    }
                    item {
                        val selectedOcc = rows.filter { it.word in selected }.sumOf { it.occurrences.toLong() }
                        val baseCov = if (current.totalWords > 0u) {
                            (current.knownWordOccurrences.toFloat() / current.totalWords.toFloat()) * 100f
                        } else 0f
                        val projCov = projectedCoverageExcludingNames(
                            current.totalWords.toLong(),
                            current.knownWordOccurrences.toLong(),
                            selectedOcc,
                        )
                        val (projBand, _) = difficultyBandForCoverage(projCov)
                        Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                            Text(
                                "${formatCount(rows.size)} suggestion${if (rows.size == 1) "" else "s"}" +
                                    (if (isChinese) " · ${formatCount(guesses)} best guess${if (guesses == 1) "" else "es"}" else "") +
                                    (if (activeNames.isEmpty()) "" else " · ${formatCount(activeNames.size)} saved"),
                                color = p.muted,
                                style = MaterialTheme.typography.bodySmall,
                            )
                            if (selected.isNotEmpty() && selectedOcc > 0L) {
                                Text(
                                    "Excluding ${selected.size} ticked name${if (selected.size == 1) "" else "s"} (${formatCount(selectedOcc.toInt())}×): " +
                                        "${"%.1f%%".format(baseCov)} → ${"%.1f%%".format(projCov)} ($projBand)",
                                    color = p.tealText,
                                    style = MaterialTheme.typography.labelMedium,
                                )
                            }
                        }
                    }
                    if (rows.size > 8) item { AnalysisSearch("Search suggestions", query, { query = it }) }
                    if (rows.isEmpty()) {
                        item { Text("No new name suggestions in these sections", color = p.muted) }
                    }
                    items(visible, key = { it.word }) { row ->
                        AnalysisCheckRow(row.word, suggestionDetail(row, reportLang), row.word in ticked) { checked ->
                            ticked = if (checked) ticked + row.word else ticked - row.word
                        }
                    }
                }
            }

            AnalysisTab.Notes -> {
                item { SectionHeading("Book information") }
                item {
                    val segmenter = when {
                        isKorean && kiwiReady -> "Kiwi"
                        isKorean -> "eojeol count (Kiwi not downloaded)"
                        reportLang == BookLanguage.Japanese -> if (offlineLibrary.sudachiState == LtpModelState.Ready) "Sudachi" else "Sudachi (not downloaded)"
                        reportLang.isLatin -> "Latin tokenizer"
                        segmenterOverride == "jieba" -> "Jieba (book override)"
                        segmenterOverride == "ltp" && ltpReady -> "LTP (book override)"
                        !offlineLibrary.preferJieba && ltpReady -> "LTP"
                        offlineLibrary.preferJieba -> "Jieba (default setting)"
                        else -> "Jieba (LTP not downloaded)"
                    }
                    Text("${book.format} · $segmenter", color = p.muted)
                }
                val notes = buildList {
                    addAll(session?.notes().orEmpty())
                    if (activeNames.isNotEmpty()) add("Your names: ${formatCount(activeNames.size)} applied.")
                }
                if (notes.isEmpty()) item { Text("Nothing to note about this book's text.", color = p.muted) }
                items(notes) { note -> Text("• $note") }
            }

            AnalysisTab.FromReading -> {
                item { SectionHeading("Words from reading") }
                item {
                    Text(
                        "This book's words that marking books read made known, most frequent first. Take one back if you don't know it after all; levels, lists and Anki can still make it known.",
                        color = p.muted,
                    )
                }
                val rows = readingWords
                if (rows == null) {
                    item { Text("Loading…", color = p.muted) }
                } else if (rows.isEmpty()) {
                    item { Text("None yet. Mark finished books as read to learn their frequent words.", color = p.muted) }
                } else {
                    item {
                        val back = rows.count { it.takenBack }
                        Text(
                            "${formatCount(rows.size)} words" + (if (back > 0) " · ${formatCount(back)} taken back" else ""),
                            color = p.muted,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                    item { AnalysisSearch("Search words", query, { query = it }) }
                    val visible = if (term.isEmpty()) rows else rows.filter { it.word.contains(term) }
                    items(visible, key = { "reading/${it.word}" }) { row ->
                        val also = when (row.status) {
                            WordKnowledgeStatus.ANKI_MATURE -> "Anki Mature"
                            WordKnowledgeStatus.ANKI_YOUNG -> "Anki Young"
                            WordKnowledgeStatus.KNOWN_LISTED -> if (row.takenBack) "still known (list, level or mark)" else null
                            else -> null
                        }
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                Text(row.word, style = MaterialTheme.typography.titleMedium, color = if (row.takenBack) p.muted else p.text)
                                Text(
                                    listOfNotNull("${formatCount(row.count.toInt())}×", "taken back".takeIf { row.takenBack }, also).joinToString(" · "),
                                    color = p.muted,
                                    style = MaterialTheme.typography.bodySmall,
                                )
                            }
                            TextButton(onClick = { offlineLibrary.setLearnedWordTakenBack(row.word, reportLang, !row.takenBack) }) {
                                Text(if (row.takenBack) "Restore" else "Take back")
                            }
                        }
                        HorizontalDivider(color = p.border)
                    }
                }
            }

            AnalysisTab.Grammar -> {
                val matches = current.grammar.filter {
                    query.isBlank() || it.form.contains(query.trim()) || grammarForm(it.form, it.tag).contains(query.trim())
                }
                item { SectionHeading("Particles and endings") }
                item {
                    Text(
                        "Kiwi's particles, endings and constructions in the included sections, with the national curriculum grammar level where the list has one.",
                        color = p.muted,
                    )
                }
                if (current.grammar.isEmpty()) {
                    item { Text(if (kiwiReady) "No grammar counted in these sections" else "Download the Kiwi model to count grammar", color = p.muted) }
                } else {
                    item { AnalysisSearch("Search grammar", query) { query = it } }
                }
                items(matches, key = { "${it.form}/${it.tag}" }) { row -> GrammarCountRow(row) }
            }
        }
    }
    }

    if (optionsOpen) {
        YeduSheet(close = { optionsOpen = false }, color = LocalYedu.current.base) {
            PagedColumn(
                modifier = Modifier.fillMaxWidth(),
                inner = Modifier.padding(start = 22.dp, end = 22.dp, bottom = 22.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                SectionHeading("Analysis options", "Done") { optionsOpen = false }
                val visCodes = LocalVisibleLangCodes.current
                val analysisLangs = remember(visCodes, book.language, override) {
                    visibleBookLanguages(
                        visCodes,
                        listOfNotNull(book.language.dictCode, override?.dictCode),
                        BookLanguage.entries,
                    )
                }
                YeduKeyedDropdown(
                    label = "Language",
                    items = listOf(null to "Auto") + analysisLangs.map { it to it.label },
                    selectedKey = override,
                    onSelect = {
                        override = it
                        persistOverrides(nextLang = it)
                    },
                )
                val bookIsChinese = report?.let { BookLanguage.fromTag(it.lang).isChinese }
                    ?: (override ?: book.language).isChinese
                if (bookIsChinese) {
                    Text("Chinese segmenter (this book)", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
                    val segChoices = listOf(null to "Auto", "ltp" to "LTP", "jieba" to "Jieba")
                    YeduSegmentedControl(
                        options = segChoices,
                        selectedOption = segChoices.firstOrNull { it.first == segmenterOverride } ?: segChoices.first(),
                        label = { it.second },
                        onSelect = { (key, _) ->
                            segmenterOverride = key
                            persistOverrides(nextSeg = key)
                        },
                        itemEnabled = { (key, _) -> key != "ltp" || ltpReady },
                    )
                    if (!ltpReady) {
                        Text(
                            "Download the LTP model in Settings › Storage & models to enable per-book LTP override.",
                            color = p.muted,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
                if (imported.format == ImportFormat.TXT) {
                    val selectedEnc = ImportEncoding.entries.firstOrNull {
                        (encodingOverride == null && it == ImportEncoding.Auto) ||
                            encodingOverride.equals(it.wire, ignoreCase = true)
                    } ?: ImportEncoding.Auto
                    YeduKeyedDropdown(
                        label = "Text encoding (TXT)",
                        items = ImportEncoding.entries.map { it to if (it == ImportEncoding.Auto) "Auto" else it.label },
                        selectedKey = selectedEnc,
                        onSelect = { enc ->
                            val nextWire = if (enc == ImportEncoding.Auto) null else enc.wire
                            encodingOverride = nextWire
                            persistOverrides(nextEnc = nextWire)
                            if (imported.options.encoding != enc) {
                                offlineLibrary.update(imported, imported.options.copy(encoding = enc))
                            }
                        },
                    )
                }
                Text(
                    "Language, segmenter, and excluded-section choices are saved for this book.",
                    color = p.muted,
                    style = MaterialTheme.typography.bodySmall,
                )
                HorizontalDivider(color = p.border.soft(0.6f))
                OutlinedButton(
                    onClick = {
                        optionsOpen = false
                        scope.launch {
                            offlineLibrary.reanalyzeBook(imported)
                            reanalyzeNonce++
                        }
                    },
                    modifier = Modifier.fillMaxWidth(),
                ) { Text("Re-analyse this book") }
            }
        }
    }

    inlineLookupWord?.let { lookupWord ->
        val lookupLang = report?.let { BookLanguage.fromTag(it.lang) } ?: book.language
        var groups by remember(lookupWord, lookupLang) { mutableStateOf<List<DictionaryLookupGroup>?>(null) }
        androidx.compose.runtime.LaunchedEffect(lookupWord, lookupLang) {
            groups = withContext(Dispatchers.IO) {
                offlineLibrary.lookupWord(lookupWord, lookupLang)
            }
        }
        YeduSheet(close = { inlineLookupWord = null }, color = LocalYedu.current.base) {
            PagedColumn(
                modifier = Modifier
                    .fillMaxWidth(),
                inner = Modifier
                    .padding(start = 20.dp, end = 20.dp, bottom = 24.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                val st = offlineLibrary.wordStatus(lookupWord, lookupLang)
                val knownNow = st == WordKnowledgeStatus.KNOWN_LISTED ||
                    st == WordKnowledgeStatus.ANKI_YOUNG ||
                    st == WordKnowledgeStatus.ANKI_MATURE
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text(lookupWord, Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
                    TextButton(onClick = { offlineLibrary.setWordKnown(lookupWord, lookupLang, !knownNow) }) {
                        if (knownNow) {
                            Symbol(Glyph.KnownWord, p.accentText, 15)
                            Spacer(Modifier.width(4.dp))
                        }
                        Text(if (knownNow) "Known" else "Mark known")
                    }
                    GlyphButton(Glyph.Close, "Close") { inlineLookupWord = null }
                }
                val loaded = groups
                when {
                    loaded == null -> Text("Looking up…", color = p.muted)
                    loaded.isEmpty() -> Text("No dictionary entries found for “$lookupWord”.", color = p.muted)
                    else -> {
                        for (g in loaded.take(4)) {
                            if (g.readings.isNotEmpty()) {
                                Text(g.readings.joinToString(" · "), color = p.accentText, style = MaterialTheme.typography.titleSmall)
                            }
                            for (e in g.senses) {
                                Text(e.dictionaryTitle, style = MaterialTheme.typography.labelMedium, color = p.muted)
                                val plain = e.glosses.joinToString("\n")
                                if (plain.isNotBlank()) {
                                    Text(plain.take(600), style = MaterialTheme.typography.bodyMedium)
                                }
                            }
                            HorizontalDivider(color = p.border.soft(0.5f))
                        }
                    }
                }
            }
        }
    }

    if (pngPreviewOpen && current != null) {
        val rep = current
        val previewBmp by produceState<androidx.compose.ui.graphics.ImageBitmap?>(null, rep, pngMode, pngTheme) {
            value = withContext(Dispatchers.Default) {
                val repLang = BookLanguage.fromTag(rep.lang)
                val ts = offlineLibrary.trackerSettings
                val manualCpm = ts.manualCpm(repLang)
                val measuredCpm = languageTotals?.measuredCpm30d ?: languageTotals?.speedCpm(ts.speedAudio)
                val cpm = (manualCpm.takeIf { it > 0 } ?: measuredCpm ?: ts.fallbackSpeed(repLang)).coerceAtLeast(30)
                val bars = io.github.caocaochan.hanstat.readerbridge.computeBookLevelBars(rep.lang, rep.words, rep.characters)
                renderBookOverviewImage(book, rep, cpm, p, pngMode, pngTheme, bars).asImageBitmap()
            }
        }
        YeduSheet(close = { pngPreviewOpen = false }, color = LocalYedu.current.base) {
            PagedColumn(
                modifier = Modifier
                    .fillMaxWidth(),
                inner = Modifier
                    .padding(start = 20.dp, end = 20.dp, bottom = 24.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                SectionHeading("Book report card preview", "Close") { pngPreviewOpen = false }
                YeduSegmentedControl(BookReportMode.entries, pngMode, { it.label }, { pngMode = it })
                YeduSegmentedControl(BookReportTheme.entries, pngTheme, { it.label }, { pngTheme = it })
                val bmp = previewBmp
                if (bmp != null) {
                    androidx.compose.foundation.Image(
                        bitmap = bmp,
                        contentDescription = "Book report preview",
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(12.dp))
                            .border(1.dp, p.border, RoundedCornerShape(12.dp)),
                    )
                } else {
                    Text("Rendering preview…", color = p.muted)
                }
                Button(
                    onClick = {
                        pngPreviewOpen = false
                        launchExport(AnalysisExportKind.OverviewPng)
                    },
                    modifier = Modifier.fillMaxWidth(),
                ) { Text("Save PNG…") }
            }
        }
    }

    if (exportOpen) {
        YeduSheet(close = { exportOpen = false }, color = LocalYedu.current.base) {
            PagedColumn(
                modifier = Modifier.fillMaxWidth(),
                inner = Modifier.padding(start = 22.dp, end = 22.dp, bottom = 26.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                SectionHeading("Export book analysis", "Close") { exportOpen = false }
                ActionRow("Book overview card (.png)", "Preview & customize General/Personal mode + 4 themes", Glyph.Picture) {
                    exportOpen = false
                    pngPreviewOpen = true
                }
                ActionRow("Unknown study list (.tsv)", "Unknown words with counts, frequency ranks and the first paragraph each is in", Glyph.WordList) {
                    launchExport(AnalysisExportKind.StudyTsv)
                }
                ActionRow("Words (.csv)", "All words with rank, count, %, cumulative %, status, levels", Glyph.Words) {
                    launchExport(AnalysisExportKind.WordsCsv)
                }
                ActionRow("Saved words (.csv)", "Words saved from the lookup popup in this book", Glyph.SaveWord) {
                    launchExport(AnalysisExportKind.SavedWordsCsv)
                }
                ActionRow("Master word list (.csv)", "All saved words across every book in your library", Glyph.WordList) {
                    launchExport(AnalysisExportKind.MasterSavedWordsCsv)
                }
                if (onOpenAudioExports != null) {
                    ActionRow("Audio package (.hbook) & Audiobook", "Export synced .hbook bundle or MP3/Opus + subtitles", Glyph.Audiobook) {
                        exportOpen = false
                        onOpenAudioExports()
                    }
                }
                if (!effectiveBookLang.isLatin) ActionRow("Characters (.csv)", "All characters with Unicode codepoint, count, %, cumulative %", Glyph.Hanzi) {
                    launchExport(AnalysisExportKind.CharsCsv)
                }
                ActionRow("Unknown words (.txt)", "One unknown word per line in frequency order", Glyph.MarkUnknown) {
                    launchExport(AnalysisExportKind.UnknownTxt)
                }
                ActionRow("Full report (.json)", "Complete structured analysis report", Glyph.Export) {
                    launchExport(AnalysisExportKind.ReportJson)
                }
                if (imported.format == ImportFormat.EPUB) {
                    ActionRow("EPUB file (.epub)", "Save a copy with your chosen cover and book details", Glyph.SaveFile) {
                        launchExport(AnalysisExportKind.EpubCopy)
                    }
                }
                HorizontalDivider(color = p.border.soft(0.6f))
                ActionRow("Copy unique words", "Copy all unique words in frequency order", Glyph.Copy) {
                    exportOpen = false
                    val activeSession = session ?: return@ActionRow
                    scope.launch {
                        val text = withContext(Dispatchers.Default) {
                            activeSession.uniqueWordsText(excluded.map(Int::toUInt))
                        }
                        val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                        cm?.setPrimaryClip(ClipData.newPlainText("Unique words", text))
                        exportFailed = false
                        exportStatus = "Copied ${formatCount(text.lineSequence().count { it.isNotEmpty() })} unique words."
                    }
                }
                if (!effectiveBookLang.isLatin) ActionRow("Copy unique characters", "Copy all unique characters in frequency order", Glyph.Copy) {
                    exportOpen = false
                    val activeSession = session ?: return@ActionRow
                    val matcher = offlineLibrary.currentVocabMatcher() ?: return@ActionRow
                    scope.launch {
                        val text = withContext(Dispatchers.Default) {
                            activeSession.uniqueCharsText(matcher, excluded.map(Int::toUInt))
                        }
                        val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                        cm?.setPrimaryClip(ClipData.newPlainText("Unique characters", text))
                        exportFailed = false
                        exportStatus = "Copied ${formatCount(text.length)} unique characters."
                    }
                }
            }
        }
    }
}

private data class QuadCharRow(val rank: Int, val char: String, val count: Int, val pct: Double, val cumPct: Double)
private data class IndexedWordRow(val rank: Int, val row: io.github.caocaochan.hanstat.readerbridge.AnalyzedWordRow, val pct: Double, val cumPct: Double)

internal fun projectedCoverageExcludingNames(
    totalWords: Long,
    knownOccurrences: Long,
    excludedNameOccurrences: Long,
): Float = io.github.caocaochan.hanstat.readerbridge.projectedCoverageExcludingNames(
    totalWords.coerceAtLeast(0L).toULong(),
    knownOccurrences.coerceAtLeast(0L).toULong(),
    excludedNameOccurrences.coerceAtLeast(0L).toULong(),
)

internal fun difficultyExplanation(bandIdx: Int, milestones: List<CoverageMilestone>): String {
    val base = io.github.caocaochan.hanstat.readerbridge.difficultyExplanationForIndex(
        bandIdx.coerceIn(0, 4).toUByte(),
    )
    val nextTarget = milestones.firstOrNull { !it.alreadyReached && it.wordsNeeded > 0u }
    return if (nextTarget != null) {
        val needed = nextTarget.wordsNeeded.toInt()
        val noun = if (needed == 1) "word" else "words"
        "$base Learn ${formatCount(needed)} more frequent $noun to reach ${nextTarget.targetPercent}%."
    } else {
        base
    }
}

@Composable
private fun ReadingSpeedAndProgressCard(
    language: BookLanguage,
    totalCharacters: Long,
    progressPct: Int,
    bookTotals: BookReadingTotals,
    goalListening: Boolean,
    activeCpm: Int,
    defaultCpm: Int,
    onCpmChange: (Int) -> Unit,
    onResetCpm: () -> Unit,
) {
    val p = LocalYedu.current
    val totalEstSecs = if (totalCharacters > 0L) {
        ((totalCharacters.toDouble() / activeCpm.coerceAtLeast(30).toDouble()) * 60.0).roundToInt()
    } else 0
    val remainingChars = ((totalCharacters * (100 - progressPct.coerceIn(0, 100))) / 100.0).roundToInt()
    val remainingSecs = if (remainingChars > 0) {
        ((remainingChars.toDouble() / activeCpm.coerceAtLeast(30).toDouble()) * 60.0).roundToInt()
    } else 0
    val spentSecs = bookTotals.effectiveSeconds(goalListening)
    val spentChars = bookTotals.effectiveChars(goalListening)
    val hasProgress = spentSecs > 0 || progressPct > 0

    Column(
        Modifier
            .fillMaxWidth()
            .pageGroup()
            .clip(RoundedCornerShape(14.dp))
            .background(p.mantle)
            .border(1.dp, p.border.soft(0.65f), RoundedCornerShape(14.dp))
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text("Reading time & speed", style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
            if (activeCpm != defaultCpm) {
                TextButton(
                    onClick = onResetCpm,
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                ) { Text("Reset ($defaultCpm)") }
            }
        }
        if (hasProgress) {
            val readSoFarParts = buildList {
                add("${progressPct.coerceIn(0, 100)}% read")
                if (spentSecs > 0) add("${formatReadingDuration(spentSecs)} spent")
                if (spentChars > 0) add("${formatCompactCount(spentChars.toLong())} ${language.countUnitShort}")
                if (progressPct < 100 && remainingSecs > 0) add("~${formatReadingDuration(remainingSecs)} left")
            }.joinToString(" · ")
            Text("Read so far: $readSoFarParts", color = p.tealText, style = MaterialTheme.typography.labelMedium)
        } else if (totalEstSecs > 0) {
            Text(
                "Estimated full read: ${formatReadingDuration(totalEstSecs)} at $activeCpm ${language.countUnitShort}/min",
                color = p.muted,
                style = MaterialTheme.typography.bodySmall,
            )
        }
        NumericSliderHeader(
            label = "Reading speed",
            displayValue = "$activeCpm ${language.speedUnitShort}",
            initialInput = activeCpm.toString(),
            rangeHint = "50–800 ${language.countUnitShort}/min",
            min = 50f,
            max = 800f,
            step = 10f,
            allowDecimal = false,
            small = true,
            onCommit = { onCpmChange(it.roundToInt().coerceIn(50, 800)) },
        )
        YeduSlider(
            state = rememberSyncedSliderState(activeCpm.toFloat(), 50f..800f),
            onValueChange = { onCpmChange((it / 10f).roundToInt() * 10) },
        )
    }
}

@Composable
private fun EuropeanReadabilityCard(r: EuropeanReadability) {
    val p = LocalYedu.current
    Column(
        Modifier
            .fillMaxWidth()
            .pageGroup()
            .clip(RoundedCornerShape(14.dp))
            .background(p.mantle)
            .border(1.dp, p.border.soft(0.65f), RoundedCornerShape(14.dp))
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text("Readability", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Metric("%.1f".format(r.primaryScore), r.primaryName, Modifier.weight(1f))
            if (r.secondaryName.isNotEmpty() && r.secondaryName != "LIX") {
                Metric("%.1f".format(r.secondaryScore), r.secondaryName, Modifier.weight(1f))
            }
            if (r.primaryName != "LIX") Metric("%.1f".format(r.lix), "LIX", Modifier.weight(1f))
        }
        Text(
            "${"%.1f".format(r.avgSentenceLen)} words/sentence · ${"%.2f".format(r.avgSyllablesPerWord)} syllables/word · ${formatCount(r.sentences.toInt())} sentences",
            color = p.muted,
            style = MaterialTheme.typography.bodySmall,
        )
    }
}

@Composable
private fun BookCompositionCard(
    includedSections: Int,
    totalSections: Int,
    totalCharacters: Long,
    totalWords: Long,
    uniqueWords: Long,
    language: BookLanguage,
) {
    val p = LocalYedu.current
    val avgCharsPerSection = if (includedSections > 0) (totalCharacters / includedSections).toInt() else 0
    val avgWordLen = if (totalWords > 0L) totalCharacters.toDouble() / totalWords.toDouble() else 0.0
    val avgRepeats = if (uniqueWords > 0L) totalWords.toDouble() / uniqueWords.toDouble() else 0.0
    val unitLabel = language.countUnitShort
    Column(
        Modifier
            .fillMaxWidth()
            .pageGroup()
            .clip(RoundedCornerShape(14.dp))
            .background(p.mantle)
            .border(1.dp, p.border.soft(0.65f), RoundedCornerShape(14.dp))
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text("Composition & structure", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
        Text(
            "Sections: $includedSections of $totalSections · ~${formatCount(avgCharsPerSection)} $unitLabel / section",
            color = p.muted,
            style = MaterialTheme.typography.bodySmall,
        )
        Text(
            (if (language.isLatin) "" else "Avg word length: ${"%.2f".format(avgWordLen)} $unitLabel · ") +
                "Avg repetition: ${"%.1f".format(avgRepeats)}× per unique word",
            color = p.muted,
            style = MaterialTheme.typography.bodySmall,
        )
    }
}

@Composable
private fun KoreanGrammarSummaryCard(
    grammar: List<AnalyzedGrammarRow>,
    onViewAll: () -> Unit,
) {
    val p = LocalYedu.current
    val totalOccurrences = grammar.sumOf { it.count.toLong() }
    Column(
        Modifier
            .fillMaxWidth()
            .pageGroup()
            .clip(RoundedCornerShape(14.dp))
            .background(p.mantle)
            .border(1.dp, p.border.soft(0.65f), RoundedCornerShape(14.dp))
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("Korean grammar", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
                Text(
                    "${formatCount(grammar.size)} unique patterns · ${formatCount(totalOccurrences.toInt())} occurrences",
                    color = p.muted,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            TextButton(
                onClick = onViewAll,
                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
            ) { Text("View all") }
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            grammar.take(6).forEach { row ->
                val label = grammarForm(row.form, row.tag)
                Box(
                    Modifier
                        .clip(RoundedCornerShape(8.dp))
                        .tile(p.surface, RoundedCornerShape(8.dp))
                        .padding(horizontal = 9.dp, vertical = 4.dp),
                ) {
                    Text(
                        "$label · ${formatCount(row.count.toInt())}×",
                        style = MaterialTheme.typography.labelSmall,
                        color = p.text,
                    )
                }
            }
        }
    }
}

@Composable
private fun CoverageMilestonesCard(milestones: List<CoverageMilestone>) {
    val p = LocalYedu.current
    Column(
        Modifier
            .fillMaxWidth()
            .pageGroup()
            .clip(RoundedCornerShape(14.dp))
            .background(p.mantle)
            .border(1.dp, p.border.soft(0.65f), RoundedCornerShape(14.dp))
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text("Coverage milestones", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
        Text("Top book words and unknown words remaining to reach each target", color = p.muted, style = MaterialTheme.typography.bodySmall)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            milestones.forEach { m ->
                Column(
                    Modifier
                        .clip(RoundedCornerShape(10.dp))
                        .tile(p.surface, RoundedCornerShape(10.dp))
                        .padding(horizontal = 10.dp, vertical = 7.dp),
                ) {
                    Text("${m.targetPercent}%", style = MaterialTheme.typography.labelLarge, color = p.accentText)
                    if (m.alreadyReached) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Symbol(Glyph.Complete, p.green, 14)
                            Text("Reached", style = MaterialTheme.typography.bodySmall, color = p.green)
                        }
                    } else {
                        Text(
                            "+${formatCount(m.wordsNeeded.toInt())}",
                            style = MaterialTheme.typography.bodySmall,
                            color = p.text,
                        )
                    }
                    if (m.totalBookWords > 0u) {
                        Text(
                            "top ${formatCount(m.totalBookWords.toInt())}",
                            style = MaterialTheme.typography.labelSmall,
                            color = p.muted,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun AnkiBreakdownCard(anki: AnkiBreakdown) {
    val p = LocalYedu.current
    val total = (anki.matureUnique + anki.youngUnique + anki.learningUnique + anki.newUnique + anki.unseenUnique).toFloat().coerceAtLeast(1f)
    val segments = listOf(
        Triple("Mature", anki.matureUnique.toInt(), p.green),
        Triple("Young", anki.youngUnique.toInt(), p.teal),
        Triple("Learning", anki.learningUnique.toInt(), p.yellow),
        Triple("New", anki.newUnique.toInt(), p.blue),
        Triple("Other", anki.unseenUnique.toInt(), p.border),
    )
    Column(
        Modifier
            .fillMaxWidth()
            .pageGroup()
            .clip(RoundedCornerShape(14.dp))
            .background(p.mantle)
            .border(1.dp, p.border.soft(0.65f), RoundedCornerShape(14.dp))
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text("Anki status breakdown", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
        Row(Modifier.fillMaxWidth().height(8.dp).clip(RoundedCornerShape(4.dp))) {
            segments.forEach { (_, count, color) ->
                if (count > 0) {
                    Box(Modifier.weight(count / total).height(8.dp).background(color))
                }
            }
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            segments.filter { it.second > 0 }.forEach { (label, count, color) ->
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                    Box(Modifier.clip(RoundedCornerShape(3.dp)).background(color).height(8.dp).padding(horizontal = 4.dp))
                    Text("$label ${formatCount(count)}", style = MaterialTheme.typography.labelSmall, color = p.muted)
                }
            }
        }
    }
}

@Composable
private fun WordLengthCard(labels: List<String>, tokens: List<UInt>, uniqueCounts: List<UInt>, totalWords: UInt) {
    val p = LocalYedu.current
    val useTokens = tokens.size >= 5 && tokens.any { it > 0u }
    val primary = if (useTokens) tokens else uniqueCounts
    val denom = (if (useTokens) totalWords else uniqueCounts.sum()).toFloat().coerceAtLeast(1f)
    Column(
        Modifier
            .fillMaxWidth()
            .pageGroup()
            .clip(RoundedCornerShape(14.dp))
            .background(p.mantle)
            .border(1.dp, p.border.soft(0.65f), RoundedCornerShape(14.dp))
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text("Word length distribution", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
        labels.forEachIndexed { idx, label ->
            val n = primary.getOrNull(idx)?.toInt() ?: 0
            val uniq = uniqueCounts.getOrNull(idx)?.toInt() ?: 0
            val frac = (n / denom).coerceIn(0f, 1f)
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(label, Modifier.padding(end = 2.dp), style = MaterialTheme.typography.labelSmall, color = p.muted)
                ProgressLine(frac, p.accent, Modifier.weight(1f))
                Text(
                    if (useTokens) "${(frac * 100f).roundToInt()}% · ${formatCount(uniq)} uniq" else "${formatCount(n)} (${(frac * 100f).roundToInt()}%)",
                    style = MaterialTheme.typography.labelSmall,
                    color = p.muted,
                )
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SampleBookAnalysisScreen(
    book: LibraryBook,
    known: Set<String>,
    names: Set<String>,
    onKnown: (PreviewWord, Boolean) -> Unit,
    onAddNames: (Set<String>) -> Unit,
) {
    val p = LocalYedu.current
    var tab by rememberSaveable { mutableStateOf(AnalysisTab.Overview) }
    var query by rememberSaveable { mutableStateOf("") }
    var excluded by rememberSaveable { mutableStateOf(intArrayOf()) }
    var unselectedNames by rememberSaveable { mutableStateOf<List<String>>(arrayListOf()) }
    var optionsOpen by rememberSaveable { mutableStateOf(false) }
    var inlineLookupWord by remember { mutableStateOf<String?>(null) }
    var override by rememberSaveable { mutableStateOf<BookLanguage?>(null) }
    var segmenter by rememberSaveable { mutableStateOf("Auto") }
    var encoding by rememberSaveable { mutableStateOf("Auto") }
    val language = override ?: book.language
    val current by produceState<SampleAnalysis?>(null, book, language, excluded) {
        value = withContext(Dispatchers.Default) { analyzeSample(book, language, excluded.toSet()) }
    }
    val analysis = current
    val term = query.trim()

    val sampleTabs = remember {
        AnalysisTab.entries.filter { it != AnalysisTab.Grammar && it != AnalysisTab.FromReading && it != AnalysisTab.Notes }
    }
    Column(Modifier.fillMaxSize()) {
        YeduTabRow(
            tabs = sampleTabs,
            selectedTab = tab,
            label = { it.title },
            onSelect = { tab = it; query = "" },
        )
        PagedLazyColumn(
            modifier = Modifier.weight(1f).fillMaxWidth(),
            contentPadding = PaddingValues(horizontal = 22.dp, vertical = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            if (analysis == null) {
                item { Text("Preparing sample analysis…", color = p.muted) }
                return@PagedLazyColumn
            }
        when (tab) {
            AnalysisTab.Overview -> {
                item { SectionHeading(book.title, "Analysis options") { optionsOpen = true } }
                item { Text("Sample analysis · ${language.label}", color = p.muted) }
                item {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Metric(analysis.characters.sumOf { it.second }.toString(), if (language.isLatin) "Letters" else "Characters", Modifier.weight(1f))
                        Metric(analysis.sections.count { it.index !in excluded }.toString(), "Included sections", Modifier.weight(1f))
                    }
                }
                item {
                    val tracked = analysis.words.sumOf { it.count }
                    val knownOccurrences = analysis.words.filter { it.word.id in known }.sumOf { it.count }
                    val fraction = if (tracked > 0) knownOccurrences.toFloat() / tracked else 0f
                    Text("$knownOccurrences of $tracked tracked word occurrences known", style = MaterialTheme.typography.titleSmall)
                    ProgressLine(fraction, p.teal, Modifier.fillMaxWidth().padding(top = 8.dp))
                }
                item { ActionRow("Review tracked words", glyph = Glyph.Words) { tab = AnalysisTab.Words } }
            }
            AnalysisTab.Characters -> {
                item { AnalysisSearch("Search characters", query, { query = it }) }
                val matches = analysis.characters.filter { it.first.contains(term) }
                if (matches.isEmpty()) item { Text("No matching characters", color = p.muted) }
                items(matches, key = { it.first }) { (character, count) ->
                    AnalysisCountRow(character, count.toString())
                }
            }
            AnalysisTab.Words -> {
                item { AnalysisSearch("Search tracked words", query, { query = it }) }
                val matches = analysis.words.filter { it.word.term.contains(term) || it.word.gloss.contains(term, true) }
                if (matches.isEmpty()) item { Text("No matching tracked words", color = p.muted) }
                items(matches, key = { it.word.id }) { (word, count) ->
                    val isKnown = word.id in known
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(word.term, style = MaterialTheme.typography.titleMedium)
                            Text("${word.gloss} · $count", color = p.muted, style = MaterialTheme.typography.bodySmall)
                        }
                        TextButton(onClick = { onKnown(word, !isKnown) }) {
                            Text(if (isKnown) "Known" else "Mark known")
                        }
                    }
                    HorizontalDivider(color = p.border)
                }
            }
            AnalysisTab.Sections -> {
                item { SectionHeading("Include in analysis") }
                items(analysis.sections, key = { it.index }) { section ->
                    AnalysisCheckRow(section.title, "${section.characters} ${if (language.isLatin) "letters" else "characters"}", section.index !in excluded) { checked ->
                        excluded = if (checked) excluded.filter { it != section.index }.toIntArray() else excluded + section.index
                    }
                }
            }
            AnalysisTab.Names -> {
                val suggestions = analysis.names.filter { it.name !in names }
                val selected = suggestions.map { it.name }.toSet() - unselectedNames.toSet()
                item { SectionHeading("Name suggestions") }
                if (suggestions.isEmpty()) item { Text("No new name suggestions in these sections", color = p.muted) }
                items(suggestions, key = { it.name }) { name ->
                    AnalysisCheckRow(name.name, "${name.count} occurrences", name.name in selected) { checked ->
                        unselectedNames = ArrayList(if (checked) unselectedNames - name.name else unselectedNames + name.name)
                    }
                }
                if (suggestions.isNotEmpty()) item {
                    Button(onClick = { onAddNames(selected) }, enabled = selected.isNotEmpty()) { Text("Add to names and terms") }
                }
            }

            AnalysisTab.Grammar, AnalysisTab.FromReading, AnalysisTab.Notes -> Unit
        }
    }
    }

    if (optionsOpen) {
        YeduSheet(close = { optionsOpen = false }, color = LocalYedu.current.base) {
            PagedColumn(
                modifier = Modifier.fillMaxWidth(),
                inner = Modifier.padding(start = 22.dp, end = 22.dp, bottom = 22.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                SectionHeading("Analysis options", "Done") { optionsOpen = false }
                val visCodes = LocalVisibleLangCodes.current
                val analysisLangs = remember(visCodes, book.language, override) {
                    visibleBookLanguages(
                        visCodes,
                        listOfNotNull(book.language.dictCode, override?.dictCode),
                        BookLanguage.entries,
                    )
                }
                YeduKeyedDropdown(
                    label = "Language",
                    items = listOf(null to "Auto") + analysisLangs.map { it to it.label },
                    selectedKey = override,
                    onSelect = { override = it },
                )
                if (language.isChinese) {
                    AnalysisChoices("Segmenter", listOf("Auto", "LTP", "jieba"), segmenter) { segmenter = it }
                }
                if (book.format == "TXT") {
                    AnalysisChoices("TXT encoding", listOf("Auto", "UTF-8", "EUC-KR", "GB18030"), encoding) { encoding = it }
                }
                Text("Model and encoding choices are saved for this preview.", color = p.muted, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

/** Occurrences, how often the cut got it wrong, and the desktop's note. */
private fun suggestionDetail(row: SuggestedWord, language: BookLanguage): String = buildList {
    add("${formatCount(row.occurrences.toInt())}×")
    if (language.isChinese && row.occurrences > 0u) {
        val pct = (row.splitOccurrences.toDouble() * 100.0 / row.occurrences.toDouble()).roundToInt()
        add("cut wrongly ${formatCount(row.splitOccurrences.toInt())} ($pct%)")
    }
    when {
        row.recommended -> add("best guess")
        row.inDictionary -> add("common word")
        language.isChinese && row.splitOccurrences == row.occurrences -> add("always cut apart")
    }
}.joinToString(" · ")

@Composable
internal fun AnalysisSearch(label: String, text: String, onChange: (String) -> Unit) {
    val p = LocalYedu.current
    OutlinedTextField(
        value = text,
        onValueChange = onChange,
        modifier = Modifier.fillMaxWidth(),
        singleLine = true,
        label = { Text(label) },
        leadingIcon = { Symbol(Glyph.Find, p.muted, 18) },
        trailingIcon = if (text.isNotEmpty()) {
            { GlyphButton(Glyph.Close, "Clear") { onChange("") } }
        } else null,
    )
}

@Composable
internal fun AnalysisChoices(title: String, choices: List<String>, selected: String, onChange: (String) -> Unit) {
    if (BuildConfig.EREADER_BUILD) return EInkChoices(title, choices.map { it to it }, selected, onChoose = onChange)
    Text(title, style = MaterialTheme.typography.titleSmall)
    if (choices.size in 2..4 && choices.maxOf { it.length } <= 28 && choices.sumOf { it.length } <= 58) {
        YeduSegmentedControl(choices, selected, { it }, onChange)
    } else {
        ChipRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            choices.forEach { choice -> FilterChip(selected == choice, { onChange(choice) }, { Text(choice, maxLines = 1) }) }
        }
    }
}

@Composable
internal fun AnalysisCheckRow(title: String, detail: String?, checked: Boolean, onChange: (Boolean) -> Unit) {
    val p = LocalYedu.current
    Row(
        Modifier.fillMaxWidth().toggleable(checked, role = Role.Checkbox, onValueChange = onChange)
            .padding(vertical = if (BuildConfig.EREADER_BUILD) 4.dp else 10.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Checkbox(checked, onCheckedChange = null)
        Column {
            Text(title, style = MaterialTheme.typography.titleSmall)
            detail?.let { Text(it, color = p.muted, style = MaterialTheme.typography.bodySmall) }
        }
    }
}

@Composable
private fun GrammarCountRow(row: AnalyzedGrammarRow) {
    val p = LocalYedu.current
    Row(
        Modifier.fillMaxWidth().padding(vertical = 7.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(grammarForm(row.form, row.tag), style = MaterialTheme.typography.titleMedium)
            val level = row.level?.let { " · Curriculum ${it.toInt()}" } ?: ""
            Text(grammarTagLabel(row.tag) + level, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        Text(formatCount(row.count.toInt()), color = p.muted)
    }
    HorizontalDivider(color = p.border)
}

/**
 * A Kiwi grammar form as a learner reads it: delegates to shared
 * `hanstat_analysis::korean::grammar_form`.
 */
internal fun grammarForm(form: String, tag: String): String =
    io.github.caocaochan.hanstat.readerbridge.koreanGrammarForm(form, tag)

/** Plain-English names for the Kiwi (Sejong) tags that count as grammar. */
private fun grammarTagLabel(tag: String): String = when (tag.removeSuffix("-I")) {
    "construction" -> "Construction"
    "JKS" -> "Subject particle (JKS)"
    "JKC" -> "Complement particle (JKC)"
    "JKG" -> "Possessive particle (JKG)"
    "JKO" -> "Object particle (JKO)"
    "JKB" -> "Adverbial particle (JKB)"
    "JKV" -> "Vocative particle (JKV)"
    "JKQ" -> "Quotative particle (JKQ)"
    "JX" -> "Auxiliary particle (JX)"
    "JC" -> "Conjunctive particle (JC)"
    "EP" -> "Pre-final ending (EP)"
    "EF" -> "Final ending (EF)"
    "EC" -> "Connective ending (EC)"
    "ETN" -> "Nominalizing ending (ETN)"
    "ETM" -> "Adnominal ending (ETM)"
    "XPN" -> "Noun prefix (XPN)"
    "XSN" -> "Noun suffix (XSN)"
    "XSV" -> "Verb suffix (XSV)"
    "XSA" -> "Adjective suffix (XSA)"
    "XSM" -> "Adverb suffix (XSM)"
    "VCP" -> "Copula (VCP)"
    "VCN" -> "Negative copula (VCN)"
    else -> tag
}

@Composable
private fun AnalysisCountRow(text: String, count: String) {
    Row(Modifier.fillMaxWidth().padding(vertical = 7.dp), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(text, style = MaterialTheme.typography.titleMedium)
        Text(count, color = LocalYedu.current.muted)
    }
    HorizontalDivider(color = LocalYedu.current.border)
}

private fun analyzeSample(book: LibraryBook, language: BookLanguage, excluded: Set<Int>): SampleAnalysis {
    val chapters = book.chapters.map { it.paragraphs.joinToString("\n") }
    val sections = chapters.mapIndexed { index, text ->
        SectionCount(index, book.chapters[index].title, text.codePoints().filter(::isReadingCharacter).count().toInt())
    }
    val content = chapters.filterIndexed { index, _ -> index !in excluded }.joinToString("\n")
    val counts = mutableMapOf<Int, Int>()
    content.codePoints().filter(::isReadingCharacter).forEach { code ->
        counts[code] = (counts[code] ?: 0) + 1
    }
    val characters = counts.entries.sortedWith(compareByDescending<Map.Entry<Int, Int>> { it.value }.thenBy { it.key })
        .map { (code, count) -> String(Character.toChars(code)) to count }
    val words = PreviewWords.asSequence().filter { it.language == language }
        .map { WordCount(it, content.countOccurrences(it.term)) }.filter { it.count > 0 }.sortedByDescending { it.count }.toList()
    val candidates = when (book.id) {
        "mist" -> listOf("阿棠")
        "sea" -> listOf("지우")
        else -> emptyList()
    }
    val names = candidates.map { NameCount(it, content.countOccurrences(it)) }.filter { it.count > 0 }
    return SampleAnalysis(characters, words, sections, names)
}

private fun isReadingCharacter(code: Int): Boolean = when (Character.UnicodeScript.of(code)) {
    Character.UnicodeScript.HAN, Character.UnicodeScript.HANGUL -> true
    else -> false
}

internal fun String.countOccurrences(token: String): Int {
    var count = 0
    var found = indexOf(token)
    while (found >= 0) {
        count++
        found = indexOf(token, found + token.length)
    }
    return count
}

@Composable
private fun CumulativeCoverageCurveCard(
    words: List<io.github.caocaochan.hanstat.readerbridge.AnalyzedWordRow>,
    totalWords: Long,
) {
    val p = LocalYedu.current
    val pts = remember(words, totalWords) {
        val n = words.size
        if (n == 0 || totalWords <= 0L) return@remember emptyList<Pair<Float, Float>>()
        val step = (n / 80).coerceAtLeast(1)
        val out = ArrayList<Pair<Float, Float>>(84)
        var acc = 0L
        out.add(0f to 0f)
        for (i in 0 until n) {
            acc += words[i].count.toLong()
            if ((i + 1) % step == 0 || i == n - 1) {
                out.add(((i + 1).toFloat() / n.toFloat()) to (acc.toFloat() / totalWords.toFloat()))
            }
        }
        out
    }
    if (pts.size < 2) return
    val uniqueCount = words.size
    val wordsFor95 = remember(words, totalWords) {
        var acc = 0L
        val target = (totalWords * 0.95).toLong()
        words.indexOfFirst { acc += it.count.toLong(); acc >= target }.takeIf { it >= 0 }?.plus(1)
    }
    val wordsFor98 = remember(words, totalWords) {
        var acc = 0L
        val target = (totalWords * 0.98).toLong()
        words.indexOfFirst { acc += it.count.toLong(); acc >= target }.takeIf { it >= 0 }?.plus(1)
    }
    val measurer = rememberTextMeasurer()
    val axisStyle = MaterialTheme.typography.labelSmall.copy(color = p.muted, fontSize = 10.sp)
    YeduCard(verticalSpacing = 8.dp) {
        Text("Cumulative word coverage", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
        Text(
            "Share of running words covered by the most frequent unique words (95% & 98% lines shown).",
            color = p.muted,
            style = MaterialTheme.typography.bodySmall,
        )
        androidx.compose.foundation.Canvas(
            Modifier.fillMaxWidth().height(168.dp),
        ) {
            val leftPad = 32.dp.toPx()
            val padT = 8.dp.toPx()
            val padB = 18.dp.toPx()
            val plotW = (size.width - leftPad).coerceAtLeast(1f)
            val plotH = (size.height - padT - padB).coerceAtLeast(1f)
            fun xAt(frac: Float) = leftPad + frac.coerceIn(0f, 1f) * plotW
            fun yAt(pct: Float) = padT + (1f - pct.coerceIn(0f, 1f)) * plotH
            for (pct in listOf(0f, 0.5f, 0.8f, 0.95f, 1f)) {
                val y = yAt(pct)
                gridLine(
                    p,
                    y,
                    left = leftPad,
                    color = if (pct == 0.95f) p.teal.copy(alpha = 0.5f) else p.border.copy(alpha = 0.45f),
                    wide = if (pct == 0.95f) 1.5f else 1f,
                )
                val m = measurer.measure("${(pct * 100).toInt()}%", axisStyle, maxLines = 1)
                drawText(
                    m,
                    topLeft = androidx.compose.ui.geometry.Offset(
                        (leftPad - 5.dp.toPx() - m.size.width).coerceAtLeast(0f),
                        (y - m.size.height / 2f).coerceIn(0f, padT + plotH - m.size.height),
                    ),
                )
            }
            // Subtle 98% guide line
            gridLine(p, yAt(0.98f), left = leftPad, color = p.teal.copy(alpha = 0.35f), wide = 1f)
            // X-axis unique word count ticks (0, mid, total)
            listOf(0f to 0, 0.5f to (uniqueCount / 2), 1f to uniqueCount).forEach { (frac, wCount) ->
                val m = measurer.measure(formatCompactCount(wCount.toLong()), axisStyle, maxLines = 1)
                val lx = (xAt(frac) - m.size.width / 2f).coerceIn(leftPad, size.width - m.size.width)
                drawText(m, topLeft = androidx.compose.ui.geometry.Offset(lx, padT + plotH + 3.dp.toPx()))
            }
            val path = androidx.compose.ui.graphics.Path()
            pts.forEachIndexed { idx, (xF, yF) ->
                val x = xAt(xF)
                val y = yAt(yF)
                if (idx == 0) path.moveTo(x, y) else path.lineTo(x, y)
            }
            drawPath(
                path = path,
                color = p.accent,
                style = androidx.compose.ui.graphics.drawscope.Stroke(width = 2.4.dp.toPx()),
            )
            var lastLabelBottom = -1f
            listOf(95 to wordsFor95, 98 to wordsFor98).forEach { (pctInt, wCount) ->
                val wc = wCount ?: return@forEach
                val cx = xAt(wc.toFloat() / uniqueCount.coerceAtLeast(1).toFloat())
                val cy = yAt(pctInt / 100f)
                drawCircle(p.teal, 3.8.dp.toPx(), androidx.compose.ui.geometry.Offset(cx, cy))
                val m = measurer.measure("$pctInt%: ${formatCompactCount(wc.toLong())}", axisStyle, maxLines = 1)
                var ly = (cy + 4.dp.toPx()).coerceIn(padT, padT + plotH - m.size.height)
                if (lastLabelBottom > 0f && ly < lastLabelBottom + 2.dp.toPx()) {
                    ly = (lastLabelBottom + 2.dp.toPx()).coerceAtMost(padT + plotH - m.size.height)
                }
                lastLabelBottom = ly + m.size.height
                val lx = (cx - m.size.width - 5.dp.toPx()).coerceIn(leftPad, size.width - m.size.width)
                drawText(m, topLeft = androidx.compose.ui.geometry.Offset(lx, ly))
            }
        }
    }
}

@Composable
private fun RunningKnownBreakdownCard(
    matureOcc: Long,
    youngOcc: Long,
    listedOcc: Long,
    learningOcc: Long,
    newOcc: Long,
    unknownOcc: Long,
) {
    val p = LocalYedu.current
    val total = (matureOcc + youngOcc + listedOcc + learningOcc + newOcc + unknownOcc).coerceAtLeast(1L)
    val segs = listOf(
        Triple("Mature", matureOcc, 0 to p.green),
        Triple("Young", youngOcc, 1 to p.teal),
        Triple("Listed", listedOcc, 2 to p.blue),
        Triple("Learning", learningOcc, 3 to p.yellow),
        Triple("New", newOcc, 4 to p.peach),
        Triple("Unknown", unknownOcc, NO_LEVEL to p.red.copy(alpha = 0.72f)),
    ).filter { it.second > 0L }
    if (segs.isEmpty()) return
    YeduCard(verticalSpacing = 8.dp) {
        Text("Running words breakdown", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.titleSmall)
        PartBar {
            segs.forEachIndexed { i, (_, count, fill) ->
                val weight = (count.toFloat() / total.toFloat()).coerceAtLeast(0.005f)
                PartBarPart(weight, fill.first, fill.second, last = i == segs.lastIndex)
            }
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            segs.forEach { (lbl, count, fill) ->
                val pct = (count.toDouble() / total.toDouble()) * 100.0
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    PartSwatch(fill.first, fill.second)
                    Text(
                        "$lbl ${"%.1f%%".format(pct)}",
                        style = MaterialTheme.typography.labelSmall,
                        color = p.muted,
                    )
                }
            }
        }
    }
}

@Composable
private fun BookLevelStackedBarCard(bar: io.github.caocaochan.hanstat.readerbridge.BookLevelBar) {
    val p = LocalYedu.current
    val total = bar.segments.sumOf { it.count.toLong() }.coerceAtLeast(1L)
    val palette = p.levelColors
    YeduCard(verticalSpacing = 8.dp) {
        Text(bar.title, style = MaterialTheme.typography.titleSmall)
        if (bar.note.isNotBlank()) {
            Text(bar.note, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        fun fill(seg: io.github.caocaochan.hanstat.readerbridge.LevelBarSegment) =
            if (seg.label == "Other" || seg.label == "Unlisted") NO_LEVEL to p.muted.copy(alpha = 0.45f)
            else (seg.level.toInt() % palette.size).let { it to palette[it] }
        PartBar {
            bar.segments.forEachIndexed { i, seg ->
                val weight = (seg.count.toDouble() / total.toDouble()).toFloat().coerceAtLeast(0.005f)
                val (slot, color) = fill(seg)
                PartBarPart(weight, slot, color, last = i == bar.segments.lastIndex)
            }
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            bar.segments.forEach { seg ->
                val pct = (seg.count.toDouble() / total.toDouble()) * 100.0
                val (slot, color) = fill(seg)
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    PartSwatch(slot, color)
                    Text(
                        "${seg.label} ${"%.1f%%".format(pct)}",
                        style = MaterialTheme.typography.labelSmall,
                        color = p.muted,
                    )
                }
            }
        }
    }
}
