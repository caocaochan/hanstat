package io.github.caocaochan.hanstat

import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BinaryBitmap
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

@Composable
internal fun PairingCamera(onCode: (String) -> Unit, onError: (String) -> Unit) {
    val context = LocalContext.current
    val lifecycle = LocalLifecycleOwner.current
    val preview = remember(context) { PreviewView(context).also { it.implementationMode = PreviewView.ImplementationMode.COMPATIBLE } }
    val codeHandler by rememberUpdatedState(onCode)
    val errorHandler by rememberUpdatedState(onError)
    AndroidView(factory = { preview }, modifier = Modifier.fillMaxWidth().height(270.dp))
    DisposableEffect(context, lifecycle, preview) {
        val executor = Executors.newSingleThreadExecutor()
        val main = ContextCompat.getMainExecutor(context)
        val camera = ProcessCameraProvider.getInstance(context)
        val once = AtomicBoolean(false)
        val cameraPreview = Preview.Builder().build()
        val analyzer = ImageAnalysis.Builder().setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST).build()
        val reader = QRCodeReader()
        var bound: ProcessCameraProvider? = null
        var disposed = false
        cameraPreview.surfaceProvider = preview.surfaceProvider
        analyzer.setAnalyzer(executor) { image ->
            try {
                if (!once.get()) {
                    val code = decode(image, reader)
                    if (code != null && once.compareAndSet(false, true)) main.execute {
                        if (!disposed) codeHandler(code)
                    }
                }
            } finally {
                image.close()
            }
        }
        camera.addListener({
            if (!disposed) {
                try {
                    val provider = camera.get()
                    provider.bindToLifecycle(lifecycle, CameraSelector.DEFAULT_BACK_CAMERA, cameraPreview, analyzer)
                    bound = provider
                } catch (_: Exception) {
                    errorHandler("The camera could not open. Enter the pairing code instead.")
                }
            }
        }, main)
        onDispose {
            disposed = true
            analyzer.clearAnalyzer()
            bound?.unbind(cameraPreview, analyzer)
            executor.shutdown()
        }
    }
}

private fun decode(image: ImageProxy, reader: QRCodeReader): String? {
    val plane = image.planes.firstOrNull() ?: return null
    val crop = image.cropRect
    val width = crop.width()
    val height = crop.height()
    if (width <= 0 || height <= 0 || width.toLong() * height > 4_000_000) return null
    val buffer = plane.buffer
    val start = buffer.position()
    val last = start + (crop.bottom - 1).toLong() * plane.rowStride + (crop.right - 1).toLong() * plane.pixelStride
    if (last >= buffer.limit()) return null
    val luminance = ByteArray(width * height)
    for (row in 0 until height) {
        val rowStart = start + (crop.top + row) * plane.rowStride + crop.left * plane.pixelStride
        if (plane.pixelStride == 1) {
            buffer.position(rowStart)
            buffer.get(luminance, row * width, width)
        } else {
            for (col in 0 until width) luminance[row * width + col] = buffer.get(rowStart + col * plane.pixelStride)
        }
    }
    val source = PlanarYUVLuminanceSource(luminance, width, height, 0, 0, width, height, false)
    return try {
        reader.decode(BinaryBitmap(HybridBinarizer(source))).text
    } catch (_: ReaderException) {
        null
    }
}
