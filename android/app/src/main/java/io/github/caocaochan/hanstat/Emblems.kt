package io.github.caocaochan.hanstat

import android.content.Context
import android.content.res.AssetManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Shader
import android.util.LruCache
import android.util.Xml
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import androidx.core.content.edit
import androidx.core.graphics.PathParser
import androidx.core.graphics.createBitmap
import androidx.core.graphics.toColorInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import org.xmlpull.v1.XmlPullParser

/** The look of the achievement emblems. Every style draws the same tiers. */
internal enum class EmblemStyle(val label: String, val folder: String) {
    MoonGates("Moon Gates", "moon-gates"), StarAtlas("Star Atlas", "star-atlas"), NightLibrary("Night Library", "night-library")
}
internal object Emblems {
    private const val KEY = "emblem_style"
    var style by mutableStateOf<EmblemStyle?>(null)
        private set
    /** Another page asked to choose a style. */
    var asked by mutableStateOf(false)
    fun load(ctx: Context): EmblemStyle = style ?: (EmblemStyle.entries.firstOrNull { it.name == ctx.getSharedPreferences("progress", 0).getString(KEY, null) } ?: EmblemStyle.MoonGates).also { style = it }
    fun choose(ctx: Context, to: EmblemStyle) { style = to; ctx.getSharedPreferences("progress", 0).edit { putString(KEY, to.name) } }

    private val drawn = object : LruCache<String, ImageBitmap>(if (BuildConfig.EREADER_BUILD) 6 * 1024 * 1024 else 12 * 1024 * 1024) {
        override fun sizeOf(key: String, value: ImageBitmap) = value.width * value.height * 4
    }
    fun trimMemory() {
        drawn.evictAll()
    }
    private fun key(style: EmblemStyle, name: String, px: Int) = "${style.folder}/$name@$px"
    fun ready(style: EmblemStyle, name: String, px: Int): ImageBitmap? = drawn.get(key(style, name, px))

    /** The emblem of one tier, or none for a tier this version does not know. */
    fun draw(assets: AssetManager, style: EmblemStyle, name: String, px: Int): ImageBitmap? = ready(style, name, px) ?: runCatching {
        paintEmblem(assets.open("achievements/${style.folder}/$name.svg").use { it.readBytes().decodeToString() }, px).asImageBitmap()
    }.getOrNull()?.also { drawn.put(key(style, name, px), it) }
}

/**
 * Paints one of our emblem drawings. They use a small part of SVG: groups with
 * translate, scale and rotate, paths, ellipses and gradients from top to bottom.
 */
internal fun paintEmblem(svg: String, px: Int): Bitmap {
    val out = createBitmap(px, px)
    val canvas = Canvas(out)
    canvas.scale(px / 512f, px / 512f)
    val fills = mutableMapOf<String, Pair<FloatArray, IntArray>>()
    val from = Xml.newPullParser().apply { setFeature(XmlPullParser.FEATURE_PROCESS_NAMESPACES, false); setInput(svg.reader()) }
    var gradient = ""
    val stops = mutableListOf<Pair<Float, Int>>()
    fun of(name: String): String? = from.getAttributeValue(null, name)
    fun shape(path: Path) {
        val move = of("transform")?.let(::placed)
        if (move != null) { canvas.save(); canvas.concat(move) }
        val alpha = of("opacity")?.toFloat() ?: 1f
        if (of("fill-rule") == "evenodd") path.fillType = Path.FillType.EVEN_ODD
        val box = RectF().also { @Suppress("DEPRECATION") path.computeBounds(it, true) }
        fun paint(what: String) = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            val (at, colors) = fills[what.removePrefix("url(#").removeSuffix(")")].takeIf { what.startsWith("url(") } ?: (null to null)
            if (at != null && colors != null) shader = LinearGradient(0f, box.top, 0f, maxOf(box.bottom, box.top + .01f), colors, at, Shader.TileMode.CLAMP)
            else color = what.toColorInt()
            if (alpha < 1f) this.alpha = (alpha * 255).toInt()
        }
        (of("fill") ?: "#000000").takeIf { it != "none" }?.let { canvas.drawPath(path, paint(it)) }
        of("stroke")?.takeIf { it != "none" }?.let {
            canvas.drawPath(path, paint(it).apply {
                style = Paint.Style.STROKE; strokeWidth = of("stroke-width")?.toFloat() ?: 1f
                if (of("stroke-linecap") == "round") strokeCap = Paint.Cap.ROUND
                if (of("stroke-linejoin") == "round") strokeJoin = Paint.Join.ROUND
            })
        }
        if (move != null) canvas.restore()
    }
    while (from.next() != XmlPullParser.END_DOCUMENT) when (from.eventType) {
        XmlPullParser.START_TAG -> when (from.name) {
            "linearGradient" -> { gradient = of("id").orEmpty(); stops.clear() }
            "stop" -> stops += (of("offset")?.toFloat() ?: 0f) to of("stop-color")!!.toColorInt()
            "g" -> { canvas.save(); of("transform")?.let { canvas.concat(placed(it)) } }
            "path" -> shape(PathParser.createPathFromPathData(of("d")!!))
            "ellipse" -> { val x = of("cx")?.toFloat() ?: 0f; val y = of("cy")?.toFloat() ?: 0f; val a = of("rx")!!.toFloat(); val b = of("ry")!!.toFloat()
                shape(Path().apply { addOval(RectF(x - a, y - b, x + a, y + b), Path.Direction.CW) }) }
        }
        XmlPullParser.END_TAG -> when (from.name) {
            "linearGradient" -> fills[gradient] = FloatArray(stops.size) { stops[it].first } to IntArray(stops.size) { stops[it].second }
            "g" -> canvas.restore()
        }
    }
    return out
}
private val step = Regex("(translate|scale|rotate)\\(([^)]*)\\)")
private fun placed(text: String) = Matrix().apply {
    step.findAll(text).forEach { m ->
        val n = m.groupValues[2].trim().split(' ', ',').filter(String::isNotEmpty).map(String::toFloat)
        when (m.groupValues[1]) {
            "translate" -> preTranslate(n[0], n.getOrElse(1) { 0f })
            "scale" -> preScale(n[0], n.getOrElse(1) { n[0] })
            else -> preRotate(n[0])
        }
    }
}

/** An emblem in the chosen style. A tier unknown here shows a medal. */
@Composable
internal fun Emblem(name: String, wide: Dp, v: JSONObject? = null, style: EmblemStyle? = null) {
    val ctx = LocalContext.current
    val chosen = style ?: Emblems.style ?: Emblems.load(ctx)
    val px = with(LocalDensity.current) { wide.roundToPx() }
    val art by produceState(Emblems.ready(chosen, name, px), chosen, name, px) { value = withContext(Dispatchers.Default) { Emblems.draw(ctx.assets, chosen, name, px) } }
    Box(Modifier.size(wide)) {
        art?.let { Image(it, null, Modifier.size(wide), alpha = if (v?.opt("earned") == false) .4f else 1f,
            colorFilter = if (LocalEInkSettings.current.grayscaleImages) EInkComposeGrayscaleFilter else null) }
    }
}

/** The three styles with a few of their emblems. */
@Composable
internal fun EmblemPicker(modifier: Modifier = Modifier) {
    val p = LocalYedu.current
    val ctx = LocalContext.current
    val now = Emblems.style ?: Emblems.load(ctx)
    Column(modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Say("Achievement emblems", 20f, p.text, weight = FontWeight.SemiBold)
        Say("The style changes only the drawings. Every achievement stays as it is.", 14f, p.muted)
        EmblemStyle.entries.forEach { style ->
            val on = style == now
            val shape = RoundedCornerShape(12.dp)
            Column(Modifier.fillMaxWidth().clip(shape).background(if (on) mix(p.accent, p.base, .1f) else p.mantle).border(if (on) 2.dp else 1.dp, if (on) p.accent else p.border, shape)
                .selectable(on, role = Role.RadioButton) { Emblems.choose(ctx, style) }.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Say(style.label, 15f, if (on) p.accentText else p.text, weight = FontWeight.Medium)
                Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) { listOf("first-1", "books-3", "hours-4", "flow-3").forEach { Emblem(it, 68.dp, style = style) } }
            }
        }
    }
}
