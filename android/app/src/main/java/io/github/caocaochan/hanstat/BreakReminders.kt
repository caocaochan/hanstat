package io.github.caocaochan.hanstat

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.AudioAttributes
import android.media.AudioManager
import android.media.MediaPlayer
import android.os.SystemClock
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.RadioButton
import androidx.compose.material3.RadioButtonDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.github.caocaochan.hanstat.readerbridge.NativeReminderClock
import io.github.caocaochan.hanstat.readerbridge.SharedReminder
import io.github.caocaochan.hanstat.readerbridge.SharedReminderSettings
import io.github.caocaochan.hanstat.readerbridge.reminderCatValidId
import io.github.caocaochan.hanstat.readerbridge.reminderClipName
import io.github.caocaochan.hanstat.readerbridge.reminderLineText
import io.github.caocaochan.hanstat.readerbridge.reminderPlainText
import java.util.concurrent.ConcurrentHashMap
import kotlin.math.PI
import kotlin.math.max
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

internal const val REMINDER_MIN_MINUTES = 5
internal const val REMINDER_MAX_MINUTES = 120
internal const val REMINDER_STEP_MINUTES = 5
internal const val REMINDER_DISPLAY_MS = 10_000L

internal enum class ReminderCat(val id: String, val label: String) {
    Ginger("ginger", "Ginger"),
    Tuxedo("tuxedo", "Tuxedo"),
    Calico("calico", "Calico"),
    ;

    companion object {
        fun fromId(id: String?): ReminderCat? = when (id) {
            "ginger" -> Ginger
            "tuxedo" -> Tuxedo
            "calico" -> Calico
            else -> null
        }
    }
}

internal enum class ReminderKind(val index: Int, val id: String, val label: String) {
    Eyes(0, "eyes", "Rest your eyes"),
    Posture(1, "posture", "Check your posture"),
    Water(2, "water", "Drink water"),
    ;

    companion object {
        fun fromIndex(index: Int): ReminderKind = entries.firstOrNull { it.index == index } ?: Eyes
    }
}

internal fun validReminderCatIdOrNull(id: String?): String? =
    id?.let { runCatching { reminderCatValidId(it) }.getOrElse { ReminderCat.fromId(id)?.id } }

internal fun canonicalReminderCatId(id: String?): String =
    validReminderCatIdOrNull(id) ?: ReminderCat.Ginger.id

/** Direct resource references so both Standard and E-Ink release builds retain all nine icons. */
internal fun reminderCatDrawableRes(cat: ReminderCat, kind: ReminderKind): Int = when (cat) {
    ReminderCat.Ginger -> when (kind) {
        ReminderKind.Eyes -> R.drawable.mascot_rest_ginger_eyes
        ReminderKind.Posture -> R.drawable.mascot_rest_ginger_posture
        ReminderKind.Water -> R.drawable.mascot_rest_ginger_water
    }
    ReminderCat.Tuxedo -> when (kind) {
        ReminderKind.Eyes -> R.drawable.mascot_rest_tuxedo_eyes
        ReminderKind.Posture -> R.drawable.mascot_rest_tuxedo_posture
        ReminderKind.Water -> R.drawable.mascot_rest_tuxedo_water
    }
    ReminderCat.Calico -> when (kind) {
        ReminderKind.Eyes -> R.drawable.mascot_rest_calico_eyes
        ReminderKind.Posture -> R.drawable.mascot_rest_calico_posture
        ReminderKind.Water -> R.drawable.mascot_rest_calico_water
    }
}

private data class ReminderIconKey(
    val cat: ReminderCat,
    val kind: ReminderKind,
    val physPx: Int,
    val dark: Boolean,
)

private val reminderIconCache = android.util.LruCache<ReminderIconKey, ImageBitmap>(16)

internal fun trimReminderIconCache() {
    reminderIconCache.evictAll()
}

private fun applyDarkSilhouetteRim(src: Bitmap, density: Float): Bitmap {
    val w = src.width
    val h = src.height
    val pixels = IntArray(w * h)
    src.getPixels(pixels, 0, w, 0, 0, w, h)
    val out = IntArray(w * h)
    val radius = (density.coerceAtLeast(1f) * 1.35f).roundToInt().coerceIn(1, 4)
    val r2 = radius * radius + 0.5f
    val rimR = 244f
    val rimG = 241f
    val rimB = 236f

    for (y in 0 until h) {
        val y0 = (y - radius).coerceAtLeast(0)
        val y1 = (y + radius).coerceAtMost(h - 1)
        val rowOff = y * w
        for (x in 0 until w) {
            val argb = pixels[rowOff + x]
            val fgAInt = (argb ushr 24) and 0xFF
            if (fgAInt >= 254) {
                out[rowOff + x] = argb
                continue
            }
            val fgA = fgAInt / 255f
            var maxA = 0
            val x0 = (x - radius).coerceAtLeast(0)
            val x1 = (x + radius).coerceAtMost(w - 1)
            for (ny in y0..y1) {
                val dy = (ny - y).toFloat()
                val nRow = ny * w
                for (nx in x0..x1) {
                    val dx = (nx - x).toFloat()
                    if (dx * dx + dy * dy <= r2) {
                        val a = (pixels[nRow + nx] ushr 24) and 0xFF
                        if (a > maxA) maxA = a
                    }
                }
            }
            val rimA = ((maxA / 255f) * 0.54f).coerceIn(0f, 1f)
            val outA = fgA + rimA * (1f - fgA)
            if (outA <= 0.002f) {
                out[rowOff + x] = 0
            } else {
                val fgR = ((argb ushr 16) and 0xFF).toFloat()
                val fgG = ((argb ushr 8) and 0xFF).toFloat()
                val fgB = (argb and 0xFF).toFloat()
                val invFg = 1f - fgA
                val r = ((fgR * fgA + rimR * rimA * invFg) / outA).roundToInt().coerceIn(0, 255)
                val g = ((fgG * fgA + rimG * rimA * invFg) / outA).roundToInt().coerceIn(0, 255)
                val b = ((fgB * fgA + rimB * rimA * invFg) / outA).roundToInt().coerceIn(0, 255)
                val a = (outA * 255f).roundToInt().coerceIn(0, 255)
                out[rowOff + x] = (a shl 24) or (r shl 16) or (g shl 8) or b
            }
        }
    }
    val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
    bmp.setPixels(out, 0, w, 0, 0, w, h)
    return bmp
}

internal fun loadReminderIconCached(
    context: Context,
    cat: ReminderCat,
    kind: ReminderKind,
    physPx: Int,
    density: Float,
    dark: Boolean,
): ImageBitmap? {
    val target = physPx.coerceIn(16, 256)
    val key = ReminderIconKey(cat, kind, target, dark)
    reminderIconCache.get(key)?.let { return it }
    val opts = BitmapFactory.Options().apply {
        inScaled = false
        inPreferredConfig = Bitmap.Config.ARGB_8888
        inPremultiplied = true
    }
    val decoded = BitmapFactory.decodeResource(context.resources, reminderCatDrawableRes(cat, kind), opts)
        ?: return null
    val scaled = Bitmap.createScaledBitmap(decoded, target, target, true)
    if (scaled !== decoded) decoded.recycle()
    val finalBmp = if (dark) {
        val rimmed = applyDarkSilhouetteRim(scaled, density)
        scaled.recycle()
        rimmed
    } else {
        scaled
    }
    val img = finalBmp.asImageBitmap()
    reminderIconCache.put(key, img)
    return img
}

@Composable
internal fun ReminderCatIcon(
    catId: String,
    kind: ReminderKind,
    sizeDp: Dp,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val density = LocalDensity.current
    val dark = LocalYedu.current.dark
    val cat = ReminderCat.fromId(catId) ?: ReminderCat.Ginger
    val physPx = with(density) { sizeDp.roundToPx().coerceIn(16, 256) }
    val key = ReminderIconKey(cat, kind, physPx, dark)
    val cached = reminderIconCache.get(key)
    var bitmap by remember(key) { mutableStateOf(cached) }
    LaunchedEffect(key) {
        if (bitmap == null) {
            bitmap = withContext(Dispatchers.IO) {
                loadReminderIconCached(context, cat, kind, physPx, density.density, dark)
            }
        }
    }
    Box(modifier.size(sizeDp), contentAlignment = Alignment.Center) {
        bitmap?.let { img ->
            Image(
                bitmap = img,
                contentDescription = null,
                modifier = Modifier.size(sizeDp),
            )
        }
    }
}

/** Speak aloud only when the ringer is normal and no call is active or ringing. */
internal fun canSpeakAloudOnAndroid(context: Context): Boolean {
    val am = context.getSystemService(Context.AUDIO_SERVICE) as? AudioManager ?: return false
    if (am.ringerMode != AudioManager.RINGER_MODE_NORMAL) return false
    val mode = am.mode
    if (mode == AudioManager.MODE_IN_CALL ||
        mode == AudioManager.MODE_IN_COMMUNICATION ||
        mode == AudioManager.MODE_RINGTONE
    ) {
        return false
    }
    return true
}

internal data class ActiveBreakReminder(
    val id: Long,
    val kind: ReminderKind,
    val text: String,
    val withMascot: Boolean,
    val design: Int,
    val durationMs: Long,
    val speakingAloud: Boolean,
    val rmsBuckets: FloatArray?,
    val startedAtNano: Long,
)

/** App-wide break reminder clock and overlay state shared across all reading screens. */
internal class BreakReminderController {
    private val clock = NativeReminderClock(System.nanoTime().toULong())
    private val lock = Any()
    private var nextId = 1L

    private var pendingReaderCounted = false
    private var pendingReaderTakenBackMs = 0L
    private var pendingComicCounted = false
    private var pendingComicTakenBackMs = 0L
    @Volatile
    private var readingScreenBlocked = false

    private var player: MediaPlayer? = null
    private var pausedReadAloud = false

    var active by mutableStateOf<ActiveBreakReminder?>(null)
        private set

    val isSpeakingAloud: Boolean
        get() = active?.speakingAloud == true

    fun reportReaderTick(counted: Boolean, takenBackMs: Long) {
        synchronized(lock) {
            if (counted) pendingReaderCounted = true
            pendingReaderTakenBackMs += takenBackMs.coerceAtLeast(0L)
        }
    }

    fun reportComicTick(counted: Boolean, takenBackMs: Long) {
        synchronized(lock) {
            if (counted) pendingComicCounted = true
            pendingComicTakenBackMs += takenBackMs.coerceAtLeast(0L)
        }
    }

    fun reportScreenBlocked(blocked: Boolean) {
        readingScreenBlocked = blocked
    }

    fun tick(
        context: Context,
        settings: ReadingTrackerSettings,
        inReadingScreen: Boolean,
        extraBlocked: Boolean,
    ) {
        val readerCounted: Boolean
        val comicCounted: Boolean
        val takenBackMs: Long
        synchronized(lock) {
            readerCounted = pendingReaderCounted
            comicCounted = pendingComicCounted
            takenBackMs = pendingReaderTakenBackMs + pendingComicTakenBackMs
            pendingReaderCounted = false
            pendingComicCounted = false
            pendingReaderTakenBackMs = 0L
            pendingComicTakenBackMs = 0L
        }
        val bgListenedMs = ReadAloudEngine.drainBackgroundListenedMs()
        val fgListening = ReadAloudEngine.state.value.playing
        val reading = readerCounted || comicCounted || fgListening
        val free = inReadingScreen && !readingScreenBlocked && !extraBlocked && active == null

        val shared = SharedReminderSettings(
            on = settings.remindOn,
            aloud = settings.remindAloud,
            catId = canonicalReminderCatId(settings.remindCat),
            eyesOn = settings.remindEyesOn,
            eyesMins = settings.remindEyesMins.coerceIn(REMINDER_MIN_MINUTES, REMINDER_MAX_MINUTES).toUShort(),
            postureOn = settings.remindPostureOn,
            postureMins = settings.remindPostureMins.coerceIn(REMINDER_MIN_MINUTES, REMINDER_MAX_MINUTES).toUShort(),
            waterOn = settings.remindWaterOn,
            waterMins = settings.remindWaterMins.coerceIn(REMINDER_MIN_MINUTES, REMINDER_MAX_MINUTES).toUShort(),
        )
        val due = clock.tick(
            ms = SystemClock.elapsedRealtime().toULong(),
            reading = reading,
            listenedMs = bgListenedMs.coerceAtLeast(0L).toULong(),
            takenBackMs = takenBackMs.coerceAtLeast(0L).toULong(),
            free = free,
            settings = shared,
        )
        if (due != null) {
            showReminder(context, due, settings)
        }
    }

    fun preview(context: Context, settings: ReadingTrackerSettings) {
        val next = clock.preview()
        showReminder(context, next, settings)
    }

    fun showReminder(context: Context, reminder: SharedReminder, settings: ReadingTrackerSettings) {
        stopPlayback()
        val kind = ReminderKind.fromIndex(reminder.kindIndex.toInt())
        val readerPrefs = context.getSharedPreferences("reader", Context.MODE_PRIVATE)
        val withMascot = !BuildConfig.EREADER_BUILD && readerPrefs.getBoolean("mascot", true)
        val mascotPrefs = if (withMascot) MascotPrefs.load(context) else null
        val design = mascotPrefs?.design ?: 1
        if (withMascot) {
            val text = reminderLineText(design.toUByte(), reminder.kindIndex, reminder.line)
            val clipStem = reminderClipName(design.toUByte(), reminder.kindIndex, reminder.line)
            val rawName = "mascot_rest_" + clipStem.replace('-', '_')
            val wantsSound = settings.remindAloud && canSpeakAloudOnAndroid(context)
            val resId = if (wantsSound) {
                context.resources.getIdentifier(rawName, "raw", context.packageName)
            } else {
                0
            }
            var durationMs = REMINDER_DISPLAY_MS
            var rms: FloatArray? = null
            var speaking = false
            if (resId != 0) {
                val mp = runCatching {
                    val afd = context.resources.openRawResourceFd(resId)
                    MediaPlayer().apply {
                        setAudioAttributes(
                            AudioAttributes.Builder()
                                .setUsage(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION)
                                .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                                .build(),
                        )
                        setDataSource(afd.fileDescriptor, afd.startOffset, afd.length)
                        afd.close()
                        prepare()
                    }
                }.getOrNull()
                if (mp != null) {
                    val clipMs = mp.duration.toLong().coerceAtLeast(0L)
                    durationMs = max(REMINDER_DISPLAY_MS, clipMs + 1_400L)
                    rms = decodeMascotRmsBuckets(context, resId)
                    speaking = true
                    if (ReadAloudEngine.state.value.playing) {
                        ReadAloudEngine.pauseForGoalSound()
                        pausedReadAloud = true
                    }
                    mp.setOnCompletionListener {
                        it.release()
                        if (player === it) player = null
                        if (pausedReadAloud) {
                            pausedReadAloud = false
                            ReadAloudEngine.resumeAfterGoalSound()
                        }
                        val cur = active
                        if (cur != null && cur.speakingAloud) {
                            active = cur.copy(speakingAloud = false)
                        }
                    }
                    player = mp
                    runCatching { mp.start() }
                }
            }
            active = ActiveBreakReminder(
                id = nextId++,
                kind = kind,
                text = text,
                withMascot = true,
                design = design,
                durationMs = durationMs,
                speakingAloud = speaking,
                rmsBuckets = rms,
                startedAtNano = System.nanoTime(),
            )
        } else {
            val text = reminderPlainText(reminder.kindIndex)
            active = ActiveBreakReminder(
                id = nextId++,
                kind = kind,
                text = text,
                withMascot = false,
                design = 1,
                durationMs = REMINDER_DISPLAY_MS,
                speakingAloud = false,
                rmsBuckets = null,
                startedAtNano = System.nanoTime(),
            )
        }
    }

    fun dismiss() {
        stopPlayback()
        active = null
    }

    private fun stopPlayback() {
        player?.let { mp ->
            runCatching { if (mp.isPlaying) mp.stop() }
            runCatching { mp.release() }
        }
        player = null
        if (pausedReadAloud) {
            pausedReadAloud = false
            ReadAloudEngine.resumeAfterGoalSound()
        }
    }
}

@Composable
internal fun BreakReminderOverlay(
    controller: BreakReminderController,
    catId: String,
    modifier: Modifier = Modifier,
) {
    val active = controller.active
    var tick by remember { mutableLongStateOf(System.nanoTime()) }
    LaunchedEffect(active?.id) {
        val current = active ?: return@LaunchedEffect
        val start = current.startedAtNano
        val limitNanos = current.durationMs * 1_000_000L
        if (BuildConfig.EREADER_BUILD || !current.withMascot) {
            val remMs = ((limitNanos - (System.nanoTime() - start)) / 1_000_000L).coerceAtLeast(0L)
            if (remMs > 0L) delay(remMs)
        } else {
            while ((System.nanoTime() - start) < limitNanos) {
                tick = System.nanoTime()
                delay(if (current.speakingAloud) 40L else 120L)
            }
        }
        if (controller.active?.id == current.id) {
            controller.dismiss()
        }
    }

    if (active != null && active.withMascot && !BuildConfig.EREADER_BUILD) {
        val elapsedSec = ((tick - active.startedAtNano).coerceAtLeast(0L)) / 1e9
        val moves = LocalYeduMotion.current.enabled
        val mouth = if (moves && active.speakingAloud) {
            rmsLipSyncMouth(active.rmsBuckets, elapsedSec)
        } else {
            0
        }
        val frame = if (moves) (elapsedSec * FAST_FPS * 0.8).toInt() % FRAMES else 0
        val hop = if (moves && elapsedSec < 0.8) {
            (sin((elapsedSec / 0.8) * PI) * 3).roundToInt()
        } else {
            0
        }
        Box(
            modifier
                .windowInsetsPadding(WindowInsets.displayCutout.only(WindowInsetsSides.Bottom + WindowInsetsSides.End))
                .semantics { liveRegion = LiveRegionMode.Polite },
        ) {
            MascotPopupOverlay(
                visible = true,
                onDismiss = controller::dismiss,
                text = active.text,
                rowBase = ROW_TALK,
                mouth = mouth,
                frame = frame,
                hop = hop,
                showSparks = false,
                contentDescription = "${active.kind.label}: ${active.text}",
                leadingBubbleContent = {
                    ReminderCatIcon(catId = catId, kind = active.kind, sizeDp = 56.dp)
                },
            )
        }
        return
    }

    val moves = LocalYeduMotion.current.enabled && !BuildConfig.EREADER_BUILD
    val p = LocalYedu.current
    AnimatedVisibility(
        visible = active != null && !active.withMascot,
        enter = if (moves) slideInVertically(initialOffsetY = { it / 2 }) + fadeIn() else EnterTransition.None,
        exit = if (moves) slideOutVertically(targetOffsetY = { it / 2 }) + fadeOut() else ExitTransition.None,
        modifier = modifier
            .navigationBarsPadding()
            .padding(horizontal = 16.dp, vertical = 18.dp)
            .semantics { liveRegion = LiveRegionMode.Polite },
    ) {
        val current = active ?: return@AnimatedVisibility
        Surface(
            shape = RoundedCornerShape(14.dp),
            color = if (BuildConfig.EREADER_BUILD) p.base else p.surface,
            border = BorderStroke(
                width = if (BuildConfig.EREADER_BUILD) 1.5.dp else 1.dp,
                color = if (BuildConfig.EREADER_BUILD) p.text else p.border,
            ),
            shadowElevation = if (BuildConfig.EREADER_BUILD) 0.dp else 6.dp,
            modifier = Modifier
                .widthIn(max = 420.dp)
                .clip(RoundedCornerShape(14.dp))
                .clickable(
                    role = Role.Button,
                    onClickLabel = "Dismiss reminder",
                    onClick = controller::dismiss,
                ),
        ) {
            Row(
                Modifier.padding(horizontal = 14.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                ReminderCatIcon(catId = catId, kind = current.kind, sizeDp = 56.dp)
                Text(
                    text = current.text,
                    style = MaterialTheme.typography.bodyMedium,
                    color = p.text,
                    modifier = Modifier.weight(1f, fill = false),
                )
            }
        }
    }
}

@Composable
internal fun BreakRemindersSettingsSection(
    settings: ReadingTrackerSettings,
    onUpdate: ((ReadingTrackerSettings) -> ReadingTrackerSettings) -> Unit,
    onTryIt: () -> Unit,
) {
    val p = LocalYedu.current
    val context = LocalContext.current
    val mascotEnabled = remember(settings.remindOn) {
        !BuildConfig.EREADER_BUILD &&
            context.getSharedPreferences("reader", Context.MODE_PRIVATE).getBoolean("mascot", true)
    }

    SectionHeading("Break reminders")
    AnalysisCheckRow(
        "Break reminders",
        "Counts reading time in books, comics and Read aloud. Five minutes away starts it again.",
        settings.remindOn,
    ) { on -> onUpdate { it.copy(remindOn = on) } }

    if (!settings.autoStartTimer) {
        Text(
            "Manual timer is on: reminders only count while the reading timer is running.",
            style = MaterialTheme.typography.bodySmall,
            color = p.muted,
            modifier = Modifier.padding(bottom = 4.dp),
        )
    }

    if (!settings.remindOn) return

    // Reminder cat single-choice picker
    Text(
        "Reminder cat",
        style = MaterialTheme.typography.titleSmall,
        color = p.text,
        modifier = Modifier.padding(top = 4.dp, bottom = 4.dp),
    )
    val selectedCat = canonicalReminderCatId(settings.remindCat)
    Column(
        Modifier
            .fillMaxWidth()
            .selectableGroup(),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        ReminderCat.entries.forEach { cat ->
            val selected = selectedCat == cat.id
            Surface(
                shape = RoundedCornerShape(10.dp),
                color = if (selected && !BuildConfig.EREADER_BUILD) p.accent.copy(alpha = 0.12f) else p.surface,
                border = BorderStroke(
                    width = if (selected) 1.5.dp else 1.dp,
                    color = if (selected) {
                        if (BuildConfig.EREADER_BUILD) p.text else p.accent
                    } else {
                        p.border
                    },
                ),
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(10.dp))
                    .selectable(
                        selected = selected,
                        role = Role.RadioButton,
                        onClick = { onUpdate { it.copy(remindCat = cat.id) } },
                    ),
            ) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .heightIn(min = 48.dp)
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        RadioButton(
                            selected = selected,
                            onClick = null,
                            colors = RadioButtonDefaults.colors(
                                selectedColor = if (BuildConfig.EREADER_BUILD) p.text else p.accent,
                                unselectedColor = p.muted,
                            ),
                        )
                        Text(
                            cat.label,
                            style = MaterialTheme.typography.bodyMedium,
                            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                            color = p.text,
                        )
                    }
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        ReminderKind.entries.forEach { kind ->
                            ReminderCatIcon(catId = cat.id, kind = kind, sizeDp = 28.dp)
                        }
                    }
                }
            }
        }
    }

    HorizontalDivider(Modifier.padding(vertical = 6.dp), color = p.border)

    // Individual reminder kind rows
    ReminderKindRow(
        catId = selectedCat,
        kind = ReminderKind.Eyes,
        enabled = settings.remindEyesOn,
        minutes = settings.remindEyesMins,
        onToggle = { on -> onUpdate { it.copy(remindEyesOn = on) } },
        onMinutes = { m -> onUpdate { it.copy(remindEyesMins = m) } },
    )
    ReminderKindRow(
        catId = selectedCat,
        kind = ReminderKind.Posture,
        enabled = settings.remindPostureOn,
        minutes = settings.remindPostureMins,
        onToggle = { on -> onUpdate { it.copy(remindPostureOn = on) } },
        onMinutes = { m -> onUpdate { it.copy(remindPostureMins = m) } },
    )
    ReminderKindRow(
        catId = selectedCat,
        kind = ReminderKind.Water,
        enabled = settings.remindWaterOn,
        minutes = settings.remindWaterMins,
        onToggle = { on -> onUpdate { it.copy(remindWaterOn = on) } },
        onMinutes = { m -> onUpdate { it.copy(remindWaterMins = m) } },
    )

    if (mascotEnabled) {
        AnalysisCheckRow(
            "Say reminders aloud",
            "Speak break reminders with the mascot voice; turn off to keep only the speech bubble",
            settings.remindAloud,
        ) { on -> onUpdate { it.copy(remindAloud = on) } }
    }

    Row(
        Modifier
            .fillMaxWidth()
            .padding(top = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Column(Modifier.weight(1f)) {
            Text("Try it", style = MaterialTheme.typography.titleSmall, color = p.text)
            Text(
                "Shows the next reminder kind at once",
                style = MaterialTheme.typography.bodySmall,
                color = p.muted,
            )
        }
        Spacer(Modifier.width(12.dp))
        FilledTonalButton(onClick = onTryIt) {
            Text("Try it")
        }
    }
}

@Composable
private fun ReminderKindRow(
    catId: String,
    kind: ReminderKind,
    enabled: Boolean,
    minutes: Int,
    onToggle: (Boolean) -> Unit,
    onMinutes: (Int) -> Unit,
) {
    val p = LocalYedu.current
    val clamped = minutes.coerceIn(REMINDER_MIN_MINUTES, REMINDER_MAX_MINUTES)
    Column(
        Modifier
            .fillMaxWidth()
            .padding(vertical = 4.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(
            Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            ReminderCatIcon(catId = catId, kind = kind, sizeDp = 28.dp)
            Column(Modifier.weight(1f)) {
                Text(kind.label, style = MaterialTheme.typography.titleSmall, color = p.text)
                Text("Every $clamped min", style = MaterialTheme.typography.bodySmall, color = p.muted)
            }
            Switch(checked = enabled, onCheckedChange = onToggle)
        }
        if (enabled) {
            Row(
                Modifier
                    .fillMaxWidth()
                    .padding(start = 38.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                OutlinedButton(
                    onClick = {
                        onMinutes((clamped - REMINDER_STEP_MINUTES).coerceAtLeast(REMINDER_MIN_MINUTES))
                    },
                    enabled = clamped > REMINDER_MIN_MINUTES,
                    contentPadding = ButtonDefaults.TextButtonContentPadding,
                    modifier = Modifier.heightIn(min = 36.dp),
                ) {
                    Text("−5")
                }
                Text(
                    "$clamped min",
                    style = MaterialTheme.typography.labelLarge,
                    color = p.accentText,
                    modifier = Modifier.widthIn(min = 56.dp),
                )
                OutlinedButton(
                    onClick = {
                        onMinutes((clamped + REMINDER_STEP_MINUTES).coerceAtMost(REMINDER_MAX_MINUTES))
                    },
                    enabled = clamped < REMINDER_MAX_MINUTES,
                    contentPadding = ButtonDefaults.TextButtonContentPadding,
                    modifier = Modifier.heightIn(min = 36.dp),
                ) {
                    Text("+5")
                }
            }
        }
    }
}
