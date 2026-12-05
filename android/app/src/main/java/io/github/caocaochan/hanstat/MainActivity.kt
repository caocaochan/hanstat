package io.github.caocaochan.hanstat

import android.content.ActivityNotFoundException
import android.os.Bundle
import android.provider.OpenableColumns
import android.view.KeyEvent
import android.view.Window
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.NavigationRail
import androidx.compose.material3.NavigationRailItem
import androidx.compose.material3.NavigationRailItemDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.mapSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.UUID

internal class MainActivity : ComponentActivity() {
    private val readerKeyInput = ReaderKeyInput()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val activityCallback = window.callback
        // Let reader commands reach both the Compose controls and the focused WebView.
        window.callback = object : Window.Callback by activityCallback {
            override fun dispatchKeyEvent(event: KeyEvent): Boolean =
                readerKeyInput.handle?.invoke(event) == true || activityCallback.dispatchKeyEvent(event)
        }
        enableEdgeToEdge()
        val readerPreferences = getSharedPreferences("reader", MODE_PRIVATE)
        val insets = WindowCompat.getInsetsController(window, window.decorView)
        setContent {
            var appearance by rememberSaveable { mutableStateOf(Appearance.System) }
            var tapToToggle by remember { mutableStateOf(false) }
            var shortcuts by remember { mutableStateOf(DefaultReaderKeymap) }
            LaunchedEffect(Unit) {
                val (savedToggle, savedShortcuts, savedAppearance) = withContext(Dispatchers.IO) {
                    val theme = readerPreferences.getString("app_appearance", null)
                    Triple(
                        readerPreferences.getBoolean("tap_to_toggle_controls", false),
                        loadReaderKeymap(readerPreferences),
                        Appearance.entries.firstOrNull { it.name == theme } ?: Appearance.System,
                    )
                }
                tapToToggle = savedToggle
                shortcuts = savedShortcuts
                appearance = savedAppearance
            }
            YeduTheme(appearance) {
                val dark = LocalYedu.current.dark
                SideEffect {
                    insets.apply {
                        isAppearanceLightStatusBars = !dark
                        isAppearanceLightNavigationBars = !dark
                    }
                }
                YeduApp(
                    library = PreviewLibrary,
                    appearance = appearance,
                    onAppearance = {
                        appearance = it
                        readerPreferences.edit { putString("app_appearance", it.name) }
                    },
                    tapToToggle = tapToToggle,
                    onTapToToggle = {
                        tapToToggle = it
                        readerPreferences.edit { putBoolean("tap_to_toggle_controls", it) }
                    },
                    readerKeyInput = readerKeyInput,
                    shortcuts = shortcuts,
                    onShortcuts = {
                        shortcuts = it
                        saveReaderKeymap(readerPreferences, it)
                    },
                    onFullscreen = { fullscreen ->
                        if (fullscreen) {
                            insets.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                            insets.hide(WindowInsetsCompat.Type.systemBars())
                        } else {
                            insets.show(WindowInsetsCompat.Type.systemBars())
                            insets.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_DEFAULT
                        }
                    },
                )
            }
        }
    }
}

private enum class Destination(val title: String, val glyph: Glyph) {
    Home("Home", Glyph.Home), Library("Library", Glyph.Books),
    Vocabulary("Vocabulary", Glyph.Vocabulary), Settings("Settings", Glyph.Settings),
}

private enum class DetailScreen(val title: String) {
    Book("Book"), Reader("Reader"), Sync("Sync with desktop"), Dropbox("Sync with Dropbox"),
    Activity("Reading activity"), Updates("About & updates"), Analysis("Book analysis"), ShelfTools("Library tools"), SettingsDetail("Settings"),
}

private val ReadingPositionsSaver = mapSaver(
    save = { positions: Map<String, ReaderPosition> ->
        positions.mapValues { (_, position) -> intArrayOf(position.chapter, position.offset) }
    },
    restore = { entries ->
        entries.mapValues { (_, value) ->
            val position = value as IntArray
            ReaderPosition(position[0], position[1])
        }
    },
)

private data class ImportedPreview(val id: String, val filename: String, val language: BookLanguage)

private val ImportedBooksSaver = listSaver<List<ImportedPreview>, String>(
    save = { books -> books.flatMap { listOf(it.id, it.filename, it.language.name) } },
    restore = { values -> values.chunked(3).map { ImportedPreview(it[0], it[1], BookLanguage.valueOf(it[2])) } },
)

private val SampleCardsSaver = listSaver<List<PreviewAnkiCard>, Any>(
    save = { cards -> cards.flatMap { listOf(it.front, it.back, it.deck, it.includeAudio) } },
    restore = { values ->
        values.chunked(4).map { PreviewAnkiCard(it[0] as String, it[1] as String, it[2] as String, it[3] as Boolean) }
    },
)

@Composable
private fun YeduApp(
    library: LibraryReader,
    appearance: Appearance,
    onAppearance: (Appearance) -> Unit,
    tapToToggle: Boolean,
    onTapToToggle: (Boolean) -> Unit,
    readerKeyInput: ReaderKeyInput,
    shortcuts: ReaderKeymap,
    onShortcuts: (ReaderKeymap) -> Unit,
    onFullscreen: (Boolean) -> Unit,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val backDispatcher = LocalOnBackPressedDispatcherOwner.current?.onBackPressedDispatcher
    val scope = rememberCoroutineScope()
    val readerPerformance = remember { ReaderPerformance() }
    var tab by rememberSaveable { mutableStateOf(Destination.Home) }
    var detail by rememberSaveable { mutableStateOf<DetailScreen?>(null) }
    var bookId by rememberSaveable { mutableStateOf(library.continuingBook?.id) }
    val screenState = rememberSaveableStateHolder()
    var positions by rememberSaveable(stateSaver = ReadingPositionsSaver) {
        mutableStateOf(library.continuingBook?.let { mapOf(it.id to ReaderPosition(1.coerceAtMost(it.chapters.lastIndex))) }.orEmpty())
    }
    var recentBooks by rememberSaveable { mutableStateOf(ArrayList(listOfNotNull(library.continuingBook?.id))) }
    var returnToBook by rememberSaveable { mutableStateOf(false) }
    var bookParent by rememberSaveable { mutableStateOf<DetailScreen?>(null) }
    var fullscreen by rememberSaveable { mutableStateOf(false) }
    var selectedFile by rememberSaveable { mutableStateOf<String?>(null) }
    var filePickerError by rememberSaveable { mutableStateOf<String?>(null) }
    var readingFileName by remember { mutableStateOf(false) }
    var pendingReplacement by rememberSaveable { mutableStateOf<String?>(null) }
    var importLanguage by rememberSaveable { mutableStateOf(BookLanguage.Simplified) }
    var imports by rememberSaveable(stateSaver = ImportedBooksSaver) { mutableStateOf(emptyList<ImportedPreview>()) }
    var replacementFiles by rememberSaveable { mutableStateOf<Map<String, String>>(hashMapOf()) }
    var knownWords by rememberSaveable {
        mutableStateOf<List<String>>(ArrayList(PreviewWords.filter { it.initiallyKnown }.map { it.id }))
    }
    var knownNames by rememberSaveable { mutableStateOf<List<String>>(arrayListOf()) }
    var sampleCards by rememberSaveable(stateSaver = SampleCardsSaver) { mutableStateOf(emptyList<PreviewAnkiCard>()) }
    var ankiAccess by rememberSaveable { mutableStateOf(AnkiPreviewAccess.Disconnected) }
    var shelfTool by rememberSaveable { mutableStateOf(LibraryTool.Tools) }
    var shelfSort by rememberSaveable { mutableStateOf(ShelfSort.Recent) }
    var largeShelf by rememberSaveable { mutableStateOf(false) }
    var shelfColumns by rememberSaveable { mutableStateOf<List<ShelfColumn>>(arrayListOf(ShelfColumn.Language, ShelfColumn.Progress)) }
    var series by rememberSaveable { mutableStateOf<Map<String, String>>(hashMapOf()) }
    var catalogueImports by rememberSaveable { mutableStateOf<List<String>>(arrayListOf()) }
    var activityFromCollection by rememberSaveable { mutableStateOf(false) }
    var shelfFromSettings by rememberSaveable { mutableStateOf(false) }
    var settingsGroup by rememberSaveable { mutableStateOf(SettingsGroup.Reader) }
    var defaultVertical by rememberSaveable { mutableStateOf(false) }
    var readingGoal by rememberSaveable { mutableIntStateOf(25) }
    val extraBooks by produceState(emptyList<LibraryBook>(), largeShelf) {
        value = if (largeShelf) withContext(Dispatchers.Default) { buildLargePreviewShelf() } else emptyList()
    }
    val fixtureBooks = if (largeShelf) extraBooks else emptyList()
    val visibleLibrary = remember(library, catalogueImports, imports, recentBooks, fixtureBooks) {
        val allBooks = library.books + importedCatalogueBooks(catalogueImports) + imports.map { (id, name, language) ->
            val sample = PreviewLibrary.books.first { it.language == language }
            sample.copy(
                id = id,
                title = name.substringBeforeLast('.', name).ifBlank { name },
                subtitle = "Imported preview",
                format = if (name.endsWith(".txt", ignoreCase = true)) "TXT" else "EPUB",
                progress = 0,
                chapters = sample.chapters.take(1),
            )
        } + fixtureBooks
        val byId = allBooks.associateBy { it.id }
        val recent = recentBooks.mapNotNull(byId::get)
        val recentIds = recentBooks.toSet()
        object : LibraryReader {
            override val books = recent + allBooks.filterNot { it.id in recentIds }
            override val continuingBook = recent.firstOrNull() ?: library.continuingBook
        }
    }
    val wordIds = remember(knownWords) { knownWords.toSet() }
    val names = remember(knownNames) { knownNames.toSet() }
    val setKnown: (PreviewWord, Boolean) -> Unit = { word, include ->
        val updated = if (include) wordIds + word.id else wordIds - word.id
        knownWords = ArrayList(updated)
    }
    val setNames: (Set<String>) -> Unit = { knownNames = ArrayList(it) }
    val selectedBook = visibleLibrary.books.firstOrNull { it.id == bookId }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            readingFileName = true
            scope.launch {
                try {
                    selectedFile = withContext(Dispatchers.IO) {
                        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
                            if (cursor.moveToFirst()) cursor.getString(0)?.takeIf(String::isNotBlank) else null
                        } ?: uri.lastPathSegment?.substringAfterLast('/')?.takeIf(String::isNotBlank)
                    }
                    if (selectedFile == null) filePickerError = "Android did not return a name for this document. Choose another file."
                } catch (_: SecurityException) {
                    filePickerError = "Android did not grant access to this document. Choose another file."
                } catch (_: IllegalArgumentException) {
                    filePickerError = "The file provider could not open this document. Choose another file."
                } finally {
                    readingFileName = false
                }
            }
        } else {
            pendingReplacement = null
        }
    }
    val openReader: (LibraryBook) -> Unit = {
        readerPerformance.begin("Yedu.reader.open")
        returnToBook = detail == DetailScreen.Book
        recentBooks = ArrayList((listOf(it.id) + recentBooks.filterNot { id -> id == it.id }).take(24))
        bookId = it.id
        detail = DetailScreen.Reader
    }
    val openBook: (LibraryBook) -> Unit = {
        bookParent = detail
        bookId = it.id
        detail = DetailScreen.Book
    }
    val back: () -> Unit = {
        fullscreen = false
        detail = when {
            detail == DetailScreen.Analysis -> DetailScreen.Book
            detail == DetailScreen.Reader && returnToBook -> DetailScreen.Book
            detail == DetailScreen.Book -> bookParent
            detail == DetailScreen.Activity && activityFromCollection -> DetailScreen.ShelfTools
            detail == DetailScreen.ShelfTools && shelfFromSettings -> null
            detail == DetailScreen.ShelfTools && shelfTool != LibraryTool.Tools -> {
                shelfTool = LibraryTool.Tools
                DetailScreen.ShelfTools
            }
            else -> null
        }
    }
    val pickBook: (String?) -> Unit = { replace ->
        if (!readingFileName) {
            pendingReplacement = replace
            filePickerError = null
            try {
                picker.launch(arrayOf("application/epub+zip", "text/plain"))
            } catch (_: ActivityNotFoundException) {
                filePickerError = "No Android file picker is available."
            }
        }
    }

    val immersive = fullscreen && detail == DetailScreen.Reader
    LaunchedEffect(immersive) { onFullscreen(immersive) }
    BackHandler(enabled = detail != null, onBack = back)
    val drawingInsets = if (detail == DetailScreen.Reader && (tapToToggle || fullscreen)) {
        WindowInsets.displayCutout
    } else {
        WindowInsets.safeDrawing
    }
    Column(Modifier.fillMaxSize().background(p.base).windowInsetsPadding(drawingInsets)) {
        if (detail == DetailScreen.Reader && selectedBook != null) {
            screenState.SaveableStateProvider("reader/${selectedBook.id}") {
                ReaderScreen(
                    book = selectedBook,
                    position = positions[selectedBook.id] ?: ReaderPosition(0),
                    fullscreen = fullscreen,
                    tapToToggle = tapToToggle,
                    defaultVertical = defaultVertical,
                    keyInput = readerKeyInput,
                    shortcuts = shortcuts,
                    performance = readerPerformance,
                    knownWords = wordIds,
                    onKnownWord = setKnown,
                    cards = sampleCards,
                    ankiAccess = ankiAccess,
                    onAnkiAccess = { ankiAccess = it },
                    onAddCard = { card ->
                        if (sampleCards.none { it.front == card.front && it.deck == card.deck }) sampleCards = sampleCards + card
                    },
                    onFullscreen = { fullscreen = it },
                    onTapToToggle = onTapToToggle,
                    onBack = back,
                    onProgress = { positions = positions + (selectedBook.id to it) },
                )
            }
        } else {
            BoxWithConstraints(Modifier.fillMaxSize()) {
                val useRail = maxWidth >= 700.dp
                Row(Modifier.fillMaxSize()) {
                    if (useRail && detail == null) {
                        NavigationRail(Modifier.fillMaxHeight(), containerColor = p.mantle) {
                            Destination.entries.forEach { destination ->
                                NavigationRailItem(
                                    selected = tab == destination,
                                    onClick = { tab = destination },
                                    icon = { Symbol(destination.glyph, if (tab == destination) p.accent else p.muted, filled = tab == destination) },
                                    label = { Text(destination.title) },
                                    colors = NavigationRailItemDefaults.colors(indicatorColor = p.accent.copy(alpha = 0.13f)),
                                )
                            }
                        }
                    }
                    Column(Modifier.weight(1f).fillMaxHeight(), horizontalAlignment = Alignment.CenterHorizontally) {
                        val activeDetail = detail
                        Row(
                            Modifier.fillMaxWidth().padding(start = if (activeDetail == null) 21.dp else 3.dp, end = 12.dp, top = 6.dp, bottom = 3.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(3.dp),
                        ) {
                            if (activeDetail != null) {
                                GlyphButton(Glyph.Back, "Back") {
                                    if (backDispatcher != null) backDispatcher.onBackPressed() else back()
                                }
                            }
                            Box(Modifier.weight(1f)) {
                                if (tab == Destination.Home && activeDetail == null) BrandedTitle()
                                else Text(
                                    when (activeDetail) {
                                        DetailScreen.ShelfTools -> shelfTool.title
                                        DetailScreen.SettingsDetail -> settingsGroup.title
                                        else -> activeDetail?.title ?: tab.title
                                    },
                                    style = MaterialTheme.typography.headlineSmall,
                                    modifier = Modifier.semantics { heading() },
                                )
                            }
                            if (activeDetail == null && (tab == Destination.Library || tab == Destination.Home)) {
                                GlyphButton(Glyph.Sync, "Sync with desktop") { detail = DetailScreen.Sync }
                            }
                            if (activeDetail == null && tab == Destination.Library) GlyphButton(Glyph.Add, "Add a book") { pickBook(null) }
                            if (activeDetail == null && tab == Destination.Library) {
                                GlyphButton(Glyph.More, "Library tools") {
                                    shelfFromSettings = false
                                    shelfTool = LibraryTool.Tools
                                    detail = DetailScreen.ShelfTools
                                }
                            }
                        }
                        Box(Modifier.weight(1f).widthIn(max = 1060.dp).fillMaxWidth()) {
                            when (activeDetail) {
                                DetailScreen.Book -> if (selectedBook != null) {
                                    BookScreen(
                                        selectedBook,
                                        series[selectedBook.id].orEmpty(),
                                        fileName = replacementFiles[selectedBook.id] ?: imports.firstOrNull { it.id == selectedBook.id }?.filename,
                                        onSeries = { value ->
                                            series = HashMap(series).apply {
                                                if (value.isBlank()) remove(selectedBook.id) else put(selectedBook.id, value)
                                            }
                                        },
                                        onAnalysis = { detail = DetailScreen.Analysis },
                                        onRead = { openReader(selectedBook) },
                                        onReplace = { pickBook(selectedBook.id) },
                                    )
                                }
                                DetailScreen.Analysis -> if (selectedBook != null) {
                                    screenState.SaveableStateProvider("analysis/${selectedBook.id}") {
                                        BookAnalysisScreen(selectedBook, wordIds, names, setKnown) { setNames(names + it) }
                                    }
                                }
                                DetailScreen.Sync -> SyncPreview(visibleLibrary.books)
                                DetailScreen.Dropbox -> screenState.SaveableStateProvider("dropbox") { DropboxPreview(visibleLibrary.books) }
                                DetailScreen.ShelfTools -> screenState.SaveableStateProvider("shelf/${shelfTool.name}") {
                                    when (shelfTool) {
                                        LibraryTool.Tools -> ShelfToolsPreview(
                                            shelfSort, shelfColumns.toSet(), { shelfSort = it },
                                            { column, enabled ->
                                                shelfColumns = ArrayList(if (enabled) shelfColumns + column else shelfColumns - column)
                                            },
                                            largeShelf,
                                            largeShelf && fixtureBooks.isEmpty(),
                                            { largeShelf = it },
                                            { shelfTool = it },
                                        )
                                        LibraryTool.Collection -> CollectionPreview(visibleLibrary.books, openBook) {
                                            activityFromCollection = true
                                            detail = DetailScreen.Activity
                                        }
                                        LibraryTool.Path -> ReadingPathPreview(
                                            visibleLibrary.books, visibleLibrary.continuingBook, wordIds, series, openBook,
                                        )
                                        LibraryTool.Catalogues -> CataloguePreview(
                                            catalogueImports.toSet(),
                                            { catalogueImports = ArrayList(catalogueImports + it.id) },
                                            openBook,
                                        )
                                        LibraryTool.Audio -> BookAudioPreview(visibleLibrary.books)
                                    }
                                }
                                DetailScreen.Activity -> ActivityPreview(readingGoal)
                                DetailScreen.SettingsDetail -> screenState.SaveableStateProvider("settings/${settingsGroup.name}") {
                                    SettingsDetail(
                                        settingsGroup, tapToToggle, onTapToToggle,
                                        defaultVertical, { defaultVertical = it },
                                        readingGoal, { readingGoal = it },
                                        shortcuts, onShortcuts,
                                    )
                                }
                                DetailScreen.Updates -> UpdatesScreen()
                                DetailScreen.Reader -> Unit
                                null -> when (tab) {
                                    Destination.Home -> HomeScreen(
                                        visibleLibrary, visibleLibrary.continuingBook?.let { positions[it.id] },
                                        readingGoal, openReader, openBook, { tab = Destination.Library },
                                        { activityFromCollection = false; detail = DetailScreen.Activity }, { pickBook(null) },
                                    )
                                    Destination.Library -> screenState.SaveableStateProvider("library") {
                                        LibraryScreen(visibleLibrary, shelfSort, shelfColumns.toSet(), series, openBook)
                                    }
                                    Destination.Vocabulary -> screenState.SaveableStateProvider("vocabulary") {
                                        VocabularyPreview(wordIds, names, sampleCards, ankiAccess, { ankiAccess = it }, setKnown, setNames)
                                    }
                                    Destination.Settings -> SettingsPreview(
                                        appearance, onAppearance,
                                        onSync = { detail = DetailScreen.Sync },
                                        onDropbox = { detail = DetailScreen.Dropbox },
                                        onUpdates = { detail = DetailScreen.Updates },
                                        onDetail = { settingsGroup = it; detail = DetailScreen.SettingsDetail },
                                        onCatalogues = {
                                            shelfFromSettings = true
                                            shelfTool = LibraryTool.Catalogues
                                            detail = DetailScreen.ShelfTools
                                        },
                                    )
                                }
                            }
                        }
                        if (!useRail && activeDetail == null) {
                            NavigationBar(containerColor = p.mantle, tonalElevation = 0.dp) {
                                Destination.entries.forEach { destination ->
                                    NavigationBarItem(
                                        selected = tab == destination,
                                        onClick = { tab = destination },
                                        icon = { Symbol(destination.glyph, if (tab == destination) p.accent else p.muted, filled = tab == destination) },
                                        label = { Text(destination.title, style = MaterialTheme.typography.labelSmall) },
                                        colors = NavigationBarItemDefaults.colors(indicatorColor = p.accent.copy(alpha = 0.13f), selectedTextColor = p.text, unselectedTextColor = p.muted),
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    filePickerError?.let { error ->
        val dismiss = {
            filePickerError = null
            pendingReplacement = null
        }
        AlertDialog(
            onDismissRequest = dismiss,
            title = { Text("Couldn’t open a file") },
            text = { Text(error) },
            confirmButton = {
                TextButton(onClick = { pickBook(pendingReplacement) }) { Text("Choose a file") }
            },
            dismissButton = { TextButton(onClick = dismiss) { Text("Cancel") } },
        )
    }
    selectedFile?.let { name ->
        val replacement = pendingReplacement
        val dismiss = {
            selectedFile = null
            pendingReplacement = null
        }
        AlertDialog(
            onDismissRequest = dismiss,
            title = { Text(if (replacement == null) "Add book preview" else "Replace book file preview") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(name)
                    Text("This preview uses bundled text and keeps only the selected filename.", color = p.muted)
                    if (replacement == null) {
                        AnalysisChoices("Sample language", BookLanguage.entries.map { it.label }, importLanguage.label) { label ->
                            importLanguage = BookLanguage.entries.first { it.label == label }
                        }
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    if (replacement == null) {
                        val id = "import-${UUID.randomUUID()}"
                        imports = imports + ImportedPreview(id, name, importLanguage)
                        bookParent = detail
                        bookId = id
                        detail = DetailScreen.Book
                    } else {
                        replacementFiles = HashMap(replacementFiles).apply { put(replacement, name) }
                    }
                    dismiss()
                }) { Text(if (replacement == null) "Add preview" else "Replace in preview") }
            },
            dismissButton = { TextButton(onClick = dismiss) { Text("Cancel") } },
        )
    }
}
