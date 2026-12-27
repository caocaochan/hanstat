package io.github.caocaochan.hanstat

import android.content.Intent
import android.graphics.BitmapFactory
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.ScrollableDefaults
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import java.text.NumberFormat
import kotlinx.coroutines.launch

@Composable
internal fun LastingTalesIcon(
    size: Dp,
    tint: Color,
    modifier: Modifier = Modifier,
) {
    Image(
        painter = painterResource(R.drawable.lastingtales_icon),
        contentDescription = null,
        colorFilter = ColorFilter.tint(tint),
        contentScale = ContentScale.Fit,
        modifier = modifier.size(size),
    )
}

@Composable
internal fun LastingTalesIconButton(
    description: String,
    tint: Color,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    IconButton(
        onClick = onClick,
        modifier = modifier.semantics { contentDescription = description },
    ) {
        LastingTalesIcon(size = 20.dp, tint = tint)
    }
}

internal enum class LtModalTab(val label: String) {
    Overview("Journey"),
    Finish("Finish"),
    EditCounts("Edit Counts"),
    Link("Search & Link"),
    Suggest("Suggest Title"),
}

internal sealed class LastingTalesModalTarget {
    data class Book(
        val book: ImportedBook,
        val currentSpine: Int?,
        val initialTab: LtModalTab? = null,
    ) : LastingTalesModalTarget()

    data class StandaloneJourney(
        val journey: LtJourney,
    ) : LastingTalesModalTarget()
}

// =============================================================================
// Settings → LastingTales Screen
// =============================================================================

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun LastingTalesSettingsScreen(
    model: LastingTalesModel,
    localBooks: List<ImportedBook>,
    onManageBook: (ImportedBook) -> Unit,
    onFinishJourney: (LtJourney, ImportedBook?) -> Unit,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val nf = remember { NumberFormat.getIntegerInstance() }
    val booksById = remember(localBooks) { localBooks.associateBy { it.id } }
    var confirmDisconnect by rememberSaveable { mutableStateOf(false) }

    if (confirmDisconnect) {
        AlertDialog(
            onDismissRequest = { confirmDisconnect = false },
            title = { Text("Disconnect LastingTales?") },
            text = {
                Text("Your stored LastingTales token will be removed from Android Keystore. Linked book records stay locally unless unlinked.")
            },
            confirmButton = {
                Button(
                    onClick = {
                        confirmDisconnect = false
                        model.disconnect()
                    },
                    colors = ButtonDefaults.buttonColors(containerColor = p.red, contentColor = p.onAccent),
                ) { Text("Disconnect") }
            },
            dismissButton = {
                TextButton(onClick = { confirmDisconnect = false }) { Text("Cancel") }
            },
        )
    }

    LazyColumn(
        contentPadding = PaddingValues(
            horizontal = if (BuildConfig.EREADER_BUILD) 14.dp else 20.dp,
            vertical = if (BuildConfig.EREADER_BUILD) 10.dp else 16.dp,
        ),
        verticalArrangement = Arrangement.spacedBy(14.dp),
        flingBehavior = if (BuildConfig.EREADER_BUILD) EInkZeroFling else ScrollableDefaults.flingBehavior(),
    ) {
        // 1. Connection Hero Card
        item {
            LtCard {
                Row(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(
                        Modifier
                            .size(44.dp)
                            .clip(RoundedCornerShape(12.dp))
                            .background(p.mauve.copy(alpha = if (p.dark) 0.22f else 0.14f))
                            .border(1.dp, p.mauve.copy(alpha = 0.35f), RoundedCornerShape(12.dp)),
                        contentAlignment = Alignment.Center,
                    ) {
                        LastingTalesIcon(24.dp, p.mauve)
                    }
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Text(
                                "LastingTales Reading Log",
                                style = MaterialTheme.typography.titleMedium,
                                color = p.text,
                            )
                            when {
                                model.signingIn -> LtPill("Connecting…", p.peach)
                                model.connected -> LtPill("Connected", p.green)
                                else -> LtPill("Not connected", p.muted)
                            }
                        }
                        Text(
                            "Link books, track journeys, edit chapter counts & suggest missing titles.",
                            style = MaterialTheme.typography.bodySmall,
                            color = p.muted,
                        )
                    }
                }

                Row(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    when {
                        model.signingIn -> {
                            CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp, color = p.accent)
                            Text(
                                "Waiting for browser…",
                                style = MaterialTheme.typography.bodySmall,
                                color = p.muted,
                                modifier = Modifier.weight(1f),
                            )
                            OutlinedButton(onClick = model::cancelSignIn) { Text("Cancel") }
                        }
                        model.connected -> {
                            OutlinedButton(
                                onClick = { confirmDisconnect = true },
                                modifier = Modifier.fillMaxWidth(),
                            ) { Text("Disconnect LastingTales") }
                        }
                        else -> {
                            Button(
                                onClick = { model.beginSignIn(context) },
                                enabled = model.sessionProbed,
                                modifier = Modifier.fillMaxWidth(),
                            ) { Text("Connect LastingTales") }
                        }
                    }
                }

                HorizontalDivider(color = p.border.copy(alpha = 0.6f))
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(
                        "Refresh token stored in Android Keystore. Access tokens stay in memory only.",
                        style = MaterialTheme.typography.bodySmall,
                        color = p.muted,
                    )
                    TextButton(
                        onClick = {
                            runCatching {
                                context.startActivity(
                                    Intent(Intent.ACTION_VIEW, Uri.parse(LastingTalesIntegrationUrl)).apply {
                                        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                                    },
                                )
                            }
                        },
                        contentPadding = PaddingValues(horizontal = 4.dp, vertical = 2.dp),
                    ) {
                        Text("Connected apps & monthly usage", color = p.accentText)
                        Spacer(Modifier.width(4.dp))
                        Symbol(Glyph.GoToSource, p.accentText, 14)
                    }
                }

                model.statusMessage?.let { msg -> LtBanner(msg, p.green) }
                model.errorMessage?.let { err -> LtBanner(err, p.peach) }
                if (model.isRateLimitedNow) {
                    LtBanner(
                        "Monthly API limit reached (1,000 requests/month UTC). Requests are paused until next month.",
                        p.red,
                    )
                }
            }
        }

        // 2. Progress Posting Preferences Card
        item {
            LtCard {
                LtKicker("PROGRESS POSTING")
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    LtPostMode.entries.forEach { mode ->
                        LtChoiceChip(
                            selected = model.postMode == mode,
                            onClick = { model.setPostMode(mode) },
                            label = mode.label,
                        )
                    }
                }
                Text(
                    model.postMode.description,
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                )
                HorizontalDivider(color = p.border.copy(alpha = 0.6f))
                Row(
                    Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text("Fetch open journeys on startup", style = MaterialTheme.typography.titleSmall, color = p.text)
                        Text(
                            "Makes one GET /journeys call when 夜读 opens (never polled on a timer).",
                            style = MaterialTheme.typography.bodySmall,
                            color = p.muted,
                        )
                    }
                    YeduSwitch(
                        checked = model.fetchJourneysOnStart,
                        onCheckedChange = model::setFetchJourneysOnStart,
                    )
                }
            }
        }

        // 3. Open Journeys Card (when connected)
        if (model.connected) {
            item {
                LtCard {
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Row(
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            LtKicker("OPEN JOURNEYS")
                            LtPill(model.journeys.size.toString(), p.mauve)
                        }
                        OutlinedButton(
                            onClick = model::refreshJourneys,
                            enabled = !model.busyJourneys && !model.isRateLimitedNow,
                            contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp),
                        ) {
                            Text(if (model.busyJourneys) "Refreshing…" else "Refresh")
                        }
                    }

                    if (model.journeys.isEmpty()) {
                        Box(
                            Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(10.dp))
                                .background(p.mantle)
                                .padding(14.dp),
                        ) {
                            Text(
                                "No open journeys cached yet. Tap Refresh to fetch your open books and web novels.",
                                style = MaterialTheme.typography.bodySmall,
                                color = p.muted,
                            )
                        }
                    } else {
                        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                            model.journeys.forEach { journey ->
                                val linkedBook = model.links.entries
                                    .firstOrNull { (_, l) -> l.journeyId == journey.journeyId }
                                    ?.key
                                    ?.let { booksById[it] }
                                LtSettingsJourneyRow(
                                    journey = journey,
                                    linkedBook = linkedBook,
                                    rateLimited = model.isRateLimitedNow,
                                    nf = nf,
                                    onManage = linkedBook?.let { b -> { onManageBook(b) } },
                                    onFinish = { onFinishJourney(journey, linkedBook) },
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun LtSettingsJourneyRow(
    journey: LtJourney,
    linkedBook: ImportedBook?,
    rateLimited: Boolean,
    nf: NumberFormat,
    onManage: (() -> Unit)?,
    onFinish: () -> Unit,
) {
    val p = LocalYedu.current
    val progVal = journey.progress ?: 0
    val frac = journey.total?.takeIf { it > 0 }?.let { (progVal.toFloat() / it.toFloat()).coerceIn(0f, 1f) }
    val progText = when {
        journey.progress != null && journey.total != null ->
            "Ch. ${nf.format(journey.progress)} / ${nf.format(journey.total)}"
        journey.progress != null -> "Ch. ${nf.format(journey.progress)}"
        journey.total != null -> "0 / ${nf.format(journey.total)}"
        else -> "Not started"
    }
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(p.mantle)
            .border(1.dp, p.border.copy(alpha = 0.7f), RoundedCornerShape(12.dp))
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.Top,
        ) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(
                    journey.title,
                    style = MaterialTheme.typography.titleSmall,
                    color = p.text,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    LtPill(journey.mediaType.label, p.accent)
                    LtPill(journey.status.label, p.teal)
                    if (linkedBook != null) {
                        LtPill("Linked · ${linkedBook.title}", p.green)
                    }
                }
            }
            Spacer(Modifier.width(8.dp))
            Text(progText, style = MaterialTheme.typography.labelMedium, color = p.text)
        }
        if (frac != null) {
            ProgressLine(frac, p.mauve, Modifier.fillMaxWidth())
        }
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                if (journey.startedOn.isNotBlank()) "Started ${journey.startedOn}" else "",
                style = MaterialTheme.typography.bodySmall,
                color = p.muted,
            )
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (onManage != null) {
                    OutlinedButton(
                        onClick = onManage,
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp),
                    ) { Text("Manage") }
                }
                OutlinedButton(
                    onClick = onFinish,
                    enabled = !rateLimited,
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp),
                ) { Text("Finish") }
            }
        }
    }
}

// =============================================================================
// Full-screen Book / Journey LastingTales Dialog
// =============================================================================

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun LastingTalesBookDialog(
    target: LastingTalesModalTarget,
    model: LastingTalesModel,
    onDismiss: () -> Unit,
    onOpenSettings: () -> Unit,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val nf = remember { NumberFormat.getIntegerInstance() }

    val book = (target as? LastingTalesModalTarget.Book)?.book
    val currentSpine = (target as? LastingTalesModalTarget.Book)?.currentSpine
    val standaloneInitial = (target as? LastingTalesModalTarget.StandaloneJourney)?.journey
    val isStandalone = standaloneInitial != null
    val bookId = book?.id.orEmpty()
    val bookTitle = book?.title ?: standaloneInitial?.title.orEmpty()

    val existingLink = if (!isStandalone) model.linkFor(bookId) else null
    val liveStandalone = remember(standaloneInitial, model.journeys) {
        standaloneInitial?.let { sj -> model.journeys.firstOrNull { it.journeyId == sj.journeyId } ?: sj }
    }
    val hasLink = existingLink != null && (existingLink.journeyId != null || existingLink.mediaId.isNotEmpty())
    val hasActiveJourney = if (standaloneInitial != null) {
        model.journeys.any { it.journeyId == standaloneInitial.journeyId }
    } else {
        existingLink?.journeyId != null
    }

    var tab by remember(target) {
        val requested = (target as? LastingTalesModalTarget.Book)?.initialTab
        mutableStateOf(
            when {
                isStandalone -> LtModalTab.Finish
                requested != null -> requested
                hasLink -> LtModalTab.Overview
                else -> LtModalTab.Link
            },
        )
    }

    // Book metadata & cover preparation
    var preparing by remember(bookId) { mutableStateOf(book != null) }
    var metadata by remember(bookId) { mutableStateOf(LtBookMetadata(title = bookTitle)) }
    var defaultOffset by remember(bookId) { mutableIntStateOf(1) }

    // Edited field tracking (so async prepare never clobbers user typing)
    val editedInputs = remember(target) { mutableSetOf<String>() }

    // Search state
    var searchTitle by remember(target) { mutableStateOf(bookTitle) }
    var searchAuthor by remember(target) { mutableStateOf(book?.author.orEmpty()) }
    var searchPage by remember(target) { mutableIntStateOf(1) }
    var searchBusy by remember(target) { mutableStateOf(false) }
    var searchResult by remember(target) { mutableStateOf<LtSearchResponse?>(null) }
    var searchError by remember(target) { mutableStateOf<String?>(null) }
    val searchThumbs = remember(target) { mutableStateMapOf<String, ImageBitmap?>() }
    val searchThumbsAsked = remember(target) { mutableSetOf<String>() }

    // Start journey state
    var startingMediaId by remember(target) { mutableStateOf<String?>(null) }
    var startError by remember(target) { mutableStateOf<String?>(null) }
    var confirmUnlink by remember(target) { mutableStateOf(false) }

    // Post progress state
    var progressNum by remember(target) {
        val init = when {
            existingLink != null && currentSpine != null -> existingLink.chapterForSpine(currentSpine)
            existingLink != null -> existingLink.lastPostedProgress ?: 0
            currentSpine != null -> (currentSpine + 1).coerceIn(0, LtMaxProgress)
            else -> 0
        }
        mutableStateOf(init.toString())
    }
    var progressComment by remember(target) { mutableStateOf("") }
    var postingProgress by remember(target) { mutableStateOf(false) }
    var progressFeedback by remember(target) { mutableStateOf<Pair<Boolean, String>?>(null) }
    var progressCapTotal by remember(target) { mutableStateOf<Int?>(null) }

    // Finish journey state
    fun computeFinishPrefill(): String {
        if (liveStandalone != null) {
            val count = liveStandalone.mainChapterCount ?: liveStandalone.total
            return when {
                liveStandalone.progress != null && count != null -> maxOf(liveStandalone.progress, count).toString()
                liveStandalone.progress != null -> liveStandalone.progress.toString()
                count != null -> count.toString()
                else -> ""
            }
        }
        val link = existingLink ?: return ""
        val live = link.journeyId?.let { jid -> model.journeys.firstOrNull { it.journeyId == jid } }
        val prog = link.lastPostedProgress ?: live?.progress
        val count = link.mainChapterCount ?: live?.mainChapterCount ?: link.cachedTotal ?: live?.total
        return when {
            prog != null && count != null -> maxOf(prog, count).toString()
            prog != null -> prog.toString()
            count != null -> count.toString()
            else -> ""
        }
    }

    var finishInitialProgress by remember(target) { mutableStateOf(computeFinishPrefill()) }
    var finishProgress by remember(target) { mutableStateOf(finishInitialProgress) }
    var finishRatingHalf by remember(target) { mutableStateOf<Int?>(null) }
    var finishComment by remember(target) { mutableStateOf("") }
    var finishReview by remember(target) { mutableStateOf("") }
    var finishBusy by remember(target) { mutableStateOf(false) }
    var finishError by remember(target) { mutableStateOf<String?>(null) }
    var finishCapTotal by remember(target) { mutableStateOf<Int?>(null) }
    var finishDone by remember(target) { mutableStateOf<String?>(null) }

    // Edit counts state
    fun resolveCounts(): Triple<Int?, Int?, Int?> {
        if (liveStandalone != null) {
            return Triple(
                liveStandalone.characterCount,
                liveStandalone.mainChapterCount,
                liveStandalone.extraChapterCount,
            )
        }
        val l = existingLink
        val live = l?.journeyId?.let { jid -> model.journeys.firstOrNull { it.journeyId == jid } }
        return Triple(
            l?.characterCount ?: live?.characterCount,
            l?.mainChapterCount ?: live?.mainChapterCount,
            l?.extraChapterCount ?: live?.extraChapterCount,
        )
    }

    val initCounts = remember(target) { resolveCounts() }
    var editChars by remember(target) { mutableStateOf(initCounts.first?.toString().orEmpty()) }
    var editMain by remember(target) { mutableStateOf(initCounts.second?.toString().orEmpty()) }
    var editExtra by remember(target) { mutableStateOf(initCounts.third?.toString().orEmpty()) }
    var editBusy by remember(target) { mutableStateOf(false) }
    var editError by remember(target) { mutableStateOf<String?>(null) }
    var editConflictProgress by remember(target) { mutableStateOf<Int?>(null) }
    var editReturnTab by remember(target) {
        mutableStateOf(if (isStandalone) LtModalTab.Finish else LtModalTab.Overview)
    }

    // Suggest title state
    var suggestType by remember(target) { mutableStateOf(LtMediaType.WebNovel) }
    var suggestName by remember(target) { mutableStateOf(bookTitle) }
    var suggestAuthor by remember(target) { mutableStateOf(book?.author.orEmpty()) }
    var suggestLanguage by remember(target) {
        mutableStateOf(
            when (book?.language) {
                BookLanguage.Korean -> "ko"
                BookLanguage.Traditional -> "zh-Hant"
                else -> "zh-Hans"
            },
        )
    }
    var suggestRegion by remember(target) { mutableStateOf("") }
    var suggestChars by remember(target) { mutableStateOf("") }
    var suggestMain by remember(target) { mutableStateOf("") }
    var suggestExtra by remember(target) { mutableStateOf("") }
    var suggestIncludeCover by remember(target) { mutableStateOf(false) }
    var preparedCover by remember(target) { mutableStateOf<LtPreparedCover?>(null) }
    var coverPreview by remember(target) { mutableStateOf<ImageBitmap?>(null) }
    var coverError by remember(target) { mutableStateOf<String?>(null) }
    var suggestBusy by remember(target) { mutableStateOf(false) }
    var suggestError by remember(target) { mutableStateOf<String?>(null) }
    var suggestDone by remember(target) { mutableStateOf<LtSuggestionResponse?>(null) }

    val pickCoverLauncher = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { uri ->
        if (uri != null) {
            scope.launch {
                model.prepareCoverUri(uri).fold(
                    onSuccess = { cov ->
                        preparedCover = cov
                        coverPreview = BitmapFactory.decodeByteArray(cov.bytes, 0, cov.bytes.size)?.asImageBitmap()
                        suggestIncludeCover = true
                        coverError = null
                    },
                    onFailure = { ex ->
                        coverError = ex.message ?: "Could not prepare cover image."
                    },
                )
            }
        }
    }

    // Prepare book metadata/cover & fetch open journeys if cache is empty
    LaunchedEffect(target, model.connected) {
        if (model.connected && model.journeys.isEmpty() && !model.busyJourneys && !model.isRateLimitedNow) {
            model.refreshJourneys()
        }
        if (book != null) {
            preparing = true
            val (meta, coverRes) = model.prepareBook(book)
            preparing = false
            metadata = meta
            meta.firstMainSpine?.let { defaultOffset = 1 - it }
            if ("search_title" !in editedInputs && searchTitle.isBlank()) searchTitle = meta.title
            if ("search_author" !in editedInputs && searchAuthor.isBlank()) searchAuthor = meta.author
            if ("suggest_name" !in editedInputs && suggestName.isBlank()) suggestName = meta.title
            if ("suggest_author" !in editedInputs && suggestAuthor.isBlank()) suggestAuthor = meta.author
            if ("suggest_chars" !in editedInputs && suggestChars.isBlank() && meta.characterCount != null) {
                suggestChars = meta.characterCount.toString()
            }
            if ("suggest_main" !in editedInputs && suggestMain.isBlank() && meta.mainChapterCount != null) {
                suggestMain = meta.mainChapterCount.toString()
            }
            if ("suggest_extra" !in editedInputs && suggestExtra.isBlank() && meta.extraChapterCount != null) {
                suggestExtra = meta.extraChapterCount.toString()
            }
            suggestLanguage = meta.language
            coverRes?.fold(
                onSuccess = { cov ->
                    preparedCover = cov
                    coverPreview = BitmapFactory.decodeByteArray(cov.bytes, 0, cov.bytes.size)?.asImageBitmap()
                    suggestIncludeCover = true
                    coverError = null
                },
                onFailure = { ex ->
                    coverError = ex.message ?: "Could not prepare book cover."
                },
            )
        }
    }

    fun switchToFinishTab() {
        val prefill = computeFinishPrefill()
        finishInitialProgress = prefill
        finishProgress = prefill
        finishRatingHalf = null
        finishComment = ""
        finishReview = ""
        finishBusy = false
        finishError = null
        finishCapTotal = null
        finishDone = null
        tab = LtModalTab.Finish
    }

    fun switchToEditCountsTab(returnTo: LtModalTab) {
        val (c, m, e) = resolveCounts()
        editChars = c?.toString().orEmpty()
        editMain = m?.toString().orEmpty()
        editExtra = e?.toString().orEmpty()
        editedInputs.remove("edit_chars")
        editedInputs.remove("edit_main")
        editedInputs.remove("edit_extra")
        editError = null
        editConflictProgress = null
        editReturnTab = returnTo
        tab = LtModalTab.EditCounts
    }

    fun triggerSearch(page: Int) {
        if (searchTitle.trim().isEmpty() && searchAuthor.trim().isEmpty()) {
            searchError = "Enter a title or author to search."
            return
        }
        if (model.isRateLimitedNow) return
        val targetPage = page.coerceAtLeast(1)
        searchPage = targetPage
        searchBusy = true
        searchError = null
        val qTitle = searchTitle
        val qAuthor = searchAuthor
        scope.launch {
            val res = model.searchCatalogue(qTitle, qAuthor, targetPage)
            searchBusy = false
            when (res) {
                is LtResult.Ok -> {
                    searchError = null
                    searchResult = res.value
                    res.value.results.forEach { r ->
                        val url = r.cover
                        if (url != null && searchThumbsAsked.add(r.mediaId)) {
                            scope.launch {
                                searchThumbs[r.mediaId] = model.fetchCoverThumb(url)
                            }
                        }
                    }
                }
                is LtResult.Err -> {
                    searchError = res.error.userMessage()
                }
            }
        }
    }

    fun startJourneyFor(mediaId: String, title: String, mediaType: LtMediaType) {
        if (startingMediaId != null || model.isRateLimitedNow) return
        val offset = existingLink?.chapterOffset ?: defaultOffset
        startingMediaId = mediaId
        startError = null
        scope.launch {
            val res = model.startJourney(
                bookId = bookId.takeIf { it.isNotEmpty() },
                mediaId = mediaId,
                chapterOffset = offset,
                fallbackTitle = title,
                fallbackMediaType = mediaType,
            )
            startingMediaId = null
            when (res) {
                is LtResult.Ok -> {
                    val link = model.linkFor(bookId)
                    val chap = when {
                        link != null && currentSpine != null -> link.chapterForSpine(currentSpine)
                        link != null -> link.lastPostedProgress ?: 0
                        else -> 0
                    }
                    progressNum = chap.toString()
                    progressFeedback = true to res.value.second
                    startError = null
                    tab = LtModalTab.Overview
                }
                is LtResult.Err -> {
                    startError = res.error.userMessage()
                }
            }
        }
    }

    if (confirmUnlink) {
        AlertDialog(
            onDismissRequest = { confirmUnlink = false },
            title = { Text("Unlink book?") },
            text = { Text("Removes the local link between this book and LastingTales. Your journey on LastingTales stays untouched.") },
            confirmButton = {
                Button(
                    onClick = {
                        confirmUnlink = false
                        model.unlinkBook(bookId)
                        progressFeedback = null
                        tab = LtModalTab.Link
                    },
                    colors = ButtonDefaults.buttonColors(containerColor = p.red, contentColor = p.onAccent),
                ) { Text("Unlink") }
            },
            dismissButton = {
                TextButton(onClick = { confirmUnlink = false }) { Text("Cancel") }
            },
        )
    }

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false, dismissOnClickOutside = false),
    ) {
        Column(
            Modifier
                .fillMaxSize()
                .background(p.base)
                .windowInsetsPadding(WindowInsets.safeDrawing)
                .imePadding(),
        ) {
            // Header
            Row(
                Modifier
                    .fillMaxWidth()
                    .background(p.mantle)
                    .padding(horizontal = 14.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Box(
                    Modifier
                        .size(34.dp)
                        .clip(RoundedCornerShape(9.dp))
                        .background(p.mauve.copy(alpha = if (p.dark) 0.20f else 0.14f))
                        .border(1.dp, p.mauve.copy(alpha = 0.35f), RoundedCornerShape(9.dp)),
                    contentAlignment = Alignment.Center,
                ) {
                    LastingTalesIcon(19.dp, p.mauve)
                }
                Column(Modifier.weight(1f)) {
                    Text("LastingTales", style = MaterialTheme.typography.titleMedium, color = p.text)
                    Text(
                        bookTitle,
                        style = MaterialTheme.typography.bodySmall,
                        color = p.muted,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                if (model.connected) {
                    GlyphButton(Glyph.Settings, "LastingTales settings") {
                        onDismiss()
                        onOpenSettings()
                    }
                }
                GlyphButton(Glyph.Close, "Close", onClick = onDismiss)
            }
            HorizontalDivider(color = p.border.copy(alpha = 0.7f))

            // Tab Strip (when connected)
            if (model.connected && !(isStandalone && finishDone != null)) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .horizontalScroll(rememberScrollState())
                        .padding(horizontal = 14.dp, vertical = 8.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    if (!isStandalone && hasLink) {
                        LtChoiceChip(
                            selected = tab == LtModalTab.Overview,
                            onClick = { tab = LtModalTab.Overview },
                            label = "Journey",
                        )
                    }
                    if (hasActiveJourney || tab == LtModalTab.Finish) {
                        LtChoiceChip(
                            selected = tab == LtModalTab.Finish,
                            onClick = { if (tab != LtModalTab.Finish) switchToFinishTab() },
                            label = "Finish",
                        )
                    }
                    if (hasActiveJourney && finishDone == null) {
                        LtChoiceChip(
                            selected = tab == LtModalTab.EditCounts,
                            onClick = {
                                val ret = if (isStandalone || tab == LtModalTab.Finish) LtModalTab.Finish else LtModalTab.Overview
                                switchToEditCountsTab(ret)
                            },
                            label = "Edit Counts",
                        )
                    }
                    if (!isStandalone) {
                        LtChoiceChip(
                            selected = tab == LtModalTab.Link,
                            onClick = { tab = LtModalTab.Link },
                            label = if (hasLink) "Change Link" else "Search & Link",
                        )
                        LtChoiceChip(
                            selected = tab == LtModalTab.Suggest,
                            onClick = {
                                tab = LtModalTab.Suggest
                                suggestDone = null
                                suggestError = null
                            },
                            label = "Suggest Title",
                        )
                    }
                }
                HorizontalDivider(color = p.border.copy(alpha = 0.6f))
            }

            // Scrollable Body
            Column(
                Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp, vertical = 14.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                if (!model.connected) {
                    LtCard {
                        Column(
                            Modifier.fillMaxWidth().padding(vertical = 8.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(12.dp),
                        ) {
                            Box(
                                Modifier
                                    .size(56.dp)
                                    .clip(RoundedCornerShape(16.dp))
                                    .background(p.mauve.copy(alpha = if (p.dark) 0.18f else 0.12f))
                                    .border(1.dp, p.mauve.copy(alpha = 0.35f), RoundedCornerShape(16.dp)),
                                contentAlignment = Alignment.Center,
                            ) {
                                LastingTalesIcon(30.dp, p.mauve)
                            }
                            Text(
                                "Connect your LastingTales account",
                                style = MaterialTheme.typography.titleMedium,
                                color = p.text,
                                textAlign = TextAlign.Center,
                            )
                            Text(
                                "Sign in once via your browser to link books, update chapter counts, post reading progress with comments, and suggest missing titles.",
                                style = MaterialTheme.typography.bodyMedium,
                                color = p.muted,
                                textAlign = TextAlign.Center,
                            )
                            Button(
                                onClick = { model.beginSignIn(context) },
                                enabled = model.sessionProbed && !model.signingIn,
                                modifier = Modifier.fillMaxWidth(),
                            ) {
                                Text(if (model.signingIn) "Waiting for browser…" else "Connect LastingTales")
                            }
                            OutlinedButton(
                                onClick = {
                                    onDismiss()
                                    onOpenSettings()
                                },
                                modifier = Modifier.fillMaxWidth(),
                            ) {
                                Text("Open Settings → LastingTales")
                            }
                        }
                    }
                } else {
                    if (model.isRateLimitedNow) {
                        LtBanner(
                            "Monthly API limit reached (1,000 requests/month UTC). Requests are paused until next month.",
                            p.red,
                        )
                    }
                    if (existingLink?.pendingSuggestionId != null && existingLink.journeyId == null) {
                        LtBanner(
                            "This title was suggested to LastingTales and is pending admin approval (ID: ${existingLink.pendingSuggestionId}). Once approved, search the catalogue to start a journey.",
                            p.green,
                        )
                    }

                    when (tab) {
                        LtModalTab.Overview -> {
                            val link = existingLink
                            if (link != null) {
                                val progVal = link.lastPostedProgress ?: 0
                                val frac = link.cachedTotal?.takeIf { it > 0 }?.let {
                                    (progVal.toFloat() / it.toFloat()).coerceIn(0f, 1f)
                                }
                                val progText = when {
                                    link.lastPostedProgress != null && link.cachedTotal != null ->
                                        "Chapter ${nf.format(link.lastPostedProgress)} of ${nf.format(link.cachedTotal)}"
                                    link.lastPostedProgress != null -> "Chapter ${nf.format(link.lastPostedProgress)}"
                                    link.cachedTotal != null -> "0 of ${nf.format(link.cachedTotal)} chapters"
                                    else -> "No progress posted yet"
                                }

                                LtCard {
                                    Row(
                                        Modifier.fillMaxWidth(),
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                        verticalAlignment = Alignment.Top,
                                    ) {
                                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                            Text(link.title, style = MaterialTheme.typography.titleMedium, color = p.text)
                                            LtPill(LtMediaType.fromApi(link.mediaType).label, p.accent)
                                        }
                                        Spacer(Modifier.width(8.dp))
                                        Text(progText, style = MaterialTheme.typography.labelLarge, color = p.mauve)
                                    }
                                    if (frac != null) {
                                        ProgressLine(frac, p.mauve, Modifier.fillMaxWidth())
                                    }
                                }

                                if (link.journeyId != null) {
                                    val curNum = progressNum.trim().toIntOrNull() ?: 0
                                    val commentChars = progressComment.codePointCount(0, progressComment.length)
                                    val overLimit = commentChars > LtMaxCommentChars

                                    LtCard {
                                        LtKicker("POST PROGRESS")
                                        Text("Chapter number", style = MaterialTheme.typography.labelMedium, color = p.muted)
                                        Row(
                                            Modifier.fillMaxWidth(),
                                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                                            verticalAlignment = Alignment.CenterVertically,
                                        ) {
                                            LtStepButton("−10") { progressNum = (curNum - 10).coerceAtLeast(0).toString() }
                                            LtStepButton("−1") { progressNum = (curNum - 1).coerceAtLeast(0).toString() }
                                            OutlinedTextField(
                                                value = progressNum,
                                                onValueChange = { raw -> progressNum = raw.filter(Char::isDigit).take(6) },
                                                singleLine = true,
                                                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                                                modifier = Modifier.weight(1f),
                                            )
                                            LtStepButton("+1") { progressNum = (curNum + 1).coerceAtMost(LtMaxProgress).toString() }
                                            LtStepButton("+10") { progressNum = (curNum + 10).coerceAtMost(LtMaxProgress).toString() }
                                        }
                                        if (currentSpine != null) {
                                            val mapped = link.chapterForSpine(currentSpine)
                                            if (mapped != curNum) {
                                                TextButton(
                                                    onClick = { progressNum = mapped.toString() },
                                                    contentPadding = PaddingValues(horizontal = 4.dp, vertical = 0.dp),
                                                ) {
                                                    Text("Use current (Ch. $mapped)", color = p.accentText)
                                                }
                                            }
                                        }

                                        Row(
                                            Modifier.fillMaxWidth(),
                                            horizontalArrangement = Arrangement.SpaceBetween,
                                        ) {
                                            Text("Comment (optional)", style = MaterialTheme.typography.labelMedium, color = p.muted)
                                            Text(
                                                "$commentChars / $LtMaxCommentChars",
                                                style = MaterialTheme.typography.labelSmall,
                                                color = if (overLimit) p.red else p.muted,
                                            )
                                        }
                                        OutlinedTextField(
                                            value = progressComment,
                                            onValueChange = { progressComment = it },
                                            placeholder = { Text("Optional note for your reading log…") },
                                            minLines = 2,
                                            maxLines = 4,
                                            modifier = Modifier.fillMaxWidth(),
                                        )

                                        FlowRow(
                                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                                            verticalArrangement = Arrangement.spacedBy(8.dp),
                                        ) {
                                            Button(
                                                onClick = {
                                                    val parsed = progressNum.trim().toIntOrNull()
                                                    if (parsed == null || parsed !in 0..LtMaxProgress) {
                                                        progressFeedback = false to "Chapter must be a whole number from 0 to $LtMaxProgress."
                                                        return@Button
                                                    }
                                                    postingProgress = true
                                                    progressFeedback = null
                                                    progressCapTotal = null
                                                    scope.launch {
                                                        val res = model.postProgress(
                                                            bookId = bookId,
                                                            journeyId = link.journeyId,
                                                            progress = parsed,
                                                            comment = progressComment.trim().takeIf { it.isNotEmpty() },
                                                            automatic = false,
                                                        )
                                                        postingProgress = false
                                                        when (res) {
                                                            is LtResult.Ok -> {
                                                                progressFeedback = true to res.value
                                                                progressComment = ""
                                                            }
                                                            is LtResult.Err -> {
                                                                val cap = (res.error as? LtApiError.Remote)
                                                                    ?.let { it.code as? LtApiErrorCode.ProgressAboveTotal }
                                                                    ?.total
                                                                progressCapTotal = cap
                                                                progressFeedback = false to res.error.userMessage()
                                                            }
                                                        }
                                                    }
                                                },
                                                enabled = !postingProgress && !model.isRateLimitedNow && !overLimit,
                                            ) {
                                                Text(if (postingProgress) "Posting…" else "Post Progress")
                                            }
                                            OutlinedButton(
                                                onClick = ::switchToFinishTab,
                                                enabled = !model.isRateLimitedNow,
                                            ) { Text("Finish Journey…") }
                                            TextButton(onClick = { confirmUnlink = true }) {
                                                Text("Unlink book", color = p.muted)
                                            }
                                        }

                                        progressFeedback?.let { (ok, msg) ->
                                            if (ok) {
                                                LtBanner(msg, p.green)
                                            } else if (progressCapTotal != null) {
                                                LtCapRecoveryBanner(
                                                    message = msg,
                                                    capTotal = progressCapTotal!!,
                                                    onUseCap = {
                                                        progressNum = progressCapTotal!!.toString()
                                                        progressCapTotal = null
                                                        progressFeedback = null
                                                    },
                                                    onEditCounts = { switchToEditCountsTab(LtModalTab.Overview) },
                                                )
                                            } else {
                                                LtBanner(msg, p.peach)
                                            }
                                        }
                                    }

                                    // Chapter Numbering calibration card
                                    if (currentSpine != null) {
                                        val mapped = link.chapterForSpine(currentSpine)
                                        LtCard {
                                            LtKicker("CHAPTER NUMBERING")
                                            Text(
                                                "Reader section #${currentSpine + 1} maps to Chapter $mapped",
                                                style = MaterialTheme.typography.bodyMedium,
                                                color = p.text,
                                            )
                                            Text(
                                                "Shift if the EPUB has front matter or extra sections before Chapter 1.",
                                                style = MaterialTheme.typography.bodySmall,
                                                color = p.muted,
                                            )
                                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                                OutlinedButton(
                                                    onClick = {
                                                        val next = (mapped - 1).coerceAtLeast(0)
                                                        model.calibrateChapter(bookId, currentSpine, next)
                                                        progressNum = next.toString()
                                                    },
                                                    enabled = mapped > 0,
                                                    modifier = Modifier.semantics { contentDescription = "Decrease chapter number" },
                                                ) { Symbol(Glyph.Remove, if (mapped > 0) p.accentText else p.muted.copy(alpha = 0.45f), 16) }
                                                OutlinedButton(
                                                    onClick = {
                                                        val next = (mapped + 1).coerceAtMost(LtMaxProgress)
                                                        model.calibrateChapter(bookId, currentSpine, next)
                                                        progressNum = next.toString()
                                                    },
                                                    modifier = Modifier.semantics { contentDescription = "Increase chapter number" },
                                                ) { Symbol(Glyph.Add, p.accentText, 16) }
                                                TextButton(
                                                    onClick = {
                                                        model.resetChapterOffset(bookId, defaultOffset)
                                                        val next = (currentSpine + defaultOffset).coerceIn(0, LtMaxProgress)
                                                        progressNum = next.toString()
                                                    },
                                                ) { Text("Reset") }
                                            }
                                        }
                                    }
                                } else {
                                    // Closed journey recovery card
                                    LtCard {
                                        LtBanner(
                                            "The previous journey for this title is no longer open on LastingTales.",
                                            p.peach,
                                        )
                                        FlowRow(
                                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                                            verticalArrangement = Arrangement.spacedBy(8.dp),
                                        ) {
                                            if (link.mediaId.isNotEmpty()) {
                                                Button(
                                                    onClick = {
                                                        startJourneyFor(
                                                            link.mediaId,
                                                            link.title,
                                                            LtMediaType.fromApi(link.mediaType),
                                                        )
                                                    },
                                                    enabled = startingMediaId == null && !model.isRateLimitedNow,
                                                ) {
                                                    Text(if (startingMediaId != null) "Starting…" else "Start New Journey")
                                                }
                                            }
                                            OutlinedButton(onClick = { tab = LtModalTab.Link }) {
                                                Text("Search Catalogue")
                                            }
                                        }
                                        startError?.let { LtBanner(it, p.red) }
                                    }
                                }
                            }
                        }

                        LtModalTab.Finish -> {
                            if (finishDone != null) {
                                LtCard {
                                    Column(
                                        Modifier.fillMaxWidth().padding(vertical = 8.dp),
                                        horizontalAlignment = Alignment.CenterHorizontally,
                                        verticalArrangement = Arrangement.spacedBy(12.dp),
                                    ) {
                                        Symbol(Glyph.Celebrate, p.green, size = 40, filled = true)
                                        Text("Journey Finished!", style = MaterialTheme.typography.titleLarge, color = p.text)
                                        Text(
                                            finishDone!!,
                                            style = MaterialTheme.typography.bodyMedium,
                                            color = p.muted,
                                            textAlign = TextAlign.Center,
                                        )
                                        finishRatingHalf?.let { half ->
                                            LtPill("${formatHalfStars(half)} / 5", p.peach, Glyph.Rating, filled = true)
                                        }
                                        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                            if (!isStandalone) {
                                                OutlinedButton(
                                                    onClick = {
                                                        finishDone = null
                                                        tab = LtModalTab.Overview
                                                    },
                                                ) { Text("Back to Journey") }
                                            }
                                            Button(onClick = onDismiss) { Text("Done") }
                                        }
                                    }
                                }
                            } else {
                                val (title, mediaType, curProg, curTotal) = if (liveStandalone != null) {
                                    LtQuad(liveStandalone.title, liveStandalone.mediaType, liveStandalone.progress, liveStandalone.total)
                                } else {
                                    val l = existingLink
                                    LtQuad(
                                        l?.title ?: bookTitle,
                                        LtMediaType.fromApi(l?.mediaType),
                                        l?.lastPostedProgress,
                                        l?.cachedTotal,
                                    )
                                }
                                val summaryText = when {
                                    curProg != null && curTotal != null -> "Ch. ${nf.format(curProg)} / ${nf.format(curTotal)}"
                                    curProg != null -> "Ch. ${nf.format(curProg)}"
                                    curTotal != null -> "0 / ${nf.format(curTotal)}"
                                    else -> "No progress yet"
                                }
                                val progTrim = finishProgress.trim()
                                val usingServerDefault = progTrim.isEmpty() || progTrim == finishInitialProgress.trim()
                                val curNum = progTrim.toIntOrNull() ?: 0
                                val commentChars = finishComment.codePointCount(0, finishComment.length)
                                val reviewChars = finishReview.codePointCount(0, finishReview.length)
                                val commentOver = commentChars > LtMaxCommentChars
                                val reviewOver = reviewChars > LtMaxReviewChars

                                LtCard {
                                    Row(
                                        Modifier.fillMaxWidth(),
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                        verticalAlignment = Alignment.Top,
                                    ) {
                                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                            Text(title, style = MaterialTheme.typography.titleMedium, color = p.text)
                                            FlowRow(
                                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                                                verticalArrangement = Arrangement.spacedBy(4.dp),
                                            ) {
                                                LtPill(mediaType.label, p.accent)
                                                LtPill("Date: Today", p.teal)
                                            }
                                        }
                                        Text(summaryText, style = MaterialTheme.typography.labelMedium, color = p.muted)
                                    }
                                }

                                LtCard {
                                    LtKicker("FINISH JOURNEY")
                                    Text(
                                        "All fields are optional. Saved all-or-nothing under today's date in your time zone.",
                                        style = MaterialTheme.typography.bodySmall,
                                        color = p.muted,
                                    )
                                    Text("Final chapter (optional)", style = MaterialTheme.typography.labelMedium, color = p.muted)
                                    Row(
                                        Modifier.fillMaxWidth(),
                                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        LtStepButton("−10") { finishProgress = (curNum - 10).coerceAtLeast(0).toString() }
                                        LtStepButton("−1") { finishProgress = (curNum - 1).coerceAtLeast(0).toString() }
                                        OutlinedTextField(
                                            value = finishProgress,
                                            onValueChange = { raw -> finishProgress = raw.filter(Char::isDigit).take(6) },
                                            placeholder = { Text("Server default") },
                                            singleLine = true,
                                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                                            modifier = Modifier.weight(1f),
                                        )
                                        LtStepButton("+1") { finishProgress = (curNum + 1).coerceAtMost(LtMaxProgress).toString() }
                                        LtStepButton("+10") { finishProgress = (curNum + 10).coerceAtMost(LtMaxProgress).toString() }
                                    }
                                    if (usingServerDefault) {
                                        LtPill("Server default · never backwards", p.green)
                                    } else {
                                        TextButton(
                                            onClick = {
                                                finishProgress = finishInitialProgress
                                                finishCapTotal = null
                                            },
                                            contentPadding = PaddingValues(horizontal = 4.dp, vertical = 0.dp),
                                        ) { Text("Use server default", color = p.accentText) }
                                    }

                                    Row(
                                        Modifier.fillMaxWidth(),
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Text("Rating (0.5 – 5 stars)", style = MaterialTheme.typography.labelMedium, color = p.muted)
                                        if (finishRatingHalf != null) {
                                            Row(
                                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                                                verticalAlignment = Alignment.CenterVertically,
                                            ) {
                                                LtPill("${formatHalfStars(finishRatingHalf!!)} / 5", p.peach, Glyph.Rating, filled = true)
                                                TextButton(
                                                    onClick = { finishRatingHalf = null },
                                                    contentPadding = PaddingValues(horizontal = 6.dp, vertical = 0.dp),
                                                ) { Text("Clear") }
                                            }
                                        }
                                    }
                                    FlowRow(
                                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                                        verticalArrangement = Arrangement.spacedBy(6.dp),
                                    ) {
                                        for (half in 1..10) {
                                            val sel = finishRatingHalf != null && half <= finishRatingHalf!!
                                            LtChoiceChip(
                                                selected = sel,
                                                onClick = {
                                                    finishRatingHalf = if (finishRatingHalf == half) null else half
                                                },
                                                label = formatHalfStars(half),
                                            )
                                        }
                                    }

                                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                                        Text("Finished note (optional)", style = MaterialTheme.typography.labelMedium, color = p.muted)
                                        Text(
                                            "$commentChars / $LtMaxCommentChars",
                                            style = MaterialTheme.typography.labelSmall,
                                            color = if (commentOver) p.red else p.muted,
                                        )
                                    }
                                    OutlinedTextField(
                                        value = finishComment,
                                        onValueChange = { finishComment = it },
                                        placeholder = { Text("Optional note on your Finished event…") },
                                        minLines = 2,
                                        maxLines = 4,
                                        modifier = Modifier.fillMaxWidth(),
                                    )

                                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                                        Text("Review (optional)", style = MaterialTheme.typography.labelMedium, color = p.muted)
                                        Text(
                                            "$reviewChars / $LtMaxReviewChars",
                                            style = MaterialTheme.typography.labelSmall,
                                            color = if (reviewOver) p.red else p.muted,
                                        )
                                    }
                                    OutlinedTextField(
                                        value = finishReview,
                                        onValueChange = { finishReview = it },
                                        placeholder = { Text("Optional review saved on this journey…") },
                                        minLines = 3,
                                        maxLines = 6,
                                        modifier = Modifier.fillMaxWidth(),
                                    )

                                    finishError?.let { err ->
                                        if (finishCapTotal != null) {
                                            LtCapRecoveryBanner(
                                                message = err,
                                                capTotal = finishCapTotal!!,
                                                onUseCap = {
                                                    finishProgress = finishCapTotal!!.toString()
                                                    finishCapTotal = null
                                                    finishError = null
                                                },
                                                onEditCounts = { switchToEditCountsTab(LtModalTab.Finish) },
                                            )
                                        } else {
                                            LtBanner(err, p.peach)
                                        }
                                    }

                                    val journeyId = liveStandalone?.journeyId ?: existingLink?.journeyId
                                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        Button(
                                            onClick = {
                                                if (journeyId == null) return@Button
                                                val parsedProg = if (usingServerDefault) {
                                                    null
                                                } else {
                                                    val n = progTrim.toIntOrNull()
                                                    if (n == null || n !in 0..LtMaxProgress) {
                                                        finishError = "Final chapter must be a whole number from 0 to $LtMaxProgress."
                                                        return@Button
                                                    }
                                                    n
                                                }
                                                finishBusy = true
                                                finishError = null
                                                finishCapTotal = null
                                                scope.launch {
                                                    val res = model.finishJourney(
                                                        bookId = bookId.takeIf { it.isNotEmpty() },
                                                        journeyId = journeyId,
                                                        titleFallback = title,
                                                        request = LtFinishJourneyRequest(
                                                            progress = parsedProg,
                                                            comment = finishComment.trim().takeIf { it.isNotEmpty() },
                                                            ratingHalfStars = finishRatingHalf,
                                                            review = finishReview.trim().takeIf { it.isNotEmpty() },
                                                        ),
                                                    )
                                                    finishBusy = false
                                                    when (res) {
                                                        is LtResult.Ok -> finishDone = res.value
                                                        is LtResult.Err -> {
                                                            val cap = (res.error as? LtApiError.Remote)
                                                                ?.let { it.code as? LtApiErrorCode.ProgressAboveTotal }
                                                                ?.total
                                                            finishCapTotal = cap
                                                            finishError = res.error.userMessage()
                                                        }
                                                    }
                                                }
                                            },
                                            enabled = hasActiveJourney && !finishBusy && !model.isRateLimitedNow && !commentOver && !reviewOver,
                                        ) {
                                            Text(if (finishBusy) "Finishing…" else "Finish Journey")
                                        }
                                        OutlinedButton(
                                            onClick = {
                                                if (isStandalone) onDismiss() else tab = LtModalTab.Overview
                                            },
                                        ) { Text(if (isStandalone) "Cancel" else "Back") }
                                    }
                                }
                            }
                        }

                        LtModalTab.EditCounts -> {
                            val journeyId = liveStandalone?.journeyId ?: existingLink?.journeyId
                            val hasDetected = metadata.characterCount != null ||
                                metadata.mainChapterCount != null ||
                                metadata.extraChapterCount != null
                            LtCard {
                                Row(
                                    Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.Top,
                                ) {
                                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                        LtKicker("EDITION COUNTS")
                                        Text(
                                            existingLink?.title ?: liveStandalone?.title ?: bookTitle,
                                            style = MaterialTheme.typography.titleMedium,
                                            color = p.text,
                                        )
                                        Text(
                                            "Override the catalogue's counts for your copy. Leave blank to follow the catalogue default.",
                                            style = MaterialTheme.typography.bodySmall,
                                            color = p.muted,
                                        )
                                    }
                                }
                                if (hasDetected && !isStandalone) {
                                    OutlinedButton(
                                        onClick = {
                                            metadata.characterCount?.let { editChars = it.toString() }
                                            metadata.mainChapterCount?.let { editMain = it.toString() }
                                            metadata.extraChapterCount?.let { editExtra = it.toString() }
                                        },
                                    ) { Text("Fill from this book") }
                                }
                                OutlinedTextField(
                                    value = editChars,
                                    onValueChange = { editChars = it.filter(Char::isDigit).take(10); editedInputs.add("edit_chars") },
                                    label = { Text("Character count") },
                                    placeholder = { Text("Catalog default") },
                                    singleLine = true,
                                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                                    modifier = Modifier.fillMaxWidth(),
                                )
                                OutlinedTextField(
                                    value = editMain,
                                    onValueChange = { editMain = it.filter(Char::isDigit).take(10); editedInputs.add("edit_main") },
                                    label = { Text("Main chapters") },
                                    placeholder = { Text("Catalog default") },
                                    singleLine = true,
                                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                                    modifier = Modifier.fillMaxWidth(),
                                )
                                OutlinedTextField(
                                    value = editExtra,
                                    onValueChange = { editExtra = it.filter(Char::isDigit).take(10); editedInputs.add("edit_extra") },
                                    label = { Text("Extra chapters") },
                                    placeholder = { Text("Catalog default") },
                                    singleLine = true,
                                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                                    modifier = Modifier.fillMaxWidth(),
                                )

                                editError?.let { err ->
                                    val detail = if (editConflictProgress != null) {
                                        "$err (Current progress: Ch. ${editConflictProgress})"
                                    } else err
                                    LtBanner(detail, p.peach)
                                }

                                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    Button(
                                        onClick = {
                                            if (journeyId == null) return@Button
                                            val cField = parsePatchCountField("Character count", editChars)
                                            val mField = parsePatchCountField("Main chapters", editMain)
                                            val eField = parsePatchCountField("Extra chapters", editExtra)
                                            val errMsg = listOf(cField, mField, eField).firstNotNullOfOrNull { it.exceptionOrNull()?.message }
                                            if (errMsg != null) {
                                                editError = errMsg
                                                return@Button
                                            }
                                            editBusy = true
                                            editError = null
                                            editConflictProgress = null
                                            scope.launch {
                                                val res = model.patchJourney(
                                                    bookId = bookId.takeIf { it.isNotEmpty() },
                                                    journeyId = journeyId,
                                                    patch = LtPatchJourneyRequest(
                                                        characterCount = cField.getOrThrow(),
                                                        mainChapterCount = mField.getOrThrow(),
                                                        extraChapterCount = eField.getOrThrow(),
                                                    ),
                                                )
                                                editBusy = false
                                                when (res) {
                                                    is LtResult.Ok -> {
                                                        val updated = res.value
                                                        editChars = updated.characterCount?.toString().orEmpty()
                                                        editMain = updated.mainChapterCount?.toString().orEmpty()
                                                        editExtra = updated.extraChapterCount?.toString().orEmpty()
                                                        val newPrefill = computeFinishPrefill()
                                                        if (finishProgress.trim().isEmpty() || finishProgress.trim() == finishInitialProgress.trim()) {
                                                            finishInitialProgress = newPrefill
                                                            finishProgress = newPrefill
                                                        }
                                                        progressCapTotal = null
                                                        finishCapTotal = null
                                                        finishError = null
                                                        progressFeedback = true to "Updated edition counts on LastingTales."
                                                        tab = editReturnTab
                                                    }
                                                    is LtResult.Err -> {
                                                        editConflictProgress = (res.error as? LtApiError.Remote)
                                                            ?.let { it.code as? LtApiErrorCode.CountBelowProgress }
                                                            ?.progress
                                                        editError = res.error.userMessage()
                                                    }
                                                }
                                            }
                                        },
                                        enabled = journeyId != null && !editBusy && !model.isRateLimitedNow,
                                    ) {
                                        Text(if (editBusy) "Saving…" else "Save Counts")
                                    }
                                    OutlinedButton(onClick = { tab = editReturnTab }) { Text("Back") }
                                }
                            }
                        }

                        LtModalTab.Link -> {
                            // 1. Open Journeys Card
                            LtCard {
                                Row(
                                    Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    LtKicker("YOUR OPEN JOURNEYS")
                                    OutlinedButton(
                                        onClick = model::refreshJourneys,
                                        enabled = !model.busyJourneys && !model.isRateLimitedNow,
                                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp),
                                    ) { Text(if (model.busyJourneys) "Refreshing…" else "Refresh") }
                                }
                                if (model.journeys.isEmpty()) {
                                    Text(
                                        "No open journeys cached. Tap Refresh above or search the catalogue below.",
                                        style = MaterialTheme.typography.bodySmall,
                                        color = p.muted,
                                    )
                                } else {
                                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                        model.journeys.forEach { j ->
                                            Row(
                                                Modifier
                                                    .fillMaxWidth()
                                                    .clip(RoundedCornerShape(10.dp))
                                                    .background(p.mantle)
                                                    .border(1.dp, p.border.copy(alpha = 0.65f), RoundedCornerShape(10.dp))
                                                    .padding(10.dp),
                                                verticalAlignment = Alignment.CenterVertically,
                                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                                            ) {
                                                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                                    Text(j.title, style = MaterialTheme.typography.titleSmall, color = p.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                                    val sub = buildString {
                                                        append(j.mediaType.label)
                                                        append(" · ")
                                                        append(j.status.label)
                                                        if (j.progress != null) append(" · Ch. ${j.progress}")
                                                        if (j.total != null) append("/${j.total}")
                                                    }
                                                    Text(sub, style = MaterialTheme.typography.bodySmall, color = p.muted)
                                                }
                                                OutlinedButton(
                                                    onClick = {
                                                        model.attachExistingJourney(bookId, j, defaultOffset)
                                                        val chap = currentSpine?.let { (it + defaultOffset).coerceIn(0, LtMaxProgress) }
                                                            ?: j.progress ?: 0
                                                        progressNum = chap.toString()
                                                        progressFeedback = true to "Linked to open LastingTales journey."
                                                        tab = LtModalTab.Overview
                                                    },
                                                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp),
                                                ) { Text("Link") }
                                            }
                                        }
                                    }
                                }
                            }

                            // 2. Search Catalogue Card
                            LtCard {
                                LtKicker("SEARCH CATALOGUE")
                                OutlinedTextField(
                                    value = searchTitle,
                                    onValueChange = { searchTitle = it; editedInputs.add("search_title") },
                                    label = { Text("Title or pinyin (e.g. tianguan)") },
                                    singleLine = true,
                                    modifier = Modifier.fillMaxWidth(),
                                )
                                OutlinedTextField(
                                    value = searchAuthor,
                                    onValueChange = { searchAuthor = it; editedInputs.add("search_author") },
                                    label = { Text("Author (optional)") },
                                    singleLine = true,
                                    modifier = Modifier.fillMaxWidth(),
                                )
                                FlowRow(
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                    verticalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    Button(
                                        onClick = { triggerSearch(1) },
                                        enabled = !searchBusy && !model.isRateLimitedNow,
                                    ) { Text(if (searchBusy) "Searching…" else "Search") }
                                    TextButton(
                                        onClick = {
                                            tab = LtModalTab.Suggest
                                            suggestDone = null
                                            suggestError = null
                                        },
                                    ) { Text("Title not listed? Suggest it…", color = p.accentText) }
                                }

                                searchError?.let { LtBanner(it, p.peach) }
                                startError?.let { LtBanner(it, p.red) }

                                searchResult?.let { sr ->
                                    val totalPages = ((sr.totalResults + 9) / 10).coerceAtLeast(1)
                                    HorizontalDivider(color = p.border.copy(alpha = 0.6f))
                                    Row(
                                        Modifier.fillMaxWidth(),
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Text(
                                            "${sr.totalResults} result${if (sr.totalResults == 1) "" else "s"} · Page ${sr.page} of $totalPages",
                                            style = MaterialTheme.typography.bodySmall,
                                            color = p.muted,
                                        )
                                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                            if (sr.page > 1) {
                                                OutlinedButton(
                                                    onClick = { triggerSearch(sr.page - 1) },
                                                    enabled = !searchBusy,
                                                    contentPadding = PaddingValues(horizontal = 10.dp, vertical = 2.dp),
                                                ) { Text("Prev") }
                                            }
                                            if (sr.page < totalPages) {
                                                OutlinedButton(
                                                    onClick = { triggerSearch(sr.page + 1) },
                                                    enabled = !searchBusy,
                                                    contentPadding = PaddingValues(horizontal = 10.dp, vertical = 2.dp),
                                                ) { Text("Next") }
                                            }
                                        }
                                    }

                                    if (sr.results.isEmpty()) {
                                        Text(
                                            "No matching books or web novels found. Try another query or suggest the title to LastingTales.",
                                            style = MaterialTheme.typography.bodySmall,
                                            color = p.muted,
                                        )
                                    } else {
                                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                            sr.results.forEach { r ->
                                                val alreadyOpen = model.journeys.firstOrNull { it.mediaId == r.mediaId }
                                                val startingThis = startingMediaId == r.mediaId
                                                val thumb = searchThumbs[r.mediaId]
                                                val metaBits = buildList {
                                                    r.characterCount?.let { add("${nf.format(it)} chars") }
                                                    r.mainChapterCount?.let { add("$it ch") }
                                                    r.extraChapterCount?.takeIf { it > 0 }?.let { add("+$it extra") }
                                                }
                                                Row(
                                                    Modifier
                                                        .fillMaxWidth()
                                                        .clip(RoundedCornerShape(10.dp))
                                                        .background(p.mantle)
                                                        .border(1.dp, p.border.copy(alpha = 0.65f), RoundedCornerShape(10.dp))
                                                        .padding(10.dp),
                                                    verticalAlignment = Alignment.CenterVertically,
                                                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                                                ) {
                                                    Box(
                                                        Modifier
                                                            .size(46.dp, 64.dp)
                                                            .clip(RoundedCornerShape(6.dp))
                                                            .background(p.surface)
                                                            .border(1.dp, p.border.copy(alpha = 0.6f), RoundedCornerShape(6.dp)),
                                                        contentAlignment = Alignment.Center,
                                                    ) {
                                                        if (thumb != null) {
                                                            Image(
                                                                bitmap = thumb,
                                                                contentDescription = null,
                                                                contentScale = ContentScale.Crop,
                                                                modifier = Modifier.fillMaxSize(),
                                                            )
                                                        } else {
                                                            Symbol(Glyph.Library, p.muted, 18)
                                                        }
                                                    }
                                                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                                                        Text(r.title, style = MaterialTheme.typography.titleSmall, color = p.text, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                                        LtPill(r.mediaType.label, p.accent)
                                                        if (!r.author.isNullOrBlank()) {
                                                            Text(r.author, style = MaterialTheme.typography.bodySmall, color = p.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                                        }
                                                        if (metaBits.isNotEmpty()) {
                                                            Text(metaBits.joinToString(" · "), style = MaterialTheme.typography.labelSmall, color = p.muted)
                                                        }
                                                        Spacer(Modifier.height(2.dp))
                                                        if (alreadyOpen != null) {
                                                            OutlinedButton(
                                                                onClick = {
                                                                    model.attachExistingJourney(bookId, alreadyOpen, defaultOffset)
                                                                    val chap = currentSpine?.let { (it + defaultOffset).coerceIn(0, LtMaxProgress) }
                                                                        ?: alreadyOpen.progress ?: 0
                                                                    progressNum = chap.toString()
                                                                    progressFeedback = true to "Linked to open LastingTales journey."
                                                                    tab = LtModalTab.Overview
                                                                },
                                                                enabled = startingMediaId == null,
                                                                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp),
                                                            ) { Text("Link Open Journey") }
                                                        } else {
                                                            Button(
                                                                onClick = { startJourneyFor(r.mediaId, r.title, r.mediaType) },
                                                                enabled = startingMediaId == null && !model.isRateLimitedNow,
                                                                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp),
                                                            ) { Text(if (startingThis) "Starting…" else "Start Journey") }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        LtModalTab.Suggest -> {
                            if (suggestDone != null) {
                                val done = suggestDone!!
                                LtCard {
                                    LtBanner(
                                        "Suggestion submitted (status: ${done.status}). Pending title ID: ${done.id}",
                                        p.green,
                                    )
                                    when {
                                        done.imageAdded == true -> {
                                            Text("Cover image attached successfully.", style = MaterialTheme.typography.bodySmall, color = p.muted)
                                        }
                                        done.imageAdded == false -> {
                                            LtBanner(
                                                "Title was saved, but the cover image could not be attached (${done.imageError ?: "upload_failed"}).",
                                                p.peach,
                                            )
                                        }
                                        else -> Unit
                                    }
                                    OutlinedButton(onClick = { tab = LtModalTab.Link }) { Text("Back to Search") }
                                }
                            } else {
                                LtCard {
                                    LtKicker("SUGGEST MISSING TITLE")
                                    Text(
                                        "Submitted titles wait for admin approval before they appear in search (up to 10 pending).",
                                        style = MaterialTheme.typography.bodySmall,
                                        color = p.muted,
                                    )

                                    Text("Media type *", style = MaterialTheme.typography.labelMedium, color = p.muted)
                                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        LtChoiceChip(
                                            selected = suggestType == LtMediaType.WebNovel,
                                            onClick = { suggestType = LtMediaType.WebNovel },
                                            label = "Web novel",
                                        )
                                        LtChoiceChip(
                                            selected = suggestType == LtMediaType.Book,
                                            onClick = { suggestType = LtMediaType.Book },
                                            label = "Book",
                                        )
                                    }

                                    OutlinedTextField(
                                        value = suggestName,
                                        onValueChange = { suggestName = it; editedInputs.add("suggest_name") },
                                        label = { Text("Title *") },
                                        singleLine = true,
                                        modifier = Modifier.fillMaxWidth(),
                                    )
                                    OutlinedTextField(
                                        value = suggestAuthor,
                                        onValueChange = { suggestAuthor = it; editedInputs.add("suggest_author") },
                                        label = { Text("Author (optional)") },
                                        singleLine = true,
                                        modifier = Modifier.fillMaxWidth(),
                                    )

                                    Text("Written language *", style = MaterialTheme.typography.labelMedium, color = p.muted)
                                    FlowRow(
                                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                                        verticalArrangement = Arrangement.spacedBy(6.dp),
                                    ) {
                                        LtSuggestionLanguages.forEach { (code, label) ->
                                            LtChoiceChip(
                                                selected = suggestLanguage == code,
                                                onClick = { suggestLanguage = code },
                                                label = label,
                                            )
                                        }
                                    }

                                    Text("Region (optional)", style = MaterialTheme.typography.labelMedium, color = p.muted)
                                    FlowRow(
                                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                                        verticalArrangement = Arrangement.spacedBy(6.dp),
                                    ) {
                                        LtSuggestionRegions.forEach { (code, _) ->
                                            LtChoiceChip(
                                                selected = suggestRegion == code,
                                                onClick = { suggestRegion = code },
                                                label = code.ifEmpty { "None" },
                                            )
                                        }
                                    }

                                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        OutlinedTextField(
                                            value = suggestChars,
                                            onValueChange = { suggestChars = it.filter(Char::isDigit).take(10); editedInputs.add("suggest_chars") },
                                            label = { Text("Characters") },
                                            singleLine = true,
                                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                                            modifier = Modifier.weight(1f),
                                        )
                                        OutlinedTextField(
                                            value = suggestMain,
                                            onValueChange = { suggestMain = it.filter(Char::isDigit).take(10); editedInputs.add("suggest_main") },
                                            label = { Text("Main ch.") },
                                            singleLine = true,
                                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                                            modifier = Modifier.weight(1f),
                                        )
                                        OutlinedTextField(
                                            value = suggestExtra,
                                            onValueChange = { suggestExtra = it.filter(Char::isDigit).take(10); editedInputs.add("suggest_extra") },
                                            label = { Text("Extra ch.") },
                                            singleLine = true,
                                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                                            modifier = Modifier.weight(1f),
                                        )
                                    }

                                    // Cover sub-card
                                    Row(
                                        Modifier
                                            .fillMaxWidth()
                                            .clip(RoundedCornerShape(10.dp))
                                            .background(p.mantle)
                                            .border(1.dp, p.border.copy(alpha = 0.65f), RoundedCornerShape(10.dp))
                                            .padding(10.dp),
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                                    ) {
                                        Box(
                                            Modifier
                                                .size(48.dp, 66.dp)
                                                .clip(RoundedCornerShape(6.dp))
                                                .background(p.surface)
                                                .border(1.dp, p.border.copy(alpha = 0.6f), RoundedCornerShape(6.dp)),
                                            contentAlignment = Alignment.Center,
                                        ) {
                                            if (coverPreview != null) {
                                                Image(
                                                    bitmap = coverPreview!!,
                                                    contentDescription = null,
                                                    contentScale = ContentScale.Crop,
                                                    modifier = Modifier.fillMaxSize(),
                                                )
                                            } else {
                                                Symbol(Glyph.Library, p.muted, 18)
                                            }
                                        }
                                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                            Row(
                                                verticalAlignment = Alignment.CenterVertically,
                                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                            ) {
                                                Text("Cover image", style = MaterialTheme.typography.titleSmall, color = p.text)
                                                if (preparedCover != null) {
                                                    YeduSwitch(
                                                        checked = suggestIncludeCover,
                                                        onCheckedChange = { suggestIncludeCover = it },
                                                    )
                                                }
                                            }
                                            Text(
                                                when {
                                                    preparedCover != null -> {
                                                        val cov = preparedCover!!
                                                        val kb = cov.bytes.size / 1024.0
                                                        "JPEG ${cov.width}×${cov.height} px · ${"%.1f".format(kb)} KB / 250 KB max"
                                                    }
                                                    preparing -> "Checking EPUB cover…"
                                                    else -> "No EPUB cover found. Pick a JPEG/WebP/PNG."
                                                },
                                                style = MaterialTheme.typography.bodySmall,
                                                color = p.muted,
                                            )
                                            coverError?.let {
                                                Text(it, style = MaterialTheme.typography.bodySmall, color = p.peach)
                                            }
                                            OutlinedButton(
                                                onClick = { pickCoverLauncher.launch("image/*") },
                                                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
                                            ) { Text("Choose image…") }
                                        }
                                    }

                                    suggestError?.let { LtBanner(it, p.peach) }

                                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        Button(
                                            onClick = {
                                                val cleanName = suggestName.trim()
                                                if (cleanName.isEmpty()) {
                                                    suggestError = "Enter a title."
                                                    return@Button
                                                }
                                                val charsVal = parseOptionalCount("Character count", suggestChars)
                                                val mainVal = parseOptionalCount("Main chapters", suggestMain)
                                                val extraVal = parseOptionalCount("Extra chapters", suggestExtra)
                                                val parseErr = listOf(charsVal, mainVal, extraVal).firstNotNullOfOrNull { it.exceptionOrNull()?.message }
                                                if (parseErr != null) {
                                                    suggestError = parseErr
                                                    return@Button
                                                }
                                                suggestBusy = true
                                                suggestError = null
                                                scope.launch {
                                                    val res = model.suggestTitle(
                                                        bookId = bookId.takeIf { it.isNotEmpty() },
                                                        request = LtSuggestionRequest(
                                                            mediaType = suggestType,
                                                            name = cleanName,
                                                            language = suggestLanguage,
                                                            author = suggestAuthor.trim().takeIf { it.isNotEmpty() },
                                                            region = suggestRegion.trim().takeIf { it.isNotEmpty() },
                                                            characterCount = charsVal.getOrThrow(),
                                                            mainChapterCount = mainVal.getOrThrow(),
                                                            extraChapterCount = extraVal.getOrThrow(),
                                                            cover = if (suggestIncludeCover) preparedCover else null,
                                                        ),
                                                    )
                                                    suggestBusy = false
                                                    when (res) {
                                                        is LtResult.Ok -> suggestDone = res.value
                                                        is LtResult.Err -> suggestError = res.error.userMessage()
                                                    }
                                                }
                                            },
                                            enabled = !suggestBusy && !model.isRateLimitedNow,
                                        ) { Text(if (suggestBusy) "Submitting…" else "Submit Suggestion") }
                                        OutlinedButton(onClick = { tab = LtModalTab.Link }) { Text("Back") }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

// =============================================================================
// Shared UI Helpers
// =============================================================================

@Composable
private fun LtCard(content: @Composable androidx.compose.foundation.layout.ColumnScope.() -> Unit) {
    val p = LocalYedu.current
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(p.surface)
            .border(1.dp, p.border, RoundedCornerShape(14.dp))
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
        content = content,
    )
}

@Composable
private fun LtKicker(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.labelSmall,
        color = LocalYedu.current.muted,
        fontWeight = FontWeight.SemiBold,
    )
}

@Composable
private fun LtPill(text: String, accent: Color, glyph: Glyph? = null, filled: Boolean = false) {
    val p = LocalYedu.current
    val ink = if (BuildConfig.EREADER_BUILD) p.text else accent
    Row(
        Modifier
            .clip(RoundedCornerShape(999.dp))
            .background(accent.copy(alpha = if (p.dark) 0.18f else 0.13f))
            .border(1.dp, accent.copy(alpha = 0.35f), RoundedCornerShape(999.dp))
            .padding(horizontal = 8.dp, vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        if (glyph != null) Symbol(glyph, ink, 12, filled = filled)
        Text(
            text,
            style = MaterialTheme.typography.labelSmall,
            color = ink,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun LtBanner(text: String, accent: Color) {
    val p = LocalYedu.current
    Box(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(accent.copy(alpha = if (p.dark) 0.16f else 0.11f))
            .border(1.dp, accent.copy(alpha = 0.40f), RoundedCornerShape(10.dp))
            .padding(horizontal = 12.dp, vertical = 10.dp),
    ) {
        Text(
            text,
            style = MaterialTheme.typography.bodySmall,
            color = if (BuildConfig.EREADER_BUILD) p.text else accent,
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun LtCapRecoveryBanner(
    message: String,
    capTotal: Int,
    onUseCap: () -> Unit,
    onEditCounts: () -> Unit,
) {
    val p = LocalYedu.current
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(p.peach.copy(alpha = if (p.dark) 0.16f else 0.11f))
            .border(1.dp, p.peach.copy(alpha = 0.40f), RoundedCornerShape(10.dp))
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(message, style = MaterialTheme.typography.bodySmall, color = if (BuildConfig.EREADER_BUILD) p.text else p.peach)
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            OutlinedButton(
                onClick = onUseCap,
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
            ) { Text("Use Ch. $capTotal") }
            OutlinedButton(
                onClick = onEditCounts,
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
            ) { Text("Edit chapter counts") }
        }
    }
}

@Composable
private fun LtChoiceChip(
    selected: Boolean,
    onClick: () -> Unit,
    label: String,
) {
    val p = LocalYedu.current
    val activeInk = if (BuildConfig.EREADER_BUILD) p.text else p.mauve
    FilterChip(
        selected = selected,
        onClick = onClick,
        label = { Text(label) },
        colors = FilterChipDefaults.filterChipColors(
            containerColor = p.mantle,
            labelColor = p.text,
            selectedContainerColor = p.mauve.copy(alpha = if (p.dark) 0.24f else 0.16f),
            selectedLabelColor = activeInk,
        ),
        border = FilterChipDefaults.filterChipBorder(
            enabled = true,
            selected = selected,
            borderColor = p.border,
            selectedBorderColor = p.mauve.copy(alpha = if (BuildConfig.EREADER_BUILD) 0.9f else 0.65f),
            selectedBorderWidth = if (BuildConfig.EREADER_BUILD) 1.5.dp else 1.dp,
        ),
    )
}

@Composable
private fun LtStepButton(label: String, onClick: () -> Unit) {
    OutlinedButton(
        onClick = onClick,
        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 6.dp),
        modifier = Modifier.widthIn(min = 42.dp),
    ) {
        Text(label, style = MaterialTheme.typography.labelMedium)
    }
}

private fun formatHalfStars(half: Int): String =
    if (half % 2 == 0) (half / 2).toString() else "${half / 2}.5"

private fun parseOptionalCount(label: String, raw: String): Result<Int?> {
    val t = raw.trim()
    if (t.isEmpty()) return Result.success(null)
    val n = t.toIntOrNull()
    return if (n != null && n >= 0) {
        Result.success(n)
    } else {
        Result.failure(IllegalArgumentException("$label must be a whole number from 0 to $LtMaxCountValue."))
    }
}

private fun parsePatchCountField(label: String, raw: String): Result<LtPatchField<Int>> {
    val t = raw.trim()
    if (t.isEmpty()) return Result.success(LtPatchField.Clear)
    val n = t.toIntOrNull()
    return if (n != null && n >= 0) {
        Result.success(LtPatchField.Set(n))
    } else {
        Result.failure(IllegalArgumentException("$label must be a whole number from 0 to $LtMaxCountValue."))
    }
}

private data class LtQuad<A, B, C, D>(val first: A, val second: B, val third: C, val fourth: D)
