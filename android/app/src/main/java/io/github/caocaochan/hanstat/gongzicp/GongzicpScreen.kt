package io.github.caocaochan.hanstat.gongzicp

import android.graphics.BitmapFactory
import android.util.Log
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.WebView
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
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialogDefaults
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import io.github.caocaochan.hanstat.Glyph
import io.github.caocaochan.hanstat.GlyphButton
import io.github.caocaochan.hanstat.ImportedBook
import io.github.caocaochan.hanstat.LocalYedu
import io.github.caocaochan.hanstat.OfflineLibraryModel
import io.github.caocaochan.hanstat.OperationStatus
import io.github.caocaochan.hanstat.PagedColumn
import io.github.caocaochan.hanstat.PagedLazyColumn
import io.github.caocaochan.hanstat.quietly
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

private const val Tag = "Gongzicp"

private sealed interface Step {
    data object Checking : Step
    data class SignIn(val notice: String? = null) : Step
    data class BookId(val error: String? = null) : Step
    data class Loading(val id: String) : Step
    data class Pick(val novel: GongzicpNovel) : Step
    data class Downloading(val novel: GongzicpNovel) : Step
    data class Done(val novel: GongzicpNovel, val bookId: String?, val message: String, val problem: Boolean) : Step
}

private data class Progress(val done: Int, val total: Int, val label: String)

private sealed interface CaptchaResult {
    data class Captured(val body: String) : CaptchaResult
    data object Cleared : CaptchaResult
    data object Cancelled : CaptchaResult
}

@Composable
internal fun GongzicpFlow(
    offlineLibrary: OfflineLibraryModel,
    onDismiss: () -> Unit,
    onOpenBook: (String) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val session = remember { GongzicpSession(context.applicationContext) }
    val client = remember { GongzicpClient(context.applicationContext, session) }
    val store = remember { GongzicpNovelStore(context.applicationContext) }
    var step by remember { mutableStateOf<Step>(Step.Checking) }
    var captchaCid by remember { mutableStateOf<Long?>(null) }
    var captchaDeferred by remember { mutableStateOf<CompletableDeferred<CaptchaResult>?>(null) }
    val alerts = remember { mutableStateListOf<String>() }
    val web = remember {
        createGongzicpWebView(context) { alerts.add(it) }.apply {
            layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        }
    }
    DisposableEffect(web) {
        onDispose {
            CookieManager.getInstance().flush()
            web.stopLoading()
            web.destroy()
        }
    }

    var authenticated by remember { mutableStateOf(false) }
    var nickname by remember { mutableStateOf("") }

    LaunchedEffect(Unit) {
        val saved = withContext(Dispatchers.IO) {
            session.restoreCookiesIntoWebView()
            session.saved()
        }
        if (saved == null) {
            authenticated = false
            step = Step.BookId()
            return@LaunchedEffect
        }
        authenticated = true
        nickname = saved.nickname
        step = Step.BookId()
        val liveNick = withContext(Dispatchers.IO) {
            runCatching { session.checkSignedIn(client.userAgent) }
        }
        when {
            liveNick.isSuccess && liveNick.getOrNull() != null -> {
                val nick = liveNick.getOrNull().orEmpty()
                if (nick.isNotEmpty() && nick != saved.nickname) {
                    nickname = nick
                    withContext(Dispatchers.IO) { quietly { session.save(saved.copy(nickname = nick)) } }
                }
            }
            liveNick.isSuccess && liveNick.getOrNull() == null -> {
                // Short-lived token expired; try silently refreshing via hidden WebView if refreshToken exists.
                if (saved.refreshToken.isNotEmpty()) {
                    val refreshed = client.hydrateWebViewSession(web)
                    val checked = withContext(Dispatchers.IO) {
                        runCatching { session.checkSignedIn(client.userAgent, refreshed.token, refreshed.cookies) }.getOrNull()
                    }
                    if (checked != null) {
                        val updated = refreshed.copy(nickname = checked.ifEmpty { saved.nickname })
                        nickname = updated.nickname
                        withContext(Dispatchers.IO) { quietly { session.save(updated) } }
                    } else {
                        authenticated = false
                        nickname = ""
                    }
                } else {
                    authenticated = false
                    nickname = ""
                }
            }
            else -> Unit // offline: keep badge
        }
    }

    val current = step
    val showCaptcha = captchaCid != null
    Dialog(
        onDismissRequest = {
            when {
                showCaptcha -> {
                    captchaDeferred?.complete(CaptchaResult.Cancelled)
                    captchaDeferred = null
                    captchaCid = null
                }
                current is Step.Pick -> step = Step.BookId()
                current is Step.SignIn -> step = Step.BookId()
                current is Step.Downloading || current is Step.Loading -> Unit
                else -> onDismiss()
            }
        },
        properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
    ) {
        val p = LocalYedu.current
        val fullScreen = current is Step.Pick || current is Step.Downloading || current is Step.SignIn || showCaptcha
        Box(Modifier.fillMaxSize().then(if (fullScreen) Modifier.background(p.base) else Modifier)) {
            val showWeb = current is Step.SignIn || showCaptcha
            SideEffect {
                web.setOnTouchListener { _, _ -> !showWeb }
                web.isFocusable = showWeb
                web.isFocusableInTouchMode = showWeb
            }
            val topPad = if (current is Step.SignIn) 76.dp else 64.dp
            Box(Modifier.fillMaxSize().safeDrawingPadding().padding(top = topPad).alpha(if (showWeb) 1f else 0f)) {
                AndroidView({ web }, Modifier.fillMaxSize())
            }

            if (showCaptcha) {
                val activeCid = captchaCid ?: 0L
                CaptchaBar(
                    web = web,
                    cid = activeCid,
                    onResult = { res ->
                        captchaDeferred?.complete(res)
                        captchaDeferred = null
                        captchaCid = null
                    },
                )
            } else {
                when (current) {
                    Step.Checking -> DialogCard(title = "长佩文学 · Gongzicp", buttons = {}) {
                        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            Text("Checking your sign-in…", style = MaterialTheme.typography.bodyMedium)
                            LinearProgressIndicator(Modifier.fillMaxWidth())
                        }
                    }
                    is Step.SignIn -> SignInBar(
                        web = web,
                        session = session,
                        client = client,
                        notice = current.notice,
                        onSignedIn = { nick ->
                            authenticated = true
                            nickname = nick
                            step = Step.BookId()
                        },
                        onClose = { step = Step.BookId() },
                    )
                    is Step.BookId -> BookIdCard(
                        error = current.error,
                        store = store,
                        libraryBooks = offlineLibrary.books,
                        onSubmit = { id -> step = Step.Loading(id) },
                        authenticated = authenticated,
                        nickname = nickname,
                        onAccount = {
                            if (authenticated) {
                                scope.launch {
                                    withContext(Dispatchers.Main) {
                                        web.evaluateJavascript(
                                            "try{sessionStorage.removeItem('token');localStorage.removeItem('refresh_token');}catch(e){}",
                                            null,
                                        )
                                    }
                                    withContext(Dispatchers.IO) { session.signOut() }
                                    authenticated = false
                                    nickname = ""
                                }
                            } else {
                                step = Step.SignIn()
                            }
                        },
                        onCancel = onDismiss,
                    )
                    is Step.Loading -> {
                        LaunchedEffect(current.id) {
                            step = try {
                                Step.Pick(withContext(Dispatchers.IO) { client.fetchNovel(current.id) })
                            } catch (e: CancellationException) {
                                throw e
                            } catch (e: Exception) {
                                Log.w(Tag, "novel lookup failed", e)
                                Step.BookId(e.localizedMessage ?: "Couldn’t load that book from Gongzicp.")
                            }
                        }
                        DialogCard(title = "Loading book…", buttons = {}) {
                            LinearProgressIndicator(Modifier.fillMaxWidth())
                        }
                    }
                    is Step.Pick, is Step.Downloading -> {
                        val novel = (current as? Step.Pick)?.novel ?: (current as Step.Downloading).novel
                        ChapterScreen(
                            novel = novel,
                            authenticated = authenticated,
                            client = client,
                            store = store,
                            web = web,
                            offlineLibrary = offlineLibrary,
                            downloading = current is Step.Downloading,
                            onBack = { step = Step.BookId() },
                            onSignIn = { step = Step.SignIn("Sign in to unlock your purchased VIP chapters.") },
                            onStart = { step = Step.Downloading(novel) },
                            onRequestCaptcha = { cid ->
                                val d = CompletableDeferred<CaptchaResult>()
                                captchaDeferred = d
                                captchaCid = cid
                                d.await()
                            },
                            onFinished = { bookId, message, problem, signInNeeded ->
                                if (signInNeeded) {
                                    authenticated = false
                                    nickname = ""
                                    step = Step.SignIn(message)
                                } else {
                                    step = Step.Done(novel, bookId, message, problem)
                                }
                            },
                        )
                    }
                    is Step.Done -> DialogCard(
                        title = current.novel.title,
                        buttons = {
                            TextButton(onClick = onDismiss) { Text("Close") }
                            if (current.bookId != null) {
                                Button(onClick = { onOpenBook(current.bookId); onDismiss() }) { Text("Open book") }
                            }
                        },
                    ) {
                        OperationStatus(current.message, failed = current.problem)
                    }
                }
            }
        }
    }
}

@Composable
private fun DialogCard(
    title: String,
    buttons: @Composable RowScope.() -> Unit,
    content: @Composable () -> Unit,
) {
    Box(Modifier.fillMaxSize().safeDrawingPadding().imePadding().padding(24.dp), contentAlignment = Alignment.Center) {
        Surface(
            shape = AlertDialogDefaults.shape,
            color = AlertDialogDefaults.containerColor,
            tonalElevation = AlertDialogDefaults.TonalElevation,
            modifier = Modifier.widthIn(min = 280.dp, max = 560.dp),
        ) {
            Column(Modifier.padding(24.dp)) {
                Text(title, style = MaterialTheme.typography.headlineSmall, color = AlertDialogDefaults.titleContentColor)
                Spacer(Modifier.size(16.dp))
                PagedColumn(modifier = Modifier.weight(1f, fill = false)) { content() }
                Spacer(Modifier.size(24.dp))
                Row(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    buttons()
                }
            }
        }
    }
}

@Composable
private fun SignInBar(
    web: WebView,
    session: GongzicpSession,
    client: GongzicpClient,
    notice: String?,
    onSignedIn: (String) -> Unit,
    onClose: () -> Unit,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var onWechatQr by remember { mutableStateOf(false) }
    var qrStatus by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(Unit) {
        withContext(Dispatchers.Main) { web.loadUrl(GongzicpLoginUrl) }
        while (true) {
            delay(700)
            val st = probeAuth(web) ?: continue
            onWechatQr = st.host.endsWith("weixin.qq.com")
            if (st.host.endsWith("gongzicp.com") && !st.path.startsWith("/login") && st.token.isNotEmpty()) {
                val cookies = session.webCookies()
                val nick = withContext(Dispatchers.IO) {
                    runCatching { session.checkSignedIn(client.userAgent, st.token, cookies) }.getOrNull()
                }
                if (nick != null) {
                    val saved = SavedGongzicpSession(
                        token = st.token,
                        refreshToken = st.refreshToken,
                        cookies = cookies,
                        nickname = nick,
                    )
                    withContext(Dispatchers.IO) { session.save(saved) }
                    onSignedIn(nick)
                    return@LaunchedEffect
                }
            }
        }
    }

    Column(Modifier.fillMaxWidth().safeDrawingPadding().background(p.base)) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp).heightIn(min = 68.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            GlyphButton(Glyph.Close, "Cancel sign-in", onClick = onClose)
            Column(Modifier.weight(1f)) {
                Text("Sign in to 长佩文学", style = MaterialTheme.typography.titleMedium)
                Text(
                    qrStatus ?: notice ?: if (onWechatQr) {
                        "Scan with another device, or tap Save QR to scan from WeChat’s album."
                    } else {
                        "Sign in with WeChat QR, phone, or email."
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (onWechatQr) {
                TextButton(
                    onClick = {
                        scope.launch {
                            qrStatus = saveWechatQrImage(context, web).fold(
                                onSuccess = { it },
                                onFailure = { it.localizedMessage ?: "Couldn’t save QR." },
                            )
                        }
                    },
                ) {
                    Text("Save QR")
                }
            }
        }
        HorizontalDivider(color = p.border)
    }
}

@Composable
private fun CaptchaBar(
    web: WebView,
    cid: Long,
    onResult: (CaptchaResult) -> Unit,
) {
    val p = LocalYedu.current
    LaunchedEffect(cid) {
        withContext(Dispatchers.Main) {
            web.evaluateJavascript(
                "try{sessionStorage.removeItem('__yedu_cp_check_ok');sessionStorage.removeItem('__yedu_cp_last_url');sessionStorage.removeItem('__yedu_cp_last_ch');}catch(e){}",
                null,
            )
            web.loadUrl("https://m.gongzicp.com/read-$cid.html")
        }
        val cidNeedle = "cid=$cid"
        val deadline = System.nanoTime() + 180_000_000_000L
        while (System.nanoTime() < deadline) {
            delay(300)
            val st = probeCaptcha(web) ?: continue
            if (st.lastCh.isNotEmpty() && cidNeedle in st.lastUrl) {
                onResult(CaptchaResult.Captured(st.lastCh))
                return@LaunchedEffect
            }
            if (st.checkOk) {
                delay(900)
                val st2 = probeCaptcha(web)
                if (st2 != null && st2.lastCh.isNotEmpty() && cidNeedle in st2.lastUrl) {
                    onResult(CaptchaResult.Captured(st2.lastCh))
                } else {
                    onResult(CaptchaResult.Cleared)
                }
                return@LaunchedEffect
            }
        }
        onResult(CaptchaResult.Cancelled)
    }
    Column(Modifier.fillMaxWidth().safeDrawingPadding().background(p.base)) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 4.dp).heightIn(min = 60.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            GlyphButton(Glyph.Close, "Cancel verification", onClick = { onResult(CaptchaResult.Cancelled) })
            Column(Modifier.weight(1f)) {
                Text("Complete Gongzicp verification", style = MaterialTheme.typography.titleMedium)
                Text(
                    "Slide the verification bar to continue downloading.",
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                )
            }
        }
        HorizontalDivider(color = p.border)
    }
}

@Composable
private fun BookIdCard(
    error: String?,
    store: GongzicpNovelStore,
    libraryBooks: List<ImportedBook>,
    onSubmit: (String) -> Unit,
    authenticated: Boolean,
    nickname: String,
    onAccount: () -> Unit,
    onCancel: () -> Unit,
) {
    val p = LocalYedu.current
    var input by remember { mutableStateOf("") }
    val parsed = parseGongzicpNovelId(input)
    val booksById = remember(libraryBooks) { libraryBooks.associateBy { it.id } }
    val ids = remember(booksById) { booksById.keys }
    var mine by remember { mutableStateOf(emptyList<Pair<GongzicpBookState, ImageBitmap?>>()) }
    LaunchedEffect(ids) {
        mine = withContext(Dispatchers.IO) {
            store.allStates()
                .filter { it.bookId in ids }
                .sortedByDescending { store.stateModifiedMillis(it.novelId) }
                .map { st ->
                    val bytes = store.cover(st.novelId)
                        ?: booksById[st.bookId]?.coverFile?.takeIf(File::isFile)?.let { runCatching { it.readBytes() }.getOrNull() }
                    val bmp = bytes?.let { runCatching { BitmapFactory.decodeByteArray(it, 0, it.size)?.asImageBitmap() }.getOrNull() }
                    st to bmp
                }
        }
    }
    DialogCard(
        title = "Add from 长佩 (Gongzicp)",
        buttons = {
            TextButton(onClick = onAccount) {
                Text(
                    if (authenticated) {
                        if (nickname.isNotEmpty()) "Sign out ($nickname)" else "Sign out"
                    } else {
                        "Sign in"
                    },
                )
            }
            Spacer(Modifier.weight(1f))
            TextButton(onClick = onCancel) { Text("Cancel") }
            Button(enabled = parsed != null, onClick = { parsed?.let(onSubmit) }) { Text("Next") }
        },
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            OutlinedTextField(
                value = input,
                onValueChange = { input = it },
                label = { Text("Book ID or link") },
                placeholder = { Text("e.g. CP273600 or a gongzicp.com link") },
                singleLine = true,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Go),
                keyboardActions = KeyboardActions(onGo = { parsed?.let(onSubmit) }),
                modifier = Modifier.fillMaxWidth(),
            )
            error?.let { OperationStatus(it, failed = true) }
            if (mine.isNotEmpty()) {
                Text(
                    "Recent in your library",
                    style = MaterialTheme.typography.labelLarge,
                    color = p.muted,
                    modifier = Modifier.padding(top = 6.dp),
                )
                mine.chunked(3).forEach { row ->
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        row.forEach { (st, bmp) ->
                            Column(
                                Modifier
                                    .weight(1f)
                                    .clip(RoundedCornerShape(8.dp))
                                    .clickable { onSubmit(st.novelId) }
                                    .padding(2.dp),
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
    novel: GongzicpNovel,
    authenticated: Boolean,
    client: GongzicpClient,
    store: GongzicpNovelStore,
    web: WebView,
    offlineLibrary: OfflineLibraryModel,
    downloading: Boolean,
    onBack: () -> Unit,
    onSignIn: () -> Unit,
    onStart: () -> Unit,
    onRequestCaptcha: suspend (Long) -> CaptchaResult,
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
    var notes by remember(novel.id, previous) { mutableStateOf(previous?.notes ?: store.lastIncludeNotes()) }
    var blankLines by remember(novel.id, previous) { mutableStateOf(previous?.blankLines ?: store.lastBlankLines()) }
    var progress by remember { mutableStateOf<Progress?>(null) }
    var stopping by remember { mutableStateOf(false) }

    val selectableFree = remember(novel, inBook) {
        novel.chapters.filter { it.available && !it.vip && it.cid !in inBook }.map { it.cid }
    }
    val selectableOwnedVip = remember(novel, inBook, authenticated) {
        novel.chapters.filter { it.available && it.vip && it.owned && !it.appOnly && authenticated && it.cid !in inBook }.map { it.cid }
    }
    val selectableAll = remember(selectableFree, selectableOwnedVip) { selectableFree + selectableOwnedVip }
    val notesChanged = previous != null && previous.notes != notes
    val blankLinesChanged = previous != null && previous.blankLines != blankLines
    val bookChanges = notesChanged || blankLinesChanged

    val distinctVolumes = remember(novel) { novel.chapters.map { it.volume.trim() }.filter { it.isNotEmpty() }.distinct() }
    val showVolumes = distinctVolumes.size > 1

    fun start() {
        if (downloading) return
        val chosen = novel.chapters.filter { it.cid in selected }
        if (chosen.isEmpty() && !bookChanges) return
        stopping = false
        onStart()
        scope.launch {
            val res = downloadGongzicp(
                novel = novel,
                chosen = chosen,
                previous = previous,
                client = client,
                store = store,
                web = web,
                offlineLibrary = offlineLibrary,
                notes = notes,
                blankLines = blankLines,
                onProgress = { progress = it },
                onRequestCaptcha = onRequestCaptcha,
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
                Text(
                    buildString {
                        append(novel.author)
                        append(" · $freeCount free")
                        if (totalVip > 0) {
                            if (authenticated) append(" · $ownedVip/$totalVip owned VIP")
                            else append(" · $totalVip VIP")
                        }
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (!authenticated && novel.chapters.any { it.vip }) {
                TextButton(enabled = !downloading, onClick = onSignIn) { Text("Sign in") }
            }
        }
        HorizontalDivider(color = p.border)

        if (!novel.pageViewStatus) {
            Text(
                "Gongzicp marks this novel’s VIP chapters as App-only on the web.",
                style = MaterialTheme.typography.bodySmall,
                color = p.muted,
                modifier = Modifier.fillMaxWidth().background(p.mantle).padding(horizontal = 20.dp, vertical = 8.dp),
            )
        }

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
                        label = { Text("Owned VIP (${selectableOwnedVip.size})", maxLines = 1) },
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
                    val prevVol = novel.chapters.getOrNull(idx - 1)?.volume?.trim()
                    val vol = ch.volume.trim()
                    Column {
                        if (showVolumes && vol.isNotEmpty() && vol != prevVol) {
                            Text(
                                vol,
                                style = MaterialTheme.typography.labelMedium,
                                fontWeight = FontWeight.SemiBold,
                                color = p.accent,
                                modifier = Modifier.padding(start = 8.dp, top = if (idx == 0) 2.dp else 10.dp, bottom = 4.dp),
                            )
                        }
                        val savedHere = ch.cid in inBook
                        val blocked = !ch.available || (ch.vip && (!authenticated || !ch.owned || ch.appOnly))
                        val enabled = !savedHere && !blocked
                        val checked = savedHere || ch.cid in selected
                        val heading = remember(ch.cid) { GongzicpEpub.headingLabel(ch) }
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
                                onCheckedChange = if (enabled) { on ->
                                    selected = if (on) selected + ch.cid else selected - ch.cid
                                } else null,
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
                            val badge = when {
                                savedHere -> "In book"
                                !ch.available -> "Locked"
                                ch.appOnly -> "App-only"
                                ch.vip && !authenticated -> "VIP · sign in"
                                ch.vip && ch.owned -> "Owned VIP"
                                ch.vip -> "VIP"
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
                        notes = !notes
                        store.saveLastIncludeNotes(notes)
                    }
                    .padding(horizontal = 16.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Checkbox(checked = notes, onCheckedChange = { notes = it; store.saveLastIncludeNotes(it) })
                Text("Include author’s notes (作者有话说)", style = MaterialTheme.typography.bodyMedium)
            }
            Row(
                Modifier
                    .fillMaxWidth()
                    .clickable {
                        blankLines = !blankLines
                        store.saveLastBlankLines(blankLines)
                    }
                    .padding(horizontal = 16.dp, vertical = 2.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Checkbox(checked = blankLines, onCheckedChange = { blankLines = it; store.saveLastBlankLines(it) })
                Text("Keep author’s blank lines", style = MaterialTheme.typography.bodyMedium)
            }
            Box(Modifier.fillMaxWidth().padding(start = 20.dp, end = 20.dp, top = 6.dp, bottom = 12.dp)) {
                Button(
                    enabled = selected.isNotEmpty() || bookChanges,
                    onClick = ::start,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        when {
                            selected.isEmpty() && notesChanged && blankLinesChanged -> "Update the book"
                            selected.isEmpty() && blankLinesChanged ->
                                if (blankLines) "Add blank lines to the book" else "Take blank lines out of the book"
                            selected.isEmpty() && notesChanged ->
                                if (notes) "Add author’s notes to the book" else "Take author’s notes out of the book"
                            selected.isEmpty() && selectableAll.isEmpty() ->
                                if (!authenticated && novel.chapters.any { it.vip }) "Sign in for VIP chapters" else "Every available chapter is in the book"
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

private suspend fun downloadGongzicp(
    novel: GongzicpNovel,
    chosen: List<GongzicpChapterInfo>,
    previous: GongzicpBookState?,
    client: GongzicpClient,
    store: GongzicpNovelStore,
    web: WebView,
    offlineLibrary: OfflineLibraryModel,
    notes: Boolean,
    blankLines: Boolean,
    onProgress: (Progress) -> Unit,
    onRequestCaptcha: suspend (Long) -> CaptchaResult,
    shouldStop: () -> Boolean,
): DownloadResult {
    val inBook = previous?.chapters.orEmpty().toSet()
    val chosenIds = chosen.map { it.cid }.toSet()
    fun missing(cid: Long) = store.chapter(novel.id, cid) == null || (notes && store.note(novel.id, cid) == null)
    val targets = withContext(Dispatchers.IO) {
        novel.chapters.filter { it.available && (it.cid in chosenIds || (it.cid in inBook && missing(it.cid))) }
    }
    val needsNetwork = withContext(Dispatchers.IO) { targets.any { missing(it.cid) } }
    var hydrated = if (needsNetwork) client.hydrateWebViewSession(web) else null

    val added = ArrayList<Long>()
    val notBought = ArrayList<Int>()
    val failed = ArrayList<Int>()
    var signInNeeded = false
    var captchaCancelled = false
    var lastNetwork = 0L
    var reqId = 1L

    for ((index, chapter) in targets.withIndex()) {
        if (shouldStop() || signInNeeded || captchaCancelled) break
        val label = GongzicpEpub.headingLabel(chapter)
        onProgress(Progress(index, targets.size, label))
        if (!withContext(Dispatchers.IO) { missing(chapter.cid) }) {
            added += chapter.cid
            continue
        }
        var attempt = 0
        var captchaTried = false
        while (true) {
            val gap = 4000L
            val wait = lastNetwork + gap - System.currentTimeMillis()
            if (wait > 0) delay(wait)
            if (shouldStop()) break
            reqId++
            val result = try {
                client.fetchChapterViaWebView(web, reqId, chapter.cid)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                GongzicpFetch.Failed(e.localizedMessage ?: e.javaClass.simpleName)
            }
            lastNetwork = System.currentTimeMillis()
            Log.i(Tag, "chapter ${chapter.order} (cid=${chapter.cid}) -> ${result::class.simpleName}")
            when (result) {
                is GongzicpFetch.Ok -> {
                    withContext(Dispatchers.IO) {
                        store.saveChapter(novel.id, chapter.cid, result.paragraphs)
                        store.saveNote(novel.id, chapter.cid, result.note)
                    }
                    added += chapter.cid
                }
                GongzicpFetch.Unbought -> notBought += chapter.order
                GongzicpFetch.NeedSignIn -> {
                    if (attempt++ == 0) {
                        hydrated = client.hydrateWebViewSession(web)
                        if (hydrated.token.isNotEmpty()) {
                            withContext(Dispatchers.IO) { quietly { client.session.save(hydrated) } }
                            continue
                        }
                    }
                    signInNeeded = true
                }
                is GongzicpFetch.CaptchaRequired -> {
                    if (!captchaTried) {
                        captchaTried = true
                        onProgress(Progress(index, targets.size, "Complete Gongzicp verification…"))
                        when (val cap = onRequestCaptcha(chapter.cid)) {
                            is CaptchaResult.Captured -> {
                                val parsed = client.parseChapterPayload(cap.body)
                                if (parsed is GongzicpFetch.Ok) {
                                    withContext(Dispatchers.IO) {
                                        store.saveChapter(novel.id, chapter.cid, parsed.paragraphs)
                                        store.saveNote(novel.id, chapter.cid, parsed.note)
                                    }
                                    added += chapter.cid
                                    lastNetwork = System.currentTimeMillis()
                                    break
                                }
                                delay(2000)
                                lastNetwork = 0L
                                continue
                            }
                            CaptchaResult.Cleared -> {
                                delay(2000)
                                lastNetwork = 0L
                                continue
                            }
                            CaptchaResult.Cancelled -> captchaCancelled = true
                        }
                    } else {
                        captchaCancelled = true
                    }
                }
                is GongzicpFetch.Failed -> if (attempt++ == 0) {
                    delay(3000)
                    continue
                } else failed += chapter.order
            }
            break
        }
    }

    if (!signInNeeded && hydrated != null) {
        val st = probeAuth(web)
        val merged = hydrated.copy(
            token = st?.token?.ifEmpty { hydrated.token } ?: hydrated.token,
            refreshToken = st?.refreshToken?.ifEmpty { hydrated.refreshToken } ?: hydrated.refreshToken,
            cookies = hydrated.cookies + client.session.webCookies(),
        )
        withContext(Dispatchers.IO) { quietly { client.session.save(merged) } }
    }

    onProgress(Progress(targets.size, targets.size, "Building the book…"))

    val keptCids = inBook + added
    val finalChapters = novel.chapters.filter { it.cid in keptCids }
    val newCount = finalChapters.count { it.cid !in inBook }
    var bookId = previous?.bookId
    val notesChanged = previous != null && previous.notes != notes
    val blankLinesChanged = previous != null && previous.blankLines != blankLines

    if (newCount > 0 || notesChanged || blankLinesChanged || (previous == null && finalChapters.isNotEmpty())) {
        val built = withContext(Dispatchers.IO) {
            fun shown(lines: List<String>) = if (blankLines) lines else lines.filter { it.isNotEmpty() }
            val chapters = finalChapters.mapNotNull { info ->
                store.chapter(novel.id, info.cid)?.let {
                    GongzicpEpubChapter(
                        info = info,
                        paragraphs = shown(it),
                        note = if (notes) shown(store.note(novel.id, info.cid).orEmpty()) else emptyList(),
                    )
                }
            }
            val cover = store.cover(novel.id) ?: novel.coverUrl?.let(client::fetchCover)?.also { store.saveCover(novel.id, it) }
            val out = File(store.dir(novel.id), "build.epub")
            GongzicpEpub.write(out, novel, cover, chapters, System.currentTimeMillis()) to chapters.map { it.info.cid }
        }
        val (epub, savedCids) = built
        val oldSpine = previous?.spine.orEmpty()
        val book = offlineLibrary.importRebuiltEdition(
            epubFile = epub.file,
            filename = GongzicpEpub.fileName(novel.title, novel.id),
            previousId = previous?.bookId,
            remapSpine = { old -> oldSpine.getOrNull(old)?.let { id -> epub.spine.indexOf(id).takeIf { it >= 0 } } },
            moveText = { _, start, end -> start to end },
        )
        bookId = book.id
        withContext(Dispatchers.IO) {
            store.saveState(GongzicpBookState(novel.id, novel.title, novel.author, book.id, savedCids, epub.spine, notes, blankLines))
        }
    }

    fun list(numbers: List<Int>) =
        if (numbers.size > 8) numbers.take(8).joinToString("、") { "第${it}章" } + "…"
        else numbers.joinToString("、") { "第${it}章" }
    val lines = buildList {
        when {
            newCount > 0 && inBook.isEmpty() -> add("Added 《${novel.title}》 to your library with $newCount chapter${if (newCount == 1) "" else "s"}.")
            newCount > 0 -> add("Added $newCount chapter${if (newCount == 1) "" else "s"} to 《${novel.title}》.")
            notesChanged || blankLinesChanged -> {
                if (notesChanged) add(if (notes) "Added author’s notes to the book." else "Took author’s notes out of the book.")
                if (blankLinesChanged) add(if (blankLines) "Added author’s blank lines to the book." else "Took author’s blank lines out of the book.")
            }
            else -> add("No new chapters were added.")
        }
        if (notBought.isNotEmpty()) add("Not bought on Gongzicp: ${list(notBought)}.")
        if (failed.isNotEmpty()) add("Couldn’t download: ${list(failed)}. Try them again later.")
        if (captchaCancelled) add("Gongzicp requested verification that wasn’t completed, so the download stopped.")
        if (signInNeeded) add("Gongzicp signed you out. Sign in again to download VIP chapters.")
        if (shouldStop()) add("Stopped early.")
    }
    return DownloadResult(
        bookId = bookId,
        message = lines.joinToString("\n"),
        problem = (newCount == 0 && !notesChanged && !blankLinesChanged) || notBought.isNotEmpty() || failed.isNotEmpty() || captchaCancelled || signInNeeded,
        signInNeeded = signInNeeded && newCount == 0,
    )
}
