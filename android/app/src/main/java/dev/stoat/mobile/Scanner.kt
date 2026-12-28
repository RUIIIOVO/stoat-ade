package dev.stoat.mobile

import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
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
internal fun Scanner(close: () -> Unit, scanned: (String) -> Unit) {
    val context = LocalContext.current
    val lifecycle = LocalLifecycleOwner.current
    val view = remember(context) { PreviewView(context) }
    val submit by rememberUpdatedState(scanned)
    var failed by remember { mutableStateOf(false) }
    var foreign by remember { mutableStateOf(false) }
    TopBar(t("扫描配对码", "Scan pairing code"), close)
    Box(Modifier.fillMaxSize().background(Color.Black), contentAlignment = Alignment.Center) {
        AndroidView(factory = { view }, modifier = Modifier.fillMaxSize())
        if (!failed) {
            Box(
                Modifier.fillMaxWidth(.76f)
                    .aspectRatio(1f)
                    .border(2.dp, Color.White, RoundedCornerShape(20.dp))
            )
        }
        Text(
            when {
                failed ->
                    t("相机不可用。请返回并输入配对码。", "Camera unavailable. Go back and enter a pairing code.")
                foreign -> t("请扫描 Stoat 的配对码。", "Scan a Stoat pairing code.")
                else -> t("将电脑上的二维码放入方框内。", "Place the QR code inside the frame.")
            },
            Modifier.align(Alignment.BottomCenter)
                .padding(Spacing.sectionGap)
                .background(Color.Black.copy(.7f), RoundedCornerShape(10.dp))
                .padding(Spacing.itemGap),
            color = Color.White,
            fontSize = 14.sp,
        )
    }
    DisposableEffect(lifecycle, view) {
        val running = AtomicBoolean(true)
        val worker = Executors.newSingleThreadExecutor()
        val main = ContextCompat.getMainExecutor(context)
        val camera = ProcessCameraProvider.getInstance(context)
        var provider: ProcessCameraProvider? = null
        val preview = Preview.Builder().build().also { it.surfaceProvider = view.surfaceProvider }
        val analysis =
            ImageAnalysis.Builder()
                .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                .build()
        val decoder = Decoder()
        analysis.setAnalyzer(worker) { frame ->
            try {
                if (running.get()) {
                    val result = decoder.decode(frame)
                    if (result != null)
                        main.execute {
                            if (!result.startsWith("stoat://pair/v1/")) foreign = true
                            else if (running.compareAndSet(true, false)) submit(result)
                        }
                }
            } finally {
                frame.close()
            }
        }
        camera.addListener(
            {
                if (running.get()) {
                    try {
                        val ready = camera.get()
                        provider = ready
                        val selector =
                            if (ready.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA))
                                CameraSelector.DEFAULT_BACK_CAMERA
                            else CameraSelector.DEFAULT_FRONT_CAMERA
                        ready.bindToLifecycle(lifecycle, selector, preview, analysis)
                    } catch (_: Exception) {
                        failed = true
                    }
                }
            },
            main,
        )
        onDispose {
            running.set(false)
            analysis.clearAnalyzer()
            provider?.unbind(analysis, preview)
            worker.shutdown()
        }
    }
}

private class Decoder {
    private val reader = QRCodeReader()
    private var pixels = ByteArray(0)

    fun decode(image: ImageProxy): String? {
        val y = image.planes.firstOrNull() ?: return null
        val width = image.width
        val height = image.height
        if (pixels.size < width * height) pixels = ByteArray(width * height)
        val buffer = y.buffer.duplicate()
        val base = buffer.position()
        for (row in 0 until height) {
            val start = base + row * y.rowStride
            if (start + (width - 1) * y.pixelStride >= buffer.limit()) return null
            if (y.pixelStride == 1) {
                buffer.position(start)
                buffer.get(pixels, row * width, width)
            } else {
                for (x in 0 until width) pixels[row * width + x] =
                    buffer.get(start + x * y.pixelStride)
            }
        }
        val source = PlanarYUVLuminanceSource(pixels, width, height, 0, 0, width, height, false)
        return try {
            reader.decode(BinaryBitmap(HybridBinarizer(source))).text
        } catch (_: ReaderException) {
            null
        } finally {
            reader.reset()
        }
    }
}

internal suspend fun decodeImage(context: android.content.Context, uri: android.net.Uri): String? =
    kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
        try {
            val resolver = context.contentResolver
            val options =
                android.graphics.BitmapFactory.Options().apply { inJustDecodeBounds = true }
            resolver.openInputStream(uri)?.use {
                android.graphics.BitmapFactory.decodeStream(it, null, options)
            }
            if (options.outWidth <= 0 || options.outHeight <= 0) return@withContext null
            while (
                maxOf(options.outWidth, options.outHeight) / options.inSampleSize.coerceAtLeast(1) >
                    2048
            ) {
                options.inSampleSize = options.inSampleSize.coerceAtLeast(1) * 2
            }
            options.inJustDecodeBounds = false
            val bitmap =
                resolver.openInputStream(uri)?.use {
                    android.graphics.BitmapFactory.decodeStream(it, null, options)
                } ?: return@withContext null
            val width = bitmap.width
            val height = bitmap.height
            val pixels = IntArray(width * height)
            bitmap.getPixels(pixels, 0, width, 0, 0, width, height)
            bitmap.recycle()
            val image = com.google.zxing.RGBLuminanceSource(width, height, pixels)
            QRCodeReader().decode(BinaryBitmap(HybridBinarizer(image))).text
        } catch (_: ReaderException) {
            null
        } catch (_: java.io.IOException) {
            null
        } catch (_: SecurityException) {
            null
        } catch (_: IllegalArgumentException) {
            null
        }
    }
