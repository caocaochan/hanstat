package io.github.caocaochan.hanstat

import android.webkit.WebView
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.text.htmlEncode
import java.util.Locale

private enum class ReaderPanel { Contents, Find, Appearance, Actions }

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ReaderScreen(book: LibraryBook, initialChapter: Int, onBack: () -> Unit, onProgress: (Int) -> Unit) {
    val p = LocalYedu.current
    val lastChapter = book.chapters.lastIndex
    var chapter by rememberSaveable(book.id) { mutableIntStateOf(initialChapter.coerceIn(0, lastChapter)) }
    var peek by rememberSaveable(book.id) { mutableStateOf<Int?>(null) }
    var panel by rememberSaveable { mutableStateOf<ReaderPanel?>(null) }
    var fontSize by rememberSaveable { mutableFloatStateOf(22f) }
    var vertical by rememberSaveable { mutableStateOf(false) }
    var bookmarked by rememberSaveable(book.id) { mutableStateOf<Int?>(null) }
    var query by rememberSaveable(book.id) { mutableStateOf("") }
    val visible = peek ?: chapter
    val entry = book.chapters[visible]
    val turn: (Int) -> Unit = { next ->
        if (peek == null) {
            chapter = next.coerceIn(0, lastChapter)
            onProgress(chapter)
        } else peek = next.coerceIn(0, lastChapter)
    }

    Column(Modifier.fillMaxSize().background(p.base)) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 3.dp), verticalAlignment = Alignment.CenterVertically) {
            GlyphButton(Glyph.Back, "Back", onBack)
            Column(Modifier.weight(1f)) {
                Text(book.title, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(entry.title, style = MaterialTheme.typography.bodySmall, color = p.muted, maxLines = 1)
            }
            GlyphButton(Glyph.Contents, "Contents") { panel = ReaderPanel.Contents }
            TextButton(onClick = { panel = ReaderPanel.Appearance }) { Text("Aa") }
            GlyphButton(Glyph.More, "Reading tools") { panel = ReaderPanel.Actions }
        }
        HorizontalDivider(color = p.border.copy(alpha = 0.6f))
        if (peek != null) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("Search result", Modifier.weight(1f), color = p.muted, style = MaterialTheme.typography.bodySmall)
                TextButton(onClick = { peek = null; query = "" }) { Text("Back to place") }
                TextButton(onClick = { chapter = visible; peek = null; query = ""; onProgress(chapter) }) { Text("Read here") }
            }
        }
        ChapterViewport(
            book.language.tag, entry, fontSize.toInt(), vertical, p.base, p.text, p.muted,
            if (peek != null) query.trim() else "", Modifier.weight(1f).fillMaxWidth(),
        )
        HorizontalDivider(color = p.border.copy(alpha = 0.6f))
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(3.dp),
        ) {
            GlyphButton(Glyph.Previous, "Previous chapter") { turn(visible - 1) }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(5.dp)) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    Text("Chapter ${visible + 1} of ${book.chapters.size}", color = p.muted, style = MaterialTheme.typography.bodySmall)
                    Text("${(visible + 1) * 100 / book.chapters.size}%", color = p.accentText, style = MaterialTheme.typography.labelSmall)
                }
                ProgressLine((visible + 1f) / book.chapters.size, p.accent, Modifier.fillMaxWidth())
            }
            GlyphButton(Glyph.Next, "Next chapter") { turn(visible + 1) }
        }
    }

    val activePanel = panel
    if (activePanel != null) {
        ModalBottomSheet(onDismissRequest = { panel = null }) {
            Column(
                Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(start = 22.dp, end = 22.dp, bottom = 22.dp),
                verticalArrangement = Arrangement.spacedBy(9.dp),
            ) {
                when (activePanel) {
                    ReaderPanel.Contents -> {
                        SectionHeading("Contents")
                        book.chapters.forEachIndexed { index, item ->
                            ActionRow(item.title, if (index == chapter) "Current chapter" else null) {
                                chapter = index
                                peek = null
                                onProgress(index)
                                panel = null
                            }
                        }
                    }
                    ReaderPanel.Find -> {
                        SectionHeading("Find in book")
                        OutlinedTextField(query, { query = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text("Search text") })
                        val term = query.trim()
                        if (term.isNotEmpty()) {
                            val hits = book.chapters.mapIndexedNotNull { index, item ->
                                item.paragraphs.firstOrNull { it.contains(term, ignoreCase = true) }?.let { index to it }
                            }
                            if (hits.isEmpty()) Text("No matches", color = p.muted)
                            hits.forEach { (index, excerpt) ->
                                ActionRow(book.chapters[index].title, excerpt.take(72)) { peek = index; panel = null }
                            }
                        }
                    }
                    ReaderPanel.Appearance -> {
                        SectionHeading("Reading appearance")
                        val sizeControl = remember { SliderState(fontSize, steps = 18, trackRange = 16f..35f) }
                        Text("Text size · ${sizeControl.value.toInt()}", style = MaterialTheme.typography.labelLarge)
                        Slider(
                            state = sizeControl,
                            onValueChange = { sizeControl.value = it },
                            onValueChangeFinished = { fontSize = sizeControl.value },
                        )
                        Row(horizontalArrangement = Arrangement.spacedBy(9.dp)) {
                            FilterChip(!vertical, { vertical = false }, { Text("Horizontal") })
                            FilterChip(vertical, { vertical = true }, { Text("Vertical") })
                        }
                    }
                    ReaderPanel.Actions -> {
                        SectionHeading("Reading tools")
                        ActionRow("Find in book", glyph = Glyph.Search) { panel = ReaderPanel.Find }
                        ActionRow(if (bookmarked == visible) "Remove bookmark" else "Bookmark this chapter", glyph = Glyph.Bookmark) {
                            bookmarked = if (bookmarked == visible) null else visible
                        }
                        val saved = bookmarked
                        if (saved != null) ActionRow("Go to bookmark", book.chapters[saved].title) { turn(saved); panel = null }
                    }
                }
            }
        }
    }
}

private class ChapterWebView(context: android.content.Context) : WebView(context) {
    var pageHtml: String? = null
    var searchText = ""
}

@Composable
private fun ChapterViewport(
    language: String, chapter: ReaderChapter, fontSize: Int, vertical: Boolean, paper: Color,
    ink: Color, muted: Color, search: String, modifier: Modifier,
) {
    val html = remember(language, chapter, fontSize, vertical, paper, ink, muted) {
        val flow = if (vertical) "writing-mode: vertical-rl; height: 100%;" else ""
        val text = chapter.paragraphs.joinToString("") { "<p>${it.htmlEncode()}</p>" }
        """<!doctype html><html lang="$language"><head><meta charset="utf-8">
            <meta name="viewport" content="width=device-width, initial-scale=1">
            <meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
            <style>
                html { height: 100%; background: ${paper.cssHex()}; color: ${ink.cssHex()}; }
                body { box-sizing: border-box; margin: auto; max-width: 46rem; padding: 21px 24px 24px;
                       font: ${fontSize}px/1.82 serif; overflow-wrap: anywhere; $flow }
                h1 { font-size: .73em; color: ${muted.cssHex()}; margin: 0 0 1.15em; font-weight: normal; }
                p { margin: 0 0 .84em; text-indent: 2em; }
            </style></head><body><h1>${chapter.title.htmlEncode()}</h1>$text</body></html>""".trimIndent()
    }
    AndroidView(
        factory = { context ->
            ChapterWebView(context).apply {
                settings.allowFileAccess = false
                settings.allowContentAccess = false
                settings.blockNetworkLoads = true
                webViewClient = object : android.webkit.WebViewClient() {
                    override fun onPageFinished(view: WebView, url: String?) {
                        if (searchText.isNotEmpty()) view.findAllAsync(searchText)
                    }
                }
            }
        },
        modifier = modifier,
        onRelease = { it.destroy() },
        update = { view ->
            view.setBackgroundColor(paper.toArgb())
            val searchChanged = view.searchText != search
            view.searchText = search
            if (view.pageHtml != html) {
                view.pageHtml = html
                view.loadDataWithBaseURL("https://reader.yedu.invalid/", html, "text/html", "UTF-8", null)
            } else if (searchChanged) {
                if (search.isBlank()) view.clearMatches() else view.findAllAsync(search)
            }
        },
    )
}

private fun Color.cssHex(): String = String.format(Locale.ROOT, "#%06x", toArgb() and 0xffffff)
