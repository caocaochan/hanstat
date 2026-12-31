package io.github.caocaochan.hanstat.jjwxc

import io.github.caocaochan.hanstat.readerbridge.JjwxcTextMove
import io.github.caocaochan.hanstat.PagedLazyColumn
import io.github.caocaochan.hanstat.PagedColumn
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
import androidx.compose.foundation.layout.width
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
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedSecureTextField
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
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import io.github.caocaochan.hanstat.Glyph
import io.github.caocaochan.hanstat.GlyphButton
import io.github.caocaochan.hanstat.ImportedBook
import io.github.caocaochan.hanstat.LocalYedu
import io.github.caocaochan.hanstat.OfflineLibraryModel
import io.github.caocaochan.hanstat.OperationStatus
import io.github.caocaochan.hanstat.Symbol
import io.github.caocaochan.hanstat.quietly
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val Tag = "Jjwxc"

/** The Library top-bar button: 晋 in a rounded frame, drawn like the other top-bar icons. */
@Composable
internal fun JjwxcButton(onClick: () -> Unit) {
    val p = LocalYedu.current
    IconButton(onClick, modifier = Modifier.semantics { contentDescription = "Download from JJWXC" }) {
        val ink = p.text.toArgb()
        val glyphPx = with(LocalDensity.current) { 12.sp.toPx() }
        val glyph = remember(ink, glyphPx) {
            android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG).apply {
                color = ink
                textSize = glyphPx
                typeface = android.graphics.Typeface.DEFAULT_BOLD
            }
        }
        val bounds = remember(glyph) { android.graphics.Rect().also { glyph.getTextBounds("晋", 0, 1, it) } }
        // Centred by its ink, not the font's line box (CJK ascent and descent are uneven).
        Box(
            Modifier
                .size(21.dp)
                .border(1.6.dp, p.text, RoundedCornerShape(5.dp))
                .drawBehind {
                    drawContext.canvas.nativeCanvas.drawText(
                        "晋",
                        size.width / 2f - bounds.exactCenterX(),
                        size.height / 2f - bounds.exactCenterY(),
                        glyph,
                    )
                },
        )
    }
}

private sealed interface Step {
    data object Checking : Step
    data class SignIn(val notice: String? = null) : Step
    data object Challenge : Step
    /** JJWXC's new-device check: a code sent to the account's email (or phone). */
    data class Code(val prompt: CodePrompt) : Step
    data class BookId(val error: String? = null) : Step
    data class Loading(val id: String) : Step
    data class Pick(val novel: JjwxcNovel) : Step
    data class Downloading(val novel: JjwxcNovel) : Step
    data class Done(val novel: JjwxcNovel, val bookId: String?, val message: String, val problem: Boolean) : Step
}

private data class Progress(val done: Int, val total: Int, val label: String)

@Composable
internal fun JjwxcFlow(
    offlineLibrary: OfflineLibraryModel,
    onDismiss: () -> Unit,
    onOpenBook: (String) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val session = remember { JjwxcSession(context.applicationContext) }
    val client = remember { JjwxcClient(context.applicationContext, session) }
    val store = remember { JjwxcNovelStore(context.applicationContext) }
    var step by remember { mutableStateOf<Step>(Step.Checking) }
    val alerts = remember { mutableStateListOf<String>() }
    val web = remember {
        createJjwxcWebView(context) { alerts.add(it) }.apply {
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
    // Saved session first: back into the WebView jar if the jar lost it, then a real check.
    LaunchedEffect(Unit) {
        // Only a verified, saved session counts: JJWXC sets anonymous cookies on any visit.
        val hadSession = withContext(Dispatchers.IO) {
            session.restoreIntoWebView()
            session.saved() != null
        }
        if (!hadSession) {
            // The jar may still hold a sign-in the app has no copy of (restored backup, older build).
            val signedIn = withContext(Dispatchers.IO) {
                session.webCookies().containsKey("sid") &&
                    runCatching { session.checkSignedIn(client.userAgent) }.getOrDefault(false)
            }
            if (signedIn) {
                withContext(Dispatchers.IO) { runCatching { session.saveFromWebView() } }
            }
            authenticated = signedIn
            step = Step.BookId()
            return@LaunchedEffect
        }
        authenticated = true
        step = Step.BookId()
        val signedIn = withContext(Dispatchers.IO) { runCatching { session.checkSignedIn(client.userAgent) }.getOrNull() }
        when (signedIn) {
            true -> withContext(Dispatchers.IO) { quietly { session.saveFromWebView() } }
            false -> authenticated = false
            null -> Unit // offline: let the user try anyway
        }
    }

    val current = step
    Dialog(
        onDismissRequest = {
            when (current) {
                is Step.Pick -> step = Step.BookId()
                is Step.Challenge, is Step.Code -> step = Step.SignIn()
                is Step.Downloading, is Step.Loading -> Unit
                else -> onDismiss()
            }
        },
        properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
    ) {
        val p = LocalYedu.current
        val fullScreen = current is Step.Pick || current is Step.Downloading || current is Step.Challenge
        Box(Modifier.fillMaxSize().then(if (fullScreen) Modifier.background(p.base) else Modifier)) {
            // The WebView is always attached and always full size (VIP chapters and sign-in run
            // in it; a tiny layout leaves JJWXC's pages zoomed in when shown). It is visible and
            // touchable only when JJWXC asks for something the app can't do natively.
            val showWeb = current is Step.Challenge
            SideEffect {
                web.setOnTouchListener { _, _ -> !showWeb }
                web.isFocusable = showWeb
                web.isFocusableInTouchMode = showWeb
            }
            Box(Modifier.fillMaxSize().safeDrawingPadding().padding(top = 56.dp).alpha(if (showWeb) 1f else 0f)) {
                AndroidView({ web }, Modifier.fillMaxSize())
            }
            when (current) {
                Step.Checking -> DialogCard(title = "JJWXC", buttons = {}) {
                    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        Text("Checking your sign-in…", style = MaterialTheme.typography.bodyMedium)
                        LinearProgressIndicator(Modifier.fillMaxWidth())
                    }
                }
                is Step.SignIn -> SignInCard(
                    web = web,
                    session = session,
                    client = client,
                    notice = current.notice,
                    alerts = alerts,
                    onChallenge = { step = Step.Challenge },
                    onCode = { step = Step.Code(it) },
                    onSignedIn = { authenticated = true; step = Step.BookId() },
                    onCancel = { step = Step.BookId() },
                )
                is Step.Code -> CodeCard(
                    web = web,
                    session = session,
                    client = client,
                    prompt = current.prompt,
                    alerts = alerts,
                    onSignedIn = { authenticated = true; step = Step.BookId() },
                    onUsePage = { step = Step.Challenge },
                    onCancel = { step = Step.SignIn() },
                )
                Step.Challenge -> ChallengeBar(
                    web = web,
                    session = session,
                    client = client,
                    onSignedIn = { authenticated = true; step = Step.BookId() },
                    onCode = { step = Step.Code(it) },
                    onClose = { step = Step.SignIn() },
                )
                is Step.BookId -> BookIdCard(
                    error = current.error,
                    store = store,
                    libraryBooks = offlineLibrary.books,
                    onSubmit = { id -> step = Step.Loading(id) },
                    authenticated = authenticated,
                    onAccount = {
                        if (authenticated) {
                            session.signOut()
                            authenticated = false
                        } else step = Step.SignIn()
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
                            Log.w(Tag, "book page failed", e)
                            Step.BookId(e.localizedMessage ?: "Couldn’t load that book from JJWXC.")
                        }
                    }
                    DialogCard(title = "Loading book…", buttons = {}) { LinearProgressIndicator(Modifier.fillMaxWidth()) }
                }
                is Step.Pick, is Step.Downloading -> {
                    val novel = (current as? Step.Pick)?.novel ?: (current as Step.Downloading).novel
                    ChapterScreen(
                        novel = novel,
                        client = client,
                        store = store,
                        web = web,
                        offlineLibrary = offlineLibrary,
                        downloading = current is Step.Downloading,
                        onBack = { step = Step.BookId() },
                        onStart = { step = Step.Downloading(novel) },
                        onFinished = { bookId, message, problem, signInNeeded ->
                            step = if (signInNeeded) Step.SignIn(message) else Step.Done(novel, bookId, message, problem)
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

/** A card drawn like the app's AlertDialogs, inside the flow's own window. */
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
                PagedColumn(
                    modifier = Modifier.weight(1f, fill = false),
                ) { content() }
                Spacer(Modifier.size(24.dp))
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End), verticalAlignment = Alignment.CenterVertically) {
                    buttons()
                }
            }
        }
    }
}

@Composable
private fun SignInCard(
    web: WebView,
    session: JjwxcSession,
    client: JjwxcClient,
    notice: String?,
    alerts: MutableList<String>,
    onChallenge: () -> Unit,
    onCode: (CodePrompt) -> Unit,
    onSignedIn: () -> Unit,
    onCancel: () -> Unit,
) {
    val p = LocalYedu.current
    val scope = rememberCoroutineScope()
    var email by remember { mutableStateOf("") }
    val passwordState = rememberTextFieldState()
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) { web.loadUrl(JjwxcLoginUrl) }

    fun submit() {
        val password = passwordState.text.toString()
        if (busy || email.isBlank() || password.isBlank()) return
        busy = true
        error = null
        alerts.clear()
        scope.launch {
            try {
                when (val outcome = signIn(web, session, client, email.trim(), password, alerts)) {
                    SignInOutcome.Success -> onSignedIn()
                    SignInOutcome.Challenge -> onChallenge()
                    is SignInOutcome.Code -> onCode(outcome.prompt)
                    is SignInOutcome.Failed -> error = outcome.message
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                Log.w(Tag, "sign-in failed", e)
                error = e.localizedMessage ?: "Sign-in failed."
            } finally {
                busy = false
            }
        }
    }

    DialogCard(
        title = "Sign in to JJWXC",
        buttons = {
            TextButton(enabled = !busy, onClick = onCancel) { Text("Cancel") }
            Button(enabled = !busy && email.isNotBlank() && passwordState.text.isNotBlank(), onClick = ::submit) {
                Text(if (busy) "Signing in…" else "Sign in")
            }
        },
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            notice?.let { Text(it, color = p.muted, style = MaterialTheme.typography.bodyMedium) }
            OutlinedTextField(
                value = email,
                onValueChange = { email = it },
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
                onKeyboardAction = { submit() },
                modifier = Modifier.fillMaxWidth(),
            )
            Text(
                "Signing in accepts JJWXC’s user agreement and privacy policy. Your session stays on this device.",
                style = MaterialTheme.typography.bodySmall,
                color = p.muted,
            )
            if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
            error?.let { OperationStatus(it, failed = true) }
        }
    }
}

/** JJWXC's new-device check as the app shows it. */
internal data class CodePrompt(
    /** Masked address JJWXC shows, e.g. abc*******@pm.me. */
    val target: String,
    val viaPhone: Boolean,
    /** An error JJWXC reported on the code page (wrong or expired code), if any. */
    val error: String?,
)

private sealed interface SignInOutcome {
    data object Success : SignInOutcome
    data object Challenge : SignInOutcome
    data class Code(val prompt: CodePrompt) : SignInOutcome
    data class Failed(val message: String) : SignInOutcome
}

private const val LoginProbe = """
(() => {
  const visible = el => !!el && !!(el.offsetWidth || el.offsetHeight || el.getClientRects().length);
  const text = el => el ? (el.innerText || '').trim() : '';
  const send = document.querySelector('.sendcode');
  const code = document.getElementById('checkdevicecode');
  const title = document.getElementById('current_device_title');
  const captcha = document.querySelector('#captcha_wrapper *');
  return {
    host: location.host, path: location.pathname,
    ready: document.readyState,
    marker: window.__yedu === 1,
    form: !!document.getElementById('loginname'),
    err: text(document.getElementById('errormessage')),
    code: visible(code),
    codeTitle: text(title),
    tip: text(document.querySelector('.deviceTip')),
    send: text(send),
    sendDisabled: !!send && ['disabled', 'true'].includes(String(send.getAttribute('disabled'))),
    challenge: visible(captcha) || (visible(title) && !visible(code))
  };
})()
"""

private suspend fun WebView.loginState() = evaluate(LoginProbe)?.let { runCatching { org.json.JSONObject(it) }.getOrNull() }

/** JJWXC's error text without its "click here to go back" tail. */
private fun cleanJjwxcError(text: String) = text.substringBefore("，请点此返回").substringBefore("请点此返回").trim()

/** The code page's own instructions sit where errors go; they are not an error. */
private fun codePageError(err: String): String? =
    cleanJjwxcError(err).takeIf { it.isNotBlank() && !it.startsWith("请根据提示输入验证码") }

private fun org.json.JSONObject.codePrompt(): CodePrompt {
    val tip = optString("tip")
    val title = optString("codeTitle")
    val target = Regex("[\\w.*+-]+@[\\w.-]+").find(tip)?.value
        ?: Regex("\\d[\\d*]{6,}\\d").find(tip)?.value
        ?: ""
    return CodePrompt(target, viaPhone = "手机" in title || "短信" in title, error = codePageError(optString("err")))
}

private suspend fun signedIn(session: JjwxcSession, client: JjwxcClient) =
    withContext(Dispatchers.IO) { runCatching { session.checkSignedIn(client.userAgent) }.getOrDefault(false) }

private suspend fun keepSession(session: JjwxcSession) = withContext(Dispatchers.IO) {
    CookieManager.getInstance().flush()
    runCatching { session.saveFromWebView() }
}

/**
 * After a click that posts the login form (marked with window.__yedu = 1 first): wait for the
 * next page, or for an error the page writes without leaving, and say what JJWXC wants next.
 */
private suspend fun awaitLoginResult(
    web: WebView,
    session: JjwxcSession,
    client: JjwxcClient,
    alerts: MutableList<String>,
    baselineErr: String,
): SignInOutcome {
    val started = System.currentTimeMillis()
    while (System.currentTimeMillis() - started < 30_000) {
        delay(400)
        alerts.firstOrNull()?.let { alerts.clear(); return SignInOutcome.Failed(cleanJjwxcError(it)) }
        val state = web.loginState() ?: continue
        if (state.optBoolean("marker")) {
            val err = state.optString("err")
            if (err.isNotBlank() && err != baselineErr) return SignInOutcome.Failed(cleanJjwxcError(err))
            continue
        }
        if (state.optString("ready") != "complete") continue
        if (state.optBoolean("code")) return SignInOutcome.Code(state.codePrompt())
        if (state.optBoolean("challenge")) return SignInOutcome.Challenge
        if (!state.optBoolean("form") && state.optString("host").endsWith("jjwxc.net") && signedIn(session, client)) {
            keepSession(session)
            return SignInOutcome.Success
        }
        val err = cleanJjwxcError(state.optString("err"))
        if (err.isNotBlank()) return SignInOutcome.Failed(err)
        return if (signedIn(session, client)) {
            keepSession(session)
            SignInOutcome.Success
        } else SignInOutcome.Challenge
    }
    return SignInOutcome.Challenge
}

private suspend fun signIn(
    web: WebView,
    session: JjwxcSession,
    client: JjwxcClient,
    email: String,
    password: String,
    alerts: MutableList<String>,
): SignInOutcome {
    // Wait for the login form (the page was loaded when the card opened).
    var ready: org.json.JSONObject? = null
    for (i in 0 until 50) {
        val state = web.loginState()
        if (state != null && state.optString("ready") == "complete") {
            if (state.optBoolean("form") && !state.optBoolean("code")) { ready = state; break }
            if (!state.optBoolean("form") && signedIn(session, client)) {
                keepSession(session)
                return SignInOutcome.Success
            }
        }
        delay(300)
    }
    if (ready == null) {
        withContext(Dispatchers.Main) { web.loadUrl(JjwxcLoginUrl) }
        return SignInOutcome.Failed("Couldn’t reach the JJWXC sign-in page. Check the connection and try again.")
    }
    // Since 2026-12-08 the form carries a Shumei captcha (#captcha_wrapper) whose answer JJWXC
    // wants with the form ("6018:请校验验证码~" without it). Then the page is shown with the form
    // filled in, and it submits itself once the captcha passes (its callback fills
    // .shumei_captcha_rid); ChallengeBar watches for what comes next.
    val fill = """
        (() => {
          const f = document.getElementById('login');
          document.getElementById('loginname').value = ${org.json.JSONObject.quote(email)};
          document.getElementById('loginpass').value = ${org.json.JSONObject.quote(password)};
          const rule = document.getElementById('login_registerRule'); if (rule) rule.checked = true;
          const keep = f.querySelector('input[name=cookietime]'); if (keep) keep.checked = true;
          const err = document.getElementById('errormessage'); if (err) err.innerHTML = '';
          const rid = f.querySelector('.shumei_captcha_rid');
          if (document.getElementById('captcha_wrapper') && rid && !rid.value) {
            const t = setInterval(() => {
              if (!rid.value) return;
              clearInterval(t);
              window.__yedu = 1;
              document.getElementById('login_button').click();
            }, 300);
            return 'captcha';
          }
          window.__yedu = 1;
          document.getElementById('login_button').click();
          return 'ok';
        })()
    """.trimIndent()
    alerts.clear()
    // evaluateJavascript hands back the result as JSON.
    if (web.evaluate(fill) == "\"captcha\"") return SignInOutcome.Challenge
    return awaitLoginResult(web, session, client, alerts, baselineErr = "")
}

@Composable
private fun CodeCard(
    web: WebView,
    session: JjwxcSession,
    client: JjwxcClient,
    prompt: CodePrompt,
    alerts: MutableList<String>,
    onSignedIn: () -> Unit,
    onUsePage: () -> Unit,
    onCancel: () -> Unit,
) {
    val p = LocalYedu.current
    val scope = rememberCoroutineScope()
    var code by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var sending by remember { mutableStateOf(false) }
    var error by remember(prompt) { mutableStateOf(prompt.error) }
    var status by remember { mutableStateOf<String?>(null) }
    var sent by remember { mutableStateOf(false) }
    var countdown by remember { mutableStateOf<Int?>(null) }
    var baselineErr by remember { mutableStateOf("") }
    val where = prompt.target.ifBlank { if (prompt.viaPhone) "your phone" else "your email" }

    // Mirror the page: its 获取验证码 countdown, "code sent" alert and errors.
    LaunchedEffect(Unit) {
        web.loginState()?.let { baselineErr = it.optString("err") }
        while (true) {
            delay(500)
            if (busy) continue
            alerts.toList().also { alerts.clear() }.forEach { message ->
                if ("成功" in message) {
                    sent = true
                    error = null
                    status = "Code sent to $where."
                } else {
                    error = cleanJjwxcError(message)
                }
            }
            val state = web.loginState() ?: continue
            countdown = if (state.optBoolean("sendDisabled")) {
                Regex("(\\d+)").find(state.optString("send"))?.groupValues?.get(1)?.toIntOrNull()
            } else null
            val err = state.optString("err")
            if (err != baselineErr) {
                baselineErr = err
                codePageError(err)?.let { error = it; status = null }
            }
        }
    }

    fun sendCode() {
        if (sending || countdown != null) return
        sending = true
        error = null
        status = "Sending…"
        scope.launch {
            web.evaluate(
                """
                (() => {
                  if (typeof getCodeDevice === 'function') { getCodeDevice(); return 'ok'; }
                  const b = document.querySelector('.sendcode'); if (b) { b.click(); return 'ok'; }
                  return 'none';
                })()
                """.trimIndent(),
            )
            delay(600)
            if (status == "Sending…") status = null
            sending = false
        }
    }

    fun verify() {
        val clean = code.trim()
        if (busy || clean.isEmpty()) return
        busy = true
        error = null
        status = null
        alerts.clear()
        scope.launch {
            try {
                val before = web.loginState()?.optString("err").orEmpty()
                web.evaluate(
                    """
                    (() => {
                      const i = document.getElementById('checkdevicecode');
                      i.value = ${org.json.JSONObject.quote(clean)};
                      if (window.jQuery) jQuery(i).trigger('input');
                      const b = document.getElementById('login_button');
                      b.removeAttribute('disabled');
                      window.__yedu = 1;
                      b.click();
                      return 'ok';
                    })()
                    """.trimIndent(),
                )
                when (val outcome = awaitLoginResult(web, session, client, alerts, before)) {
                    SignInOutcome.Success -> onSignedIn()
                    SignInOutcome.Challenge -> onUsePage()
                    is SignInOutcome.Code -> {
                        error = outcome.prompt.error ?: "JJWXC didn’t accept that code. Check it, or send a new one."
                        code = ""
                    }
                    is SignInOutcome.Failed -> error = outcome.message
                }
                baselineErr = web.loginState()?.optString("err").orEmpty()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                Log.w(Tag, "code check failed", e)
                error = e.localizedMessage ?: "Verification failed."
            } finally {
                busy = false
            }
        }
    }

    DialogCard(
        title = "Confirm it’s you",
        buttons = {
            TextButton(enabled = !busy, onClick = onUsePage) { Text("Open JJWXC page") }
            Spacer(Modifier.weight(1f))
            TextButton(enabled = !busy, onClick = onCancel) { Text("Cancel") }
            Button(enabled = !busy && code.isNotBlank(), onClick = ::verify) { Text(if (busy) "Verifying…" else "Verify") }
        },
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(
                "JJWXC wants to confirm this new device. Tap Send code, then enter the code it " +
                    (if (prompt.viaPhone) "texts to " else "emails to ") + where + ".",
                style = MaterialTheme.typography.bodyMedium,
                color = AlertDialogDefaults.textContentColor,
            )
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                OutlinedTextField(
                    value = code,
                    onValueChange = { v -> code = v.filter { !it.isWhitespace() }.take(12) },
                    label = { Text("Code") },
                    singleLine = true,
                    enabled = !busy,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { verify() }),
                    modifier = Modifier.weight(1f),
                )
                OutlinedButton(
                    enabled = !busy && !sending && countdown == null,
                    onClick = ::sendCode,
                    modifier = Modifier.padding(top = 6.dp),
                ) {
                    Text(
                        when {
                            countdown != null -> "Resend in ${countdown}s"
                            sent -> "Resend"
                            else -> "Send code"
                        },
                    )
                }
            }
            if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
            status?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = p.muted) }
            error?.let { OperationStatus(it, failed = true) }
        }
    }
}

@Composable
private fun ChallengeBar(
    web: WebView,
    session: JjwxcSession,
    client: JjwxcClient,
    onSignedIn: () -> Unit,
    onCode: (CodePrompt) -> Unit,
    onClose: () -> Unit,
) {
    val p = LocalYedu.current
    LaunchedEffect(Unit) {
        while (true) {
            delay(1000)
            val state = web.evaluate(LoginProbe)?.let { runCatching { org.json.JSONObject(it) }.getOrNull() } ?: continue
            // Past the captcha, a new device's code step: back to the app's own card for it.
            if (state.optString("ready") == "complete" && state.optBoolean("code")) {
                onCode(state.codePrompt())
                return@LaunchedEffect
            }
            if (state.optString("ready") == "complete" && !state.optBoolean("form") &&
                withContext(Dispatchers.IO) { runCatching { session.checkSignedIn(client.userAgent) }.getOrDefault(false) }
            ) {
                withContext(Dispatchers.IO) { session.saveFromWebView() }
                onSignedIn()
                return@LaunchedEffect
            }
        }
    }
    Column(Modifier.fillMaxWidth().safeDrawingPadding().background(p.base)) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp).heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically) {
            GlyphButton(Glyph.Close, "Cancel sign-in", onClick = onClose)
            Column(Modifier.weight(1f)) {
                Text("Finish signing in", style = MaterialTheme.typography.titleMedium)
                Text("JJWXC needs one more step on its page: usually a captcha, where you tap the characters it names in order.", style = MaterialTheme.typography.bodySmall, color = p.muted)
            }
        }
        HorizontalDivider(color = p.border)
    }
}

@Composable
private fun BookIdCard(
    error: String?,
    store: JjwxcNovelStore,
    libraryBooks: List<ImportedBook>,
    onSubmit: (String) -> Unit,
    authenticated: Boolean,
    onAccount: () -> Unit,
    onCancel: () -> Unit,
) {
    val p = LocalYedu.current
    var input by remember { mutableStateOf("") }
    val parsed = parseJjwxcNovelId(input)
    val booksById = remember(libraryBooks) { libraryBooks.associateBy { it.id } }
    val ids = remember(booksById) { booksById.keys }
    var mine by remember { mutableStateOf(emptyList<Pair<JjwxcBookState, ImageBitmap?>>()) }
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
        title = "Add from JJWXC",
        buttons = {
            TextButton(onClick = onAccount) { Text(if (authenticated) "Sign out" else "Sign in") }
            Spacer(Modifier.weight(1f))
            TextButton(onClick = onCancel) { Text("Cancel") }
            Button(enabled = parsed != null, onClick = { parsed?.let(onSubmit) }) { Text("Next") }
        },
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            OutlinedTextField(
                value = input,
                onValueChange = { input = it },
                label = { Text("Book ID") },
                placeholder = { Text("e.g. 5555568 or a jjwxc.net link") },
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
                        row.forEach { (book, bmp) ->
                            Column(
                                Modifier
                                    .weight(1f)
                                    .clip(RoundedCornerShape(10.dp))
                                    .background(p.mantle)
                                    .clickable { onSubmit(book.novelId) }
                                    .padding(6.dp),
                                verticalArrangement = Arrangement.spacedBy(4.dp),
                            ) {
                                Box(
                                    Modifier
                                        .fillMaxWidth()
                                        .aspectRatio(0.68f)
                                        .clip(RoundedCornerShape(6.dp))
                                        .background(p.surface),
                                    contentAlignment = Alignment.Center,
                                ) {
                                    if (bmp != null) {
                                        Image(bmp, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                                    } else {
                                        Text(
                                            book.title.take(4),
                                            style = MaterialTheme.typography.labelMedium,
                                            color = p.muted,
                                            modifier = Modifier.padding(4.dp),
                                        )
                                    }
                                }
                                Text(
                                    book.title,
                                    style = MaterialTheme.typography.labelMedium,
                                    maxLines = 2,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                Text(
                                    "${book.chapters.size} ch",
                                    style = MaterialTheme.typography.labelSmall,
                                    color = p.accentText,
                                )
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
    novel: JjwxcNovel,
    client: JjwxcClient,
    store: JjwxcNovelStore,
    web: WebView,
    offlineLibrary: OfflineLibraryModel,
    downloading: Boolean,
    onBack: () -> Unit,
    onStart: () -> Unit,
    onFinished: (bookId: String?, message: String, problem: Boolean, signInNeeded: Boolean) -> Unit,
) {
    val p = LocalYedu.current
    val scope = rememberCoroutineScope()
    val libraryIds = offlineLibrary.books.map { it.id }.toSet()
    var state by remember { mutableStateOf<JjwxcBookState?>(null) }
    var cover by remember { mutableStateOf<ImageBitmap?>(null) }
    var incomplete by remember { mutableStateOf(emptyList<Int>()) }
    LaunchedEffect(novel.id) {
        val saved = withContext(Dispatchers.IO) { store.state(novel.id)?.let { it to store.incomplete(it, novel) } }
        incomplete = saved?.second.orEmpty()
        state = saved?.first
        cover = withContext(Dispatchers.IO) {
            val bytes = store.cover(novel.id) ?: novel.coverUrl?.let(client::fetchCover)?.also { store.saveCover(novel.id, it) }
            bytes?.let { BitmapFactory.decodeByteArray(it, 0, it.size)?.asImageBitmap() }
        }
    }
    val inBook = state?.takeIf { it.bookId in libraryIds }?.chapters?.toSet().orEmpty()
    val selectable = novel.chapters.filter { it.available && it.number !in inBook }
    var selected by remember(novel.id) { mutableStateOf(emptySet<Int>()) }
    var progress by remember { mutableStateOf<Progress?>(null) }
    var stopRequested by remember { mutableStateOf(false) }
    val inLibrary = state?.takeIf { it.bookId in libraryIds }
    // The book's own choice when it's in the library, otherwise the user's last persisted preference.
    var notes by remember(novel.id, inLibrary?.notes) { mutableStateOf(inLibrary?.notes ?: store.lastIncludeNotes()) }
    val notesChanged = inLibrary != null && inLibrary.notes != notes
    var blankLines by remember(novel.id, inLibrary?.blankLines) { mutableStateOf(inLibrary?.blankLines ?: store.lastBlankLines()) }
    val blankLinesChanged = inLibrary != null && inLibrary.blankLines != blankLines
    val again = inLibrary?.fetchAgain(incomplete, novel, adding = selected.isNotEmpty(), notes, blankLines).orEmpty()
    val bookChanges = notesChanged || blankLinesChanged || again.isNotEmpty()

    fun start() {
        val chosen = novel.chapters.filter { it.number in selected }
        if (chosen.isEmpty() && !bookChanges) return
        stopRequested = false
        onStart()
        scope.launch {
            val result = runCatching {
                download(novel, chosen, inLibrary, client, store, web, offlineLibrary, notes, blankLines, again,
                    onProgress = { progress = it }, shouldStop = { stopRequested })
            }
            progress = null
            result.onSuccess { r -> onFinished(r.bookId, r.message, r.problem, r.signInNeeded) }
                .onFailure { e ->
                    if (e is CancellationException) throw e
                    Log.w(Tag, "download failed", e)
                    onFinished(null, e.localizedMessage ?: "The download failed.", true, false)
                }
        }
    }

    Column(Modifier.fillMaxSize().safeDrawingPadding()) {
        Row(Modifier.fillMaxWidth().padding(start = 4.dp, end = 12.dp).heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically) {
            GlyphButton(Glyph.Back, "Back", enabled = !downloading, onClick = onBack)
            Text("Choose chapters", style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            Box(Modifier.width(64.dp).heightIn(min = 90.dp).clip(RoundedCornerShape(8.dp)).background(p.mantle)) {
                cover?.let { Image(it, null, Modifier.fillMaxWidth().heightIn(max = 96.dp), contentScale = ContentScale.Crop) }
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Text(novel.title, style = MaterialTheme.typography.titleLarge, maxLines = 2, overflow = TextOverflow.Ellipsis)
                if (novel.author.isNotBlank()) Text(novel.author, style = MaterialTheme.typography.bodyMedium, color = p.muted)
                val vip = novel.chapters.count { it.vip }
                Text(
                    listOfNotNull(
                        "${novel.chapters.size} chapters",
                        if (vip > 0) "$vip VIP" else null,
                        novel.status.takeIf { it.isNotBlank() },
                        if (inBook.isNotEmpty()) "${inBook.size} in book" else null,
                    ).joinToString(" · "),
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                )
            }
        }
        val prog = progress
        if (downloading) {
            Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    prog?.let { "Downloading ${minOf(it.done + 1, it.total)} of ${it.total}" } ?: "Preparing…",
                    style = MaterialTheme.typography.titleMedium,
                )
                if (prog != null && prog.total > 0) {
                    LinearProgressIndicator(progress = { prog.done.toFloat() / prog.total }, modifier = Modifier.fillMaxWidth())
                    Text(prog.label, style = MaterialTheme.typography.bodySmall, color = p.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                } else {
                    LinearProgressIndicator(Modifier.fillMaxWidth())
                }
                Text(
                    "VIP chapters load one at a time to stay gentle on JJWXC. Stopping keeps what’s done.",
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                )
                OutlinedButton(enabled = !stopRequested, onClick = { stopRequested = true }) {
                    Text(if (stopRequested) "Stopping after this chapter…" else "Stop")
                }
            }
            return@Column
        }
        Row(Modifier.fillMaxWidth().padding(start = 20.dp, end = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                "${selected.size} selected",
                style = MaterialTheme.typography.bodyMedium,
                color = p.muted,
                modifier = Modifier.weight(1f),
            )
            TextButton(enabled = selectable.isNotEmpty(), onClick = { selected = selectable.map { it.number }.toSet() }) { Text("All") }
            TextButton(enabled = selected.isNotEmpty(), onClick = { selected = emptySet() }) { Text("None") }
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp)) {
            listOf(false, true).forEach { vip ->
                val group = selectable.filter { it.vip == vip }
                TextButton(enabled = group.isNotEmpty(), onClick = { selected = group.map { it.number }.toSet() }) {
                    Text(if (vip) "Select VIP" else "Select free")
                }
            }
        }
        HorizontalDivider(color = p.border)
        PagedLazyColumn(
            modifier = Modifier.weight(1f),
            contentPadding = PaddingValues(vertical = 4.dp),
        ) {
            items(novel.chapters, key = { it.number }) { chapter ->
                val owned = chapter.number in inBook
                val enabled = chapter.available && !owned
                val checked = owned || chapter.number in selected
                val heading = remember(chapter) { ChapterHeading.of(chapter) }
                Row(
                    Modifier.fillMaxWidth()
                        .clickable(enabled = enabled) {
                            selected = if (chapter.number in selected) selected - chapter.number else selected + chapter.number
                        }
                        .padding(start = 8.dp, end = 20.dp, top = 2.dp, bottom = 2.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Checkbox(checked = checked, onCheckedChange = null, enabled = enabled, modifier = Modifier.padding(12.dp))
                    Column(Modifier.weight(1f).alpha(if (enabled) 1f else 0.6f)) {
                        Text(
                            heading.label?.let { "$it　${heading.title}" } ?: heading.title,
                            style = MaterialTheme.typography.bodyLarge,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        val details = listOfNotNull(
                            heading.subtitle,
                            if (chapter.words > 0) "${chapter.words} 字" else null,
                        ).joinToString(" · ")
                        if (details.isNotEmpty()) {
                            Text(details, style = MaterialTheme.typography.bodySmall, color = p.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                    when {
                        owned -> Text("In book", style = MaterialTheme.typography.labelMedium, color = p.tealText)
                        !chapter.available -> Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Symbol(Glyph.Locked, p.muted, 14)
                            Text("Locked", style = MaterialTheme.typography.labelMedium, color = p.muted)
                        }
                        chapter.vip -> Text(
                            "VIP",
                            style = MaterialTheme.typography.labelSmall,
                            color = p.peach,
                            modifier = Modifier.border(1.dp, p.peach.copy(alpha = 0.6f), RoundedCornerShape(4.dp)).padding(horizontal = 5.dp, vertical = 1.dp),
                        )
                    }
                }
            }
        }
        HorizontalDivider(color = p.border)
        Row(
            Modifier.fillMaxWidth()
                .clickable {
                    val next = !notes
                    notes = next
                    store.saveLastIncludeNotes(next)
                }
                .padding(start = 8.dp, end = 20.dp, top = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Checkbox(checked = notes, onCheckedChange = null, modifier = Modifier.padding(12.dp))
            Column(Modifier.weight(1f)) {
                Text("Include the author’s notes (作者有话说)", style = MaterialTheme.typography.bodyLarge)
                Text(
                    "Set apart after each chapter. They never count toward the book’s length or your reading stats.",
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                )
            }
        }
        Row(
            Modifier.fillMaxWidth()
                .clickable {
                    val next = !blankLines
                    blankLines = next
                    store.saveLastBlankLines(next)
                }
                .padding(start = 8.dp, end = 20.dp, top = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Checkbox(checked = blankLines, onCheckedChange = null, modifier = Modifier.padding(12.dp))
            Column(Modifier.weight(1f)) {
                Text("Keep the author’s blank lines", style = MaterialTheme.typography.bodyLarge)
                Text(
                    if (again.isEmpty() || !blankLinesChanged) "The blank lines between groups of paragraphs."
                    else "Downloads ${chapters(again.size)} in the book again. Your place, notes and statistics stay.",
                    style = MaterialTheme.typography.bodySmall,
                    color = p.muted,
                )
            }
        }
        if (again.isNotEmpty() && !blankLinesChanged) {
            Text(
                "${chapters(again.size)} in the book can miss pieces of sentences that earlier versions of 夜读 did not see. " +
                    "Downloading again puts them back. Your place, notes and statistics stay.",
                style = MaterialTheme.typography.bodySmall,
                color = p.muted,
                modifier = Modifier.padding(start = 20.dp, end = 20.dp, top = 8.dp, bottom = 4.dp),
            )
        }
        Box(Modifier.fillMaxWidth().padding(start = 20.dp, end = 20.dp, top = 4.dp, bottom = 12.dp)) {
            Button(enabled = selected.isNotEmpty() || bookChanges, onClick = ::start, modifier = Modifier.fillMaxWidth()) {
                Text(
                    when {
                        selected.isEmpty() && notesChanged && blankLinesChanged -> "Update the book"
                        selected.isEmpty() && blankLinesChanged ->
                            if (blankLines) "Add blank lines to the book" else "Take blank lines out of the book"
                        selected.isEmpty() && again.isNotEmpty() -> "Repair ${chapters(again.size)}"
                        selected.isEmpty() && notesChanged ->
                            if (notes) "Add the author’s notes to the book" else "Take the author’s notes out of the book"
                        selected.isEmpty() && selectable.isEmpty() -> "Every chapter is in the book"
                        selected.isEmpty() -> "Select chapters"
                        inBook.isEmpty() -> "Download ${selected.size} chapter${if (selected.size == 1) "" else "s"}"
                        else -> "Add ${selected.size} chapter${if (selected.size == 1) "" else "s"} to the book"
                    },
                )
            }
        }
    }
}

private fun chapters(count: Int) = "$count chapter${if (count == 1) "" else "s"}"

private data class DownloadResult(val bookId: String?, val message: String, val problem: Boolean, val signInNeeded: Boolean)

private suspend fun download(
    novel: JjwxcNovel,
    chosen: List<JjwxcChapterInfo>,
    previous: JjwxcBookState?,
    client: JjwxcClient,
    store: JjwxcNovelStore,
    web: WebView,
    offlineLibrary: OfflineLibraryModel,
    notes: Boolean,
    blankLines: Boolean,
    again: List<Int>,
    onProgress: (Progress) -> Unit,
    shouldStop: () -> Boolean,
): DownloadResult {
    val inBook = previous?.chapters.orEmpty().toSet()
    val byNumber = novel.chapters.associateBy { it.number }
    // Chapters already in the book whose saved text is gone are fetched again so the rebuild keeps
    // them; with notes, so are those saved before notes were kept, and [again] to get
    // what an earlier version left out.
    fun missing(n: Int) = store.chapter(novel.id, n) == null || (notes && store.note(novel.id, n) == null) ||
        (n in again && !store.isComplete(novel.id, n))
    val refetch = withContext(Dispatchers.IO) { inBook.filter(::missing) }
    val targets = (chosen.map { it.number } + refetch).distinct().sorted().mapNotNull { byNumber[it] }
    val added = ArrayList<Int>()
    val notBought = ArrayList<Int>()
    val failed = ArrayList<Int>()
    val moves = HashMap<Int, List<JjwxcTextMove>>()
    var signInNeeded = false
    var rateLimited = false
    var lastNetwork = 0L
    for ((index, chapter) in targets.withIndex()) {
        if (shouldStop() || signInNeeded || rateLimited) break
        val heading = ChapterHeading.of(chapter)
        onProgress(Progress(index, targets.size, heading.tocLabel))
        if (!withContext(Dispatchers.IO) { missing(chapter.number) }) {
            added += chapter.number
            continue
        }
        var attempt = 0
        while (true) {
            val gap = if (chapter.vip) 2000L else 500L
            val wait = lastNetwork + gap - System.currentTimeMillis()
            if (wait > 0) delay(wait)
            val result = try {
                if (chapter.vip) client.fetchVipChapter(web, novel.id, chapter.number)
                else withContext(Dispatchers.IO) { client.fetchFreeChapter(novel.id, chapter.number) }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                JjwxcFetch.Failed(e.localizedMessage ?: e.javaClass.simpleName)
            }
            lastNetwork = System.currentTimeMillis()
            Log.i(Tag, "chapter ${chapter.number} vip=${chapter.vip} -> ${result::class.simpleName}")
            when (result) {
                is JjwxcFetch.Ok -> {
                    withContext(Dispatchers.IO) {
                        if (previous != null && chapter.number in inBook) {
                            store.chapter(novel.id, chapter.number)?.let { old ->
                                val oldNote = if (previous.notes) store.note(novel.id, chapter.number).orEmpty() else emptyList()
                                moves[chapter.number] = JjwxcEpub.textMoves(
                                    JjwxcEpubChapter(chapter, old, oldNote),
                                    JjwxcEpubChapter(chapter, result.paragraphs, if (notes) result.note else emptyList()),
                                )
                            }
                        }
                        store.saveChapter(novel.id, chapter.number, result.paragraphs)
                        store.saveNote(novel.id, chapter.number, result.note)
                    }
                    added += chapter.number
                }
                is JjwxcFetch.Locked -> if (!result.signInNeeded) {
                    notBought += chapter.number
                } else {
                    // The page check can misread a page in passing, so ask the account page before giving up.
                    val stillIn = withContext(Dispatchers.IO) { runCatching { client.session.checkSignedIn(client.userAgent) }.getOrNull() }
                    Log.i(Tag, "chapter ${chapter.number} looked signed out; account page says signedIn=$stillIn")
                    when {
                        stillIn == false -> signInNeeded = true
                        attempt++ == 0 -> {
                            delay(2000)
                            continue
                        }
                        else -> failed += chapter.number
                    }
                }
                JjwxcFetch.RateLimited -> if (attempt++ == 0) {
                    onProgress(Progress(index, targets.size, "JJWXC asked to slow down — waiting 30 s…"))
                    delay(30_000)
                    continue
                } else rateLimited = true
                is JjwxcFetch.Failed -> if (attempt++ == 0) {
                    delay(3000)
                    continue
                } else failed += chapter.number
            }
            break
        }
    }
    onProgress(Progress(targets.size, targets.size, "Building the book…"))

    val finalNumbers = (inBook + added).filter { it in byNumber }.sorted()
    val newOnes = finalNumbers.filter { it !in inBook }
    var bookId = previous?.bookId
    val notesChanged = previous != null && previous.notes != notes
    // Turning them on changes nothing while no chapter could be fetched again.
    val blankLinesChanged = previous != null && withContext(Dispatchers.IO) {
        previous.blankLines != blankLines && (!blankLines || inBook.any { store.isComplete(novel.id, it) })
    }
    val repaired = withContext(Dispatchers.IO) { again.count { store.isComplete(novel.id, it) } }
    if (newOnes.isNotEmpty() || notesChanged || blankLinesChanged || repaired > 0 || (previous == null && finalNumbers.isNotEmpty())) {
        val built = withContext(Dispatchers.IO) {
            fun shown(lines: List<String>) = if (blankLines) lines else lines.filter { it.isNotEmpty() }
            val chapters = finalNumbers.mapNotNull { n ->
                store.chapter(novel.id, n)?.let {
                    JjwxcEpubChapter(byNumber.getValue(n), shown(it), if (notes) shown(store.note(novel.id, n).orEmpty()) else emptyList())
                }
            }
            val cover = store.cover(novel.id) ?: novel.coverUrl?.let(client::fetchCover)?.also { store.saveCover(novel.id, it) }
            val out = File(store.dir(novel.id), "build.epub")
            JjwxcEpub.write(out, novel, cover, chapters, System.currentTimeMillis()) to chapters.map { it.info.number }
        }
        val (epub, numbers) = built
        val oldSpine = previous?.spine.orEmpty()
        val spineMoves = moves.mapKeys { (number, _) -> epub.spine.indexOf(JjwxcEpub.chapterId(number)) }
        val book = offlineLibrary.importRebuiltEdition(
            epubFile = epub.file,
            filename = novel.title.replace(Regex("[\\\\/:*?\"<>|]"), "_").trim().ifEmpty { "jjwxc-${novel.id}" } + ".epub",
            previousId = previous?.bookId,
            remapSpine = { old -> oldSpine.getOrNull(old)?.let { id -> epub.spine.indexOf(id).takeIf { it >= 0 } } },
            moveText = { spine, start, end -> spineMoves[spine]?.let { JjwxcEpub.moved(it, start, end) } ?: (start to end) },
        )
        bookId = book.id
        withContext(Dispatchers.IO) {
            store.saveState(JjwxcBookState(novel.id, novel.title, novel.author, book.id, numbers, epub.spine, notes, blankLines))
        }
    }

    fun list(numbers: List<Int>) = numbers.joinToString("、") { "第${it}章" }.let { if (numbers.size > 8) numbers.take(8).joinToString("、") { n -> "第${n}章" } + "…" else it }
    val lines = buildList {
        when {
            newOnes.isNotEmpty() && inBook.isEmpty() -> add("Added 《${novel.title}》 to your library with ${newOnes.size} chapter${if (newOnes.size == 1) "" else "s"}.")
            newOnes.isNotEmpty() -> add("Added ${newOnes.size} chapter${if (newOnes.size == 1) "" else "s"} to 《${novel.title}》.")
            notesChanged || blankLinesChanged -> {
                if (notesChanged) add(if (notes) "Added the author’s notes to the book." else "Took the author’s notes out of the book.")
                if (blankLinesChanged) add(if (blankLines) "Added the author’s blank lines to the book." else "Took the author’s blank lines out of the book.")
            }
            repaired > 0 -> add("Repaired ${chapters(repaired)} of the book.")
            else -> add("No new chapters were added.")
        }
        if (notBought.isNotEmpty()) add("Not bought on JJWXC: ${list(notBought)}.")
        if (failed.isNotEmpty()) add("Couldn’t download: ${list(failed)}. Try them again later.")
        if (rateLimited) add("JJWXC asked to slow down, so the download stopped. Try again in a few minutes.")
        if (signInNeeded) add("JJWXC signed you out. Sign in again to download VIP chapters.")
        if (shouldStop()) add("Stopped early.")
    }
    return DownloadResult(
        bookId = bookId,
        message = lines.joinToString("\n"),
        problem = (newOnes.isEmpty() && !notesChanged && !blankLinesChanged && repaired == 0) || notBought.isNotEmpty() || failed.isNotEmpty() || rateLimited || signInNeeded,
        signInNeeded = signInNeeded && newOnes.isEmpty(),
    )
}
