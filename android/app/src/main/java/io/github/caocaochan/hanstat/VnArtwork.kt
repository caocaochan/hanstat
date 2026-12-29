package io.github.caocaochan.hanstat

import android.content.Context
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import java.io.File
import java.security.MessageDigest
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal enum class VnStyle(val label: String) {
    Wisteria("Wisteria"), Afterglow("Afterglow"), MoonGate("Moon Gate"),
}

internal val vnScenes: Map<String, String> by lazy {
    io.github.caocaochan.hanstat.readerbridge.vnBuiltinScenes()
        .associateTo(LinkedHashMap()) { it.id to it.label }
}
private fun Context.artFolder() = File(filesDir, "vn-backgrounds")

private fun decodeScene(source: ImageDecoder.Source, maxSide: Int): Bitmap =
    ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
        val w = info.size.width
        val h = info.size.height
        require(w > 0 && h > 0 && io.github.caocaochan.hanstat.readerbridge.vnValidImageDimensions(w.toUInt(), h.toUInt())) {
            "Image exceeds 48 MP or 16384 pixels per side."
        }
        decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        val scale = maxSide.toFloat() / maxOf(w, h)
        if (scale < 1f) decoder.setTargetSize((w * scale).toInt().coerceAtLeast(1), (h * scale).toInt().coerceAtLeast(1))
    }

internal fun importVnScene(context: Context, uri: Uri): String {
    val temp = File.createTempFile("vn-", ".image", context.cacheDir)
    try {
        val hash = MessageDigest.getInstance("SHA-256")
        requireNotNull(context.contentResolver.openInputStream(uri)).use { input ->
            temp.outputStream().use { out ->
                val buf = ByteArray(65536)
                var total = 0
                while (true) {
                    val n = input.read(buf)
                    if (n < 0) break
                    total += n
                    require(total <= 48 * 1024 * 1024) { "Image exceeds 48 MiB." }
                    hash.update(buf, 0, n)
                    out.write(buf, 0, n)
                }
            }
        }
        val id = "local-" + hash.digest().take(16).joinToString("") { "%02x".format(it) }
        val image = decodeScene(ImageDecoder.createSource(temp), 2560)
        val folder = context.artFolder().apply { mkdirs() }
        val copy = File.createTempFile("vn-", ".tmp", folder)
        try {
            copy.outputStream().use { check(image.compress(Bitmap.CompressFormat.JPEG, 94, it)) }
            check(copy.renameTo(File(folder, "$id.jpg")))
            SyncFiles(context).noteAdded("vn_bg", "$id.jpg")
        } finally {
            image.recycle()
            copy.delete()
        }
        return id
    } finally {
        temp.delete()
    }
}

private val vnArtCache = android.util.LruCache<Pair<String, Int>, Bitmap>(3)

internal fun trimVnArtworkCache() {
    vnArtCache.evictAll()
}

@Composable
internal fun rememberVnArt(id: String, maxSide: Int = if (BuildConfig.EREADER_BUILD) 1024 else 1600): Bitmap? {
    val context = LocalContext.current
    val dm = context.resources.displayMetrics
    val cappedSide = minOf(maxSide, maxOf(dm.widthPixels, dm.heightPixels).coerceAtLeast(1024))
    val cacheKey = id to cappedSide
    val cached = remember(cacheKey) { vnArtCache.get(cacheKey)?.takeUnless { it.isRecycled } }
    return key(id, cappedSide) {
        produceState<Bitmap?>(cached) {
            if (value != null) return@produceState
            value = withContext(Dispatchers.IO) {
                vnArtCache.get(cacheKey)?.takeUnless { it.isRecycled }?.let { return@withContext it }
                val source = when {
                    id in vnScenes -> ImageDecoder.createSource(context.assets, "vn/$id.webp")
                    io.github.caocaochan.hanstat.readerbridge.vnIsValidLocalSceneId(id) -> ImageDecoder.createSource(File(context.artFolder(), "$id.jpg"))
                    else -> return@withContext null
                }
                try {
                    decodeScene(source, cappedSide).also { vnArtCache.put(cacheKey, it) }
                } catch (_: java.io.IOException) {
                    null
                }
            }
        }.value
    }
}

@Composable
internal fun VnArtworkPicker(settings: VnSettings, onChange: (VnSettings) -> Unit) {
    val palette = LocalYedu.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val latest by rememberUpdatedState(settings)
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var imports by remember { mutableStateOf(emptyList<String>()) }
    LaunchedEffect(busy) {
        if (!busy) imports = withContext(Dispatchers.IO) {
            context.artFolder().listFiles().orEmpty().filter { it.extension == "jpg" && io.github.caocaochan.hanstat.readerbridge.vnIsValidLocalSceneId(it.nameWithoutExtension) }
                .map { it.nameWithoutExtension }.sorted()
        }
    }
    var confirmDelete by remember { mutableStateOf<Pair<String, String>?>(null) }
    confirmDelete?.let { (id, label) ->
        val synced by produceState<Boolean?>(null, id) {
            value = withContext(Dispatchers.IO) { SyncFiles(context).isSynced("vn_bg") }
        }
        synced?.let {
            DeleteSyncedFileDialog(
                title = "Delete $label?",
                question = "Books that use this image go back to the first background.",
                synced = it,
                onDismiss = { confirmDelete = null },
                onConfirm = { everywhere ->
                    confirmDelete = null
                    scope.launch {
                        withContext(Dispatchers.IO) {
                            if (File(context.artFolder(), "$id.jpg").delete()) {
                                SyncFiles(context).noteDeleted("vn_bg", "$id.jpg", everywhere)
                            }
                        }
                        imports = imports - id
                        if (latest.background == id) onChange(latest.copy(background = VnSettings().background))
                    }
                },
            )
        }
    }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) scope.launch {
            busy = true
            error = null
            try {
                val id = withContext(Dispatchers.IO) { importVnScene(context, uri) }
                onChange(latest.copy(background = id))
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                error = if (e is IllegalArgumentException) e.message else "Could not read this image."
            } finally { busy = false }
        }
    }
    Text("Text style", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.labelLarge, color = palette.muted)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        VnStyle.entries.forEach { choice ->
            FilterChip(settings.style == choice, { onChange(settings.copy(style = choice)) }, { Text(choice.label) })
        }
    }
    if (settings.style == VnStyle.MoonGate && settings.backgroundId !in setOf("page", "desk", "bar")) {
        Text("Drag the image inside the circle to frame it.", color = palette.muted,
            style = MaterialTheme.typography.bodySmall)
    }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
        Text("Background for this book", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.labelLarge, color = palette.muted)
        TextButton({ picker.launch(arrayOf("image/*")) }, enabled = !busy) {
            Text(if (busy) "Importing…" else "Import image…")
        }
    }
    error?.let { Text(it, color = palette.red) }
    FilterChip(settings.backgroundId == "chapter", { onChange(settings.copy(background = "chapter")) },
        { Text("Use chapter illustrations") })
    Text(if (BuildConfig.EREADER_BUILD) "Shows illustrations as you reach them." else "Shows Moonlight until the first illustration.",
        color = palette.muted, style = MaterialTheme.typography.bodySmall)
    Text("Solid background · Reader theme", modifier = Modifier.padding(top = 10.dp), style = MaterialTheme.typography.labelLarge, color = palette.muted)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        for ((id, label, color) in listOf(
            Triple("page", "Paper", palette.base),
            Triple("desk", "Margins", palette.crust),
            Triple("bar", "Toolbar", palette.surface),
        ).take(if (BuildConfig.EREADER_BUILD) 1 else 3)) { // There all three are white.
            FilterChip(settings.backgroundId == id, { onChange(settings.copy(background = id)) },
                label = { Text(label) },
                leadingIcon = {
                    Box(Modifier.size(16.dp).background(color, CircleShape).border(1.dp, palette.muted, CircleShape))
                })
        }
    }
    Text("Background images", modifier = Modifier.semantics { heading() }, style = MaterialTheme.typography.labelLarge, color = palette.muted)
    val choices = vnScenes.toList() + imports.mapIndexed { i, id -> id to "Import ${i + 1}" }
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        for (row in choices.chunked(3)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(7.dp)) {
                for ((id, label) in row) {
                    val selected = settings.backgroundId == id
                    val shape = RoundedCornerShape(10.dp)
                    Column(Modifier.weight(1f).clip(shape).background(palette.crust)
                        .border(if (selected) 2.dp else 1.dp, if (selected) palette.accent else palette.border, shape)
                        .clickable { onChange(settings.copy(background = id)) }.padding(3.dp),
                        horizontalAlignment = Alignment.CenterHorizontally) {
                        val art = rememberVnArt(id, 300)
                        Box(Modifier.fillMaxWidth().aspectRatio(1.8f).clip(RoundedCornerShape(7.dp))) {
                            if (art != null) Image(art.asImageBitmap(), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                        }
                        Text(label, color = if (selected) palette.accentText else palette.text,
                            style = MaterialTheme.typography.labelMedium, modifier = Modifier.padding(vertical = 3.dp))
                        if (id in imports) GlyphButton(Glyph.Delete, "Delete $label", onClick = { confirmDelete = id to label })
                    }
                }
                repeat(3 - row.size) { Spacer(Modifier.weight(1f)) }
            }
        }
    }
}
