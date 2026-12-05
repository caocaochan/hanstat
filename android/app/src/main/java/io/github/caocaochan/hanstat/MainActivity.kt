package io.github.caocaochan.hanstat

import android.os.Bundle
import android.provider.OpenableColumns
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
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
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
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
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            var appearance by rememberSaveable { mutableStateOf(Appearance.System) }
            YeduTheme(appearance) {
                val dark = LocalYedu.current.dark
                SideEffect {
                    WindowCompat.getInsetsController(window, window.decorView).apply {
                        isAppearanceLightStatusBars = !dark
                        isAppearanceLightNavigationBars = !dark
                    }
                }
                YeduApp(PreviewLibrary, appearance, { appearance = it })
            }
        }
    }
}

private enum class Destination(val title: String, val glyph: Glyph) {
    Home("Home", Glyph.Home), Library("Library", Glyph.Books),
    Vocabulary("Vocabulary", Glyph.Vocabulary), Settings("Settings", Glyph.Settings),
}

private enum class DetailScreen(val title: String) {
    Book("Book"), Reader("Reader"), Sync("Sync with desktop"), Activity("Reading activity"), Updates("About & updates"),
}

@Composable
private fun YeduApp(library: LibraryReader, appearance: Appearance, onAppearance: (Appearance) -> Unit) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var tab by rememberSaveable { mutableStateOf(Destination.Home) }
    var detail by rememberSaveable { mutableStateOf<DetailScreen?>(null) }
    var bookId by rememberSaveable { mutableStateOf(library.continuingBook?.id) }
    var chapter by rememberSaveable { mutableIntStateOf(1) }
    var returnToBook by rememberSaveable { mutableStateOf(false) }
    var selectedFile by rememberSaveable { mutableStateOf<String?>(null) }
    val selectedBook = library.books.firstOrNull { it.id == bookId }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) scope.launch {
            selectedFile = withContext(Dispatchers.IO) {
                try {
                    context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
                        if (cursor.moveToFirst()) cursor.getString(0) else null
                    }
                } catch (_: SecurityException) {
                    null
                } ?: uri.lastPathSegment
            }
        }
    }
    val openReader: (LibraryBook) -> Unit = {
        returnToBook = detail == DetailScreen.Book
        if (it.id != bookId) chapter = 0
        bookId = it.id
        detail = DetailScreen.Reader
    }
    val openBook: (LibraryBook) -> Unit = {
        if (it.id != bookId) chapter = 0
        bookId = it.id
        detail = DetailScreen.Book
    }
    val back: () -> Unit = {
        detail = if (detail == DetailScreen.Reader && returnToBook) DetailScreen.Book else null
    }
    val pickBook: () -> Unit = { picker.launch(arrayOf("application/epub+zip", "text/plain")) }

    BackHandler(enabled = detail != null, onBack = back)
    Column(Modifier.fillMaxSize().background(p.base).safeDrawingPadding()) {
        if (detail == DetailScreen.Reader && selectedBook != null) {
            ReaderScreen(selectedBook, chapter, back) { chapter = it }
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
                            if (activeDetail != null) GlyphButton(Glyph.Back, "Back", back)
                            Box(Modifier.weight(1f)) {
                                if (tab == Destination.Home && activeDetail == null) BrandedTitle()
                                else Text(
                                    activeDetail?.title ?: tab.title,
                                    style = MaterialTheme.typography.headlineSmall,
                                    modifier = Modifier.semantics { heading() },
                                )
                            }
                            if (activeDetail == null && (tab == Destination.Library || tab == Destination.Home)) {
                                GlyphButton(Glyph.Sync, "Sync with desktop") { detail = DetailScreen.Sync }
                            }
                            if (activeDetail == null && tab == Destination.Library) GlyphButton(Glyph.Add, "Add a book", pickBook)
                        }
                        Box(Modifier.weight(1f).widthIn(max = 1060.dp).fillMaxWidth()) {
                            when (activeDetail) {
                                DetailScreen.Book -> if (selectedBook != null) BookScreen(selectedBook) { openReader(selectedBook) }
                                DetailScreen.Sync -> SyncPreview(library.books)
                                DetailScreen.Activity -> ActivityPreview()
                                DetailScreen.Updates -> UpdatesScreen()
                                DetailScreen.Reader -> Unit
                                null -> when (tab) {
                                    Destination.Home -> HomeScreen(
                                        library, openReader, openBook, { tab = Destination.Library },
                                        { detail = DetailScreen.Activity }, pickBook,
                                    )
                                    Destination.Library -> LibraryScreen(library, openBook)
                                    Destination.Vocabulary -> VocabularyPreview()
                                    Destination.Settings -> SettingsPreview(appearance, onAppearance, { detail = DetailScreen.Sync }, { detail = DetailScreen.Updates })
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
    selectedFile?.let { name ->
        AlertDialog(
            onDismissRequest = { selectedFile = null }, title = { Text("Book selected") },
            text = { Text("$name\n\nBook import will be connected in Stage 1.") },
            confirmButton = { TextButton({ selectedFile = null }) { Text("Done") } },
        )
    }
}
