package io.github.caocaochan.hanstat

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.ReviewWhat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.roundToInt

/** Active "Back to the sentence" state while peeking at a card's book source. */
internal data class ReviewSentenceReturn(
    val bookId: String,
    val word: String,
    val sentence: String,
    val chapter: Int,
    val offset: Int,
)

/** Fresh sentence from a part of a user's book already read (non-destructive). */
internal data class FreshSentenceInfo(
    val sentence: String,
    val bookId: String,
    val bookTitle: String,
    val chapter: Int,
    val offset: Int,
)

internal data class PrepareExisting(
    val cardId: Long,
    val noteId: Long,
    val deckId: Long,
    val isNew: Boolean,
)

internal data class PrepareWordItem(
    val word: String,
    val reading: String,
    val meaning: String,
    val count: Int,
    val firstPos: Int,
    val sentence: String,
    val offset: Long,
    val existing: PrepareExisting?,
)

internal data class PrepareDeckChoice(
    val id: Long,
    val name: String,
    val path: String,
    val lang: String?,
)

internal data class PreparePlanModel(
    val bookId: String,
    val bookTitle: String,
    val chapter: Int,
    val chapterTitle: String,
    val lang: String,
    val totalTokens: Int,
    val knownTokens: Int,
    val words: List<PrepareWordItem>,
) {
    fun basePct(): Double =
        if (totalTokens <= 0) 100.0 else (knownTokens.toDouble() / totalTokens * 100.0).coerceIn(0.0, 100.0)

    fun withSelectedPct(selected: Set<Int>): Double {
        if (totalTokens <= 0) return 100.0
        val added = selected.sumOf { words.getOrNull(it)?.count ?: 0 }
        val known = (knownTokens + added).coerceAtMost(totalTokens)
        return (known.toDouble() / totalTokens * 100.0).coerceIn(0.0, 100.0)
    }
}

/** Chapter preparation state & actions (`prepare.png` left). */
internal class PrepareController(
    private val tab: ReviewTab,
    private val model: OfflineLibraryModel,
    private val scope: CoroutineScope,
) {
    var open by mutableStateOf(false)
        private set
    var loading by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    var book by mutableStateOf<ImportedBook?>(null)
        private set
    var chapter by mutableIntStateOf(0)
        private set
    var chapters by mutableStateOf<List<Pair<Int, String>>>(emptyList())
        private set
    var plan by mutableStateOf<PreparePlanModel?>(null)
        private set
    var selected by mutableStateOf<Set<Int>>(emptySet())
    var byChapterOrder by mutableStateOf(false)
    var decks by mutableStateOf<List<PrepareDeckChoice>>(emptyList())
        private set
    var deckId by mutableStateOf<Long?>(null)
    var submitting by mutableStateOf(false)
        private set
    private var seq = 0

    fun openFromHero() {
        val books = model.books
        val first = books.firstOrNull()
        if (first == null) {
            tab.notice = "Add a book to your Library first" to null
            return
        }
        val ch = model.currentPlace(first.id)?.position?.spine?.toInt() ?: 0
        openForBook(first, ch)
    }

    fun openForBook(target: ImportedBook, initialChapter: Int) {
        if (!tab.enabled) return
        book = target
        chapter = initialChapter.coerceAtLeast(0)
        plan = null
        error = null
        selected = emptySet()
        deckId = null
        byChapterOrder = false
        submitting = false
        open = true
        loadPlan(target, chapter)
    }

    fun selectChapter(ch: Int) {
        val target = book ?: return
        chapter = ch
        loadPlan(target, ch)
    }

    fun close() {
        open = false
        submitting = false
    }

    private fun loadPlan(target: ImportedBook, ch: Int) {
        val desk = tab.desk
        if (desk == null) {
            loading = true
            error = null
            tab.whenOpen {
                if (open && book?.id == target.id && chapter == ch) {
                    loadPlan(target, ch)
                }
            }
            return
        }
        loading = true
        error = null
        val mySeq = ++seq
        scope.launch {
            val result = withContext(Dispatchers.IO) {
                runCatching {
                    val matcher = model.currentMatcher()
                        ?: error("Vocabulary is still loading…")
                    val dict = runCatching { model.dictStore.openEngine() }.getOrNull()
                    target.open().use { reader ->
                        val info = reader.info()
                        val chCount = info.chapterCount.toInt().coerceAtLeast(1)
                        val tocBySpine = info.contents.associate { it.spine.toInt() to it.label }
                        val chList = (0 until chCount).map { idx ->
                            idx to (tocBySpine[idx]?.takeIf { it.isNotBlank() } ?: "Chapter ${idx + 1}")
                        }
                        val clamped = ch.coerceIn(0, chCount - 1)
                        val chTitle = chList[clamped].second
                        val raw = desk.prepareChapterPlan(
                            reader,
                            clamped.toUInt(),
                            matcher,
                            dict,
                            target.id,
                            target.title,
                            chTitle,
                        )
                        val root = JSONObject(raw)
                        val p = root.getJSONObject("plan")
                        val words = p.parts("words").map { w ->
                            val ex = w.obj("existing")?.let { e ->
                                PrepareExisting(
                                    cardId = e.optLong("card_id"),
                                    noteId = e.optLong("note_id"),
                                    deckId = e.optLong("deck_id"),
                                    isNew = e.optBoolean("is_new"),
                                )
                            }
                            PrepareWordItem(
                                word = w.str("word"),
                                reading = w.str("reading"),
                                meaning = w.str("meaning"),
                                count = w.optInt("count", 1),
                                firstPos = w.optInt("first_pos"),
                                sentence = w.str("sentence"),
                                offset = w.optLong("offset"),
                                existing = ex,
                            )
                        }
                        val defaults = root.values("default_selected")
                            .filterIsInstance<Number>()
                            .map { it.toInt() }
                            .toSet()
                        val deckList = root.parts("decks").map { d ->
                            PrepareDeckChoice(
                                id = d.optLong("id"),
                                name = d.str("name"),
                                path = d.str("path"),
                                lang = d.optString("lang").takeIf { it.isNotBlank() && it != "null" },
                            )
                        }
                        Triple(
                            chList to clamped,
                            PreparePlanModel(
                                bookId = p.str("book_id"),
                                bookTitle = p.str("book_title"),
                                chapter = p.optInt("chapter"),
                                chapterTitle = p.str("chapter_title"),
                                lang = p.optString("lang").ifBlank { target.language.dictCode },
                                totalTokens = p.optInt("total_tokens"),
                                knownTokens = p.optInt("known_tokens"),
                                words = words,
                            ),
                            defaults to deckList,
                        )
                    }
                }
            }
            if (mySeq != seq) return@launch
            loading = false
            result.onSuccess { (chData, planModel, extra) ->
                chapters = chData.first
                chapter = chData.second
                plan = planModel
                selected = extra.first
                decks = extra.second
                if (deckId == null) {
                    deckId = tab.summary?.plusDeck(planModel.lang)?.takeIf { id -> extra.second.any { it.id == id } }
                }
            }.onFailure {
                error = tab.said(it)
            }
        }
    }

    fun toggle(idx: Int) {
        selected = if (idx in selected) selected - idx else selected + idx
    }

    fun toggleAll() {
        val n = plan?.words?.size ?: 0
        selected = if (selected.size == n && n > 0) emptySet() else (0 until n).toSet()
    }

    fun commit() {
        val currentPlan = plan ?: return
        val desk = tab.desk ?: return
        if (selected.isEmpty() || submitting) return
        submitting = true
        val newItems = JSONArray()
        val pullForward = mutableListOf<Long>()
        for (idx in selected.sorted()) {
            val w = currentPlan.words.getOrNull(idx) ?: continue
            if (w.existing != null) {
                pullForward += w.existing.cardId
            } else {
                newItems.put(
                    JSONObject()
                        .put("word", w.word)
                        .put("reading", w.reading)
                        .put("meaning", w.meaning)
                        .put("sentence", w.sentence)
                        .put("offset", w.offset),
                )
            }
        }
        scope.launch {
            val done = withContext(Dispatchers.IO) {
                runCatching {
                    val raw = desk.commitPrepareChapter(
                        deckId,
                        currentPlan.lang,
                        currentPlan.bookId,
                        currentPlan.bookTitle,
                        currentPlan.chapter.toUInt(),
                        newItems.toString(),
                        pullForward,
                    )
                    JSONObject(raw)
                }
            }
            submitting = false
            done.onSuccess { res ->
                val added = res.optJSONArray("added_notes")
                if (added != null) {
                    for (i in 0 until added.length()) {
                        val pair = added.optJSONArray(i) ?: continue
                        val word = pair.optString(0)
                        val noteId = pair.optLong(1)
                        if (word.isNotBlank()) {
                            model.history.event(
                                kind = "card",
                                lang = currentPlan.lang,
                                word = word,
                                book = currentPlan.bookId,
                                extra = JSONObject().put("note", noteId),
                            )
                        }
                    }
                }
                val cardIds = res.values("card_ids")
                    .filterIsInstance<Number>()
                    .map { it.toLong() }
                open = false
                tab.maker.changed()
                tab.syncKnownWords()
                tab.wanted = true
                if (cardIds.isNotEmpty()) {
                    tab.study(ReviewWhat.Cards(cardIds))
                }
            }.onFailure {
                error = tab.said(it)
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ReviewPrepareSheet(tab: ReviewTab) {
    val ctrl = tab.prepare
    if (!ctrl.open) return
    val p = LocalYedu.current
    var chapterMenu by remember { mutableStateOf(false) }
    var deckMenu by remember { mutableStateOf(false) }

    YeduSheet(ctrl::close) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 20.dp).padding(bottom = 24.dp),
            Arrangement.spacedBy(12.dp),
        ) {
            Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(
                        "Prepare Chapter ${ctrl.chapter + 1}",
                        Modifier.semantics { heading() },
                        style = MaterialTheme.typography.titleLarge,
                    )
                    val chTitle = ctrl.plan?.chapterTitle
                        ?: ctrl.chapters.firstOrNull { it.first == ctrl.chapter }?.second
                        ?: "Chapter ${ctrl.chapter + 1}"
                    Text(
                        "${ctrl.book?.title.orEmpty()} · $chTitle",
                        color = p.muted,
                        style = MaterialTheme.typography.bodySmall,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                if (ctrl.chapters.size > 1) {
                    Box {
                        val shape = RoundedCornerShape(8.dp)
                        Row(
                            Modifier
                                .clip(shape)
                                .background(p.surface)
                                .border(1.dp, p.border, shape)
                                .clickable { chapterMenu = true }
                                .padding(horizontal = 10.dp, vertical = 6.dp),
                            horizontalArrangement = Arrangement.spacedBy(4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text("Chapter", style = MaterialTheme.typography.labelMedium, color = p.accentText)
                            Symbol(Glyph.Expand, p.accentText, 14)
                        }
                        DropdownMenu(chapterMenu, { chapterMenu = false }) {
                            ctrl.chapters.forEach { (idx, label) ->
                                DropdownMenuItem(
                                    text = { Text("${idx + 1}. $label", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                                    trailingIcon = if (idx == ctrl.chapter) ({ Symbol(Glyph.Confirm, p.accentText, 16) }) else null,
                                    onClick = { chapterMenu = false; ctrl.selectChapter(idx) },
                                )
                            }
                        }
                    }
                }
            }

            when {
                ctrl.loading -> Text("Finding unknown words in this chapter…", color = p.muted, modifier = Modifier.padding(vertical = 24.dp))
                ctrl.error != null -> Text(ctrl.error.orEmpty(), color = p.red)
                ctrl.plan != null -> {
                    val plan = ctrl.plan!!
                    val basePct = plan.basePct().roundToInt()
                    val afterPct = plan.withSelectedPct(ctrl.selected).roundToInt()
                    val selCount = ctrl.selected.size
                    val pullCount = ctrl.selected.count { plan.words.getOrNull(it)?.existing != null }
                    val newCount = (selCount - pullCount).coerceAtLeast(0)

                    // Coverage banner
                    val covShape = RoundedCornerShape(10.dp)
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .clip(covShape)
                            .background(if (p.isEInk) p.base else p.green.copy(alpha = if (p.dark) 0.14f else 0.10f))
                            .border(1.dp, if (p.isEInk) p.border else p.green.copy(alpha = 0.35f), covShape)
                            .padding(horizontal = 14.dp, vertical = 10.dp),
                        Arrangement.spacedBy(10.dp),
                        Alignment.CenterVertically,
                    ) {
                        Symbol(Glyph.Learned, p.green, 18)
                        Text(
                            if (selCount == 0) "You already know $basePct% of this chapter."
                            else "With these ${many(selCount, "card")} you will know $afterPct% of the chapter, up from $basePct%.",
                            style = MaterialTheme.typography.bodyMedium,
                            fontWeight = FontWeight.Medium,
                        )
                    }

                    // Controls row
                    Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
                        Row(
                            Modifier
                                .clip(RoundedCornerShape(6.dp))
                                .clickable { ctrl.byChapterOrder = !ctrl.byChapterOrder }
                                .padding(horizontal = 6.dp, vertical = 4.dp),
                            horizontalArrangement = Arrangement.spacedBy(4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Symbol(Glyph.Sort, p.muted, 14)
                            Text(
                                if (ctrl.byChapterOrder) "Chapter order" else "By usefulness",
                                color = p.muted,
                                style = MaterialTheme.typography.labelMedium,
                            )
                        }
                        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                            if (ctrl.decks.isNotEmpty()) {
                                Box {
                                    val deckName = ctrl.decks.firstOrNull { it.id == ctrl.deckId }?.name ?: "Words from books"
                                    Row(
                                        Modifier
                                            .clip(RoundedCornerShape(6.dp))
                                            .clickable { deckMenu = true }
                                            .padding(horizontal = 6.dp, vertical = 4.dp),
                                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Text(deckName, style = MaterialTheme.typography.labelMedium, color = p.muted)
                                        Symbol(Glyph.Expand, p.muted, 14)
                                    }
                                    DropdownMenu(deckMenu, { deckMenu = false }) {
                                        DropdownMenuItem(
                                            text = { Text("Default (Words from books)", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                                            trailingIcon = if (ctrl.deckId == null) ({ Symbol(Glyph.Confirm, p.accentText, 16) }) else null,
                                            onClick = { deckMenu = false; ctrl.deckId = null },
                                        )
                                        ctrl.decks.forEach { d ->
                                            DropdownMenuItem(
                                                text = { Text(d.path, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                                                trailingIcon = if (ctrl.deckId == d.id) ({ Symbol(Glyph.Confirm, p.accentText, 16) }) else null,
                                                onClick = { deckMenu = false; ctrl.deckId = d.id },
                                            )
                                        }
                                    }
                                }
                            }
                            Text(
                                if (selCount == plan.words.size && plan.words.isNotEmpty()) "Clear" else "Select all",
                                color = p.accentText,
                                style = MaterialTheme.typography.labelMedium,
                                modifier = Modifier
                                    .clip(RoundedCornerShape(6.dp))
                                    .clickable(onClick = ctrl::toggleAll)
                                    .padding(horizontal = 6.dp, vertical = 4.dp),
                            )
                        }
                    }

                    // Checklist
                    val order = remember(plan, ctrl.byChapterOrder) {
                        val indices = plan.words.indices.toList()
                        if (ctrl.byChapterOrder) indices.sortedBy { plan.words[it].firstPos }
                        else indices.sortedWith(compareByDescending<Int> { plan.words[it].count }.thenBy { plan.words[it].firstPos })
                    }
                    if (order.isEmpty()) {
                        Text(
                            "No unknown words left in this chapter — you are ready to read!",
                            color = p.muted,
                            modifier = Modifier.padding(vertical = 20.dp),
                        )
                    } else {
                        Column(
                            Modifier.fillMaxWidth().heightIn(max = 250.dp).verticalScroll(rememberScrollState()),
                            Arrangement.spacedBy(6.dp),
                        ) {
                            order.forEach { idx ->
                                val w = plan.words[idx]
                                val checked = idx in ctrl.selected
                                val rowShape = RoundedCornerShape(10.dp)
                                Row(
                                    Modifier
                                        .fillMaxWidth()
                                        .clip(rowShape)
                                        .background(
                                            when {
                                                !checked -> if (p.isEInk) p.base else p.surface
                                                p.isEInk -> p.base
                                                else -> p.accent.copy(alpha = if (p.dark) 0.12f else 0.08f)
                                            },
                                        )
                                        .border(
                                            if (checked && p.isEInk) 2.dp else 1.dp,
                                            if (checked) (if (p.isEInk) p.text else p.accent.copy(alpha = 0.45f)) else p.border,
                                            rowShape,
                                        )
                                        .clickable { ctrl.toggle(idx) }
                                        .padding(horizontal = 12.dp, vertical = 9.dp),
                                    Arrangement.spacedBy(10.dp),
                                    Alignment.CenterVertically,
                                ) {
                                    Box(
                                        Modifier
                                            .size(20.dp)
                                            .clip(RoundedCornerShape(5.dp))
                                            .background(if (checked) p.accent else androidx.compose.ui.graphics.Color.Transparent)
                                            .border(1.5.dp, if (checked) p.accent else p.border, RoundedCornerShape(5.dp)),
                                        contentAlignment = Alignment.Center,
                                    ) {
                                        if (checked) Symbol(Glyph.Confirm, p.onAccent, 13)
                                    }
                                    Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
                                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                                            Text(w.word, fontWeight = FontWeight.SemiBold)
                                            if (w.reading.isNotBlank()) {
                                                Text(w.reading, color = p.muted, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                            }
                                        }
                                        if (w.existing != null) {
                                            Text(
                                                if (w.existing.isNew) "Already a new card · will come first" else "Already in Review",
                                                color = p.accentText,
                                                style = MaterialTheme.typography.labelSmall,
                                            )
                                        } else if (w.meaning.isNotBlank()) {
                                            Text(w.meaning, color = p.muted, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                        }
                                    }
                                    Text(
                                        "${w.count}×",
                                        color = p.muted,
                                        style = MaterialTheme.typography.labelMedium,
                                        modifier = Modifier
                                            .clip(RoundedCornerShape(6.dp))
                                            .background(p.mantle)
                                            .padding(horizontal = 7.dp, vertical = 2.dp),
                                    )
                                }
                            }
                        }
                    }

                    val goLabel = when {
                        ctrl.submitting -> "Preparing…"
                        pullCount > 0 && newCount == 0 -> "Bring ${many(pullCount, "card")} forward and start"
                        pullCount > 0 -> "Add ${many(newCount, "card")} + bring $pullCount forward"
                        else -> "Add ${many(selCount, "card")} and start"
                    }
                    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
                        ReviewButton("Cancel", Modifier.weight(1f), onClick = ctrl::close)
                        ReviewButton(goLabel, Modifier.weight(1.6f), main = true, enabled = selCount > 0 && !ctrl.submitting, onClick = ctrl::commit)
                    }
                }
            }
        }
    }
}

/** Bottom bar shown in the Reader when peeking at a card's source sentence (`prepare.png` right). */
@Composable
internal fun ReviewReturnBar(
    ret: ReviewSentenceReturn,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val p = LocalYedu.current
    val shape = RoundedCornerShape(14.dp)
    Surface(
        modifier = modifier
            .navigationBarsPadding()
            .padding(horizontal = 16.dp, vertical = 14.dp)
            .fillMaxWidth(),
        shape = shape,
        color = p.surface,
        tonalElevation = if (p.isEInk) 0.dp else 6.dp,
        shadowElevation = if (p.isEInk) 0.dp else 8.dp,
        border = androidx.compose.foundation.BorderStroke(1.dp, if (p.isEInk) p.text else p.accent.copy(alpha = 0.45f)),
    ) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 11.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            Symbol(Glyph.Review, p.accentText, 20)
            Column(Modifier.weight(1f)) {
                Text(
                    if (ret.word.isBlank()) "Card source" else "Card: ${ret.word}",
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    "You are looking at where it came from.",
                    color = p.muted,
                    style = MaterialTheme.typography.bodySmall,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            ReviewButton("Back to review", main = true, onClick = onBack)
        }
    }
}

/** Home Review card (`home.png`). Shown only while Review is enabled. */
@Composable
internal fun ReviewHomeCard(
    tab: ReviewTab,
    onDecks: () -> Unit,
    onStart: () -> Unit,
    modifier: Modifier = Modifier,
) {
    if (!tab.enabled) return
    val p = LocalYedu.current
    val s = tab.summary
    val waiting = s?.counts?.all ?: 0
    val done = s?.done ?: 0
    val totalToday = done + waiting
    val frac = if (totalToday > 0) (done.toFloat() / totalToday).coerceIn(0f, 1f) else 0f
    val allDone = s != null && waiting == 0 && done > 0
    val streak = s?.streak ?: 0
    val headline = when {
        s == null -> "Opening your cards…"
        waiting > 0 -> "${many(waiting, "card")} waiting"
        done > 0 -> "All done for today"
        else -> "No cards waiting"
    }
    val minutesText = s?.minutes?.takeIf { waiting > 0 }?.let { "about ${lasting(it)}" }
    val subline = when {
        minutesText != null && done > 0 -> "$minutesText · ${formatCount(done.toLong())} done today"
        minutesText != null -> minutesText
        done > 0 -> "${formatCount(done.toLong())} reviewed today"
        s != null && s.cards == 0 -> "Import an Anki deck or start from a book"
        else -> "You are caught up for now"
    }

    YeduCard(modifier = modifier) {
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
            Box(Modifier.size(58.dp), contentAlignment = Alignment.Center) {
                val trackColor = p.border
                val arcColor = if (allDone) p.green else p.accent
                Canvas(Modifier.size(58.dp)) {
                    val stroke = Stroke(width = 6.dp.toPx(), cap = StrokeCap.Round)
                    drawArc(trackColor, 0f, 360f, false, style = stroke)
                    if (frac > 0f) drawArc(arcColor, -90f, 360f * frac, false, style = stroke)
                }
                Text(
                    if (totalToday > 0) "$done/$totalToday" else "0",
                    style = MaterialTheme.typography.labelSmall,
                    fontWeight = FontWeight.SemiBold,
                )
            }
            Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        "REVIEW",
                        style = MaterialTheme.typography.labelSmall,
                        color = p.muted,
                        fontWeight = FontWeight.SemiBold,
                    )
                    if (streak > 0) {
                        Row(
                            Modifier
                                .clip(CircleShape)
                                .background(if (p.isEInk) p.mantle else p.peach.copy(alpha = if (p.dark) 0.16f else 0.12f))
                                .padding(horizontal = 7.dp, vertical = 2.dp),
                            Arrangement.spacedBy(3.dp),
                            Alignment.CenterVertically,
                        ) {
                            Symbol(Glyph.Streak, p.peach, 11)
                            Text(
                                "${formatCount(streak.toLong())} day streak",
                                style = MaterialTheme.typography.labelSmall,
                                color = p.peach,
                                fontWeight = FontWeight.SemiBold,
                            )
                        }
                    }
                }
                Text(headline, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                Text(subline, style = MaterialTheme.typography.bodySmall, color = p.muted)
            }
        }
        Spacer(Modifier.size(4.dp))
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
            ReviewButton("Decks", Modifier.weight(1f), Glyph.Decks, onClick = onDecks)
            ReviewButton(
                if (waiting > 0) "Start review" else "Open Review",
                Modifier.weight(1.4f),
                if (waiting > 0) Glyph.Play else Glyph.Review,
                main = true,
                onClick = onStart,
            )
        }
    }
}
