package dev.relay.mesh.ui.screens.add

import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import com.google.mlkit.vision.barcode.BarcodeScannerOptions
import com.google.mlkit.vision.barcode.BarcodeScanning
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.common.InputImage
import dev.relay.mesh.ui.theme.LocalRelayColors
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

@Composable
internal fun ScanFrame() {
    val colors = LocalRelayColors.current
    Box(Modifier.size(224.dp), contentAlignment = Alignment.Center) {
        Canvas(Modifier.fillMaxSize()) {
            val stroke = 3.5.dp.toPx()
            val r = 22.dp.toPx()
            val w = size.width
            val h = size.height
            // top-left
            drawLine(Color.White, Offset(0f, r), Offset(0f, 0f), cap = StrokeCap.Round, strokeWidth = stroke)
            drawLine(Color.White, Offset(0f, 0f), Offset(r, 0f), cap = StrokeCap.Round, strokeWidth = stroke)
            // top-right
            drawLine(Color.White, Offset(w - r, 0f), Offset(w, 0f), cap = StrokeCap.Round, strokeWidth = stroke)
            drawLine(Color.White, Offset(w, 0f), Offset(w, r), cap = StrokeCap.Round, strokeWidth = stroke)
            // bottom-left
            drawLine(Color.White, Offset(0f, h - r), Offset(0f, h), cap = StrokeCap.Round, strokeWidth = stroke)
            drawLine(Color.White, Offset(0f, h), Offset(r, h), cap = StrokeCap.Round, strokeWidth = stroke)
            // bottom-right
            drawLine(Color.White, Offset(w - r, h), Offset(w, h), cap = StrokeCap.Round, strokeWidth = stroke)
            drawLine(Color.White, Offset(w, h), Offset(w, h - r), cap = StrokeCap.Round, strokeWidth = stroke)
        }
        val infinite = rememberInfiniteTransition(label = "laser")
        val progress by infinite.animateFloat(
            initialValue = 0f,
            targetValue = 1f,
            animationSpec = infiniteRepeatable(
                tween(2200),
                RepeatMode.Reverse,
            ),
            label = "laser-y",
        )
        Canvas(Modifier.fillMaxSize().padding(2.dp)) {
            val y = 18.dp.toPx() + progress * (size.height - 36.dp.toPx())
            drawLine(
                brush = Brush.horizontalGradient(listOf(Color.Transparent, colors.accent, Color.Transparent)),
                start = Offset(12.dp.toPx(), y),
                end = Offset(size.width - 12.dp.toPx(), y),
                strokeWidth = 2.dp.toPx(),
            )
        }
    }
}

@Composable
internal fun CameraQrPreview(onPayload: (String) -> Unit) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val currentOnPayload by rememberUpdatedState(onPayload)
    val found = remember { AtomicBoolean(false) }
    val scanner = remember {
        BarcodeScanning.getClient(
            BarcodeScannerOptions.Builder().setBarcodeFormats(Barcode.FORMAT_QR_CODE).build(),
        )
    }
    val executor = remember { Executors.newSingleThreadExecutor() }
    val previewView = remember {
        PreviewView(context).apply {
            scaleType = PreviewView.ScaleType.FILL_CENTER
            implementationMode = PreviewView.ImplementationMode.COMPATIBLE
        }
    }

    DisposableEffect(Unit) {
        val future = ProcessCameraProvider.getInstance(context)
        val listener = Runnable {
            runCatching {
                val provider = future.get()
                val preview = Preview.Builder().build().also { it.setSurfaceProvider(previewView.surfaceProvider) }
                val analysis = ImageAnalysis.Builder()
                    .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                    .build()
                analysis.setAnalyzer(executor) { image ->
                    val media = image.image
                    if (media == null) { image.close(); return@setAnalyzer }
                    val input = InputImage.fromMediaImage(media, image.imageInfo.rotationDegrees)
                    scanner.process(input)
                        .addOnSuccessListener { barcodes ->
                            val raw = barcodes.firstOrNull { !it.rawValue.isNullOrBlank() }?.rawValue
                            if (raw != null && found.compareAndSet(false, true)) currentOnPayload(raw)
                        }
                        .addOnCompleteListener { image.close() }
                }
                provider.unbindAll()
                provider.bindToLifecycle(lifecycleOwner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis)
            }
        }
        future.addListener(listener, ContextCompat.getMainExecutor(context))
        onDispose {
            runCatching { ProcessCameraProvider.getInstance(context).get().unbindAll() }
            executor.shutdown()
            scanner.close()
        }
    }
    AndroidView(factory = { previewView }, modifier = Modifier.fillMaxSize())
}
