package io.github.caocaochan.hanstat

import kotlinx.coroutines.sync.withLock
import android.app.Application
import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.referentialEqualityPolicy
import androidx.compose.runtime.setValue
import androidx.core.content.edit
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import io.github.caocaochan.hanstat.readerbridge.ReviewFile
import io.github.caocaochan.hanstat.readerbridge.ankiPictureTag
import io.github.caocaochan.hanstat.readerbridge.BookAnalysisSession
import io.github.caocaochan.hanstat.readerbridge.BookAudioSummary
import io.github.caocaochan.hanstat.readerbridge.BookWord
import io.github.caocaochan.hanstat.readerbridge.ChineseCutter
import io.github.caocaochan.hanstat.readerbridge.ComicEntry
import io.github.caocaochan.hanstat.readerbridge.isComicName
import io.github.caocaochan.hanstat.readerbridge.LibraryStatsReport
import io.github.caocaochan.hanstat.readerbridge.CurriculumKind
import io.github.caocaochan.hanstat.readerbridge.DictException
import io.github.caocaochan.hanstat.readerbridge.DuruEditionEntry
import io.github.caocaochan.hanstat.readerbridge.HighlightSpan
import io.github.caocaochan.hanstat.readerbridge.KnownWordEntry
import io.github.caocaochan.hanstat.readerbridge.MarkReadPreview
import io.github.caocaochan.hanstat.readerbridge.MergedBookSessionRecord
import io.github.caocaochan.hanstat.readerbridge.NativeChapterAudio
import io.github.caocaochan.hanstat.readerbridge.RawBookSessionRecord
import io.github.caocaochan.hanstat.readerbridge.ReaderException
import io.github.caocaochan.hanstat.readerbridge.ReadingPathBookInput
import io.github.caocaochan.hanstat.readerbridge.ReadingPathOptions
import io.github.caocaochan.hanstat.readerbridge.ReadingPathResult
import io.github.caocaochan.hanstat.readerbridge.ShelfBookSummary
import io.github.caocaochan.hanstat.readerbridge.SlowChineseEpisodeEntry
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import io.github.caocaochan.hanstat.readerbridge.SpokenSentence
import io.github.caocaochan.hanstat.readerbridge.VocabMatcher
import io.github.caocaochan.hanstat.readerbridge.WordCounts
import io.github.caocaochan.hanstat.readerbridge.WordKnowledgeStatus
import io.github.caocaochan.hanstat.readerbridge.wordCountsLine
import io.github.caocaochan.hanstat.readerbridge.buildAndSaveBookProfile
import io.github.caocaochan.hanstat.readerbridge.computeAcrossBooksLearned
import io.github.caocaochan.hanstat.readerbridge.AcrossReading
import io.github.caocaochan.hanstat.readerbridge.reconcileAcrossBooks
import io.github.caocaochan.hanstat.readerbridge.computeReadingPathV2
import io.github.caocaochan.hanstat.readerbridge.epubDuchineseKey
import io.github.caocaochan.hanstat.readerbridge.foldChineseT2s
import io.github.caocaochan.hanstat.readerbridge.formatVocabWordList
import io.github.caocaochan.hanstat.readerbridge.parseImportedWordList
import io.github.caocaochan.hanstat.readerbridge.previewMarkRead
import io.github.caocaochan.hanstat.readerbridge.readingPathStepStudyTsvV2
import io.github.caocaochan.hanstat.readerbridge.setPreferJieba
import io.github.caocaochan.hanstat.readerbridge.statsMergeBookSessions
import io.github.caocaochan.hanstat.readerbridge.summarizeCachedProfiles
import io.github.caocaochan.hanstat.readerbridge.syncMergeBookStyleRatingsJson
import io.github.caocaochan.hanstat.readerbridge.syncMergeCataloguesJson
import io.github.caocaochan.hanstat.readerbridge.syncMergeCustomThemesJson
import io.github.caocaochan.hanstat.readerbridge.syncMergeGoalHistoryJson
import io.github.caocaochan.hanstat.readerbridge.syncMergeHiddenRecentJson
import io.github.caocaochan.hanstat.readerbridge.syncMergeUserDictOverridesJson
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.security.MessageDigest
import kotlin.concurrent.read
import kotlin.concurrent.write
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** In [OfflineLibraryModel.wordInfoLine]: what follows is drawn invisibly, holding its place. */
internal const val HiddenInfo = "\u2063"

internal class OfflineLibraryModel(application: Application) : AndroidViewModel(application) {
    private val appContext = application.applicationContext
    private val storage = PrivateLibrary(application)
    private val defaults = ReaderDefaultsStore(application)
    private val stats = ReadingStatsStore(application)
    val history = ProgressHistory(application, stats)
    internal val progressPanels by lazy { ProgressPanels(this, application, viewModelScope) }
    internal val dictStore = YomitanDictionaryStore(application)
    private val vocabStore = VocabularyStore(application)
    private val ankiStore = AnkiDroidStore(application)
    private val ankiWaitingStore = AnkiWaitingStore(application.filesDir, ankiStore)
    private val libraryMetaStore = LibraryMetadataStore(application)
    private val audioStore = BookAudioStore(application)
    private val cataloguesStore = CataloguesStore(application)
    internal var vocabularyHistory by mutableStateOf<Pair<BookLanguage, JSONObject>?>(null)
    private var progressShelf: Pair<List<Any?>, io.github.caocaochan.hanstat.readerbridge.ProgressShelf>? = null
    /** Answering reads [progressShelf]. Only its replacement writes, so pages never build it side by side. */
    private val progressShelfLock = java.util.concurrent.locks.ReentrantReadWriteLock()
    internal val savedWordsStore = SavedWordsStore(application)
    private val analysisCacheDir = File(application.filesDir, "analysis_cache")
    internal val syncedAnalysisDir = File(application.filesDir, "synced_analysis")
    private val analysisGuard = AnalysisGuard.of(application)

    internal fun syncedAnalysisFile(bookId: String): File = File(syncedAnalysisDir, "$bookId.zst")

    internal fun readSyncedAnalysisMeta(bookId: String): JSONObject? {
        val file = syncedAnalysisFile(bookId)
        if (!file.isFile) return null
        val raw = io.github.caocaochan.hanstat.readerbridge.readSyncedAnalysisMetaJson(file.path) ?: return null
        return runCatching { JSONObject(raw) }.getOrNull()
    }

    internal suspend fun importSyncedAnalysisBytes(bookId: String, bytes: ByteArray): Boolean {
        val file = syncedAnalysisFile(bookId)
        val res = withContext(Dispatchers.IO) {
            io.github.caocaochan.hanstat.readerbridge.importSyncedBookAnalysis(file.path, bytes)
        }
        val book = withContext(Dispatchers.Main) { books.firstOrNull { it.id == bookId } }
        // Kept for other devices all the same if this phone counts as well itself.
        if (res.accepted && (book == null || withContext(Dispatchers.IO) { usesSyncedAnalysis(book) })) {
            withContext(Dispatchers.IO) {
                synchronized(vocabLock) {
                    analysisCacheSession = null
                    analysisCacheKey = null
                }
                analysisCacheDir.listFiles()?.filter { it.name.startsWith("${bookId}_") }?.forEach { it.delete() }
            }
            if (book != null) ensureBookProfile(book)
        }
        return res.accepted
    }
    /** Whether the word counts of [book] come from another device: one with a better analyzer than there is here. */
    private fun usesSyncedAnalysis(book: ImportedBook): Boolean {
        val synced = syncedAnalysisFile(book.id)
        if (!synced.isFile) return false
        val overrides = analysisOverridesFor(book.id)
        val lang = overrides.languageOverride?.let { n -> BookLanguage.entries.firstOrNull { it.name == n } } ?: book.language
        return io.github.caocaochan.hanstat.readerbridge.syncedAnalysisBeatsLocal(
            synced.path, lang.dictCode, overrides.encodingOverride ?: book.options.encoding.wire, segmenterChoice(overrides.segmenterOverride),
        )
    }

    /** An analysis for other devices goes with its book. */
    private fun deleteSyncedAnalysis(bookId: String) {
        syncedAnalysisFile(bookId).delete()
    }

    private fun analysisGuardKey() = "${BuildConfig.VERSION_CODE}|${segmenterTag()}"
    val ltpStore = LtpModelStore(application)
    val kiwiStore = KiwiModelStore(application)
    /** Kiwi was installed, and the model for this version is not there yet. */
    @Volatile private var kiwiOutdated = false
    private var kiwiUpgrade: android.net.ConnectivityManager.NetworkCallback? = null
    val sudachiStore = SudachiModelStore(application)
    val comicOcrStore by lazy { ComicOcrStore(application) }
    val comicStore by lazy { ComicStore(application) }
    val comics by lazy { ComicsTab(application, comicStore, viewModelScope) }

    /** Flashcards, off until the user turns them on. */
    val review = ReviewTab(application, this, viewModelScope)
    val comicTime by lazy { ComicTime(this) }
    val breakReminders by lazy { BreakReminderController() }
    private val einkStore = EInkSettingsStore(application)
    internal val tombstonesStore = SyncTombstonesStore(application)
    var einkSettings by mutableStateOf(einkStore.load())
        private set

    val isSyncActive: Boolean
        get() = dropbox.config.connected || lan.pairedDesktops.isNotEmpty()

    fun updateEInkSettings(transform: (EInkSettings) -> EInkSettings) {
        val next = transform(einkSettings)
        einkSettings = next
        einkStore.save(next)
    }
    private val resolver = application.contentResolver
    private val sessionLock = Any()
    private val statsWriteLock = Any()
    private val discardedSessionIds = java.util.Collections.synchronizedSet(HashSet<String>())
    private val sessionWriteSeq = java.util.concurrent.atomic.AtomicLong(0L)
    private var cachedSessionKey: String? = null
    private var cachedSession: NativeBookSession? = null
    private val vocabLock = Any()
    @Volatile
    private var matcherInstance: VocabMatcher? = null
    @Volatile
    private var reviewKnownByLang: Map<String, AnkiStatusWords> = emptyMap()

    internal fun currentMatcher(): VocabMatcher? = synchronized(vocabLock) { matcherInstance }

    /** Merges 夜读 Review known words into [VocabMatcher] without re-analyzing books. */
    internal fun setReviewKnownWords(byLang: Map<String, AnkiStatusWords>) {
        if (reviewKnownByLang == byLang) return
        reviewKnownByLang = byLang
        val curVocab = vocabulary
        val curSnap = anki.snapshot
        val hapax = skipHapax
        viewModelScope.launch {
            withContext(Dispatchers.Default) {
                rebuildMatcher(curVocab, curSnap, hapax)
            }
            vocabVersion++
            refreshShelfSummariesAsync()
        }
    }

    private fun mergeReviewIntoSnapshot(base: AnkiCardSnapshot): AnkiCardSnapshot {
        val reviewWords = reviewKnownByLang
        if (reviewWords.isEmpty()) return base
        val merged = base.byLang.toMutableMap()
        for ((lang, rw) in reviewWords) {
            val cur = merged[lang] ?: AnkiStatusWords()
            merged[lang] = AnkiStatusWords(
                newWords = (cur.newWords + rw.newWords).distinct(),
                learningWords = (cur.learningWords + rw.learningWords).distinct(),
                youngWords = (cur.youngWords + rw.youngWords).distinct(),
                matureWords = (cur.matureWords + rw.matureWords).distinct(),
            )
        }
        return base.copy(byLang = merged)
    }
    private var analysisCacheKey: String? = null
    private var analysisCacheSession: BookAnalysisSession? = null

    var ready by mutableStateOf(false)
        private set
    var books by mutableStateOf(emptyList<ImportedBook>())
        private set
    var places by mutableStateOf(emptyMap<String, ImportedPlace>())
        private set
    var settingsVersion by mutableIntStateOf(0)
        private set

    fun notifyReaderDefaultsChanged() {
        settingsVersion++
    }
    var todayStats by mutableStateOf(TodayReadingSummary())
        private set
    var allTimeTotals by mutableStateOf(AllTimeReadingTotals())
        private set
    var statsVersion by mutableIntStateOf(0)
        private set

    internal fun notifyStatsChanged() {
        statsVersion++
    }
    private val homePrefs = application.getSharedPreferences("home_prefs", android.content.Context.MODE_PRIVATE)
    internal val leftPlacesStore = LeftPlacesStore(appContext)
    internal val dictRelay = SyncDictRelay(appContext)
    var leftPlaces by mutableStateOf<List<LeftPlace>>(emptyList())
        private set
    var hiddenRecentIds by mutableStateOf<Set<String>>(
        homePrefs.getStringSet("hidden_recent", emptySet())?.toSet() ?: emptySet(),
    )
        private set
    /** What was changed about a book, to say once. */
    var edited by mutableStateOf<Edited?>(null)

    /** *Edit book*, while it is open. */
    var bookEditor by mutableStateOf<BookEditor?>(null)

    fun openEditor(book: ImportedBook) {
        if (bookEditor == null) bookEditor = BookEditor(appContext, book, this, viewModelScope)
    }

    var pendingDeleteUndo by mutableStateOf<PendingBookDelete?>(null)
        private set
    private var pendingDeleteJob: kotlinx.coroutines.Job? = null
    var savedWordsVersion by mutableIntStateOf(0)
        private set

    internal fun pendingDeleteBookIds(): Set<String> =
        pendingDeleteUndo?.books?.mapTo(hashSetOf()) { it.id }.orEmpty()

    fun isWordSaved(word: String): Boolean = savedWordsStore.isSaved(word)

    fun savedWordsCount(bookId: String? = null): Int = savedWordsStore.count(bookId)

    /** Everything a dictionary entry says about a word, as the notebook keeps it. */
    internal fun notebookFields(group: DictionaryLookupGroup, lang: BookLanguage, book: String, title: String): MutableMap<String, String> {
        val term = group.term.trim()
        val word = group.vocabWord.trim()
        val fields = linkedMapOf("word" to word, "headword" to term, "book_word" to word)
        fields["reading"] = group.readings.firstOrNull().orEmpty()
        fields["pronunciation"] = group.pronunciations.joinToString(" · ")
        fields["deinflection"] = group.trace.joinToString(", ")
        if (lang.isChinese) {
            val scripts = io.github.caocaochan.hanstat.readerbridge.ankiResolveScripts(term, group.forms, lang.dictCode)
            fields["simplified"] = scripts.simplified
            fields["traditional"] = scripts.traditional
        }
        val levels = io.github.caocaochan.hanstat.readerbridge.wordLevelBadgesForLang(term, lang.dictCode)
        if (levels.isNotEmpty()) fields["levels"] = levels.joinToString(" / ")
        if (group.forms.isNotEmpty()) fields["forms"] = group.forms.joinToString(" · ")
        fields["definition"] = group.ankiMeaning()
        fields["book"] = title
        fields["status"] = wordStatus(group.knownWord(vocabulary.matchWordForms), lang).name.lowercase()
        wordInfoLine(word, lang, book)?.takeIf { it.isNotBlank() }?.let { fields["counts_summary"] = it }
        fun key(kind: String, dictionary: String) =
            kind + "_" + dictionary.replace(Regex("[^A-Za-z0-9]+"), "_").trim('_').lowercase()
        for (e in group.senses) {
            val plain = e.glosses.joinToString("\n").trim()
            val key = key("definition", e.dictionaryTitle)
            if (plain.isNotBlank() && key.length > 11 && key !in fields) fields[key] = plain
        }
        for (f in group.freqs) {
            val shown = f.display.ifBlank { f.value.toString() }
            val key = key("frequency", f.dictionaryTitle)
            if (shown.isNotBlank() && key.length > 10) fields[key] = shown
        }
        fields["language"] = lang.dictCode
        fields["saved_at"] = java.time.Instant.now().toString()
        return fields
    }

    /**
     * Uses the sentence at [place] for [word], saving the word first if it is new. Notes and
     * everything else about a saved word stay. True if the word is new.
     */
    internal suspend fun useExample(word: String, language: BookLanguage, book: ImportedBook, place: JSONObject): Boolean {
        val passage = withContext(Dispatchers.IO) { Passages().use { it.at(book, place) } }
        val old = withContext(Dispatchers.IO) { savedWordsStore.list().firstOrNull { it.word == word } }
        val fields = old?.fields?.toMutableMap()
            ?: lookupWord(word, language).firstOrNull()?.let { notebookFields(it, language, book.id, book.title) }
            ?: linkedMapOf("word" to word, "headword" to word, "saved_at" to java.time.Instant.now().toString())
        fields += mapOf("sentence" to passage.sentence, "paragraph" to passage.paragraph, "book" to book.title,
            "chapter" to book.chapterTitle(passage.chapter), "chapter_number" to "${passage.chapter + 1}", "language" to language.dictCode)
        withContext(Dispatchers.IO) {
            savedWordsStore.saveWord(book.id, word, fields, maxOf(System.currentTimeMillis(), (old?.updatedAt ?: 0) + 1))
        }
        history.event(if (old == null) "save" else "edit", language.dictCode, word, book.id)
        savedWordsVersion++
        lan.notifyLocalChange()
        dropbox.notifyLocalChange()
        return old == null
    }

    fun saveWordToNotebook(bookId: String, word: String, fields: Map<String, String>) {
        viewModelScope.launch {
            val saved = withContext(Dispatchers.IO) { savedWordsStore.saveWord(bookId, word, fields) }
            if (saved) {
                history.event("save", fields["language"] ?: "und", word, bookId)
                savedWordsVersion++
                lan.notifyLocalChange()
                dropbox.notifyLocalChange()
            }
        }
    }

    fun deleteSavedWord(word: String, language: String = "und", book: String = "") {
        viewModelScope.launch {
            val removed = withContext(Dispatchers.IO) { savedWordsStore.deleteWord(word) }
            if (removed) {
                history.event("remove", language, word, book)
                savedWordsVersion++
                lan.notifyLocalChange()
                dropbox.notifyLocalChange()
            }
        }
    }

    suspend fun exportSavedWordsCsv(bookId: String? = null): String? =
        withContext(Dispatchers.IO) { savedWordsStore.exportCsv(bookId) }
    var dictionaries by mutableStateOf<List<InstalledDictionary>>(emptyList())
        private set
    // By identity, so that an empty one that was loaded replaces [VocabularyState.NotLoaded] too.
    var vocabulary by mutableStateOf(VocabularyState.NotLoaded, referentialEqualityPolicy())
        private set
    var vocabVersion by mutableIntStateOf(0)
        private set
    /** Cards made while AnkiDroid did not answer. */
    var ankiWaiting by mutableStateOf<List<AnkiWaitingCard>>(emptyList())
        private set
    var ankiNotice by mutableStateOf<String?>(null)
    private val ankiWaitingLock = kotlinx.coroutines.sync.Mutex()
    @Volatile
    private var ankiHeld = false
    var anki by mutableStateOf(AnkiDroidState(loaded = false))
        private set
    var shelfPrefs by mutableStateOf(ShelfPreferences())
        private set
    var skipHapax by mutableStateOf(libraryMetaStore.loadSkipHapax())
        private set
    var preferJieba by mutableStateOf(libraryMetaStore.loadPreferJieba())
        private set
    var studiedLanguages by mutableStateOf(libraryMetaStore.loadStudiedLanguages())
        private set
    var promptedLanguages by mutableStateOf(libraryMetaStore.loadPromptedLanguages())
        private set
    var pendingNewLanguageSetup by mutableStateOf<List<BookLanguage>>(emptyList())
        private set

    fun updateStudiedLanguages(codes: List<String>) {
        val allowed = BookLanguage.supportedCodeSet
        val clean = codes.map { it.trim().lowercase() }.filter { it in allowed }.distinct()
        libraryMetaStore.saveStudiedLanguages(clean)
        studiedLanguages = clean
        if (clean.isNotEmpty()) {
            val nextPrompted = promptedLanguages + clean
            libraryMetaStore.savePromptedLanguages(nextPrompted)
            promptedLanguages = nextPrompted
        }
        touchSyncSettingTs("studied_languages")
    }

    fun addStudiedLanguages(codes: Collection<String>) {
        if (codes.isEmpty()) return
        updateStudiedLanguages((studiedLanguages + codes).distinct())
    }

    fun markLanguagesPrompted(codes: Collection<String>) {
        if (codes.isEmpty()) return
        val next = promptedLanguages + codes.map { it.trim().lowercase() }
        libraryMetaStore.savePromptedLanguages(next)
        promptedLanguages = next
    }

    /**
     * Check whether directly-imported books introduce any language(s) the user
     * has not studied or dismissed setup for yet, and queue the New-Language mini-wizard.
     */
    fun maybePromptNewLanguages(languages: Collection<BookLanguage>) {
        val readerPrefs = appContext.getSharedPreferences("reader", android.content.Context.MODE_PRIVATE)
        if (!firstRunWizardCompleted(readerPrefs)) return
        val unseen = languages
            .map { BookLanguage.languageGroupFor(it) }
            .distinctBy { it.dictCode }
            .filter { lang ->
                lang.dictCode !in studiedLanguages && lang.dictCode !in promptedLanguages
            }
        if (unseen.isNotEmpty()) {
            val combined = (pendingNewLanguageSetup + unseen).distinctBy { it.dictCode }
            pendingNewLanguageSetup = combined
        }
    }

    fun dismissPendingNewLanguageSetup(markPrompted: Boolean = true) {
        val cur = pendingNewLanguageSetup
        if (markPrompted && cur.isNotEmpty()) {
            markLanguagesPrompted(cur.map { it.dictCode })
        }
        pendingNewLanguageSetup = emptyList()
    }
    var readingPathPlan by mutableStateOf(ReadingPathPlanPrefs())
        private set
    var bookAnalysisOverrides by mutableStateOf<Map<String, BookAnalysisOverrides>>(emptyMap())
        private set
    var measuredCpmByLang by mutableStateOf<Map<String, Int?>>(emptyMap())
        private set

    fun measuredCpm(language: BookLanguage): Int? = measuredCpmByLang[language.dictCode]

    private fun loadMeasuredSpeeds(speedAudio: Boolean, todayEpoch: Long): Map<String, Int?> =
        stats.measuredSpeedsByLang(speedAudio, todayEpoch)
    var customColumns by mutableStateOf(CustomColumnsState())
    var lastDeletedColumn by mutableStateOf<DeletedColumnSnapshot?>(null)
        private set
    var shelfSummaries by mutableStateOf<Map<String, ShelfBookSummary>>(emptyMap())
        private set
    var bookSeconds by mutableStateOf<Map<String, Int>>(emptyMap())
        private set
    var analysisProgress by mutableStateOf<String?>(null)
    var batchReanalysing by mutableStateOf(false)
    private var batchReanalyseJob: kotlinx.coroutines.Job? = null
        private set
    var ltpState by mutableStateOf<LtpModelState>(LtpModelState.Missing)
        private set
    var kiwiState by mutableStateOf<LtpModelState>(LtpModelState.Missing)
        private set
    var sudachiState by mutableStateOf<LtpModelState>(LtpModelState.Missing)
        private set
    var readAloudConfig by mutableStateOf(ReadAloudConfig())
        private set
    var azureVoices by mutableStateOf<List<AzureVoiceInfo>>(emptyList())
        private set
    var audioVersion by mutableIntStateOf(0)
        private set
    var catalogueEditions by mutableStateOf<Map<String, CatalogueEditionRecord>>(emptyMap())
        private set
    var duChineseAccount by mutableStateOf(DuChineseAccountState())
        private set
    var pendingImport by mutableStateOf<PendingImport?>(null)
        private set
    var pendingImportConflict by mutableStateOf<PendingImportConflict?>(null)
        private set
    var working by mutableStateOf<String?>(null)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    var addedBook by mutableStateOf<String?>(null)
        private set
    private val trackerStore = ReadingTrackerSettingsStore(application)
    internal val bookStarts = BookStarts(application)
    var trackerSettings by mutableStateOf(trackerStore.load())
        private set
    var bottomBarSettings by mutableStateOf(trackerStore.loadBottomBar())
        private set
    private val popupStore = PopupSettingsStore(application)
    var popupSettings by mutableStateOf(PopupSettings())
        private set
    /** Bumped when lookups are recorded or forgotten. */
    var lookupsVersion by mutableIntStateOf(0)
        private set
    /** Bumped when the Library or book word counts are rebuilt. */
    var wordCountsVersion by mutableIntStateOf(0)
        private set
    var dictAutoCheckUpdates by mutableStateOf(false)
        private set
    internal val lan = LanSyncModel(this, appContext, viewModelScope)
    internal val dropbox = DropboxSyncModel(this, appContext, viewModelScope)
    internal val lastingTales = LastingTalesModel(this, appContext, viewModelScope)
    private val syncSettingsTs = appContext.getSharedPreferences("sync_settings_ts", android.content.Context.MODE_PRIVATE)
    private val bookMetaTs = appContext.getSharedPreferences("book_meta_ts", android.content.Context.MODE_PRIVATE)

    internal fun localFormFactor(): String = if (BuildConfig.EREADER_BUILD) "ereader" else "mobile"

    internal fun touchBookMetaTs(kind: String, bookId: String, ts: Long = System.currentTimeMillis()) {
        val k = "$kind:$bookId"
        val prev = bookMetaTs.getLong(k, 0L)
        if (ts > prev) bookMetaTs.edit().putLong(k, ts).apply()
    }

    internal fun getBookMetaTs(kind: String, bookId: String): Long =
        bookMetaTs.getLong("$kind:$bookId", 0L).coerceAtLeast(0L)

    private fun forgetEdits(bookId: String) {
        bookMetaTs.edit { listOf("title", "author", "series", "options").forEach { remove("$it:$bookId") } }
        quietly { covers.forget(bookId) }
    }

    /** What the user chose for a book goes over to its new edition. IO only. */
    private fun carryEdits(from: ImportedBook, to: ImportedBook): ImportedBook {
        for (kind in listOf("title", "author", "series")) touchBookMetaTs(kind, to.id, getBookMetaTs(kind, from.id))
        quietly { covers.rekey(from.id, to.id) }
        return storage.updateShelf(
            to,
            title = from.title.takeIf { getBookMetaTs("title", from.id) > 0L },
            author = from.author.takeIf { getBookMetaTs("author", from.id) > 0L },
        )
    }

    private val covers by lazy { io.github.caocaochan.hanstat.readerbridge.BookCovers(appContext.filesDir.path) }
    private val makingCovers = kotlinx.coroutines.sync.Mutex()

    internal fun coverMark(bookId: String): String? = covers.mark(bookId)

    /**
     * Exports an EPUB copy of [book] to [dest], embedding the user's chosen cover
     * (including a rendered title card via [renderCardJpeg]) and any edited title,
     * author, or series metadata without modifying the stored Library file.
     */
    internal fun exportBookEpub(book: ImportedBook, dest: File, renderCardJpeg: () -> ByteArray) {
        val kind = covers.exportCoverKind(book.id)
        val cardJpeg = if (kind == "card") renderCardJpeg() else null
        val titleEdit = book.title.takeIf { getBookMetaTs("title", book.id) > 0L && book.fileTitle != it }
        val authorEdit = book.author.takeIf { getBookMetaTs("author", book.id) > 0L && book.fileAuthor != it }
        val seriesSet = getBookMetaTs("series", book.id) > 0L
        covers.exportEpub(
            id = book.id,
            src = book.document.path,
            dest = dest.path,
            cardJpeg = cardJpeg,
            title = titleEdit,
            author = authorEdit,
            seriesSet = seriesSet,
            seriesName = book.series.takeIf { it.isNotBlank() },
            seriesIndexTenths = book.seriesIndexTenths?.takeIf { it > 0 }?.toUInt(),
        )
    }

    /** Lets every screen show the chosen covers. One whose picture is not here yet waits for the next time. */
    internal fun makeCovers(clean: Boolean = false) {
        viewModelScope.launch(Dispatchers.IO) {
            makingCovers.withLock {
                for (due in covers.due()) {
                    val book = books.firstOrNull { it.id == due.id } ?: continue
                    val file = File(book.directory, "cover-${due.at}.jpg")
                    try {
                        if (due.mark != null) covers.make(due, file.path)
                        val updated = storage.updateShelf(book, coverAt = due.at.toLong())
                        withContext(Dispatchers.Main) { books = books.map { if (it.id == book.id) updated else it } }
                        book.directory.listFiles { f -> f.name.startsWith("cover-") && f != file }?.forEach { it.delete() }
                        covers.made(due)
                    } catch (cancelled: CancellationException) {
                        throw cancelled
                    } catch (_: Exception) {
                        continue
                    }
                }
                if (clean) covers.clean()
            }
        }
    }

    /** What sync tells of a book on the shelf. */
    internal fun shelfMeta(book: ImportedBook): LanShelfMeta {
        val seriesAt = getBookMetaTs("series", book.id)
        val authorAt = getBookMetaTs("author", book.id)
        return LanShelfMeta(
            title = book.title.take(250),
            series = book.series.take(250),
            seriesIndexTenths = book.seriesIndexTenths,
            read = book.read,
            script = scriptMark(book.id),
            titleAt = getBookMetaTs("title", book.id),
            seriesAt = seriesAt,
            seriesCleared = book.series.isBlank() && seriesAt > 0L,
            author = book.author.take(250).takeIf { authorAt > 0L },
            authorAt = authorAt,
            cover = coverMark(book.id),
        )
    }

    /** Whether the series of a book comes from its title and goes with it. */
    internal fun isSeriesFromTitle(book: ImportedBook): Boolean = getBookMetaTs("series", book.id) == 0L &&
        (book.series.isBlank() || detectSeriesFromTitle(book.title).let { it?.series == book.series && it.indexTenths == book.seriesIndexTenths })

    /** Changes what the user can edit of a book, and offers to undo it. */
    fun editBook(id: String, edit: BookEdit) {
        if (edit == BookEdit()) return
        viewModelScope.launch {
            edited = try {
                val before = changeBook(id, edit) ?: return@launch
                Edited(edit.said) {
                    viewModelScope.launch {
                        try {
                            changeBook(id, before)
                        } catch (cancelled: CancellationException) {
                            throw cancelled
                        } catch (failure: Exception) {
                            edited = Edited("The change was not undone: ${bookError(failure)}", null)
                        }
                    }
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                Edited("The book was not changed: ${bookError(failure)}", null)
            }
        }
    }

    /** Returns what it was before. */
    private suspend fun changeBook(id: String, edit: BookEdit): BookEdit? {
        val book = books.firstOrNull { it.id == id } ?: return null
        val now = System.currentTimeMillis()
        fun touch(kind: String) = touchBookMetaTs(kind, id, maxOf(now, getBookMetaTs(kind, id) + 1))
        val (updated, cover) = withContext(Dispatchers.IO) {
            val before = edit.cover?.let { chosen ->
                val old = covers.mark(id) ?: io.github.caocaochan.hanstat.readerbridge.coverPlain(false)
                covers.choose(id, chosen, now.toULong())
                old
            }
            // A series from the title follows it.
            val series = edit.series ?: edit.title?.takeIf { isSeriesFromTitle(book) }?.let {
                detectSeriesFromTitle(it).let { found -> BookSeries(found?.series.orEmpty(), found?.indexTenths) }
            }
            val updated = storage.updateShelf(
                book, title = edit.title, series = series?.name, seriesIndexTenths = series?.tenths, author = edit.author,
            )
            if (edit.title != null) {
                touch("title")
                stats.renameBook(id, updated.title)
                history.reconcile(id)
            }
            if (edit.author != null) touch("author")
            if (edit.series != null) touch("series")
            updated to before
        }
        books = books.map { if (it.id == id) updated else it }
        if (edit.cover != null) makeCovers()
        if (edit.title != null || edit.author != null || edit.series != null) statsVersion++
        lan.notifyLocalChange()
        dropbox.notifyLocalChange()
        return BookEdit(
            title = book.title.takeIf { edit.title != null },
            author = book.author.takeIf { edit.author != null },
            series = BookSeries(book.series, book.seriesIndexTenths).takeIf { edit.series != null },
            cover = cover,
        )
    }

    internal fun mascotSettingsChanged() {
        touchSyncSettingTs("mascot_sound")
        lan.notifyLocalChange()
        dropbox.notifyLocalChange()
    }

    internal fun touchSyncSettingTs(vararg keys: String) {
        val now = System.currentTimeMillis()
        val editor = syncSettingsTs.edit()
        for (k in keys) {
            val prev = syncSettingsTs.getLong(k, 0L)
            editor.putLong(k, maxOf(now, prev + 1L))
        }
        editor.apply()
    }

    internal fun loadSyncSettingTimestamps(): Map<String, Long> {
        val keys = listOf(
            "direction", "typography", "theme", "dict_order", "dict_enabled", "tracker",
            "skip_hapax", "lastingtales", "studied_languages",
            "layout:mobile", "layout:ereader", "layout:desktop",
            "reading_plan", "anki_config", "popup_settings", "reader_prefs", "reading_speeds",
            "mascot_sound", "column_layout", "shortcuts", "dict_manifest",
            "tts_prefs", "app_appearance",
        )
        return buildMap {
            for (k in keys) {
                val ts = syncSettingsTs.getLong(k, 0L)
                if (ts > 0L) put(k, ts)
            }
        }
    }

    internal fun shouldApplyScalarSetting(key: String, incomingTs: Long): Boolean =
        io.github.caocaochan.hanstat.readerbridge.syncShouldApplyScalarSetting(
            syncSettingsTs.getLong(key, 0L).coerceAtLeast(0L).toULong(),
            incomingTs.coerceAtLeast(0L).toULong(),
        )

    private fun adoptSyncSettingTs(key: String, ts: Long) {
        if (ts <= 0L) return
        val prev = syncSettingsTs.getLong(key, 0L)
        if (ts > prev) syncSettingsTs.edit().putLong(key, ts).apply()
    }

    private fun loadLastingTalesSync(): LanLastingTalesSync? =
        lastingTales.dataStore.loadSync().takeIf { it.any }

    private fun mergeLastingTalesSync(incoming: LanLastingTalesSync): Boolean {
        val changed = lastingTales.dataStore.mergeSync(incoming)
        if (changed) lastingTales.reloadFromSync()
        return changed
    }

    internal fun collectBookAudioFiles(bookId: String): Map<String, File> =
        audioStore.collectBookAudioFiles(bookId)

    internal fun receiveAudioFile(
        bookId: String,
        relPath: String,
        input: java.io.InputStream,
        expectedBytes: Long,
    ): Boolean = audioStore.writeSyncedAudioFile(bookId, relPath, input, expectedBytes)

    internal fun buildAudioPackZips(
        files: List<Pair<String, File>>,
        maxPackBytes: Long = 64L * 1024 * 1024,
    ): List<Pair<CloudAudioPack, File>> = audioStore.buildAudioPackZips(files, maxPackBytes)

    internal fun extractAudioPackZip(bookId: String, expectedHash: String, zipFile: File): Int =
        audioStore.extractAudioPackZip(bookId, expectedHash, zipFile)

    private val ltpLoadMutex = kotlinx.coroutines.sync.Mutex()
    private val kiwiLoadMutex = kotlinx.coroutines.sync.Mutex()
    private val sudachiLoadMutex = kotlinx.coroutines.sync.Mutex()

    /**
     * Lazily loads the downloaded native NLP model for [language] on demand instead of eagerly
     * hydrating LTP + Kiwi + Sudachi (~700+ MB native heap) at cold start before any book opens.
     */
    internal suspend fun ensureModelLoadedFor(language: BookLanguage) {
        when {
            language.isChinese && !BuildConfig.EREADER_BUILD && !preferJieba && ltpState == LtpModelState.Ready && !ltpStore.isLoaded() -> {
                ltpLoadMutex.withLock {
                    if (!ltpStore.isLoaded() && ltpStore.isDownloaded()) {
                        withContext(Dispatchers.Default) { runCatching { ltpStore.load() } }
                    }
                }
            }
            language == BookLanguage.Korean && kiwiState == LtpModelState.Ready && !kiwiStore.isLoaded() -> {
                kiwiLoadMutex.withLock {
                    if (!kiwiStore.isLoaded() && kiwiStore.isDownloaded() && kiwiStore.isSupported()) {
                        withContext(Dispatchers.Default) { runCatching { kiwiStore.load(verify = false) } }
                    }
                }
            }
            language == BookLanguage.Japanese && sudachiState == LtpModelState.Ready && !sudachiStore.isLoaded() -> {
                sudachiLoadMutex.withLock {
                    if (!sudachiStore.isLoaded() && sudachiStore.isDownloaded()) {
                        withContext(Dispatchers.IO) { runCatching { sudachiStore.load() } }
                    }
                }
            }
        }
    }

    init {
        SyncHooks.onLocalChange = {
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
        migrateVnBookKeys(appContext.getSharedPreferences("reader", Context.MODE_PRIVATE))
        leftPlaces = leftPlacesStore.load()
        history.hour = trackerSettings.dayStartHour
        history.cutter = { book -> matcherInstance?.let { chineseCutterFor(book, it) } }
        history.queue { history.status() }
        viewModelScope.launch {
            FirstScreen.await()
            history.tidy()
        }
        runLibraryTask(null) {
            // Phase 1: fast Home-critical state (books, places, today/all-time stats, prefs)
            // so Home renders immediately without waiting on Anki IPC, DictionaryEngine, or VocabMatcher.
            val phase1 = withContext(Dispatchers.IO) {
                kotlinx.coroutines.coroutineScope {
                    val booksDeferred = async {
                        val b = storage.readBooks()
                        val p = b.mapNotNull { book -> storage.place(book)?.let { book.id to it } }.toMap()
                        b to p
                    }
                    val todayEpoch = localReadingDayEpoch(trackerSettings.dayStartHour)
                    val todayDeferred = async {
                        stats.todaySummary(
                            todayEpoch = todayEpoch,
                            goalListening = trackerSettings.goalListening,
                        )
                    }
                    val allTimeDeferred = async { stats.allTimeTotals() }
                    val prefsDeferred = async { libraryMetaStore.loadPreferences() }
                    val popupDeferred = async { popupStore.load() }
                    val autoCheckDeferred = async { dictStore.loadAutoCheckUpdates() }
                    val (b, p) = booksDeferred.await()
                    val pr = prefsDeferred.await()
                    val plan = libraryMetaStore.loadReadingPathPlan(pr.readMinCount, pr.readPercent)
                    Phase1Payload(
                        books = b,
                        places = p,
                        today = todayDeferred.await(),
                        allTime = allTimeDeferred.await(),
                        prefs = pr,
                        plan = plan,
                        popup = popupDeferred.await(),
                        dictAutoCheck = autoCheckDeferred.await(),
                    )
                }
            }
            this.books = phase1.books
            this.places = phase1.places
            this.todayStats = phase1.today
            this.allTimeTotals = phase1.allTime
            this.shelfPrefs = phase1.prefs
            this.readingPathPlan = phase1.plan
            this.popupSettings = phase1.popup
            this.dictAutoCheckUpdates = phase1.dictAutoCheck
            ready = true
            StartSteps.mark("shelf")
            // Home shows some of what comes next, so there it is not put off.
            if (!FirstHome.expected) FirstScreen.await()
            viewModelScope.launch {
                FirstScreen.await()
                makeCovers(clean = true)
            }

            // Phase 2: background hydration (dictionaries, vocabulary, cached Anki snapshot,
            // VocabMatcher, shelf summaries, audio/catalogue Keystore configs, model disk presence).
            val loaded = withContext(Dispatchers.IO) {
                kotlinx.coroutines.coroutineScope {
                    val jiebaPref = preferJieba
                    val todayEpoch = localReadingDayEpoch(trackerSettings.dayStartHour)
                    val modelPresenceDeferred = async {
                        val kiwiAllowed = kiwiStore.isSupported()
                        kiwiOutdated = kiwiAllowed && kiwiStore.isOutdated()
                        Triple(
                            !BuildConfig.EREADER_BUILD && ltpStore.isDownloaded(),
                            kiwiAllowed && kiwiStore.isDownloaded(),
                            sudachiStore.isDownloaded(),
                        )
                    }
                    val dictsDeferred = async {
                        setPreferJieba(jiebaPref)
                        dictStore.list()
                    }
                    val vocabDeferred = async { vocabStore.load() }
                    // Use cached Anki snapshot immediately so VocabMatcher never stalls on cross-process AnkiDroid IPC.
                    val ankiCachedDeferred = async {
                        val cfg = ankiStore.loadConfig()
                        val snap = ankiStore.loadCachedSnapshot()
                        val syncedKnown = ankiStore.loadSyncedAnkiKnown()
                        val (decks, models) = ankiStore.lastCollection()
                        AnkiDroidState(
                            connection = ankiStore.connectionState(),
                            decks = decks,
                            models = models,
                            config = cfg,
                            snapshot = snap,
                            syncedKnown = syncedKnown,
                        )
                    }
                    val secsDeferred = async { stats.allBookSeconds() }
                    val measuredSpeedsDeferred = async { loadMeasuredSpeeds(trackerSettings.speedAudio, todayEpoch) }
                    val warmLookupsDeferred = async {
                        stats.warmLookupCounts()
                        savedWordsStore.warmCache()
                    }
                    val hapaxDeferred = async { libraryMetaStore.loadSkipHapax() }
                    val overridesDeferred = async { libraryMetaStore.loadAllBookAnalysisOverrides() }
                    val colsDeferred = async { libraryMetaStore.loadCustomColumns() }
                    val editionsDeferred = async { cataloguesStore.loadEditions() }
                    val audioDeferred = async {
                        val cfg = audioStore.loadConfig()
                        cfg to audioStore.cachedAzureVoices(cfg.azureRegion)
                    }
                    val duAcctDeferred = async { cataloguesStore.accountState() }
                    val (hasLtp, hasKiwi, hasSudachi) = modelPresenceDeferred.await()
                    val dicts = dictsDeferred.await()
                    val vocab = vocabDeferred.await()
                    val ankiState = ankiCachedDeferred.await()
                    val hapax = hapaxDeferred.await()
                    val cards = if (ankiState.config.enabled) ankiState.snapshot else AnkiCardSnapshot()
                    val synced = effectiveSyncedAnkiByLang(ankiState.syncedKnown, cards, ankiState.config.enabled)
                    val matcher = VocabMatcher(vocab.toSnapshotInput(cards, skipHapax = hapax, syncedAnki = synced))
                    val tagOverride = (if (!jiebaPref && hasLtp) "ltp" else "jieba") + (if (hasKiwi || kiwiOutdated) "-kiwi" else "")
                    val summaries = loadCachedSummariesInternal(phase1.books, matcher, tagOverride)
                    val syncedEditions = syncDuChineseEditionsFromBooks(phase1.books, editionsDeferred.await())
                    warmLookupsDeferred.await()
                    val (audioCfg, voices) = audioDeferred.await()
                    Phase2Payload(
                        dicts = dicts,
                        vocab = vocab,
                        anki = ankiState,
                        matcher = matcher,
                        cols = colsDeferred.await(),
                        secs = secsDeferred.await(),
                        summaries = summaries,
                        editions = syncedEditions,
                        skipHapax = hapax,
                        overrides = overridesDeferred.await(),
                        measuredCpmByLang = measuredSpeedsDeferred.await(),
                        audioConfig = audioCfg,
                        azureVoices = voices,
                        duAccount = duAcctDeferred.await(),
                        hasLtp = hasLtp,
                        hasKiwi = hasKiwi,
                        hasSudachi = hasSudachi,
                    )
                }
            }
            if (loaded.hasLtp && ltpState == LtpModelState.Missing) ltpState = LtpModelState.Ready
            if (loaded.hasKiwi && kiwiState == LtpModelState.Missing) kiwiState = LtpModelState.Ready
            if (loaded.hasSudachi && sudachiState == LtpModelState.Missing) sudachiState = LtpModelState.Ready
            StartSteps.mark("background")
            this.dictionaries = loaded.dicts
            popupSettings.freqSortDictId?.let { id ->
                if (loaded.dicts.any { it.id == id }) {
                    viewModelScope.launch(Dispatchers.IO) {
                        quietly { dictStore.setFreqSort(id) }
                    }
                }
            }
            this.vocabulary = loaded.vocab
            this.anki = loaded.anki
            history.vocabulary(loaded.vocab, loaded.anki)
            this.skipHapax = loaded.skipHapax
            this.bookAnalysisOverrides = loaded.overrides
            this.measuredCpmByLang = loaded.measuredCpmByLang
            this.customColumns = loaded.cols
            this.bookSeconds = loaded.secs
            this.shelfSummaries = loaded.summaries
            this.catalogueEditions = loaded.editions
            this.readAloudConfig = loaded.audioConfig
            this.azureVoices = loaded.azureVoices
            this.duChineseAccount = loaded.duAccount
            // Before the words are there, because nothing is analysed without them.
            val closedBy = withContext(Dispatchers.IO) { runCatching { analysisGuard.leftOut() }.getOrDefault(emptyList()) }
            synchronized(vocabLock) { matcherInstance = loaded.matcher }
            phase1.books.filter { it.id in closedBy }.takeIf { it.isNotEmpty() }?.let { left ->
                val what = if (left.size == 1) "“${left.single().title}”" else "${left.size} books"
                edited = Edited("夜读 closed while analysing $what. It is left out for now; Reanalyse in the Library tries again.", null)
            }
            if (reviewKnownByLang.isNotEmpty()) viewModelScope.launch { refreshAnkiWords() }
            // Older installs that have not set studiedLanguages yet: auto-seed from the
            // distinct languages of books already in the Library.
            if (studiedLanguages.isEmpty() && syncSettingsTs.getLong("studied_languages", 0L) == 0L && phase1.books.isNotEmpty()) {
                val bookCodes = BookLanguage.languageGroups
                    .map { it.dictCode }
                    .filter { code -> phase1.books.any { it.language.dictCode == code } }
                if (bookCodes.isNotEmpty()) {
                    libraryMetaStore.saveStudiedLanguages(bookCodes)
                    studiedLanguages = bookCodes
                    markLanguagesPrompted(bookCodes)
                }
            }
            // On existing installs that predated the setup wizard, pre-seed promptedLanguages
            // with every language the user already has books or vocabulary in so only genuinely
            // new languages trigger the New-Language mini-wizard later.
            val readerPrefs = appContext.getSharedPreferences("reader", android.content.Context.MODE_PRIVATE)
            if (firstRunWizardCompleted(readerPrefs) && promptedLanguages.isEmpty()) {
                val existingCodes = activeLanguageCodes(phase1.books, loaded.vocab, studiedLanguages)
                if (existingCodes.isNotEmpty()) {
                    markLanguagesPrompted(existingCodes)
                }
            }
            vocabVersion++
            FirstHome.libraryRead()
            review.open()
            FirstScreen.await()
            viewModelScope.launch(Dispatchers.IO) {
                repairHistoryAliases()
                if (ReaderTypefaces.hasRelayed(appContext)) {
                    val scanned = runCatching { ReaderFontStore(appContext).scan() }.getOrDefault(emptyList())
                    ReaderTypefaces.reconcileRelayed(appContext, scanned)
                }
            }
            history.reconcile()
            followReplacements()
            // Refresh live AnkiDroid decks/models off the critical startup path.
            if (loaded.anki.config.enabled && loaded.anki.connection == AnkiConnectionState.Ready) {
                viewModelScope.launch {
                    val live = withContext(Dispatchers.IO) { loadAnkiStateInternal(sortSources = false) }
                    anki = live
                    if (live.snapshot.outdated && live.config.enabled && live.connection == AnkiConnectionState.Ready) {
                        syncAnkiStatuses()
                    }
                }
            }
            viewModelScope.launch {
                ankiWaiting = withContext(Dispatchers.IO) { ankiWaitingStore.cards() }
                sendWaitingAnkiCards(anki)
            }
            if (kiwiOutdated) upgradeKiwi()
            // Warm lookup tables & library word counts quietly in the background after initial paint.
            viewModelScope.launch(Dispatchers.IO) {
                quietly { io.github.caocaochan.hanstat.readerbridge.warmVocabTables() }
                ensureLibraryWordCountsAsync()
            }
            // Lazily analyze any uncached imported books in the background so shelf coverage is ready.
            if (phase1.books.any { it.id !in loaded.summaries }) {
                viewModelScope.launch { ensureProfilesAnalyzed(phase1.books) }
            }
            // Existing installations may have received all marks before
            // analysis finished. Also repair a fully cached shelf on upgrade.
            if (vocabulary.readBooks.any { !it.noWords && (vocabulary.acrossByLang[it.lang]?.minCount ?: 0u) == 0u }) {
                scheduleReadingRefresh()
            }
            // Quiet daily dictionary update check when opted in and >= 24h since last check.
            val nowMs = System.currentTimeMillis()
            if (dictAutoCheckUpdates &&
                loaded.dicts.any { it.isUpdatable } &&
                nowMs - dictStore.lastAutoCheckMs() >= 86_400_000L
            ) {
                checkDictionaryUpdates(silent = true)
            }
        }
    }

    /** [sortSources]: divide a choice that all languages shared; reads every deck, so not while the app starts. */
    private fun loadAnkiStateInternal(sortSources: Boolean = true): AnkiDroidState {
        val conn = ankiStore.connectionState()
        val savedConfig = ankiStore.loadConfig()
        val cachedSnap = ankiStore.loadCachedSnapshot()
        val syncedKnown = ankiStore.loadSyncedAnkiKnown()
        val read = if (conn != AnkiConnectionState.Ready) null else {
            runCatching { ankiStore.queryDecks() to ankiStore.queryModels() }
                .onFailure { android.util.Log.w("OfflineLibraryModel", "Couldn't read AnkiDroid's decks", it) }
                .getOrNull()
        }
        if (read == null) {
            if (conn != AnkiConnectionState.Ready && conn != AnkiConnectionState.NotAnswering) {
                return AnkiDroidState(connection = conn, config = savedConfig, snapshot = cachedSnap, syncedKnown = syncedKnown)
            }
            val (decks, models) = ankiStore.lastCollection()
            return AnkiDroidState(AnkiConnectionState.NotAnswering, decks, models, savedConfig, cachedSnap, syncedKnown)
        }
        val (decks, models) = read
        ankiStore.rememberCollection(decks, models)
        val resolvedDeck = decks.firstOrNull { it.id == savedConfig.deckId } ?: decks.firstOrNull()
        val resolvedModel = models.firstOrNull { it.id == savedConfig.modelId } ?: models.firstOrNull()
        var cfg = savedConfig.copy(
            deckId = resolvedDeck?.id ?: savedConfig.deckId,
            deckName = resolvedDeck?.name ?: savedConfig.deckName,
            modelId = resolvedModel?.id ?: savedConfig.modelId,
            modelName = resolvedModel?.name ?: savedConfig.modelName,
            wordFieldIndex = resolvedModel?.let { savedConfig.wordFieldIndex.coerceIn(0, it.fields.lastIndex) }
                ?: savedConfig.wordFieldIndex.coerceAtLeast(0),
            meaningFieldIndex = resolvedModel?.let {
                if (savedConfig.meaningFieldIndex in it.fields.indices) savedConfig.meaningFieldIndex
                else (1.coerceAtMost(it.fields.lastIndex))
            } ?: savedConfig.meaningFieldIndex,
        )
        // A failed read leaves it for the next time; so does an empty collection, until something is chosen.
        var empty = false
        if (sortSources && cfg.sources == null) {
            runCatching { ankiStore.sortSources(cfg, decks, models) }.onSuccess {
                if (it != null) cfg = cfg.copy(sources = it) else empty = true
            }
        }
        if (cfg != savedConfig || !ankiStore.hasScanSources()) ankiStore.saveConfig(cfg)
        if (empty) cfg = cfg.copy(sources = emptyMap())
        return AnkiDroidState(
            connection = conn,
            decks = decks,
            models = models,
            config = cfg,
            snapshot = cachedSnap,
            syncedKnown = syncedKnown,
        )
    }

    /** The Anki words of other devices that count here: in the languages without any here, or read there with a better analyzer. */
    private fun effectiveSyncedAnkiByLang(
        synced: SyncedAnkiKnownState = anki.syncedKnown,
        snapshot: AnkiCardSnapshot = anki.snapshot,
        enabled: Boolean = anki.config.enabled,
    ): Map<String, AnkiStatusWords> {
        if (!enabled || synced.byLang.isEmpty()) return emptyMap()
        val own = snapshot.byLang.filterValues { it.totalCount > 0 }.keys.toList()
        val langs = io.github.caocaochan.hanstat.readerbridge.syncAnkiKnownLangsToApply(synced.rawJson, deviceId, own)
        return synced.byLang.filterKeys { it in langs }
    }

    private fun rebuildMatcher(
        vocab: VocabularyState,
        snapshot: AnkiCardSnapshot,
        hapax: Boolean = skipHapax,
        syncedAnki: SyncedAnkiKnownState = anki.syncedKnown,
    ): VocabMatcher {
        val effectiveSnap = mergeReviewIntoSnapshot(if (anki.config.enabled) snapshot else AnkiCardSnapshot())
        val next = VocabMatcher(vocab.toSnapshotInput(effectiveSnap, skipHapax = hapax, syncedAnki = effectiveSyncedAnkiByLang(syncedAnki, snapshot)))
        if (!anki.syncing) history.vocabulary(vocab, anki.copy(snapshot = snapshot))
        synchronized(vocabLock) {
            // Begun before the words were loaded: it must not take the place of the real one.
            if (vocab === VocabularyState.NotLoaded && vocabulary !== vocab) return matcherInstance ?: next
            matcherInstance = next
            analysisCacheKey = null
            analysisCacheSession = null
        }
        return next
    }

    /** As other devices know this phone. */
    private val deviceId by lazy { LanPeerStore(appContext).deviceId() }

    /** After a saved passage, bookmark or note was changed here. */
    fun savedItemsChanged() {
        lan.notifyLocalChange()
        dropbox.notifyLocalChange()
    }

    /** Jieba, if the user chose it for this book or for all. A better analysis from elsewhere is not used then. */
    private fun segmenterChoice(ofBook: String?): String? = ofBook ?: "jieba".takeIf { preferJieba }

    /** Which segmenters the counts come from now (part of the cache keys). */
    // A model still loading counts as loaded: at start the cached profiles are found under its
    // tag, and nothing is analysed until it is ready ([segmentersLoading]). Before, every start
    // analysed the shelf with jieba, pruned the LTP profiles, then analysed it again.
    private fun segmenterTag(): String =
        (if (!preferJieba && (ltpStore.isLoaded() || ltpState == LtpModelState.Loading || ltpState == LtpModelState.Ready)) "ltp" else "jieba") +
            (if (kiwiOutdated || kiwiStore.isLoaded() || kiwiState == LtpModelState.Loading || kiwiState == LtpModelState.Ready) "-kiwi" else "")

    /**
     * Another version of Kiwi analyses Korean books again, and only those. What the last version
     * found stays until the new model is there.
     */
    private fun segmenterTag(book: ImportedBook, tag: String = segmenterTag()): String =
        if (book.language == BookLanguage.Korean && !kiwiOutdated) tag.replace("-kiwi", "-kiwi${kiwiStore.version}") else tag

    fun updateSkipHapax(skip: Boolean) {
        if (skipHapax == skip) return
        skipHapax = skip
        libraryMetaStore.saveSkipHapax(skip)
        touchSyncSettingTs("skip_hapax")
        lan.notifyLocalChange()
        dropbox.notifyLocalChange()
        val curVocab = vocabulary
        val curSnap = anki.snapshot
        viewModelScope.launch {
            withContext(Dispatchers.Default) {
                rebuildMatcher(curVocab, curSnap, skip)
            }
            vocabVersion++
            refreshShelfSummariesAsync()
        }
    }

    /**
     * Rebuild the matcher after a segmenter or Kiwi change: the words of
     * Anki's notes are cut by them (desktop `anki::Collection::knowledge`).
     */
    private suspend fun refreshAnkiWords() {
        val curVocab = vocabulary
        val curSnap = anki.snapshot
        withContext(Dispatchers.Default) { rebuildMatcher(curVocab, curSnap) }
        vocabVersion++
    }

    fun updatePreferJieba(prefer: Boolean) {
        if (preferJieba == prefer) return
        preferJieba = prefer
        libraryMetaStore.savePreferJieba(prefer)
        setPreferJieba(prefer)
        viewModelScope.launch { refreshAnkiWords() }
        synchronized(vocabLock) {
            analysisCacheKey = null
            analysisCacheSession = null
            chineseCutter = null
        }
        vocabVersion++
        refreshShelfSummariesAsync()
        val currentBooks = books.filter { it.language.isChinese }
        if (currentBooks.isNotEmpty()) {
            viewModelScope.launch { ensureProfilesAnalyzed(currentBooks) }
        }
    }

    private fun bookLanguages() = books.associate { it.id to it.language.dictCode }

    fun updateReadingPathPlan(transform: (ReadingPathPlanPrefs) -> ReadingPathPlanPrefs) {
        val prev = readingPathPlan
        val next = transform(prev)
        if (next == prev) return
        val ruleChanged = next.minMeetings != prev.minMeetings || next.retentionPercent != prev.retentionPercent
        readingPathPlan = next
        if (ruleChanged) {
            shelfPrefs = shelfPrefs.copy(
                readMinCount = next.minMeetings.coerceIn(1, 999),
                readPercent = next.retentionPercent.coerceIn(1, 100),
            )
        }
        viewModelScope.launch(Dispatchers.IO) {
            libraryMetaStore.saveReadingPathPlan(next)
            if (ruleChanged) {
                libraryMetaStore.saveReadRule(next.minMeetings, next.retentionPercent)
            }
            touchSyncSettingTs("reading_plan")
        }
        if (ruleChanged) {
            viewModelScope.launch {
                reconcileReadBooksWithRule(
                    percent = next.retentionPercent,
                    minCount = next.minMeetings,
                    reselectBooks = true,
                    notifySync = true,
                )
            }
        } else {
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    /** LTP or Kiwi on its way: analysis waits for it (its load analyses the shelf). */
    private fun segmentersLoading(): Boolean =
        ltpState == LtpModelState.Loading || kiwiState == LtpModelState.Loading

    internal fun profileFileFor(
        book: ImportedBook,
        matcher: VocabMatcher? = matcherInstance,
        tagOverride: String? = null,
    ): File {
        // Names and word lists change Chinese segmentation, as on the desktop.
        val words = matcher?.segmentationDigest()?.take(8) ?: "none"
        // Korean TXT now analyses named sections and keeps the paragraph boundaries in its fallback.
        val sections = if (book.isKoreanTxt) "_chapters" else ""
        val tag = segmenterTag(book, tagOverride ?: segmenterTag())
        val safeKey = "${book.id}_${book.options.encoding.name}_${book.options.language.name}_${tag}_${words}$sections"
        return File(analysisCacheDir, "$safeKey.bin")
    }

    private fun loadCachedSummariesInternal(
        bookList: List<ImportedBook>,
        matcher: VocabMatcher,
        tagOverride: String? = null,
    ): Map<String, ShelfBookSummary> {
        if (bookList.isEmpty()) return emptyMap()
        val paths = bookList.map { profileFileFor(it, matcher, tagOverride).path }
        val results = summarizeCachedProfiles(paths, matcher)
        return buildMap(bookList.size) {
            bookList.forEachIndexed { idx, book ->
                results.getOrNull(idx)?.let { put(book.id, it) }
            }
        }
    }

    private fun refreshShelfSummariesAsync() {
        val currentBooks = books
        val matcher = matcherInstance ?: return
        viewModelScope.launch {
            val updated = withContext(Dispatchers.Default) {
                loadCachedSummariesInternal(currentBooks, matcher)
            }
            shelfSummaries = updated
            // Names or word lists changed: those books are counted again.
            if (currentBooks.any { it.id !in updated }) ensureProfilesAnalyzed(currentBooks)
        }
    }

    /** Delete a book's profiles other than `keep` (older versions, segmenters, word lists). */
    private fun pruneProfiles(book: ImportedBook, keep: File) {
        analysisCacheDir.listFiles()
            ?.filter { it.name.startsWith("${book.id}_") && it.name != keep.name }
            ?.forEach { it.delete() }
    }

    suspend fun ensureBookProfile(book: ImportedBook): ShelfBookSummary? {
        val matcher = matcherInstance ?: return null
        val file = profileFileFor(book, matcher)
        if (file.isFile) {
            val cached = withContext(Dispatchers.Default) {
                summarizeCachedProfiles(listOf(file.path), matcher).firstOrNull()
            }
            if (cached != null) {
                val latest = matcherInstance
                val fresh = if (latest != null && latest !== matcher) {
                    withContext(Dispatchers.Default) {
                        val latestFile = profileFileFor(book, latest)
                        if (latestFile.isFile) summarizeCachedProfiles(listOf(latestFile.path), latest).firstOrNull()
                        else null
                    }
                } else cached
                if (fresh != null) {
                    withContext(Dispatchers.Main) { shelfSummaries = shelfSummaries + (book.id to fresh) }
                }
                return fresh
            }
        }
        val guardKey = analysisGuardKey()
        if (segmentersLoading() || analysisGuard.isLeftOut(book.id, guardKey)) return null
        val overrides = analysisOverridesFor(book.id)
        val effLang = (overrides.languageOverride?.let { n -> BookLanguage.entries.firstOrNull { it.name == n } } ?: book.language).dictCode
        val effEnc = overrides.encodingOverride ?: book.options.encoding.wire
        val syncedFile = syncedAnalysisFile(book.id)
        val built = withContext(Dispatchers.Default) {
            runCatching {
                if (syncedFile.isFile && io.github.caocaochan.hanstat.readerbridge.syncedAnalysisBeatsLocal(
                        syncedFile.path, effLang, effEnc, segmenterChoice(overrides.segmenterOverride),
                    )
                ) {
                    io.github.caocaochan.hanstat.readerbridge.materializeSyncedBookProfile(
                        syncedFile.path, file.path, matcher,
                    ).also { pruneProfiles(book, file) }
                } else {
                    analysisGuard.analysing(book.id, guardKey) {
                        book.open().use { reader ->
                            io.github.caocaochan.hanstat.readerbridge.buildAndSaveBookProfileWithSync(
                                reader, matcher, file.path, syncedFile.path, book.id, effEnc,
                                overrides.languageOverride?.let { n -> BookLanguage.entries.firstOrNull { it.name == n }?.dictCode },
                                System.currentTimeMillis().toULong(),
                                deviceId,
                            )
                        }
                    }.also { pruneProfiles(book, file) }
                }
            }.getOrNull()
        } ?: return null
        val latest = matcherInstance
        val summary = if (latest != null && latest !== matcher) {
            val latestFile = profileFileFor(book, latest)
            if (latestFile == file && file.isFile) {
                withContext(Dispatchers.Default) {
                    summarizeCachedProfiles(listOf(file.path), latest).firstOrNull()
                } ?: built
            } else {
                // Vocabulary/segmentation changed while analyzing; let the newer analysis write the summary.
                return null
            }
        } else built
        withContext(Dispatchers.Main) {
            shelfSummaries = shelfSummaries + (book.id to summary)
            if (vocabulary.readBooks.any { it.bookId == book.id && !it.noWords }) scheduleReadingRefresh()
        }
        return summary
    }

    suspend fun ensureProfilesAnalyzed(targetBooks: List<ImportedBook>) {
        val initialMatcher = matcherInstance ?: return
        // Missing or unreadable (written by an older profile version or another segmenter).
        val readable = withContext(Dispatchers.Default) { loadCachedSummariesInternal(targetBooks, initialMatcher) }
        val guardKey = analysisGuardKey()
        val uncached = targetBooks.filter { it.id !in readable && !analysisGuard.isLeftOut(it.id, guardKey) }
        if (uncached.isEmpty() || segmentersLoading()) {
            val latestMatcher = matcherInstance ?: initialMatcher
            val refreshed = withContext(Dispatchers.Default) {
                loadCachedSummariesInternal(books, latestMatcher)
            }
            withContext(Dispatchers.Main) { shelfSummaries = refreshed }
            return
        }
        try {
            uncached.forEachIndexed { index, book ->
                val curMatcher = matcherInstance ?: return
                ensureModelLoadedFor(book.language)
                withContext(Dispatchers.Main) {
                    analysisProgress = "Analyzing ${index + 1} of ${uncached.size}: ${book.title}"
                }
                val file = profileFileFor(book, curMatcher)
                val overrides = analysisOverridesFor(book.id)
                val effLang = (overrides.languageOverride?.let { n -> BookLanguage.entries.firstOrNull { it.name == n } } ?: book.language).dictCode
                val effEnc = overrides.encodingOverride ?: book.options.encoding.wire
                val syncedFile = syncedAnalysisFile(book.id)
                val built = withContext(Dispatchers.Default) {
                    runCatching {
                        if (syncedFile.isFile && io.github.caocaochan.hanstat.readerbridge.syncedAnalysisBeatsLocal(
                                syncedFile.path, effLang, effEnc, segmenterChoice(overrides.segmenterOverride),
                            )
                        ) {
                            io.github.caocaochan.hanstat.readerbridge.materializeSyncedBookProfile(
                                syncedFile.path, file.path, curMatcher,
                            ).also { pruneProfiles(book, file) }
                        } else {
                            analysisGuard.analysing(book.id, guardKey) {
                                book.open().use { reader ->
                                    io.github.caocaochan.hanstat.readerbridge.buildAndSaveBookProfileWithSync(
                                        reader, curMatcher, file.path, syncedFile.path, book.id, effEnc,
                                        overrides.languageOverride?.let { n -> BookLanguage.entries.firstOrNull { it.name == n }?.dictCode },
                                        System.currentTimeMillis().toULong(),
                                        deviceId,
                                    )
                                }
                            }.also { pruneProfiles(book, file) }
                        }
                    }.getOrNull()
                }
                if (built != null) {
                    val latest = matcherInstance
                    val summary = if (latest != null && latest !== curMatcher) {
                        val latestFile = profileFileFor(book, latest)
                        if (latestFile == file && file.isFile) {
                            withContext(Dispatchers.Default) {
                                summarizeCachedProfiles(listOf(file.path), latest).firstOrNull()
                            }
                        } else null
                    } else built
                    if (summary != null) {
                        withContext(Dispatchers.Main) {
                            shelfSummaries = shelfSummaries + (book.id to summary)
                        }
                    }
                }
            }
        } finally {
            withContext(Dispatchers.Main) {
                analysisProgress = null
                if (uncached.any { b -> vocabulary.readBooks.any { it.bookId == b.id && !it.noWords } }) {
                    scheduleReadingRefresh()
                }
            }
        }
    }

    fun triggerMissingProfileAnalysis() {
        val currentBooks = books
        if (currentBooks.isNotEmpty()) {
            viewModelScope.launch { ensureProfilesAnalyzed(currentBooks) }
        }
    }

    fun updateShelfSort(sort: ShelfSort) {
        val ascending = if (shelfPrefs.sort == sort) {
            !shelfPrefs.sortAscending
        } else {
            sort == ShelfSort.Title || sort == ShelfSort.UnknownWords
        }
        shelfPrefs = shelfPrefs.copy(sort = sort, sortAscending = ascending)
        viewModelScope.launch(Dispatchers.IO) { libraryMetaStore.saveSort(sort, ascending) }
    }

    fun toggleShelfSortDirection() {
        val next = !shelfPrefs.sortAscending
        shelfPrefs = shelfPrefs.copy(sortAscending = next)
        viewModelScope.launch(Dispatchers.IO) { libraryMetaStore.saveSortAscending(next) }
    }

    fun toggleShelfColumn(column: ShelfColumn, enabled: Boolean) {
        val next = if (enabled) shelfPrefs.columns + column else shelfPrefs.columns - column
        shelfPrefs = shelfPrefs.copy(columns = next)
        viewModelScope.launch(Dispatchers.IO) { libraryMetaStore.saveColumns(next) }
    }

    fun addCustomColumn(name: String, type: CustomColumnType) {
        viewModelScope.launch {
            customColumns = withContext(Dispatchers.IO) { libraryMetaStore.addColumn(name, type) }
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    fun setCustomColumnVisible(columnId: String, visible: Boolean) {
        viewModelScope.launch {
            customColumns = withContext(Dispatchers.IO) { libraryMetaStore.setColumnVisible(columnId, visible) }
            touchSyncSettingTs("column_layout")
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    fun renameCustomColumn(columnId: String, newName: String) {
        viewModelScope.launch {
            customColumns = withContext(Dispatchers.IO) { libraryMetaStore.renameColumn(columnId, newName) }
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    fun moveCustomColumn(columnId: String, delta: Int) {
        viewModelScope.launch {
            customColumns = withContext(Dispatchers.IO) { libraryMetaStore.moveColumn(columnId, delta) }
            touchSyncSettingTs("column_layout")
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    fun deleteCustomColumn(columnId: String) {
        viewModelScope.launch {
            val (next, snap) = withContext(Dispatchers.IO) { libraryMetaStore.deleteColumnWithSnapshot(columnId) }
            customColumns = next
            if (snap != null) lastDeletedColumn = snap
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    fun undoDeleteCustomColumn() {
        val snap = lastDeletedColumn ?: return
        lastDeletedColumn = null
        viewModelScope.launch {
            customColumns = withContext(Dispatchers.IO) { libraryMetaStore.restoreColumn(snap) }
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    fun setBookCustomValue(bookId: String, columnId: String, value: String) {
        viewModelScope.launch {
            customColumns = withContext(Dispatchers.IO) { libraryMetaStore.setBookValue(bookId, columnId, value) }
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    fun analysisOverridesFor(bookId: String): BookAnalysisOverrides =
        bookAnalysisOverrides[bookId] ?: BookAnalysisOverrides()

    fun updateBookAnalysisOverrides(bookId: String, overrides: BookAnalysisOverrides) {
        val next = if (overrides.isEmpty) bookAnalysisOverrides - bookId else bookAnalysisOverrides + (bookId to overrides)
        bookAnalysisOverrides = next
        viewModelScope.launch(Dispatchers.IO) {
            libraryMetaStore.saveBookAnalysisOverrides(bookId, overrides)
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    suspend fun previewMarkBookRead(book: ImportedBook, percent: Int, minCount: Int): MarkReadPreview? {
        val matcher = matcherInstance ?: return null
        ensureBookProfile(book) ?: return null
        val path = profileFileFor(book).path
        return withContext(Dispatchers.Default) {
            runCatching {
                previewMarkRead(path, matcher, percent.coerceIn(1, 100).toUByte(), minCount.coerceIn(1, 999).toUInt())
            }.getOrNull()
        }
    }

    suspend fun previewMarkBookReadFull(book: ImportedBook, percent: Int, minCount: Int): MarkReadFullPreview? {
        val cleanPercent = percent.coerceIn(1, 100)
        val cleanMin = minCount.coerceIn(1, 999)
        val matcher = matcherInstance ?: return null
        val base = previewMarkBookRead(book, cleanPercent, cleanMin) ?: return null
        val lang = book.language.dictCode
        val currentBooks = books
        val existingVocab = vocabulary
        val (newlyLearned, acrossNew) = withContext(Dispatchers.Default) {
            val newWords = base.selectedWords.filterNot { matcher.isKnown(it, lang) }
            val booksById = currentBooks.associateBy { it.id }
            val otherRead = existingVocab.readBooks.filter { it.lang == lang && it.bookId != book.id && !it.noWords }
            if (otherRead.isEmpty()) return@withContext newWords to emptyList<String>()
            val existingAcross = existingVocab.across(lang).toSet()
            val profiles = buildList {
                otherRead.forEach { rb ->
                    booksById[rb.bookId]?.let { profileFileFor(it).takeIf(File::isFile)?.path }?.let(::add)
                }
                profileFileFor(book).takeIf(File::isFile)?.path?.let(::add)
            }
            val taken = buildList {
                otherRead.forEach { rb ->
                    if (booksById[rb.bookId]?.let { profileFileFor(it).isFile } == true) add(rb.words)
                }
                if (profileFileFor(book).isFile) add(base.selectedWords)
            }
            if (profiles.size < 2 || profiles.size != taken.size) return@withContext newWords to emptyList<String>()
            val allAcross = runCatching {
                computeAcrossBooksLearned(
                    profilePaths = profiles,
                    takenWordsPerBook = taken,
                    minCount = cleanMin.toUInt(),
                    foldChinese = lang == "zh" && existingVocab.matchScriptVariants,
                )
            }.getOrDefault(emptyList())
            newWords to allAcross.filter { it !in existingAcross }
        }
        return MarkReadFullPreview(base = base, newlyLearnedWords = newlyLearned, acrossNewWords = acrossNew)
    }

    // Each mark reads and then replaces the same vocabulary and shelf snapshots.
    private val readMarkMutex = kotlinx.coroutines.sync.Mutex()

    fun markBookRead(
        book: ImportedBook,
        percent: Int,
        minCount: Int,
        started: Long? = null,
        finished: Long? = null,
        noWords: Boolean = false,
    ) {
        viewModelScope.launch {
            readMarkMutex.withLock {
                saveReadMark(book, percent, minCount, started, finished, noWords)
            }
        }
    }

    private suspend fun saveReadMark(
        book: ImportedBook, percent: Int, minCount: Int, started: Long?, finished: Long?, noWords: Boolean,
        /** Take the words again: the book has another file. */
        again: Boolean = false,
    ) {
        val cleanPercent = percent.coerceIn(1, 100)
        val cleanMin = minCount.coerceIn(1, 999)
        val previous = vocabulary.readBooks.firstOrNull { it.bookId == book.id }
        // After any earlier unmarking (here or synced), so sync keeps this mark.
        val synced = withContext(Dispatchers.IO) { tombstonesStore.load().synced }
        val markedAt = synced.readMarkAtMs(
            book.id,
            maxOf(System.currentTimeMillis(), ((previous?.markedAt ?: 0L) / 1000 + 1) * 1000),
        )
        if (!again && previous != null && previous.minCount == cleanMin && previous.percent == cleanPercent && previous.noWords == noWords) {
            val record = previous.copy(started = started, finished = finished, markedAt = markedAt,
                han = previous.han.takeIf { it > 0 } ?: shelfSummaries[book.id]?.totalCharacters?.toLong() ?: 0L)
            vocabulary = withContext(Dispatchers.IO) { vocabStore.updateReadingDates(record) }
            vocabVersion++
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
            return
        }
        if (!again) shelfPrefs = shelfPrefs.copy(readMinCount = cleanMin, readPercent = cleanPercent)
        val selectedWords = if (noWords) {
            if (shelfSummaries[book.id] == null) ensureBookProfile(book)
            emptyList()
        } else {
            (previewMarkBookRead(book, cleanPercent, cleanMin) ?: return).selectedWords
        }
        val lang = book.language.dictCode
        val snap = anki.snapshot
        val currentBooks = books
        val updated = withContext(Dispatchers.IO) {
            if (!again) libraryMetaStore.saveReadRule(cleanMin, cleanPercent)
            val updatedBook = storage.updateShelf(book, read = true)
            val record = ReadBookRecord(
                bookId = book.id,
                title = book.title,
                lang = lang,
                minCount = cleanMin,
                percent = cleanPercent,
                words = selectedWords,
                markedAt = markedAt,
                started = started,
                finished = finished,
                han = shelfSummaries[book.id]?.totalCharacters?.toLong() ?: 0L,
                noWords = noWords,
            )
            val existingVocab = vocabStore.load()
            val allReadInLang = (existingVocab.readBooks.filter { it.lang == lang && it.bookId != book.id } + record)
                .filterNot { it.noWords }
            val booksById = currentBooks.associateBy { it.id }
            val base = if (previous != null) existingVocab.copy(acrossByLang = existingVocab.acrossByLang - lang) else existingVocab
            val across = readAcross(booksById, cleanMin)(allReadInLang, lang, base)
            val nextVocab = vocabStore.recordReadBook(record, across)
            val nextMatcher = rebuildMatcher(nextVocab, snap)
            val nextSummaries = loadCachedSummariesInternal(
                currentBooks.map { if (it.id == book.id) updatedBook else it },
                nextMatcher,
            )
            Triple(updatedBook, nextVocab, nextSummaries)
        }
        books = books.map { if (it.id == book.id) updated.first else it }
        vocabulary = updated.second
        shelfSummaries = updated.third
        vocabVersion++
        lan.notifyLocalChange()
        dropbox.notifyLocalChange()
    }

    /** Only the start date: the books stay unread. None takes it away. */
    fun setBooksStarted(targets: List<ImportedBook>, day: Long?) {
        viewModelScope.launch {
            withContext(Dispatchers.IO) { for (book in targets) bookStarts.set(book.id, day) }
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    /** Today becomes the start date of a book that has none and was not read here before. */
    fun trackingStarted(book: ImportedBook) {
        val today = localReadingDayEpoch(trackerSettings.dayStartHour)
        if (book.id in bookStarts.days || vocabulary.readBooks.any { it.bookId == book.id }) return
        viewModelScope.launch(Dispatchers.IO) {
            if (stats.bookTotals(book.id).firstDayEpoch == null) bookStarts.startWithTracking(book.id, today)
        }
    }

    fun unmarkBookRead(book: ImportedBook) = unmarkReadBook(book.id, book.language.dictCode)

    /**
     * Takes back a read mark, also for a book no longer in the library (its mark outlives it). The
     * unmarking is remembered for sync, so a device that still has the mark can't bring it back.
     */
    fun unmarkReadBook(bookId: String, lang: String) {
        viewModelScope.launch {
            readMarkMutex.withLock { removeReadMark(bookId, lang) }
        }
    }

    private suspend fun removeReadMark(bookId: String, lang: String) {
        val code = normalizeVocabLang(lang)
        val snap = anki.snapshot
        val currentBooks = books
        val book = currentBooks.firstOrNull { it.id == bookId }
        val minCount = shelfPrefs.readMinCount
        val mark = vocabulary.readBooks.firstOrNull { it.bookId == bookId }
        val updated = withContext(Dispatchers.IO) {
            val updatedBook = book?.let { storage.updateShelf(it, read = false) }
            // The start date outlives the mark: the book is only not finished after all.
            if (mark != null) bookStarts.set(bookId, mark.started)
            tombstonesStore.recordReadUnmarked(bookId)
            val existingVocab = vocabStore.load()
            val remainingRead = existingVocab.readBooks.filter { it.lang == code && it.bookId != bookId }
            val booksById = currentBooks.associateBy { it.id }
            val base = existingVocab.copy(acrossByLang = existingVocab.acrossByLang - code)
            val across = readAcross(booksById, minCount)(remainingRead, code, base)
            val nextVocab = vocabStore.removeReadBook(bookId, code, across)
            val nextMatcher = rebuildMatcher(nextVocab, snap)
            val nextSummaries = loadCachedSummariesInternal(
                currentBooks.map { if (it.id == bookId && updatedBook != null) updatedBook else it },
                nextMatcher,
            )
            Triple(updatedBook, nextVocab, nextSummaries)
        }
        updated.first?.let { updatedBook -> books = books.map { if (it.id == bookId) updatedBook else it } }
        vocabulary = updated.second
        shelfSummaries = updated.third
        vocabVersion++
        lan.notifyLocalChange()
        dropbox.notifyLocalChange()
    }

    fun setLearnedWordTakenBack(word: String, language: BookLanguage, takenBack: Boolean) {
        viewModelScope.launch {
            val snap = anki.snapshot
            val currentBooks = books
            val updated = withContext(Dispatchers.IO) {
                val state = vocabStore.setTakenBack(word, language.dictCode, takenBack)
                val nextMatcher = rebuildMatcher(state, snap)
                state to loadCachedSummariesInternal(currentBooks, nextMatcher)
            }
            vocabulary = updated.first
            shelfSummaries = updated.second
            vocabVersion++
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    /**
     * Desktop Library Stats › Vocabulary for one language's shelf (the shared
     * `hanstat_reading_core::libstats`): analyses any book not analysed yet first.
     */
    suspend fun computeCollection(language: BookLanguage): LibraryStatsReport? {
        val matcher = matcherInstance ?: return null
        val langCode = language.dictCode
        val targets = books.filter { it.language.dictCode == langCode }
        ensureProfilesAnalyzed(targets)
        val paths = targets.map { profileFileFor(it, matcher).path }
        return withContext(Dispatchers.Default) {
            io.github.caocaochan.hanstat.readerbridge.libraryStats(paths, matcher, langCode, 120u)
        }
    }

    private fun buildReadingPathInputs(
        language: BookLanguage,
        excludedIds: Set<String> = emptySet(),
    ): List<ReadingPathBookInput> {
        val langCode = language.dictCode
        val unread = books.filter {
            it.language.dictCode == langCode && !it.read && it.id !in excludedIds
        }
        return unread.map { book ->
            val place = places[book.id]
            ReadingPathBookInput(
                bookId = book.id,
                title = book.title,
                profilePath = profileFileFor(book).path,
                series = book.series,
                seriesIndexTenths = book.seriesIndexTenths,
                progressPercent = (place?.progress ?: 0).coerceIn(0, 99).toUByte(),
                openedAt = place?.openedAt ?: 0L,
                styleOffset = 0.0,
            )
        }
    }

    private suspend fun reconcileReadBooksWithRule(
        percent: Int,
        minCount: Int,
        reselectBooks: Boolean,
        notifySync: Boolean,
    ) {
        val cleanPercent = percent.coerceIn(1, 100)
        val cleanMin = minCount.coerceIn(1, 999)
        readMarkMutex.withLock {
            val snap = anki.snapshot
            val currentBooks = withContext(Dispatchers.Main) { books }
            val currentMatcher = matcherInstance
            val result = withContext(Dispatchers.IO) {
                val booksById = currentBooks.associateBy { it.id }
                val synced = tombstonesStore.load().synced
                val reselect: ((ReadBookRecord) -> List<String>?)? = if (reselectBooks && currentMatcher != null) {
                    { rb ->
                        val book = booksById[rb.bookId]
                        val path = book?.let { profileFileFor(it).takeIf(File::isFile)?.path }
                        if (path != null) {
                            runCatching {
                                previewMarkRead(path, currentMatcher, cleanPercent.toUByte(), cleanMin.toUInt()).selectedWords
                            }.getOrNull()
                        } else {
                            null
                        }
                    }
                } else {
                    null
                }
                val updated = vocabStore.reapplyReadRule(
                    percent = cleanPercent,
                    minCount = cleanMin,
                    reselectWords = reselect,
                    across = readAcross(booksById, cleanMin),
                    markTimeFor = { rb, nowMs ->
                        synced.readMarkAtMs(
                            rb.bookId,
                            maxOf(nowMs, ((rb.markedAt / 1000L) + 1L) * 1000L),
                        )
                    },
                ) ?: return@withContext null
                val nextMatcher = rebuildMatcher(updated, snap)
                val nextSummaries = loadCachedSummariesInternal(currentBooks, nextMatcher)
                updated to nextSummaries
            } ?: return@withLock
            withContext(Dispatchers.Main) {
                vocabulary = result.first
                shelfSummaries = result.second
                vocabVersion++
                lookupsVersion++
            }
            if (notifySync) {
                lan.notifyLocalChange()
                dropbox.notifyLocalChange()
            }
        }
    }

    private fun readProfilePathsFor(language: BookLanguage): List<String> {
        val noWordsIds = vocabulary.readBooks.filter { it.noWords }.mapTo(hashSetOf()) { it.bookId }
        return books
            .filter { it.language.dictCode == language.dictCode && it.read && it.id !in noWordsIds }
            .map { profileFileFor(it).path }
            .filter { File(it).isFile }
    }

    private fun ReadingPathPlanPrefs.toNativeOptions(language: BookLanguage): ReadingPathOptions = ReadingPathOptions(
        studyBeforeBook = studyBeforeBook,
        targetPercent = targetPercent.coerceIn(50f, 100f),
        fixedWords = if (useFixedWords) fixedWordsCount.coerceIn(10, 5000).toUInt() else null,
        optimizeTotal = optimizeTotal,
        lookahead = lookahead.coerceIn(0f, 5f),
        incidentalLearning = incidentalLearning,
        keepSeries = keepSeries,
        minCount = minMeetings.coerceIn(1, 999).toUInt(),
        readPercent = retentionPercent.coerceIn(1, 100).toUByte(),
        manualOrder = manualOrder(language),
        readProfilePaths = readProfilePathsFor(language),
    )

    suspend fun computeReadingPathFor(
        language: BookLanguage,
        plan: ReadingPathPlanPrefs,
    ): ReadingPathResult {
        val matcher = matcherInstance ?: return ReadingPathResult(
            steps = emptyList(),
            totalWordsToStudy = 0u,
            peakWordsToStudy = 0u,
            totalWordsTaught = 0u,
            totalLookups = 0uL,
            minStepCoverage = 100f,
            pathVocabKnown = 0u,
            pathVocabTotal = 0u,
        )
        val excluded = plan.excluded(language)
        val targets = books.filter { it.language.dictCode == language.dictCode && !it.read && it.id !in excluded }
        ensureProfilesAnalyzed(targets)
        val inputs = buildReadingPathInputs(language, excluded)
        val nativeOpts = plan.toNativeOptions(language)
        return withContext(Dispatchers.Default) {
            computeReadingPathV2(inputs, matcher, nativeOpts)
        }
    }

    suspend fun exportReadingPathStudyTsv(
        language: BookLanguage,
        targetBookId: String,
        plan: ReadingPathPlanPrefs,
    ): String {
        val matcher = matcherInstance ?: throw IOException("Your vocabulary is still loading. Try again.")
        val book = books.firstOrNull { it.id == targetBookId } ?: throw IOException("This book is no longer in your Library.")
        val inputs = buildReadingPathInputs(language, plan.excluded(language))
        val nativeOpts = plan.toNativeOptions(language)
        val session = openBookAnalysis(book, book.language) ?: throw IOException("The book could not be analysed.")
        return withContext(Dispatchers.Default) {
            libraryCountsIn(language, matcher).use { library ->
                readingPathStepStudyTsvV2(inputs, matcher, targetBookId, nativeOpts, session, library, dictStore.openEngine())
            }
        }
    }

    // -------------------------------------------------------------------------
    // Stage 4A: Book audio (.hbook), Azure Neural TTS, and chapter sentences
    // -------------------------------------------------------------------------

    fun updateReadAloudConfig(transform: (ReadAloudConfig) -> ReadAloudConfig) {
        val next = transform(readAloudConfig)
        readAloudConfig = next
        ReadAloudEngine.updateConfig(next)
        touchSyncSettingTs("tts_prefs")
        viewModelScope.launch(Dispatchers.IO) {
            audioStore.saveConfig(next)
            val cached = audioStore.cachedAzureVoices(next.azureRegion)
            withContext(Dispatchers.Main) { azureVoices = cached }
        }
    }

    suspend fun refreshAzureVoices(): Result<Int> {
        val cfg = readAloudConfig
        return withContext(Dispatchers.IO) {
            runCatching {
                val list = audioStore.fetchAzureVoices(cfg.azureRegion, cfg.azureKey)
                withContext(Dispatchers.Main) { azureVoices = list }
                list.size
            }
        }
    }

    suspend fun scanBookAudioSummary(book: ImportedBook): BookAudioSummary? = withContext(Dispatchers.IO) {
        runCatching {
            book.open().use { reader -> audioStore.scan(reader, book.id) }
        }.getOrNull()
    }

    suspend fun loadChapterSpokenSentences(
        book: ImportedBook,
        spine: Int,
        preferredProfileId: String? = null,
    ): List<SpokenSentence> = withContext(Dispatchers.IO) {
        runCatching {
            val effectiveProfile = preferredProfileId ?: audioStore.preferredVoiceProfile(book.id)
            book.open().use { reader -> audioStore.chapterSentences(reader, spine, book.id, effectiveProfile) }
        }.getOrDefault(emptyList())
    }

    fun preferredBookVoiceProfile(bookId: String): String? = audioStore.preferredVoiceProfile(bookId)

    fun setBookPreferredVoiceProfile(bookId: String, profileId: String?) {
        audioStore.setPreferredVoiceProfile(bookId, profileId)
    }

    suspend fun loadNativeChapterAudio(book: ImportedBook, spine: Int): NativeChapterAudio? =
        withContext(Dispatchers.IO) {
            runCatching {
                val reader = openSession(book).reader
                audioStore.nativeChapterNarration(reader, spine, book.id)
            }.getOrNull()
        }

    fun duruEntries(): List<DuruEditionEntry> = cataloguesStore.loadDuruEntries()

    fun cachedSlowChinese(): List<SlowChineseEpisodeEntry> = cataloguesStore.loadCachedSlowChinese()

    suspend fun fetchSlowChinese(): List<SlowChineseEpisodeEntry> = withContext(Dispatchers.IO) {
        cataloguesStore.fetchSlowChineseArchive()
    }

    fun cachedDuChinese(): Pair<Long, List<DuChineseCourse>>? = cataloguesStore.loadCachedDuChinese()

    suspend fun fetchDuChinese(): Pair<Long, List<DuChineseCourse>> = withContext(Dispatchers.IO) {
        cataloguesStore.fetchDuChineseCatalogue()
    }

    suspend fun signInDuChinesePassword(email: String, password: String): DuChineseAccountState =
        withContext(Dispatchers.IO) {
            val state = cataloguesStore.signInDuChineseWithPassword(email, password)
            withContext(Dispatchers.Main) { duChineseAccount = state }
            state
        }

    suspend fun signInDuChineseCookie(cookie: String): DuChineseAccountState =
        withContext(Dispatchers.IO) {
            val state = cataloguesStore.signInDuChineseWithCookie(cookie)
            withContext(Dispatchers.Main) { duChineseAccount = state }
            state
        }

    suspend fun verifyDuChineseAccount(): Boolean = withContext(Dispatchers.IO) {
        val ok = cataloguesStore.checkDuChineseSession()
        val state = cataloguesStore.accountState()
        withContext(Dispatchers.Main) { duChineseAccount = state }
        ok
    }

    fun signOutDuChinese() {
        cataloguesStore.signOutDuChinese()
        duChineseAccount = cataloguesStore.accountState()
    }

    fun loadCataloguePrefs(): CataloguePrefs = cataloguesStore.loadPrefs()

    fun saveCataloguePrefs(prefs: CataloguePrefs) {
        viewModelScope.launch(Dispatchers.IO) { cataloguesStore.savePrefs(prefs) }
    }

    fun slowChineseSyncedPaths(): Set<String> = cataloguesStore.loadSlowChineseSyncedPaths()

    suspend fun loadDuCoverBitmap(url: String): android.graphics.Bitmap? = withContext(Dispatchers.IO) {
        cataloguesStore.loadDuCoverBitmap(url)
    }

    suspend fun duChineseEstimateContext(traditional: Boolean): Pair<String, Boolean> = withContext(Dispatchers.IO) {
        val matcher = currentVocabMatcher()
            ?: io.github.caocaochan.hanstat.readerbridge.VocabMatcher(vocabulary.toSnapshotInput(anki.snapshot, skipHapax = skipHapax, syncedAnki = effectiveSyncedAnkiByLang()))
        val hasKnowledge = matcher.knownWordCount("zh") > 0u
        val key = io.github.caocaochan.hanstat.readerbridge.duchineseEstimateInputsKey(matcher, traditional)
        key to hasKnowledge
    }

    suspend fun loadCachedDuChineseEstimates(): Map<ULong, DuChineseEstimate> = withContext(Dispatchers.IO) {
        cataloguesStore.loadDuChineseEstimates()
    }

    suspend fun saveDuChineseEstimates(estimates: Map<ULong, DuChineseEstimate>) = withContext(Dispatchers.IO) {
        cataloguesStore.saveDuChineseEstimates(estimates)
    }

    fun clearDuChineseEstimateHold() {
        cataloguesStore.clearDuHold()
    }

    suspend fun estimateDuChineseCourse(
        course: DuChineseCourse,
        traditional: Boolean,
        allowNetwork: Boolean,
        background: Boolean,
        existing: DuChineseEstimate? = null,
    ): DuChineseEstimate? = withContext(Dispatchers.IO) {
        val matcher = currentVocabMatcher()
            ?: io.github.caocaochan.hanstat.readerbridge.VocabMatcher(vocabulary.toSnapshotInput(anki.snapshot, skipHapax = skipHapax, syncedAnki = effectiveSyncedAnkiByLang()))
        if (matcher.knownWordCount("zh") == 0u) return@withContext null
        val inputsKey = io.github.caocaochan.hanstat.readerbridge.duchineseEstimateInputsKey(matcher, traditional)
        val triple = cataloguesStore.fetchDuChineseFirstReadableCrd(
            course = course,
            allowNetwork = allowNetwork,
            background = background,
        ) ?: return@withContext null
        val (chapter, hash, crdBytes) = triple
        val fullKey = "$inputsKey|$hash"
        if (existing != null && existing.key == fullKey) {
            return@withContext existing
        }
        val res = io.github.caocaochan.hanstat.readerbridge.estimateDuchineseCrdCoverage(
            crdJson = crdBytes,
            traditional = traditional,
            matcher = matcher,
        )
        DuChineseEstimate(
            key = fullKey,
            coveragePercent = res.coveragePct,
            chapter = chapter,
            totalCharacters = res.totalChars.toLong(),
            unknownUniqueWords = res.unknownUniqueWords.toInt(),
        )
    }

    suspend fun estimateDuruCoverage(entry: DuruEditionEntry): DuruCoverageEstimate = withContext(Dispatchers.IO) {
        val file = cataloguesStore.downloadDuruForEstimate(entry)
        val matcher = currentVocabMatcher()
            ?: io.github.caocaochan.hanstat.readerbridge.VocabMatcher(vocabulary.toSnapshotInput(anki.snapshot, skipHapax = skipHapax, syncedAnki = effectiveSyncedAnkiByLang()))
        io.github.caocaochan.hanstat.readerbridge.ReaderBook.open(
            file.absolutePath,
            io.github.caocaochan.hanstat.readerbridge.TextEncoding.AUTO,
            io.github.caocaochan.hanstat.readerbridge.TextLanguage.KOREAN,
        ).use { reader ->
            io.github.caocaochan.hanstat.readerbridge.BookAnalysisSession.build(reader, matcher, "ko").use { session ->
                val rep = session.report(matcher, emptyList(), 0u)
                val cov = if (rep.totalWords > 0u) {
                    (rep.knownWordOccurrences.toFloat() / rep.totalWords.toFloat()) * 100f
                } else 0f
                DuruCoverageEstimate(
                    coveragePercent = cov,
                    totalCharacters = rep.totalCharacters.toLong(),
                    uniqueWords = rep.uniqueWords.toInt(),
                    unknownUniqueWords = (rep.uniqueWords - rep.knownUniqueWords).toInt().coerceAtLeast(0),
                )
            }
        }
    }

    suspend fun downloadDuChineseAudioForBook(
        course: DuChineseCourse,
        editionKey: String,
        bookId: String,
        onProgress: (String) -> Unit,
    ): Int = withContext(Dispatchers.IO) {
        val count = cataloguesStore.downloadDuChineseMissingAudio(course, bookId, audioStore) { msg ->
            viewModelScope.launch(Dispatchers.Main) { onProgress(msg) }
        }
        val existing = catalogueEditions[editionKey]
        val updated = cataloguesStore.recordEdition(
            key = editionKey,
            record = CatalogueEditionRecord(
                bookId = bookId,
                updatedAt = System.currentTimeMillis(),
                chapterCount = existing?.chapterCount ?: course.lessonCount.coerceAtLeast(1),
                hasAudio = true,
            ),
        )
        withContext(Dispatchers.Main) {
            catalogueEditions = updated
            audioVersion++
        }
        count
    }

    suspend fun importDuruEdition(
        entry: DuruEditionEntry,
        onProgress: (String) -> Unit,
    ): ImportedBook = withContext(Dispatchers.IO) {
        val staged = cataloguesStore.downloadDuruEdition(entry) { msg ->
            viewModelScope.launch(Dispatchers.Main) { onProgress(msg) }
        }
        finalizeCatalogueImport(
            catalogueKey = "duru:${entry.id}",
            epubFile = staged,
            filename = entry.filename,
            expectedId = entry.sha256,
            hasAudio = true,
        )
    }

    suspend fun importSlowChineseEpisode(
        episode: SlowChineseEpisodeEntry,
        includeAudio: Boolean,
        onProgress: (String) -> Unit,
    ): Pair<ImportedBook, SlowChineseDownloadResult> = withContext(Dispatchers.IO) {
        val result = cataloguesStore.downloadSlowChineseEpisode(episode, includeAudio) { msg ->
            viewModelScope.launch(Dispatchers.Main) { onProgress(msg) }
        }
        val book = finalizeCatalogueImport(
            catalogueKey = "slow_chinese:${episode.path}",
            epubFile = result.epubFile,
            filename = result.filename,
            expectedId = null,
            hasAudio = result.hasAudio,
        )
        book to result
    }

    suspend fun importDuChineseCourse(
        course: DuChineseCourse,
        traditional: Boolean,
        includeTranslations: Boolean,
        includeAudio: Boolean,
        onProgress: (String) -> Unit,
    ): Pair<ImportedBook, DuChineseDownloadResult> = withContext(Dispatchers.IO) {
        val result = cataloguesStore.downloadDuChineseCourse(
            course = course,
            traditional = traditional,
            includeTranslations = includeTranslations,
            includeAudio = includeAudio,
        ) { msg ->
            viewModelScope.launch(Dispatchers.Main) { onProgress(msg) }
        }
        val book = finalizeCatalogueImport(
            catalogueKey = course.catalogueKey(traditional),
            epubFile = result.epubFile,
            filename = result.filename,
            expectedId = null,
            hasAudio = result.nativeChapters.isNotEmpty(),
            afterBookImported = { importedBook ->
                result.nativeChapters.forEach { (spine, pair) ->
                    audioStore.saveNativeChapterAudio(importedBook.id, spine, pair.first, pair.second)
                }
            },
        )
        book to result
    }

    private suspend fun finalizeCatalogueImport(
        catalogueKey: String,
        epubFile: File,
        filename: String,
        expectedId: String?,
        hasAudio: Boolean,
        afterBookImported: ((ImportedBook) -> Unit)? = null,
    ): ImportedBook {
        val book = try {
            storage.addFile(epubFile, filename, expectedId).also {
                tombstonesStore.recordBookAddedManual(it.id)
            }
        } finally {
            epubFile.delete()
        }
        afterBookImported?.invoke(book)

        val previousId = cataloguesStore.loadEditions()[catalogueKey]?.bookId
        val previous = withContext(Dispatchers.Main) { books.firstOrNull { it.id == previousId && it.id != book.id } }

        val updatedEditions = cataloguesStore.recordEdition(
            catalogueKey,
            CatalogueEditionRecord(
                bookId = book.id,
                updatedAt = System.currentTimeMillis(),
                chapterCount = book.chapterCount,
                hasAudio = hasAudio,
            ),
        )
        withContext(Dispatchers.Main) {
            if (books.none { it.id == book.id }) books = books + book
            catalogueEditions = updatedEditions
            if (hasAudio) audioVersion++
            maybePromptNewLanguages(listOf(book.language))
        }
        // The edition that was here gives everything kept for it to the new one.
        if (previous != null) return replaceBook(previous, book, withContext(Dispatchers.IO) { BookMove.between(previous, book) })
        viewModelScope.launch { ensureBookProfile(book) }
        return book
    }

    /**
     * Add a rebuilt edition of a book (JJWXC: more chapters). The EPUB's content hash is the
     * book ID, so the new edition gets a new ID: everything kept per book moves over to it
     * (place, reading time, saved passages, read mark, series, custom columns) and the old
     * edition is removed. [remapSpine] maps an old spine index to the new one (null: gone), and
     * [moveText] a start and an end in a new spine item's old text to where they are now.
     */
    suspend fun importRebuiltEdition(
        epubFile: File,
        filename: String,
        previousId: String?,
        moveText: (spine: Int, start: Int, end: Int) -> Pair<Int, Int> = { _, start, end -> start to end },
        remapSpine: (Int) -> Int?,
    ): ImportedBook = withContext(Dispatchers.IO) {
        val book = try {
            storage.addFile(epubFile, filename).also {
                tombstonesStore.recordBookAddedManual(it.id)
            }
        } finally {
            epubFile.delete()
        }
        val previous = previousId?.let { id -> withContext(Dispatchers.Main) { books.firstOrNull { it.id == id } } }
        if (previous != null && previous.id != book.id) {
            return@withContext replaceBook(previous, book, BookMove.Chapters(previous.chapterCount, book.chapterCount, remapSpine, moveText))
        }
        withContext(Dispatchers.Main) { books = books.filterNot { it.id == book.id } + book }
        makeCovers()
        viewModelScope.launch { ensureBookProfile(book) }
        book
    }

    /**
     * Everything kept for [old] goes to [new], which stands in its place then, and the old file is
     * deleted. What is newly kept per book belongs in here: ReplaceBookTest fails when an old id is
     * left anywhere. IO only.
     */
    private suspend fun moveBookData(old: ImportedBook, new: ImportedBook, move: BookMove): Pair<ImportedBook, ImportedPlace?> {
        val (from, to) = old.id to new.id
        if (livePlaces.containsKey(from)) pendingSavePlaceJob?.cancel()
        val there = storage.place(new)
        val left = (livePlaces.remove(from)?.second ?: storage.place(old))?.let { move.place(it, new) }
        val place = if (left != null && there != null) left.orLater(there) else left ?: there
        if (place != null && place != there) storage.savePlace(new, place, commit = true)

        val keepSeries = old.series.isNotBlank() || getBookMetaTs("series", from) > 0L
        val shelved = carryEdits(old, storage.updateShelf(
            new,
            series = old.series.takeIf { keepSeries },
            seriesIndexTenths = old.seriesIndexTenths,
            read = old.read || new.read,
        ))
        if (tombstonesStore.load().replacedBy(from) != to) tombstonesStore.recordBookRekeyed(from, to)
        stats.rekeyBook(from, to)
        history.send(historyAlias(from, to))
        history.reconcile()
        bookStarts.rekey(from, to)
        rekeyFinishedDate(from, to)
        rekeyHiddenRecent(from, to)
        vocabStore.rekeyReadBook(from, to)
        val chapters = move.chapters
        libraryMetaStore.rekeyBook(from, to)
        libraryMetaStore.rekeyBookAnalysisOverrides(from, to, chapters)
        libraryMetaStore.rekeyPlan(from, to)
        savedWordsStore.rekeyBook(from, to)
        if (lastingTales.dataStore.rekey(from, to)) lastingTales.reloadFromSync()
        ReaderPresetStore(appContext).rekeyBook(from, to)
        rekeyReaderDisplay(appContext, from, to)
        rekeyVnSettings(appContext.getSharedPreferences("reader", Context.MODE_PRIVATE), from, to)
        val remainingLeft = leftPlacesStore.remove(from)
        viewModelScope.launch(Dispatchers.Main) { leftPlaces = remainingLeft }
        rekeyStyleRating(from, to, move.alike)
        // A file that cannot be moved stays where it is. The book is replaced all the same.
        try {
            ReaderSavedItems.moveBook(appContext, old.positionKey, new.positionKey, move::items)
        } catch (e: IOException) {
            android.util.Log.w("Yedu", "Saved passages not moved", e)
        } catch (e: org.json.JSONException) {
            android.util.Log.w("Yedu", "Saved passages not moved", e)
        }
        quietly { audioStore.rekeyBook(from, to, chapters) }
        closeCachedSession(from)
        storage.delete(old)
        forgetEdits(from)
        deleteSyncedAnalysis(from)
        analysisCacheDir.listFiles()?.filter { it.name.startsWith("${from}_") }?.forEach { it.delete() }
        return shelved to place
    }

    private fun historyAlias(from: String, to: String) =
        JSONObject().put("op", "alias").put("old", from).put("book", to)

    /** Until 2026.12.30.03, the history was not told what a replaced book became. */
    private fun repairHistoryAliases() {
        if (homePrefs.getBoolean("history_aliases", false)) return
        val marks = tombstonesStore.load()
        for (old in marks.synced.rekeyedBooks.keys) marks.replacedBy(old)?.let { history.send(historyAlias(old, it)) }
        homePrefs.edit().putBoolean("history_aliases", true).apply()
    }

    private fun rekeyFinishedDate(from: String, to: String) {
        val dates = appContext.getSharedPreferences("book_finished_dates", Context.MODE_PRIVATE)
        if (!dates.contains(from)) return
        dates.edit(commit = true) {
            if (!dates.contains(to)) {
                putLong(to, dates.getLong(from, 0L)).putLong("${to}_at", dates.getLong("${from}_at", 1L))
            }
            remove(from).remove("${from}_at")
        }
    }

    private fun rekeyHiddenRecent(from: String, to: String) {
        val kept = appContext.getSharedPreferences("hidden_recent_marks", Context.MODE_PRIVATE)
        val marks = runCatching { JSONObject(kept.getString("marks", "{}") ?: "{}") }.getOrDefault(JSONObject())
        val mark = marks.remove(from)
        if (mark != null) {
            if (!marks.has(to)) marks.put(to, mark)
            kept.edit(commit = true) { putString("marks", marks.toString()) }
        }
        val hidden = homePrefs.getStringSet("hidden_recent", null).orEmpty()
        if (from in hidden) homePrefs.edit(commit = true) { putStringSet("hidden_recent", hidden - from + to) }
    }

    /** The rating is of the text: another text ([alike] is false) has none. */
    private fun rekeyStyleRating(from: String, to: String, alike: Boolean) {
        val file = bookStyleRatingsFile()
        if (!file.isFile) return
        val root = runCatching { JSONObject(file.readText()) }.getOrNull() ?: return
        var changed = false
        for (key in listOf("books", "ratings")) {
            val books = root.optJSONObject(key) ?: continue
            val rating = books.remove(from) ?: continue
            if (alike && !books.has(to)) books.put(to, rating)
            changed = true
        }
        if (changed) file.writeText(root.toString())
    }

    /** A book that got another file on this device, by its old id: open screens go on with the new one. */
    var movedBooks by mutableStateOf<Map<String, String>>(emptyMap())
        private set

    /** [moveBookData], and what is on the screen follows. */
    private suspend fun replaceBook(old: ImportedBook, new: ImportedBook, move: BookMove): ImportedBook {
        val shelved = readMarkMutex.withLock {
            val (shelved, place) = withContext(Dispatchers.IO) { moveBookData(old, new, move) }
            val (secs, vocab, columns, overrides) = withContext(Dispatchers.IO) {
                Quad(stats.allBookSeconds(), vocabStore.load(), libraryMetaStore.loadCustomColumns(), libraryMetaStore.loadAllBookAnalysisOverrides())
            }
            val plan = withContext(Dispatchers.IO) { libraryMetaStore.loadReadingPathPlan(shelfPrefs.readMinCount, shelfPrefs.readPercent) }
            withContext(Dispatchers.Main) {
                books = books.filterNot { it.id == old.id || it.id == new.id } + shelved
                places = (places - old.id).let { if (place != null) it + (new.id to place) else it }
                shelfSummaries = shelfSummaries - old.id
                bookSeconds = secs
                vocabulary = vocab
                customColumns = columns
                bookAnalysisOverrides = overrides
                readingPathPlan = plan
                hiddenRecentIds = homePrefs.getStringSet("hidden_recent", null).orEmpty().toSet()
                movedBooks = movedBooks - new.id + (old.id to new.id)
                vocabVersion++
                audioVersion++
            }
            shelved
        }
        makeCovers()
        viewModelScope.launch { ensureBookProfile(shelved) }
        return shelved
    }

    private val followingReplacements = kotlinx.coroutines.sync.Mutex()

    /**
     * Books that got another file on another device. Theirs is moved here once the new file is in the
     * Library. Until then the old one can be read.
     */
    internal fun followReplacements() {
        viewModelScope.launch {
            followingReplacements.withLock {
                val marks = withContext(Dispatchers.IO) { tombstonesStore.load() }
                for (from in marks.synced.rekeyedBooks.keys) {
                    if (from == dropbox.activeReaderBookId || from in pendingDeleteBookIds()) continue
                    val old = books.firstOrNull { it.id == from } ?: continue
                    val new = books.firstOrNull { it.id == marks.replacedBy(from) } ?: continue
                    try {
                        replaceBook(old, new, withContext(Dispatchers.IO) { BookMove.between(old, new) })
                    } catch (cancelled: CancellationException) {
                        throw cancelled
                    } catch (e: Exception) {
                        android.util.Log.w("Yedu", "A replaced book was not moved", e)
                        continue
                    }
                    lan.notifyLocalChange()
                    dropbox.notifyLocalChange()
                }
            }
        }
    }

    /** *Replace file*, while it is open. */
    var replacement by mutableStateOf<BookReplacement?>(null)
        private set

    fun replaceFile(book: ImportedBook, uri: Uri) {
        if (replacement != null || working != null) return
        val open = openReplacement(book)
        viewModelScope.launch {
            open.compare(books) {
                val pick = resolver.describeBook(uri)
                if (pick.format == ImportFormat.EPUB && comicStore.isComicEpub(uri)) throw IOException("This EPUB is a comic, not a book of text.")
                val copy = File.createTempFile("replace-", ".${pick.format.extension}", appContext.cacheDir)
                open.temporary = copy
                val id = resolver.openInputStream(uri)?.use { storage.copyBook(it, pick.format, copy) }
                    ?: throw IOException("Android could not open this document.")
                NewBookFile(id, copy, pick.filename, pick.format, book.options.copy(encoding = ImportEncoding.Auto))
            }
        }
    }

    private fun openReplacement(book: ImportedBook) =
        BookReplacement(appContext, book, currentPlace(book.id)).also { replacement = it }

    /** Asks what replacing the book that is here would do. */
    fun resolveImportConflictReplace() {
        val conflict = pendingImportConflict ?: return
        if (replacement != null) return
        val (book, new) = conflict.existingBook to conflict.incomingBook
        val open = openReplacement(book)
        viewModelScope.launch {
            open.compare(books) { NewBookFile(new.id, new.document, new.filename, new.format, new.options) }
        }
    }

    /** Back to the question about an imported book that is here already, if it came from there. */
    fun cancelReplacement() {
        replacement?.close()
        replacement = null
    }

    fun confirmReplacement() {
        val open = replacement ?: return
        val found = open.found ?: return
        val old = books.firstOrNull { it.id == open.book.id } ?: return cancelReplacement()
        val conflict = pendingImportConflict
        runLibraryTask("Replacing the file…") {
            try {
                val new = conflict?.incomingBook ?: withContext(Dispatchers.IO) {
                    storage.addFile(found.file.file, found.file.name, found.file.id, found.file.options)
                }
                pendingImportConflict = null
                if (old.options.language != ImportLanguage.Auto) touchBookMetaTs("options", new.id, getBookMetaTs("options", old.id))
                // Just after the start, what is read then would replace what is moved here.
                while (vocabulary === VocabularyState.NotLoaded) kotlinx.coroutines.delay(50)
                val mark = vocabulary.readBooks.firstOrNull { it.bookId == old.id && !it.noWords }
                val shelved = replaceBook(old, new, found.move)
                if (open.updateWords && mark != null) {
                    ensureBookProfile(shelved)
                    readMarkMutex.withLock {
                        saveReadMark(shelved, mark.percent, mark.minCount, mark.started, mark.finished, noWords = false, again = true)
                    }
                }
                if (conflict != null) finishImport(shelved, conflict.read, conflict.source, conflict.bundle)
                edited = Edited("Replaced the file of “${shelved.title}”", null)
                lan.notifyLocalChange()
                dropbox.notifyLocalChange()
            } finally {
                cancelReplacement()
            }
        }
    }

    suspend fun importHbookUri(uri: Uri): Result<String> = withContext(Dispatchers.IO) {
        val tempFile = File(appContext.cacheDir, "import_${System.nanoTime()}.hbook")
        try {
            val stream = resolver.openInputStream(uri) ?: throw IOException("Could not open the selected .hbook file.")
            stream.use { input ->
                tempFile.outputStream().use { output -> input.copyTo(output) }
            }
            val info = audioStore.inspectPackage(tempFile)
            val existing = books.firstOrNull { it.id == info.bookId }
            val result = audioStore.importPackage(tempFile, existing?.document)
            var importedBook = existing
            val extractedBookPath = result.extractedBookPath
            if (importedBook == null && extractedBookPath != null) {
                val extractedFile = File(extractedBookPath)
                importedBook = storage.addFile(extractedFile, result.filename, result.bookId).also {
                    tombstonesStore.recordBookAddedManual(it.id)
                }
                extractedFile.parentFile?.deleteRecursively()
                val finalBook = importedBook
                registerDuChineseBookIfNeeded(finalBook)
                withContext(Dispatchers.Main) {
                    if (books.none { it.id == finalBook.id }) books = books + finalBook
                }
                viewModelScope.launch { ensureBookProfile(finalBook) }
            } else if (extractedBookPath != null) {
                File(extractedBookPath).parentFile?.deleteRecursively()
            }
            withContext(Dispatchers.Main) { audioVersion++ }
            val title = importedBook?.title ?: result.filename
            Result.success("Imported ${result.clipCount} audio clips for $title.")
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Result.failure(IOException(bookError(e), e))
        } finally {
            tempFile.delete()
        }
    }

    suspend fun exportHbookUri(book: ImportedBook, uri: Uri, includeBook: Boolean): Result<Int> =
        withContext(Dispatchers.IO) {
            val tempFile = File(appContext.cacheDir, "export_${System.nanoTime()}.hbook")
            try {
                val count = audioStore.exportPackage(book, tempFile, includeBook)
                val out = resolver.openOutputStream(uri)
                    ?: throw IOException("Could not write to the chosen destination.")
                out.use { output ->
                    tempFile.inputStream().use { input -> input.copyTo(output) }
                }
                Result.success(count)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                Result.failure(IOException(bookError(e), e))
            } finally {
                tempFile.delete()
            }
        }

    suspend fun scanAudiobookSources(
        book: ImportedBook,
    ): io.github.caocaochan.hanstat.readerbridge.AudiobookScanInfo? = withContext(Dispatchers.IO) {
        val cfg = readAloudConfig
        runCatching {
            book.open().use { reader ->
                audioStore.scanAudiobookSources(
                    reader = reader,
                    bookId = book.id,
                    fallbackAzureVoice = cfg.voiceFor(book.language).takeIf { it.isNotBlank() },
                    fallbackAzureRate = cfg.rateFor(book.language),
                )
            }
        }.getOrNull()
    }

    /** Export combined audiobook + synchronized subtitles (.srt / .vtt) in a single ZIP bundle. */
    suspend fun exportAudiobookBundleUri(
        book: ImportedBook,
        uri: Uri,
        audioFormat: String,
        includeSrt: Boolean,
        includeVtt: Boolean,
        selectedSpines: Set<Int>? = null,
    ): Result<io.github.caocaochan.hanstat.readerbridge.AudiobookExportResult> =
        withContext(Dispatchers.IO) {
            val ext = audioFormat.lowercase()
            val stamp = System.nanoTime()
            val tmpAudio = File(appContext.cacheDir, "ab_bundle_$stamp.$ext")
            val tmpSrt = if (includeSrt) File(appContext.cacheDir, "ab_bundle_$stamp.srt") else null
            val tmpVtt = if (includeVtt) File(appContext.cacheDir, "ab_bundle_$stamp.vtt") else null
            try {
                val cfg = readAloudConfig
                val res = audioStore.exportAudiobook(
                    book = book,
                    destMp3 = if (ext == "mp3") tmpAudio else null,
                    destOpus = if (ext == "opus") tmpAudio else null,
                    destSrt = tmpSrt,
                    destVtt = tmpVtt,
                    selectedSpines = selectedSpines,
                    fallbackAzureVoice = cfg.voiceFor(book.language).takeIf { it.isNotBlank() },
                    fallbackAzureRate = cfg.rateFor(book.language),
                )
                val safeStem = book.title.replace(Regex("""[\\/:*?"<>|]"""), "_").trim().trimEnd('.').take(40).ifBlank { "audiobook" }
                val out = resolver.openOutputStream(uri)
                    ?: throw IOException("Could not write to the chosen destination.")
                java.util.zip.ZipOutputStream(out).use { zos ->
                    fun addEntry(name: String, file: File?) {
                        if (file == null || !file.isFile || file.length() == 0L) return
                        zos.putNextEntry(java.util.zip.ZipEntry(name))
                        file.inputStream().use { it.copyTo(zos) }
                        zos.closeEntry()
                    }
                    addEntry("$safeStem.$ext", tmpAudio)
                    addEntry("$safeStem.srt", tmpSrt)
                    addEntry("$safeStem.vtt", tmpVtt)
                }
                Result.success(res)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                Result.failure(IOException(bookError(e), e))
            } finally {
                tmpAudio.delete()
                tmpSrt?.delete()
                tmpVtt?.delete()
            }
        }

    suspend fun exportAudiobookUri(
        book: ImportedBook,
        uri: Uri,
        format: String,
        selectedSpines: Set<Int>? = null,
    ): Result<io.github.caocaochan.hanstat.readerbridge.AudiobookExportResult> =
        withContext(Dispatchers.IO) {
            val ext = format.lowercase()
            val tempFile = File(appContext.cacheDir, "audiobook_${System.nanoTime()}.$ext")
            try {
                val cfg = readAloudConfig
                val res = audioStore.exportAudiobook(
                    book = book,
                    destMp3 = if (ext == "mp3") tempFile else null,
                    destOpus = if (ext == "opus") tempFile else null,
                    destSrt = if (ext == "srt") tempFile else null,
                    destVtt = if (ext == "vtt") tempFile else null,
                    selectedSpines = selectedSpines,
                    fallbackAzureVoice = cfg.voiceFor(book.language).takeIf { it.isNotBlank() },
                    fallbackAzureRate = cfg.rateFor(book.language),
                )
                val out = resolver.openOutputStream(uri)
                    ?: throw IOException("Could not write to the chosen destination.")
                out.use { output ->
                    tempFile.inputStream().use { input -> input.copyTo(output) }
                }
                Result.success(res)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                Result.failure(IOException(bookError(e), e))
            } finally {
                tempFile.delete()
            }
        }

    suspend fun pregenerateAzureAudio(
        book: ImportedBook,
        spineOnly: Int? = null,
        spinesOnly: Set<Int>? = null,
        onProgress: (done: Int, total: Int) -> Unit,
    ): Result<Int> = withContext(Dispatchers.IO) {
        val cfg = readAloudConfig
        if (!cfg.hasAzure) {
            return@withContext Result.failure(
                IOException("Configure your Azure Speech region and key in Settings → Read-aloud voices first."),
            )
        }
        val voice = cfg.voiceFor(book.language)
        val rate = cfg.rateFor(book.language)
        runCatching {
            val allSentences = book.open().use { reader ->
                val spines = when {
                    spinesOnly != null -> spinesOnly.filter { it in 0 until book.chapterCount }.sorted()
                    spineOnly != null -> listOf(spineOnly)
                    else -> (0 until book.chapterCount).toList()
                }
                spines.flatMap { spine -> audioStore.chapterSentences(reader, spine, book.id, null) }
            }
            audioStore.recordAzureVoiceProfile(book.id, voice, rate, setPreferred = true)
            val total = allSentences.size
            var synthesized = 0
            allSentences.forEachIndexed { idx, sentence ->
                val clipFile = audioStore.azureClipFile(book.id, voice, rate, sentence.text)
                if (!clipFile.isFile || clipFile.length() == 0L) {
                    audioStore.synthesizeAzureSentence(cfg.azureRegion, cfg.azureKey, voice, rate, sentence.text, clipFile)
                    synthesized++
                }
                withContext(Dispatchers.Main) { onProgress(idx + 1, total) }
            }
            withContext(Dispatchers.Main) { audioVersion++ }
            synthesized
        }
    }

    fun clearBookAudio(book: ImportedBook) {
        viewModelScope.launch {
            withContext(Dispatchers.IO) {
                audioStore.clearBookAudio(book.id)
                tombstonesStore.recordAudioDeleted(book.id, "*")
            }
            if (ReadAloudEngine.state.value.bookId == book.id) {
                ReadAloudEngine.stop()
            }
            audioVersion++
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    private val wordStatusCache = android.util.LruCache<String, WordKnowledgeStatus>(512)

    fun currentVocabMatcher(): VocabMatcher? = matcherInstance

    fun wordStatus(word: String, language: BookLanguage): WordKnowledgeStatus {
        val matcher = matcherInstance ?: return WordKnowledgeStatus.UNKNOWN
        val lang = language.dictCode
        val key = "$vocabVersion:$lang:$word"
        wordStatusCache.get(key)?.let { return it }
        return matcher.wordStatus(word, lang).also { wordStatusCache.put(key, it) }
    }

    fun isWordKnown(word: String, language: BookLanguage): Boolean =
        matcherInstance?.isKnown(word, language.dictCode) ?: false

    fun knownWordCount(language: BookLanguage): Int =
        matcherInstance?.knownWordCount(language.dictCode)?.toInt() ?: 0

    suspend fun exportAllKnownWords(language: BookLanguage, asCsv: Boolean): Pair<Int, String>? {
        val matcher = matcherInstance ?: return null
        val lang = language.dictCode
        return withContext(Dispatchers.Default) {
            val count = matcher.knownWordCount(lang).toInt()
            if (count <= 0) return@withContext null
            val body = matcher.exportKnownWords(lang, asCsv)
            if (body.isEmpty()) null else count to body
        }
    }

    fun exportManualWords(language: BookLanguage, unknown: Boolean, asCsv: Boolean): Pair<Int, String>? {
        val code = language.dictCode
        val state = vocabulary
        val words = (if (unknown) state.markedUnknown(code) else state.markedKnown(code))
            .map(String::trim)
            .filter(String::isNotEmpty)
        if (words.isEmpty()) return null
        return words.size to formatVocabWordList(words, asCsv)
    }

    fun exportActiveLearnedWords(language: BookLanguage, asCsv: Boolean): Pair<Int, String>? {
        val code = language.dictCode
        val state = vocabulary
        val foldZh = code == "zh" && state.matchScriptVariants
        fun canonical(w: String): String = if (foldZh) foldChineseT2s(w.trim()) else w.trim()
        val excluded = buildSet {
            state.takenBack(code).forEach { w -> canonical(w).takeIf(String::isNotEmpty)?.let(::add) }
            state.markedUnknown(code).forEach { w -> canonical(w).takeIf(String::isNotEmpty)?.let(::add) }
        }
        val seen = HashSet<String>()
        val words = ArrayList<String>()
        for (raw in state.learnedWords(code)) {
            val trimmed = raw.trim()
            if (trimmed.isEmpty()) continue
            val key = canonical(trimmed)
            if (key in excluded) continue
            if (seen.add(key)) words.add(trimmed)
        }
        if (words.isEmpty()) return null
        return words.size to formatVocabWordList(words, asCsv)
    }

    private val knownWordsSearchCache = android.util.LruCache<String, List<KnownWordEntry>>(8)

    fun peekKnownWordsSearch(query: String, language: BookLanguage, markedOnly: Boolean, limit: Int = 200): List<KnownWordEntry>? {
        val key = "$vocabVersion|${language.dictCode}|$markedOnly|$limit|$query"
        return knownWordsSearchCache.get(key)
    }

    suspend fun searchKnownWords(query: String, language: BookLanguage, markedOnly: Boolean, limit: Int = 200): List<KnownWordEntry> {
        val lang = language.dictCode
        val key = "$vocabVersion|$lang|$markedOnly|$limit|$query"
        knownWordsSearchCache.get(key)?.let { return it }
        val res = withContext(Dispatchers.Default) {
            matcherInstance?.searchKnownWords(query, lang, markedOnly, limit.toUInt()).orEmpty()
        }
        knownWordsSearchCache.put(key, res)
        return res
    }

    suspend fun highlightChapter(
        text: String,
        language: BookLanguage,
        mode: VocabularyHighlightMode,
        bookId: String? = null,
    ): List<HighlightSpan> {
        val modeCode: UByte = when (mode) {
            VocabularyHighlightMode.Off -> return emptyList()
            VocabularyHighlightMode.Unknown -> 1u
            VocabularyHighlightMode.Anki -> 2u
        }
        val matcher = matcherInstance ?: return emptyList()
        val book = bookId?.let { id -> books.firstOrNull { it.id == id } }
        val shown = readerThen?.takeIf { it.bookId == bookId }?.matcher ?: matcher
        ensureModelLoadedFor(language)
        return withContext(Dispatchers.Default) {
            val cutter = if (language.isChinese && book != null) chineseCutterFor(book, matcher) else null
            cutter?.highlight(shown, text, modeCode) ?: shown.highlightChapter(text, language.dictCode, modeCode)
        }
    }

    /** The words known at an earlier moment, for the highlighting of one book. */
    internal class ReaderThen(val bookId: String, val day: String, val matcher: VocabMatcher)

    internal var readerThen by mutableStateOf<ReaderThen?>(null)

    /** Names and matching rules stay today's; the words are [words] alone. */
    internal fun vocabularyOf(language: BookLanguage, words: List<String>) = VocabMatcher(
        VocabularyState(
            markedKnownByLang = mapOf(normalizeVocabLang(language.dictCode) to words),
            namesByLang = vocabulary.namesByLang,
            matchScriptVariants = vocabulary.matchScriptVariants,
            matchWordForms = vocabulary.matchWordForms,
        ).toSnapshotInput(AnkiCardSnapshot()),
    )

    /**
     * The book's word round the character at [offset] of a chapter's [text], cut as its
     * highlights are (Chinese: the book's cut; Korean: Kiwi): for the popup's entry of a word no dictionary has.
     */
    suspend fun bookWordAt(bookId: String, text: String, offset: Int): BookWord? {
        val matcher = matcherInstance ?: return null
        val book = books.firstOrNull { it.id == bookId } ?: return null
        return withContext(Dispatchers.Default) {
            runCatching {
                when {
                    book.language == BookLanguage.Korean -> matcher.koreanWordAround(text, offset.toUInt())
                    book.language.isChinese -> chineseCutterFor(book, matcher)?.wordAround(text, offset.toUInt())
                    else -> null
                }
            }.getOrNull()
        }
    }

    @Volatile private var chineseCutter: Pair<String, ChineseCutter>? = null

    /**
     * The book's own cut for highlights (desktop `reader::words`): its segmenter, names and
     * re-split by its word counts, so a highlighted word is the word the Library counts.
     */
    private fun chineseCutterFor(book: ImportedBook, matcher: VocabMatcher): ChineseCutter? {
        val profile = profileFileFor(book, matcher)
        val key = "${book.id}|${profile.name}|${profile.isFile}"
        chineseCutter?.let { (k, c) -> if (k == key) return c }
        return runCatching {
            ChineseCutter(matcher, profile.path.takeIf { profile.isFile }, book.language == BookLanguage.Traditional)
        }.getOrNull()?.also { chineseCutter = key to it }
    }

    /** Words in a comic's bubble, cut and marked as in a book without an analysis. */
    suspend fun highlightComic(text: String, language: BookLanguage, mode: VocabularyHighlightMode): List<HighlightSpan> {
        val matcher = matcherInstance ?: return emptyList()
        val modeCode: UByte = if (mode == VocabularyHighlightMode.Anki) 2u else 1u
        return withContext(Dispatchers.Default) {
            comicCutter(language, matcher)?.highlight(matcher, text, modeCode)
                ?: matcher.highlightChapter(text, language.dictCode, modeCode)
        }
    }

    /** [bookWordAt] for a comic. */
    suspend fun comicWordAt(text: String, offset: Int, language: BookLanguage): BookWord? {
        val matcher = matcherInstance ?: return null
        return withContext(Dispatchers.Default) {
            runCatching {
                if (language == BookLanguage.Korean) matcher.koreanWordAround(text, offset.toUInt())
                else comicCutter(language, matcher)?.wordAround(text, offset.toUInt())
            }.getOrNull()
        }
    }

    @Volatile private var comicCutter: Triple<VocabMatcher, BookLanguage, ChineseCutter>? = null

    private fun comicCutter(language: BookLanguage, matcher: VocabMatcher): ChineseCutter? {
        if (!language.isChinese) return null
        comicCutter?.let { (m, l, c) -> if (m === matcher && l == language) return c }
        return runCatching { ChineseCutter(matcher, null, language == BookLanguage.Traditional) }.getOrNull()
            ?.also { comicCutter = Triple(matcher, language, it) }
    }

    private suspend fun loadLtpModel() {
        val result = withContext(Dispatchers.Default) { runCatching { ltpStore.load() } }
        ltpState = result.fold(
            onSuccess = { LtpModelState.Ready },
            onFailure = { LtpModelState.Failed(it.localizedMessage ?: "Could not load the LTP model.") },
        )
        if (result.isSuccess) {
            // Anki's sentences are cut by the book segmenter too.
            refreshAnkiWords()
            // Counts change with the segmenter: analyse the shelf again with LTP.
            synchronized(vocabLock) {
                analysisCacheKey = null
                analysisCacheSession = null
            }
            if (books.isNotEmpty()) ensureProfilesAnalyzed(books)
        } else if (books.isNotEmpty()) {
            // Analysis waited for this model: go on without it.
            ensureProfilesAnalyzed(books)
        }
    }

    private suspend fun loadKiwiModel() {
        val result = withContext(Dispatchers.Default) {
            runCatching {
                kiwiStore.unsupportedReason()?.let { error(it) }
                kiwiStore.load(verify = true)
            }
        }
        kiwiState = result.fold(
            onSuccess = { LtpModelState.Ready },
            onFailure = { LtpModelState.Failed(it.localizedMessage ?: "Could not load the Kiwi model.") },
        )
        if (result.isSuccess) {
            // Anki's Korean notes are cut into dictionary forms by Kiwi too.
            refreshAnkiWords()
            // Korean counts change with Kiwi: analyse the shelf again.
            synchronized(vocabLock) {
                analysisCacheKey = null
                analysisCacheSession = null
            }
            if (books.isNotEmpty()) ensureProfilesAnalyzed(books)
        } else if (books.isNotEmpty()) {
            // Analysis waited for this model: go on without it.
            ensureProfilesAnalyzed(books)
        }
    }

    /** Fetches the model for this version's Kiwi by itself, as soon as there is a connection that isn't metered. */
    private fun upgradeKiwi() {
        if (kiwiUpgrade != null || !kiwiStore.isSupported()) return
        val manager = appContext.getSystemService(android.net.ConnectivityManager::class.java) ?: return
        val callback = object : android.net.ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: android.net.Network) {
                viewModelScope.launch { if (kiwiOutdated) downloadKiwiModel() }
            }
        }
        quietly {
            manager.registerNetworkCallback(
                android.net.NetworkRequest.Builder()
                    .addCapability(android.net.NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
                    .addCapability(android.net.NetworkCapabilities.NET_CAPABILITY_VALIDATED)
                    .build(),
                callback,
            )
            kiwiUpgrade = callback
        }
    }

    private fun endKiwiUpgrade() {
        kiwiOutdated = false
        stopWaitingForKiwi()
    }

    private fun stopWaitingForKiwi() {
        val callback = kiwiUpgrade ?: return
        kiwiUpgrade = null
        quietly { appContext.getSystemService(android.net.ConnectivityManager::class.java)?.unregisterNetworkCallback(callback) }
    }

    /** Download the Kiwi model (98 MB, checksum-verified), unpack and load it. */
    fun downloadKiwiModel() {
        if (kiwiState is LtpModelState.Downloading || kiwiState is LtpModelState.Loading) return
        kiwiStore.unsupportedReason()?.let { reason ->
            kiwiState = LtpModelState.Failed(reason)
            return
        }
        viewModelScope.launch {
            kiwiState = LtpModelState.Downloading(0f)
            val result = withContext(Dispatchers.IO) {
                runCatching {
                    kiwiStore.download { fraction ->
                        viewModelScope.launch(Dispatchers.Main) {
                            if (kiwiState is LtpModelState.Downloading) kiwiState = LtpModelState.Downloading(fraction)
                        }
                    }
                }
            }
            result.fold(
                onSuccess = {
                    endKiwiUpgrade()
                    kiwiState = LtpModelState.Loading
                    loadKiwiModel()
                },
                onFailure = { kiwiState = LtpModelState.Failed(it.localizedMessage ?: "The download failed.") },
            )
        }
    }

    /** Download the LTP model (32 MB, checksum-verified) and load it. */
    fun downloadLtpModel() {
        if (ltpState is LtpModelState.Downloading || ltpState is LtpModelState.Loading) return
        viewModelScope.launch {
            ltpState = LtpModelState.Downloading(0f)
            val result = withContext(Dispatchers.IO) {
                runCatching {
                    ltpStore.download { fraction ->
                        viewModelScope.launch(Dispatchers.Main) {
                            if (ltpState is LtpModelState.Downloading) ltpState = LtpModelState.Downloading(fraction)
                        }
                    }
                }
            }
            result.fold(
                onSuccess = {
                    ltpState = LtpModelState.Loading
                    loadLtpModel()
                },
                onFailure = { ltpState = LtpModelState.Failed(it.localizedMessage ?: "The download failed.") },
            )
        }
    }

    /** Delete the downloaded LTP model from disk (falls back to Jieba on next restart). */
    fun removeLtpModel() {
        if (ltpState is LtpModelState.Downloading || ltpState is LtpModelState.Loading) return
        viewModelScope.launch {
            withContext(Dispatchers.IO) { ltpStore.remove() }
            ltpState = LtpModelState.Missing
        }
    }

    /** Delete the downloaded Kiwi model directory from disk. */
    fun removeKiwiModel() {
        if (kiwiState is LtpModelState.Downloading || kiwiState is LtpModelState.Loading) return
        viewModelScope.launch {
            endKiwiUpgrade()
            withContext(Dispatchers.IO) { kiwiStore.remove() }
            kiwiState = LtpModelState.Missing
        }
    }

    private suspend fun loadSudachiModel() {
        val result = withContext(Dispatchers.IO) { runCatching { sudachiStore.load() } }
        sudachiState = result.fold(
            onSuccess = { LtpModelState.Ready },
            onFailure = { LtpModelState.Failed(it.localizedMessage ?: "Could not load SudachiDict.") },
        )
        if (result.isSuccess) {
            // Known words saved as a form get their dictionary form from it.
            refreshAnkiWords()
            synchronized(vocabLock) {
                analysisCacheKey = null
                analysisCacheSession = null
            }
            if (books.isNotEmpty()) ensureProfilesAnalyzed(books)
        }
    }

    /** Download SudachiDict core (77 MB, checksum-verified), unpack, and memory-map it. */
    fun downloadSudachiModel() {
        if (sudachiState is LtpModelState.Downloading || sudachiState is LtpModelState.Loading) return
        viewModelScope.launch {
            sudachiState = LtpModelState.Downloading(0f)
            val result = withContext(Dispatchers.IO) {
                runCatching {
                    sudachiStore.download { fraction ->
                        viewModelScope.launch(Dispatchers.Main) {
                            if (sudachiState is LtpModelState.Downloading) sudachiState = LtpModelState.Downloading(fraction)
                        }
                    }
                }
            }
            result.fold(
                onSuccess = {
                    sudachiState = LtpModelState.Loading
                    loadSudachiModel()
                },
                onFailure = { sudachiState = LtpModelState.Failed(it.localizedMessage ?: "The download failed.") },
            )
        }
    }

    /** Delete the downloaded SudachiDict file from disk. */
    fun removeSudachiModel() {
        if (sudachiState is LtpModelState.Downloading || sudachiState is LtpModelState.Loading) return
        viewModelScope.launch {
            withContext(Dispatchers.IO) { sudachiStore.remove() }
            sudachiState = LtpModelState.Missing
        }
    }

    /** What reads the text in comics; `null` until [refreshComicOcr] has looked. */
    var comicOcrState by mutableStateOf<LtpModelState?>(null)
        private set

    fun refreshComicOcr() {
        if (comicOcrState != null) return
        viewModelScope.launch {
            val ready = withContext(Dispatchers.IO) { comicOcrStore.isDownloaded() }
            comicOcrState = if (ready) LtpModelState.Ready else LtpModelState.Missing
        }
    }

    /** Download the models for comics (68 MB for all languages, checksum-verified). */
    fun downloadComicOcr() {
        if (comicOcrState is LtpModelState.Downloading) return
        comicOcrState = LtpModelState.Downloading(0f)
        viewModelScope.launch {
            val result = withContext(Dispatchers.IO) {
                runCatching {
                    comicOcrStore.download { fraction ->
                        viewModelScope.launch(Dispatchers.Main) {
                            if (comicOcrState is LtpModelState.Downloading) comicOcrState = LtpModelState.Downloading(fraction)
                        }
                    }
                }
            }
            comicOcrState = result.fold(
                onSuccess = { LtpModelState.Ready },
                onFailure = { LtpModelState.Failed(it.localizedMessage ?: "The download failed.") },
            )
        }
    }

    fun removeComicOcr() {
        if (comicOcrState is LtpModelState.Downloading) return
        viewModelScope.launch {
            withContext(Dispatchers.IO) { comicOcrStore.remove() }
            comicOcrState = LtpModelState.Missing
        }
    }

    /** Compute disk usage for each storage category off the main thread. */
    suspend fun computeStorageUsage(): StorageUsageSnapshot = withContext(Dispatchers.IO) {
        fun dirBytes(dir: File): Long = if (dir.isDirectory) {
            dir.walkTopDown().filter { it.isFile }.sumOf { it.length() }
        } else if (dir.isFile) dir.length() else 0L

        val booksBytes = dirBytes(File(appContext.filesDir, "books")) + dirBytes(File(appContext.filesDir, "covers"))
        val dictsBytes = dirBytes(File(appContext.filesDir, "dictionaries"))
        val analysisBytes = dirBytes(analysisCacheDir)
        val audioBytes = dirBytes(audioStore.audioRoot) + dirBytes(File(appContext.cacheDir, "smil_audio"))
        val fontsBytes = dirBytes(File(appContext.filesDir, "fonts"))
        val ltpBytes = ltpStore.diskSizeBytes()
        val kiwiBytes = kiwiStore.diskSizeBytes()
        val sudachiBytes = sudachiStore.diskSizeBytes()
        val reviewSum = runCatching {
            JSONObject(io.github.caocaochan.hanstat.readerbridge.reviewStorageSummaryJson(appContext.filesDir.path))
        }.getOrNull()
        StorageUsageSnapshot(
            booksBytes = booksBytes,
            booksCount = books.size,
            dictsBytes = dictsBytes,
            dictsCount = dictionaries.size,
            analysisCacheBytes = analysisBytes,
            audioCacheBytes = audioBytes,
            fontsBytes = fontsBytes,
            ltpBytes = ltpBytes,
            kiwiBytes = kiwiBytes,
            sudachiBytes = sudachiBytes,
            comicOcrBytes = comicOcrStore.diskSizeBytes(),
            reviewCardsBytes = reviewSum?.optLong("cards_db_bytes", 0L) ?: 0L,
            reviewMediaBytes = reviewSum?.optLong("media_bytes", 0L) ?: 0L,
            reviewBackupsBytes = reviewSum?.optLong("backup_bytes", 0L) ?: 0L,
        )
    }

    /** Delete cached per-book analysis profiles; they rebuild automatically when needed. */
    suspend fun clearAnalysisCache(): Int {
        val removed = withContext(Dispatchers.IO) {
            var count = 0
            analysisCacheDir.listFiles()?.forEach { file ->
                if (file.isFile && file.delete()) count++
            }
            synchronized(vocabLock) {
                analysisCacheSession = null
                analysisCacheKey = null
            }
            count
        }
        shelfSummaries = emptyMap()
        return removed
    }

    /** Delete all cached TTS / .hbook / DuChinese audio clips across the library. */
    suspend fun clearAllBookAudio(): Int {
        val removed = withContext(Dispatchers.IO) { audioStore.clearAllAudio() }
        audioVersion++
        return removed
    }

    suspend fun openBookAnalysis(
        book: ImportedBook,
        langOverride: BookLanguage?,
        segmenterOverride: String? = null,
        encodingOverride: String? = null,
    ): BookAnalysisSession? {
        val matcher = matcherInstance ?: return null
        val langKey = langOverride?.dictCode.orEmpty()
        val segKey = segmenterOverride?.trim()?.lowercase().orEmpty()
        val enc = encodingOverride?.let(ImportEncoding::fromWire) ?: book.options.encoding
        val effLang = (langOverride ?: book.language).dictCode
        val syncedFile = syncedAnalysisFile(book.id)
        val syncedStamp = if (syncedFile.isFile) syncedFile.lastModified() else 0L
        val key = "${book.id}|${enc.name}|${langKey}|${segKey}|${matcher.segmentationDigest()}|${segmenterTag()}|$syncedStamp"
        synchronized(vocabLock) {
            if (analysisCacheKey == key && analysisCacheSession != null) return analysisCacheSession
        }
        return withContext(Dispatchers.Default) {
            io.github.caocaochan.hanstat.readerbridge.ReaderBook.open(
                book.document.path,
                enc.native,
                book.options.language.native,
            ).use { reader ->
                val session = if (syncedFile.isFile && io.github.caocaochan.hanstat.readerbridge.syncedAnalysisBeatsLocal(
                        syncedFile.path, effLang, enc.wire, segmenterChoice(segmenterOverride),
                    )
                ) {
                    BookAnalysisSession.fromSynced(syncedFile.path, reader)
                } else {
                    analysisGuard.analysing(book.id, analysisGuardKey()) {
                        BookAnalysisSession.buildWithOptions(reader, matcher, langOverride?.dictCode, segmenterOverride)
                    }
                }
                synchronized(vocabLock) {
                    analysisCacheKey = key
                    analysisCacheSession = session
                }
                session
            }
        }
    }

    /** The unknown words of [session]'s book as a study list TSV, the same file as on the desktop. Call off the main thread. */
    fun studyListTsv(session: BookAnalysisSession, language: BookLanguage, excludedSpines: List<UInt>): String {
        val matcher = matcherInstance ?: throw IOException("Your vocabulary is still loading. Try again.")
        return libraryCountsIn(language, matcher).use { library ->
            session.studyListTsv(matcher, excludedSpines, library, dictStore.openEngine())
        }
    }

    /** How often the Library's books in [language] use each word. */
    private fun libraryCountsIn(language: BookLanguage, matcher: VocabMatcher): WordCounts =
        WordCounts.ofProfiles(books.filter { it.language == language }.map { profileFileFor(it, matcher).path })

    /** Clears cached in-memory and on-disk analysis for [book] so Book Analysis rebuilds it fresh. */
    suspend fun reanalyzeBook(book: ImportedBook) {
        withContext(Dispatchers.IO) {
            synchronized(vocabLock) {
                analysisCacheSession = null
                analysisCacheKey = null
            }
            analysisCacheDir.listFiles()?.filter { it.name.startsWith("${book.id}_") }?.forEach { it.delete() }
            analysisGuard.tryAgain(book.id)
        }
        shelfSummaries = shelfSummaries - book.id
        ensureBookProfile(book)
    }

    fun reanalyzeBooks(targets: List<ImportedBook>) {
        if (targets.isEmpty()) return
        batchReanalyseJob?.cancel()
        batchReanalysing = true
        batchReanalyseJob = viewModelScope.launch {
            val failed = mutableListOf<String>()
            try {
                targets.forEachIndexed { idx, book ->
                    analysisProgress = "Reanalysing ${idx + 1} of ${targets.size}: ${book.title}"
                    try {
                        reanalyzeBook(book)
                    } catch (cancelled: CancellationException) {
                        throw cancelled
                    } catch (failure: Exception) {
                        android.util.Log.w("Yedu", "Not reanalysed", failure)
                        failed += book.title
                    }
                }
                if (failed.isNotEmpty()) {
                    edited = Edited(if (failed.size == 1) "“${failed.single()}” could not be reanalysed." else "${failed.size} books could not be reanalysed.", null)
                }
            } finally {
                batchReanalysing = false
                analysisProgress = null
                refreshShelfSummariesAsync()
            }
        }
    }

    fun reanalyzeAllBooks() {
        reanalyzeBooks(books)
    }

    fun stopBatchReanalysis() {
        batchReanalyseJob?.cancel()
        batchReanalyseJob = null
        batchReanalysing = false
        analysisProgress = null
    }

    /** What Progress asks for: "known", "unknown", or "clear" to take a mark back. */
    fun markWord(word: String, language: BookLanguage, to: String) = when (to) {
        "known" -> setWordKnown(word, language, true)
        "unknown" -> setWordKnown(word, language, false)
        else -> restoreMarkedUnknown(word, language)
    }

    fun setWordKnown(word: String, language: BookLanguage, known: Boolean): kotlinx.coroutines.Job =
        viewModelScope.launch {
            val snap = anki.snapshot
            val updated = withContext(Dispatchers.IO) {
                val state = vocabStore.setWordKnown(word, language.dictCode, known)
                rebuildMatcher(state, snap)
                state
            }
            vocabulary = updated
            vocabVersion++
            refreshShelfSummariesAsync()
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }

    fun restoreMarkedUnknown(word: String, language: BookLanguage): kotlinx.coroutines.Job =
        viewModelScope.launch {
            val snap = anki.snapshot
            val updated = withContext(Dispatchers.IO) {
                val state = vocabStore.restoreMarkedUnknown(word, language.dictCode)
                rebuildMatcher(state, snap)
                state
            }
            vocabulary = updated
            vocabVersion++
            refreshShelfSummariesAsync()
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }

    fun clearManualMarks(language: BookLanguage) {
        viewModelScope.launch {
            val snap = anki.snapshot
            val updated = withContext(Dispatchers.IO) {
                val state = vocabStore.clearManualMarks(language.dictCode)
                rebuildMatcher(state, snap)
                state
            }
            vocabulary = updated
            vocabVersion++
            refreshShelfSummariesAsync()
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    fun toggleCurriculumLevel(kind: CurriculumKind, level: Int, enabled: Boolean) {
        viewModelScope.launch {
            val snap = anki.snapshot
            val updated = withContext(Dispatchers.IO) {
                val state = vocabStore.toggleLevel(kind, level, enabled)
                rebuildMatcher(state, snap)
                state
            }
            vocabulary = updated
            vocabVersion++
            refreshShelfSummariesAsync()
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    fun setCurriculumLevels(kind: CurriculumKind, levels: Set<Int>) {
        viewModelScope.launch {
            val snap = anki.snapshot
            val updated = withContext(Dispatchers.IO) {
                val state = vocabStore.setLevels(kind, levels)
                rebuildMatcher(state, snap)
                state
            }
            vocabulary = updated
            vocabVersion++
            refreshShelfSummariesAsync()
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    fun importWordList(uri: Uri, language: BookLanguage) = importWordLists(listOf(uri), language)

    fun importWordLists(uris: List<Uri>, language: BookLanguage) {
        if (uris.isEmpty()) return
        runLibraryTask(if (uris.size == 1) "Importing word list…" else "Importing ${uris.size} word lists…") {
            val snap = anki.snapshot
            val failed = mutableListOf<String>()
            var latestState = vocabulary
            uris.forEachIndexed { idx, uri ->
                if (uris.size > 1) working = "Importing list ${idx + 1} of ${uris.size}…"
                val res = withContext(Dispatchers.IO) {
                    runCatching {
                        val name = queryDisplayName(uri) ?: "Imported word list"
                        val text = resolver.openInputStream(uri)?.use { it.bufferedReader(Charsets.UTF_8).readText() }
                            ?: throw IOException("Could not open the selected word list.")
                        val words = parseImportedWordList(text)
                        if (words.isEmpty()) throw IOException("No words were found in this file.")
                        val state = vocabStore.addWordList(name.substringBeforeLast('.'), language.dictCode, words)
                        rebuildMatcher(state, snap)
                        state
                    }
                }
                res.fold(
                    onSuccess = { latestState = it },
                    onFailure = { err ->
                        failed += err.localizedMessage ?: "list ${idx + 1}"
                    },
                )
            }
            vocabulary = latestState
            vocabVersion++
            refreshShelfSummariesAsync()
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
            if (failed.isNotEmpty()) {
                error = "Some word lists could not be imported: ${failed.take(3).joinToString("; ")}"
            }
        }
    }

    private fun queryDisplayName(uri: Uri): String? = runCatching {
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) c.getString(0) else null
        }
    }.getOrNull()

    fun setWordListEnabled(id: String, enabled: Boolean) {
        viewModelScope.launch {
            val snap = anki.snapshot
            val updated = withContext(Dispatchers.IO) {
                val state = vocabStore.setWordListEnabled(id, enabled)
                rebuildMatcher(state, snap)
                state
            }
            vocabulary = updated
            vocabVersion++
            refreshShelfSummariesAsync()
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    fun removeWordList(id: String) {
        viewModelScope.launch {
            val snap = anki.snapshot
            val updated = withContext(Dispatchers.IO) {
                val state = vocabStore.removeWordList(id)
                rebuildMatcher(state, snap)
                state
            }
            vocabulary = updated
            vocabVersion++
            refreshShelfSummariesAsync()
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    fun addNames(names: Collection<String>, language: BookLanguage) {
        viewModelScope.launch {
            val snap = anki.snapshot
            val updated = withContext(Dispatchers.IO) {
                val state = vocabStore.addNames(names, language.dictCode)
                rebuildMatcher(state, snap)
                state
            }
            vocabulary = updated
            vocabVersion++
            refreshShelfSummariesAsync()
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    // ----- Reading tracker, goals, speed & reader bottom-bar settings -----

    private fun refreshMeasuredSpeedsAsync(ts: ReadingTrackerSettings = trackerSettings) {
        val todayEpoch = localReadingDayEpoch(ts.dayStartHour)
        viewModelScope.launch {
            val speeds = withContext(Dispatchers.IO) {
                loadMeasuredSpeeds(ts.speedAudio, todayEpoch)
            }
            measuredCpmByLang = speeds
        }
    }

    fun updateTrackerSettings(transform: (ReadingTrackerSettings) -> ReadingTrackerSettings) {
        val prev = trackerSettings
        val rawNext = transform(prev)
        val todayEpoch = localReadingDayEpoch(rawNext.dayStartHour)
        val next = rawNext.withRecordedGoalChange(todayEpoch, prev)
        if (next == prev) return
        trackerSettings = next
        history.hour = next.dayStartHour
        trackerStore.save(next)
        val speedsChanged = next.manualChineseCpm != prev.manualChineseCpm ||
            next.manualKoreanCpm != prev.manualKoreanCpm ||
            next.manualJapaneseCpm != prev.manualJapaneseCpm ||
            next.manualEnglishWpm != prev.manualEnglishWpm ||
            next.manualGermanWpm != prev.manualGermanWpm ||
            next.manualFrenchWpm != prev.manualFrenchWpm ||
            next.manualSpanishWpm != prev.manualSpanishWpm ||
            next.manualIndonesianWpm != prev.manualIndonesianWpm
        if (speedsChanged) {
            touchSyncSettingTs("tracker", "reading_speeds")
        } else {
            touchSyncSettingTs("tracker")
        }
        lan.notifyLocalChange()
        dropbox.notifyLocalChange()
        viewModelScope.launch {
            val (today, speeds) = withContext(Dispatchers.IO) {
                stats.todaySummary(
                    todayEpoch = todayEpoch,
                    goalListening = next.goalListening,
                ) to loadMeasuredSpeeds(next.speedAudio, todayEpoch)
            }
            todayStats = today
            measuredCpmByLang = speeds
            statsVersion++
        }
    }

    fun updateBottomBarSettings(transform: (ReaderBottomBarSettings) -> ReaderBottomBarSettings) {
        val next = transform(bottomBarSettings)
        if (next == bottomBarSettings) return
        bottomBarSettings = next
        trackerStore.saveBottomBar(next)
        touchSyncSettingTs("reader_prefs")
        lan.notifyLocalChange()
        dropbox.notifyLocalChange()
    }

    // ----- Popup dictionary settings, header counts and lookup history (desktop popup_info / PopupSettings) -----

    /** Popup header toggles (desktop `show_counts` / `show_lookups`). */
    val popupShowCounts: Boolean get() = popupSettings.showCounts
    val popupShowLookups: Boolean get() = popupSettings.showLookups

    fun updatePopupSettings(transform: (PopupSettings) -> PopupSettings) {
        val prev = popupSettings
        val next = transform(prev)
        if (next == prev) return
        val infoChanged = next.showCounts != prev.showCounts || next.showLookups != prev.showLookups
        val freqSortChanged = next.freqSortDictId != prev.freqSortDictId
        val collapsedChanged = next.collapsedDictIds != prev.collapsedDictIds
        popupSettings = next
        popupStore.save(next)
        // Device-only controls must not win a sync conflict with another device's shared preferences.
        if (next.hiddenControls != prev.hiddenControls && next.copy(hiddenControls = prev.hiddenControls) == prev) return
        if (collapsedChanged) {
            val added = next.collapsedDictIds - prev.collapsedDictIds
            val removed = prev.collapsedDictIds - next.collapsedDictIds
            viewModelScope.launch(Dispatchers.IO) {
                for (id in added) quietly { dictStore.setCollapsed(id, true) }
                for (id in removed) quietly { dictStore.setCollapsed(id, false) }
            }
        }
        if (freqSortChanged) {
            val id = next.freqSortDictId?.takeIf { wanted ->
                dictionaries.any { it.id == wanted }
            }
            viewModelScope.launch(Dispatchers.IO) {
                quietly { dictStore.setFreqSort(id) }
            }
        }
        if (infoChanged) lookupsVersion++
        touchSyncSettingTs("popup_settings")
        lan.notifyLocalChange()
        dropbox.notifyLocalChange()
    }

    fun setPopupInfo(showCounts: Boolean, showLookups: Boolean) {
        updatePopupSettings { it.copy(showCounts = showCounts, showLookups = showLookups) }
    }

    @Volatile private var libraryWordCounts: WordCounts? = null
    @Volatile private var libraryWordCountsToken: String? = null
    private val libraryWordCountsLoading = java.util.concurrent.atomic.AtomicBoolean(false)
    private val bookWordCounts = object : android.util.LruCache<String, WordCounts>(4) {
        override fun entryRemoved(evicted: Boolean, key: String, oldValue: WordCounts, newValue: WordCounts?) {
            if (oldValue !== newValue) quietly { oldValue.close() }
        }
    }
    private val bookWordCountsLoading = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
    private val lookupKeyCache = android.util.LruCache<String, String>(512)
    private val wordInfoCache = android.util.LruCache<String, String>(512)

    private fun cachedLookupKey(word: String, language: BookLanguage): String {
        val w = word.trim()
        if (w.isEmpty()) return ""
        val code = language.dictCode
        val cacheKey = "$code:$w"
        lookupKeyCache.get(cacheKey)?.let { return it }
        val resolved = lookupKey(w, code)
        lookupKeyCache.put(cacheKey, resolved)
        return resolved
    }

    /** Warm curriculum tables, lookup counts, book/library word counts, and the active book's NLP model off Main. */
    fun warmReaderLookupContext(bookId: String) {
        val bookLang = books.firstOrNull { it.id == bookId }?.language
        viewModelScope.launch(Dispatchers.IO) {
            FirstScreen.await()
            if (bookLang != null) ensureModelLoadedFor(bookLang)
            quietly { io.github.caocaochan.hanstat.readerbridge.warmVocabTables() }
            if (bookLang?.isChinese == true) quietly { io.github.caocaochan.hanstat.readerbridge.warmChineseLookup() }
            quietly { stats.warmLookupCounts() }
            ensureLibraryWordCountsAsync()
            ensureBookWordCountsAsync(bookId)
        }
    }

    /** A popup shown for a second counts as a lookup, as on the desktop. */
    fun recordLookup(word: String, language: BookLanguage, bookId: String) {
        val key = cachedLookupKey(word, language)
        if (key.isEmpty()) return
        val code = language.dictCode
        viewModelScope.launch {
            withContext(Dispatchers.IO) { stats.recordLookup(key, word.trim(), bookId, code) }
            wordInfoCache.evictAll()
            lookupsVersion++
        }
    }

    fun lookupCount(word: String, language: BookLanguage): Int {
        val key = cachedLookupKey(word, language)
        return if (key.isEmpty()) 0 else stats.cachedLookupCount(key)
    }

    suspend fun lookedUpWords(language: BookLanguage): List<LookedUpWord> =
        withContext(Dispatchers.IO) { stats.lookups(language.dictCode) }

    fun forgetLookup(key: String) {
        viewModelScope.launch {
            withContext(Dispatchers.IO) {
                val row = stats.lookupOf(key)
                stats.forgetLookup(key)
                if (row != null) history.send(JSONObject().put("op", "erase").put("lang", row.lang).put("word", row.word))
            }
            wordInfoCache.evictAll()
            lookupsVersion++
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    /**
     * "12× in this book · 340× in 25 books · Looked up 3×" for the popup
     * header, from the shelf profiles. Counts still loading arrive with
     * [wordCountsVersion]. Before the first lookup is counted, "Looked up 1×"
     * follows [HiddenInfo]: the popup draws it invisibly, so the line already
     * has its final width when the count arrives.
     */
    fun wordInfoLine(word: String, language: BookLanguage, bookId: String?): String? {
        val w = word.trim()
        if (w.isEmpty()) return null
        val cacheKey = "${bookId.orEmpty()}|${language.dictCode}|$popupShowCounts|$popupShowLookups|$wordCountsVersion|$lookupsVersion|$w"
        wordInfoCache.get(cacheKey)?.let { return it.ifEmpty { null } }
        val counts = if (popupShowCounts) {
            val library = libraryWordCountsFor()
            val bookCount = bookId?.let { id -> bookWordCountsFor(id)?.get(w)?.times }
            wordCountsLine(bookCount, library?.get(w))
        } else {
            null
        }
        val looked = if (popupShowLookups) lookupCount(w, language) else 0
        val shown = listOfNotNull(counts, if (looked > 0) "Looked up ${looked}×" else null).joinToString(" · ")
        val result = when {
            popupShowLookups && looked == 0 -> shown + HiddenInfo + (if (shown.isEmpty()) "" else " · ") + "Looked up 1×"
            shown.isNotEmpty() || popupShowCounts -> shown
            else -> null
        }
        wordInfoCache.put(cacheKey, result.orEmpty())
        return result
    }

    private fun ensureLibraryWordCountsAsync() {
        val matcher = matcherInstance ?: return
        val snapshotBooks = books
        val token = "${snapshotBooks.size}:${vocabVersion}:${snapshotBooks.firstOrNull()?.id.orEmpty()}"
        if (token == libraryWordCountsToken && libraryWordCounts != null) return
        if (!libraryWordCountsLoading.compareAndSet(false, true)) return
        viewModelScope.launch {
            try {
                val built = withContext(Dispatchers.IO) {
                    val paths = snapshotBooks.map { profileFileFor(it, matcher).path }.filter { File(it).isFile }.sorted()
                    WordCounts.ofProfiles(paths)
                }
                libraryWordCounts = built
                libraryWordCountsToken = token
                wordInfoCache.evictAll()
                wordCountsVersion++
            } finally {
                libraryWordCountsLoading.set(false)
            }
        }
    }

    private fun libraryWordCountsFor(): WordCounts? {
        ensureLibraryWordCountsAsync()
        return libraryWordCounts
    }

    private fun ensureBookWordCountsAsync(bookId: String) {
        val book = books.firstOrNull { it.id == bookId } ?: return
        val key = "$bookId:$vocabVersion"
        if (bookWordCounts.get(key) != null) return
        if (!bookWordCountsLoading.add(key)) return
        viewModelScope.launch {
            try {
                val built = withContext(Dispatchers.IO) {
                    val path = profileFileFor(book).path
                    if (File(path).isFile) WordCounts.ofProfiles(listOf(path)) else null
                }
                if (built != null) {
                    bookWordCounts.put(key, built)
                    wordInfoCache.evictAll()
                    wordCountsVersion++
                }
            } finally {
                bookWordCountsLoading.remove(key)
            }
        }
    }

    private fun bookWordCountsFor(bookId: String): WordCounts? {
        val key = "$bookId:$vocabVersion"
        bookWordCounts.get(key)?.let { return it }
        ensureBookWordCountsAsync(bookId)
        return null
    }

    /** Whether [word] is in the names list (forced whole, counted as a name). */
    fun isName(word: String, language: BookLanguage): Boolean =
        vocabulary.names(language.dictCode).contains(word.trim())

    /** The lookup sheet's name button: add [word] to the names or take it out. */
    fun toggleName(word: String, language: BookLanguage) {
        val w = word.trim()
        if (w.isEmpty()) return
        if (isName(w, language)) removeName(w, language) else addNames(listOf(w), language)
    }

    fun removeName(name: String, language: BookLanguage) {
        removeNames(listOf(name), language)
    }

    fun removeNames(names: Collection<String>, language: BookLanguage) {
        val clean = names.map(String::trim).filter(String::isNotEmpty)
        if (clean.isEmpty()) return
        viewModelScope.launch {
            val snap = anki.snapshot
            val updated = withContext(Dispatchers.IO) {
                val state = vocabStore.removeNames(clean, language.dictCode)
                rebuildMatcher(state, snap)
                state
            }
            vocabulary = updated
            vocabVersion++
            refreshShelfSummariesAsync()
        }
    }

    fun clearAllNames(language: BookLanguage) {
        viewModelScope.launch {
            val snap = anki.snapshot
            val updated = withContext(Dispatchers.IO) {
                val state = vocabStore.clearAllNames(language.dictCode)
                rebuildMatcher(state, snap)
                state
            }
            vocabulary = updated
            vocabVersion++
            refreshShelfSummariesAsync()
        }
    }

    fun setMatchingRules(matchScriptVariants: Boolean, matchWordForms: Boolean) {
        touchSyncSettingTs("reading_speeds")
        viewModelScope.launch {
            val snap = anki.snapshot
            val updated = withContext(Dispatchers.IO) {
                val state = vocabStore.setMatchingRules(matchScriptVariants, matchWordForms)
                rebuildMatcher(state, snap)
                state
            }
            vocabulary = updated
            vocabVersion++
            refreshShelfSummariesAsync()
            reconcileReadBooksWithRule(
                percent = shelfPrefs.readPercent,
                minCount = shelfPrefs.readMinCount,
                reselectBooks = false,
                notifySync = false,
            )
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    @Volatile private var lastAnkiRefreshMs: Long = 0L

    fun refreshAnkiConnection() = refreshAnkiConnection(force = false)

    fun refreshAnkiConnection(force: Boolean) {
        val now = android.os.SystemClock.uptimeMillis()
        if (!force && now - lastAnkiRefreshMs < 3_000L) return
        lastAnkiRefreshMs = now
        viewModelScope.launch {
            val loaded = withContext(Dispatchers.IO) { loadAnkiStateInternal() }
            anki = loaded
            sendWaitingAnkiCards(loaded)
        }
    }

    /** Back in the app, perhaps from AnkiDroid. */
    fun onAppForeground() {
        if (!ready) return // The start does it.
        review.wake()
        if (anki.connection == AnkiConnectionState.NotAnswering || ankiWaiting.isNotEmpty()) refreshAnkiConnection()
    }

    /** Keeps AnkiDroid running while words are looked up and cards made. */
    fun holdAnki(on: Boolean) {
        ankiHeld = on
        // The latest wish counts, in whichever order these run.
        viewModelScope.launch(Dispatchers.IO) { ankiStore.hold(ankiHeld && ankiStore.loadConfig().enabled) }
    }

    fun updateAnkiConfig(transform: (AnkiDroidConfig) -> AnkiDroidConfig) {
        val prev = anki.config
        val next = transform(prev)
        anki = anki.copy(config = next, error = null)
        touchSyncSettingTs("anki_config")
        viewModelScope.launch(Dispatchers.IO) {
            ankiStore.saveConfig(next)
            if (next.enabled != prev.enabled) {
                rebuildMatcher(vocabulary, anki.snapshot, skipHapax, anki.syncedKnown)
            }
        }
        if (next.enabled != prev.enabled || next.includeSuspended != prev.includeSuspended ||
            next.matureByStability != prev.matureByStability || next.matureStabilityDays != prev.matureStabilityDays ||
            next.sources != prev.sources
        ) {
            history.vocabulary(vocabulary, anki, refreshed = !next.enabled)
            if (next.enabled != prev.enabled) {
                vocabVersion++
                refreshShelfSummariesAsync()
            }
        }
    }

    fun syncAnkiStatuses() {
        if (anki.syncing) return
        anki = anki.copy(syncing = true, error = null, statusMessage = null)
        viewModelScope.launch {
            val cfg = anki.config
            val currentVocab = vocabulary
            val result = withContext(Dispatchers.IO) {
                runCatching {
                    val fresh = loadAnkiStateInternal()
                    if (fresh.connection != AnkiConnectionState.Ready) {
                        return@runCatching fresh.copy(
                            error = if (fresh.connection == AnkiConnectionState.NotAnswering) "$ANKI_NOT_ANSWERING." else "AnkiDroid permission is required.",
                        )
                    }
                    val activeConfig = fresh.config.copy(
                        sources = cfg.sources ?: fresh.config.sources,
                        scanDecks = cfg.scanDecks,
                        scanNoteTypes = cfg.scanNoteTypes,
                        includeSuspended = cfg.includeSuspended,
                        matureByStability = cfg.matureByStability,
                        matureStabilityDays = cfg.matureStabilityDays,
                        chinese = cfg.chinese,
                        korean = cfg.korean,
                        japanese = cfg.japanese,
                        english = cfg.english,
                        german = cfg.german,
                        french = cfg.french,
                        spanish = cfg.spanish,
                        indonesian = cfg.indonesian,
                        deckId = cfg.chinese.deckId.takeIf { it > 0 } ?: cfg.deckId.takeIf { it > 0 } ?: fresh.config.deckId,
                        deckName = cfg.chinese.deckName.ifBlank { cfg.deckName.ifBlank { fresh.config.deckName } },
                        modelId = cfg.chinese.modelId.takeIf { it > 0 } ?: cfg.modelId.takeIf { it > 0 } ?: fresh.config.modelId,
                        modelName = cfg.chinese.modelName.ifBlank { cfg.modelName.ifBlank { fresh.config.modelName } },
                        wordFieldIndex = cfg.wordFieldIndex,
                        meaningFieldIndex = cfg.meaningFieldIndex,
                        sentenceFieldIndex = cfg.sentenceFieldIndex,
                    )
                    requireNotNull(activeConfig.sources) { "Couldn't read AnkiDroid's decks. Try again." }
                    ankiStore.saveConfig(activeConfig)
                    val snapshot = ankiStore.syncCardStatuses(activeConfig, fresh.models)
                    val devId = deviceId
                    val devName = android.os.Build.MODEL?.takeIf { it.isNotBlank() } ?: "Android"
                    val updatedSynced = runCatching {
                        val existingRaw = ankiStore.loadSyncedAnkiKnown().rawJson
                        val nextJson = io.github.caocaochan.hanstat.readerbridge.syncBuildLocalAnkiKnownJson(
                            currentVocab.toSnapshotInput(snapshot, skipHapax = skipHapax),
                            devId,
                            devName,
                            System.currentTimeMillis().toULong(),
                            existingRaw,
                        )
                        ankiStore.saveSyncedAnkiKnownJson(nextJson)
                    }.getOrElse { fresh.syncedKnown }
                    rebuildMatcher(currentVocab, snapshot, skipHapax, updatedSynced)
                    fresh.copy(
                        config = ankiStore.loadConfig(),
                        snapshot = snapshot,
                        syncedKnown = updatedSynced,
                        statusMessage = "Synced ${snapshot.totalCount} words from AnkiDroid.",
                    )
                }.recoverCatching { err ->
                    // It may have been ended in the middle.
                    if (ankiStore.connectionState() != AnkiConnectionState.NotAnswering) throw err
                    anki.copy(connection = AnkiConnectionState.NotAnswering, error = "$ANKI_NOT_ANSWERING.")
                }
            }
            result.fold(
                onSuccess = {
                    anki = it.copy(syncing = false)
                    history.vocabulary(vocabulary, anki, refreshed = true)
                    vocabVersion++
                    refreshShelfSummariesAsync()
                },
                onFailure = { err ->
                    anki = anki.copy(
                        syncing = false,
                        error = err.localizedMessage ?: "Failed to read AnkiDroid collection.",
                    )
                    history.vocabulary(vocabulary, anki, refreshed = true)
                },
            )
        }
    }

    fun clearSyncedAnkiKnown() {
        viewModelScope.launch {
            val currentVocab = vocabulary
            val curSnap = anki.snapshot
            val cleared = withContext(Dispatchers.IO) {
                val empty = ankiStore.clearSyncedAnkiKnown()
                rebuildMatcher(currentVocab, curSnap, skipHapax, empty)
                empty
            }
            anki = anki.copy(syncedKnown = cleared, statusMessage = "Cleared the Anki words of your other devices.")
            vocabVersion++
            refreshShelfSummariesAsync()
        }
    }

    fun clearAnkiCache() {
        viewModelScope.launch {
            val currentVocab = vocabulary
            val cleared = withContext(Dispatchers.IO) {
                ankiStore.clearCachedSnapshot()
                val empty = AnkiCardSnapshot()
                rebuildMatcher(currentVocab, empty)
                loadAnkiStateInternal().copy(snapshot = empty, statusMessage = "Cleared cached Anki statuses.")
            }
            anki = cleared
            history.vocabulary(vocabulary, anki, refreshed = true)
            vocabVersion++
            refreshShelfSummariesAsync()
        }
    }

    suspend fun hasAnkiDuplicate(
        word: String,
        language: BookLanguage,
    ): Boolean = withContext(Dispatchers.IO) {
        val dest = anki.resolveCardDestination(language)
        if (dest != null) {
            ankiStore.hasDuplicateForProfile(word, dest.profile, anki.config.wordFieldIndex)
        } else {
            ankiStore.hasDuplicate(word, anki.config, language)
        }
    }

    private suspend fun ensureFreshAnkiState(): AnkiDroidState {
        val current = anki
        if (current.connection == AnkiConnectionState.Ready && current.models.isNotEmpty() && current.decks.isNotEmpty()) {
            return current
        }
        val refreshed = withContext(Dispatchers.IO) { loadAnkiStateInternal() }
        anki = refreshed
        return refreshed
    }

    suspend fun addAnkiNoteFields(
        language: BookLanguage,
        fields: List<String>,
        headword: String,
        cardContext: AnkiCardContext? = null,
        forceDuplicate: Boolean = false,
    ): AnkiAddResult {
        val state = ensureFreshAnkiState()
        if (!state.config.enabled) {
            return AnkiAddResult.Failed("AnkiDroid integration is disabled in Settings → Anki.")
        }
        ankiNotReady(state)?.let { return it }
        val effectiveLanguage = cardContext?.language ?: language
        val dest = state.resolveCardDestination(effectiveLanguage) ?: return noAnkiDestination(state, effectiveLanguage)
        // [state] may be from before AnkiDroid was ended.
        suspend fun answers() = withContext(Dispatchers.IO) { ankiStore.connectionState() } != AnkiConnectionState.NotAnswering
        suspend fun keep() = keepAnkiCard(dest, effectiveLanguage, fields, headword, cardContext, forceDuplicate)
        if (state.connection == AnkiConnectionState.NotAnswering || !answers()) return keep()
        val (finalFields, audioWarning) = attachAnkiMedia(dest, fields, cardContext, effectiveLanguage) { file, name, picture ->
            ankiStore.storeMedia(file, name)?.let { if (picture) ankiPictureTag(it) else "[sound:$it]" }
        }
        val result = withContext(Dispatchers.IO) {
            ankiStore.addNoteFields(dest.profile, dest.model, finalFields, forceDuplicate = forceDuplicate)
        }
        if (result is AnkiAddResult.Failed && !answers()) return keep()
        val firstField = finalFields.firstOrNull()?.trim().orEmpty()
        recordAnkiCard(
            result, effectiveLanguage,
            word = (cardContext?.word ?: headword).trim().ifEmpty { firstField },
            headword = headword.trim().ifEmpty { firstField },
            bookId = cardContext?.bookId.orEmpty(),
            dictionary = cardContext?.dictionaryTitle(),
        )
        if (result is AnkiAddResult.Added && !audioWarning.isNullOrBlank()) {
            anki = anki.copy(statusMessage = "Card added ($audioWarning)")
        }
        if (result is AnkiAddResult.Added) sendWaitingAnkiCards(anki)
        return if (result is AnkiAddResult.Added) result.copy(warning = audioWarning) else result
    }

    private fun ankiNotReady(state: AnkiDroidState): AnkiAddResult.Failed? = when {
        state.takesCards -> null
        state.connection == AnkiConnectionState.PermissionNeeded -> AnkiAddResult.Failed("Grant AnkiDroid database access first.")
        else -> AnkiAddResult.Failed("AnkiDroid is not installed.")
    }

    private fun noAnkiDestination(state: AnkiDroidState, language: BookLanguage): AnkiAddResult.Failed =
        // Without the decks and note types a card can't be made to wait either.
        if (state.models.isEmpty()) AnkiAddResult.Failed("$ANKI_NOT_ANSWERING.", openAnki = true)
        else AnkiAddResult.Failed("Set up your ${language.groupLabel} deck and note type in Settings → Anki → New cards first.")

    private fun AnkiCardContext.dictionaryTitle(): String? =
        group?.takeIf { !it.unlisted }?.senses?.firstOrNull()?.dictionaryTitle

    /** What the statistics and the word statuses learn from a card. */
    private suspend fun recordAnkiCard(
        result: AnkiAddResult, language: BookLanguage, word: String, headword: String, bookId: String, dictionary: String?,
    ) {
        history.event(
            if (result is AnkiAddResult.Added) "card" else "attempt", language.dictCode, word, bookId,
            extra = JSONObject().apply {
                dictionary?.let { put("dict", it) }
                when (result) {
                    is AnkiAddResult.Added -> if (result.note > 0) put("note", result.note)
                    AnkiAddResult.Duplicate -> put("reason", "exists")
                    else -> put("reason", "failed")
                }
            },
        )
        if (result !is AnkiAddResult.Added || headword.isEmpty()) return
        val updatedSnap = anki.snapshot.withNew(normalizeVocabLang(language.dictCode), headword)
        withContext(Dispatchers.IO) {
            ankiStore.saveCachedSnapshot(updatedSnap)
            rebuildMatcher(vocabulary, updatedSnap)
        }
        anki = anki.copy(snapshot = updatedSnap)
        vocabVersion++
        refreshShelfSummariesAsync()
    }

    /** Keeps a card with its audio and picture until AnkiDroid answers ([sendWaitingAnkiCards]). */
    private suspend fun keepAnkiCard(
        dest: ResolvedAnkiDestination,
        language: BookLanguage,
        fields: List<String>,
        headword: String,
        cardContext: AnkiCardContext?,
        force: Boolean,
    ): AnkiAddResult {
        anki = anki.copy(connection = AnkiConnectionState.NotAnswering)
        val firstField = fields.firstOrNull()?.trim().orEmpty()
        if (firstField.isEmpty()) return AnkiAddResult.Failed("First field cannot be empty.")
        val word = (cardContext?.word ?: headword).trim().ifEmpty { firstField }
        if (!force && ankiWaiting.any { it.language == language && it.word == word && it.profile.modelId == dest.model.id }) {
            return AnkiAddResult.Waiting
        }
        val media = mutableListOf<AnkiWaitingMedia>()
        return try {
            val (finalFields, warning) = attachAnkiMedia(dest, fields, cardContext, language) { file, name, picture ->
                ankiWaitingStore.keepMedia(file, name, picture).also(media::add).mark
            }
            val card = AnkiWaitingCard(
                id = java.util.UUID.randomUUID().toString(),
                language = language,
                word = word,
                headword = headword.trim().ifEmpty { firstField },
                fields = finalFields,
                fieldNames = dest.model.fields,
                profile = dest.profile,
                force = force,
                media = media,
                warning = warning,
                bookId = cardContext?.bookId.orEmpty(),
                dictionary = cardContext?.dictionaryTitle(),
            )
            ankiWaiting = withContext(Dispatchers.IO) {
                ankiWaitingStore.put(card)
                ankiWaitingStore.cards()
            }
            AnkiAddResult.Waiting
        } catch (e: IOException) {
            withContext(Dispatchers.IO) { ankiWaitingStore.dropMedia(media) }
            AnkiAddResult.Failed("$ANKI_NOT_ANSWERING, and the card could not be kept: ${e.localizedMessage}", openAnki = true)
        }
    }

    /** Adds the waiting cards if AnkiDroid answers again. [state]: just read from it. */
    private fun sendWaitingAnkiCards(state: AnkiDroidState) {
        if (ankiWaiting.isEmpty() || state.connection != AnkiConnectionState.Ready || !state.config.enabled) return
        viewModelScope.launch {
            if (!ankiWaitingLock.tryLock()) return@launch
            try {
                val added = mutableListOf<String>()
                var present = 0
                var refused = 0
                for (card in ankiWaiting) {
                    val result = withContext(Dispatchers.IO) { ankiWaitingStore.deliver(card, state) }
                    if (result is AnkiAddResult.Failed) {
                        if (withContext(Dispatchers.IO) { ankiStore.connectionState() } == AnkiConnectionState.NotAnswering) {
                            anki = anki.copy(connection = AnkiConnectionState.NotAnswering)
                            break
                        }
                        if (card.error != result.message) {
                            refused++
                            withContext(Dispatchers.IO) { ankiWaitingStore.put(card.copy(error = result.message)) }
                        }
                        continue
                    }
                    withContext(Dispatchers.IO) { ankiWaitingStore.remove(card) }
                    recordAnkiCard(result, card.language, card.word, card.headword, card.bookId, card.dictionary)
                    if (result is AnkiAddResult.Added) added += card.word else present++
                }
                ankiWaiting = withContext(Dispatchers.IO) { ankiWaitingStore.cards() }
                ankiNotice = listOfNotNull(
                    when (added.size) {
                        0 -> null
                        1 -> "Added “${added.single()}” to AnkiDroid."
                        else -> "Added ${added.size} waiting cards to AnkiDroid."
                    },
                    if (present > 0) "$present already there." else null,
                    if (refused > 0) "$refused could not be added: see Settings → Anki." else null,
                ).joinToString(" ").ifEmpty { null }
            } finally {
                ankiWaitingLock.unlock()
            }
        }
    }

    fun deleteWaitingAnkiCard(card: AnkiWaitingCard) {
        viewModelScope.launch {
            ankiWaitingLock.withLock {
                ankiWaiting = withContext(Dispatchers.IO) {
                    ankiWaitingStore.remove(card)
                    ankiWaitingStore.cards()
                }
            }
        }
    }

    suspend fun quickAddAnkiCard(
        cardContext: AnkiCardContext,
        language: BookLanguage,
    ): AnkiAddResult {
        val state = ensureFreshAnkiState()
        if (!state.config.enabled) {
            return AnkiAddResult.Failed("AnkiDroid integration is disabled in Settings → Anki.")
        }
        ankiNotReady(state)?.let { return it }
        val dest = state.resolveCardDestination(language) ?: return noAnkiDestination(state, language)
        val fields = buildAnkiFields(dest.profile, dest.model, cardContext)
        return addAnkiNoteFields(language, fields, cardContext.word, cardContext)
    }

    private suspend fun synthesizeSystemTtsToFile(text: String, language: BookLanguage, dest: File): Boolean {
        val cfg = readAloudConfig
        return ReadAloudEngine.synthesizeDeviceTtsToFile(
            context = appContext,
            text = text,
            language = language,
            requestedEngine = cfg.systemTtsEngine,
            spanishLocaleTag = cfg.systemTtsLocaleEs,
            dest = dest,
        )
    }

    /** The fields with audio and picture, and what is missing. [give] takes a file and says what stands for it in a field. */
    private suspend fun attachAnkiMedia(
        dest: ResolvedAnkiDestination,
        fields: List<String>,
        cardContext: AnkiCardContext?,
        language: BookLanguage,
        give: (file: File, name: String, picture: Boolean) -> String?,
    ): Pair<List<String>, String?> = withContext(Dispatchers.IO) {
        val (spoken, noAudio) = attachAnkiAudioIfNeeded(dest.profile, dest.model, fields, cardContext, language) { file, name -> give(file, name, false) }
        val (whole, noPicture) = attachAnkiPicture(spoken, cardContext?.picture) { file, name -> give(file, name, true) }
        whole to listOfNotNull(noAudio, noPicture).joinToString(", ").ifEmpty { null }
    }

    /** Puts the panel of a comic where [PICTURE_TAG] stands. */
    private suspend fun attachAnkiPicture(
        fields: List<String>, picture: CardPicture?, give: (File, String) -> String?,
    ): Pair<List<String>, String?> {
        if (picture == null || fields.none { PICTURE_TAG in it }) return fields to null
        val jpeg = picture.jpeg().getOrNull()
        val tag = jpeg?.let {
            val name = "yedu_panel_" + MessageDigest.getInstance("SHA-256").digest(it).take(8).joinToString("") { b -> "%02x".format(b) }
            val file = File(File(appContext.cacheDir, "anki-audio").apply { mkdirs() }, "$name.jpg")
            try {
                file.writeBytes(it)
                give(file, name)
            } catch (_: IOException) {
                null
            } finally {
                file.delete()
            }
        }
        return fields.map { it.replace(PICTURE_TAG, tag.orEmpty()) } to if (tag == null) "picture unavailable" else null
    }

    /** A word read by the voice of Read aloud, for cards and popup pronunciation. Not for the UI thread. */
    internal suspend fun wordClip(word: String, language: BookLanguage): File? {
        val clean = word.trim()
        if (clean.isEmpty()) return null
        val cfg = readAloudConfig
        val cachedMp3 = wordAudioClip(appContext.filesDir, cfg, language, clean, azure = true)
        val cachedWav = wordAudioClip(appContext.filesDir, cfg, language, clean, azure = false)
        cachedMp3.parentFile?.mkdirs()
        if (cfg.useAzure) {
            if (cachedMp3.isFile && cachedMp3.length() > 64L) return cachedMp3
            quietly {
                audioStore.synthesizeAzureSentence(
                    cfg.azureRegion, cfg.azureKey, cfg.voiceFor(language), cfg.rateFor(language), clean, cachedMp3,
                )
            }
            if (cachedMp3.isFile && cachedMp3.length() > 64L) return cachedMp3
        }
        // Device TTS when selected, or standing in while Azure can't be reached.
        if (cachedWav.length() > 64L || synthesizeSystemTtsToFile(clean, language, cachedWav)) return cachedWav
        cachedWav.delete() // Perhaps cut off in the middle.
        return null
    }

    private suspend fun attachAnkiAudioIfNeeded(
        profile: AnkiCardProfile,
        model: AnkiModelInfo,
        fields: List<String>,
        ctx: AnkiCardContext?,
        language: BookLanguage,
        give: (File, String) -> String?,
    ): Pair<List<String>, String?> {
        if (ctx == null) return fields to null
        val (needsWord, needsSentence) = profileNeedsAnkiAudio(profile, model)
        if (!needsWord && !needsSentence) return fields to null
        val (wordTag, sentenceTag, missing) = cardClips(ctx, language, needsWord, needsSentence, give)
        val warn = missing.takeIf { it.isNotEmpty() }?.joinToString(", ")
        return applyAnkiAudioTags(profile, model, fields, ctx, wordTag, sentenceTag) to warn
    }

    /** What [give] makes of the word's and the sentence's voice clip, and what is missing. */
    private suspend fun cardClips(
        ctx: AnkiCardContext, language: BookLanguage, needsWord: Boolean, needsSentence: Boolean, give: (File, String) -> String?,
    ): Triple<String, String, List<String>> {
        val cfg = readAloudConfig
        val voice = cfg.voiceFor(language)
        val rate = cfg.rateFor(language)
        val dir = File(appContext.cacheDir, "anki-audio").apply { mkdirs() }
        var wordTag = ""
        var sentenceTag = ""
        val missing = mutableListOf<String>()
        if (needsWord && ctx.word.isNotBlank()) {
            val ready = wordClip(ctx.word, language)
            if (ready != null) {
                give(ready, "yedu_${ctx.word.take(24)}")?.let { wordTag = it }
            }
            if (wordTag.isEmpty()) missing.add("word audio unavailable")
        }
        val sentenceText = ctx.cloze.full.trim()
        if (needsSentence && sentenceText.isNotBlank()) {
            val hashHex = sentenceText.hashCode().toUInt().toString(16)
            var extractedFile: File? = null
            val fallbackMp3 = File(dir, "yedu_sent_$hashHex.mp3")
            val fallbackWav = File(dir, "yedu_sent_$hashHex.wav")
            try {
                quietly {
                    val matchedBook = ctx.bookId?.let { id -> books.firstOrNull { it.id == id } }
                    extractedFile = if (matchedBook != null) {
                        audioStore.findOrExtractSentenceAudio(
                            book = matchedBook,
                            spine = ctx.chapterSpine,
                            sentenceText = sentenceText,
                            destDir = dir,
                            baseName = "yedu_sent_$hashHex",
                            config = cfg,
                        )
                    } else null
                    val clipFile = extractedFile
                    if (clipFile != null && clipFile.isFile && clipFile.length() > 64L) {
                        give(clipFile, "yedu_sentence_$hashHex")?.let { sentenceTag = it }
                    } else if (cfg.useAzure) {
                        audioStore.synthesizeAzureSentence(cfg.azureRegion, cfg.azureKey, voice, rate, sentenceText, fallbackMp3)
                        give(fallbackMp3, "yedu_sentence_$hashHex")?.let { sentenceTag = it }
                    }
                }
                // As for the word: the device voice stands in while Azure can't be reached.
                if (sentenceTag.isEmpty()) {
                    quietly {
                        if (synthesizeSystemTtsToFile(sentenceText, language, fallbackWav)) {
                            give(fallbackWav, "yedu_sentence_$hashHex")?.let { sentenceTag = it }
                        }
                    }
                }
            } finally {
                extractedFile?.delete()
                fallbackMp3.delete()
                fallbackWav.delete()
            }
            if (sentenceTag.isEmpty()) missing.add("sentence audio unavailable")
        }
        return Triple(wordTag, sentenceTag, missing)
    }

    /** The clips and the picture for a card in 夜读. */
    suspend fun cardFiles(ctx: AnkiCardContext, language: BookLanguage): CardFiles = withContext(Dispatchers.IO) {
        val dir = CardFolder(appContext).fresh()
        // Named by what is in it, as the desktop does.
        fun keep(file: File, @Suppress("unused") name: String): String? = runCatching {
            val hash = MessageDigest.getInstance("SHA-256").digest(file.readBytes()).take(8).joinToString("") { b -> "%02x".format(b) }
            file.copyTo(File(dir, "hanstat_$hash.${file.extension}"), true).path
        }.getOrNull()
        val sentence = ctx.cloze.full.trim()
        val (word, spoken, missing) = cardClips(ctx, language, ctx.word.isNotBlank(), sentence.isNotEmpty() && sentence != ctx.word, ::keep)
        val jpeg = ctx.picture?.jpeg()
        val picture = jpeg?.getOrNull()?.let { bytes -> File(dir, "panel.jpg").apply { writeBytes(bytes) }.path }
        fun of(path: String) = path.ifEmpty { null }?.let { ReviewFile(it, File(it).name) }
        // Without a voice there is no sound, and nothing to say about it.
        CardFiles(of(word), of(spoken), picture?.let { ReviewFile(it, null) }, "no picture".takeIf { jpeg?.isFailure == true })
    }

    fun exportVocabularyState(): VocabularyState = vocabStore.load()

    /** Merge word marks, exclusions and reading contributions exactly once. */
    private suspend fun mergeLanVocabulary(v: LanVocabularyConfig) = readMarkMutex.withLock {
        val snap = anki.snapshot
        val currentBooks = withContext(Dispatchers.Main) { books }
        val result = withContext(Dispatchers.IO) {
            stats.mergeLookups(v.lookups, v.lookupRemoved)
            val tombstones = tombstonesStore.load().synced
            val dropped = v.readBooks.filter { tombstones.isReadUnmarked(it.id, it.read * 1000) }
            val incoming = if (dropped.isEmpty()) v else v.copy(
                readBooks = v.readBooks - dropped.toSet(),
                across = v.across - dropped.filterNot { it.noWords }.map {
                    normalizeVocabLang(it.lang ?: if (it.korean) "ko" else "zh")
                }.toSet(),
            )
            val before = vocabStore.load()
            val merged = vocabStore.mergeLanVocabularyConfig(incoming)
            val readIds = merged.readBooks.mapTo(hashSetOf()) { it.bookId }
            val updated = currentBooks.filter { it.id in readIds && !it.read }
                .associate { it.id to storage.updateShelf(it, read = true) }
            if (before != merged) rebuildMatcher(merged, snap)
            Triple(merged, updated, before != merged)
        }
        withContext(Dispatchers.Main) {
            if (result.second.isNotEmpty()) books = books.map { result.second[it.id] ?: it }
            if (result.third) {
                vocabulary = result.first
                vocabVersion++
                refreshShelfSummariesAsync()
            }
            lookupsVersion++
            scheduleReadingRefresh()
        }
    }

    /** Coalesce late profiles from a batch. Do not cancel a running store update. */
    private var pendingReadingRefresh: kotlinx.coroutines.Job? = null

    private fun scheduleReadingRefresh() {
        if (vocabulary.readBooks.count { !it.noWords } < 2) return
        pendingReadingRefresh?.cancel()
        pendingReadingRefresh = viewModelScope.launch {
            kotlinx.coroutines.delay(500)
            pendingReadingRefresh = null
            reconcileReadBooksWithRule(shelfPrefs.readPercent, shelfPrefs.readMinCount,
                reselectBooks = false, notifySync = false)
        }
    }

    private fun readAcross(
        booksById: Map<String, ImportedBook>,
        minCount: Int,
    ): (List<ReadBookRecord>, String, VocabularyState) -> AcrossReading = { read, lang, state ->
        val active = read.filterNot { it.noWords }
        reconcileAcrossBooks(
            profilePaths = active.mapNotNull { rb ->
                booksById[rb.bookId]?.let { profileFileFor(it).takeIf(File::isFile)?.path }
            },
            takenWordsPerBook = active.map { it.words },
            minCount = minCount.toUInt(),
            foldChinese = lang == "zh" && state.matchScriptVariants,
            previous = state.acrossByLang[lang],
        )
    }

    /**
     * Drops the read marks taken away on another device after they were made (in the library or
     * not), and the ✓ of the books still here.
     */
    private suspend fun pruneUnmarkedReadBooks(tombstones: LanSyncTombstones) {
        if (tombstones.unmarkedRead.isEmpty()) return
        val snap = anki.snapshot
        val currentBooks = withContext(Dispatchers.Main) { books }
        val minCount = shelfPrefs.readMinCount
        val result = withContext(Dispatchers.IO) {
            val booksById = currentBooks.associateBy { it.id }
            val pruned = vocabStore.pruneReadBooks(
                superseded = { tombstones.isReadUnmarked(it.bookId, it.markedAt) },
                across = readAcross(booksById, minCount),
            ) ?: return@withContext null
            val readIds = pruned.readBooks.mapTo(hashSetOf()) { it.bookId }
            val unshelved = currentBooks
                .filter { it.read && it.id !in readIds && it.id in tombstones.unmarkedRead }
                .associate { it.id to storage.updateShelf(it, read = false) }
            val updatedBooks = currentBooks.map { unshelved[it.id] ?: it }
            val matcher = rebuildMatcher(pruned, snap)
            Triple(pruned, unshelved, loadCachedSummariesInternal(updatedBooks, matcher))
        } ?: return
        withContext(Dispatchers.Main) {
            vocabulary = result.first
            if (result.second.isNotEmpty()) books = books.map { result.second[it.id] ?: it }
            shelfSummaries = result.third
            vocabVersion++
        }
    }

    fun importDictionary(uri: Uri) = importDictionaries(listOf(uri))

    /**
     * Imports the zips one after another (one dictionary in memory at a time). A file that
     * fails doesn't stop the rest; the failures are listed together at the end.
     */
    fun importDictionaries(uris: List<Uri>) {
        if (uris.isEmpty()) return
        runLibraryTask(if (uris.size == 1) "Importing dictionary…" else "Importing dictionary 1 of ${uris.size}…") {
            val failures = mutableListOf<String>()
            uris.forEachIndexed { index, uri ->
                if (uris.size > 1) working = "Importing dictionary ${index + 1} of ${uris.size}…"
                try {
                    val updated = withContext(Dispatchers.IO) {
                        importDictionaryZip(uri)
                        dictStore.list()
                    }
                    dictionaries = updated
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (failure: Exception) {
                    if (uris.size == 1) throw failure
                    val name = withContext(Dispatchers.IO) { queryDisplayName(uri) } ?: "Dictionary ${index + 1}"
                    failures += "$name: ${bookError(failure)}"
                }
            }
            if (failures.isNotEmpty()) {
                val imported = uris.size - failures.size
                error = "Imported $imported of ${uris.size} dictionaries.\n" + failures.joinToString("\n")
            }
        }
    }

    private fun importDictionaryZip(uri: Uri) {
        val pfd = runCatching { resolver.openFileDescriptor(uri, "r") }.getOrNull()
        if (pfd != null) {
            val fd = try {
                pfd.detachFd()
            } catch (e: Throwable) {
                quietly { pfd.close() }
                throw e
            }
            dictStore.importZipFd(fd)
        } else {
            val stream = resolver.openInputStream(uri) ?: throw IOException("Could not open the selected dictionary file.")
            stream.use { dictStore.importZip(it) }
        }
    }

    internal suspend fun reloadDictionariesFromDisk() {
        val updated = withContext(Dispatchers.IO) {
            dictStore.reload()
            dictStore.list()
        }
        withContext(Dispatchers.Main) {
            dictionaries = updated
        }
    }

    fun setDictionaryEnabled(id: String, enabled: Boolean) {
        viewModelScope.launch {
            dictionaries = withContext(Dispatchers.IO) {
                dictStore.setEnabled(id, enabled)
                dictStore.list()
            }
            touchSyncSettingTs("dict_enabled")
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    fun moveDictionary(id: String, delta: Int) {
        viewModelScope.launch {
            dictionaries = withContext(Dispatchers.IO) {
                dictStore.move(id, delta)
                dictStore.list()
            }
            touchSyncSettingTs("dict_order")
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    fun setDictionaryLanguage(id: String, code: String?) {
        viewModelScope.launch {
            dictionaries = withContext(Dispatchers.IO) {
                dictStore.setLanguage(id, code)
            }
        }
    }

    /** [everywhere]: on all synced devices, not only here. */
    fun removeDictionary(id: String, everywhere: Boolean = false) {
        viewModelScope.launch {
            dictionaries = withContext(Dispatchers.IO) {
                val targetTitle = dictStore.list().firstOrNull { it.id == id }?.title?.trim().orEmpty()
                dictStore.remove(id)
                SyncFiles(appContext).noteDeleted("dict", targetTitle, everywhere)
                dictStore.list()
            }
            touchSyncSettingTs("dict_order", "dict_enabled", "dict_manifest")
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    var installingDefaultDictId by mutableStateOf<String?>(null)
        private set
    var defaultDictProgress by mutableStateOf<Float?>(null)
        private set
    var defaultDictError by mutableStateOf<String?>(null)
        private set
    var dictUpdates by mutableStateOf<Map<String, DictionaryUpdateInfo>>(emptyMap())
        private set
    var checkingDictUpdates by mutableStateOf(false)
        private set
    var dictUpdateStatus by mutableStateOf<String?>(null)
        private set

    fun updateDictAutoCheckUpdates(enabled: Boolean) {
        if (dictAutoCheckUpdates == enabled) return
        dictAutoCheckUpdates = enabled
        dictStore.saveAutoCheckUpdates(enabled)
    }

    fun checkDictionaryUpdates(silent: Boolean = false) {
        if (checkingDictUpdates) return
        val targets = dictionaries.filter { it.isUpdatable }
        if (targets.isEmpty()) {
            if (!silent) {
                dictUpdateStatus = "No installed dictionaries publish an update URL (re-import newer zips to enable)."
            }
            return
        }
        checkingDictUpdates = true
        if (!silent) dictUpdateStatus = null
        viewModelScope.launch {
            val found = withContext(Dispatchers.IO) {
                val map = LinkedHashMap<String, DictionaryUpdateInfo>()
                for (dict in targets) {
                    runCatching { checkDictionaryUpdate(dict) }.getOrNull()?.let { map[dict.id] = it }
                }
                dictStore.markAutoCheckedNow()
                map
            }
            dictUpdates = found
            checkingDictUpdates = false
            if (!silent || found.isNotEmpty()) {
                dictUpdateStatus = if (found.isEmpty()) {
                    "All ${targets.size} updatable ${if (targets.size == 1) "dictionary is" else "dictionaries are"} up to date."
                } else {
                    "${found.size} dictionary ${if (found.size == 1) "update" else "updates"} available."
                }
            }
        }
    }

    fun applyDictionaryUpdate(dict: InstalledDictionary, update: DictionaryUpdateInfo) {
        if (installingDefaultDictId != null) return
        installingDefaultDictId = dict.id
        defaultDictProgress = 0f
        defaultDictError = null
        viewModelScope.launch {
            try {
                val updatedList = withContext(Dispatchers.IO) {
                    val temp = File.createTempFile("yedu-dict-upd-", ".zip", appContext.cacheDir)
                    try {
                        var currentUrl = update.downloadUrl
                        var redirects = 0
                        var conn: java.net.HttpURLConnection
                        while (true) {
                            if (!currentUrl.startsWith("https://")) throw IOException("Refused non-HTTPS dictionary download URL.")
                            conn = (java.net.URL(currentUrl).openConnection() as java.net.HttpURLConnection).apply {
                                connectTimeout = 15_000
                                readTimeout = 60_000
                                instanceFollowRedirects = false
                                setRequestProperty("User-Agent", "Yedu-Android")
                            }
                            val code = conn.responseCode
                            if (code in 301..308 && redirects < 6) {
                                val next = conn.getHeaderField("Location") ?: throw IOException("Redirect without Location header.")
                                conn.disconnect()
                                currentUrl = java.net.URL(java.net.URL(currentUrl), next).toString()
                                redirects++
                                continue
                            }
                            if (code !in 200..299) {
                                conn.disconnect()
                                throw IOException("Download failed (HTTP $code).")
                            }
                            break
                        }
                        try {
                            val total = conn.contentLengthLong
                            var downloaded = 0L
                            conn.inputStream.use { input ->
                                temp.outputStream().buffered(64 * 1024).use { out ->
                                    val buf = ByteArray(64 * 1024)
                                    while (true) {
                                        val read = input.read(buf)
                                        if (read < 0) break
                                        out.write(buf, 0, read)
                                        downloaded += read
                                        if (total > 0L) {
                                            val p = (downloaded.toFloat() / total.toFloat()).coerceIn(0f, 1f)
                                            withContext(Dispatchers.Main) { defaultDictProgress = p }
                                        }
                                    }
                                }
                            }
                        } finally {
                            conn.disconnect()
                        }
                        withContext(Dispatchers.Main) { defaultDictProgress = null }
                        // In place: same id (collapsed and frequency-sort choices stay), same place.
                        dictStore.updateZipFile(temp, dict.id)
                        dictStore.list()
                    } finally {
                        temp.delete()
                    }
                }
                dictionaries = updatedList
                dictUpdates = dictUpdates - dict.id
                dictUpdateStatus = "Updated “${dict.title}” to ${update.remoteRevision}."
            } catch (cancelled: kotlinx.coroutines.CancellationException) {
                throw cancelled
            } catch (e: Exception) {
                defaultDictError = "Couldn’t update ${dict.title}: ${e.localizedMessage ?: "download failed"}"
            } finally {
                finishDictionaryInstall()
            }
        }
    }

    /** Sequentially install every available dictionary update. */
    fun updateAllDictionaries() {
        if (installingDefaultDictId != null) return
        val targets = dictionaries.mapNotNull { d ->
            val upd = dictUpdates[d.id]
            if (upd != null && upd.downloadUrl.isNotBlank()) d to upd else null
        }
        if (targets.isEmpty()) return
        viewModelScope.launch {
            var updated = 0
            for ((idx, pair) in targets.withIndex()) {
                val (dict, upd) = pair
                installingDefaultDictId = dict.id
                defaultDictProgress = 0f
                dictUpdateStatus = "Updating ${idx + 1} of ${targets.size}: ${dict.title}…"
                runCatching {
                    val updatedList = withContext(Dispatchers.IO) {
                        val temp = File.createTempFile("yedu-dict-upd-", ".zip", appContext.cacheDir)
                        try {
                            downloadHttpsToFile(upd.downloadUrl, temp) { p ->
                                viewModelScope.launch(Dispatchers.Main) { defaultDictProgress = p }
                            }
                            dictStore.updateZipFile(temp, dict.id)
                            dictStore.list()
                        } finally {
                            temp.delete()
                        }
                    }
                    dictionaries = updatedList
                    dictUpdates = dictUpdates - dict.id
                    updated++
                }.onFailure { err ->
                    defaultDictError = "Failed updating ${dict.title}: ${err.localizedMessage ?: "error"}"
                }
            }
            finishDictionaryInstall()
            dictUpdateStatus = "Updated $updated of ${targets.size} dictionaries."
        }
    }

    /**
     * Batch-import dictionaries from a Yomitan Collection `.json` export.
     * Skips dictionaries already installed by title and downloads each missing archive.
     */
    fun importDictionaryCollection(uri: Uri) {
        if (installingDefaultDictId != null) return
        viewModelScope.launch {
            defaultDictError = null
            dictUpdateStatus = "Reading Yomitan collection…"
            val entries = withContext(Dispatchers.IO) {
                val raw = resolver.openInputStream(uri)?.bufferedReader(Charsets.UTF_8)?.use { it.readText() }.orEmpty()
                val root = runCatching { org.json.JSONObject(raw) }.getOrNull() ?: return@withContext emptyList()
                val arr = root.optJSONArray("dictionaries") ?: return@withContext emptyList()
                buildList {
                    for (i in 0 until arr.length()) {
                        val o = arr.optJSONObject(i) ?: continue
                        val title = o.optString("title").trim()
                        val dl = o.optString("downloadUrl").trim()
                            .ifEmpty { o.optString("download_url").trim() }
                        val idxUrl = o.optString("indexUrl").trim()
                            .ifEmpty { o.optString("index_url").trim() }
                        if (dl.startsWith("https://") || idxUrl.startsWith("https://")) {
                            add(Triple(title, dl, idxUrl))
                        }
                    }
                }
            }
            val installedTitles = dictionaries.map { it.title.trim().lowercase() }.toSet()
            val missing = entries.filter { (title, _, _) -> title.isEmpty() || title.lowercase() !in installedTitles }
            if (missing.isEmpty()) {
                dictUpdateStatus = if (entries.isEmpty()) {
                    "No downloadable dictionaries found in this collection file."
                } else {
                    "All ${entries.size} dictionaries in this collection are already installed."
                }
                return@launch
            }
            var imported = 0
            for ((idx, item) in missing.withIndex()) {
                val (title, directUrl, indexUrl) = item
                val label = title.ifEmpty { "dictionary ${idx + 1}" }
                installingDefaultDictId = "collection_$idx"
                defaultDictProgress = 0f
                dictUpdateStatus = "Importing ${idx + 1} of ${missing.size}: $label…"
                runCatching {
                    val updatedList = withContext(Dispatchers.IO) {
                        var url = directUrl
                        if (url.isEmpty() && indexUrl.startsWith("https://")) {
                            val idxTemp = File.createTempFile("yedu-idx-", ".json", appContext.cacheDir)
                            try {
                                downloadHttpsToFile(indexUrl, idxTemp) {}
                                val idxJson = org.json.JSONObject(idxTemp.readText(Charsets.UTF_8))
                                url = idxJson.optString("downloadUrl").trim()
                            } finally {
                                idxTemp.delete()
                            }
                        }
                        if (!url.startsWith("https://")) throw IOException("No HTTPS downloadUrl for $label")
                        val temp = File.createTempFile("yedu-col-", ".zip", appContext.cacheDir)
                        try {
                            downloadHttpsToFile(url, temp) { p ->
                                viewModelScope.launch(Dispatchers.Main) { defaultDictProgress = p }
                            }
                            dictStore.importZipFile(temp)
                            dictStore.list()
                        } finally {
                            temp.delete()
                        }
                    }
                    dictionaries = updatedList
                    imported++
                }.onFailure { err ->
                    defaultDictError = "Skipped $label: ${err.localizedMessage ?: "download failed"}"
                }
            }
            finishDictionaryInstall()
            dictUpdateStatus = "Imported $imported of ${missing.size} missing dictionaries from collection."
        }
    }

    private fun downloadHttpsToFile(url: String, dest: File, onProgress: (Float) -> Unit) {
        var currentUrl = url
        var redirects = 0
        var conn: java.net.HttpURLConnection
        while (true) {
            if (!currentUrl.startsWith("https://")) throw IOException("Refused non-HTTPS URL.")
            conn = (java.net.URL(currentUrl).openConnection() as java.net.HttpURLConnection).apply {
                connectTimeout = 15_000
                readTimeout = 60_000
                instanceFollowRedirects = false
                setRequestProperty("User-Agent", "Yedu-Android")
            }
            val code = conn.responseCode
            if (code in 301..308 && redirects < 6) {
                val next = conn.getHeaderField("Location") ?: throw IOException("Redirect without Location.")
                conn.disconnect()
                currentUrl = java.net.URL(java.net.URL(currentUrl), next).toString()
                redirects++
                continue
            }
            if (code !in 200..299) {
                conn.disconnect()
                throw IOException("HTTP $code")
            }
            break
        }
        try {
            val total = conn.contentLengthLong
            var done = 0L
            conn.inputStream.use { input ->
                dest.outputStream().buffered(64 * 1024).use { out ->
                    val buf = ByteArray(64 * 1024)
                    while (true) {
                        val n = input.read(buf)
                        if (n < 0) break
                        out.write(buf, 0, n)
                        done += n
                        if (total > 0L) onProgress((done.toFloat() / total.toFloat()).coerceIn(0f, 1f))
                    }
                }
            }
        } finally {
            conn.disconnect()
        }
    }

    val defaultDictionaryFailures = androidx.compose.runtime.mutableStateMapOf<String, String>()
    private fun finishDictionaryInstall() {
        installingDefaultDictId = null
        defaultDictProgress = null
        dictionaryQueue.removeFirstOrNull()?.let(::installDefaultDictionary)
    }

    private val dictionaryQueue = ArrayDeque<DefaultDictionarySpec>()

    fun installDefaultDictionary(spec: DefaultDictionarySpec) {
        if (installingDefaultDictId == spec.id || dictionaryQueue.any { it.id == spec.id }) return
        defaultDictionaryFailures.remove(spec.id)
        if (installingDefaultDictId != null) {
            dictionaryQueue.addLast(spec)
            return
        }
        installingDefaultDictId = spec.id
        defaultDictProgress = 0f
        defaultDictError = null
        viewModelScope.launch {
            try {
                val updated = withContext(Dispatchers.IO) {
                    val temp = File.createTempFile("yedu-dict-${spec.id}-", ".zip", appContext.cacheDir)
                    try {
                        var currentUrl = spec.url
                        var redirects = 0
                        var conn: java.net.HttpURLConnection
                        while (true) {
                            conn = (java.net.URL(currentUrl).openConnection() as java.net.HttpURLConnection).apply {
                                connectTimeout = 15_000
                                readTimeout = 60_000
                                instanceFollowRedirects = false
                                setRequestProperty("User-Agent", "Yedu-Android")
                            }
                            val code = conn.responseCode
                            if (code in 301..308 && redirects < 6) {
                                val next = conn.getHeaderField("Location")
                                    ?: throw IOException("Redirect without Location header.")
                                conn.disconnect()
                                currentUrl = java.net.URL(java.net.URL(currentUrl), next).toString()
                                redirects++
                                continue
                            }
                            if (code !in 200..299) {
                                conn.disconnect()
                                throw IOException("Download failed (HTTP $code).")
                            }
                            break
                        }
                        try {
                            val total = conn.contentLengthLong
                            var downloaded = 0L
                            conn.inputStream.use { input ->
                                temp.outputStream().buffered(64 * 1024).use { output ->
                                    val buf = ByteArray(64 * 1024)
                                    while (true) {
                                        val read = input.read(buf)
                                        if (read <= 0) break
                                        output.write(buf, 0, read)
                                        downloaded += read
                                        if (total > 0L) {
                                            val frac = (downloaded.toFloat() / total.toFloat()).coerceIn(0f, 0.92f)
                                            withContext(Dispatchers.Main) { defaultDictProgress = frac }
                                        }
                                    }
                                }
                            }
                        } finally {
                            conn.disconnect()
                        }
                        withContext(Dispatchers.Main) { defaultDictProgress = 0.95f }
                        dictStore.importZipFile(temp)
                        dictStore.list()
                    } finally {
                        temp.delete()
                    }
                }
                dictionaries = updated
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                defaultDictionaryFailures[spec.id] = bookError(failure)
                defaultDictError = "${spec.title}: ${bookError(failure)}"
            } finally {
                finishDictionaryInstall()
            }
        }
    }

    /** A lookup cached for [language]'s books, or null. */
    fun cachedLookup(text: String, language: BookLanguage): List<DictionaryLookupGroup>? =
        if (dictStore.bookLanguageIs(language.dictCode)) dictStore.cachedLookup(text) else null

    /** A paragraph-context lookup (JA/KO/Latin) cached for [language]'s books, or null. */
    fun cachedLookupContext(
        paragraph: String,
        utf16Offset: Int,
        language: BookLanguage,
    ): List<DictionaryLookupGroup>? =
        if (dictStore.bookLanguageIs(language.dictCode)) {
            dictStore.cachedLookupInParagraphContext(paragraph, utf16Offset, language)?.let { popupSettings.shown(it) }
        } else null

    suspend fun lookupWord(text: String, language: BookLanguage): List<DictionaryLookupGroup> =
        withContext(Dispatchers.IO) {
            dictStore.setBookLanguage(language.dictCode)
            if (language.isLatin) {
                dictStore.lookupLatinInContext(text, 0, language)
            } else {
                dictStore.lookup(text, matcherInstance)
            }
        }

    suspend fun lookupLatinContext(
        paragraph: String,
        utf16Offset: Int,
        language: BookLanguage,
    ): List<DictionaryLookupGroup> =
        withContext(Dispatchers.IO) {
            ensureModelLoadedFor(language)
            dictStore.setBookLanguage(language.dictCode)
            popupSettings.shown(dictStore.lookupInParagraphContext(paragraph, utf16Offset, language, matcherInstance))
        }

    suspend fun lookupInPopup(
        request: NestedLookupRequest,
        primaryLanguage: BookLanguage,
    ): PopupLookupResult =
        withContext(Dispatchers.IO) {
            dictStore.lookupInPopup(request, primaryLanguage).let { it.copy(groups = popupSettings.shown(it.groups)) }
        }

    suspend fun explainKoreanGrammar(
        surface: String,
        headword: String,
        trace: List<String>,
    ): io.github.caocaochan.hanstat.readerbridge.KoGrammarExplanation =
        withContext(Dispatchers.IO) {
            dictStore.explainKoreanGrammar(surface, headword, trace)
        }

    fun recordSession(session: ReadingSessionRecord, sync: Boolean = false) {
        if (session.id in discardedSessionIds) return
        val ts = trackerSettings
        val todayEpoch = localReadingDayEpoch(ts.dayStartHour)
        val seq = sessionWriteSeq.incrementAndGet()
        val isEmpty = session.seconds <= 0 && session.chars <= 0 && session.pageTurns <= 0 &&
            session.listenSeconds <= 0 && session.listenChars <= 0 && session.audioChars <= 0
        if (sync) {
            val (updated, allTime, secs) = synchronized(statsWriteLock) {
                if (session.id in discardedSessionIds) return
                if (isEmpty) stats.deleteSession(session.id) else stats.upsertSessionSplit(session, ts.dayStartHour)
                history.reconcile(session.bookId)
                Triple(
                    stats.todaySummary(todayEpoch, ts.goalListening),
                    stats.allTimeTotals(),
                    stats.allBookSeconds(),
                )
            }
            todayStats = updated
            allTimeTotals = allTime
            bookSeconds = secs
            statsVersion++
            refreshMeasuredSpeedsAsync(ts)
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        } else {
            viewModelScope.launch {
                val result = withContext(Dispatchers.IO) {
                    synchronized(statsWriteLock) {
                        // Drop stale async flushes if a newer flush, idle-trim, or discard superseded them.
                        if (session.id in discardedSessionIds || sessionWriteSeq.get() != seq) {
                            return@synchronized null
                        }
                        if (isEmpty) stats.deleteSession(session.id) else stats.upsertSessionSplit(session, ts.dayStartHour)
                        history.reconcile(session.bookId)
                        Triple(
                            stats.todaySummary(todayEpoch, ts.goalListening),
                            stats.allTimeTotals(),
                            stats.allBookSeconds(),
                        )
                    }
                } ?: return@launch
                todayStats = result.first
                allTimeTotals = result.second
                bookSeconds = result.third
                statsVersion++
                refreshMeasuredSpeedsAsync(ts)
                lan.notifyLocalChange()
                dropbox.notifyLocalChange()
            }
        }
    }

    fun discardSession(sessionId: String) {
        discardedSessionIds.add(sessionId)
        sessionWriteSeq.incrementAndGet()
        val ts = trackerSettings
        val todayEpoch = localReadingDayEpoch(ts.dayStartHour)
        viewModelScope.launch {
            val (updated, allTime, secs) = withContext(Dispatchers.IO) {
                synchronized(statsWriteLock) {
                    // Each part has its own id on the other devices too.
                    for (id in stats.deleteSession(sessionId)) {
                        history.send(JSONObject().put("op", "erase").put("session", id))
                        tombstonesStore.recordSessionDeleted(id)
                    }
                    history.reconcile()
                    Triple(
                        stats.todaySummary(todayEpoch, ts.goalListening),
                        stats.allTimeTotals(),
                        stats.allBookSeconds(),
                    )
                }
            }
            todayStats = updated
            allTimeTotals = allTime
            bookSeconds = secs
            statsVersion++
            refreshMeasuredSpeedsAsync(ts)
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    /**
     * Permanently remove one or more past reading sessions by exact session ID,
     * keeping the book, reading position, read mark, notes, saved words, known words,
     * and flashcards intact. Reconciles Progress history before returning so open
     * Progress pages immediately reflect the removal.
     */
    suspend fun removePastSessions(sessionIds: Collection<String>): Int {
        val ids = sessionIds.map { it.trim() }.filter { it.isNotEmpty() }.distinct()
        if (ids.isEmpty()) return 0
        discardedSessionIds.addAll(ids)
        sessionWriteSeq.incrementAndGet()
        val ts = trackerSettings
        val todayEpoch = localReadingDayEpoch(ts.dayStartHour)
        val (deleted, summaries) = withContext(Dispatchers.IO) {
            synchronized(statsWriteLock) {
                val removedAny = stats.deleteSessionsExact(ids)
                for (sid in ids) {
                    history.send(JSONObject().put("op", "erase").put("session", sid))
                    tombstonesStore.recordSessionDeleted(sid)
                }
                history.drain()
                history.reconcileNow()
                removedAny to Triple(
                    stats.todaySummary(todayEpoch, ts.goalListening),
                    stats.allTimeTotals(),
                    stats.allBookSeconds(),
                )
            }
        }
        todayStats = summaries.first
        allTimeTotals = summaries.second
        bookSeconds = summaries.third
        statsVersion++
        refreshMeasuredSpeedsAsync(ts)
        lan.notifyLocalChange()
        dropbox.notifyLocalChange()
        return if (deleted) ids.size else 0
    }

    fun resetBookReadingData(book: ImportedBook) {
        resetBooksReadingData(listOf(book))
    }

    fun resetBooksReadingData(targets: List<ImportedBook>) {
        if (targets.isEmpty()) return
        val ts = trackerSettings
        val todayEpoch = localReadingDayEpoch(ts.dayStartHour)
        val nowMs = System.currentTimeMillis()
        viewModelScope.launch {
            val (updated, allTime, secs) = withContext(Dispatchers.IO) {
                for (book in targets) {
                    val resetMs = maxOf(nowMs, stats.maxBookSessionEndMs(book.id))
                    stats.resetBookStats(book.id)
                    bookStarts.set(book.id, null)
                    history.reconcile(book.id)
                    storage.clearPlace(book, commit = true)
                    tombstonesStore.recordBookReset(book.id, resetMs)
                }
                Triple(
                    stats.todaySummary(todayEpoch, ts.goalListening),
                    stats.allTimeTotals(),
                    stats.allBookSeconds(),
                )
            }
            val ids = targets.mapTo(HashSet()) { it.id }
            places = places - ids
            todayStats = updated
            allTimeTotals = allTime
            bookSeconds = secs
            statsVersion++
            refreshMeasuredSpeedsAsync(ts)
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    /**
     * Delete all reading stats (and saved place, if still in library) for [bookId] — works for
     * both library books and previously-deleted books still listed under "Books read in the reader".
     * Records a `book_resets` tombstone so Dropbox and LAN sync propagate the deletion cleanly.
     */
    fun deleteBookReadingStats(bookId: String) {
        val ts = trackerSettings
        val todayEpoch = localReadingDayEpoch(ts.dayStartHour)
        val nowMs = System.currentTimeMillis()
        val matchingBook = books.firstOrNull { it.id == bookId }
        viewModelScope.launch {
            val (updated, allTime, secs) = withContext(Dispatchers.IO) {
                val resetMs = maxOf(nowMs, stats.maxBookSessionEndMs(bookId))
                stats.resetBookStats(bookId)
                bookStarts.set(bookId, null)
                history.reconcile(bookId)
                matchingBook?.let { book -> storage.clearPlace(book, commit = true) }
                tombstonesStore.recordBookReset(bookId, resetMs)
                Triple(
                    stats.todaySummary(todayEpoch, ts.goalListening),
                    stats.allTimeTotals(),
                    stats.allBookSeconds(),
                )
            }
            places = places - bookId
            todayStats = updated
            allTimeTotals = allTime
            bookSeconds = secs
            statsVersion++
            refreshMeasuredSpeedsAsync(ts)
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    fun resetAllReadingStats() {
        val ts = trackerSettings
        val todayEpoch = localReadingDayEpoch(ts.dayStartHour)
        val nowMs = System.currentTimeMillis()
        viewModelScope.launch {
            // Nothing is cleared without a safety copy.
            try {
                withContext(Dispatchers.IO) { stats.copyTo(File(appContext.filesDir, "backups/reading_stats-before-reset-$nowMs.db")) }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                edited = Edited("Your reading stats were not reset, because the safety copy failed: ${bookError(failure)}", null)
                return@launch
            }
            val (updated, allTime, secs) = withContext(Dispatchers.IO) {
                stats.resetAllStats()
                history.reconcile()
                tombstonesStore.recordStatsReset(nowMs)
                Triple(
                    stats.todaySummary(todayEpoch, ts.goalListening),
                    stats.allTimeTotals(),
                    stats.allBookSeconds(),
                )
            }
            todayStats = updated
            allTimeTotals = allTime
            bookSeconds = secs
            measuredCpmByLang = emptyMap()
            statsVersion++
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    private fun setHiddenRecent(bookId: String, hidden: Boolean) {
        if ((bookId in hiddenRecentIds) == hidden) return
        val next = if (hidden) hiddenRecentIds + bookId else hiddenRecentIds - bookId
        val prefs = appContext.getSharedPreferences("hidden_recent_marks", Context.MODE_PRIVATE)
        val marks = JSONObject(prefs.getString("marks", "{}") ?: "{}")
        val prev = marks.optJSONObject(bookId)?.optLong("at") ?: 0L
        marks.put(bookId, JSONObject().put("value", hidden).put("at", maxOf(System.currentTimeMillis(), prev + 1L)))
        prefs.edit().putString("marks", marks.toString()).apply()
        hiddenRecentIds = next
        homePrefs.edit().putStringSet("hidden_recent", next).apply()
        lan.notifyLocalChange()
        dropbox.notifyLocalChange()
    }

    fun hideFromRecent(bookId: String) = setHiddenRecent(bookId, true)

    private fun unhideFromRecent(bookId: String) = setHiddenRecent(bookId, false)

    suspend fun loadDailyTotalsForLang(langCode: String, startEpoch: Long, endEpoch: Long): Map<Long, DailyReading> =
        withContext(Dispatchers.IO) { stats.dailyTotalsForLang(langCode, startEpoch, endEpoch) }

    /** IO only. The Library analysis is read when a section asks for it and kept until it changes. */
    private fun <T> withShelf(code: String, use: (io.github.caocaochan.hanstat.readerbridge.ProgressShelf) -> T): T {
        val matcher = checkNotNull(matcherInstance) { "The vocabulary is still loading" }
        val shown = books.filter { it.language.dictCode == code }
        val columns = customColumns
        val readBooks = vocabulary.readBooks
        val styles = loadBookStyleRatings()
        val key = listOf(code, matcher, shown, columns, shelfSummaries, readBooks, styles, segmenterTag(), trackerSettings.dayStartHour)
        fun kept() = progressShelf?.takeIf { old -> old.first.zip(key).all { (a, b) -> a === b || a == b } }?.second
        progressShelfLock.read { kept()?.let { return use(it) } }
        return progressShelfLock.write {
            // Another page may have made it while this one waited. The old one goes first, since both are large.
            use(kept() ?: run {
                progressShelf?.second?.close()
                progressShelf = null
                makeShelf(code, matcher, shown, columns).also { progressShelf = key to it }
            })
        }
    }

    private fun makeShelf(
        code: String, matcher: io.github.caocaochan.hanstat.readerbridge.VocabMatcher, shown: List<ImportedBook>, columns: CustomColumnsState,
    ): io.github.caocaochan.hanstat.readerbridge.ProgressShelf {
        val hour = trackerSettings.dayStartHour
        val finished = vocabulary.readBooks.associate { b ->
            b.bookId to (b.finished ?: b.markedAt.takeIf { it > 0 }?.let { localReadingDayEpoch(hour, it) })
        }
        val styles = loadBookStyleRatings()
        return io.github.caocaochan.hanstat.readerbridge.ProgressShelf(
            appContext.noBackupFilesDir.absolutePath,
            shown.map { b ->
                io.github.caocaochan.hanstat.readerbridge.ShelfBook(
                    id = b.id, title = b.title, author = b.author, series = b.series, volume = b.seriesIndexTenths,
                    authorSet = getBookMetaTs("author", b.id) > 0L,
                    guess = getBookMetaTs("series", b.id) == 0L,
                    collections = columns.columns.filter { it.type == CustomColumnType.Text }.mapNotNull { c ->
                        columns.valueFor(b.id, c.id).takeIf(String::isNotBlank)?.let { c.name + " · " + it }
                    },
                    finished = finished[b.id]?.toInt(),
                    added = b.document.parentFile?.let { dir ->
                        runCatching {
                            java.nio.file.Files.readAttributes(dir.toPath(), java.nio.file.attribute.BasicFileAttributes::class.java)
                                .creationTime().toMillis()
                        }.getOrNull()
                    }?.takeIf { it > 0 }?.let { localReadingDayEpoch(hour, it).toInt() },
                    settings = segmenterTag(b), style = styles[b.id]?.toFloat(),
                    document = b.document.path, profile = profileFileFor(b, matcher).path)
            }, code, matcher)
    }

    /** IO only. Answers from the saved history, and with the analysis when a section needs it. */
    internal fun progressRequest(input: JSONObject, code: String): JSONObject {
        val home = appContext.noBackupFilesDir.absolutePath
        // These commands read the books themselves, so they cannot wait for a second pass.
        if (input.optJSONObject("command")?.optString("do") in setOf("freeze", "ranks_library"))
            return JSONObject(withShelf(code) { it.request(home, input.toString()) })
        val first = JSONObject(history.request(input))
        if (first.optString("need") != "shelf") return first
        val again = JSONObject(input.toString())
        val patch = first.optJSONObject("patch")
        val page = again.optJSONObject("page")
        if (again.optString("op") == "goals" && page != null) {
            page.remove("command")
            patch?.keys()?.forEach { page.put(it, patch.get(it)) }
        } else {
            again.remove("command")
            if (again.optString("op") == "goals") again.put("action", "list")
            patch?.keys()?.forEach { again.put(it, patch.get(it)) }
        }
        val out = JSONObject(withShelf(code) { it.request(home, again.toString()) })
        if (patch != null) out.put("patch", patch)
        if (first.optBoolean("changed")) out.put("changed", true)
        if (!first.isNull("created")) out.put("created", first.get("created"))
        return out
    }

    internal suspend fun progressView(query: JSONObject, language: BookLanguage): JSONObject {
        val sent = query.has("command")
        val out = progressRequest(query, language.dictCode)
        if (sent) withContext(Dispatchers.Main) {
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
        return out
    }

    /** A word whose saved entry another page asked for. */
    internal var savedWordAsked by mutableStateOf<String?>(null)

    /** New achievements in one line, until it was shown. */
    internal var achievement by mutableStateOf<String?>(null)

    /** Release native Progress caches, cached Shelf, and cover/recap bitmaps under memory pressure or on tab exit. */
    internal fun trimProgressMemory(releaseShelf: Boolean = true) {
        progressPanels.trimMemory()
        progressCovers.evictAll()
        viewModelScope.launch(Dispatchers.IO) {
            if (releaseShelf) {
                progressShelfLock.write {
                    progressShelf?.second?.close()
                    progressShelf = null
                }
            }
            quietly { io.github.caocaochan.hanstat.readerbridge.progressTrimMemory() }
        }
    }

    /** Full memory trim on Android `onTrimMemory(TRIM_MEMORY_RUNNING_LOW)` / `onLowMemory()`. */
    internal fun trimAllMemory(releaseShelf: Boolean = true) {
        trimProgressMemory(releaseShelf)
        trimBookCoverCache()
        trimMascotMemory()
        trimFontPreviewCache()
        trimReminderIconCache()
        trimVnArtworkCache()
        BiliPictures.trimMemory()
        trimComicCoverCache()
        Emblems.trimMemory()
        CardArt.trimAll()
        cataloguesStore.trimMemory()
        bookWordCounts.evictAll()
        wordInfoCache.evictAll()
        lookupKeyCache.evictAll()
        wordStatusCache.evictAll()
        knownWordsSearchCache.evictAll()
        viewModelScope.launch(Dispatchers.IO) {
            quietly { kiwiStore.unload() }
            quietly { comicOcrStore.unload() }
        }
    }

    /** Release resident native heaps (Kiwi CoNg, Comic OCR) when backgrounding or under moderate pressure. */
    internal fun unloadHeavyModels() {
        viewModelScope.launch(Dispatchers.IO) {
            quietly { kiwiStore.unload() }
            quietly { comicOcrStore.unload() }
        }
    }

    /** Lightweight book metadata array for Calendar, Day, Timeline, Explore, Goals, and Awards. */
    internal fun progressCatalog(code: String): JSONArray {
        val hour = trackerSettings.dayStartHour
        val finished = vocabulary.readBooks.filter { it.lang == code }.associate { b ->
            b.bookId to (b.finished ?: b.markedAt.takeIf { it > 0 }?.let { localReadingDayEpoch(hour, it) })
        }
        val styles = loadBookStyleRatings()
        val catalog = JSONArray()
        val visible = books.filter { it.language.dictCode == code }
        for (b in visible) {
            val s = shelfSummaries[b.id]
            val length = s?.totalCharacters?.toLong() ?: 0L
            catalog.put(JSONObject().put("id", b.id).put("title", b.title).put("author", b.author)
                .put("series", b.series).put("finished", finished[b.id])
                .put("read", (places[b.id]?.progress ?: 0) / 100.0)
                .put("style", styles[b.id]).put("length", length))
        }
        val visibleIds = visible.map { it.id }.toSet()
        for (id in finished.keys - visibleIds) {
            catalog.put(JSONObject().put("id", id).put("finished", finished[id]))
        }
        return catalog
    }

    /** Follows a session. Nothing here may disturb reading, so a failure waits for the next one. */
    internal fun checkAchievements(language: BookLanguage) {
        viewModelScope.launch {
            val say = try {
                withContext(Dispatchers.IO) {
                    history.drain()
                    progressRequest(JSONObject().put("op", "awards").put("lang", language.dictCode).put("announce", true)
                        .put("today", localReadingDayEpoch(trackerSettings.dayStartHour))
                        .put("catalog", progressCatalog(language.dictCode))
                        .put("tracker", trackerSettings.progressTracker()).put("clock", history.clock()), language.dictCode)
                }.optString("say")
            } catch (e: kotlinx.coroutines.CancellationException) { throw e }
            catch (e: Exception) { android.util.Log.w("Achievements", e); "" }
            if (say.isNotEmpty()) achievement = say
        }
    }

    suspend fun progressGoals(code: String, command: JSONObject): JSONObject = withContext(Dispatchers.IO) {
        history.drain()
        val hour = trackerSettings.dayStartHour
        val now = System.currentTimeMillis()
        val today = localReadingDayEpoch(hour, now)
        val catalog = progressCatalog(code)
        val input = JSONObject(command.toString()).put("op", "goals").put("today", today).put("lang", code)
            .put("clock", history.clock(now)).put("known", matcherInstance?.knownWordCount(code)?.toLong())
            .put("unavailable", history.problem != null).put("catalog", catalog)
        val result = progressRequest(input, code)
        if (result.optBoolean("changed") || input.optString("action", "list") !in listOf("list", "ack", "preview", "simulate")) {
            withContext(Dispatchers.Main) {
                lan.notifyLocalChange()
                dropbox.notifyLocalChange()
            }
        }
        result
    }

    suspend fun loadTodaySummaryForLang(
        langCode: String?,
        todayEpoch: Long,
        goalListening: Boolean,
    ): TodayReadingSummary = withContext(Dispatchers.IO) {
        stats.todaySummaryForLang(langCode, todayEpoch, goalListening)
    }

    fun readBooksWithLengths(): List<ReadBookRecord> = vocabulary.readBooks.map { b ->
        if (b.han > 0) b else b.copy(han = shelfSummaries[b.bookId]?.totalCharacters?.toLong() ?: 0L)
    }

    suspend fun loadCombinedDailyTotals(startEpoch: Long, endEpoch: Long): Map<Long, DailyReading> =
        withContext(Dispatchers.IO) { stats.combinedDailyTotals(startEpoch, endEpoch) }

    suspend fun loadBookTotals(bookId: String): BookReadingTotals =
        withContext(Dispatchers.IO) { stats.bookTotals(bookId) }

    suspend fun loadMergedBookSessions(bookId: String): List<MergedBookSessionRecord> =
        withContext(Dispatchers.IO) {
            val gapSecs = trackerSettings.sessionMergeGapMinutes.coerceIn(0, 120).toULong() * 60uL
            val raw = stats.bookSessions(bookId).map { rec ->
                val startSecs = (rec.startedMs / 1000L).coerceAtLeast(0L).toULong()
                val endSecs = (rec.endedMs / 1000L).coerceAtLeast(startSecs.toLong()).toULong()
                RawBookSessionRecord(
                    id = rec.id,
                    startSecs = startSecs,
                    endSecs = endSecs,
                    readSecs = rec.seconds.coerceAtLeast(0).toDouble(),
                    readChars = rec.chars.coerceAtLeast(0).toULong(),
                    listenSecs = rec.listenSeconds.coerceAtLeast(0).toDouble(),
                    listenChars = rec.listenChars.coerceAtLeast(0).toULong(),
                    audioSecs = rec.audioSeconds.coerceAtLeast(0.0),
                    audioChars = rec.audioChars.coerceAtLeast(0).toULong(),
                    pageTurns = rec.pageTurns.coerceAtLeast(0).toUInt(),
                    startProgress = rec.startProgress,
                    endProgress = rec.endProgress,
                )
            }
            statsMergeBookSessions(raw, gapSecs)
        }

    suspend fun loadDayEffectiveTotals(dayEpoch: Long, language: BookLanguage): Pair<Int, Int> =
        withContext(Dispatchers.IO) {
            stats.dayEffectiveTotalsForLang(dayEpoch, language.dictCode, trackerSettings.goalListening)
        }

    suspend fun loadLanguageTotals(language: BookLanguage): LanguageReadingTotals =
        withContext(Dispatchers.IO) {
            val ts = trackerSettings
            stats.languageTotals(language.dictCode, ts.speedAudio, localReadingDayEpoch(ts.dayStartHour))
        }

    var incoming by mutableStateOf<IncomingRead?>(null)
    var scratch by mutableStateOf<ImportedBook?>(null)
        private set
    var scratchPlace: ImportedPlace? = null
    var readAfterImport by mutableStateOf(false)
        private set

    fun discardScratch() {
        val book = scratch ?: return
        scratch = null
        scratchPlace = null
        closeCachedSession(book.id)
        book.directory.deleteRecursively()
    }

    fun readShared(text: String, title: String, language: ImportLanguage, save: Boolean) {
        runLibraryTask("Opening text…") {
            val temp = withContext(Dispatchers.IO) { storage.quickRead(text, title, language) }
            incoming = null
            if (save) {
                try {
                    acceptImport(withContext(Dispatchers.IO) { storage.saveText(temp) }, read = true)
                } finally {
                    temp.directory.deleteRecursively()
                }
            } else {
                discardScratch()
                scratch = temp
                readAfterImport = true
                addedBook = temp.id
            }
        }
    }

    fun saveScratch() {
        val book = scratch ?: return
        runLibraryTask("Saving text…") {
            acceptImport(withContext(Dispatchers.IO) { storage.saveText(book) }, read = true, source = book)
        }
    }

    fun viewDocument(uri: Uri) = runLibraryTask("Opening document…") {
        incoming = null
        if (withContext(Dispatchers.IO) { isComic(uri) }) {
            if (comics.enabled) addComics(listOf(uri), read = true) else error = comicsOff
            return@runLibraryTask
        }
        if (withContext(Dispatchers.IO) { resolver.bookName(uri) }?.let { it.endsWith(".apkg", true) || it.endsWith(".colpkg", true) } == true) {
            if (review.enabled) review.bringer.take(uri) else error = "This file has flashcards. Turn on Review in Settings to import it."
            return@runLibraryTask
        }
        pendingImport = withContext(Dispatchers.IO) {
            val name = resolver.bookName(uri)
            if (name?.endsWith(".hbook", true) != true && uri.lastPathSegment?.endsWith(".hbook", true) != true) {
                resolver.describeBook(uri, name).withComic()
            } else {
                val bundle = File.createTempFile("incoming-", ".hbook", appContext.cacheDir)
                try {
                    val stream = resolver.openInputStream(uri) ?: throw IOException("Could not read the audio package.")
                    stream.use { input -> bundle.outputStream().use { input.copyTo(it) } }
                    val info = audioStore.inspectPackage(bundle)
                    val format = ImportFormat.entries.firstOrNull { info.filename.endsWith(".${it.extension}", true) }
                        ?: throw IOException("Unsupported book in the audio package.")
                    PendingImport(uri, info.filename, format, bundle)
                } catch (e: Exception) {
                    bundle.delete()
                    throw e
                }
            }
        }
    }

    fun select(uri: Uri) = runLibraryTask("Opening document…") {
        pendingImport = withContext(Dispatchers.IO) { resolver.describeBook(uri).withComic() }
    }

    /** Multi-file import: single file opens the import options sheet; multiple files import sequentially. */
    fun importMultiple(uris: List<Uri>) {
        if (uris.isEmpty()) return
        viewModelScope.launch {
            val (found, books) = withContext(Dispatchers.IO) { uris.partition(::isComic) }
            if (found.isEmpty()) importBooks(books)
            else if (!comics.enabled) {
                error = comicsOff
                importBooks(books)
            }
            else if (working == null) {
                pendingBooks = books
                runLibraryTask("Adding comics…") { addComics(found, read = books.isEmpty()) }
            }
        }
    }

    private val comicsOff get() = "Comics are experimental. Turn them on in Settings > Comics."

    /** From the Comics tab, which goes on showing the shelf. */
    fun addComicFiles(uris: List<Uri>) {
        if (uris.isNotEmpty()) runLibraryTask("Adding comics…") { addComics(uris, read = false) }
    }

    fun addComicFolder(tree: Uri) = runLibraryTask("Looking for comics…") {
        val (added, failed) = withContext(Dispatchers.IO) {
            comicStore.addFolder(tree) { n, of -> viewModelScope.launch { if (working != null) working = "Adding comic $n of $of…" } }
        }
        if (comics.keepCopies) withContext(Dispatchers.IO) {
            added.map { it.comic }.filter { !it.copied }.forEachIndexed { n, comic ->
                viewModelScope.launch { if (working != null) working = "Copying comic ${n + 1} of ${added.size}…" }
                comicStore.keepCopy(comic)
            }
        }
        comicsAdded(added.map { it.comic }, failed, read = false)
    }

    private fun isComic(uri: Uri) = resolver.bookName(uri)?.let(::isComicName) == true

    private fun PendingImport.withComic() =
        if (comics.enabled && format == ImportFormat.EPUB && comicStore.isComicEpub(uri)) copy(comic = true) else this

    private fun importBooks(uris: List<Uri>) {
        if (uris.size == 1) {
            select(uris.first())
            return
        }
        runLibraryTask("Importing ${uris.size} books…") {
            val imported = mutableListOf<ImportedBook>()
            val failed = mutableListOf<String>()
            uris.forEachIndexed { idx, uri ->
                working = "Importing book ${idx + 1} of ${uris.size}…"
                val result = withContext(Dispatchers.IO) {
                    runCatching {
                        val pick = resolver.describeBook(uri)
                        val b = storage.add(pick, ImportOptions())
                        tombstonesStore.recordBookAddedManual(b.id)
                        b
                    }
                }
                result.fold(
                    onSuccess = { book ->
                        imported += book
                        if (books.none { it.id == book.id }) books = books + book
                    },
                    onFailure = { err ->
                        val name = runCatching { resolver.describeBook(uri).filename }.getOrNull() ?: "book ${idx + 1}"
                        failed += "$name (${bookError(err as? Exception ?: Exception(err))})"
                    },
                )
            }
            imported.lastOrNull()?.let { addedBook = it.id }
            if (imported.isNotEmpty()) {
                maybePromptNewLanguages(imported.map { it.language })
                viewModelScope.launch(Dispatchers.IO) {
                    imported.forEach { registerDuChineseBookIfNeeded(it) }
                }
                viewModelScope.launch {
                    imported.forEach { ensureBookProfile(it) }
                }
            }
            if (failed.isNotEmpty()) {
                error = "Imported ${imported.size} of ${uris.size}. Failed: ${failed.take(3).joinToString("; ")}"
            }
        }
    }

    /** Books picked together with comics; their import starts when the comics are done. */
    private var pendingBooks: List<Uri> = emptyList()

    /** The next comic that can only be added as a copy. */
    var comicToCopy by mutableStateOf<ComicToCopy?>(null)
        private set
    private val comicsToCopy = ArrayDeque<ComicToCopy>()

    /** What happened to the comics added last, to show once. */
    var comicNotice by mutableStateOf<String?>(null)

    /** The comic added last, to open once. */
    var addedComic by mutableStateOf<String?>(null)

    /** Several were added: the shelf is shown once. */
    var showComics by mutableStateOf(false)

    /** [read] opens a single one. */
    private suspend fun addComics(uris: List<Uri>, read: Boolean) {
        val added = mutableListOf<ComicEntry>()
        val failed = mutableListOf<String>()
        uris.forEachIndexed { n, uri ->
            if (uris.size > 1) working = "Adding comic ${n + 1} of ${uris.size}…"
            withContext(Dispatchers.IO) {
                runCatching {
                    val comic = comicStore.add(uri)?.comic
                    if (comic == null) comicsToCopy += comicStore.needsCopy(uri).copy(read = read && uris.size == 1)
                    else {
                        if (comics.keepCopies && !comic.copied) comicStore.keepCopy(comic)
                        added += comic
                    }
                }
            }.onFailure { failed += "${resolver.bookName(uri)}: ${bookError(it as? Exception ?: Exception(it))}" }
        }
        comicsAdded(added, failed, read)
        if (comicToCopy == null) comicToCopy = comicsToCopy.removeFirstOrNull()
    }

    private fun comicsAdded(added: List<ComicEntry>, failed: List<String>, read: Boolean) {
        comicNotice = when (added.size) {
            0 -> null
            1 -> "Added “${added.single().title}” to Comics."
            else -> "Added ${added.size} comics."
        }
        if (added.size == 1 && read) addedComic = added.single().id
        else if (added.isNotEmpty()) showComics = true
        if (failed.isNotEmpty()) {
            val more = if (failed.size > 5) "\nand ${failed.size - 5} more" else ""
            error = failed.take(5).joinToString("\n") + more
        }
        comics.reload()
    }

    /** The user's answer to [comicToCopy]. */
    fun answerComicCopy(copy: Boolean) {
        val comic = comicToCopy ?: return
        if (copy && working != null) return
        comicToCopy = null
        if (!copy) {
            comicToCopy = comicsToCopy.removeFirstOrNull()
            return
        }
        runLibraryTask("Copying ${comic.name}…") {
            try {
                val added = withContext(Dispatchers.IO) { comicStore.addCopy(comic) }.comic
                comicsAdded(listOf(added), emptyList(), comic.read)
            } finally {
                comicToCopy = comicsToCopy.removeFirstOrNull()
            }
        }
    }

    /** An EPUB made of pictures, added as a comic instead of a book. */
    fun importAsComic() {
        val pending = pendingImport ?: return
        cancelImport()
        runLibraryTask("Adding comic…") { addComics(listOf(pending.uri), read = true) }
    }

    fun cancelImport() {
        pendingImport?.bundle?.delete()
        pendingImport = null
    }

    fun dismissError() {
        error = null
    }

    fun consumeAddedBook() {
        readAfterImport = false
        addedBook = null
    }

    fun add(options: ImportOptions) {
        val pick = pendingImport ?: return
        pendingImport = null
        runLibraryTask("Importing book…") {
            try {
                val book = withContext(Dispatchers.IO) {
                    val bundle = pick.bundle
                    if (bundle == null) storage.add(pick, options) else {
                        val id = audioStore.inspectPackage(bundle).bookId
                        books.firstOrNull { it.id == id } ?: storage.addBundle(pick, options, id)
                    }
                }
                acceptImport(book, bundle = pick.bundle)
            } finally {
                if (pendingImportConflict?.bundle != pick.bundle) pick.bundle?.delete()
            }
        }
    }

    private suspend fun acceptImport(
        book: ImportedBook, read: Boolean = false, source: ImportedBook? = null, bundle: File? = null,
    ) {
        val existing = books.firstOrNull { it.id == book.id }
        if (existing == null) {
            val title = normalizeTitleForConflict(book.title)
            // The user may have renamed the one that is here.
            val conflict = books.firstOrNull { b -> listOfNotNull(b.title, b.fileTitle).any { normalizeTitleForConflict(it) == title } }
            if (conflict != null) {
                pendingImportConflict = PendingImportConflict(book, conflict, read, source, bundle)
                return
            }
        }
        finishImport(existing ?: book, read, source, bundle)
    }

    private suspend fun finishImport(book: ImportedBook, read: Boolean, source: ImportedBook?, bundle: File?) {
        val new = books.none { it.id == book.id }
        withContext(Dispatchers.IO) { tombstonesStore.recordBookAddedManual(book.id) }
        if (new) {
            books = books + book
            if (!read) maybePromptNewLanguages(listOf(book.language))
            viewModelScope.launch(Dispatchers.IO) { registerDuChineseBookIfNeeded(book) }
            viewModelScope.launch { ensureBookProfile(book) }
        }
        if (bundle != null) {
            try {
                withContext(Dispatchers.IO) {
                    val result = audioStore.importPackage(bundle, book.document)
                    result.extractedBookPath?.let { File(it).parentFile?.deleteRecursively() }
                }
                audioVersion++
            } finally {
                bundle.delete()
            }
        }
        if (source != null) {
            val saved = ReaderSavedItems.readBookSavedItems(appContext, source.positionKey)
            ReaderSavedItems.mergeBookSavedItems(appContext, book.positionKey, saved)
            if (new) scratchPlace?.let { savePosition(book, it.position, it.progress, it.openedAt, true) }
        }
        readAfterImport = read
        addedBook = book.id
    }

    fun resolveImportConflictKeepBoth() {
        val conflict = pendingImportConflict ?: return
        pendingImportConflict = null
        runLibraryTask("Importing book…") {
            finishImport(conflict.incomingBook, conflict.read, conflict.source, conflict.bundle)
        }
    }

    fun resolveImportConflictSkip() {
        val conflict = pendingImportConflict ?: return
        pendingImportConflict = null
        viewModelScope.launch(Dispatchers.IO) {
            conflict.bundle?.delete()
            storage.delete(conflict.incomingBook)
        }
    }

    /** Automatically detects and fills series & volume numbers for books without a series set. */
    suspend fun autoDetectMissingSeries(): Int {
        val current = books
        val updatedList = withContext(Dispatchers.IO) {
            var count = 0
            val next = current.map { book ->
                // Without one because the user wants it so.
                if (book.series.isNotBlank() || getBookMetaTs("series", book.id) > 0L) return@map book
                val detected = detectSeriesFromTitle(book.title) ?: return@map book
                count++
                storage.updateShelf(book, series = detected.series, seriesIndexTenths = detected.indexTenths)
            }
            next to count
        }
        if (updatedList.second > 0) {
            books = updatedList.first
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
        return updatedList.second
    }

    fun update(book: ImportedBook, options: ImportOptions) {
        if (book.options == options) return
        touchBookMetaTs("options", book.id)
        runLibraryTask("Updating reading options…") {
            withContext(Dispatchers.IO) { applyOptions(book.id, options, getBookMetaTs("options", book.id)) }
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    fun deleteBook(book: ImportedBook, deleteAllDevices: Boolean = isSyncActive) {
        deleteBooksWithUndo(listOf(book), deleteAllDevices)
    }

    /** Soft-removes books immediately and commits disk deletion after 8 s unless undone (desktop parity). */
    fun deleteBooksWithUndo(targets: List<ImportedBook>, deleteAllDevices: Boolean = isSyncActive) {
        val unique = targets.distinctBy { it.id }
        if (unique.isEmpty()) return
        // Commit any previous pending delete first.
        finalizePendingDeleteNow()
        val ids = unique.mapTo(HashSet()) { it.id }
        val removedBooks = books.filter { it.id in ids }
        if (removedBooks.isEmpty()) return
        val removedPlaces = places.filterKeys { it in ids }
        val removedSummaries = shelfSummaries.filterKeys { it in ids }
        books = books.filterNot { it.id in ids }
        places = places - ids
        shelfSummaries = shelfSummaries - ids
        pendingDeleteUndo = PendingBookDelete(
            books = removedBooks,
            places = removedPlaces,
            summaries = removedSummaries,
            deleteAllDevices = deleteAllDevices && isSyncActive,
        )
        pendingDeleteJob?.cancel()
        pendingDeleteJob = viewModelScope.launch {
            kotlinx.coroutines.delay(8_000L)
            finalizePendingDeleteNow()
        }
    }

    fun undoDeleteBooks() {
        val pending = pendingDeleteUndo ?: return
        pendingDeleteJob?.cancel()
        pendingDeleteJob = null
        pendingDeleteUndo = null
        val existingIds = books.mapTo(HashSet()) { it.id }
        val restored = pending.books.filterNot { it.id in existingIds }
        if (restored.isNotEmpty()) {
            books = (books + restored).sortedBy { it.title }
        }
        places = places + pending.places
        shelfSummaries = shelfSummaries + pending.summaries
    }

    fun finalizePendingDeleteNow() {
        val pending = pendingDeleteUndo ?: return
        pendingDeleteJob?.cancel()
        pendingDeleteJob = null
        pendingDeleteUndo = null
        viewModelScope.launch {
            commitDeleteBooksOnDisk(pending.books, pending.deleteAllDevices)
        }
    }

    private suspend fun commitDeleteBooksOnDisk(targets: List<ImportedBook>, deleteAllDevices: Boolean) {
        val syncActiveNow = isSyncActive
        val nowMs = System.currentTimeMillis()
        withContext(Dispatchers.IO) {
            for (book in targets) {
                synchronized(sessionLock) {
                    if (cachedSessionKey == book.positionKey) {
                        quietly { cachedSession?.reader?.close() }
                        cachedSession = null
                        cachedSessionKey = null
                    }
                }
                if (deleteAllDevices) {
                    tombstonesStore.recordBookDeletedAll(book.id, nowMs)
                } else if (syncActiveNow) {
                    tombstonesStore.recordBookDeletedLocal(book.id)
                }
                storage.delete(book)
                forgetEdits(book.id)
                audioStore.clearBookAudio(book.id)
                deleteSyncedAnalysis(book.id)
                analysisCacheDir.listFiles()?.filter { it.name.startsWith("${book.id}_") }?.forEach { it.delete() }
                libraryMetaStore.removeBookValues(book.id)
            }
        }
        customColumns = withContext(Dispatchers.IO) { libraryMetaStore.loadCustomColumns() }
        if (deleteAllDevices) {
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    /**
     * Merge incoming cross-device tombstones and apply book deletions, book/global reading-stats
     * resets, and saved-item deletions locally.
     */
    suspend fun applyRemoteTombstones(
        incoming: LanSyncTombstones,
        /** What is synced with the device the marks came from; null leaves fonts and other files alone. */
        prefs: LanPeerSyncPrefs? = null,
    ): RemoteTombstoneOutcome {
        val mergeRes = withContext(Dispatchers.IO) { tombstonesStore.mergeRemote(incoming) }
        val prev = mergeRes.previous
        val merged = mergeRes.merged
        val currentBooks = withContext(Dispatchers.Main) { books }
        val currentPlaces = withContext(Dispatchers.Main) { places }
        val booksById = currentBooks.associateBy { it.id }

        var statsChanged = false
        val clearedPlaceIds = linkedSetOf<String>()
        var savedPruned = 0
        val deletedBooks = mutableListOf<ImportedBook>()

        withContext(Dispatchers.IO) {
            // 1. Apply global reading-stats reset watermark & single-session discard tombstones.
            if (merged.synced.statsResetAt > prev.synced.statsResetAt) {
                statsChanged = stats.pruneAllSessionsBefore(merged.synced.statsResetAt) || statsChanged
            }
            if (merged.synced.deletedSessions.isNotEmpty()) {
                statsChanged = stats.deleteSessionsExact(merged.synced.deletedSessions.keys) || statsChanged
            }
            // 2. Apply per-book reading data resets (prune sessions + clear older reading place).
            for ((bookId, resetTs) in merged.synced.bookResets) {
                val prevTs = prev.synced.bookResets[bookId] ?: 0L
                if (resetTs > prevTs) {
                    statsChanged = stats.pruneBookSessionsBefore(bookId, resetTs) || statsChanged
                    val book = booksById[bookId]
                    val localPlace = currentPlace(bookId)
                    if (book != null && localPlace != null && localPlace.openedAt <= resetTs) {
                        storage.clearPlace(book, commit = true)
                        clearedPlaceIds.add(bookId)
                    }
                }
            }
            // 2b. Apply cleared-audio tombstones (both wildcard "*" and per-file relPath).
            for ((bookId, files) in merged.synced.deletedAudio) {
                val wildTs = files["*"] ?: 0L
                val localAudio = audioStore.collectBookAudioFiles(bookId)
                if (localAudio.isEmpty()) continue
                if (wildTs > 0L) {
                    val newestMtime = localAudio.values.maxOfOrNull { it.lastModified() } ?: 0L
                    if (wildTs > newestMtime) {
                        audioStore.clearBookAudio(bookId)
                        continue
                    }
                }
                for ((rel, file) in localAudio) {
                    val delTs = maxOf(wildTs, files[rel] ?: 0L)
                    if (delTs > 0L && delTs > file.lastModified()) {
                        quietly { file.delete() }
                    }
                }
            }
            // Replaced books are moved in [followReplacements].
            val pendingDeletes = pendingDeleteBookIds()
            // 3. Apply saved-item deletion tombstones.
            for ((bookId, delMap) in merged.synced.deletedSavedItems) {
                if (delMap.isEmpty()) continue
                val key = booksById[bookId]?.positionKey ?: bookId
                if (ReaderSavedItems.pruneDeletedBookSavedItems(appContext, key, delMap)) {
                    savedPruned++
                }
            }
            // 4. Delete local books superseded by a global deletion tombstone (never during 8s undo).
            for (book in currentBooks) {
                if (book.id in pendingDeletes) continue
                if (merged.shouldDeleteLocalBook(book.id)) {
                    synchronized(sessionLock) {
                        if (cachedSessionKey == book.positionKey) {
                            quietly { cachedSession?.reader?.close() }
                            cachedSession = null
                            cachedSessionKey = null
                        }
                    }
                    storage.delete(book)
                    forgetEdits(book.id)
                    audioStore.clearBookAudio(book.id)
                    deleteSyncedAnalysis(book.id)
                    analysisCacheDir.listFiles()?.filter { it.name.startsWith("${book.id}_") }?.forEach { it.delete() }
                    libraryMetaStore.removeBookValues(book.id)
                    deletedBooks.add(book)
                }
            }
        }

        if (statsChanged || clearedPlaceIds.isNotEmpty() || deletedBooks.isNotEmpty()) {
            val ts = trackerSettings
            val todayEpoch = localReadingDayEpoch(ts.dayStartHour)
            val (updatedToday, updatedAllTime, updatedSecs, updatedCols) = withContext(Dispatchers.IO) {
                Quad(
                    stats.todaySummary(todayEpoch, ts.goalListening),
                    stats.allTimeTotals(),
                    stats.allBookSeconds(),
                    libraryMetaStore.loadCustomColumns(),
                )
            }
            if (statsChanged) refreshMeasuredSpeedsAsync(ts)
            val delIds = deletedBooks.mapTo(hashSetOf()) { it.id }
            withContext(Dispatchers.Main) {
                if (delIds.isNotEmpty()) {
                    books = books.filterNot { it.id in delIds }
                    shelfSummaries = shelfSummaries - delIds
                }
                val removePlaceIds = delIds + clearedPlaceIds
                if (removePlaceIds.isNotEmpty()) {
                    places = places - removePlaceIds
                }
                if (statsChanged) {
                history.reconcile()
                    todayStats = updatedToday
                    allTimeTotals = updatedAllTime
                    bookSeconds = updatedSecs
                    statsVersion++
                }
                if (delIds.isNotEmpty()) {
                    customColumns = updatedCols
                }
            }
        }
        followReplacements()
        // Read marks taken away on another device (also of books no longer in the library).
        pruneUnmarkedReadBooks(merged.synced)
        // Fonts, backgrounds, the goal sound and dictionaries deleted on all devices.
        if (prefs != null && merged.synced.deletedAssets.isNotEmpty()) {
            val dictionaryGone = withContext(Dispatchers.IO) {
                SyncFiles(appContext).applyMarks(dictStore.openEngine(), prefs)
            }
            if (dictionaryGone) reloadDictionariesFromDisk()
        }
        return RemoteTombstoneOutcome(
            tombstones = merged,
            booksDeleted = deletedBooks.size,
            placesReset = clearedPlaceIds.size,
            savedPruned = savedPruned,
        )
    }

    private val scriptStore by lazy { ReaderScriptStore(getApplication()) }

    /** This book's 简/繁 switch for sync. */
    fun scriptMark(id: String): ScriptMark? = scriptStore.mark(id)

    suspend fun applyShelf(id: String, meta: LanShelfMeta): Boolean {
        val book = withContext(Dispatchers.Main) { books.firstOrNull { it.id == id } } ?: return false
        // The reader follows it the next time the book opens.
        meta.script?.let { scriptStore.merge(id, it) }
        // Never uncheck book.read from stale meta.read == false (unmarking goes strictly via unmarkedRead tombstones).
        val read = if (meta.read == true && !book.read) {
            val unmarked = withContext(Dispatchers.IO) { tombstonesStore.load().synced.unmarkedRead }
            if (id in unmarked) null else true
        } else {
            null
        }
        val localTitleAt = getBookMetaTs("title", id)
        val applyTitle = when {
            meta.title.isNullOrBlank() -> null
            meta.titleAt > localTitleAt -> {
                touchBookMetaTs("title", id, meta.titleAt)
                meta.title
            }
            localTitleAt == 0L && book.title.isBlank() -> meta.title
            else -> null
        }
        val localAuthorAt = getBookMetaTs("author", id)
        val applyAuthor = meta.author?.takeIf { meta.authorAt > localAuthorAt }
        if (applyAuthor != null) touchBookMetaTs("author", id, meta.authorAt)
        val newCover = meta.cover != null && withContext(Dispatchers.IO) {
            runCatching { covers.merge(id, meta.cover) }.getOrDefault(false)
        }
        if (newCover) makeCovers()
        val localSeriesAt = getBookMetaTs("series", id)
        val (applySeries, applySeriesIdx) = when {
            meta.seriesCleared && meta.seriesAt > localSeriesAt -> {
                touchBookMetaTs("series", id, meta.seriesAt)
                "" to null
            }
            !meta.series.isNullOrBlank() && (meta.seriesAt > localSeriesAt || (localSeriesAt == 0L && book.series.isBlank())) -> {
                if (meta.seriesAt > 0L) touchBookMetaTs("series", id, meta.seriesAt)
                meta.series to meta.seriesIndexTenths
            }
            applyTitle != null && isSeriesFromTitle(book) ->
                detectSeriesFromTitle(applyTitle).let { it?.series.orEmpty() to it?.indexTenths }
            else -> null to null
        }
        if (applyTitle == null && applySeries == null && read == null && applyAuthor == null) return true
        val updated = storage.updateShelf(book, applyTitle, applySeries, applySeriesIdx, read, applyAuthor)
        withContext(Dispatchers.Main) {
            books = books.map { if (it.id == id) updated else it }
        }
        return true
    }

    internal suspend fun backupProfileJson(): String {
        val prefs = LanPeerSyncPrefs(columnLayout = true, shortcuts = true, appAppearance = true, mascotSound = true)
        val offers = JSONArray()
        for (book in books) {
            val place = withContext(Dispatchers.IO) { storage.place(book)?.portable }
            offers.put(LanOffer(book.id, book.title, book.filename, book.format, book.document.length(), place,
                book.options, shelfMeta(book),
                exportSavedItems(book), addedAt = tombstonesStore.load().addedAt(book.id), optionsUpdatedAt = getBookMetaTs("options", book.id)).json())
        }
        return JSONObject().put("settings", exportPortableSettings(prefs.settingsChoice(), false).json())
            .put("books", offers).put("sessions", JSONArray(exportSyncSessions(MaxSyncSessions).map { it.json() }))
            .put("tombstones", tombstonesStore.load().synced.json()).toString()
    }

    internal suspend fun mergeBackupProfile(directory: File, replace: Boolean = false) {
        val profile = withContext(Dispatchers.IO) { JSONObject(File(directory, "profile.json").readText()) }
        withContext(Dispatchers.IO) {
            for (name in listOf("fonts", "vn-backgrounds", "dictionaries", "audio", "review-media", "covers")) {
                val source = File(directory, name)
                val target = File(appContext.filesDir, if (name == "covers") CoverPictures else name)
                source.walkTopDown().filter { it.isFile }.forEach { file ->
                    val output = File(target, file.relativeTo(source).path)
                    if (!output.exists()) {
                        output.parentFile?.mkdirs()
                        require(output.canonicalFile.toPath().startsWith(target.canonicalFile.toPath())) { "Asset destination leaves the profile." }
                        file.copyTo(output, overwrite = false)
                    }
                }
            }
        }
        val offers = JSONObject().put("offers", profile.getJSONArray("books")).offers()
        for (offer in offers) {
            val file = File(directory, "books/${offer.id}/${offer.filename}")
            if (file.isFile) withContext(Dispatchers.IO) { storage.addFile(file, offer.filename, offer.id) }
        }
        books = withContext(Dispatchers.IO) { storage.readBooks() }
        for (book in books) {
            val analysis = File(directory, "analysis/${book.id}.zst")
            if (analysis.isFile) quietly { importSyncedAnalysisBytes(book.id, withContext(Dispatchers.IO) { analysis.readBytes() }) }
        }
        applyRemoteTombstones(profile.getJSONObject("tombstones").readSyncTombstones())
        val prefs = LanPeerSyncPrefs(columnLayout = true, shortcuts = true, appAppearance = true, mascotSound = true)
        val problems = mutableListOf<String>()
        applyPortableSettings(profile.getJSONObject("settings").readPortableSettings(), prefs.settingsChoice(), problems = problems)
        if (problems.isNotEmpty()) throw IOException(problems.joinToString("\n"))
        mergeSyncSessions(profile.getJSONArray("sessions").readSyncSessions())
        for (offer in offers) {
            offer.options?.let { applyOptions(offer.id, it, offer.optionsUpdatedAt) }
            offer.shelf?.let { applyShelf(offer.id, it) }
            offer.savedItems?.let { mergeSavedItems(offer.id, it) }
            val book = books.firstOrNull { it.id == offer.id }
            if (book != null && offer.place != null) receivePlace(offer, withContext(Dispatchers.IO) { storage.place(book) })
        }
        withContext(Dispatchers.IO) { history.readBackup(File(directory, ProgressBackup), replace) }
        withContext(Dispatchers.IO) { comicStore.readBackup(directory, replace) }
        val reviewFile = File(directory, "review.db.zst")
        if (reviewFile.isFile) {
            withContext(Dispatchers.IO) {
                io.github.caocaochan.hanstat.readerbridge.reviewBackupRestore(
                    appContext.filesDir.path,
                    reviewFile.path,
                    replace,
                )
            }
        } else if (replace) {
            withContext(Dispatchers.IO) {
                io.github.caocaochan.hanstat.readerbridge.reviewDeleteAll(appContext.filesDir.path)
            }
        }
        makeCovers()
        comics.reload()
        review.onSynced()
        history.reconcile()
        history.invalidateGoals()
        savedWordsVersion++
        vocabVersion++
        statsVersion++
    }

    internal fun notifySavedWordsChanged() {
        savedWordsVersion++
    }

    internal fun savedWordLookupCount(word: String, language: BookLanguage): Int =
        stats.lookupOf(lookupKey(word, language))?.count ?: 0

    internal suspend fun replaceBackupProfile(directory: File, manifest: JSONObject): String {
        val ts = System.currentTimeMillis() / 1000L
        val backupsDir = File(appContext.filesDir, "backups")
        val rollbackName = "pre-replace-$ts.yedubak"
        val rollbackFile = File(backupsDir, rollbackName)

        // 1. Always create a verified automatic rollback backup before touching local state.
        val portableCurrent = io.github.caocaochan.hanstat.readerbridge.backupProfileJson(backupProfileJson())
        val currentBooks = books.toList()
        val filesArr = manifest.optJSONArray("files") ?: JSONArray()
        val scopesPresent = mutableSetOf<String>()
        for (i in 0 until filesArr.length()) {
            scopesPresent.add(filesArr.getJSONObject(i).optString("scope"))
        }
        withContext(Dispatchers.IO) {
            backupsDir.mkdirs()
            val temp = java.nio.file.Files.createTempDirectory(appContext.cacheDir.toPath(), "backup-rollback-").toFile()
            try {
                val sources = JSONArray()
                fun add(path: String, kind: String, source: File) {
                    sources.put(JSONObject().put("path", path).put("scope", kind).put("source", source.path))
                }
                fun collect(dir: File, prefix: String, kind: String) {
                    dir.listFiles().orEmpty().sortedBy { it.name }.forEach { f ->
                        if (java.nio.file.Files.isSymbolicLink(f.toPath())) return@forEach
                        if (f.isDirectory) collect(f, "$prefix/${f.name}", kind)
                        else if (f.isFile) add("$prefix/${f.name}", kind, f)
                    }
                }
                val profileFile = File(temp, "profile.json").apply { writeText(portableCurrent) }
                add("profile.json", "profile", profileFile)
                add(ProgressBackup, "profile", File(temp, ProgressBackup).also(history::writeBackup))
                collect(File(appContext.filesDir, CoverPictures), "covers", "profile")
                comicStore.writeBackup(temp)?.let { add(it.name, "profile", it) }
                val rollbackReview = File(temp, "review.db.zst")
                if (io.github.caocaochan.hanstat.readerbridge.reviewBackupExport(appContext.filesDir.path, rollbackReview.path)) {
                    add("review.db.zst", "profile", rollbackReview)
                }
                currentBooks.forEach { if (it.document.isFile) add("books/${it.id}/${it.filename}", "books", it.document) }
                if ("fonts_and_backgrounds" in scopesPresent) {
                    collect(File(appContext.filesDir, "fonts"), "fonts", "fonts_and_backgrounds")
                    collect(File(appContext.filesDir, "vn-backgrounds"), "vn-backgrounds", "fonts_and_backgrounds")
                }
                if ("audio" in scopesPresent) collect(File(appContext.filesDir, "audio"), "audio", "audio")
                if ("dictionaries" in scopesPresent) collect(File(appContext.filesDir, "dictionaries"), "dictionaries", "dictionaries")
                if ("review_media" in scopesPresent) collect(File(appContext.filesDir, "review-media"), "review-media", "review_media")
                io.github.caocaochan.hanstat.readerbridge.backupExport(rollbackFile.path, "android-rollback", sources.toString())
                require(rollbackFile.isFile && rollbackFile.length() > 0L) { "Could not create rollback backup." }
            } finally {
                temp.deleteRecursively()
            }
        }

        // 2. Close active Review handles before replacing asset directories & DB files on disk.
        review.closeForReplace()
        // Replace asset directories present in the backup (moving existing dirs to rollback siblings first).
        val rollbackAssetsDir = File(backupsDir, "pre-replace-assets-$ts")
        withContext(Dispatchers.IO) {
            for (name in listOf("fonts", "vn-backgrounds", "dictionaries", "audio", "review-media")) {
                val source = File(directory, name)
                if (!source.isDirectory) continue
                val target = File(appContext.filesDir, name)
                val backupDir = File(rollbackAssetsDir, name)
                if (target.exists()) {
                    rollbackAssetsDir.mkdirs()
                    if (!target.renameTo(backupDir)) {
                        target.copyRecursively(backupDir, overwrite = true)
                        target.deleteRecursively()
                    }
                }
                try {
                    source.copyRecursively(target, overwrite = true)
                } catch (e: Exception) {
                    target.deleteRecursively()
                    if (backupDir.exists()) backupDir.renameTo(target)
                    throw e
                }
            }
        }

        // 3. Clear local portable profile state (never touching sign-in tokens or API keys).
        val incomingProfile = withContext(Dispatchers.IO) { JSONObject(File(directory, "profile.json").readText()) }
        val incomingOffers = JSONObject().put("offers", incomingProfile.getJSONArray("books")).offers()
        val keepBookIds = incomingOffers.map { it.id }.toSet()
        withContext(Dispatchers.IO) {
            for (existing in books) {
                if (existing.id !in keepBookIds) {
                    closeCachedSession(existing.id)
                    existing.directory.deleteRecursively()
                } else {
                    // Names the user gave here give way to the backup's.
                    val title = existing.fileTitle ?: existing.title
                    val series = detectSeriesFromTitle(title)
                    storage.updateShelf(
                        existing, title = title, author = existing.fileAuthor ?: existing.author,
                        series = series?.series.orEmpty(), seriesIndexTenths = series?.indexTenths, coverAt = 0L,
                    )
                }
            }
            bookMetaTs.edit(commit = true) { clear() }
            covers.clear()
            savedWordsStore.clearAll()
            stats.resetForReplace()
            // The old profile's goals, finished dates and hidden books would mix with the new one's.
            trackerStore.save(trackerStore.load().copy(goalHistory = emptyList()))
            for (name in listOf("book_finished_dates", "hidden_recent_marks")) {
                appContext.getSharedPreferences(name, Context.MODE_PRIVATE).edit().clear().commit()
            }
            bookStarts.clear()
            homePrefs.edit().remove("hidden_recent").commit()
            history.reconcile()
            vocabStore.clearAll()
            tombstonesStore.clear()
            ReaderPresetStore(appContext).clearAll()
        }
        // A backup from before languages had their own decks: take its one choice and divide that.
        val theirAnki = incomingProfile.optJSONObject("settings")?.optJSONObject("anki_config")
        if (theirAnki != null && !theirAnki.has("sources")) {
            val undivided = anki.config.copy(sources = null)
            withContext(Dispatchers.IO) { ankiStore.saveConfig(undivided) }
            anki = anki.copy(config = undivided)
        }
        withContext(Dispatchers.Main) {
            trackerSettings = trackerSettings.copy(goalHistory = emptyList())
            hiddenRecentIds = emptySet()
        }

        // 4. Populate from verified backup.
        mergeBackupProfile(directory, replace = true)
        return "backups/$rollbackName"
    }

    /** What can't be read here is told in [problems], and the rest is synced. Without a list, it is an error. */
    fun exportPortableSettings(
        choice: LanSettingsChoice,
        appDark: Boolean,
        problems: MutableList<String>? = null,
    ): LanPortableSettings {
        val current = defaults.get()
        val direction = if (choice.direction) {
            LanDirectionSettings(current.layout.vertical, current.layout.spread, current.layout.continuousScroll)
        } else null
        val typography = if (choice.typography) {
            val marginsHundredths = ((current.layout.effectiveMarginH / 20f) * 100f).roundToInt().coerceIn(40, 250)
            LanTypographySettings(
                sansDefault = current.layout.font == ReaderFont.Sans,
                fontSize = current.layout.fontSize.coerceIn(ReaderTextSizes).roundToInt(),
                lineSpacingHundredths = (current.layout.effectiveLineSpacing * 100f).roundToInt(),
                paragraphSpacingHundredths = if (current.layout.bookDefaultParagraphSpacing) null
                else (current.layout.effectiveParagraphSpacing * 100f).roundToInt(),
                marginsHundredths = marginsHundredths,
            )
        } else null
        val theme = if (!BuildConfig.EREADER_BUILD && choice.theme) {
            val selected = if (current.theme == ReaderTheme.FollowApp) {
                val prefs = appContext.getSharedPreferences("reader", android.content.Context.MODE_PRIVATE)
                Appearance.saved(prefs.getString("app_appearance", null)).readerTheme(appDark)
            } else current.theme
            val builtIn = selected.colors
            if (builtIn != null) {
                LanThemeSettings(selected.id!!, selected.dark, builtIn.page.toHex(), builtIn.ink.toHex())
            } else {
                val paper = normalizeHex(current.paper, "#f6eee3")
                val ink = normalizeHex(current.ink, "#302723")
                val dark = hexIsDark(paper)
                LanThemeSettings(defaults.desktopThemeId() ?: "custom-android-sync", dark, paper, ink)
            }
        } else null
        val dictionaries = if (choice.dictOrder || choice.dictEnabled) problems.read("dict order") {
            val list = dictStore.list()
            if (list.isNotEmpty()) {
                val ordered = list.map { it.title }.take(MaxLanDictionaries).toMutableList()
                val enabled = list.filter { it.enabled }.map { it.title }.take(MaxLanDictionaries).toMutableList()
                dictRelay.giveDictionaries(ordered, enabled)
                LanDictionaryConfig(
                    orderedTitles = ordered.take(MaxLanDictionaries),
                    enabledTitles = enabled.take(MaxLanDictionaries),
                )
            } else null
        } else null
        val vocabCfg = if (choice.vocabulary) problems.read("vocabulary") {
            val v = vocabStore.load()
            val lookups = stats.allLookups().take(MaxLanLookups).map {
                LanLookup(it.word, it.lang == "ko", it.count, it.firstS, it.lastS, it.book, lang = it.lang)
            }
            vocabStore.toWireConfig(v, lookups, stats.lookupRemovedMap()).takeIf { it.any }
        } else null
        val trackerCfg = if (choice.tracker) problems.read("tracker") {
            val t = trackerSettings
            LanTrackerSettings(
                dailyGoalMinutes = t.dailyGoalMinutes,
                dailyGoalChars = t.dailyGoalChars,
                idleMinutes = t.idleMinutes.coerceIn(0, 60),
                dayStartHour = t.dayStartHour,
                weekStartDay = t.weekStartDay.coerceIn(0, 6),
                autoStart = t.autoStartTimer,
                goalListening = t.goalListening,
                speedAudio = t.speedAudio,
                sessionSummaryPopup = t.sessionSummaryPopup,
                sessionMergeGapMinutes = t.sessionMergeGapMinutes.coerceIn(0, 120),
                reminders = LanReminderSettings(
                    on = t.remindOn,
                    aloud = t.remindAloud,
                    cat = canonicalReminderCatId(t.remindCat),
                    eyesOn = t.remindEyesOn,
                    eyesMins = t.remindEyesMins.coerceIn(REMINDER_MIN_MINUTES, REMINDER_MAX_MINUTES),
                    postureOn = t.remindPostureOn,
                    postureMins = t.remindPostureMins.coerceIn(REMINDER_MIN_MINUTES, REMINDER_MAX_MINUTES),
                    waterOn = t.remindWaterOn,
                    waterMins = t.remindWaterMins.coerceIn(REMINDER_MIN_MINUTES, REMINDER_MAX_MINUTES),
                ),
            )
        } else null
        val customColsCfg = if (choice.customColumns) problems.read("custom columns") {
            libraryMetaStore.exportSyncedCustomColumns().takeIf { it.any }
        } else null
        val skipHapaxCfg = if (choice.skipHapax) problems.read("skip hapax") { libraryMetaStore.loadSkipHapax() } else null
        val ltCfg = if (choice.lastingtales) problems.read("lastingtales") { loadLastingTalesSync() } else null
        val syncTs = loadSyncSettingTimestamps()
        val studiedCfg = if (choice.studiedLanguages) problems.read("studied languages") {
            val curStudied = libraryMetaStore.loadStudiedLanguages()
            if (curStudied.isNotEmpty() || (syncTs["studied_languages"] ?: 0L) > 0L) curStudied else null
        } else null
        val form = localFormFactor()
        val layoutByForm = if (choice.direction || choice.typography) {
            val marginsHundredths = ((current.layout.effectiveMarginH / 20f) * 100f).roundToInt().coerceIn(40, 250)
            mapOf(
                form to LanFormFactorLayoutSettings(
                    fontSize = current.layout.fontSize.coerceIn(ReaderTextSizes).roundToInt(),
                    marginsHundredths = marginsHundredths,
                    spread = current.layout.spread,
                    lineSpacingHundredths = (current.layout.effectiveLineSpacing * 100f).roundToInt(),
                    paragraphSpacingHundredths = if (current.layout.bookDefaultParagraphSpacing) null
                    else (current.layout.effectiveParagraphSpacing * 100f).roundToInt(),
                    continuousScroll = current.layout.continuousScroll,
                    vertical = current.layout.vertical,
                    sansDefault = current.layout.font == ReaderFont.Sans,
                ),
            )
        } else emptyMap()
        val savedWordsJson = if (choice.savedWords) problems.read("saved words") { savedWordsStore.exportSyncJson() } else null
        val comicsJson = if (choice.comics) problems.read("comics") { comicStore.shelf.syncOut()?.let(::JSONObject) } else null
        val readingPlanJson = if (choice.readingPlan) problems.read("reading plan") {
            libraryMetaStore.exportReadingPlanSyncJson(syncTs["reading_plan"] ?: 0L, bookLanguages())
        } else null
        val analysisOverridesJson = if (choice.analysisOverrides) problems.read("analysis overrides") {
            libraryMetaStore.exportAnalysisOverridesSyncJson()
        } else null
        val hiddenRecentJson = if (choice.hiddenRecent) problems.read("hidden recent") {
            val marksPrefs = appContext.getSharedPreferences("hidden_recent_marks", Context.MODE_PRIVATE)
            val stored = runCatching { JSONObject(marksPrefs.getString("marks", "{}") ?: "{}") }.getOrDefault(JSONObject())
            val hr = hiddenRecentIds
            val nowMs = System.currentTimeMillis().coerceAtLeast(1L)
            val booksObj = JSONObject()
            for (bid in hr) {
                if (bid.length != 64) continue
                val prev = stored.optJSONObject(bid)
                val at = if (prev != null && prev.optBoolean("value", false)) {
                    prev.optLong("at", nowMs).coerceAtLeast(1L)
                } else {
                    nowMs
                }
                booksObj.put(bid, JSONObject().put("value", true).put("at", at))
            }
            val prevKeys = stored.keys()
            while (prevKeys.hasNext()) {
                val bid = prevKeys.next()
                if (bid.length != 64 || bid in hr) continue
                val prev = stored.optJSONObject(bid) ?: continue
                val at = if (prev.optBoolean("value", false)) nowMs else prev.optLong("at", nowMs).coerceAtLeast(1L)
                booksObj.put(bid, JSONObject().put("value", false).put("at", at))
            }
            marksPrefs.edit().putString("marks", booksObj.toString()).apply()
            if (booksObj.length() > 0) JSONObject().put("books", booksObj) else null
        } else null
        val popupSettingsJson = if (choice.popupSettings) problems.read("popup settings") {
            val p = popupSettings
            val installedDicts = dictStore.list()
            val idToTitle = installedDicts.associate { it.id to it.title }
            val installedKeys = installedDicts.mapTo(hashSetOf()) {
                io.github.caocaochan.hanstat.readerbridge.syncDictTitleKey(it.title)
            }
            val freqSortTitle = p.freqSortDictId?.let { idToTitle[it] }?.takeIf { it.isNotBlank() }
            val collapsedTitles = p.collapsedDictIds.mapNotNull { idToTitle[it] }.filter { it.isNotBlank() }.toMutableList()
            dictRelay.giveCollapsed(collapsedTitles, installedKeys)
            collapsedTitles.sort()
            JSONObject()
                .put("show_counts", p.showCounts)
                .put("show_lookups", p.showLookups)
                .put("show_levels", p.showLevels)
                .put("show_dict_names", p.showDictNames)
                .put("show_freq", p.showFreq)
                .put("show_pitch", p.pitchLine)
                .put("pitch_colors", p.pitchColors)
                .put("pitch_colors_word", p.pitchColorsWord)
                .put("pitch_palette", when (p.pitchPalette) { 1 -> "bright"; 2 -> "pastel"; else -> "theme" })
                .put("show_kanji", p.showKanji)
                .put("show_unlisted", p.showUnlisted)
                .put("harmonic_freq", p.harmonicFreq)
                .put("tone_colors", p.toneColors)
                .put("tone_colors_word", p.toneColorsWord)
                .put("gender_colors", p.genderColors)
                .put("gender_colors_word", p.genderColorsWord)
                .put("gender_palette", when (p.genderPalette) { 1 -> "pastel"; 2 -> "bright"; else -> "theme" })
                .put("popup_theme_id", ReaderThemeStore(appContext).popupThemeToSync(p.popupThemeId))
                .apply {
                    p.customToneColors?.takeIf { it.size == 4 }?.let { cols ->
                        put("tone_rgb", JSONArray(cols.map { String.format("#%06x", it and 0xFFFFFF) }))
                    }
                    if (!has("tone_rgb")) put("tone_rgb", JSONArray())
                    put("freq_sort_dict", freqSortTitle.orEmpty())
                    put("collapsed_dicts", JSONArray(collapsedTitles))
                    val ts = syncTs["popup_settings"] ?: 0L
                    if (ts > 0L) put("updated_at", ts)
                }
        } else null
        val goalHistoryJson = if (choice.goalHistory) problems.read("goal history") { exportGoalHistorySyncJson() } else null
        val customThemesJson = if (choice.customThemes) problems.read("custom themes") { exportCustomThemesSyncJson() } else null
        val readerPresetsJson = if (choice.readerPresets) problems.read("reader presets") { ReaderPresetStore(appContext).exportSyncJson() } else null
        val cataloguesJson = if (choice.catalogues) problems.read("catalogues") { exportCataloguesSyncJson() } else null
        val ankiConfigJson = if (choice.ankiSettings) problems.read("anki settings") { exportAnkiConfigSyncJson(syncTs["anki_config"] ?: 0L) } else null
        val ankiKnownJson = if (choice.ankiKnown) problems.read("anki known words") { exportAnkiKnownSyncJson() } else null
        val readerPrefsJson = if (choice.readerPrefs) problems.read("reader prefs") { exportReaderPrefsSyncJson(current, syncTs["reader_prefs"] ?: 0L) } else null
        val readingSpeedsJson = if (choice.readingSpeeds) problems.read("reading speeds") { exportReadingSpeedsSyncJson(syncTs["reading_speeds"] ?: 0L) } else null
        val mascotSoundJson = if (choice.mascotSound) problems.read("mascot sound") { exportMascotSoundSyncJson(syncTs["mascot_sound"] ?: 0L) } else null
        val columnLayoutJson = if (choice.columnLayout) problems.read("column layout") { exportColumnLayoutSyncJson(syncTs["column_layout"] ?: 0L) } else null
        val shortcutsJson = if (choice.shortcuts) problems.read("shortcuts") { exportShortcutsSyncJson(syncTs["shortcuts"] ?: 0L) } else null
        val dictManifestJson = if (choice.dictManifest) problems.read("dict manifest") { exportDictManifestSyncJson(syncTs["dict_manifest"] ?: 0L) } else null
        val ttsPrefsJson = if (choice.ttsPrefs) problems.read("tts prefs") { exportTtsPrefsSyncJson(syncTs["tts_prefs"] ?: 0L) } else null
        val bookStyleRatingsJson = if (choice.bookStyleRatings) problems.read("book style ratings") { exportBookStyleRatingsSyncJson() } else null
        val userDictOverridesJson = if (choice.userDictOverrides) problems.read("user dict overrides") { exportUserDictOverridesSyncJson() } else null
        val appAppearanceJson = if (choice.appAppearance && !BuildConfig.EREADER_BUILD) problems.read("app appearance") {
            exportAppAppearanceSyncJson(syncTs["app_appearance"] ?: 0L)
        } else null
        return LanPortableSettings(
            direction = direction,
            typography = typography,
            theme = theme,
            dictionaries = dictionaries,
            vocabulary = vocabCfg,
            tracker = trackerCfg,
            customColumns = customColsCfg,
            skipHapax = skipHapaxCfg,
            lastingtales = ltCfg,
            studiedLanguages = studiedCfg,
            updatedAt = syncTs,
            formFactor = form,
            layoutByForm = layoutByForm,
            readingPlanJson = readingPlanJson,
            analysisOverridesJson = analysisOverridesJson,
            hiddenRecentJson = hiddenRecentJson,
            goalHistoryJson = goalHistoryJson,
            customThemesJson = customThemesJson,
            readerPresetsJson = readerPresetsJson,
            cataloguesJson = cataloguesJson,
            ankiConfigJson = ankiConfigJson,
            ankiKnownJson = ankiKnownJson,
            popupSettingsJson = popupSettingsJson,
            readerPrefsJson = readerPrefsJson,
            readingSpeedsJson = readingSpeedsJson,
            savedWordsJson = savedWordsJson,
            comicsJson = comicsJson,
            mascotSoundJson = mascotSoundJson,
            columnLayoutJson = columnLayoutJson,
            shortcutsJson = shortcutsJson,
            dictManifestJson = dictManifestJson,
            ttsPrefsJson = ttsPrefsJson,
            bookStyleRatingsJson = bookStyleRatingsJson,
            userDictOverridesJson = userDictOverridesJson,
            appAppearanceJson = appAppearanceJson,
        )
    }

    /** The same for a setting that can't be read, which is null then. */
    private inline fun <T> MutableList<String>?.read(what: String, read: () -> T): T? = try {
        read()
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (failure: Exception) {
        if (this == null) throw failure
        add("The setting $what could not be read: ${bookError(failure)}")
        null
    }

    /** One kind of setting that can't be applied is told here. The others still are. */
    private inline fun MutableList<String>.attempt(what: String, apply: () -> Unit) {
        try {
            apply()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            this += "The setting $what could not be applied: ${bookError(failure)}"
        }
    }

    suspend fun applyPortableSettings(
        incoming: LanPortableSettings,
        choice: LanSettingsChoice,
        syncLayoutAcrossFormFactors: Boolean = false,
        problems: MutableList<String>,
    ): LanSettingsChoice {
        val currentDefaults = defaults.get()
        val myForm = localFormFactor()
        val remoteForm = incoming.formFactor ?: "desktop"
        val sameForm = remoteForm == myForm
        val allowCrossFormLayout = sameForm || syncLayoutAcrossFormFactors
        var appliedDirection = false
        var appliedTypography = false
        var appliedTheme = false
        var appliedDictOrder = false
        var appliedDictEnabled = false
        var displayChanged = false
        // Apply global defaults to ReaderDefaultsStore ONLY (never overwrite per-book ReaderDisplayStore overrides!).
        // Decision D1: vertical, sans_default, and theme sync across all devices; font_size, margins,
        // spread, and continuous_scroll are scoped by form factor unless syncLayoutAcrossFormFactors is on.
        problems.attempt("direction") {
            if (choice.direction && incoming.direction != null) {
                val dir = incoming.direction
                val curLayout = currentDefaults.layout
                val nextSpread = if (allowCrossFormLayout) dir.spread else curLayout.spread
                val nextScroll = if (allowCrossFormLayout) dir.continuousScroll else curLayout.continuousScroll
                val changed = dir.vertical != curLayout.vertical ||
                    nextSpread != curLayout.spread ||
                    nextScroll != curLayout.continuousScroll
                if (changed) {
                    defaults.saveDirection(dir.vertical, nextSpread, nextScroll, recordSyncTs = false)
                    displayChanged = true
                }
                appliedDirection = true
            }
        }
        problems.attempt("typography") {
            if (choice.typography && incoming.typography != null) {
                val typo = incoming.typography
                val curLayout = currentDefaults.layout
                val font = if (typo.sansDefault) ReaderFont.Sans else ReaderFont.Serif
                val fontSize = if (allowCrossFormLayout) typo.fontSize.toFloat().coerceIn(ReaderTextSizes) else curLayout.fontSize
                val lineSpacing = if (allowCrossFormLayout) (typo.lineSpacingHundredths / 100f).coerceIn(1.2f, 2.6f) else curLayout.lineSpacing
                val paraSpacing = if (allowCrossFormLayout) {
                    typo.paragraphSpacingHundredths?.let { (it / 100f).coerceIn(0f, 2.0f) } ?: -1f
                } else curLayout.paragraphSpacing
                val spacing = if (allowCrossFormLayout) {
                    ReaderSpacing.entries.minBy { abs(it.lines * 100f - typo.lineSpacingHundredths) }
                } else curLayout.spacing
                val margins = if (allowCrossFormLayout) {
                    when {
                        typo.marginsHundredths <= 82 -> ReaderMargins.Narrow
                        typo.marginsHundredths >= 122 -> ReaderMargins.Wide
                        else -> ReaderMargins.Standard
                    }
                } else curLayout.margins
                val marginH = if (allowCrossFormLayout) ((typo.marginsHundredths / 100f) * 20f).roundToInt().coerceIn(4, 64) else curLayout.marginH
                val marginV = if (allowCrossFormLayout) ((typo.marginsHundredths / 100f) * 18f).roundToInt().coerceIn(4, 48) else curLayout.marginV
                val changed = font != curLayout.font ||
                    abs(fontSize - curLayout.fontSize) > 0.01f ||
                    spacing != curLayout.spacing ||
                    margins != curLayout.margins ||
                    abs(lineSpacing - curLayout.lineSpacing) > 0.005f ||
                    abs(paraSpacing - curLayout.paragraphSpacing) > 0.005f ||
                    marginH != curLayout.marginH ||
                    marginV != curLayout.marginV
                if (changed) {
                    defaults.saveTypography(font, fontSize, spacing, margins, lineSpacing, paraSpacing, marginH, marginV, recordSyncTs = false)
                    displayChanged = true
                }
                appliedTypography = true
            }
        }
        // Apply explicit matching form-factor layout (`layout:mobile` / `layout:ereader`) when newer.
        val formLayoutKey = "layout:$myForm"
        val matchingFormLayout = incoming.layoutByForm[myForm]
        val incomingFormTs = incoming.updatedAt[formLayoutKey] ?: 0L
        problems.attempt("layout") {
            if ((choice.direction || choice.typography) && matchingFormLayout != null &&
                shouldApplyScalarSetting(formLayoutKey, incomingFormTs)
            ) {
                val latest = defaults.get().layout
                if (choice.direction && (matchingFormLayout.spread != latest.spread || matchingFormLayout.continuousScroll != latest.continuousScroll)) {
                    defaults.saveDirection(latest.vertical, matchingFormLayout.spread, matchingFormLayout.continuousScroll, recordSyncTs = false)
                    displayChanged = true
                }
                if (choice.typography) {
                    val fontSize = matchingFormLayout.fontSize.toFloat().coerceIn(ReaderTextSizes)
                    val lineSpacing = (matchingFormLayout.lineSpacingHundredths / 100f).coerceIn(1.2f, 2.6f)
                    val paraSpacing = matchingFormLayout.paragraphSpacingHundredths?.let { (it / 100f).coerceIn(0f, 2.0f) } ?: -1f
                    val spacing = ReaderSpacing.entries.minBy { abs(it.lines * 100f - matchingFormLayout.lineSpacingHundredths) }
                    val margins = when {
                        matchingFormLayout.marginsHundredths <= 82 -> ReaderMargins.Narrow
                        matchingFormLayout.marginsHundredths >= 122 -> ReaderMargins.Wide
                        else -> ReaderMargins.Standard
                    }
                    val marginH = ((matchingFormLayout.marginsHundredths / 100f) * 20f).roundToInt().coerceIn(4, 64)
                    val marginV = ((matchingFormLayout.marginsHundredths / 100f) * 18f).roundToInt().coerceIn(4, 48)
                    defaults.saveTypography(latest.font, fontSize, spacing, margins, lineSpacing, paraSpacing, marginH, marginV, recordSyncTs = false)
                    displayChanged = true
                }
                adoptSyncSettingTs(formLayoutKey, incomingFormTs)
            }
        }
        problems.attempt("theme") {
            if (!BuildConfig.EREADER_BUILD && choice.theme && incoming.theme != null) {
                val th = incoming.theme
                val builtIn = ReaderTheme.byId(th.id)
                val builtInColors = builtIn?.colors
                val (theme, paper, ink, desktopId) = when {
                    builtIn != null && builtInColors != null -> Quad(builtIn, builtInColors.page.toHex(), builtInColors.ink.toHex(), builtIn.id)
                    th.id == "follow-app" -> Quad(ReaderTheme.FollowApp, th.paper, th.ink, null)
                    else -> Quad(ReaderTheme.Custom, normalizeHex(th.paper, "#f6eee3"), normalizeHex(th.ink, "#302723"), th.id)
                }
                val changed = theme != currentDefaults.theme ||
                    !paper.equals(currentDefaults.paper, ignoreCase = true) ||
                    !ink.equals(currentDefaults.ink, ignoreCase = true) ||
                    desktopId != defaults.desktopThemeId()
                if (changed) {
                    defaults.saveTheme(theme, paper, ink, desktopId, recordSyncTs = false)
                    displayChanged = true
                }
                appliedTheme = true
            }
        }
        problems.attempt("dictionaries") {
            if ((choice.dictOrder || choice.dictEnabled) && incoming.dictionaries != null) {
                dictRelay.takeDictionaries(
                    orderedTitles = incoming.dictionaries.orderedTitles,
                    enabledTitles = incoming.dictionaries.enabledTitles,
                    applyOrder = choice.dictOrder,
                    applyEnabled = choice.dictEnabled,
                )
                val updated = dictStore.applySyncedConfig(
                    orderedTitles = if (choice.dictOrder) incoming.dictionaries.orderedTitles else emptyList(),
                    enabledTitles = if (choice.dictEnabled) incoming.dictionaries.enabledTitles else null,
                )
                withContext(Dispatchers.Main) {
                    if (dictionaries != updated) dictionaries = updated
                }
                appliedDictOrder = choice.dictOrder
                appliedDictEnabled = choice.dictEnabled
            }
        }
        var appliedVocab = false
        problems.attempt("vocabulary") {
            if (choice.vocabulary && incoming.vocabulary != null) {
                mergeLanVocabulary(incoming.vocabulary)
                appliedVocab = true
            }
        }
        var appliedTracker = false
        problems.attempt("tracker") {
            if (choice.tracker && incoming.tracker != null) {
                val inc = incoming.tracker
                val currentTracker = trackerStore.load()
                val rem = inc.reminders
                val updated = currentTracker.copy(
                    dailyGoalMinutes = inc.dailyGoalMinutes.coerceIn(0, 600),
                    dailyGoalChars = inc.dailyGoalChars.coerceIn(0, 200_000),
                    idleMinutes = inc.idleMinutes.coerceIn(0, 60),
                    dayStartHour = inc.dayStartHour.coerceIn(0, 23),
                    weekStartDay = inc.weekStartDay?.coerceIn(0, 6) ?: currentTracker.weekStartDay,
                    autoStartTimer = inc.autoStart,
                    goalListening = inc.goalListening,
                    speedAudio = inc.speedAudio,
                    sessionSummaryPopup = inc.sessionSummaryPopup,
                    sessionMergeGapMinutes = inc.sessionMergeGapMinutes?.coerceIn(0, 120)
                        ?: currentTracker.sessionMergeGapMinutes,
                    remindOn = rem?.on ?: currentTracker.remindOn,
                    remindAloud = rem?.aloud ?: currentTracker.remindAloud,
                    remindCat = rem?.cat?.let { validReminderCatIdOrNull(it) } ?: currentTracker.remindCat,
                    remindEyesOn = rem?.eyesOn ?: currentTracker.remindEyesOn,
                    remindEyesMins = rem?.eyesMins?.coerceIn(REMINDER_MIN_MINUTES, REMINDER_MAX_MINUTES)
                        ?: currentTracker.remindEyesMins,
                    remindPostureOn = rem?.postureOn ?: currentTracker.remindPostureOn,
                    remindPostureMins = rem?.postureMins?.coerceIn(REMINDER_MIN_MINUTES, REMINDER_MAX_MINUTES)
                        ?: currentTracker.remindPostureMins,
                    remindWaterOn = rem?.waterOn ?: currentTracker.remindWaterOn,
                    remindWaterMins = rem?.waterMins?.coerceIn(REMINDER_MIN_MINUTES, REMINDER_MAX_MINUTES)
                        ?: currentTracker.remindWaterMins,
                )
                if (updated != currentTracker) {
                    trackerStore.save(updated)
                    val todayEpoch = localReadingDayEpoch(updated.dayStartHour)
                    val today = stats.todaySummary(
                        todayEpoch = todayEpoch,
                        goalListening = updated.goalListening,
                    )
                    val speeds = loadMeasuredSpeeds(updated.speedAudio, todayEpoch)
                    withContext(Dispatchers.Main) {
                        trackerSettings = updated
                        todayStats = today
                        measuredCpmByLang = speeds
                        statsVersion++
                    }
                    displayChanged = true
                }
                appliedTracker = true
            }
        }
        var appliedCustomCols = false
        problems.attempt("custom columns") {
            if (choice.customColumns && incoming.customColumns != null && incoming.customColumns.any) {
                val mergedCols = libraryMetaStore.mergeSyncedCustomColumns(incoming.customColumns)
                withContext(Dispatchers.Main) {
                    if (customColumns != mergedCols) customColumns = mergedCols
                }
                appliedCustomCols = true
            }
        }
        var appliedSkipHapax = false
        problems.attempt("skip hapax") {
            if (choice.skipHapax && incoming.skipHapax != null) {
                val prevSkip = libraryMetaStore.loadSkipHapax()
                if (prevSkip != incoming.skipHapax) {
                    libraryMetaStore.saveSkipHapax(incoming.skipHapax)
                    val curVocab = vocabStore.load()
                    val curAnki = withContext(Dispatchers.Main) {
                        if (skipHapax != incoming.skipHapax) {
                            skipHapax = incoming.skipHapax
                        }
                        anki.snapshot
                    }
                    rebuildMatcher(curVocab, curAnki, incoming.skipHapax)
                    withContext(Dispatchers.Main) {
                        vocabVersion++
                        refreshShelfSummariesAsync()
                    }
                }
                appliedSkipHapax = true
            }
        }
        var appliedLastingTales = false
        problems.attempt("lastingtales") {
            if (choice.lastingtales && incoming.lastingtales != null && incoming.lastingtales.any) {
                mergeLastingTalesSync(incoming.lastingtales)
                appliedLastingTales = true
            }
        }
        var appliedStudiedLangs = false
        val incTs = incoming.updatedAt
        problems.attempt("studied languages") {
            if (choice.studiedLanguages && incoming.studiedLanguages != null) {
                val clean = incoming.studiedLanguages.distinct()
                val studiedRts = incTs["studied_languages"] ?: 0L
                if ((clean.isNotEmpty() || studiedRts > 0L) && libraryMetaStore.loadStudiedLanguages() != clean) {
                    libraryMetaStore.saveStudiedLanguages(clean)
                    val nextPrompted = libraryMetaStore.loadPromptedLanguages() + clean
                    libraryMetaStore.savePromptedLanguages(nextPrompted)
                    withContext(Dispatchers.Main) {
                        studiedLanguages = clean
                        promptedLanguages = nextPrompted
                    }
                }
                appliedStudiedLangs = true
            }
        }
        // --- New v3 Default-ON categories ---
        var appliedSavedWords = false
        problems.attempt("saved words") {
            if (choice.savedWords && incoming.savedWordsJson != null) {
                val changed = withContext(Dispatchers.IO) { savedWordsStore.mergeSyncJson(incoming.savedWordsJson) }
                if (changed) {
                    withContext(Dispatchers.Main) { savedWordsVersion++ }
                }
                appliedSavedWords = true
            }
        }
        var appliedComics = false
        problems.attempt("comics") {
            if (choice.comics && incoming.comicsJson != null) {
                val changed = withContext(Dispatchers.IO) { comicStore.shelf.syncIn(incoming.comicsJson.toString()) }
                if (changed) withContext(Dispatchers.Main) { comics.synced() }
                appliedComics = true
            }
        }
        var appliedReadingPlan = false
        problems.attempt("reading plan") {
            if (choice.readingPlan && incoming.readingPlanJson != null) {
                val localPlanTs = syncSettingsTs.getLong("reading_plan", 0L)
                val prevPlan = withContext(Dispatchers.Main) { readingPathPlan }
                val changed = withContext(Dispatchers.IO) {
                    libraryMetaStore.mergeReadingPlanSyncJson(incoming.readingPlanJson, localPlanTs, bookLanguages())
                }
                if (changed) {
                    val planTs = incoming.readingPlanJson.optLong("settings_updated_at", 0L)
                    if (planTs > 0L) adoptSyncSettingTs("reading_plan", planTs)
                    val nextPlan = withContext(Dispatchers.IO) {
                        val p = libraryMetaStore.loadReadingPathPlan()
                        libraryMetaStore.saveReadRule(p.minMeetings, p.retentionPercent)
                        p
                    }
                    val ruleChanged = nextPlan.minMeetings != prevPlan.minMeetings ||
                        nextPlan.retentionPercent != prevPlan.retentionPercent
                    withContext(Dispatchers.Main) {
                        readingPathPlan = nextPlan
                        shelfPrefs = shelfPrefs.copy(
                            readMinCount = nextPlan.minMeetings.coerceIn(1, 999),
                            readPercent = nextPlan.retentionPercent.coerceIn(1, 100),
                        )
                        vocabVersion++
                    }
                    reconcileReadBooksWithRule(
                        percent = nextPlan.retentionPercent,
                        minCount = nextPlan.minMeetings,
                        reselectBooks = ruleChanged,
                        notifySync = false,
                    )
                }
                appliedReadingPlan = true
            }
        }
        var appliedAnalysisOverrides = false
        problems.attempt("analysis overrides") {
            if (choice.analysisOverrides && incoming.analysisOverridesJson != null) {
                val nextOv = withContext(Dispatchers.IO) {
                    libraryMetaStore.mergeAnalysisOverridesSyncJson(incoming.analysisOverridesJson)
                }
                if (nextOv != null) {
                    withContext(Dispatchers.Main) {
                        val changed = books.filter { bookAnalysisOverrides[it.id] != nextOv[it.id] }
                        bookAnalysisOverrides = nextOv
                        if (changed.isNotEmpty()) {
                            viewModelScope.launch { changed.forEach { reanalyzeBook(it) } }
                        }
                    }
                }
                appliedAnalysisOverrides = true
            }
        }
        var appliedHiddenRecent = false
        problems.attempt("hidden recent") {
            if (choice.hiddenRecent && incoming.hiddenRecentJson != null) {
                val marksPrefs = appContext.getSharedPreferences("hidden_recent_marks", Context.MODE_PRIVATE)
                val localBooks = runCatching { JSONObject(marksPrefs.getString("marks", "{}") ?: "{}") }.getOrDefault(JSONObject())
                val localWrap = JSONObject().put("books", localBooks)
                val mergedRes = syncMergeHiddenRecentJson(localWrap.toString(), incoming.hiddenRecentJson.toString())
                val mergedBooks = JSONObject(mergedRes.json).optJSONObject("books")
                if (mergedBooks != null) {
                    marksPrefs.edit().putString("marks", mergedBooks.toString()).apply()
                    val next = hiddenRecentIds.toMutableSet()
                    val keys = mergedBooks.keys()
                    while (keys.hasNext()) {
                        val bid = keys.next()
                        val mark = mergedBooks.optJSONObject(bid) ?: continue
                        if (mark.optBoolean("value", false)) next.add(bid) else next.remove(bid)
                    }
                    if (next != hiddenRecentIds) {
                        homePrefs.edit().putStringSet("hidden_recent", next).apply()
                        withContext(Dispatchers.Main) { hiddenRecentIds = next }
                    }
                    appliedHiddenRecent = true
                }
            }
        }
        // Before the popup settings, which may name one of them.
        var appliedCustomThemes = false
        problems.attempt("custom themes") {
            if (choice.customThemes && incoming.customThemesJson != null) {
                val changed = withContext(Dispatchers.IO) { mergeCustomThemesSyncJson(incoming.customThemesJson) }
                if (changed) displayChanged = true
                appliedCustomThemes = true
            }
        }
        var appliedReaderPresets = false
        problems.attempt("reader presets") {
            if (choice.readerPresets && incoming.readerPresetsJson != null) {
                val changed = withContext(Dispatchers.IO) { ReaderPresetStore(appContext).mergeSyncJson(incoming.readerPresetsJson) }
                if (changed) displayChanged = true
                appliedReaderPresets = true
            }
        }
        var appliedPopupSettings = false
        problems.attempt("popup settings") {
            if (choice.popupSettings && incoming.popupSettingsJson != null) {
                val pObj = incoming.popupSettingsJson
                val pTs = maxOf(incTs["popup_settings"] ?: 0L, pObj.optLong("updated_at", 0L))
                if (shouldApplyScalarSetting("popup_settings", pTs)) {
                    val cur = popupSettings
                    val installedDicts = withContext(Dispatchers.IO) { dictStore.list() }
                    val titleToId = installedDicts.associate { it.title to it.id }
                    val parsedToneRgb = pObj.optJSONArray("tone_rgb")?.takeIf { it.length() == 4 }?.let { arr ->
                        val cols = (0 until 4).mapNotNull { idx ->
                            val hex = arr.optString(idx).trim()
                            if (hex.startsWith("#") && hex.length == 7) {
                                hex.substring(1).toIntOrNull(16)?.let { 0xFF000000.toInt() or it }
                            } else null
                        }
                        cols.takeIf { it.size == 4 }
                    } ?: if (pObj.optJSONArray("tone_rgb")?.length() == 0) null else cur.customToneColors
                    val parsedGenderPalette = when (pObj.optString("gender_palette", "").lowercase()) {
                        "pastel" -> 1
                        "bright" -> 2
                        "theme" -> 0
                        else -> cur.genderPalette
                    }
                    val parsedPitchPalette = when (pObj.optString("pitch_palette", "").lowercase()) {
                        "bright" -> 1
                        "pastel" -> 2
                        "theme" -> 0
                        else -> cur.pitchPalette
                    }
                    val parsedFreqSortId = if (pObj.has("freq_sort_dict")) {
                        val title = if (pObj.isNull("freq_sort_dict")) "" else pObj.optString("freq_sort_dict", "").trim()
                        if (title.isEmpty()) null else titleToId[title] ?: cur.freqSortDictId
                    } else cur.freqSortDictId
                    val installedKeys = installedDicts.mapTo(hashSetOf()) {
                        io.github.caocaochan.hanstat.readerbridge.syncDictTitleKey(it.title)
                    }
                    val parsedCollapsedIds = if (pObj.has("collapsed_dicts")) {
                        val arr = pObj.optJSONArray("collapsed_dicts")
                        if (arr != null) {
                            val allTitles = List(arr.length()) { arr.optString(it) }.filter { it.isNotBlank() }
                            dictRelay.takeCollapsed(allTitles, installedKeys)
                            buildSet {
                                for (t in allTitles) {
                                    titleToId[t]?.let(::add)
                                }
                            }
                        } else cur.collapsedDictIds
                    } else cur.collapsedDictIds
                    val pitchLine = pObj.optBoolean("show_pitch", cur.pitchLine)
                    val pitchColors = pObj.optBoolean("pitch_colors", cur.pitchColors)
                    val pitchWord = pObj.optBoolean("pitch_colors_word", cur.pitchColorsWord)
                    val next = cur.copy(
                        showCounts = pObj.optBoolean("show_counts", cur.showCounts),
                        showLookups = pObj.optBoolean("show_lookups", cur.showLookups),
                        showLevels = pObj.optBoolean("show_levels", cur.showLevels),
                        showDictNames = pObj.optBoolean("show_dict_names", cur.showDictNames),
                        showFreq = pObj.optBoolean("show_freq", cur.showFreq),
                        pitchLine = pitchLine,
                        pitchColors = pitchColors,
                        pitchColorsWord = pitchWord,
                        pitchPalette = parsedPitchPalette,
                        showPitchAccent = pitchLine || pitchColors || pitchWord,
                        showKanji = pObj.optBoolean("show_kanji", cur.showKanji),
                        showUnlisted = pObj.optBoolean("show_unlisted", cur.showUnlisted),
                        harmonicFreq = pObj.optBoolean("harmonic_freq", cur.harmonicFreq),
                        toneColors = pObj.optBoolean("tone_colors", cur.toneColors),
                        toneColorsWord = pObj.optBoolean("tone_colors_word", cur.toneColorsWord),
                        customToneColors = parsedToneRgb,
                        genderColors = pObj.optBoolean("gender_colors", cur.genderColors),
                        genderColorsWord = pObj.optBoolean("gender_colors_word", cur.genderColorsWord),
                        genderPalette = parsedGenderPalette,
                        popupThemeId = pObj.optString("popup_theme_id")
                            .takeIf { it.isNotBlank() }
                            ?.let(ReaderThemeStore(appContext)::popupThemeFromSync) ?: cur.popupThemeId,
                        freqSortDictId = parsedFreqSortId,
                        collapsedDictIds = parsedCollapsedIds,
                    )
                    if (next != cur) {
                        popupStore.save(next)
                        withContext(Dispatchers.Main) {
                            popupSettings = next
                            lookupsVersion++
                        }
                    }
                    adoptSyncSettingTs("popup_settings", pTs)
                    appliedPopupSettings = true
                }
            }
        }
        var appliedGoalHistory = false
        problems.attempt("goal history") {
            if (choice.goalHistory && incoming.goalHistoryJson != null) {
                val changed = withContext(Dispatchers.IO) { mergeGoalHistorySyncJson(incoming.goalHistoryJson) }
                if (changed) {
                    val updatedTracker = withContext(Dispatchers.IO) { trackerStore.load() }
                    val todayEpoch = localReadingDayEpoch(updatedTracker.dayStartHour)
                    val today = withContext(Dispatchers.IO) {
                        stats.todaySummary(todayEpoch, updatedTracker.goalListening)
                    }
                    withContext(Dispatchers.Main) {
                        trackerSettings = updatedTracker
                        todayStats = today
                        statsVersion++
                    }
                }
                appliedGoalHistory = true
            }
        }
        var appliedCatalogues = false
        problems.attempt("catalogues") {
            if (choice.catalogues && incoming.cataloguesJson != null) {
                val rekeys = withContext(Dispatchers.IO) { mergeCataloguesSyncJson(incoming.cataloguesJson) }
                val updatedEds = withContext(Dispatchers.IO) { cataloguesStore.loadEditions() }
                withContext(Dispatchers.Main) { catalogueEditions = updatedEds }
                if (rekeys.isNotEmpty()) {
                    val nowMs = System.currentTimeMillis()
                    val synthRekeys = linkedMapOf<String, LanRekeyTombstone>()
                    val synthDeletes = linkedMapOf<String, Long>()
                    for ((loser, winner) in rekeys) {
                        tombstonesStore.recordBookRekeyed(loser, winner, nowMs)
                        synthRekeys[loser] = LanRekeyTombstone(winner, nowMs)
                        synthDeletes[loser] = nowMs
                    }
                    applyRemoteTombstones(LanSyncTombstones(deletedBooks = synthDeletes, rekeyedBooks = synthRekeys))
                }
                appliedCatalogues = true
            }
        }
        var appliedAnkiSettings = false
        problems.attempt("anki settings") {
            if (choice.ankiSettings && incoming.ankiConfigJson != null) {
                val aTs = maxOf(incTs["anki_config"] ?: 0L, incoming.ankiConfigJson.optLong("updated_at", 0L))
                if (shouldApplyScalarSetting("anki_config", aTs)) {
                    val nextCfg = withContext(Dispatchers.IO) { applyAnkiConfigSyncJson(incoming.ankiConfigJson) }
                    if (nextCfg != null) {
                        withContext(Dispatchers.Main) { anki = anki.copy(config = nextCfg) }
                    }
                    adoptSyncSettingTs("anki_config", aTs)
                    appliedAnkiSettings = true
                }
            }
        }
        var appliedAnkiKnown = false
        problems.attempt("anki known words") {
            if (choice.ankiKnown && incoming.ankiKnownJson != null) {
                val merged = withContext(Dispatchers.IO) { mergeAnkiKnownSyncJson(incoming.ankiKnownJson) }
                if (merged != null) {
                    val curVocab = vocabulary
                    val curSnap = anki.snapshot
                    withContext(Dispatchers.Default) {
                        rebuildMatcher(curVocab, curSnap, skipHapax, merged)
                    }
                    withContext(Dispatchers.Main) {
                        anki = anki.copy(syncedKnown = merged)
                        vocabVersion++
                    }
                    refreshShelfSummariesAsync()
                }
                appliedAnkiKnown = true
            }
        }
        var appliedReaderPrefs = false
        problems.attempt("reader prefs") {
            if (choice.readerPrefs && incoming.readerPrefsJson != null) {
                val rpTs = maxOf(incTs["reader_prefs"] ?: 0L, incoming.readerPrefsJson.optLong("updated_at", 0L))
                if (shouldApplyScalarSetting("reader_prefs", rpTs)) {
                    val (changed, nextBar) = withContext(Dispatchers.IO) { applyReaderPrefsSyncJson(incoming.readerPrefsJson) }
                    if (changed) {
                        withContext(Dispatchers.Main) {
                            if (nextBar != null) bottomBarSettings = nextBar
                        }
                        displayChanged = true
                    }
                    adoptSyncSettingTs("reader_prefs", rpTs)
                    appliedReaderPrefs = true
                }
            }
        }
        var appliedReadingSpeeds = false
        problems.attempt("reading speeds") {
            if (choice.readingSpeeds && incoming.readingSpeedsJson != null) {
                val rsTs = maxOf(incTs["reading_speeds"] ?: 0L, incoming.readingSpeedsJson.optLong("updated_at", 0L))
                if (shouldApplyScalarSetting("reading_speeds", rsTs)) {
                    val updatedTracker = withContext(Dispatchers.IO) { applyReadingSpeedsSyncJson(incoming.readingSpeedsJson) }
                    if (updatedTracker != null) {
                        val (updatedVocab, updatedShelf) = withContext(Dispatchers.IO) {
                            val vocab = vocabStore.load()
                            rebuildMatcher(vocab, anki.snapshot)
                            vocab to libraryMetaStore.loadPreferences()
                        }
                        withContext(Dispatchers.Main) {
                            trackerSettings = updatedTracker
                            vocabulary = updatedVocab
                            shelfPrefs = updatedShelf
                            vocabVersion++
                            statsVersion++
                        }
                        reconcileReadBooksWithRule(
                            percent = updatedShelf.readPercent,
                            minCount = updatedShelf.readMinCount,
                            reselectBooks = false,
                            notifySync = false,
                        )
                    }
                    adoptSyncSettingTs("reading_speeds", rsTs)
                    appliedReadingSpeeds = true
                }
            }
        }
        var appliedMascotSound = false
        problems.attempt("mascot sound") {
            if (choice.mascotSound && incoming.mascotSoundJson != null) {
                val msTs = maxOf(incTs["mascot_sound"] ?: 0L, incoming.mascotSoundJson.optLong("updated_at", 0L))
                if (shouldApplyScalarSetting("mascot_sound", msTs)) {
                    withContext(Dispatchers.IO) { applyMascotSoundSyncJson(incoming.mascotSoundJson) }
                    adoptSyncSettingTs("mascot_sound", msTs)
                    displayChanged = true
                    appliedMascotSound = true
                }
            }
        }
        var appliedColumnLayout = false
        problems.attempt("column layout") {
            if (choice.columnLayout && incoming.columnLayoutJson != null) {
                val clTs = maxOf(incTs["column_layout"] ?: 0L, incoming.columnLayoutJson.optLong("updated_at", 0L))
                if (shouldApplyScalarSetting("column_layout", clTs)) {
                    val updatedCols = withContext(Dispatchers.IO) { applyColumnLayoutSyncJson(incoming.columnLayoutJson) }
                    if (updatedCols != null) {
                        withContext(Dispatchers.Main) { customColumns = updatedCols }
                    }
                    adoptSyncSettingTs("column_layout", clTs)
                    appliedColumnLayout = true
                }
            }
        }
        var appliedShortcuts = false
        problems.attempt("shortcuts") {
            if (choice.shortcuts && incoming.shortcutsJson != null) {
                val sc = incoming.shortcutsJson
                val androidMap = sc.optJSONObject("android_reader_shortcuts") != null ||
                    sc.optJSONObject("reader_shortcuts")?.keys()?.asSequence()?.any { it.startsWith("android:") } == true
                val scTs = maxOf(incTs["shortcuts"] ?: 0L, sc.optLong("updated_at"), sc.optLong("android_updated_at"))
                if (androidMap && shouldApplyScalarSetting("shortcuts", scTs)) {
                    withContext(Dispatchers.IO) { applyShortcutsSyncJson(incoming.shortcutsJson) }
                    adoptSyncSettingTs("shortcuts", scTs)
                    appliedShortcuts = true
                }
            }
        }
        var appliedTtsPrefs = false
        problems.attempt("tts prefs") {
            if (choice.ttsPrefs && incoming.ttsPrefsJson != null) {
                val tTs = maxOf(incTs["tts_prefs"] ?: 0L, incoming.ttsPrefsJson.optLong("updated_at", 0L))
                if (shouldApplyScalarSetting("tts_prefs", tTs)) {
                    val nextCfg = withContext(Dispatchers.IO) { applyTtsPrefsSyncJson(incoming.ttsPrefsJson) }
                    if (nextCfg != null) {
                        withContext(Dispatchers.Main) {
                            readAloudConfig = nextCfg
                            ReadAloudEngine.updateConfig(nextCfg)
                        }
                    }
                    adoptSyncSettingTs("tts_prefs", tTs)
                    appliedTtsPrefs = true
                }
            }
        }
        var appliedBookStyleRatings = false
        problems.attempt("book style ratings") {
            if (choice.bookStyleRatings && incoming.bookStyleRatingsJson != null) {
                val changed = withContext(Dispatchers.IO) { mergeBookStyleRatingsSyncJson(incoming.bookStyleRatingsJson) }
                if (changed) displayChanged = true
                appliedBookStyleRatings = true
            }
        }
        var appliedUserDictOverrides = false
        problems.attempt("user dict overrides") {
            if (choice.userDictOverrides && incoming.userDictOverridesJson != null) {
                withContext(Dispatchers.IO) { mergeUserDictOverridesSyncJson(incoming.userDictOverridesJson) }
                appliedUserDictOverrides = true
            }
        }
        var appliedAppAppearance = false
        problems.attempt("app appearance") {
            if (!BuildConfig.EREADER_BUILD && choice.appAppearance && incoming.appAppearanceJson != null) {
                val aaTs = maxOf(incTs["app_appearance"] ?: 0L, incoming.appAppearanceJson.optLong("updated_at", 0L))
                if (shouldApplyScalarSetting("app_appearance", aaTs)) {
                    val changed = withContext(Dispatchers.IO) { applyAppAppearanceSyncJson(incoming.appAppearanceJson) }
                    if (changed) displayChanged = true
                    adoptSyncSettingTs("app_appearance", aaTs)
                    appliedAppAppearance = true
                }
            }
        }
        // Adopt ONLY explicit remote timestamps (never fallbackTs!).
        if (appliedDirection) adoptSyncSettingTs("direction", incTs["direction"] ?: 0L)
        if (appliedTypography) adoptSyncSettingTs("typography", incTs["typography"] ?: 0L)
        if (appliedTheme) adoptSyncSettingTs("theme", incTs["theme"] ?: 0L)
        if (appliedDictOrder) adoptSyncSettingTs("dict_order", incTs["dict_order"] ?: 0L)
        if (appliedDictEnabled) adoptSyncSettingTs("dict_enabled", incTs["dict_enabled"] ?: 0L)
        if (appliedTracker) adoptSyncSettingTs("tracker", incTs["tracker"] ?: 0L)
        if (appliedSkipHapax) adoptSyncSettingTs("skip_hapax", incTs["skip_hapax"] ?: 0L)
        if (appliedLastingTales) adoptSyncSettingTs("lastingtales", incTs["lastingtales"] ?: 0L)
        if (appliedStudiedLangs) adoptSyncSettingTs("studied_languages", incTs["studied_languages"] ?: 0L)
        val applied = LanSettingsChoice(
            direction = appliedDirection,
            typography = appliedTypography,
            theme = appliedTheme,
            dictOrder = appliedDictOrder,
            dictEnabled = appliedDictEnabled,
            vocabulary = appliedVocab,
            tracker = appliedTracker,
            customColumns = appliedCustomCols,
            skipHapax = appliedSkipHapax,
            lastingtales = appliedLastingTales,
            studiedLanguages = appliedStudiedLangs,
            readingPlan = appliedReadingPlan,
            analysisOverrides = appliedAnalysisOverrides,
            hiddenRecent = appliedHiddenRecent,
            goalHistory = appliedGoalHistory,
            customThemes = appliedCustomThemes,
            readerPresets = appliedReaderPresets,
            catalogues = appliedCatalogues,
            ankiSettings = appliedAnkiSettings,
            ankiKnown = appliedAnkiKnown,
            popupSettings = appliedPopupSettings,
            readerPrefs = appliedReaderPrefs,
            readingSpeeds = appliedReadingSpeeds,
            savedWords = appliedSavedWords,
            comics = appliedComics,
            mascotSound = appliedMascotSound,
            columnLayout = appliedColumnLayout,
            shortcuts = appliedShortcuts,
            ttsPrefs = appliedTtsPrefs,
            bookStyleRatings = appliedBookStyleRatings,
            userDictOverrides = appliedUserDictOverrides,
            appAppearance = appliedAppAppearance,
        )
        if (displayChanged) {
            withContext(Dispatchers.Main) { settingsVersion++ }
        }
        return applied
    }

    private fun exportAnkiKnownSyncJson(): JSONObject? {
        val current = ankiStore.loadSyncedAnkiKnown()
        val raw = if (anki.config.enabled && anki.snapshot.totalCount > 0) {
            val devId = deviceId
            val devName = android.os.Build.MODEL?.takeIf { it.isNotBlank() } ?: "Android"
            runCatching {
                val built = io.github.caocaochan.hanstat.readerbridge.syncBuildLocalAnkiKnownJson(
                    vocabulary.toSnapshotInput(anki.snapshot, skipHapax = skipHapax),
                    devId,
                    devName,
                    anki.config.lastSyncedAtMs.takeIf { it > 0L }?.toULong() ?: System.currentTimeMillis().toULong(),
                    current.rawJson,
                )
                ankiStore.saveSyncedAnkiKnownJson(built).rawJson
            }.getOrElse { current.rawJson }
        } else {
            current.rawJson
        }
        val shared = io.github.caocaochan.hanstat.readerbridge.syncAnkiKnownForSyncJson(raw) ?: return null
        return runCatching { JSONObject(shared) }.getOrNull()
    }

    private fun mergeAnkiKnownSyncJson(incoming: JSONObject): SyncedAnkiKnownState? {
        val localRaw = ankiStore.loadSyncedAnkiKnown().rawJson
        val res = io.github.caocaochan.hanstat.readerbridge.syncMergeAnkiKnownJson(localRaw, incoming.toString())
        if (!res.changed) return null
        return ankiStore.saveSyncedAnkiKnownJson(res.json)
    }

    private fun exportGoalHistorySyncJson(): JSONObject? {
        val hist = trackerStore.load().goalHistory
        val finishedObj = JSONObject()
        val finishedPrefs = appContext.getSharedPreferences("book_finished_dates", Context.MODE_PRIVATE)
        for ((bid, raw) in finishedPrefs.all) {
            if (bid.length != 64) continue
            // Unix seconds. 0 is a date taken away again.
            val finished = raw as? Long ?: continue
            finishedObj.put(bid, JSONObject().put("at", finishedPrefs.getLong("${bid}_at", 1L))
                .apply { if (finished > 0L) put("finished_secs", finished) })
        }
        val startedObj = bookStarts.toSync()
        if (hist.isEmpty() && finishedObj.length() == 0 && startedObj.length() == 0) return null
        val arr = JSONArray()
        for (entry in hist) {
            arr.put(
                JSONObject()
                    .put("from_day", entry.fromDay.toInt())
                    .put("minutes", entry.minutes)
                    .put("chars", entry.chars.toLong())
                    .put("updated_at", entry.updatedAt),
            )
        }
        return JSONObject()
            .put("goals", arr)
            .apply { if (finishedObj.length() > 0) put("book_finished", finishedObj) }
            .apply { if (startedObj.length() > 0) put("book_started", startedObj) }
    }

    private fun mergeGoalHistorySyncJson(incoming: JSONObject): Boolean {
        val localJson = exportGoalHistorySyncJson() ?: JSONObject()
        val res = syncMergeGoalHistoryJson(localJson.toString(), incoming.toString())
        if (!res.changed) return false
        val merged = JSONObject(res.json)
        var anyChanged = false
        val arr = merged.optJSONArray("goals")
        if (arr != null) {
            val entries = buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    add(
                        GoalHistoryEntry(
                            fromDay = o.optLong("from_day", 0L),
                            minutes = o.optInt("minutes", 0).coerceIn(0, 600),
                            chars = o.optInt("chars", 0).coerceIn(0, 200_000),
                            updatedAt = o.optLong("updated_at", 0L).coerceAtLeast(0L),
                        ),
                    )
                }
            }.sortedBy { it.fromDay }
            val cur = trackerStore.load()
            if (entries != cur.goalHistory) {
                trackerStore.save(cur.copy(goalHistory = entries))
                anyChanged = true
            }
        }
        val finishedObj = merged.optJSONObject("book_finished")
        if (finishedObj != null && finishedObj.length() > 0) {
            val finishedPrefs = appContext.getSharedPreferences("book_finished_dates", Context.MODE_PRIVATE)
            val ed = finishedPrefs.edit()
            val keys = finishedObj.keys()
            while (keys.hasNext()) {
                val bid = keys.next()
                val mark = finishedObj.optJSONObject(bid) ?: continue
                if (bid.length == 64) {
                    ed.putLong(bid, mark.optLong("finished_secs", 0L)).putLong("${bid}_at", mark.optLong("at", 1L))
                    anyChanged = true
                }
            }
            ed.apply()
        }
        merged.optJSONObject("book_started")?.let {
            bookStarts.fromSync(it)
            anyChanged = true
        }
        return anyChanged
    }

    private fun exportCustomThemesSyncJson(): JSONObject? {
        val store = ReaderThemeStore(appContext)
        val themes = store.all()
        val metaPrefs = appContext.getSharedPreferences("custom_themes_sync_meta", Context.MODE_PRIVATE)
        val deletedObj = runCatching { JSONObject(metaPrefs.getString("deleted", "{}") ?: "{}") }.getOrDefault(JSONObject())
        if (themes.isEmpty() && deletedObj.length() == 0) return null
        val arr = JSONArray()
        for (t in themes) {
            val c = t.colors
            val stableId = store.syncId(t.name)
            val updatedAt = metaPrefs.getLong("ts:$stableId", 0L).coerceAtLeast(1L)
            val wordsArr = JSONArray(
                listOf(c.wordUnseen, c.wordNew, c.wordLearning, c.wordYoung, c.wordMature)
                    .filter { it.isNotBlank() },
            )
            arr.put(
                JSONObject()
                    .put("id", stableId)
                    .put("name", t.name)
                    .put("dark", hexIsDark(t.paper))
                    .put("page", c.page)
                    .put("desk", c.desk)
                    .put("bar", c.bar)
                    .put("ink", c.ink)
                    .put("text", c.text)
                    .put("subtle", c.subtle)
                    .put("muted", c.muted)
                    .put("accent", c.accent)
                    .put("yellow", c.yellow)
                    .put("cyan", c.cyan)
                    .put("red", c.red)
                    .put("orange", c.orange)
                    .put("words", wordsArr)
                    .put("updated_at", updatedAt),
            )
        }
        return JSONObject()
            .put("themes", arr)
            .apply { if (deletedObj.length() > 0) put("deleted", deletedObj) }
    }

    private fun mergeCustomThemesSyncJson(incoming: JSONObject): Boolean {
        val localJson = exportCustomThemesSyncJson() ?: JSONObject()
        val res = syncMergeCustomThemesJson(localJson.toString(), incoming.toString())
        if (!res.changed) return false
        val merged = JSONObject(res.json)
        val metaPrefs = appContext.getSharedPreferences("custom_themes_sync_meta", Context.MODE_PRIVATE)
        val metaEd = metaPrefs.edit()
        val deletedObj = merged.optJSONObject("deleted")
        if (deletedObj != null) {
            metaEd.putString("deleted", deletedObj.toString())
        }
        val themeStore = ReaderThemeStore(appContext)
        val mergedNames = hashSetOf<String>()
        val arr = merged.optJSONArray("themes")
        var changed = false
        if (arr != null) {
            for (i in 0 until arr.length()) {
                val o = arr.optJSONObject(i) ?: continue
                val stableId = o.optString("id").trim()
                val name = o.optString("name").trim().ifBlank { stableId }
                val page = o.optString("page").trim()
                val ink = o.optString("ink").trim()
                if (name.isEmpty() || parsePageColor(page) == null || parsePageColor(ink) == null) continue
                mergedNames.add(name)
                val base = CustomReaderColors.fromPaperInk(page, ink)
                val wordsArr = o.optJSONArray("words")
                fun wordAt(idx: Int, fallback: String): String =
                    wordsArr?.optString(idx)?.takeIf { parsePageColor(it) != null } ?: fallback
                val colors = CustomReaderColors(
                    page = page,
                    desk = o.optString("desk").takeIf { parsePageColor(it) != null } ?: base.desk,
                    bar = o.optString("bar").takeIf { parsePageColor(it) != null } ?: base.bar,
                    ink = ink,
                    text = o.optString("text").takeIf { parsePageColor(it) != null } ?: base.text,
                    subtle = o.optString("subtle").takeIf { parsePageColor(it) != null } ?: base.subtle,
                    muted = o.optString("muted").takeIf { parsePageColor(it) != null } ?: base.muted,
                    accent = o.optString("accent").takeIf { parsePageColor(it) != null } ?: base.accent,
                    yellow = o.optString("yellow").takeIf { parsePageColor(it) != null } ?: base.yellow,
                    cyan = o.optString("cyan").takeIf { parsePageColor(it) != null } ?: base.cyan,
                    red = o.optString("red").takeIf { parsePageColor(it) != null } ?: base.red,
                    orange = o.optString("orange").takeIf { parsePageColor(it) != null } ?: base.orange,
                    wordUnseen = wordAt(0, base.wordUnseen),
                    wordNew = wordAt(1, base.wordNew),
                    wordLearning = wordAt(2, base.wordLearning),
                    wordYoung = wordAt(3, base.wordYoung),
                    wordMature = wordAt(4, base.wordMature),
                )
                if (stableId.isNotEmpty()) {
                    metaEd.putString("id:$name", stableId)
                    metaEd.putLong("ts:$stableId", o.optLong("updated_at", 1L).coerceAtLeast(1L))
                }
                themeStore.save(SavedReaderTheme(name = name, paper = page, ink = ink, colors = colors), recordSyncMeta = false)
                changed = true
            }
        }
        // Remove local themes that were deleted by a tombstone in `merged`.
        if (deletedObj != null && deletedObj.length() > 0) {
            for (existing in themeStore.all()) {
                val sid = metaPrefs.getString("id:${existing.name}", null)
                    ?: "android-${existing.name.lowercase().replace(Regex("[^a-z0-9]+"), "-")}"
                if (deletedObj.has(sid) && existing.name !in mergedNames) {
                    themeStore.remove(existing.name, recordSyncMeta = false)
                    changed = true
                }
            }
        }
        metaEd.apply()
        return changed
    }

    private fun exportCataloguesSyncJson(): JSONObject? {
        val eds = cataloguesStore.loadEditions()
        val prefs = appContext.getSharedPreferences("catalogues_sync", Context.MODE_PRIVATE)
            .getString("duchinese_prefs", null)?.let { JSONObject(it) }
        val entries = JSONObject()
        eds.forEach { (key, rec) ->
            if (key.isNotBlank() && rec.bookId.length == 64) {
                entries.put(
                    key,
                    JSONObject()
                        .put("book_id", rec.bookId)
                        .put("chapter_count", rec.chapterCount.coerceAtLeast(0))
                        .put("has_audio", rec.hasAudio)
                        .apply { if (rec.optionsJson.isNotEmpty()) put("options_json", rec.optionsJson) }
                        .put("updated_at", rec.updatedAt.coerceAtLeast(0L)),
                )
            }
        }
        if (entries.length() == 0 && prefs == null) return null
        return JSONObject().put("entries", entries).put("duchinese_prefs", prefs)
    }

    private fun mergeCataloguesSyncJson(incoming: JSONObject): List<Pair<String, String>> {
        val localJson = exportCataloguesSyncJson() ?: JSONObject()
        val res = syncMergeCataloguesJson(localJson.toString(), incoming.toString())
        if (res.changed) {
            val merged = JSONObject(res.json)
            merged.optJSONObject("duchinese_prefs")?.let { prefs ->
                appContext.getSharedPreferences("catalogues_sync", Context.MODE_PRIVATE)
                    .edit().putString("duchinese_prefs", prefs.toString()).apply()
            }
            val entries = merged.optJSONObject("entries")
            if (entries != null) {
                val keys = entries.keys()
                while (keys.hasNext()) {
                    val key = keys.next()
                    val o = entries.optJSONObject(key) ?: continue
                    val bid = o.optString("book_id").trim()
                    if (bid.length == 64) {
                        cataloguesStore.recordEdition(
                            key,
                            CatalogueEditionRecord(
                                bookId = bid,
                                updatedAt = o.optLong("updated_at", 0L),
                                chapterCount = o.optInt("chapter_count", 1),
                                hasAudio = o.optBoolean("has_audio", false),
                                optionsJson = o.optString("options_json", ""),
                            ),
                        )
                    }
                }
            }
        }
        return res.rekeys.map { it.oldBookId to it.newBookId }
    }

    private fun exportAnkiConfigSyncJson(updatedAt: Long): JSONObject? {
        val cfg = ankiStore.loadConfig()
        val profiles = JSONObject()
        val langPairs = listOf(
            "zh" to cfg.chinese,
            "ko" to cfg.korean,
            "ja" to cfg.japanese,
            "en" to cfg.english,
            "de" to cfg.german,
            "fr" to cfg.french,
            "es" to cfg.spanish,
            "id" to cfg.indonesian,
        )
        for ((tag, prof) in langPairs) {
            if (prof.deckName.isBlank() && prof.modelName.isBlank() && prof.fields.isEmpty()) continue
            val fieldsObj = JSONObject()
            for ((k, v) in prof.fields) fieldsObj.put(k, v)
            val tagsArr = JSONArray(prof.tags.split(Regex("\\s+")).filter { it.isNotBlank() })
            profiles.put(
                tag,
                JSONObject()
                    .put("deck_name", prof.deckName)
                    .put("model_name", prof.modelName)
                    .put("fields", fieldsObj)
                    .put("tags", tagsArr)
                    .put("duplicate_scope", prof.duplicateScope.key),
            )
        }
        fun decksJson(decks: List<AnkiDeckInfo>) = JSONArray(decks.map { it.name }.filter { it.isNotBlank() }.distinct())
        fun typesJson(types: List<AnkiScanNoteType>) = JSONArray(
            types.filter { it.name.isNotBlank() }.groupBy { it.name }.map { (name, same) ->
                JSONObject().put("note_type", name).put("fields", JSONArray(same.flatMap { it.fields }.distinct()))
            },
        )
        val sources = cfg.sources?.let { langs ->
            JSONObject().apply {
                langs.filterValues { !it.isEmpty }.forEach { (lang, s) ->
                    put(lang, JSONObject().put("decks", decksJson(s.decks)).put("note_types", typesJson(s.noteTypes)))
                }
            }
        }
        // Older versions have one choice for all languages: everything any of them counts.
        val scanDecks = decksJson(cfg.sources?.values?.flatMap { it.decks } ?: cfg.scanDecks)
        val scanTypes = typesJson(cfg.sources?.values?.flatMap { it.noteTypes } ?: cfg.scanNoteTypes)
        if (profiles.length() == 0 && scanDecks.length() == 0 && scanTypes.length() == 0 && updatedAt == 0L) return null
        return JSONObject()
            .put("scan_decks", scanDecks)
            .put("scan_note_types", scanTypes)
            .apply { sources?.let { put("sources", it) } }
            .put("include_suspended", cfg.includeSuspended)
            .put("match_across_scripts", vocabStore.load().matchScriptVariants)
            .put("mature_by_stability", cfg.matureByStability)
            .put("mature_stability_days", cfg.matureStabilityDays)
            .put("profiles", profiles)
            .apply { if (updatedAt > 0L) put("updated_at", updatedAt) }
    }

    private fun applyAnkiConfigSyncJson(incoming: JSONObject): AnkiDroidConfig? {
        val cur = ankiStore.loadConfig()
        var next = cur
        var changed = false
        val decksByName = anki.decks.associateBy { it.name }
        val modelsByName = anki.models.associateBy { it.name }
        val profilesObj = incoming.optJSONObject("profiles")
        if (profilesObj != null) {
            val langMap = mapOf(
                "zh" to BookLanguage.Simplified,
                "ko" to BookLanguage.Korean,
                "ja" to BookLanguage.Japanese,
                "en" to BookLanguage.English,
                "de" to BookLanguage.German,
                "fr" to BookLanguage.French,
                "es" to BookLanguage.Spanish,
                "id" to BookLanguage.Indonesian,
            )
            for ((tag, lang) in langMap) {
                val pObj = profilesObj.optJSONObject(tag) ?: continue
                val deckName = pObj.optString("deck_name", "").trim()
                val modelName = pObj.optString("model_name", "").trim()
                val fieldsObj = pObj.optJSONObject("fields")
                val fields = buildList {
                    if (fieldsObj != null) {
                        val fk = fieldsObj.keys()
                        while (fk.hasNext()) {
                            val k = fk.next()
                            add(k to fieldsObj.optString(k, ""))
                        }
                    }
                }
                val tagsArr = pObj.optJSONArray("tags")
                val tags = if (tagsArr != null) {
                    (0 until tagsArr.length()).map { tagsArr.optString(it).trim() }.filter { it.isNotEmpty() }.joinToString(" ")
                } else {
                    cur.profile(lang).tags
                }
                val dupScope = AnkiDuplicateScope.fromKey(pObj.optString("duplicate_scope", "deck"))
                val curProf = next.profile(lang)
                val resolvedDeckId = decksByName[deckName]?.id ?: if (deckName == curProf.deckName) curProf.deckId else -1L
                val resolvedModelId = modelsByName[modelName]?.id ?: if (modelName == curProf.modelName) curProf.modelId else -1L
                val updatedProf = curProf.copy(
                    deckId = resolvedDeckId,
                    deckName = deckName.ifBlank { curProf.deckName },
                    modelId = resolvedModelId,
                    modelName = modelName.ifBlank { curProf.modelName },
                    fields = fields.ifEmpty { curProf.fields },
                    tags = tags,
                    duplicateScope = dupScope,
                )
                if (updatedProf != curProf) {
                    next = next.withProfile(lang) { updatedProf }
                    changed = true
                }
            }
        }
        val known = cur.sources?.values.orEmpty() + AnkiSource(cur.scanDecks, cur.scanNoteTypes)
        fun decksOf(from: JSONObject, key: String): List<AnkiDeckInfo> {
            val arr = from.optJSONArray(key) ?: return emptyList()
            return (0 until arr.length()).map { arr.optString(it).trim() }.filter { it.isNotEmpty() }.map { n ->
                decksByName[n] ?: known.firstNotNullOfOrNull { s -> s.decks.firstOrNull { it.name == n } } ?: AnkiDeckInfo(-1L, n)
            }
        }
        fun typesOf(from: JSONObject, key: String): List<AnkiScanNoteType> {
            val arr = from.optJSONArray(key) ?: return emptyList()
            return (0 until arr.length()).mapNotNull { i ->
                val o = arr.optJSONObject(i) ?: return@mapNotNull null
                val name = o.optString("note_type", "").trim().ifEmpty { return@mapNotNull null }
                val fields = o.optJSONArray("fields")?.let { f -> (0 until f.length()).map { f.optString(it).trim() }.filter { it.isNotEmpty() } }
                val existing = known.firstNotNullOfOrNull { s -> s.noteTypes.firstOrNull { it.name == name } }
                AnkiScanNoteType(
                    id = modelsByName[name]?.id ?: existing?.id ?: -1L,
                    name = name,
                    fields = fields?.ifEmpty { null } ?: existing?.fields.orEmpty(),
                )
            }
        }
        val sources = incoming.optJSONObject("sources")
        if (sources != null) {
            val resolved = sources.keys().asSequence().mapNotNull { lang ->
                sources.optJSONObject(lang)?.let { lang to AnkiSource(decksOf(it, "decks"), typesOf(it, "note_types")) }
            }.toMap()
            if (resolved != next.sources) {
                next = next.copy(sources = resolved)
                changed = true
            }
        } else if (cur.sources == null) {
            // An older device's one choice says nothing about languages: it counts only while ours isn't divided either.
            val decks = decksOf(incoming, "scan_decks").ifEmpty { next.scanDecks }
            val types = typesOf(incoming, "scan_note_types").ifEmpty { next.scanNoteTypes }
            if (decks != next.scanDecks || types != next.scanNoteTypes) {
                next = next.copy(scanDecks = decks, scanNoteTypes = types)
                changed = true
            }
        }
        if (incoming.has("include_suspended")) {
            val incSusp = incoming.optBoolean("include_suspended", next.includeSuspended)
            if (next.includeSuspended != incSusp) {
                next = next.copy(includeSuspended = incSusp)
                changed = true
            }
        }
        if (incoming.has("mature_by_stability")) {
            val mbs = incoming.optBoolean("mature_by_stability", next.matureByStability)
            if (next.matureByStability != mbs) {
                next = next.copy(matureByStability = mbs)
                changed = true
            }
        }
        if (incoming.has("mature_stability_days")) {
            val msd = incoming.optInt("mature_stability_days", next.matureStabilityDays).coerceIn(1, 365)
            if (next.matureStabilityDays != msd) {
                next = next.copy(matureStabilityDays = msd)
                changed = true
            }
        }
        if (!changed) return null
        ankiStore.saveConfig(next)
        return next
    }

    private fun exportReaderPrefsSyncJson(current: ReaderDisplay, updatedAt: Long): JSONObject {
        val rPrefs = appContext.getSharedPreferences("reader", android.content.Context.MODE_PRIVATE)
        val bb = bottomBarSettings
        val bbJson = JSONObject()
            .put("page_number", bb.pageNumber)
            .put("goal_bar", bb.goalBar)
            .put("session_time", bb.sessionTime)
            .put("session_chars", bb.sessionChars)
            .put("session_speed", bb.sessionSpeed)
            .put("chapter_time_left", bb.chapterTimeLeft)
            .put("book_time_left", bb.bookTimeLeft)
            .put("chapter_chars", bb.chapterChars)
            .put("book_chars", bb.bookChars)
            .put("chapter_percent", bb.chapterPercent)
            .put("book_percent", bb.bookPercent)
            .toString()
        val hlMode = when (loadVocabHighlightMode(rPrefs)) {
            VocabularyHighlightMode.Off -> "Off"
            VocabularyHighlightMode.Unknown -> "Unknown"
            VocabularyHighlightMode.Anki -> "Anki"
        }
        val vnJson = exportVnSettingsFromPrefs(rPrefs).toString()
        val langFonts = JSONObject()
        val defaultFonts = JSONArray()
        ReaderTypefaces.init(appContext)
        for ((wireKey, slot, lang) in ReaderTypefaces.SYNC_FONT_SLOTS) {
            // A relayed synced font (missing on this device) takes precedence over the local
            // fallback choice; deliberate local picks clear the relay entry.
            val fam = ReaderTypefaces.relayed(slot, lang)?.takeIf { it.isNotBlank() }
                ?: ReaderTypefaces.chosen(slot, lang)?.family?.takeIf { it.isNotBlank() }
            if (fam != null) {
                langFonts.put(wireKey, fam)
            } else {
                defaultFonts.put(wireKey)
            }
        }
        val koBreaksWire = when (current.layout.koBreaks) {
            KoreanLineBreaks.Auto -> "auto"
            KoreanLineBreaks.Syllables -> "syllables"
            KoreanLineBreaks.Words -> "words"
        }
        val koIndentWire = when (current.layout.koIndent) {
            KoreanParagraphIndent.None -> "none"
            KoreanParagraphIndent.AfterHeading -> "after_heading"
            KoreanParagraphIndent.EveryParagraph -> "every_paragraph"
        }
        val hyphenWire = when (current.layout.latinHyphenation) {
            LatinHyphenationMode.Auto -> "auto"
            LatinHyphenationMode.Manual -> "manual"
            LatinHyphenationMode.Off -> "off"
        }
        val hlUnderline = loadVocabHighlightDecoration(rPrefs) == VocabularyDecoration.Underline
        val hlMarks = loadVocabAnkiMarks(rPrefs)
        val hlStatuses = JSONArray().apply {
            if (VocabularyMark.Unseen in hlMarks) put("unseen")
            if (VocabularyMark.New in hlMarks) put("new")
            if (VocabularyMark.Learning in hlMarks) put("learning")
            if (VocabularyMark.Young in hlMarks) put("young")
            if (VocabularyMark.Mature in hlMarks) put("mature")
        }
        val qOpts = QuoteOptionsStore(appContext).load()
        val themeStore = ReaderThemeStore(appContext)
        val qThemeWire = qOpts.themeId?.let { themeStore.popupThemeToSync(it) } ?: "follow"
        val quoteJson = JSONObject()
            .put("layout", qOpts.layout.key)
            .put("direction", when (qOpts.direction) {
                QuoteDirection.Reader -> "follow"
                QuoteDirection.Horizontal -> "horizontal"
                QuoteDirection.Vertical -> "vertical"
            })
            .put("theme", qThemeWire)
            .put("quote_font", qOpts.quoteFontFamily.orEmpty())
            .put("title_font", qOpts.titleFontFamily.orEmpty())
            .put("show_author", qOpts.showAuthor)
            .put("show_chapter", qOpts.showChapter)
            .put("show_date", qOpts.showDate)
            .put("show_seal", qOpts.showBookplate)
        val relTranslationTarget = rPrefs.getString("sync_translation_target", "").orEmpty()
        val relLayoutJa = rPrefs.getString("sync_layout_ja", "").orEmpty()
        return JSONObject()
            .put("ja_furigana", rPrefs.getString("ja_furigana", "").orEmpty())
            .put("word_highlights", hlMode)
            .put("bottom_bar", bbJson)
            .put("official_forms", rPrefs.getBoolean("official_forms", false))
            .put("vn_settings_json", vnJson)
            .put("lang_fonts", langFonts)
            .put("default_fonts", defaultFonts)
            .put("squeeze_punct", current.layout.squeezePunct)
            .put("latin_gap", current.layout.latinGap)
            .put("hyphenation", hyphenWire)
            .put("latin_hyphenation", current.layout.latinHyphenation != LatinHyphenationMode.Off)
            .put("latin_optical_margins", current.layout.latinOpticalMargins)
            .put("ko_breaks", koBreaksWire)
            .put("ko_indent", current.layout.koIndent != KoreanParagraphIndent.None)
            .put("ko_indent_mode", koIndentWire)
            .put("show_ruby", current.layout.showRuby)
            .put("no_paragraph_indent", current.layout.noParagraphIndent)
            .put("highlight_underline", hlUnderline)
            .put("highlight_statuses", hlStatuses)
            .put("quote", quoteJson)
            .apply {
                if (relTranslationTarget.isNotEmpty()) put("translation_target", relTranslationTarget)
                if (relLayoutJa.isNotEmpty()) put("layout_ja", relLayoutJa)
                if (updatedAt > 0L) put("updated_at", updatedAt)
            }
    }

    private fun applyReaderPrefsSyncJson(incoming: JSONObject): Pair<Boolean, ReaderBottomBarSettings?> {
        val rPrefs = appContext.getSharedPreferences("reader", android.content.Context.MODE_PRIVATE)
        var changed = false
        val editor = rPrefs.edit()
        val furi = incoming.optString("ja_furigana", "").trim()
        if (furi.isNotEmpty() && rPrefs.getString("ja_furigana", "") != furi) {
            editor.putString("ja_furigana", furi)
            changed = true
        }
        val hlRaw = incoming.optString("word_highlights", "").trim()
        val mappedHl = when (hlRaw.lowercase()) {
            "off" -> VocabularyHighlightMode.Off
            "unknown", "unknownonly" -> VocabularyHighlightMode.Unknown
            "anki", "byankistatus" -> VocabularyHighlightMode.Anki
            else -> null
        }
        if (mappedHl != null && loadVocabHighlightMode(rPrefs) != mappedHl) {
            editor.putString("vocab_highlight_mode", mappedHl.name)
            changed = true
        }
        if (incoming.has("show_ruby")) {
            val sr = incoming.optBoolean("show_ruby", true)
            if (rPrefs.getBoolean("default_ruby", true) != sr) {
                editor.putBoolean("default_ruby", sr)
                changed = true
            }
        }
        if (incoming.has("no_paragraph_indent")) {
            val ni = incoming.optBoolean("no_paragraph_indent", false)
            if (rPrefs.getBoolean("default_no_paragraph_indent", false) != ni) {
                editor.putBoolean("default_no_paragraph_indent", ni)
                changed = true
            }
        }
        if (incoming.has("highlight_underline")) {
            val nextDec = if (incoming.optBoolean("highlight_underline", true)) {
                VocabularyDecoration.Underline
            } else {
                VocabularyDecoration.Background
            }
            if (loadVocabHighlightDecoration(rPrefs) != nextDec) {
                editor.putString("vocab_highlight_decoration", nextDec.name)
                changed = true
            }
        }
        incoming.optJSONArray("highlight_statuses")?.let { arr ->
            val nextMarks = buildSet {
                for (i in 0 until arr.length()) {
                    when (arr.optString(i, "").trim().lowercase()) {
                        "unseen" -> add(VocabularyMark.Unseen)
                        "new" -> add(VocabularyMark.New)
                        "learning" -> add(VocabularyMark.Learning)
                        "young" -> add(VocabularyMark.Young)
                        "mature" -> add(VocabularyMark.Mature)
                    }
                }
            }
            if (loadVocabAnkiMarks(rPrefs) != nextMarks) {
                editor.putString("vocab_anki_marks", nextMarks.joinToString(",") { it.name })
                changed = true
            }
        }
        if (incoming.has("official_forms")) {
            val of = incoming.optBoolean("official_forms", false)
            if (rPrefs.getBoolean("official_forms", false) != of) {
                editor.putBoolean("official_forms", of)
                changed = true
            }
        }
        val relTarget = incoming.optString("translation_target", "").trim()
        if (relTarget.isNotEmpty() && rPrefs.getString("sync_translation_target", "") != relTarget) {
            editor.putString("sync_translation_target", relTarget)
        }
        val relLayoutJa = incoming.optString("layout_ja", "").trim()
        if (relLayoutJa.isNotEmpty() && rPrefs.getString("sync_layout_ja", "") != relLayoutJa) {
            editor.putString("sync_layout_ja", relLayoutJa)
        }
        if (incoming.has("squeeze_punct")) {
            editor.putBoolean("default_squeeze_punct", incoming.optBoolean("squeeze_punct", true))
            changed = true
        }
        if (incoming.has("latin_gap")) {
            editor.putBoolean("default_latin_gap", incoming.optBoolean("latin_gap", true))
            changed = true
        }
        val kb = incoming.optString("ko_breaks", "").trim().lowercase()
        val mappedKb = when (kb) {
            "auto" -> KoreanLineBreaks.Auto
            "syllables" -> KoreanLineBreaks.Syllables
            "words" -> KoreanLineBreaks.Words
            else -> null
        }
        if (mappedKb != null) {
            editor.putString("default_ko_breaks", mappedKb.name)
            changed = true
        }
        val kiMode = incoming.optString("ko_indent_mode", "").trim().lowercase()
        val mappedKi = when (kiMode) {
            "none" -> KoreanParagraphIndent.None
            "after_heading" -> KoreanParagraphIndent.AfterHeading
            "every_paragraph" -> KoreanParagraphIndent.EveryParagraph
            else -> null
        }
        if (mappedKi != null) {
            editor.putString("default_ko_indent", mappedKi.name)
            changed = true
        } else if (incoming.has("ko_indent")) {
            val ki = if (incoming.optBoolean("ko_indent", false)) KoreanParagraphIndent.EveryParagraph else KoreanParagraphIndent.None
            editor.putString("default_ko_indent", ki.name)
            changed = true
        }
        val vnRaw = incoming.optString("vn_settings_json", "").trim()
        if (vnRaw.startsWith("{")) {
            quietly {
                val vn = JSONObject(vnRaw)
                if (applyVnSettingsToPrefs(rPrefs, editor, vn)) changed = true
            }
        }
        val slotByWire = ReaderTypefaces.SYNC_FONT_SLOTS.associate { it.first to (it.second to it.third) }
        val defaultFontsArr = incoming.optJSONArray("default_fonts")
        if (defaultFontsArr != null && defaultFontsArr.length() > 0) {
            ReaderTypefaces.init(appContext)
            for (i in 0 until defaultFontsArr.length()) {
                val key = defaultFontsArr.optString(i, "").trim()
                val pair = slotByWire[key] ?: continue
                if (ReaderTypefaces.chosen(pair.first, pair.second) != null) {
                    ReaderTypefaces.choose(appContext, pair.first, pair.second, null, fromSync = true)
                    changed = true
                }
                ReaderTypefaces.setRelayed(appContext, key, null)
            }
        }
        val langFontsObj = incoming.optJSONObject("lang_fonts")
        if (langFontsObj != null && langFontsObj.length() > 0) {
            ReaderTypefaces.init(appContext)
            val installedFonts = runCatching { ReaderFontStore(appContext).scan() }.getOrDefault(emptyList())
            for ((wireKey, slot, lang) in ReaderTypefaces.SYNC_FONT_SLOTS) {
                val fam = langFontsObj.optString(wireKey, "").trim()
                if (fam.isNotEmpty()) {
                    val matched = installedFonts.firstOrNull { it.name.equals(fam, ignoreCase = true) }
                    if (matched != null) {
                        if (ReaderTypefaces.chosen(slot, lang)?.family != matched.name) {
                            ReaderTypefaces.choose(appContext, slot, lang, ChosenFont(matched.info.name, matched.info.faces), fromSync = true)
                            changed = true
                        }
                        ReaderTypefaces.setRelayed(appContext, wireKey, null)
                    } else {
                        // Keep the synced font name in relay so local fallback never replaces it on sync.
                        ReaderTypefaces.setRelayed(appContext, wireKey, fam)
                    }
                }
            }
        }
        val hyphWire = incoming.optString("hyphenation", "").trim().lowercase()
        val mappedHyph = when (hyphWire) {
            "auto" -> LatinHyphenationMode.Auto
            "manual" -> LatinHyphenationMode.Manual
            "off" -> LatinHyphenationMode.Off
            else -> null
        }
        if (mappedHyph != null) {
            editor.putBoolean("default_latin_hyphenation", mappedHyph != LatinHyphenationMode.Off)
            editor.putInt("default_latin_hyphenation_mode", mappedHyph.code)
            changed = true
        } else if (incoming.has("latin_hyphenation")) {
            val on = incoming.optBoolean("latin_hyphenation", true)
            val mode = when {
                !on -> LatinHyphenationMode.Off
                rPrefs.getInt("default_latin_hyphenation_mode", 0) == LatinHyphenationMode.Manual.code -> LatinHyphenationMode.Manual
                else -> LatinHyphenationMode.Auto
            }
            editor.putBoolean("default_latin_hyphenation", on)
            editor.putInt("default_latin_hyphenation_mode", mode.code)
            changed = true
        }
        if (incoming.has("latin_optical_margins")) {
            editor.putBoolean("default_latin_optical_margins", incoming.optBoolean("latin_optical_margins", true))
            changed = true
        }
        editor.apply()

        incoming.optJSONObject("quote")?.let { qObj ->
            quietly {
                val qStore = QuoteOptionsStore(appContext)
                val curQ = qStore.load()
                val themeStore = ReaderThemeStore(appContext)
                val nextLayout = when (qObj.optString("layout", "").trim().lowercase()) {
                    "square" -> QuoteLayout.Square
                    "landscape" -> QuoteLayout.Landscape
                    "portrait" -> QuoteLayout.Portrait
                    else -> curQ.layout
                }
                val nextDir = when (qObj.optString("direction", "").trim().lowercase()) {
                    "follow" -> QuoteDirection.Reader
                    "horizontal" -> QuoteDirection.Horizontal
                    "vertical" -> QuoteDirection.Vertical
                    else -> curQ.direction
                }
                val rawTheme = qObj.optString("theme", "").trim()
                val nextTheme = when {
                    rawTheme.isEmpty() -> curQ.themeId
                    rawTheme == "follow" -> null
                    else -> themeStore.popupThemeFromSync(rawTheme).takeIf { it.isNotBlank() }
                }
                val nextQuoteFont = qObj.optString("quote_font", "").trim().takeIf { it.isNotEmpty() }
                val nextTitleFont = qObj.optString("title_font", "").trim().takeIf { it.isNotEmpty() }
                val nextQ = curQ.copy(
                    layout = nextLayout,
                    direction = nextDir,
                    themeId = nextTheme,
                    quoteFontFamily = nextQuoteFont,
                    titleFontFamily = nextTitleFont,
                    showAuthor = if (qObj.has("show_author") && !qObj.isNull("show_author")) qObj.optBoolean("show_author", curQ.showAuthor) else curQ.showAuthor,
                    showChapter = if (qObj.has("show_chapter") && !qObj.isNull("show_chapter")) qObj.optBoolean("show_chapter", curQ.showChapter) else curQ.showChapter,
                    showDate = if (qObj.has("show_date") && !qObj.isNull("show_date")) qObj.optBoolean("show_date", curQ.showDate) else curQ.showDate,
                    showBookplate = if (qObj.has("show_seal") && !qObj.isNull("show_seal")) qObj.optBoolean("show_seal", curQ.showBookplate) else curQ.showBookplate,
                )
                if (nextQ != curQ) {
                    qStore.save(nextQ, recordSyncTs = false)
                    changed = true
                }
            }
        }

        var nextBar: ReaderBottomBarSettings? = null
        val bbRaw = incoming.optString("bottom_bar", "").trim()
        if (bbRaw.startsWith("{")) {
            quietly {
                val b = JSONObject(bbRaw)
                val cur = trackerStore.loadBottomBar()
                val parsed = cur.copy(
                    pageNumber = b.optBoolean("page_number", cur.pageNumber),
                    goalBar = b.optBoolean("goal_bar", cur.goalBar),
                    sessionTime = b.optBoolean("session_time", cur.sessionTime),
                    sessionChars = b.optBoolean("session_chars", cur.sessionChars),
                    sessionSpeed = b.optBoolean("session_speed", cur.sessionSpeed),
                    chapterTimeLeft = b.optBoolean("chapter_time_left", cur.chapterTimeLeft),
                    bookTimeLeft = b.optBoolean("book_time_left", cur.bookTimeLeft),
                    chapterChars = b.optBoolean("chapter_chars", cur.chapterChars),
                    bookChars = b.optBoolean("book_chars", cur.bookChars),
                    chapterPercent = b.optBoolean("chapter_percent", cur.chapterPercent),
                    bookPercent = b.optBoolean("book_percent", cur.bookPercent),
                )
                if (parsed != cur) {
                    trackerStore.saveBottomBar(parsed)
                    nextBar = parsed
                    changed = true
                }
            }
        }
        return changed to nextBar
    }

    private fun exportReadingSpeedsSyncJson(updatedAt: Long): JSONObject {
        val shelfPrefs = libraryMetaStore.loadPreferences()
        val styleWeight = styleWeight()
        return trackerSettings.syncSpeeds()
            // Only a weight the computer sent: a made-up one would replace the computer's own.
            .apply { if (styleWeight != null) put("style_weight_hundredths", (styleWeight * 100).roundToInt()) }
            .put("match_script_variants", vocabulary.matchScriptVariants)
            .put("match_word_forms", vocabulary.matchWordForms)
            .put("read_mark_percent", shelfPrefs.readPercent)
            .put("read_mark_min_count", shelfPrefs.readMinCount)
            .apply { if (updatedAt > 0L) put("updated_at", updatedAt) }
    }

    private fun applyReadingSpeedsSyncJson(incoming: JSONObject): ReadingTrackerSettings? {
        val cur = trackerStore.load()
        val next = cur.withSyncedSpeeds(incoming)
        var changed = false
        if (next != cur) {
            trackerStore.save(next)
            changed = true
        }
        if (incoming.has("match_script_variants")) {
            val v = vocabStore.load()
            val nextMatch = incoming.optBoolean("match_script_variants", v.matchScriptVariants)
            if (nextMatch != v.matchScriptVariants) {
                vocabStore.setMatchingRules(nextMatch, v.matchWordForms)
                changed = true
            }
        }
        // Absent from versions without the setting: leave it as it is.
        if (incoming.has("match_word_forms")) {
            val v = vocabStore.load()
            val forms = incoming.optBoolean("match_word_forms", v.matchWordForms)
            if (forms != v.matchWordForms) {
                vocabStore.setMatchingRules(v.matchScriptVariants, forms)
                changed = true
            }
        }
        if (incoming.has("style_weight_hundredths")) {
            val sw = incoming.optInt("style_weight_hundredths", 100).coerceIn(0, 300)
            val sp = appContext.getSharedPreferences("reading_stats", Context.MODE_PRIVATE)
            if (sp.getInt("style_weight_hundredths", -1) != sw) {
                sp.edit().putInt("style_weight_hundredths", sw).apply()
                changed = true
            }
        }
        val pct = incoming.optInt("read_mark_percent", 0)
        val minC = incoming.optInt("read_mark_min_count", 0)
        if (pct in 1..100 && minC in 1..999) {
            val sp = libraryMetaStore.loadPreferences()
            if (sp.readPercent != pct || sp.readMinCount != minC) {
                libraryMetaStore.saveReadRule(minC, pct)
                changed = true
            }
        }
        return if (changed) next else null
    }

    private fun exportMascotSoundSyncJson(updatedAt: Long): JSONObject {
        val mp = MascotPrefs.load(appContext)
        val enabled = mascotEnabled(appContext)
        val goalSoundName = if (GoalClipStore(appContext).hasCustom) "goal-sound.opus" else ""
        return JSONObject()
            .put("enabled", enabled)
            .put("design", mp.design.toString())
            .put("shuffle", mp.shuffle)
            .put("in_reader", mp.inReader)
            .put("night_start_hour", (mp.nightStart / 60).coerceIn(0, 23))
            .put("night_end_hour", (mp.nightEnd / 60).coerceIn(0, 23))
            .put("night_start_mins", mp.nightStart.coerceIn(0, 1439))
            .put("night_end_mins", mp.nightEnd.coerceIn(0, 1439))
            .put("shuffle_every", mp.every.coerceAtLeast(0))
            .put("goal_sound_name", goalSoundName)
            .apply { if (updatedAt > 0L) put("updated_at", updatedAt) }
    }

    private fun applyMascotSoundSyncJson(incoming: JSONObject) {
        val rPrefs = appContext.getSharedPreferences("reader", android.content.Context.MODE_PRIVATE)
        val design = incoming.optString("design", "").toIntOrNull()?.coerceIn(1, MASCOT_DESIGNS)
        rPrefs.edit().apply {
            if (incoming.has("enabled")) putBoolean("mascot", incoming.optBoolean("enabled", true))
            if (design != null) putInt("mascot_design", design)
            if (incoming.has("shuffle")) putBoolean("mascot_shuffle", incoming.optBoolean("shuffle", false))
            if (incoming.has("in_reader")) putBoolean("mascot_in_reader", incoming.optBoolean("in_reader", true))
            if (incoming.has("night_start_mins") && !incoming.isNull("night_start_mins")) {
                putInt("mascot_night", incoming.optInt("night_start_mins", 18 * 60).coerceIn(0, 1439))
            } else if (incoming.has("night_start_hour")) {
                putInt("mascot_night", incoming.optInt("night_start_hour", 18).coerceIn(0, 23) * 60)
            }
            if (incoming.has("night_end_mins") && !incoming.isNull("night_end_mins")) {
                putInt("mascot_night_end", incoming.optInt("night_end_mins", 6 * 60).coerceIn(0, 1439))
            } else if (incoming.has("night_end_hour")) {
                putInt("mascot_night_end", incoming.optInt("night_end_hour", 6).coerceIn(0, 23) * 60)
            }
            if (incoming.has("shuffle_every") && !incoming.isNull("shuffle_every")) {
                putInt("mascot_shuffle_every", incoming.optInt("shuffle_every", 0).coerceAtLeast(0))
            }
        }.apply()
    }

    private fun exportColumnLayoutSyncJson(updatedAt: Long): JSONObject? {
        val cols = libraryMetaStore.loadCustomColumns().columns
        if (cols.isEmpty()) return null
        val order = JSONArray(cols.map { it.layoutKey() })
        val hidden = JSONArray(cols.filter { !it.showOnShelf }.map { it.layoutKey() })
        return JSONObject()
            .put("column_order", order)
            .put("hidden_columns", hidden)
            .apply { if (updatedAt > 0L) put("updated_at", updatedAt) }
    }

    private fun applyColumnLayoutSyncJson(incoming: JSONObject): CustomColumnsState? {
        fun keys(name: String): List<String> {
            val array = incoming.optJSONArray(name) ?: return emptyList()
            return List(array.length()) { array.getString(it) }
        }
        return libraryMetaStore.applyColumnLayout(keys("column_order"), keys("hidden_columns").toSet())
    }

    private fun exportShortcutsSyncJson(updatedAt: Long): JSONObject? {
        val rPrefs = appContext.getSharedPreferences("reader", android.content.Context.MODE_PRIVATE)
        val map = loadReaderKeymap(rPrefs)
        val obj = JSONObject()
        for ((cmd, key) in map) {
            if (key != cmd.default) {
                obj.put("android:${cmd.name}", key?.let { "${it.code}:${it.modifiers}" }.orEmpty())
            }
        }
        if (obj.length() == 0 && updatedAt <= 0L) return null
        return JSONObject()
            .put("android_reader_shortcuts", obj)
            .apply {
                if (updatedAt > 0L) {
                    put("android_updated_at", updatedAt)
                    put("updated_at", updatedAt)
                }
            }
    }

    private fun applyShortcutsSyncJson(incoming: JSONObject) {
        val rPrefs = appContext.getSharedPreferences("reader", android.content.Context.MODE_PRIVATE)
        val obj = incoming.optJSONObject("android_reader_shortcuts")
            ?: incoming.optJSONObject("reader_shortcuts")
            ?: return
        val cur = loadReaderKeymap(rPrefs).toMutableMap()
        var changed = false
        for (cmd in ReaderCommand.entries) {
            val keyName = "android:${cmd.name}"
            val raw = obj.optString(keyName, "")
            val parsed = if (!obj.has(keyName)) {
                if (!incoming.has("android_reader_shortcuts")) continue
                cmd.default
            } else if (raw.isBlank()) null else {
                val code = raw.substringBefore(':').toIntOrNull()
                val mod = raw.substringAfter(':', "0").toIntOrNull()
                if (code != null && mod != null) ReaderKey(code, mod) else cur[cmd]
            }
            if (cur[cmd] != parsed) {
                cur[cmd] = parsed
                changed = true
            }
        }
        if (changed) saveReaderKeymap(rPrefs, cur)
    }

    private fun exportDictManifestSyncJson(updatedAt: Long): JSONObject? {
        val list = dictStore.list()
        if (list.isEmpty()) return null
        val arr = JSONArray()
        for (d in list.take(MaxLanDictionaries)) {
            arr.put(
                JSONObject()
                    .put("title", d.title)
                    .put("revision", d.revision)
                    .put("update_url", d.indexUrl)
                    .put("lang", d.effectiveLanguage.ifBlank { d.sourceLanguage }),
            )
        }
        return JSONObject()
            .put("entries", arr)
            .apply { if (updatedAt > 0L) put("updated_at", updatedAt) }
    }

    private fun exportTtsPrefsSyncJson(updatedAt: Long): JSONObject =
        buildTtsPrefsSyncJson(readAloudConfig, updatedAt, loadTtsSyncRelay(appContext))

    private fun applyTtsPrefsSyncJson(incoming: JSONObject): ReadAloudConfig? {
        val cur = audioStore.loadConfig()
        val prevRelay = loadTtsSyncRelay(appContext)
        val (next, nextRelay) = parseTtsPrefsSyncJson(incoming, cur, prevRelay)
        saveTtsSyncRelay(appContext, nextRelay)
        if (next == cur) return null
        audioStore.saveConfig(next)
        return next
    }

    private fun bookStyleRatingsFile(): File = File(appContext.filesDir, "book-style-ratings.json")

    internal fun loadBookStyleRatingInfos(): Map<String, BookStyleRatingInfo> {
        val f = bookStyleRatingsFile()
        if (!f.isFile) return emptyMap()
        return runCatching {
            readBookStyleRatings(JSONObject(f.readText(Charsets.UTF_8)), styleWeight())
        }.getOrDefault(emptyMap())
    }

    internal fun loadBookStyleRatings(): Map<String, Double> =
        loadBookStyleRatingInfos().mapValues { it.value.score }

    /** The computer's style weight, or null when none has been synced yet. */
    internal fun styleWeight(): Float? =
        appContext.getSharedPreferences("reading_stats", Context.MODE_PRIVATE)
            .getInt("style_weight_hundredths", -1)
            .takeIf { it >= 0 }
            ?.let { it.coerceAtMost(300) / 100f }

    private fun exportBookStyleRatingsSyncJson(): JSONObject? {
        val f = bookStyleRatingsFile()
        if (!f.isFile) return null
        val root = JSONObject(f.readText(Charsets.UTF_8))
        return if ((root.optJSONObject("books")?.length() ?: 0) > 0 || (root.optJSONObject("ratings")?.length() ?: 0) > 0) root else null
    }

    private fun mergeBookStyleRatingsSyncJson(incoming: JSONObject): Boolean {
        val f = bookStyleRatingsFile()
        val localRaw = if (f.isFile) f.readText(Charsets.UTF_8) else "{}"
        val res = syncMergeBookStyleRatingsJson(localRaw, incoming.toString())
        if (!res.changed) return false
        writeFileAtomically(f, res.json)
        return true
    }

    private fun userDictOverridesFile(): File = File(appContext.filesDir, "user-dict-overrides.json")

    private fun exportUserDictOverridesSyncJson(): JSONObject? {
        val f = userDictOverridesFile()
        if (!f.isFile) return null
        val root = JSONObject(f.readText(Charsets.UTF_8))
        return if ((root.optJSONObject("entries")?.length() ?: 0) > 0) root else null
    }

    private fun mergeUserDictOverridesSyncJson(incoming: JSONObject): Boolean {
        val f = userDictOverridesFile()
        val localRaw = if (f.isFile) f.readText(Charsets.UTF_8) else "{}"
        val res = syncMergeUserDictOverridesJson(localRaw, incoming.toString())
        if (!res.changed) return false
        writeFileAtomically(f, res.json)
        return true
    }

    private fun exportAppAppearanceSyncJson(updatedAt: Long): JSONObject {
        val rPrefs = appContext.getSharedPreferences("reader", Context.MODE_PRIVATE)
        val appearance = Appearance.saved(rPrefs.getString("app_appearance", null))
        val wireTheme = when (appearance) {
            Appearance.YeduSystem -> "yedu_system"
            Appearance.YeduDay -> "yedu_day"
            Appearance.YeduNight -> "yedu_night"
            Appearance.MatchaLinen -> "matcha_linen"
            Appearance.ApricotTea -> "apricot_tea"
            Appearance.System -> "system"
            Appearance.Light -> "light"
            Appearance.Dark -> "dark"
            Appearance.Frappe -> "frappe"
            Appearance.Macchiato -> "macchiato"
        }
        val mp = MascotPrefs.load(appContext)
        return JSONObject()
            .put("app_theme", wireTheme)
            .put("seasonal_effects", rPrefs.getBoolean(SEASONAL_EFFECTS, true))
            .put("mascot_scale_hundredths", (mp.scaleStep.coerceIn(MASCOT_SCALE_MIN, MASCOT_SCALE_MAX) * 50).coerceIn(50, 250))
            .put("mascot_night_mins", mp.nightStart.coerceIn(0, 1439))
            .put("mascot_night_end_mins", mp.nightEnd.coerceIn(0, 1439))
            .apply {
                val (x, y) = mp.positionTenths(MascotPrefs.room(appContext, mp.scaleStep))
                put("mascot_pos_x_tenths", x)
                put("mascot_pos_y_tenths", y)
                if (updatedAt > 0L) put("updated_at", updatedAt)
            }
    }

    private fun applyAppAppearanceSyncJson(incoming: JSONObject): Boolean {
        val rPrefs = appContext.getSharedPreferences("reader", Context.MODE_PRIVATE)
        var changed = false
        val editor = rPrefs.edit()
        val wire = incoming.optString("app_theme", "").trim().lowercase()
        val target = when (wire) {
            "yedu_system" -> Appearance.YeduSystem
            "yedu_day" -> Appearance.YeduDay
            "yedu_night" -> Appearance.YeduNight
            "matcha_linen" -> Appearance.MatchaLinen
            "apricot_tea" -> Appearance.ApricotTea
            "system" -> Appearance.System
            "light" -> Appearance.Light
            "dark" -> Appearance.Dark
            "frappe" -> Appearance.Frappe
            "macchiato" -> Appearance.Macchiato
            else -> null
        }
        if (target != null && rPrefs.getString("app_appearance", null) != target.name) {
            editor.putString("app_appearance", target.name)
            changed = true
        }
        if (incoming.has("seasonal_effects") && !incoming.isNull("seasonal_effects")) {
            val se = incoming.optBoolean("seasonal_effects", true)
            if (rPrefs.getBoolean(SEASONAL_EFFECTS, true) != se) {
                editor.putBoolean(SEASONAL_EFFECTS, se)
                changed = true
            }
        }
        if (incoming.has("mascot_scale_hundredths") && !incoming.isNull("mascot_scale_hundredths")) {
            val raw = incoming.optInt("mascot_scale_hundredths", 100).coerceIn(50, 250)
            val step = ((raw + 25) / 50).coerceIn(MASCOT_SCALE_MIN, MASCOT_SCALE_MAX)
            if (rPrefs.getInt("mascot_scale", MASCOT_SCALE_DEFAULT) != step) {
                editor.putInt("mascot_scale", step)
                changed = true
            }
        }
        if (incoming.has("mascot_pos_x_tenths") && !incoming.isNull("mascot_pos_x_tenths") &&
            incoming.has("mascot_pos_y_tenths") && !incoming.isNull("mascot_pos_y_tenths")
        ) {
            // Only tenths travel: a place that rounds to them is the same one.
            val mp = MascotPrefs.load(appContext)
            val room = MascotPrefs.room(appContext, mp.scaleStep)
            val tenths = incoming.getInt("mascot_pos_x_tenths").coerceIn(0, 10) to
                incoming.getInt("mascot_pos_y_tenths").coerceIn(0, 10)
            if (mp.positionTenths(room) != tenths) {
                val (x, y) = MascotPrefs.offsetOf(tenths, room)
                editor.putFloat("mascot_offset_x", x)
                editor.putFloat("mascot_offset_y", y)
                changed = true
            }
        }
        // The night comes with "mascot_sound", which is dated by it.
        if (changed) editor.apply()
        return changed
    }

    suspend fun exportSavedItems(book: ImportedBook): List<LanSavedItem> =
        ReaderSavedItems.readBookSavedItems(appContext, book.positionKey)
            .take(MaxLanSavedItemsPerBook)
            .map {
                LanSavedItem(
                    id = it.id,
                    spine = it.position.chapter,
                    start = it.position.offset,
                    end = it.endOffset,
                    passage = it.passage,
                    note = it.note,
                    updatedAt = it.updatedAt,
                )
            }

    suspend fun mergeSavedItems(bookId: String, incoming: List<LanSavedItem>): Boolean {
        val book = withContext(Dispatchers.Main) { books.firstOrNull { it.id == bookId } }
        val key = book?.positionKey ?: bookId
        val deleted = withContext(Dispatchers.IO) {
            tombstonesStore.load().synced.deletedSavedItems[bookId].orEmpty()
        }
        val mapped = incoming.map {
            ReaderSavedItem(
                position = ReaderPosition(it.spine, it.start),
                endOffset = it.end,
                passage = it.passage,
                note = it.note,
                id = it.id,
                updatedAt = it.updatedAt,
            )
        }
        return ReaderSavedItems.mergeBookSavedItems(appContext, key, mapped, deleted)
    }

    /** The newest [max] of them. */
    suspend fun exportSyncSessions(max: Int = MaxLanSessions): List<LanSyncSession> = withContext(Dispatchers.IO) {
        val seenIds = hashSetOf<String>()
        stats.allSessions()
            .filter { it.bookId.length == 64 && it.bookId.all { c -> c in '0'..'9' || c in 'a'..'f' } }
            .takeLast(max)
            .mapIndexed { idx, it ->
                val startedSecs = (it.startedMs / 1000L).coerceAtLeast(0L)
                val endedSecs = (it.endedMs / 1000L).coerceAtLeast(startedSecs)
                val validId = it.id.isNotBlank() &&
                    it.id.encodeToByteArray().size <= 64 &&
                    !it.id.any(Char::isISOControl) &&
                    seenIds.add(it.id)
                val safeId = if (validId) {
                    it.id
                } else {
                    val prefix = it.bookId.take(12)
                    val base = "a-$prefix-$startedSecs-$endedSecs-$idx".let { b ->
                        if (b.encodeToByteArray().size <= 56) b else "a-$prefix-$idx"
                    }
                    var candidate = base
                    var suffix = 2
                    while (!seenIds.add(candidate)) {
                        candidate = "$base-$suffix"
                        suffix++
                    }
                    candidate
                }
                val audioMs = if (it.audioSeconds.isFinite()) {
                    (it.audioSeconds.coerceIn(0.0, 86_400.0 * 7.0) * 1000.0).toLong()
                        .coerceIn(0L, 86_400_000L * 7L)
                } else {
                    0L
                }
                val langCode = normalizeVocabLang(it.lang.ifBlank { if (it.korean) "ko" else "zh" })
                LanSyncSession(
                    id = safeId,
                    bookId = it.bookId,
                    bookTitle = truncateUtf8Bytes(it.bookTitle, 512),
                    korean = langCode == "ko",
                    dayEpoch = it.dayEpoch,
                    startedSecs = startedSecs,
                    endedSecs = endedSecs,
                    readSecs = it.seconds.coerceIn(0, 86_400 * 7),
                    readChars = it.chars.toLong().coerceIn(0L, 50_000_000L),
                    listenSecs = it.listenSeconds.coerceIn(0, 86_400 * 7),
                    listenChars = it.listenChars.toLong().coerceIn(0L, 50_000_000L),
                    pageTurns = it.pageTurns.coerceAtLeast(0),
                    audioSecsMs = audioMs,
                    audioChars = it.audioChars.toLong().coerceIn(0L, 50_000_000L),
                    lang = langCode,
                    startProgressBps = it.startProgress?.takeIf { p -> p.isFinite() }?.let { p ->
                        (p.coerceIn(0f, 1f) * 10_000f).roundToInt().coerceIn(0, 10_000)
                    },
                    endProgressBps = it.endProgress?.takeIf { p -> p.isFinite() }?.let { p ->
                        (p.coerceIn(0f, 1f) * 10_000f).roundToInt().coerceIn(0, 10_000)
                    },
                )
            }
    }

    suspend fun mergeSyncSessions(incoming: List<LanSyncSession>): Int = withContext(Dispatchers.IO) {
        val syncedTombstones = tombstonesStore.load().synced
        val records = incoming.mapNotNull {
            if (syncedTombstones.isSessionDeleted(it.id)) return@mapNotNull null
            val targetBookId = syncedTombstones.resolveRekeyTarget(it.bookId) ?: it.bookId
            val cutoff = maxOf(
                syncedTombstones.sessionCutoffMs(it.bookId),
                syncedTombstones.sessionCutoffMs(targetBookId),
            )
            val endMs = maxOf(it.endedSecs, it.startedSecs) * 1000L
            if (cutoff > 0L && endMs <= cutoff) return@mapNotNull null
            val langCode = normalizeVocabLang(it.lang ?: if (it.korean) "ko" else "zh")
            ReadingSessionRecord(
                id = it.id,
                bookId = targetBookId,
                bookTitle = it.bookTitle,
                korean = langCode == "ko",
                dayEpoch = it.dayEpoch,
                startedMs = it.startedSecs * 1000L,
                endedMs = it.endedSecs * 1000L,
                seconds = it.readSecs.coerceAtLeast(0),
                chars = it.readChars.coerceAtMost(Int.MAX_VALUE.toLong()).toInt().coerceAtLeast(0),
                pageTurns = it.pageTurns.coerceAtLeast(0),
                listenSeconds = it.listenSecs.coerceAtLeast(0),
                listenChars = it.listenChars.coerceAtMost(Int.MAX_VALUE.toLong()).toInt().coerceAtLeast(0),
                audioSeconds = (it.audioSecsMs / 1000.0).coerceAtLeast(0.0),
                audioChars = it.audioChars.coerceAtMost(Int.MAX_VALUE.toLong()).toInt().coerceAtLeast(0),
                lang = langCode,
                startProgress = it.startProgressBps?.takeIf { b -> b in 0..10_000 }?.let { b -> b / 10_000f },
                endProgress = it.endProgressBps?.takeIf { b -> b in 0..10_000 }?.let { b -> b / 10_000f },
            )
        }
        val count = stats.mergeSessions(records)
        history.reconcile()
        if (count > 0) {
            val ts = trackerSettings
            val todayEpoch = localReadingDayEpoch(ts.dayStartHour)
            val today = stats.todaySummary(
                todayEpoch = todayEpoch,
                goalListening = ts.goalListening,
            )
            val secs = stats.allBookSeconds()
            val allTime = stats.allTimeTotals()
            val speeds = loadMeasuredSpeeds(ts.speedAudio, todayEpoch)
            withContext(Dispatchers.Main) {
                todayStats = today
                allTimeTotals = allTime
                bookSeconds = secs
                measuredCpmByLang = speeds
                statsVersion++
            }
        }
        count
    }

    fun cachedSession(book: ImportedBook): NativeBookSession? {
        val key = book.sessionKey
        return synchronized(sessionLock) {
            if (cachedSessionKey == key) cachedSession else LastBook.take(key, wait = false)?.also { keepSession(key, it) }
        }
    }

    /** Under [sessionLock]. */
    private fun keepSession(key: String, session: NativeBookSession) {
        cachedSession?.reader?.destroy()
        cachedSessionKey = key
        cachedSession = session
    }

    fun openSession(book: ImportedBook): NativeBookSession {
        val key = book.sessionKey
        synchronized(sessionLock) {
            if (cachedSessionKey == key) {
                cachedSession?.let { return it }
            }
            val created = LastBook.take(key, wait = true) ?: NativeBookSession(book.open(), key)
            keepSession(key, created)
            StartSteps.mark("book")
            return created
        }
    }

    private fun closeCachedSession(bookId: String? = null) {
        synchronized(sessionLock) {
            if (bookId == null || cachedSessionKey?.startsWith("$bookId/") == true) {
                cachedSession?.reader?.destroy()
                cachedSession = null
                cachedSessionKey = null
            }
        }
        if (bookId != null) NativeBookSession.evict("$bookId/")
    }

    private val livePlaces = java.util.concurrent.ConcurrentHashMap<String, Pair<ImportedBook, ImportedPlace>>()
    private var pendingSavePlaceJob: kotlinx.coroutines.Job? = null

    fun currentPlace(bookId: String): ImportedPlace? = livePlaces[bookId]?.second ?: places[bookId]

    fun flushLivePlace(bookId: String) {
        val (book, pending) = livePlaces.remove(bookId) ?: return
        if (pendingSavePlaceJob?.isActive == true) {
            pendingSavePlaceJob?.cancel()
            pendingSavePlaceJob = null
            storage.savePlace(book, pending, commit = true)
        }
        if (places[bookId] != pending) {
            places = places + (bookId to pending)
        }
        unhideFromRecent(bookId)
    }

    fun flushAllLivePlaces() {
        val pendingIds = livePlaces.keys.toList()
        if (pendingIds.isEmpty()) return
        pendingSavePlaceJob?.cancel()
        pendingSavePlaceJob = null
        for (bookId in pendingIds) {
            val (book, pending) = livePlaces.remove(bookId) ?: continue
            storage.savePlace(book, pending, commit = true)
            if (places[bookId] != pending) {
                places = places + (bookId to pending)
            }
            unhideFromRecent(bookId)
        }
    }

    fun savePosition(
        book: ImportedBook,
        position: SourcePosition,
        progress: Int,
        openedAt: Long,
        immediate: Boolean = false,
        passage: LanPassage? = null,
    ) {
        val previous = livePlaces[book.id]?.second ?: places[book.id]
        val moved = previous == null || previous.position != position
        val effectiveTime = if (moved) {
            maxOf(openedAt, previous?.openedAt ?: 0L)
        } else {
            previous.openedAt.takeIf { it > 0L } ?: openedAt
        }
        val effectivePassage = passage ?: previous?.takeIf { !moved }?.passage
        if (!immediate && !moved && previous.progress == progress && effectivePassage == previous.passage) {
            return
        }
        val revision = previous?.takeIf { !moved }?.revision ?: newPlaceRevision()
        val history = appendPlaceHistory(previous?.history.orEmpty(), previous?.base)
        val place = ImportedPlace(
            position = position,
            progress = progress,
            openedAt = effectiveTime,
            revision = revision,
            base = previous?.base,
            history = history,
            passage = effectivePassage,
            pendingRelocate = false,
        )
        livePlaces[book.id] = book to place
        if (immediate) {
            pendingSavePlaceJob?.cancel()
            pendingSavePlaceJob = null
            storage.savePlace(book, place, commit = true)
            livePlaces.remove(book.id, book to place)
            if (places[book.id] != place) places = places + (book.id to place)
            unhideFromRecent(book.id)
        } else {
            pendingSavePlaceJob?.cancel()
            pendingSavePlaceJob = viewModelScope.launch(Dispatchers.IO) {
                kotlinx.coroutines.delay(250)
                storage.savePlace(book, place, commit = true)
            }
        }
    }

    private fun syncDuChineseEditionsFromBooks(
        bookList: List<ImportedBook>,
        currentEditions: Map<String, CatalogueEditionRecord>,
    ): Map<String, CatalogueEditionRecord> {
        val validBookIds = bookList.mapTo(HashSet()) { it.id }
        var updated = currentEditions
        val knownBookIds = currentEditions.values
            .filter { it.bookId in validBookIds }
            .mapTo(HashSet()) { it.bookId }
        for (book in bookList) {
            if (book.format != ImportFormat.EPUB || !book.document.isFile) continue
            val hasAudioNow = audioStore.hasNativeChapterAudio(book.id)
            if (book.id in knownBookIds) {
                // If native audio arrived later via sync, upgrade the edition's hasAudio flag.
                val existingEntry = updated.entries.firstOrNull { it.value.bookId == book.id }
                if (existingEntry != null && hasAudioNow && !existingEntry.value.hasAudio) {
                    updated = cataloguesStore.recordEdition(
                        existingEntry.key,
                        existingEntry.value.copy(hasAudio = true),
                    )
                }
                continue
            }
            val key = runCatching { epubDuchineseKey(book.document.absolutePath) }.getOrNull() ?: continue
            val existing = updated[key]
            if (existing == null || existing.bookId !in validBookIds) {
                updated = cataloguesStore.recordEdition(
                    key,
                    CatalogueEditionRecord(
                        bookId = book.id,
                        updatedAt = System.currentTimeMillis(),
                        chapterCount = book.chapterCount.coerceAtLeast(1),
                        hasAudio = hasAudioNow,
                    ),
                )
            }
        }
        return updated
    }

    private suspend fun registerDuChineseBookIfNeeded(book: ImportedBook) {
        if (book.format != ImportFormat.EPUB || !book.document.isFile) return
        val key = runCatching { epubDuchineseKey(book.document.absolutePath) }.getOrNull() ?: return
        val hasAudio = audioStore.hasNativeChapterAudio(book.id)
        val updated = cataloguesStore.recordEdition(
            key,
            CatalogueEditionRecord(
                bookId = book.id,
                updatedAt = System.currentTimeMillis(),
                chapterCount = book.chapterCount.coerceAtLeast(1),
                hasAudio = hasAudio,
            ),
        )
        withContext(Dispatchers.Main) {
            catalogueEditions = updated
        }
    }

    suspend fun receive(
        offer: LanOffer,
        input: IncomingBook,
        options: ImportOptions?,
        analyzeNow: Boolean = true,
        manualDownload: Boolean = false,
    ): ImportedBook {
        val book = storage.receive(offer, input, options)
        if (manualDownload) {
            tombstonesStore.recordBookAddedManual(book.id)
        } else {
            tombstonesStore.recordBookSyncedImport(book.id, offer.addedAt)
        }
        registerDuChineseBookIfNeeded(book)
        withContext(Dispatchers.Main) {
            if (books.none { it.id == book.id }) books = books + book
        }
        followReplacements()
        if (analyzeNow) {
            viewModelScope.launch { ensureBookProfile(book) }
        }
        return book
    }

    internal enum class ApplyOptionsResult { Applied, KeptLocal, MissingBook }

    suspend fun applyOptionsResult(id: String, options: ImportOptions, incomingUpdatedAt: Long = 0L): ApplyOptionsResult {
        val book = withContext(Dispatchers.Main) { books.firstOrNull { it.id == id } } ?: return ApplyOptionsResult.MissingBook
        val localTs = getBookMetaTs("options", id)
        if (incomingUpdatedAt > 0L) {
            if (incomingUpdatedAt < localTs) return ApplyOptionsResult.KeptLocal
            touchBookMetaTs("options", id, incomingUpdatedAt)
        } else if (localTs > 0L) {
            // Untimestamped remote options must not clobber explicitly timestamped local options.
            return ApplyOptionsResult.KeptLocal
        }
        if (book.options == options) return ApplyOptionsResult.Applied
        val updated = storage.update(book, options, getBookMetaTs("title", id) > 0L, getBookMetaTs("author", id) > 0L)
        closeCachedSession(id)
        val place = storage.place(updated)
        withContext(Dispatchers.Main) {
            books = books.map { if (it.id == id) updated else it }
            places = if (place == null) places - id else places + (id to place)
            shelfSummaries = shelfSummaries - id
        }
        viewModelScope.launch { ensureBookProfile(updated) }
        return ApplyOptionsResult.Applied
    }

    suspend fun applyOptions(id: String, options: ImportOptions, incomingUpdatedAt: Long = 0L): Boolean =
        applyOptionsResult(id, options, incomingUpdatedAt) == ApplyOptionsResult.Applied

    internal data class PlaceReceiveRequest(
        val offer: LanOffer,
        val expected: ImportedPlace?,
        val sourceDevice: String? = null,
    )

    suspend fun receivePlace(offer: LanOffer, expected: ImportedPlace?, sourceDevice: String? = null): Boolean =
        offer.id in receivePlaces(listOf(PlaceReceiveRequest(offer, expected, sourceDevice)))

    /**
     * Accept a batch of synced reading positions without opening any book files on disk.
     * Incoming [LanPassage] excerpts are persisted with `pendingRelocate = true` and
     * verified lazily on the first time each book is actually opened.
     * Returns the set of book IDs whose positions were applied.
     */
    suspend fun receivePlaces(requests: List<PlaceReceiveRequest>): Set<String> {
        if (requests.isEmpty()) return emptySet()
        val (bookMap, prevPortables) = withContext(Dispatchers.Main) {
            val bMap = books.associateBy { it.id }
            val pMap = requests.mapNotNull { req ->
                currentPlace(req.offer.id)?.portable?.let { req.offer.id to it }
            }.toMap()
            bMap to pMap
        }
        val nowMs = System.currentTimeMillis()
        val leftCandidates = mutableListOf<LeftPlace>()
        val pendingUpdates = linkedMapOf<String, Pair<ImportedBook, ImportedPlace>>()
        val appliedIds = linkedSetOf<String>()

        withContext(Dispatchers.Main) {
            for (req in requests) {
                val incoming = req.offer.place ?: continue
                val book = bookMap[req.offer.id] ?: continue
                if (incoming.position.spine >= book.chapterCount.toUInt()) continue
                val current = currentPlace(req.offer.id)
                if (current?.revision != req.expected?.revision) continue
                val progress = when {
                    incoming.finished -> 100
                    incoming.progressBps != null -> (incoming.progressBps / 100).coerceIn(0, 100)
                    current?.position == incoming.position -> current.progress
                    else -> (100L * incoming.position.spine.toLong() / book.chapterCount.coerceAtLeast(1)).toInt()
                }
                val mergedHistory = appendPlaceHistory(
                    appendPlaceHistory(incoming.history, incoming.base),
                    incoming.revision,
                )
                val effectiveOpenedAt = if (incoming.updatedAt > 0L) {
                    incoming.updatedAt
                } else {
                    current?.openedAt ?: nowMs
                }
                val place = ImportedPlace(
                    position = incoming.position,
                    progress = progress,
                    openedAt = effectiveOpenedAt,
                    revision = incoming.revision,
                    base = incoming.revision,
                    history = mergedHistory,
                    passage = incoming.passage,
                    pendingRelocate = incoming.passage != null,
                )
                if (req.sourceDevice != null) {
                    LeftPlace.of(
                        prevPortables[req.offer.id],
                        incoming,
                        req.offer.id,
                        book.title,
                        req.sourceDevice,
                        nowMs,
                    )?.let(leftCandidates::add)
                }
                pendingUpdates[book.id] = book to place
                appliedIds += book.id
            }
            if (pendingUpdates.isNotEmpty()) {
                val updatedMap = HashMap<String, ImportedPlace>(places.size + pendingUpdates.size).apply {
                    putAll(places)
                    for ((id, pair) in pendingUpdates) put(id, pair.second)
                }
                places = updatedMap
            }
        }

        if (pendingUpdates.isNotEmpty()) {
            withContext(Dispatchers.IO) {
                storage.savePlacesBatch(pendingUpdates.values.toList())
            }
        }
        if (leftCandidates.isNotEmpty()) {
            val nextLeft = withContext(Dispatchers.IO) {
                var latest = leftPlaces
                for (left in leftCandidates) {
                    latest = leftPlacesStore.add(left)
                }
                latest
            }
            withContext(Dispatchers.Main) { leftPlaces = nextLeft }
        }
        return appliedIds
    }

    /** Clear `pendingRelocate` after opening a lazily synced book and relocating its position. */
    fun finishRelocate(
        book: ImportedBook,
        originalRevision: String,
        resolved: SourcePosition,
        freshPassage: LanPassage?,
    ) {
        val current = currentPlace(book.id) ?: return
        if (current.revision != originalRevision) return
        val updated = current.copy(
            position = resolved,
            passage = freshPassage ?: current.passage,
            pendingRelocate = false,
        )
        if (updated == current) return
        val live = livePlaces[book.id]
        if (live != null && live.second.revision == originalRevision) {
            livePlaces.replace(book.id, live, live.first to updated)
        }
        if (places[book.id]?.revision == originalRevision) {
            places = places + (book.id to updated)
        }
        viewModelScope.launch(Dispatchers.IO) {
            storage.savePlace(book, updated)
        }
    }

    /**
     * Resolve `LanPassage` excerpts for sync export: reuses persisted passages in O(1)
     * (zero book opens), extracts any legacy uncached entries in parallel (up to 4 workers),
     * and persists extracted passages in one batch so future syncs never re-open those books.
     */
    @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    suspend fun resolvePassagesForExport(
        entries: List<Pair<ImportedBook, ImportedPlace>>,
        onProgress: ((done: Int, total: Int) -> Unit)? = null,
    ): Map<String, LanPassage> {
        val resolved = HashMap<String, LanPassage>(entries.size)
        val misses = mutableListOf<Pair<ImportedBook, ImportedPlace>>()
        for ((book, place) in entries) {
            val cached = place.passage
            if (cached != null) {
                resolved[book.id] = cached
            } else {
                misses += book to place
            }
        }
        if (misses.isEmpty()) return resolved

        val total = misses.size
        val done = java.util.concurrent.atomic.AtomicInteger(0)
        val pool = Dispatchers.IO.limitedParallelism(4)
        val extracted: List<Triple<ImportedBook, ImportedPlace, LanPassage>> = kotlinx.coroutines.coroutineScope {
            misses.map { (book, place) ->
                async(pool) {
                    val passage = runCatching {
                        book.open().use { reader ->
                            val excerpt = reader.sourceExcerpt(place.position) ?: return@use null
                            LanPassage(
                                reader.info().textEncoding,
                                book.chapterTitle(place.position.spine.toInt()).take(250),
                                excerpt,
                            )
                        }
                    }.getOrNull()
                    val finished = done.incrementAndGet()
                    onProgress?.invoke(finished, total)
                    passage?.let { Triple(book, place, it) }
                }
            }.mapNotNull { it.await() }
        }

        if (extracted.isNotEmpty()) {
            val toPersist = mutableListOf<Pair<ImportedBook, ImportedPlace>>()
            withContext(Dispatchers.Main) {
                val nextPlaces = HashMap(places)
                var mapChanged = false
                for ((book, oldPlace, passage) in extracted) {
                    resolved[book.id] = passage
                    val cur = currentPlace(book.id)
                    if (cur != null && cur.revision == oldPlace.revision && cur.passage == null) {
                        val updated = cur.copy(passage = passage)
                        val live = livePlaces[book.id]
                        if (live != null && live.second.revision == oldPlace.revision) {
                            livePlaces.replace(book.id, live, live.first to updated)
                        }
                        if (nextPlaces[book.id]?.revision == oldPlace.revision) {
                            nextPlaces[book.id] = updated
                            mapChanged = true
                        }
                        toPersist += book to updated
                    }
                }
                if (mapChanged) places = nextPlaces
            }
            if (toPersist.isNotEmpty()) {
                withContext(Dispatchers.IO) { storage.savePlacesBatch(toPersist) }
            }
        }
        return resolved
    }

    /** Move a book back to the place this device left behind. Counts as a fresh local move. */
    suspend fun goBackToLeftPlace(bookId: String): String? {
        val left = withContext(Dispatchers.Main) { leftPlaces.firstOrNull { it.bookId == bookId } }
            ?: return "Nothing to go back to."
        val book = withContext(Dispatchers.Main) { books.firstOrNull { it.id == bookId } }
            ?: return "The book is not on this device."
        val target = left.place
        if (target.position.spine >= book.chapterCount.toUInt()) {
            return "This copy of the book doesn’t have that chapter."
        }
        val position = withContext(Dispatchers.IO) {
            runCatching {
                book.open().use { reader ->
                    val evidence = target.passage
                    if (evidence == null) return@use target.position.takeIf { reader.sourceExcerpt(it) != null }
                    if (reader.info().textEncoding == evidence.encoding) {
                        reader.relocate(target.position, evidence.excerpt)
                    } else null
                }
            }
        }
        position.exceptionOrNull()?.let { return it.told ?: "The book could not be opened." }
        val resolved = position.getOrNull() ?: return "This copy of the book doesn’t have that place."
        val remaining = withContext(Dispatchers.IO) { leftPlacesStore.remove(bookId) }
        withContext(Dispatchers.Main) {
            val current = currentPlace(bookId)
            val progress = if (target.finished) 100 else (100L * resolved.spine.toLong() / book.chapterCount.coerceAtLeast(1)).toInt()
            val mergedHistory = appendPlaceHistory(
                appendPlaceHistory(current?.history.orEmpty(), current?.base),
                current?.revision,
            )
            val nowMs = maxOf(System.currentTimeMillis(), (current?.openedAt ?: 0L) + 1L)
            val fresh = ImportedPlace(
                position = resolved,
                progress = progress,
                openedAt = nowMs,
                revision = newPlaceRevision(),
                base = current?.revision,
                history = mergedHistory,
            )
            rememberPlace(book, fresh, triggerLanSync = true)
            leftPlaces = remaining
        }
        return null
    }

    fun dismissLeftPlace(bookId: String) {
        viewModelScope.launch {
            val next = withContext(Dispatchers.IO) { leftPlacesStore.remove(bookId) }
            leftPlaces = next
        }
    }

    /**
     * The user's choice between two positions: that of another device ([offer]) or the one here. It
     * settles what other syncs reported about it too. Returns why it was not possible.
     */
    suspend fun settlePlace(offer: LanOffer, useOther: Boolean): String? {
        val revision = offer.place?.revision ?: return "There is no position."
        if (useOther) {
            val expected = currentPlace(offer.id)
            val applied = withContext(Dispatchers.IO) { runCatching { receivePlace(offer, expected, sourceDevice = null) } }
            applied.exceptionOrNull()?.let { return it.told ?: "The book could not be opened." }
            if (applied.getOrNull() != true) return "This copy of the book doesn’t have that place."
        } else {
            adoptBaseRevision(offer.id, revision)
        }
        val remaining = withContext(Dispatchers.IO) { leftPlacesStore.remove(offer.id) }
        withContext(Dispatchers.Main) { leftPlaces = remaining }
        lan.settled(offer.id, revision.takeUnless { useOther })
        dropbox.settled(offer.id, revision.takeUnless { useOther })
        return null
    }

    fun acknowledge(offer: LanOffer) {
        val rev = offer.place?.revision ?: return
        acknowledgeRevision(offer.id, rev)
    }

    fun acknowledgeRevision(bookId: String, revision: String) {
        val book = books.firstOrNull { it.id == bookId } ?: return
        val live = livePlaces[bookId]
        if (live != null) {
            val nextHist = appendPlaceHistory(live.second.history, revision)
            val updated = if (live.second.revision == revision) {
                live.second.copy(base = revision, history = nextHist)
            } else {
                live.second.copy(history = nextHist)
            }
            if (updated != live.second && livePlaces.replace(bookId, live, live.first to updated)) {
                storage.savePlace(book, updated)
            }
            return
        }
        val current = places[bookId] ?: return
        val nextHist = appendPlaceHistory(current.history, revision)
        val updated = if (current.revision == revision) {
            current.copy(base = revision, history = nextHist)
        } else {
            current.copy(history = nextHist)
        }
        if (updated != current) {
            rememberPlace(book, updated, triggerLanSync = false)
        }
    }

    /** Batch-acknowledge many synced revisions in O(N) with a single state & SharedPreferences update. */
    suspend fun acknowledgeRevisions(revisions: Map<String, String>) {
        if (revisions.isEmpty()) return
        val toSave = mutableListOf<Pair<ImportedBook, ImportedPlace>>()
        withContext(Dispatchers.Main) {
            val bookMap = books.associateBy { it.id }
            val nextPlaces = HashMap(places)
            var mapChanged = false
            for ((bookId, revision) in revisions) {
                val book = bookMap[bookId] ?: continue
                val live = livePlaces[bookId]
                if (live != null) {
                    val nextHist = appendPlaceHistory(live.second.history, revision)
                    val updated = if (live.second.revision == revision) {
                        live.second.copy(base = revision, history = nextHist)
                    } else {
                        live.second.copy(history = nextHist)
                    }
                    if (updated != live.second && livePlaces.replace(bookId, live, live.first to updated)) {
                        toSave += book to updated
                    }
                    continue
                }
                val current = nextPlaces[bookId] ?: continue
                val nextHist = appendPlaceHistory(current.history, revision)
                val updated = if (current.revision == revision) {
                    current.copy(base = revision, history = nextHist)
                } else {
                    current.copy(history = nextHist)
                }
                if (updated != current) {
                    nextPlaces[bookId] = updated
                    mapChanged = true
                    toSave += book to updated
                }
            }
            if (mapChanged) places = nextPlaces
        }
        if (toSave.isNotEmpty()) {
            withContext(Dispatchers.IO) { storage.savePlacesBatch(toSave) }
        }
    }

    fun adoptBaseRevision(bookId: String, baseRevision: String) {
        val book = books.firstOrNull { it.id == bookId } ?: return
        val live = livePlaces[bookId]
        if (live != null) {
            val nextHist = appendPlaceHistory(live.second.history, baseRevision)
            val updated = live.second.copy(base = baseRevision, history = nextHist)
            if (updated != live.second && livePlaces.replace(bookId, live, live.first to updated)) {
                storage.savePlace(book, updated)
            }
            return
        }
        val current = places[bookId] ?: return
        val nextHist = appendPlaceHistory(current.history, baseRevision)
        rememberPlace(book, current.copy(base = baseRevision, history = nextHist), triggerLanSync = false)
    }

    private fun rememberPlace(book: ImportedBook, place: ImportedPlace, triggerLanSync: Boolean = true) {
        if (places[book.id] == place) return
        places = places + (book.id to place)
        storage.savePlace(book, place)
        if (triggerLanSync) {
            lan.notifyLocalChange()
            dropbox.notifyLocalChange()
        }
    }

    private fun runLibraryTask(label: String?, work: suspend () -> Unit) {
        if (working != null) return
        working = label
        viewModelScope.launch {
            try {
                work()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                error = bookError(failure)
            } finally {
                working = null
                pendingBooks.takeIf { it.isNotEmpty() }?.let {
                    pendingBooks = emptyList()
                    importBooks(it)
                }
            }
        }
    }

    override fun onCleared() {
        stopWaitingForKiwi()
        discardScratch()
        pendingImport?.bundle?.delete()
        pendingImportConflict?.bundle?.delete()
        replacement?.close()
        pendingDeleteJob?.cancel()
        pendingDeleteUndo?.let { pending ->
            pendingDeleteUndo = null
            val nowMs = System.currentTimeMillis()
            for (book in pending.books) {
                quietly {
                    if (pending.deleteAllDevices) {
                        tombstonesStore.recordBookDeletedAll(book.id, nowMs)
                    } else if (isSyncActive) {
                        tombstonesStore.recordBookDeletedLocal(book.id)
                    }
                    storage.delete(book)
                    forgetEdits(book.id)
                    audioStore.clearBookAudio(book.id)
                    deleteSyncedAnalysis(book.id)
                    analysisCacheDir.listFiles()?.filter { it.name.startsWith("${book.id}_") }?.forEach { it.delete() }
                    libraryMetaStore.removeBookValues(book.id)
                }
            }
        }
        lan.onAppBackground()
        lan.reset()
        dropbox.onAppBackground()
        closeCachedSession()
        dictStore.close()
        synchronized(vocabLock) {
            matcherInstance = null
            analysisCacheSession = null
            analysisCacheKey = null
        }
        history.close()
        super.onCleared()
    }
}

internal data class StorageUsageSnapshot(
    val booksBytes: Long = 0L,
    val booksCount: Int = 0,
    val dictsBytes: Long = 0L,
    val dictsCount: Int = 0,
    val analysisCacheBytes: Long = 0L,
    val audioCacheBytes: Long = 0L,
    val fontsBytes: Long = 0L,
    val ltpBytes: Long = 0L,
    val kiwiBytes: Long = 0L,
    val sudachiBytes: Long = 0L,
    val comicOcrBytes: Long = 0L,
    val reviewCardsBytes: Long = 0L,
    val reviewMediaBytes: Long = 0L,
    val reviewBackupsBytes: Long = 0L,
) {
    val modelsBytes: Long get() = ltpBytes + kiwiBytes + sudachiBytes + comicOcrBytes
    val totalBytes: Long get() = booksBytes + dictsBytes + analysisCacheBytes + audioCacheBytes + fontsBytes + modelsBytes + reviewCardsBytes + reviewMediaBytes + reviewBackupsBytes
}

internal data class PendingBookDelete(
    val books: List<ImportedBook>,
    val places: Map<String, ImportedPlace>,
    val summaries: Map<String, ShelfBookSummary>,
    val deleteAllDevices: Boolean = false,
) {
    val message: String get() = if (books.size == 1) {
        if (deleteAllDevices) "Removed “${books.first().title}” (all devices)"
        else "Removed “${books.first().title}”"
    } else {
        if (deleteAllDevices) "Removed ${books.size} books (all devices)"
        else "Removed ${books.size} books"
    }
}

internal data class RemoteTombstoneOutcome(
    val tombstones: LocalSyncTombstones,
    val booksDeleted: Int = 0,
    val placesReset: Int = 0,
    val savedPruned: Int = 0,
)

internal data class PendingImportConflict(
    val incomingBook: ImportedBook,
    val existingBook: ImportedBook,
    val read: Boolean = false,
    val source: ImportedBook? = null,
    val bundle: File? = null,
)

internal data class MarkReadFullPreview(
    val base: MarkReadPreview,
    val newlyLearnedWords: List<String> = emptyList(),
    val acrossNewWords: List<String> = emptyList(),
)

private data class Phase1Payload(
    val books: List<ImportedBook>,
    val places: Map<String, ImportedPlace>,
    val today: TodayReadingSummary,
    val allTime: AllTimeReadingTotals,
    val prefs: ShelfPreferences,
    val plan: ReadingPathPlanPrefs,
    val popup: PopupSettings,
    val dictAutoCheck: Boolean,
)

private data class Phase2Payload(
    val dicts: List<InstalledDictionary>,
    val vocab: VocabularyState,
    val anki: AnkiDroidState,
    val matcher: VocabMatcher,
    val cols: CustomColumnsState,
    val secs: Map<String, Int>,
    val summaries: Map<String, ShelfBookSummary>,
    val editions: Map<String, CatalogueEditionRecord>,
    val skipHapax: Boolean,
    val overrides: Map<String, BookAnalysisOverrides>,
    val measuredCpmByLang: Map<String, Int?>,
    val audioConfig: ReadAloudConfig,
    val azureVoices: List<AzureVoiceInfo>,
    val duAccount: DuChineseAccountState,
    val hasLtp: Boolean,
    val hasKiwi: Boolean,
    val hasSudachi: Boolean,
)

internal data class Quad<A, B, C, D>(val a: A, val b: B, val c: C, val d: D)

private fun normalizeHex(raw: String, fallback: String): String {
    val clean = raw.trim().removePrefix("#")
    return if (clean.length == 6 && clean.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' }) {
        "#${clean.lowercase()}"
    } else fallback
}

private fun hexIsDark(hex: String): Boolean {
    val clean = hex.removePrefix("#")
    val rgb = clean.toIntOrNull(16) ?: return false
    val r = (rgb shr 16) and 0xFF
    val g = (rgb shr 8) and 0xFF
    val b = rgb and 0xFF
    return (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0 < 0.4
}

/** A book's writing-style rating. [styleOffset] is in points of coverage, the weight included. */
internal data class BookStyleRatingInfo(
    val score: Double,
    val styleOffset: Double,
)

/**
 * The synced ratings by book. The offset is worked out from [weight], as a rating keeps the offset
 * of the day it was sent; without a weight that sent offset, which has the computer's in it, counts.
 */
internal fun readBookStyleRatings(root: JSONObject, weight: Float?): Map<String, BookStyleRatingInfo> {
    val out = LinkedHashMap<String, BookStyleRatingInfo>()
    fun add(id: String, score: Double, sent: Double) {
        val offset = if (weight != null) {
            io.github.caocaochan.hanstat.readerbridge.styleOffset(score.toFloat(), weight)
        } else sent
        out[id] = BookStyleRatingInfo(score, offset)
    }
    root.optJSONObject("books")?.let { books ->
        books.keys().forEach { id ->
            val o = books.optJSONObject(id) ?: return@forEach
            val score = o.optInt("score_hundredths", 0)
            if (score > 0) add(id, score / 100.0, o.optInt("style_offset_hundredths", 0) / 100.0)
        }
    }
    if (out.isEmpty()) root.optJSONObject("ratings")?.let { ratings ->
        ratings.keys().forEach { id ->
            val o = ratings.optJSONObject(id) ?: return@forEach
            val score = o.optDouble("score", Double.NaN)
            if (!score.isNaN()) add(id, score, o.optDouble("style_offset", 0.0).takeIf { !it.isNaN() } ?: 0.0)
        }
    }
    return out
}

/** What an error says, without the field name the Rust bridge puts before it. */
internal val Throwable.told: String?
    get() = when (this) {
        is ReaderException.Open -> detail
        is DictException.Failed -> detail
        is io.github.caocaochan.hanstat.readerbridge.SyncCloudException.Failed -> detail
        else -> message
    }

internal fun bookError(error: Exception): String = when (error) {
    is ReaderException.Open, is DictException.Failed -> error.told.orEmpty()
    is SecurityException -> "Android did not grant access to this document. Choose it again."
    else -> error.localizedMessage ?: "The document could not be opened."
}
