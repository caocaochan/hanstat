package io.github.caocaochan.hanstat

import android.app.Application
import android.net.Uri
import android.provider.OpenableColumns
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import io.github.caocaochan.hanstat.readerbridge.BookAnalysisSession
import io.github.caocaochan.hanstat.readerbridge.CurriculumKind
import io.github.caocaochan.hanstat.readerbridge.HighlightSpan
import io.github.caocaochan.hanstat.readerbridge.KnownWordEntry
import io.github.caocaochan.hanstat.readerbridge.ReaderException
import io.github.caocaochan.hanstat.readerbridge.SourcePosition
import io.github.caocaochan.hanstat.readerbridge.VocabMatcher
import io.github.caocaochan.hanstat.readerbridge.WordKnowledgeStatus
import io.github.caocaochan.hanstat.readerbridge.parseImportedWordList
import java.io.IOException
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal class OfflineLibraryModel(application: Application) : AndroidViewModel(application) {
    private val appContext = application.applicationContext
    private val storage = PrivateLibrary(application)
    private val defaults = ReaderDefaultsStore(application)
    private val stats = ReadingStatsStore(application)
    private val dictStore = YomitanDictionaryStore(application)
    private val vocabStore = VocabularyStore(application)
    private val ankiStore = AnkiDroidStore(application)
    private val resolver = application.contentResolver
    private val sessionLock = Any()
    private var cachedSessionKey: String? = null
    private var cachedSession: NativeBookSession? = null
    private val vocabLock = Any()
    @Volatile
    private var matcherInstance: VocabMatcher? = null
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
    var todayStats by mutableStateOf(TodayReadingSummary())
        private set
    var statsVersion by mutableIntStateOf(0)
        private set
    var dictionaries by mutableStateOf<List<InstalledDictionary>>(emptyList())
        private set
    var vocabulary by mutableStateOf(VocabularyState())
        private set
    var vocabVersion by mutableIntStateOf(0)
        private set
    var anki by mutableStateOf(AnkiDroidState())
        private set
    var pendingImport by mutableStateOf<PendingImport?>(null)
        private set
    var working by mutableStateOf<String?>(null)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    var addedBook by mutableStateOf<String?>(null)
        private set
    internal val lan = LanSyncModel(this, viewModelScope)

    init {
        runLibraryTask(null) {
            val loaded = withContext(Dispatchers.IO) {
                val books = storage.readBooks()
                val places = books.mapNotNull { book -> storage.place(book)?.let { book.id to it } }.toMap()
                val today = stats.todaySummary()
                val dicts = dictStore.list()
                val vocab = vocabStore.load()
                val ankiState = loadAnkiStateInternal()
                val matcher = VocabMatcher(vocab.toSnapshotInput(ankiState.snapshot))
                InitPayload(books, places, today, dicts, vocab, ankiState, matcher)
            }
            this.books = loaded.books
            this.places = loaded.places
            this.todayStats = loaded.today
            this.dictionaries = loaded.dicts
            this.vocabulary = loaded.vocab
            this.anki = loaded.anki
            synchronized(vocabLock) { matcherInstance = loaded.matcher }
            vocabVersion++
            ready = true
        }
    }

    private fun loadAnkiStateInternal(): AnkiDroidState {
        val conn = ankiStore.connectionState()
        val savedConfig = ankiStore.loadConfig()
        val cachedSnap = ankiStore.loadCachedSnapshot()
        if (conn != AnkiConnectionState.Ready) {
            return AnkiDroidState(connection = conn, config = savedConfig, snapshot = cachedSnap)
        }
        val decks = runCatching { ankiStore.queryDecks() }.getOrDefault(emptyList())
        val models = runCatching { ankiStore.queryModels() }.getOrDefault(emptyList())
        val resolvedDeck = decks.firstOrNull { it.id == savedConfig.deckId } ?: decks.firstOrNull()
        val resolvedModel = models.firstOrNull { it.id == savedConfig.modelId } ?: models.firstOrNull()
        val cfg = savedConfig.copy(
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
        if (cfg != savedConfig) ankiStore.saveConfig(cfg)
        return AnkiDroidState(
            connection = conn,
            decks = decks,
            models = models,
            config = cfg,
            snapshot = cachedSnap,
        )
    }

    private fun rebuildMatcher(vocab: VocabularyState, snapshot: AnkiCardSnapshot): VocabMatcher {
        val next = VocabMatcher(vocab.toSnapshotInput(snapshot))
        synchronized(vocabLock) {
            matcherInstance = next
            analysisCacheKey = null
            analysisCacheSession = null
        }
        return next
    }

    fun currentVocabMatcher(): VocabMatcher? = matcherInstance

    fun wordStatus(word: String, korean: Boolean): WordKnowledgeStatus =
        matcherInstance?.wordStatus(word, korean) ?: WordKnowledgeStatus.UNKNOWN

    fun isWordKnown(word: String, korean: Boolean): Boolean =
        matcherInstance?.isKnown(word, korean) ?: false

    fun knownWordCount(korean: Boolean): Int =
        matcherInstance?.knownWordCount(korean)?.toInt() ?: 0

    suspend fun searchKnownWords(query: String, korean: Boolean, markedOnly: Boolean, limit: Int = 200): List<KnownWordEntry> =
        withContext(Dispatchers.Default) {
            matcherInstance?.searchKnownWords(query, korean, markedOnly, limit.toUInt()).orEmpty()
        }

    suspend fun highlightChapter(text: String, korean: Boolean, mode: VocabularyHighlightMode): List<HighlightSpan> {
        val modeCode: UByte = when (mode) {
            VocabularyHighlightMode.Off -> return emptyList()
            VocabularyHighlightMode.Unknown -> 1u
            VocabularyHighlightMode.Anki -> 2u
        }
        val matcher = matcherInstance ?: return emptyList()
        return withContext(Dispatchers.Default) {
            matcher.highlightChapter(text, korean, modeCode)
        }
    }

    suspend fun openBookAnalysis(book: ImportedBook, koreanOverride: Boolean?): BookAnalysisSession? {
        val matcher = matcherInstance ?: return null
        val key = "${book.positionKey}|${koreanOverride}|$vocabVersion"
        synchronized(vocabLock) {
            if (analysisCacheKey == key && analysisCacheSession != null) return analysisCacheSession
        }
        return withContext(Dispatchers.Default) {
            book.open().use { reader ->
                val session = BookAnalysisSession.build(reader, matcher, koreanOverride)
                synchronized(vocabLock) {
                    analysisCacheKey = key
                    analysisCacheSession = session
                }
                session
            }
        }
    }

    fun setWordKnown(word: String, korean: Boolean, known: Boolean) {
        viewModelScope.launch {
            val snap = anki.snapshot
            val updated = withContext(Dispatchers.IO) {
                val state = vocabStore.setWordKnown(word, korean, known)
                rebuildMatcher(state, snap)
                state
            }
            vocabulary = updated
            vocabVersion++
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
        }
    }

    fun importWordList(uri: Uri, korean: Boolean) = runLibraryTask("Importing word list…") {
        val snap = anki.snapshot
        val updated = withContext(Dispatchers.IO) {
            val name = queryDisplayName(uri) ?: "Imported word list"
            val text = resolver.openInputStream(uri)?.use { it.bufferedReader(Charsets.UTF_8).readText() }
                ?: throw IOException("Could not open the selected word list.")
            val words = parseImportedWordList(text)
            if (words.isEmpty()) throw IOException("No words were found in this file.")
            val state = vocabStore.addWordList(name.substringBeforeLast('.'), korean, words)
            rebuildMatcher(state, snap)
            state
        }
        vocabulary = updated
        vocabVersion++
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
        }
    }

    fun addNames(names: Collection<String>, korean: Boolean) {
        viewModelScope.launch {
            val snap = anki.snapshot
            val updated = withContext(Dispatchers.IO) {
                val state = vocabStore.addNames(names, korean)
                rebuildMatcher(state, snap)
                state
            }
            vocabulary = updated
            vocabVersion++
        }
    }

    fun removeName(name: String, korean: Boolean) {
        viewModelScope.launch {
            val snap = anki.snapshot
            val updated = withContext(Dispatchers.IO) {
                val state = vocabStore.removeName(name, korean)
                rebuildMatcher(state, snap)
                state
            }
            vocabulary = updated
            vocabVersion++
        }
    }

    fun setMatchingRules(matchScriptVariants: Boolean, matchKoreanForms: Boolean) {
        viewModelScope.launch {
            val snap = anki.snapshot
            val updated = withContext(Dispatchers.IO) {
                val state = vocabStore.setMatchingRules(matchScriptVariants, matchKoreanForms)
                rebuildMatcher(state, snap)
                state
            }
            vocabulary = updated
            vocabVersion++
        }
    }

    fun refreshAnkiConnection() {
        viewModelScope.launch {
            val loaded = withContext(Dispatchers.IO) { loadAnkiStateInternal() }
            anki = loaded
        }
    }

    fun updateAnkiConfig(transform: (AnkiDroidConfig) -> AnkiDroidConfig) {
        val next = transform(anki.config)
        anki = anki.copy(config = next, error = null)
        viewModelScope.launch(Dispatchers.IO) { ankiStore.saveConfig(next) }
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
                        return@runCatching fresh.copy(error = "AnkiDroid permission is required.")
                    }
                    val activeConfig = fresh.config.copy(
                        deckId = cfg.deckId.takeIf { it > 0 } ?: fresh.config.deckId,
                        deckName = cfg.deckName.ifBlank { fresh.config.deckName },
                        modelId = cfg.modelId.takeIf { it > 0 } ?: fresh.config.modelId,
                        modelName = cfg.modelName.ifBlank { fresh.config.modelName },
                        wordFieldIndex = cfg.wordFieldIndex,
                        meaningFieldIndex = cfg.meaningFieldIndex,
                        sentenceFieldIndex = cfg.sentenceFieldIndex,
                    )
                    ankiStore.saveConfig(activeConfig)
                    val snapshot = ankiStore.syncCardStatuses(activeConfig)
                    rebuildMatcher(currentVocab, snapshot)
                    fresh.copy(
                        config = ankiStore.loadConfig(),
                        snapshot = snapshot,
                        statusMessage = "Synced ${snapshot.totalCount} words from AnkiDroid.",
                    )
                }
            }
            result.fold(
                onSuccess = {
                    anki = it.copy(syncing = false)
                    vocabVersion++
                },
                onFailure = { err ->
                    anki = anki.copy(
                        syncing = false,
                        error = err.localizedMessage ?: "Failed to read AnkiDroid collection.",
                    )
                },
            )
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
            vocabVersion++
        }
    }

    suspend fun hasAnkiDuplicate(word: String): Boolean = withContext(Dispatchers.IO) {
        ankiStore.hasDuplicate(word, anki.config)
    }

    suspend fun addAnkiNote(frontWord: String, meaning: String, sentence: String): AnkiAddResult {
        val state = anki
        val model = state.models.firstOrNull { it.id == state.config.modelId }
            ?: state.models.firstOrNull()
            ?: return AnkiAddResult.Failed("Select an AnkiDroid note type in Vocabulary → Anki first.")
        val result = withContext(Dispatchers.IO) {
            ankiStore.addNote(state.config, model, frontWord, meaning, sentence)
        }
        if (result is AnkiAddResult.Added) {
            val clean = frontWord.trim()
            val updatedSnap = anki.snapshot.copy(newWords = (anki.snapshot.newWords + clean).distinct())
            withContext(Dispatchers.IO) {
                ankiStore.saveCachedSnapshot(updatedSnap)
                rebuildMatcher(vocabulary, updatedSnap)
            }
            anki = anki.copy(snapshot = updatedSnap)
            vocabVersion++
        }
        return result
    }

    fun exportVocabularyState(): VocabularyState = vocabStore.load()

    suspend fun mergeLanVocabulary(
        hsk2025: Collection<Int>,
        hsk2021: Collection<Int>,
        hsk2: Collection<Int>,
        tocfl: Collection<Int>,
        koreanLevels: Collection<Int>,
        markedZh: Collection<String>,
        unknownZh: Collection<String>,
        namesZh: Collection<String>,
        markedKo: Collection<String>,
        unknownKo: Collection<String>,
        namesKo: Collection<String>,
        lists: List<ImportedWordList>,
    ) {
        val snap = anki.snapshot
        val updated = withContext(Dispatchers.IO) {
            val state = vocabStore.mergeVocabulary(
                hsk2025, hsk2021, hsk2, tocfl, koreanLevels,
                markedZh, unknownZh, namesZh,
                markedKo, unknownKo, namesKo,
                lists,
            )
            rebuildMatcher(state, snap)
            state
        }
        withContext(Dispatchers.Main) {
            vocabulary = updated
            vocabVersion++
        }
    }

    fun importDictionary(uri: Uri) = runLibraryTask("Importing dictionary…") {
        val updated = withContext(Dispatchers.IO) {
            val pfd = runCatching { resolver.openFileDescriptor(uri, "r") }.getOrNull()
            if (pfd != null) {
                val fd = try {
                    pfd.detachFd()
                } catch (e: Throwable) {
                    runCatching { pfd.close() }
                    throw e
                }
                dictStore.importZipFd(fd)
            } else {
                val stream = resolver.openInputStream(uri) ?: throw IOException("Could not open the selected dictionary file.")
                stream.use { dictStore.importZip(it) }
            }
            dictStore.list()
        }
        dictionaries = updated
    }

    fun setDictionaryEnabled(id: String, enabled: Boolean) {
        viewModelScope.launch {
            dictionaries = withContext(Dispatchers.IO) {
                dictStore.setEnabled(id, enabled)
                dictStore.list()
            }
        }
    }

    fun moveDictionary(id: String, delta: Int) {
        viewModelScope.launch {
            dictionaries = withContext(Dispatchers.IO) {
                dictStore.move(id, delta)
                dictStore.list()
            }
        }
    }

    fun removeDictionary(id: String) {
        viewModelScope.launch {
            dictionaries = withContext(Dispatchers.IO) {
                dictStore.remove(id)
                dictStore.list()
            }
        }
    }

    fun cachedLookup(text: String): List<DictionaryLookupGroup>? = dictStore.cachedLookup(text)

    suspend fun lookupWord(text: String): List<DictionaryLookupGroup> =
        withContext(Dispatchers.IO) {
            dictStore.lookup(text)
        }

    fun recordSession(session: ReadingSessionRecord, sync: Boolean = false) {
        if (sync) {
            stats.upsertSession(session)
            todayStats = stats.todaySummary()
            statsVersion++
        } else {
            viewModelScope.launch {
                val updated = withContext(Dispatchers.IO) {
                    stats.upsertSession(session)
                    stats.todaySummary()
                }
                todayStats = updated
                statsVersion++
            }
        }
    }

    suspend fun loadDailyTotals(korean: Boolean, startEpoch: Long, endEpoch: Long): Map<Long, DailyReading> =
        withContext(Dispatchers.IO) { stats.dailyTotals(korean, startEpoch, endEpoch) }

    suspend fun loadBookTotals(bookId: String): BookReadingTotals =
        withContext(Dispatchers.IO) { stats.bookTotals(bookId) }

    fun select(uri: Uri) = runLibraryTask("Opening document…") {
        pendingImport = withContext(Dispatchers.IO) { resolver.describeBook(uri) }
    }

    fun cancelImport() {
        pendingImport = null
    }

    fun dismissError() {
        error = null
    }

    fun consumeAddedBook() {
        addedBook = null
    }

    fun add(options: ImportOptions) {
        val pick = pendingImport ?: return
        pendingImport = null
        runLibraryTask("Importing book…") {
            val book = withContext(Dispatchers.IO) { storage.add(pick, options) }
            if (books.none { it.id == book.id }) books = books + book
            addedBook = book.id
        }
    }

    fun update(book: ImportedBook, options: ImportOptions) {
        if (book.options == options) return
        runLibraryTask("Updating reading options…") {
            withContext(Dispatchers.IO) { applyOptions(book.id, options) }
        }
    }

    fun deleteBook(book: ImportedBook) {
        runLibraryTask("Removing book…") {
            withContext(Dispatchers.IO) {
                synchronized(sessionLock) {
                    if (cachedSessionKey == book.positionKey) {
                        runCatching { cachedSession?.reader?.close() }
                        cachedSession = null
                        cachedSessionKey = null
                    }
                }
                storage.delete(book)
            }
            books = books.filterNot { it.id == book.id }
            places = places - book.id
        }
    }

    fun updateSeries(book: ImportedBook, series: String) {
        val clean = series.trim()
        if (book.series == clean) return
        viewModelScope.launch {
            val updated = withContext(Dispatchers.IO) {
                storage.updateShelf(book, series = clean)
            }
            books = books.map { if (it.id == book.id) updated else it }
        }
    }

    suspend fun applyShelf(id: String, meta: LanShelfMeta): Boolean {
        val book = withContext(Dispatchers.Main) { books.firstOrNull { it.id == id } } ?: return false
        val updated = storage.updateShelf(book, meta.title, meta.series, meta.seriesIndexTenths, meta.read)
        withContext(Dispatchers.Main) {
            books = books.map { if (it.id == id) updated else it }
        }
        return true
    }

    fun exportPortableSettings(choice: LanSettingsChoice, appDark: Boolean): LanPortableSettings {
        val current = defaults.get()
        val direction = if (choice.direction) {
            LanDirectionSettings(current.layout.vertical, current.layout.spread, current.layout.continuousScroll)
        } else null
        val typography = if (choice.typography) {
            val marginsHundredths = when (current.layout.margins) {
                ReaderMargins.Narrow -> 70
                ReaderMargins.Standard -> 100
                ReaderMargins.Wide -> 145
            }
            LanTypographySettings(
                sansDefault = current.layout.font == ReaderFont.Sans,
                fontSize = current.layout.fontSize.roundToInt().coerceIn(12, 48),
                lineSpacingHundredths = (current.layout.spacing.lines * 100f).roundToInt(),
                paragraphSpacingHundredths = (current.layout.spacing.paragraphs * 100f).roundToInt(),
                marginsHundredths = marginsHundredths,
            )
        } else null
        val theme = if (choice.theme) {
            when (current.theme) {
                ReaderTheme.Paper -> LanThemeSettings("paper", false, "#fdfdfc", "#1b1b1b")
                ReaderTheme.DarkPaper -> LanThemeSettings("paper-dark", true, "#2c1f1b", "#ede6d3")
                ReaderTheme.FollowApp -> if (appDark) {
                    LanThemeSettings("catppuccin-mocha", true, "#1e1e2e", "#cdd6f4")
                } else {
                    LanThemeSettings("catppuccin-latte", false, "#eff1f5", "#4c4f69")
                }
                ReaderTheme.Custom -> {
                    val paper = normalizeHex(current.paper, "#f6eee3")
                    val ink = normalizeHex(current.ink, "#302723")
                    val dark = hexIsDark(paper)
                    LanThemeSettings(defaults.desktopThemeId() ?: "custom-android-sync", dark, paper, ink)
                }
            }
        } else null
        val dictionaries = if (choice.dictOrder || choice.dictEnabled) {
            val list = dictStore.list()
            if (list.isNotEmpty()) {
                LanDictionaryConfig(
                    orderedTitles = list.map { it.title }.take(MaxLanDictionaries),
                    enabledTitles = list.filter { it.enabled }.map { it.title }.take(MaxLanDictionaries),
                )
            } else null
        } else null
        val vocabCfg = if (choice.vocabulary) {
            val v = vocabStore.load()
            LanVocabularyConfig(
                hsk2025 = v.hsk2025Levels.sorted(),
                hsk2021 = v.hsk2021Levels.sorted(),
                hsk2 = v.hsk2Levels.sorted(),
                tocfl = v.tocflLevels.sorted(),
                koreanLevels = v.koreanLevels.sorted(),
                markedZh = v.markedKnownZh,
                unknownZh = v.markedUnknownZh,
                namesZh = v.namesZh,
                markedKo = v.markedKnownKo,
                unknownKo = v.markedUnknownKo,
                namesKo = v.namesKo,
                lists = v.wordLists.take(MaxLanVocabLists).map {
                    LanVocabularyListSync(it.name, it.korean, it.words)
                },
            ).takeIf { it.any }
        } else null
        return LanPortableSettings(direction, typography, theme, dictionaries, vocabCfg)
    }

    suspend fun applyPortableSettings(
        incoming: LanPortableSettings,
        choice: LanSettingsChoice,
    ): LanSettingsChoice {
        val currentBooks = withContext(Dispatchers.Main) { books }
        var appliedDirection = false
        var appliedTypography = false
        var appliedTheme = false
        var appliedDictOrder = false
        var appliedDictEnabled = false
        if (choice.direction && incoming.direction != null) {
            val dir = incoming.direction
            defaults.saveDirection(dir.vertical, dir.spread, dir.continuousScroll)
            currentBooks.forEach {
                ReaderDisplayStore(appContext, it.id).applyDirection(dir.vertical, dir.spread, dir.continuousScroll)
            }
            appliedDirection = true
        }
        if (choice.typography && incoming.typography != null) {
            val typo = incoming.typography
            val font = if (typo.sansDefault) ReaderFont.Sans else ReaderFont.Serif
            val fontSize = typo.fontSize.toFloat().coerceIn(16f, 35f)
            val spacing = ReaderSpacing.entries.minBy { abs(it.lines * 100f - typo.lineSpacingHundredths) }
            val margins = when {
                typo.marginsHundredths <= 82 -> ReaderMargins.Narrow
                typo.marginsHundredths >= 122 -> ReaderMargins.Wide
                else -> ReaderMargins.Standard
            }
            defaults.saveTypography(font, fontSize, spacing, margins)
            currentBooks.forEach { ReaderDisplayStore(appContext, it.id).applyTypography(font, fontSize, spacing, margins) }
            appliedTypography = true
        }
        if (choice.theme && incoming.theme != null) {
            val th = incoming.theme
            val (theme, paper, ink, desktopId) = when (th.id) {
                "paper" -> Quad(ReaderTheme.Paper, "#fdfdfc", "#1b1b1b", "paper")
                "paper-dark" -> Quad(ReaderTheme.DarkPaper, "#2c1f1b", "#ede6d3", "paper-dark")
                "follow-app" -> Quad(ReaderTheme.FollowApp, th.paper, th.ink, null)
                else -> Quad(ReaderTheme.Custom, normalizeHex(th.paper, "#f6eee3"), normalizeHex(th.ink, "#302723"), th.id)
            }
            defaults.saveTheme(theme, paper, ink, desktopId)
            currentBooks.forEach { ReaderDisplayStore(appContext, it.id).applyTheme(theme, paper, ink) }
            appliedTheme = true
        }
        if ((choice.dictOrder || choice.dictEnabled) && incoming.dictionaries != null) {
            val updated = dictStore.applySyncedConfig(
                orderedTitles = incoming.dictionaries.orderedTitles,
                enabledTitles = if (choice.dictEnabled) incoming.dictionaries.enabledTitles else null,
            )
            withContext(Dispatchers.Main) { dictionaries = updated }
            appliedDictOrder = choice.dictOrder
            appliedDictEnabled = choice.dictEnabled
        }
        var appliedVocab = false
        if (choice.vocabulary && incoming.vocabulary != null) {
            val v = incoming.vocabulary
            mergeLanVocabulary(
                hsk2025 = v.hsk2025,
                hsk2021 = v.hsk2021,
                hsk2 = v.hsk2,
                tocfl = v.tocfl,
                koreanLevels = v.koreanLevels,
                markedZh = v.markedZh,
                unknownZh = v.unknownZh,
                namesZh = v.namesZh,
                markedKo = v.markedKo,
                unknownKo = v.unknownKo,
                namesKo = v.namesKo,
                lists = v.lists.map {
                    ImportedWordList(
                        id = java.util.UUID.randomUUID().toString(),
                        name = it.name,
                        korean = it.korean,
                        enabled = true,
                        words = it.words,
                    )
                },
            )
            appliedVocab = true
        }
        val applied = LanSettingsChoice(
            appliedDirection, appliedTypography, appliedTheme, appliedDictOrder, appliedDictEnabled, appliedVocab,
        )
        if (applied.any) {
            withContext(Dispatchers.Main) { settingsVersion++ }
        }
        return applied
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
                )
            }

    suspend fun mergeSavedItems(bookId: String, incoming: List<LanSavedItem>): Boolean {
        val book = withContext(Dispatchers.Main) { books.firstOrNull { it.id == bookId } }
        val key = book?.positionKey ?: bookId
        val mapped = incoming.map {
            ReaderSavedItem(
                position = ReaderPosition(it.spine, it.start),
                endOffset = it.end,
                passage = it.passage,
                note = it.note,
                id = it.id,
            )
        }
        ReaderSavedItems.mergeBookSavedItems(appContext, key, mapped)
        return true
    }

    suspend fun exportSyncSessions(): List<LanSyncSession> = withContext(Dispatchers.IO) {
        stats.allSessions()
            .filter { it.bookId.length == 64 && it.bookId.all { c -> c in '0'..'9' || c in 'a'..'f' } }
            .takeLast(MaxLanSessions)
            .map {
                LanSyncSession(
                    id = it.id,
                    bookId = it.bookId,
                    bookTitle = it.bookTitle.take(250),
                    korean = it.korean,
                    dayEpoch = it.dayEpoch,
                    startedSecs = (it.startedMs / 1000L).coerceAtLeast(0L),
                    endedSecs = (it.endedMs / 1000L).coerceAtLeast(0L),
                    readSecs = it.seconds.coerceAtLeast(0),
                    readChars = it.chars.toLong().coerceAtLeast(0L),
                    pageTurns = it.pageTurns.coerceAtLeast(0),
                )
            }
    }

    suspend fun mergeSyncSessions(incoming: List<LanSyncSession>): Int = withContext(Dispatchers.IO) {
        val records = incoming.map {
            ReadingSessionRecord(
                id = it.id,
                bookId = it.bookId,
                bookTitle = it.bookTitle,
                korean = it.korean,
                dayEpoch = it.dayEpoch,
                startedMs = it.startedSecs * 1000L,
                endedMs = it.endedSecs * 1000L,
                seconds = it.readSecs + it.listenSecs,
                chars = (it.readChars + it.listenChars).coerceAtMost(Int.MAX_VALUE.toLong()).toInt(),
                pageTurns = it.pageTurns,
            )
        }
        val count = stats.mergeSessions(records)
        if (count > 0) {
            val today = stats.todaySummary()
            withContext(Dispatchers.Main) {
                todayStats = today
                statsVersion++
            }
        }
        count
    }

    fun cachedSession(book: ImportedBook): NativeBookSession? {
        val key = "${book.id}/${book.options.encoding.name}/${book.options.language.name}"
        return synchronized(sessionLock) {
            if (cachedSessionKey == key) cachedSession else null
        }
    }

    fun openSession(book: ImportedBook): NativeBookSession {
        val key = "${book.id}/${book.options.encoding.name}/${book.options.language.name}"
        synchronized(sessionLock) {
            if (cachedSessionKey == key) {
                cachedSession?.let { return it }
            }
            val created = NativeBookSession(book.open(), key)
            cachedSession?.reader?.destroy()
            cachedSessionKey = key
            cachedSession = created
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

    fun savePosition(
        book: ImportedBook,
        position: SourcePosition,
        progress: Int,
        openedAt: Long,
        immediate: Boolean = false,
    ) {
        val previous = places[book.id]
        if (!immediate && previous?.position == position && previous.progress == progress && previous.openedAt == openedAt) {
            return
        }
        val revision = previous?.takeIf { it.position == position }?.revision ?: newPlaceRevision()
        val place = ImportedPlace(position, progress, openedAt, revision, previous?.base)
        if (immediate) {
            storage.savePlace(book, place, commit = true)
            if (places[book.id] != place) places = places + (book.id to place)
        } else {
            viewModelScope.launch(Dispatchers.IO) {
                storage.savePlace(book, place, commit = true)
                withContext(Dispatchers.Main) {
                    if (places[book.id] != place) places = places + (book.id to place)
                }
            }
        }
    }

    suspend fun receive(offer: LanOffer, input: IncomingBook, options: ImportOptions?): ImportedBook {
        val book = storage.receive(offer, input, options)
        withContext(Dispatchers.Main) {
            if (books.none { it.id == book.id }) books = books + book
        }
        return book
    }

    suspend fun applyOptions(id: String, options: ImportOptions): Boolean {
        val book = withContext(Dispatchers.Main) { books.firstOrNull { it.id == id } } ?: return false
        if (book.options == options) return true
        val updated = storage.update(book, options)
        closeCachedSession(id)
        val place = storage.place(updated)
        withContext(Dispatchers.Main) {
            books = books.map { if (it.id == id) updated else it }
            places = if (place == null) places - id else places + (id to place)
        }
        return true
    }

    suspend fun receivePlace(offer: LanOffer, expected: ImportedPlace?): Boolean {
        val incoming = offer.place ?: return false
        val book = withContext(Dispatchers.Main) { books.firstOrNull { it.id == offer.id } } ?: return false
        if (incoming.position.spine >= book.chapterCount.toUInt()) return false
        val valid = book.open().use { reader ->
            val excerpt = reader.sourceExcerpt(incoming.position) ?: return@use false
            val evidence = incoming.passage
            if (evidence != null && (reader.info().textEncoding != evidence.encoding || excerpt != evidence.excerpt)) {
                throw java.io.IOException("The desktop and phone decoded this passage differently. Match the book’s reading options.")
            }
            true
        }
        if (!valid) return false
        return withContext(Dispatchers.Main) {
            val current = places[offer.id]
            if (current?.revision != expected?.revision) return@withContext false
            val progress = current?.takeIf { it.position == incoming.position }?.progress
                ?: (100L * incoming.position.spine.toLong() / book.chapterCount).toInt()
            val place = ImportedPlace(
                incoming.position, progress, current?.openedAt ?: System.currentTimeMillis(),
                incoming.revision, incoming.revision,
            )
            rememberPlace(book, place)
            true
        }
    }

    fun acknowledge(offer: LanOffer) {
        val book = books.firstOrNull { it.id == offer.id } ?: return
        val current = places[offer.id] ?: return
        if (current.revision == offer.place?.revision) rememberPlace(book, current.copy(base = current.revision))
    }

    private fun rememberPlace(book: ImportedBook, place: ImportedPlace) {
        if (places[book.id] == place) return
        places = places + (book.id to place)
        storage.savePlace(book, place)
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
            }
        }
    }

    override fun onCleared() {
        lan.reset()
        closeCachedSession()
        dictStore.close()
        synchronized(vocabLock) {
            matcherInstance = null
            analysisCacheSession = null
            analysisCacheKey = null
        }
        super.onCleared()
    }
}

private data class InitPayload(
    val books: List<ImportedBook>,
    val places: Map<String, ImportedPlace>,
    val today: TodayReadingSummary,
    val dicts: List<InstalledDictionary>,
    val vocab: VocabularyState,
    val anki: AnkiDroidState,
    val matcher: VocabMatcher,
)

private data class Quad<A, B, C, D>(val a: A, val b: B, val c: C, val d: D)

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

internal fun bookError(error: Exception): String = when (error) {
    is ReaderException.Open -> error.detail
    is SecurityException -> "Android did not grant access to this document. Choose it again."
    else -> error.localizedMessage ?: "The document could not be opened."
}
