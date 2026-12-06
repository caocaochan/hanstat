package io.github.caocaochan.hanstat

import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

private val coverCache = object : LruCache<String, ImageBitmap>(12 * 1024 * 1024) {
    override fun sizeOf(key: String, value: ImageBitmap) = value.width * value.height * 4
}

internal enum class Glyph(val code: String) {
    Home("\ue2c2"), Books("\ue758"), Vocabulary("\ue0f8"), Settings("\ue270"),
    Back("\ue058"), Next("\ue13a"), Previous("\ue138"), Search("\ue30c"),
    Open("\ue0e6"), Add("\ue3d4"), Sync("\ue036"), Contents("\ue2f0"),
    Play("\ue3d0"), Pause("\ue39e"), Bookmark("\ue0e4"), Today("\ue10a"),
    Close("\ue4f6"), Copy("\ue1cc"), Check("\ue182"), Info("\ue2ce"),
    Import("\ue256"), More("\ue1fe"), Layout("\ue546"), Export("\ueaf0"),
}

private val Phosphor = FontFamily(Font(R.font.phosphor))
private val PhosphorFill = FontFamily(Font(R.font.phosphor_fill))

@Composable
internal fun Symbol(glyph: Glyph, color: Color, size: Int = 22, filled: Boolean = false) {
    Text(
        glyph.code,
        color = color,
        style = MaterialTheme.typography.bodyMedium.copy(
            fontFamily = if (filled) PhosphorFill else Phosphor,
            fontSize = size.sp,
            lineHeight = size.sp,
        ),
        modifier = Modifier.clearAndSetSemantics {},
    )
}

@Composable
internal fun GlyphButton(glyph: Glyph, description: String, enabled: Boolean = true, onClick: () -> Unit) {
    val p = LocalYedu.current
    IconButton(onClick, enabled = enabled, modifier = Modifier.semantics { contentDescription = description }) {
        Symbol(glyph, if (enabled) p.text else p.muted.copy(alpha = 0.45f))
    }
}

@Composable
internal fun SectionHeading(title: String, action: String? = null, onAction: () -> Unit = {}) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(
            title,
            Modifier.weight(1f).semantics { heading() },
            style = MaterialTheme.typography.titleLarge,
        )
        if (action != null) TextButton(onClick = onAction) { Text(action) }
    }
}

@Composable
internal fun Cover(book: LibraryBook, modifier: Modifier = Modifier) {
    val image = when (book.coverName) {
        "cover_mist" -> R.drawable.cover_mist
        "cover_garden" -> R.drawable.cover_garden
        "cover_sea" -> R.drawable.cover_sea
        else -> null
    }
    val coverFile = book.imported?.coverFile
    val cover by produceState<Pair<String, ImageBitmap>?>(null, coverFile) {
        value = coverFile?.let { file ->
            withContext(Dispatchers.IO) {
                val path = file.path
                val bitmap = coverCache.get(path) ?: BitmapFactory.decodeFile(path)?.asImageBitmap()?.also {
                    coverCache.put(path, it)
                }
                bitmap?.let { path to it }
            }
        }
    }
    val art = cover?.takeIf { it.first == coverFile?.path }?.second
    Box(modifier.aspectRatio(2f / 3f).clip(RoundedCornerShape(8.dp)).background(book.coverTint)) {
        if (art != null) {
            Image(art, null, Modifier.matchParentSize(), contentScale = ContentScale.Crop)
        } else if (image != null) {
            Image(painterResource(image), null, Modifier.matchParentSize(), contentScale = ContentScale.Crop)
        }
        Box(
            Modifier.matchParentSize().background(
                Brush.verticalGradient(listOf(Color(0x9E11111B), Color.Transparent, Color(0x4411111B)), endY = 260f),
            ),
        )
        if (art == null) Text(
            book.title,
            Modifier.align(Alignment.TopCenter).padding(horizontal = 8.dp, vertical = 13.dp),
            color = Color(0xFFF9E2AF),
            fontFamily = FontFamily.Serif,
            fontSize = 17.sp,
            lineHeight = 19.sp,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        Box(Modifier.matchParentSize().border(1.dp, Color.White.copy(alpha = 0.13f), RoundedCornerShape(8.dp)))
    }
}

@Composable
internal fun ProgressLine(value: Float, color: Color, modifier: Modifier = Modifier) {
    val p = LocalYedu.current
    val progress = value.coerceIn(0f, 1f)
    Box(modifier.height(4.dp).clip(CircleShape).background(p.border).semantics {
        progressBarRangeInfo = ProgressBarRangeInfo(progress, 0f..1f)
    }) {
        Box(Modifier.fillMaxWidth(progress).height(4.dp).background(color, CircleShape))
    }
}

@Composable
internal fun ActionRow(title: String, detail: String? = null, glyph: Glyph? = null, onClick: () -> Unit) {
    val p = LocalYedu.current
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 13.dp),
        horizontalArrangement = Arrangement.spacedBy(14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (glyph != null) Symbol(glyph, p.accent, 21)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(title, style = MaterialTheme.typography.titleSmall)
            if (detail != null) Text(detail, color = p.muted, style = MaterialTheme.typography.bodySmall)
        }
        Symbol(Glyph.Next, p.muted, 17)
    }
}

@Composable
internal fun OperationStatus(message: String, failed: Boolean) {
    val p = LocalYedu.current
    Text(message, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = if (failed) p.red else p.tealText)
}

@Composable
internal fun Metric(value: String, label: String, modifier: Modifier = Modifier, accent: Color = LocalYedu.current.text) {
    val p = LocalYedu.current
    Column(modifier, verticalArrangement = Arrangement.spacedBy(3.dp)) {
        Text(value, color = accent, style = MaterialTheme.typography.titleLarge)
        Text(label, color = p.muted, style = MaterialTheme.typography.bodySmall)
    }
}

@Composable
internal fun BrandedTitle() {
    val p = LocalYedu.current
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(35.dp).clip(RoundedCornerShape(11.dp)).background(p.accent.copy(alpha = 0.15f)), contentAlignment = Alignment.Center) {
            Symbol(Glyph.Open, p.accent, 20)
        }
        Spacer(Modifier.width(10.dp))
        Text("夜读", style = MaterialTheme.typography.titleLarge, modifier = Modifier.semantics { heading() })
    }
}
