package io.github.caocaochan.hanstat

import android.content.ContentResolver
import android.graphics.Bitmap
import android.graphics.Canvas
import android.net.Uri
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.text.TextUtils
import androidx.core.graphics.withTranslation
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.IOException

internal suspend fun writePng(resolver: ContentResolver, uri: Uri, bitmap: Bitmap) =
    withContext(Dispatchers.IO) {
        val output = resolver.openOutputStream(uri, "wt") ?: throw IOException("File unavailable")
        output.use {
            if (!bitmap.compress(Bitmap.CompressFormat.PNG, 100, it)) throw IOException("PNG write failed")
        }
    }

internal fun drawImageLabel(canvas: Canvas, text: String, paint: TextPaint, x: Int, y: Int, width: Int) {
    val layout = StaticLayout.Builder.obtain(text, 0, text.length, TextPaint(paint), width)
        .setAlignment(Layout.Alignment.ALIGN_NORMAL)
        .setMaxLines(1)
        .setEllipsize(TextUtils.TruncateAt.END)
        .build()
    canvas.withTranslation(x.toFloat(), y.toFloat()) { layout.draw(this) }
}
