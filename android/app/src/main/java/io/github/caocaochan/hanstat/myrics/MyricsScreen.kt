package io.github.caocaochan.hanstat.myrics

import android.graphics.BitmapFactory
import android.util.Log
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.AlertDialogDefaults
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import io.github.caocaochan.hanstat.Glyph
import io.github.caocaochan.hanstat.GlyphButton
import io.github.caocaochan.hanstat.LocalYedu
import io.github.caocaochan.hanstat.OfflineLibraryModel
import io.github.caocaochan.hanstat.PagedColumn
import io.github.caocaochan.hanstat.PagedLazyColumn
import io.github.caocaochan.hanstat.quietly
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val Tag = "Myrics"

private sealed interface Step {
    data object Checking : Step
    data class SignIn(val notice: String? = null) : Step
    data class BookId(val error: String? = null) : Step
    data class Loading(val id: String, val page: Int = 0, val totalPages: Int = 0) : Step
    data class Pick(val novel: MyricsNovel) : Step
    data class Downloading(val novel: MyricsNovel) : Step
    data class Done(val novel: MyricsNovel, val bookId: String?, val message: String, val problem: Boolean) : Step
}

private data class Progress(val done: Int, val total: Int, val label: String)

@Composable
internal fun MyricsFlow(
    offlineLibrary: OfflineLibraryModel,
    onDismiss: () -> Unit,
    onOpenBook: (String) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val session = remember { MyricsSession(context.applicationContext) }
    val client = remember { MyricsClient(session) }
    val store = remember { MyricsNovelStore(context.applicationContext) }
    var step by remember { mutableStateOf<Step>(Step.Checking) }
    var authenticated by remember { mutableStateOf(false) }
    var accountEmail by remember { mutableStateOf("") }

    LaunchedEffect(Unit) {
        val saved = withContext(Dispatchers.IO) { session.saved() }
        if (saved == null) {
            authenticated = false
            step = Step.BookId()
            return@LaunchedEffect
        }
        authenticated = true
        accountEmail = saved.email
        step = Step.BookId()
        val liveOk = withContext(Dispatchers.IO) {
            runCatching {
                val cookies = LinkedHashMap(saved.cookies)
                val ok = session.verifyCookies(cookies, client.userAgent)
                if (ok) quietly { session.save(saved.copy(cookies = cookies)) }
                ok
            }
        }
        if (liveOk.isSuccess && liveOk.getOrNull() == false) {
            authenticated = false
            accountEmail = ""
        }
    }

    val current = step
    Dialog(
        onDismissRequest = {
            when (current) {
                is Step.Pick, is Step.SignIn -> step = Step.BookId()
                is Step.Downloading, is Step.Loading -> Unit
                else -> onDismiss()
            }
        },
        properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
    ) {
        val p = LocalYedu.current
        val fullScreen = current is Step.Pick || current is Step.Downloading
        Box(Modifier.fillMaxSize().then(if (fullScreen) Modifier.background(p.base) else Modifier)) {
            when (current) {
                Step.Checking -> CardFrame("Myrics · 米國度", onClose = onDismiss) {
                    Text("Checking Myrics session…", style = MaterialTheme.typography.bodyMedium, color = p.muted)
                    LinearProgressIndicator(Modifier.fillMaxWidth())
                }

                is Step.SignIn -> SignInDialog(
                    notice = current.notice,
                    client = client,
                    onSignedIn = { saved ->
                        authenticated = true
                        accountEmail = saved.email
                        step = Step.BookId()
                    },
                    onCancel = { step = Step.BookId() },
                )

                is Step.BookId -> BookIdDialog(
                    error = current.error,
                    authenticated = authenticated,
                    accountEmail = accountEmail,
                    store = store,
                    onSignIn = { step = Step.SignIn() },
                    onSignOut = {
                        scope.launch {
                            withContext(Dispatchers.IO) { session.signOut() }
                            authenticated = false
                            accountEmail = ""
                        }
                    },
                    onLookup = { raw ->
                        val id = parseMyricsNovelId(raw)
                        if (id == null) {
                            step = Step.BookId("Enter a Myrics novel URL or ID (e.g. myrics.com/novels/5881).")
                        } else {
                            step = Step.Loading(id)
                            scope.launch {
                                val res = withContext(Dispatchers.IO) {
                                    runCatching {
                                        client.fetchNovel(id) { pg, tot ->
                                            scope.launch {
                                                if (step is Step.Loading) {
                                                    step = Step.Loading(id, pg, tot)
                                                }
                                            }
                                        }
                                    }
                                }
                                step = res.fold(
                                    onSuccess = { Step.Pick(it) },
                                    onFailure = { Step.BookId(it.localizedMessage ?: "Couldn’t load novel $id.") },
                                )
                            }
                        }
                    },
                    onClose = onDismiss,
                )

                is Step.Loading -> CardFrame("Myrics · 米國度", onClose = null) {
                    val detail = if (current.totalPages > 1) {
                        "Loading chapters for novel ${current.id} (${current.page}/${current.totalPages})…"
                    } else {
                        "Loading novel ${current.id}…"
                    }
                    Text(detail, style = MaterialTheme.typography.bodyMedium, color = p.muted)
                    LinearProgressIndicator(Modifier.fillMaxWidth())
                }

                is Step.Pick, is Step.Downloading -> {
                    val novel = if (current is Step.Pick) current.novel else (current as Step.Downloading).novel
                    ChapterScreen(
                        novel = novel,
                        authenticated = authenticated,
                        client = client,
                        store = store,
                        offlineLibrary = offlineLibrary,
                        downloading = current is Step.Downloading,
                        onBack = { step = Step.BookId() },
                        onSignIn = { step = Step.SignIn("Sign in to unlock owned paid and 18+ chapters.") },
                        onStart = { step = Step.Downloading(novel) },
                        onFinished = { bookId, message, problem, signInNeeded ->
                            if (signInNeeded) {
                                authenticated = false
                                accountEmail = ""
                            }
                            step = Step.Done(novel, bookId, message, problem)
                        },
                    )
                }

                is Step.Done -> CardFrame(
                    title = current.novel.title,
                    onClose = onDismiss,
                    actions = {
                        TextButton(onClick = { step = Step.Pick(current.novel) }) { Text("Chapters") }
                        if (current.bookId != null) {
                            Button(onClick = {
                                onDismiss()
                                onOpenBook(current.bookId)
                            }) { Text("Open book") }
                        } else {
                            Button(onClick = onDismiss) { Text("Done") }
                        }
                    },
                ) {
                    Text(
                        current.message,
                        style = MaterialTheme.typography.bodyMedium,
                        color = if (current.problem) p.accent else p.text,
                    )
                }
            }
        }
    }
}

@Composable
private fun CardFrame(
    title: String,
    onClose: (() -> Unit)?,
    actions: (@Composable RowScope.() -> Unit)? = null,
    content: @Composable () -> Unit,
) {
    val p = LocalYedu.current
    Box(
        Modifier
            .fillMaxSize()
            .safeDrawingPadding()
            .imePadding()
            .padding(20.dp),
        contentAlignment = Alignment.Center,
    ) {
        Surface(
            modifier = Modifier.widthIn(max = 520.dp).fillMaxWidth(),
            shape = AlertDialogDefaults.shape,
            color = p.surface,
            tonalElevation = AlertDialogDefaults.TonalElevation,
        ) {
            Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Row(
                    Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text(title, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                    if (onClose != null) {
                        GlyphButton(Glyph.Close, "Close", onClick = onClose)
                    }
                }
                content()
                if (actions != null) {
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                        content = actions,
                    )
                }
            }
        }
    }
}

@Composable
private fun SignInDialog(
    notice: String?,
    client: MyricsClient,
    onSignedIn: (SavedMyricsSession) -> Unit,
    onCancel: () -> Unit,
) {
    val p = LocalYedu.current
    val scope = rememberCoroutineScope()
    var email by remember { mutableStateOf("") }
    val passwordState = rememberTextFieldState()
    var cookieMode by remember { mutableStateOf(false) }
    var cookieText by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }

    fun submitEmail() {
        val e = email.trim()
        val pw = passwordState.text.toString()
        if (e.isEmpty() || pw.isEmpty()) {
            error = "Enter both your Myrics email and password."
            return
        }
        busy = true
        error = null
        scope.launch {
            val res = withContext(Dispatchers.IO) { runCatching { client.signInEmail(e, pw) } }
            busy = false
            res.fold(
                onSuccess = onSignedIn,
                onFailure = { error = it.localizedMessage ?: "Myrics sign-in failed." },
            )
        }
    }

    fun submitCookie() {
        val raw = cookieText.trim()
        if (raw.isEmpty()) {
            error = "Paste a Myrics sessionid cookie first."
            return
        }
        busy = true
        error = null
        scope.launch {
            val res = withContext(Dispatchers.IO) { runCatching { client.signInCookie(raw) } }
            busy = false
            res.fold(
                onSuccess = onSignedIn,
                onFailure = { error = it.localizedMessage ?: "Cookie verification failed." },
            )
        }
    }

    CardFrame(
        title = "Sign in to Myrics",
        onClose = if (busy) null else onCancel,
        actions = {
            TextButton(enabled = !busy, onClick = onCancel) { Text("Cancel") }
            Button(
                enabled = !busy && (if (cookieMode) cookieText.isNotBlank() else email.isNotBlank() && passwordState.text.isNotEmpty()),
                onClick = { if (cookieMode) submitCookie() else submitEmail() },
            ) {
                Text(if (busy) "Signing in…" else if (cookieMode) "Use cookie" else "Sign in")
            }
        },
    ) {
        if (notice != null) {
            Text(notice, style = MaterialTheme.typography.bodySmall, color = p.muted)
        }
        if (!cookieMode) {
            OutlinedTextField(
                value = email,
                onValueChange = { email = it; error = null },
                label = { Text("Email") },
                singleLine = true,
                enabled = !busy,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Email, imeAction = ImeAction.Next),
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedSecureTextField(
                state = passwordState,
                label = { Text("Password") },
                enabled = !busy,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Done),
                onKeyboardAction = { submitEmail() },
                modifier = Modifier.fillMaxWidth(),
            )
            Text(
                "Sent once to myrics.com over HTTPS; your password is never stored.",
                style = MaterialTheme.typography.bodySmall,
                color = p.muted,
            )
        } else {
            OutlinedTextField(
                value = cookieText,
                onValueChange = { cookieText = it; error = null },
                label = { Text("sessionid or Cookie header") },
                singleLine = true,
                enabled = !busy,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { submitCookie() }),
                modifier = Modifier.fillMaxWidth(),
            )
        }
        if (error != null) {
            Text(error!!, style = MaterialTheme.typography.bodySmall, color = p.accent)
        }
        if (busy) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
        }
        OutlinedButton(
            enabled = !busy,
            onClick = { cookieMode = !cookieMode; error = null },
        ) {
            Text(if (cookieMode) "Use email & password" else "Sign in with browser cookie")
        }
    }
}

@Composable
private fun BookIdDialog(
    error: String?,
    authenticated: Boolean,
    accountEmail: String,
    store: MyricsNovelStore,
    onSignIn: () -> Unit,
    onSignOut: () -> Unit,
    onLookup: (String) -> Unit,
    onClose: () -> Unit,
) {
    val p = LocalYedu.current
    var input by remember { mutableStateOf("") }
    val recent = remember { store.allStates() }

    CardFrame(
        title = "Myrics · 米國度",
        onClose = onClose,
        actions = {
            if (authenticated) {
                TextButton(onClick = onSignOut) { Text("Sign out") }
            } else {
                TextButton(onClick = onSignIn) { Text("Sign in") }
            }
            Button(enabled = input.isNotBlank(), onClick = { onLookup(input) }) { Text("Look up") }
        },
    ) {
        Text(
            if (authenticated) {
                if (accountEmail.isNotEmpty()) "Signed in as $accountEmail — owned paid & 18+ chapters unlocked."
                else "Signed in — owned paid & 18+ chapters unlocked."
            } else {
                "Not signed in — free chapters only. Sign in with your Myrics email & password for owned paid and 18+ chapters."
            },
            style = MaterialTheme.typography.bodySmall,
            color = p.muted,
        )
        OutlinedTextField(
            value = input,
            onValueChange = { input = it },
            label = { Text("Myrics novel URL or ID") },
            placeholder = { Text("https://www.myrics.com/novels/5881") },
            singleLine = true,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = { if (input.isNotBlank()) onLookup(input) }),
            modifier = Modifier.fillMaxWidth(),
        )
        if (error != null) {
            Text(error, style = MaterialTheme.typography.bodySmall, color = p.accent)
        }
        if (recent.isNotEmpty()) {
            HorizontalDivider(color = p.border)
            Text("Recent Myrics books", style = MaterialTheme.typography.labelMedium, color = p.muted)
            PagedColumn(
                modifier = Modifier.fillMaxWidth().heightIn(max = 260.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                recent.chunked(3).forEach { row ->
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        row.forEach { st ->
                            val bmp: ImageBitmap? = remember(st.novelId) {
                                store.cover(st.novelId)?.let {
                                    BitmapFactory.decodeByteArray(it, 0, it.size)?.asImageBitmap()
                                }
                            }
                            Column(
                                Modifier
                                    .weight(1f)
                                    .clip(RoundedCornerShape(8.dp))
                                    .clickable { onLookup(st.novelId) }
                                    .padding(4.dp),
                                verticalArrangement = Arrangement.spacedBy(4.dp),
                            ) {
                                Box(
                                    Modifier
                                        .fillMaxWidth()
                                        .aspectRatio(0.72f)
                                        .clip(RoundedCornerShape(6.dp))
                                        .background(p.mantle)
                                        .border(1.dp, p.border, RoundedCornerShape(6.dp)),
                                    contentAlignment = Alignment.Center,
                                ) {
                                    if (bmp != null) {
                                        Image(bmp, st.title, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                                    } else {
                                        Text(
                                            st.title.take(4),
                                            style = MaterialTheme.typography.labelMedium,
                                            color = p.muted,
                                            modifier = Modifier.padding(6.dp),
                                        )
                                    }
                                }
                                Text(st.title, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Text("${st.chapters.size} ch", style = MaterialTheme.typography.labelSmall, color = p.muted)
                            }
                        }
                        repeat(3 - row.size) { Spacer(Modifier.weight(1f)) }
                    }
                }
            }
        }
    }
}

@Composable
private fun ChapterScreen(
    novel: MyricsNovel,
    authenticated: Boolean,
    client: MyricsClient,
    store: MyricsNovelStore,
    offlineLibrary: OfflineLibraryModel,
    downloading: Boolean,
    onBack: () -> Unit,
    onSignIn: () -> Unit,
    onStart: () -> Unit,
    onFinished: (bookId: String?, message: String, problem: Boolean, signInNeeded: Boolean) -> Unit,
) {
    val p = LocalYedu.current
    val scope = rememberCoroutineScope()
    val libraryIds = remember(offlineLibrary.books) { offlineLibrary.books.map { it.id }.toSet() }
    val previous = remember(novel.id, libraryIds) {
        store.state(novel.id)?.takeIf { it.bookId in libraryIds }
    }
    val inBook = remember(previous) { previous?.chapters.orEmpty().toSet() }
    var selected by remember(novel.id) { mutableStateOf(emptySet<Long>()) }
    var blankLines by remember(novel.id, previous) { mutableStateOf(previous?.blankLines ?: store.lastBlankLines()) }
    var progress by remember { mutableStateOf<Progress?>(null) }
    var stopping by remember { mutableStateOf(false) }

    val selectableFree = remember(novel, inBook, authenticated) {
        novel.chapters.filter { it.available && !it.vip && (!it.adult || authenticated) && it.cid !in inBook }.map { it.cid }
    }
    val selectableOwnedVip = remember(novel, inBook, authenticated) {
        novel.chapters.filter { it.available && it.vip && it.owned && authenticated && it.cid !in inBook }.map { it.cid }
    }
    val selectableAll = remember(selectableFree, selectableOwnedVip) { selectableFree + selectableOwnedVip }
    val blankLinesChanged = previous != null && previous.blankLines != blankLines

    val distinctParts = remember(novel) { novel.chapters.map { it.part }.distinct() }
    val showParts = distinctParts.size > 1

    fun start() {
        if (downloading) return
        val chosen = novel.chapters.filter { it.cid in selected }
        if (chosen.isEmpty() && !blankLinesChanged) return
        stopping = false
        onStart()
        scope.launch {
            val res = downloadMyrics(
                novel = novel,
                chosen = chosen,
                previous = previous,
                client = client,
                store = store,
                offlineLibrary = offlineLibrary,
                blankLines = blankLines,
                onProgress = { progress = it },
                shouldStop = { stopping },
            )
            progress = null
            onFinished(res.bookId, res.message, res.problem, res.signInNeeded)
        }
    }

    Column(Modifier.fillMaxSize().safeDrawingPadding()) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp).heightIn(min = 56.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            GlyphButton(Glyph.Back, "Back", enabled = !downloading, onClick = onBack)
            Column(Modifier.weight(1f)) {
                Text(novel.title, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                val totalVip = novel.chapters.count { it.vip && it.available }
                val ownedVip = novel.chapters.count { it.vip && it.owned && it.available }
                val freeCount = novel.chapters.count { !it.vip && it.available }
                val adultCount = novel.chapters.count { it.adult && it.available }
                Text(
                    buildString {
                        append(novel.author)
                        append(" · $freeCount free")
                        if (totalVip > 0) {
                            if (authenticated) append(" · $ownedVip/$totalVip owned")
                            else append(" · $totalVip paid")
                        }
                        if (adultCount > 0) append(" · $adultCount 18+")
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (!authenticated && novel.chapters.any { it.vip || it.adult }) {
                TextButton(enabled = !downloading, onClick = onSignIn) { Text("Sign in") }
            }
        }
        HorizontalDivider(color = p.border)

        if (downloading) {
            val cur = progress
            Column(
                Modifier.fillMaxWidth().padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(
                    if (cur != null && cur.total > 0) "${cur.done}/${cur.total} · ${cur.label}"
                    else cur?.label ?: "Preparing download…",
                    style = MaterialTheme.typography.bodyMedium,
                )
                if (cur != null && cur.total > 0) {
                    LinearProgressIndicator(
                        progress = { (cur.done.toFloat() / cur.total).coerceIn(0f, 1f) },
                        modifier = Modifier.fillMaxWidth(),
                    )
                } else {
                    LinearProgressIndicator(Modifier.fillMaxWidth())
                }
                TextButton(enabled = !stopping, onClick = { stopping = true }) {
                    Text(if (stopping) "Stopping…" else "Stop")
                }
            }
        } else {
            io.github.caocaochan.hanstat.ChipRow(
                Modifier.fillMaxWidth(),
                Modifier.padding(horizontal = 20.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (selectableFree.isNotEmpty()) {
                    io.github.caocaochan.hanstat.FilterChip(
                        selected = selectableFree.all { it in selected },
                        onClick = { selected = selected + selectableFree },
                        label = { Text("Free (${selectableFree.size})", maxLines = 1) },
                    )
                }
                if (selectableOwnedVip.isNotEmpty()) {
                    io.github.caocaochan.hanstat.FilterChip(
                        selected = selectableOwnedVip.all { it in selected },
                        onClick = { selected = selected + selectableOwnedVip },
                        label = { Text("Owned (${selectableOwnedVip.size})", maxLines = 1) },
                    )
                }
                if (selectableAll.isNotEmpty()) {
                    io.github.caocaochan.hanstat.FilterChip(
                        selected = selectableAll.all { it in selected },
                        onClick = { selected = selectableAll.toSet() },
                        label = { Text("All (${selectableAll.size})", maxLines = 1) },
                    )
                }
                if (selected.isNotEmpty()) {
                    io.github.caocaochan.hanstat.FilterChip(
                        selected = false,
                        onClick = { selected = emptySet() },
                        label = { Text("Clear", maxLines = 1) },
                    )
                }
            }

            PagedLazyColumn(
                modifier = Modifier.weight(1f).fillMaxWidth(),
                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 4.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                items(novel.chapters.indices.toList(), key = { novel.chapters[it].cid }) { idx ->
                    val ch = novel.chapters[idx]
                    val prevPart = novel.chapters.getOrNull(idx - 1)?.part
                    Column {
                        if (showParts && ch.part != prevPart) {
                            Text(
                                "Part ${ch.part}",
                                style = MaterialTheme.typography.labelMedium,
                                fontWeight = FontWeight.SemiBold,
                                color = p.accent,
                                modifier = Modifier.padding(start = 8.dp, top = if (idx == 0) 2.dp else 10.dp, bottom = 4.dp),
                            )
                        }
                        val savedHere = ch.cid in inBook
                        val blocked = !ch.available || (ch.adult && !authenticated) || (ch.vip && (!authenticated || !ch.owned))
                        val enabled = !savedHere && !blocked
                        val checked = savedHere || ch.cid in selected
                        val heading = remember(ch.cid) { MyricsEpub.headingLabel(ch) }
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(8.dp))
                                .clickable(enabled = enabled) {
                                    selected = if (ch.cid in selected) selected - ch.cid else selected + ch.cid
                                }
                                .padding(horizontal = 6.dp, vertical = 6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Checkbox(
                                checked = checked,
                                onCheckedChange = { on ->
                                    if (enabled) {
                                        selected = if (on) selected + ch.cid else selected - ch.cid
                                    }
                                },
                                enabled = enabled,
                            )
                            Column(Modifier.weight(1f)) {
                                Text(
                                    heading,
                                    style = MaterialTheme.typography.bodyMedium,
                                    color = if (enabled || savedHere) p.text else p.muted,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                if (ch.words > 0) {
                                    Text("${ch.words} 字", style = MaterialTheme.typography.labelSmall, color = p.muted)
                                }
                            }
                            if (ch.adult) {
                                Text(
                                    if (authenticated || ch.vip) "18+" else "18+ · sign in",
                                    style = MaterialTheme.typography.labelSmall,
                                    color = if (authenticated) p.accent else p.muted,
                                    modifier = Modifier
                                        .clip(RoundedCornerShape(6.dp))
                                        .background(p.mantle)
                                        .padding(horizontal = 7.dp, vertical = 3.dp),
                                )
                            }
                            val badge = when {
                                savedHere -> "In book"
                                !ch.available -> "Locked"
                                ch.vip && !authenticated -> "${ch.coin} 米幣 · sign in"
                                ch.vip && ch.owned -> "Owned"
                                ch.vip -> "${ch.coin} 米幣"
                                else -> null
                            }
                            badge?.let {
                                Text(
                                    it,
                                    style = MaterialTheme.typography.labelSmall,
                                    color = if (savedHere || (ch.vip && ch.owned && authenticated)) p.accent else p.muted,
                                    modifier = Modifier
                                        .clip(RoundedCornerShape(6.dp))
                                        .background(p.mantle)
                                        .padding(horizontal = 8.dp, vertical = 3.dp),
                                )
                            }
                        }
                    }
                }
            }

            HorizontalDivider(color = p.border)
            Row(
                Modifier
                    .fillMaxWidth()
                    .clickable {
                        blankLines = !blankLines
                        store.saveLastBlankLines(blankLines)
                    }
                    .padding(horizontal = 16.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Checkbox(checked = blankLines, onCheckedChange = { blankLines = it; store.saveLastBlankLines(it) })
                Text("Keep author’s blank lines", style = MaterialTheme.typography.bodyMedium)
            }
            Box(Modifier.fillMaxWidth().padding(start = 20.dp, end = 20.dp, top = 6.dp, bottom = 12.dp)) {
                Button(
                    enabled = selected.isNotEmpty() || blankLinesChanged,
                    onClick = ::start,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        when {
                            selected.isEmpty() && blankLinesChanged ->
                                if (blankLines) "Add blank lines to the book" else "Take blank lines out of the book"
                            selected.isEmpty() && selectableAll.isEmpty() ->
                                if (!authenticated && novel.chapters.any { it.vip || it.adult }) "Sign in for paid / 18+ chapters"
                                else "Every available chapter is in the book"
                            selected.isEmpty() -> "Select chapters"
                            inBook.isEmpty() -> "Download ${selected.size} chapter${if (selected.size == 1) "" else "s"}"
                            else -> "Add ${selected.size} chapter${if (selected.size == 1) "" else "s"} to the book"
                        },
                    )
                }
            }
        }
    }
}

private data class DownloadResult(
    val bookId: String?,
    val message: String,
    val problem: Boolean,
    val signInNeeded: Boolean,
)

private suspend fun downloadMyrics(
    novel: MyricsNovel,
    chosen: List<MyricsChapterInfo>,
    previous: MyricsBookState?,
    client: MyricsClient,
    store: MyricsNovelStore,
    offlineLibrary: OfflineLibraryModel,
    blankLines: Boolean,
    onProgress: (Progress) -> Unit,
    shouldStop: () -> Boolean,
): DownloadResult {
    val inBook = previous?.chapters.orEmpty().toSet()
    val chosenIds = chosen.map { it.cid }.toSet()
    val targets = withContext(Dispatchers.IO) {
        novel.chapters.filter {
            it.available && (it.cid in chosenIds || (it.cid in inBook && store.chapter(novel.id, it.cid) == null))
        }
    }

    val savedSession = withContext(Dispatchers.IO) { client.session.saved() }
    val signedIn = savedSession != null
    val cookies = LinkedHashMap<String, String>().apply { savedSession?.cookies?.let(::putAll) }
    val csrfHolder = arrayOf(cookies["csrftoken"].orEmpty())

    val added = ArrayList<Long>()
    val notBought = ArrayList<Int>()
    val adultBlocked = ArrayList<Int>()
    val failed = ArrayList<Int>()
    var signInNeeded = false
    var lastNetwork = 0L

    for ((index, chapter) in targets.withIndex()) {
        if (shouldStop() || signInNeeded) break
        val label = MyricsEpub.headingLabel(chapter)
        onProgress(Progress(index, targets.size, label))
        if (withContext(Dispatchers.IO) { store.chapter(novel.id, chapter.cid) != null }) {
            added += chapter.cid
            continue
        }
        // CRITICAL auto-purchase protection: never request unbought paid chapters.
        if (!chapter.owned) {
            notBought += chapter.order
            continue
        }
        if (chapter.adult && !signedIn) {
            signInNeeded = true
            break
        }
        var attempt = 0
        while (true) {
            val wait = lastNetwork + 950L - System.currentTimeMillis()
            if (wait > 0) delay(wait)
            if (shouldStop()) break
            val result = try {
                withContext(Dispatchers.IO) { client.fetchChapter(chapter, cookies, csrfHolder) }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                MyricsFetch.Failed(e.localizedMessage ?: e.javaClass.simpleName)
            }
            lastNetwork = System.currentTimeMillis()
            Log.i(Tag, "chapter ${chapter.order} (cid=${chapter.cid}) -> ${result::class.simpleName}")
            when (result) {
                is MyricsFetch.Ok -> {
                    withContext(Dispatchers.IO) { store.saveChapter(novel.id, chapter.cid, result.paragraphs) }
                    added += chapter.cid
                }
                MyricsFetch.Unbought -> notBought += chapter.order
                MyricsFetch.NeedSignIn -> signInNeeded = true
                MyricsFetch.AdultRestricted -> {
                    if (!signedIn) signInNeeded = true else adultBlocked += chapter.order
                }
                is MyricsFetch.Failed -> if (attempt++ == 0) {
                    delay(2000)
                    continue
                } else failed += chapter.order
            }
            break
        }
    }

    if (!signInNeeded && savedSession != null) {
        withContext(Dispatchers.IO) { quietly { client.session.save(savedSession.copy(cookies = cookies)) } }
    }

    onProgress(Progress(targets.size, targets.size, "Building the book…"))

    val keptCids = inBook + added
    val finalChapters = novel.chapters.filter { it.cid in keptCids }
    val newCount = finalChapters.count { it.cid !in inBook }
    var bookId = previous?.bookId
    val blankLinesChanged = previous != null && previous.blankLines != blankLines

    if (newCount > 0 || blankLinesChanged || (previous == null && finalChapters.isNotEmpty())) {
        val built = withContext(Dispatchers.IO) {
            fun shown(lines: List<String>) = if (blankLines) lines else lines.filter { it.isNotEmpty() }
            val chapters = finalChapters.mapNotNull { info ->
                store.chapter(novel.id, info.cid)?.let {
                    MyricsEpubChapter(info = info, paragraphs = shown(it))
                }
            }
            val cover = store.cover(novel.id) ?: novel.coverUrl?.let(client::fetchCover)?.also { store.saveCover(novel.id, it) }
            val out = File(store.dir(novel.id), "build.epub")
            MyricsEpub.write(out, novel, cover, chapters, System.currentTimeMillis()) to chapters.map { it.info.cid }
        }
        val (epub, savedCids) = built
        val oldSpine = previous?.spine.orEmpty()
        val book = offlineLibrary.importRebuiltEdition(
            epubFile = epub.file,
            filename = MyricsEpub.fileName(novel.title, novel.id),
            previousId = previous?.bookId,
            remapSpine = { old -> oldSpine.getOrNull(old)?.let { id -> epub.spine.indexOf(id).takeIf { it >= 0 } } },
            moveText = { _, start, end -> start to end },
        )
        bookId = book.id
        withContext(Dispatchers.IO) {
            store.saveState(MyricsBookState(novel.id, novel.title, novel.author, book.id, savedCids, epub.spine, blankLines))
        }
    }

    fun list(numbers: List<Int>) =
        if (numbers.size > 8) numbers.take(8).joinToString("、") { "第${it}章" } + "…"
        else numbers.joinToString("、") { "第${it}章" }
    val lines = buildList {
        when {
            newCount > 0 && inBook.isEmpty() -> add("Added 《${novel.title}》 to your library with $newCount chapter${if (newCount == 1) "" else "s"}.")
            newCount > 0 -> add("Added $newCount chapter${if (newCount == 1) "" else "s"} to 《${novel.title}》.")
            blankLinesChanged -> add(if (blankLines) "Added author’s blank lines to the book." else "Took author’s blank lines out of the book.")
            else -> add("No new chapters were added.")
        }
        if (notBought.isNotEmpty()) add("Not bought on Myrics: ${list(notBought)}.")
        if (adultBlocked.isNotEmpty()) add("18+ chapters restricted on your Myrics account: ${list(adultBlocked)}. Check your age setting on myrics.com.")
        if (failed.isNotEmpty()) add("Couldn’t download: ${list(failed)}. Try them again later.")
        if (signInNeeded) add("Sign in to Myrics to download paid or 18+ chapters.")
        if (shouldStop()) add("Stopped early.")
    }
    return DownloadResult(
        bookId = bookId,
        message = lines.joinToString("\n"),
        problem = (newCount == 0 && !blankLinesChanged) || notBought.isNotEmpty() || adultBlocked.isNotEmpty() || failed.isNotEmpty() || signInNeeded,
        signInNeeded = signInNeeded && newCount == 0,
    )
}
