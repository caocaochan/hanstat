package io.github.caocaochan.hanstat

import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Typeface
import android.text.TextPaint
import android.text.TextUtils
import android.widget.Toast
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Popup
import androidx.core.content.FileProvider
import androidx.core.graphics.createBitmap
import androidx.core.graphics.toColorInt
import androidx.core.graphics.withClip
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

/** The daily goal over time, whether listening counts for it, and the week start day. */
internal fun ReadingTrackerSettings.progressTracker() = JSONObject()
    .put("listening", goalListening)
    .put("week_start", weekStartDay.coerceIn(0, 6))
    .put("goals", JSONArray().apply {
        goalHistory.ifEmpty { listOf(GoalHistoryEntry(0L, dailyGoalMinutes, dailyGoalChars)) }
            .forEach { put(JSONArray().put(it.fromDay).put(it.minutes).put(it.chars)) }
    })

/** Only the phone knows the clock of a session's day. */
internal fun localTimes(data: JSONObject): JSONObject {
    val clock = DateTimeFormatter.ofPattern("HH:mm").withZone(ZoneId.systemDefault())
    data.objects("rows").forEach { r ->
        r.optJSONArray("times")?.let { t ->
            r.put("label", clock.format(Instant.ofEpochMilli(t.getLong(0))) + "–" + clock.format(Instant.ofEpochMilli(t.getLong(1))) +
                " · " + r.optString("label"))
            r.remove("times")
        }
    }
    return data
}

/**
 * A year by weeks. Its squares are too small to hit on a phone, so a tap or a
 * drag chooses a day and names it below, and "Open day" opens that one.
 */
@Composable
internal fun RowCalendar(row: JSONObject, activate: (JSONObject) -> Unit) {
    val p = LocalYedu.current
    val days = remember(row) { row.getJSONArray("calendar").let { a -> List(a.length()) { a.getJSONArray(it) } } }
    val levels = remember(row) { days.map { it.getInt(0) } }
    val today = row.optInt("today", -1)
    val first = row.getInt("first")
    var chosen by remember(row.toString()) {
        mutableIntStateOf(if (today in days.indices) today else levels.indexOfLast { it > -2 }.coerceAtLeast(0))
    }
    fun step(by: Int): Boolean {
        val to = chosen + by
        if (levels.getOrElse(to) { -2 } < -1) return false
        chosen = to
        return true
    }
    fun open() = activate(JSONObject().put("patch", JSONObject().put("day", first + chosen)))
    val weeks = (days.size + 6) / 7
    val shades = listOf(p.border.copy(alpha = .55f), p.teal.copy(alpha = .28f), p.teal.copy(alpha = .5f), p.teal.copy(alpha = .75f), p.teal)
    val measurer = rememberTextMeasurer()
    val small = MaterialTheme.typography.labelSmall.copy(color = p.muted)
    val months = remember(row, small) {
        row.getJSONArray("months").let { a -> List(a.length()) { a.getJSONArray(it).let { m -> m.getInt(0) to measurer.measure(m.getString(1), small) } } }
    }
    val ws = row.optInt("week_start", 0).coerceIn(0, 6)
    val dayInitials = listOf("M", "T", "W", "T", "F", "S", "S")
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val gap = 2.dp
        val side = 16.dp
        val cell = ((maxWidth - side - gap * (weeks - 1)) / weeks).coerceAtMost(18.dp)
        val top = with(androidx.compose.ui.platform.LocalDensity.current) { (months.maxOfOrNull { it.second.size.height } ?: 0).toDp() } + 2.dp
        fun at(o: Offset, step: Float, head: Float, left: Float): Int? {
            if (o.x < left || o.y < head) return null
            val i = ((o.x - left) / step).toInt().coerceIn(0, weeks - 1) * 7 + ((o.y - head) / step).toInt().coerceIn(0, 6)
            return i.takeIf { levels.getOrElse(it) { -2 } > -2 }
        }
        Canvas(
            Modifier.fillMaxWidth().height(top + cell * 7 + gap * 6)
                .semantics {
                    contentDescription = "Calendar of the year"
                    stateDescription = days[chosen].getString(2)
                    onClick("Open day") { open(); true }
                    customActions = listOf(
                        CustomAccessibilityAction("Day before") { step(-1) }, CustomAccessibilityAction("Day after") { step(1) },
                        CustomAccessibilityAction("Week before") { step(-7) }, CustomAccessibilityAction("Week after") { step(7) })
                }
                .pointerInput(row) {
                    detectTapGestures { o ->
                        val i = at(o, (cell + gap).toPx(), top.toPx(), side.toPx()) ?: return@detectTapGestures
                        if (i == chosen) open() else chosen = i
                    }
                }
                .pointerInput(row) {
                    detectHorizontalDragGestures { change, _ ->
                        change.consume()
                        at(change.position, (cell + gap).toPx(), top.toPx(), side.toPx())?.let { chosen = it }
                    }
                },
        ) {
            val c = cell.toPx()
            val g = gap.toPx()
            val head = top.toPx()
            val left = side.toPx()
            val round = CornerRadius(c * .22f)
            val eink = p.isEInk
            var free = left
            for ((col, name) in months) {
                val x = left + col * (c + g)
                // With large text only the names that fit are drawn.
                if (x >= free && x + name.size.width <= size.width) {
                    drawText(name, topLeft = Offset(x, 0f))
                    free = x + name.size.width + 2.dp.toPx()
                }
            }
            for (r in listOf(0, 2, 4)) {
                val m = measurer.measure(dayInitials[(ws + r) % 7], small, maxLines = 1)
                drawText(m, topLeft = Offset(0f, head + r * (c + g) + (c - m.size.height) / 2f))
            }
            days.forEachIndexed { i, d ->
                val level = levels[i]
                val from = Offset(left + (i / 7) * (c + g), head + (i % 7) * (c + g))
                if (eink) {
                    if (level < -1) return@forEachIndexed
                    heatMark(level, from, Size(c, c), p.text, if (level < 0) .8.dp.toPx() else 0f, if (d.getInt(1) == 1) p.base else null)
                    if (i == chosen) inkFrame(from - Offset(g, g), Size(c + 2 * g, c + 2 * g), 1.4.dp.toPx(), p.text)
                    return@forEachIndexed
                }
                if (level < -1) {
                    // Days still to come show how long the year is.
                    if (today in 0..<i) drawRoundRect(p.border.copy(alpha = .2f), from, Size(c, c), round)
                    return@forEachIndexed
                }
                if (level < 0) drawRoundRect(p.border, from, Size(c, c), round, style = Stroke(1.dp.toPx()))
                else drawRoundRect(shades[level], from, Size(c, c), round)
                if (d.getInt(1) == 1) drawRoundRect(p.accent, from, Size(c, c), round, style = Stroke(1.2.dp.toPx()))
                if (i == chosen) drawRoundRect(p.text, from - Offset(g, g), Size(c + 2 * g, c + 2 * g), round, style = Stroke(1.6.dp.toPx()))
            }
        }
    }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), itemVerticalAlignment = Alignment.CenterVertically) {
        row.strings("scale").forEachIndexed { i, name ->
            HeatSwatch(i, shades[i], 10.dp, 2.dp)
            Text(name, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
    }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(days[chosen].getString(2), Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite })
        TextButton(::open) { Text("Open day") }
    }
}

/** Two fingers move between a year, a month and a day. One finger still scrolls. */
internal fun Modifier.pinch(zoom: (closer: Boolean) -> Unit) = pointerInput(Unit) {
    awaitEachGesture {
        var by = 1f
        var done = false
        do {
            val event = awaitPointerEvent(PointerEventPass.Initial)
            if (event.changes.count { it.pressed } > 1) {
                by *= event.calculateZoom()
                event.changes.forEach { it.consume() }
                if (!done && (by > 1.35f || by < .74f)) {
                    done = true
                    zoom(by > 1f)
                }
            }
        } while (event.changes.any { it.pressed })
    }
}

/** Paints what the shared core laid out, and nothing else. The saved file is this bitmap. */
internal fun paintCard(card: JSONObject, locale: Locale, cover: (String) -> File?): Bitmap {
    val image = createBitmap(card.getInt("w").coerceIn(1, 2400), card.getInt("h").coerceIn(1, 2400))
    val canvas = android.graphics.Canvas(image)
    canvas.drawColor(card.getString("back").toColorInt())
    val paint = TextPaint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    paint.textLocale = locale
    for (d in card.objects("draw")) {
        paint.color = d.getString("fill").toColorInt()
        val r = d.optJSONArray("rect")
        if (r != null) {
            val box = RectF(r.getInt(0).toFloat(), r.getInt(1).toFloat(), (r.getInt(0) + r.getInt(2)).toFloat(), (r.getInt(1) + r.getInt(3)).toFloat())
            val round = d.getInt("round").toFloat()
            paint.alpha = (d.getDouble("alpha") * 255).toInt().coerceIn(0, 255)
            canvas.drawRoundRect(box, round, round, paint)
            val art = d.optString("cover").takeIf(String::isNotEmpty)?.let(cover)?.takeIf(File::isFile)
                ?.let { decodeAtLeast(it, box.width().toInt(), box.height().toInt()) } ?: continue
            paint.alpha = 255
            val scale = maxOf(box.width() / art.width, box.height() / art.height)
            val (w, h) = art.width * scale to art.height * scale
            canvas.withClip(Path().apply { addRoundRect(box, round, round, Path.Direction.CW) }) {
                drawBitmap(art, null, RectF(box.centerX() - w / 2, box.centerY() - h / 2, box.centerX() + w / 2, box.centerY() + h / 2), paint)
            }
            art.recycle()
        } else {
            val size = d.getInt("size").toFloat()
            val width = d.getInt("w").toFloat()
            paint.alpha = 255
            paint.textSize = size
            paint.typeface = if (d.getBoolean("bold")) Typeface.DEFAULT_BOLD else Typeface.DEFAULT
            val text = TextUtils.ellipsize(d.getString("text"), paint, width, TextUtils.TruncateAt.END).toString()
            val x = d.getInt("x") + if (d.optBoolean("end")) width - paint.measureText(text) else 0f
            canvas.drawText(text, x, d.getInt("y") + size * .86f, paint)
        }
    }
    return image
}
private fun decodeAtLeast(file: File, w: Int, h: Int): Bitmap? {
    val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(file.path, o)
    var n = 1
    while (o.outWidth / (n * 2) >= w && o.outHeight / (n * 2) >= h) n *= 2
    return BitmapFactory.decodeFile(file.path, BitmapFactory.Options().apply { inSampleSize = n })
}

@Composable
internal fun RowImage(row: JSONObject, host: RowHost) {
    val card = row.getJSONObject("image")
    val shape = RoundedCornerShape(8.dp)
    val frame = Modifier.widthIn(max = 420.dp).fillMaxWidth().aspectRatio(card.getInt("w").toFloat() / card.getInt("h")).clip(shape)
        .border(1.dp, LocalYedu.current.border, shape)
    host.picture?.let { Image(it.asImageBitmap(), row.optString("label"), frame) } ?: Box(frame)
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        listOf("Save PNG…" to "picture_save", "Share…" to "picture_share").forEach { (label, action) ->
            AssistChip({ host.activate(JSONObject().put("action", action).put("name", row.optString("name"))) }, enabled = host.picture != null,
                label = { Text(label) })
        }
    }
}

/** Hands a copy of the picture to the app that the reader picks. IO only. */
internal fun sharePictureIntent(ctx: Context, picture: Bitmap, name: String): Intent {
    val dir = File(ctx.cacheDir, "shared-pictures").apply { mkdirs() }
    // An earlier copy may still be open in another app, but not for long.
    dir.listFiles()?.filter { it.lastModified() < System.currentTimeMillis() - 86_400_000L }?.forEach { it.delete() }
    val file = File(dir, name.replace(Regex("[\\\\/:*?\"<>|]"), "_"))
    file.outputStream().use { check(picture.compress(Bitmap.CompressFormat.PNG, 100, it)) { "The picture could not be written" } }
    val uri = FileProvider.getUriForFile(ctx, "${ctx.packageName}.updates", file)
    val send = Intent(Intent.ACTION_SEND).setType("image/png").putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    send.clipData = ClipData.newRawUri("", uri)
    return Intent.createChooser(send, null)
}

/** One quiet line about new achievements, said by the mascot when it is on. */
@Composable
internal fun AchievementNote(text: String, done: () -> Unit) {
    val ctx = LocalContext.current
    val spoken = remember(text) { mascotEnabled(ctx) && MascotPrefs.load(ctx).goalCheer }
    if (spoken) Popup(Alignment.BottomEnd) {
        Box(Modifier.semantics { liveRegion = LiveRegionMode.Polite }) { MascotGoalCheerOverlay(true, done, line = text) }
    } else LaunchedEffect(text) {
        Toast.makeText(ctx, text, Toast.LENGTH_LONG).show()
        done()
    }
}
