package dev.relay.mesh.ui.screens.add

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.spring
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.ContentPaste
import androidx.compose.material.icons.rounded.Keyboard
import androidx.compose.material.icons.rounded.QrCodeScanner
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import com.google.mlkit.vision.barcode.BarcodeScannerOptions
import com.google.mlkit.vision.barcode.BarcodeScanning
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.common.InputImage
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.core.QrContactStatus
import dev.relay.mesh.core.QrInspection
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.util.Haptics
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

@Composable
fun AddContactScreen(
    onClose: () -> Unit,
    onContactAdded: (String) -> Unit,
) {
    val context = LocalContext.current
    val view = LocalView.current
    val colors = LocalRelayColors.current
    val scope = rememberCoroutineScope()
    var mode by remember { mutableIntStateOf(0) } // 0 camera, 1 manual
    var received by remember { mutableStateOf(false) }
    var manualError by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var pendingKeyChange by remember { mutableStateOf<Pair<String, QrInspection>?>(null) }
    var cameraGranted by remember {
        mutableStateOf(
            ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED,
        )
    }
    val cameraPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        cameraGranted = it
    }

    fun accept(payload: String) {
        if (received || busy) return
        val trimmed = payload.trim()
        if (trimmed.isEmpty()) return
        busy = true
        manualError = null
        scope.launch {
            if (trimmed.startsWith("relay://group", ignoreCase = true)) {
                val result = withContext(Dispatchers.IO) {
                    runCatching { RelayRuntime.repository.joinGroupFromQr(trimmed).groupId }
                }
                result
                    .onSuccess { chatId ->
                        received = true
                        Haptics.heavy(view)
                        onContactAdded(chatId)
                    }
                    .onFailure { manualError = it.message ?: "Ключ группы не распознан" }
                busy = false
                return@launch
            }

            val inspectionResult = withContext(Dispatchers.IO) {
                runCatching { RelayRuntime.repository.inspectQrPayload(trimmed) }
            }
            inspectionResult
                .onSuccess { info ->
                    if ((info.status == QrContactStatus.KEY_CHANGED || info.status == QrContactStatus.KEY_REVOKED) && info.oldUserId != null) {
                        pendingKeyChange = trimmed to info
                        busy = false
                    } else {
                        val added = withContext(Dispatchers.IO) {
                            runCatching { RelayRuntime.repository.addContact(trimmed).directChatId }
                        }
                        added
                            .onSuccess { chatId ->
                                received = true
                                Haptics.heavy(view)
                                onContactAdded(chatId)
                            }
                            .onFailure { manualError = it.message ?: "Ключ не распознан" }
                        busy = false
                    }
                }
                .onFailure {
                    manualError = it.message ?: "Ключ не распознан"
                    busy = false
                }
        }
    }

    LaunchedEffect(mode) {
        if (mode == 0 && !cameraGranted) cameraPermission.launch(Manifest.permission.CAMERA)
    }

    Column(
        Modifier
            .fillMaxSize()
            .background(Color(0xFF0A0A0C))
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .imePadding(),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .height(54.dp)
                .padding(horizontal = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton(onClick = { Haptics.tick(view); onClose() }) {
                Icon(Icons.Rounded.Close, contentDescription = "Закрыть", tint = Color.White)
            }
            Text(
                text = "Сканировать QR",
                style = MaterialTheme.typography.titleMedium,
                color = Color.White,
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier.weight(1f),
                textAlign = TextAlign.Center,
            )
            Spacer(Modifier.width(36.dp))
        }

        if (mode == 0) {
            Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                if (cameraGranted) {
                    CameraQrPreview(onPayload = ::accept)
                } else {
                    Box(
                        Modifier.fillMaxSize().background(
                            Brush.radialGradient(listOf(Color(0xFF1E293B), Color(0xFF090D16))),
                        ),
                    )
                }
                ScanFrame()
                Column(
                    Modifier.align(Alignment.BottomCenter).padding(bottom = 20.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Text(
                        text = if (received) "Готово" else "Наведите камеру на QR-код собеседника или приглашение в группу Relay",
                        style = MaterialTheme.typography.bodyMedium,
                        color = Color.White.copy(alpha = 0.88f),
                        textAlign = TextAlign.Center,
                        modifier = Modifier.padding(horizontal = 42.dp),
                    )
                }
                if (busy) {
                    CircularProgressIndicator(
                        Modifier.align(Alignment.Center).size(34.dp),
                        color = colors.accent,
                        strokeWidth = 2.5.dp,
                    )
                }
            }
        } else {
            ManualKeyPanel(
                busy = busy,
                error = manualError,
                onAdd = ::accept,
                modifier = Modifier.weight(1f),
            )
        }

        SegmentSwitch(
            selected = mode,
            onSelect = { if (!busy) { Haptics.tick(view); mode = it } },
            modifier = Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .padding(horizontal = 24.dp, vertical = 16.dp),
            dark = true,
        )
    }

    pendingKeyChange?.let { (qrString, info) ->
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { pendingKeyChange = null },
            containerColor = colors.surface,
            title = {
                Text(
                    if (info.status == QrContactStatus.KEY_REVOKED) "⚠️ Ключ был отозван!" else "⚠️ Ключ собеседника изменился",
                    color = colors.danger,
                )
            },
            text = {
                Text(
                    "${info.message}\n\nСтарый: ${info.oldFingerprint ?: "—"}\nНовый: ${info.newFingerprint}",
                    color = colors.text,
                )
            },
            confirmButton = {
                androidx.compose.material3.TextButton(
                    onClick = {
                        val oldId = info.oldUserId ?: return@TextButton
                        pendingKeyChange = null
                        busy = true
                        scope.launch {
                            val res = withContext(Dispatchers.IO) {
                                runCatching {
                                    RelayRuntime.repository.verifyContactQr(oldId, qrString, true).directChatId
                                }
                            }
                            res
                                .onSuccess { chatId ->
                                    received = true
                                    Haptics.heavy(view)
                                    onContactAdded(chatId)
                                }
                                .onFailure { manualError = it.message ?: "Не удалось обновить ключ" }
                            busy = false
                        }
                    },
                ) { Text("Подтвердить замену", color = colors.accent) }
            },
            dismissButton = {
                androidx.compose.material3.TextButton(onClick = { pendingKeyChange = null }) {
                    Text("Отмена", color = colors.muted)
                }
            },
        )
    }
}

@Composable
private fun SegmentSwitch(selected: Int, onSelect: (Int) -> Unit, modifier: Modifier = Modifier, dark: Boolean) {
    val colors = LocalRelayColors.current
    val bg = if (dark) Color.White.copy(alpha = 0.10f) else colors.surfaceAlt
    BoxWithConstraints(
        modifier
            .height(44.dp)
            .clip(RoundedCornerShape(22.dp))
            .background(bg)
            .padding(4.dp),
    ) {
        val half = (maxWidth - 8.dp) / 2
        val target = if (selected == 0) 0.dp else half
        val offset: Dp by animateDpAsState(
            targetValue = target,
            animationSpec = spring(dampingRatio = 0.72f, stiffness = 420f),
            label = "segment",
        )
        Box(
            Modifier
                .offset(x = offset)
                .width(half)
                .fillMaxSize()
                .clip(RoundedCornerShape(18.dp))
                .background(if (dark) Color.White.copy(alpha = 0.18f) else colors.surface),
        )
        Row(Modifier.fillMaxSize()) {
            SegmentItem("Камера", Icons.Rounded.QrCodeScanner, selected == 0, dark, Modifier.weight(1f)) { onSelect(0) }
            SegmentItem("Ввести ключ", Icons.Rounded.Keyboard, selected == 1, dark, Modifier.weight(1f)) { onSelect(1) }
        }
    }
}

@Composable
private fun SegmentItem(
    label: String,
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    selected: Boolean,
    dark: Boolean,
    modifier: Modifier,
    onClick: () -> Unit,
) {
    Row(
        modifier
            .fillMaxSize()
            .clip(RoundedCornerShape(18.dp))
            .clickable(onClick = onClick),
        horizontalArrangement = Arrangement.Center,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(
            icon,
            contentDescription = null,
            tint = if (selected) Color.White else Color.White.copy(alpha = 0.55f),
            modifier = Modifier.size(17.dp),
        )
        Spacer(Modifier.width(6.dp))
        Text(
            label,
            style = MaterialTheme.typography.labelLarge,
            color = if (selected) Color.White else Color.White.copy(alpha = 0.55f),
        )
    }
}

@Composable
private fun ManualKeyPanel(
    busy: Boolean,
    error: String?,
    onAdd: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalRelayColors.current
    val clipboard = LocalClipboardManager.current
    var value by remember { mutableStateOf("") }
    val view = LocalView.current
    Column(
        modifier
            .fillMaxWidth()
            .padding(horizontal = 28.dp),
        verticalArrangement = Arrangement.Center,
    ) {
        Box(
            Modifier.size(64.dp).clip(RoundedCornerShape(18.dp)).background(colors.accentSoft),
            contentAlignment = Alignment.Center,
        ) {
            Icon(Icons.Rounded.Keyboard, contentDescription = null, tint = colors.accent, modifier = Modifier.size(30.dp))
        }
        Spacer(Modifier.height(20.dp))
        Text("Ключ или приглашение", style = MaterialTheme.typography.headlineMedium, color = Color.White)
        Text(
            "Вставьте строку контакта relay://id/v1/… или приглашение в группу relay://group?…",
            style = MaterialTheme.typography.bodyMedium,
            color = Color.White.copy(alpha = 0.62f),
            modifier = Modifier.padding(top = 8.dp),
        )
        Spacer(Modifier.height(18.dp))
        OutlinedTextField(
            value = value,
            onValueChange = { value = it; },
            minLines = 3,
            maxLines = 5,
            placeholder = { Text("relay://id/v1/… или relay://group?…", color = Color.White.copy(alpha = 0.35f)) },
            shape = RoundedCornerShape(14.dp),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
            colors = OutlinedTextFieldDefaults.colors(
                focusedTextColor = Color.White,
                unfocusedTextColor = Color.White,
                cursorColor = colors.accent,
                focusedBorderColor = colors.accent,
                unfocusedBorderColor = Color.White.copy(alpha = 0.16f),
                focusedContainerColor = Color.White.copy(alpha = 0.04f),
                unfocusedContainerColor = Color.White.copy(alpha = 0.04f),
            ),
            modifier = Modifier.fillMaxWidth(),
        )
        Row(Modifier.fillMaxWidth().padding(top = 10.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            androidx.compose.material3.OutlinedButton(
                onClick = {
                    Haptics.click(view)
                    clipboard.getText()?.text?.let { value = it }
                },
                shape = RoundedCornerShape(14.dp),
                border = androidx.compose.foundation.BorderStroke(1.dp, Color.White.copy(alpha = 0.2f)),
                modifier = Modifier.weight(1f).height(48.dp),
            ) {
                Icon(Icons.Rounded.ContentPaste, contentDescription = null, tint = Color.White, modifier = Modifier.size(17.dp))
                Spacer(Modifier.width(7.dp))
                Text("Вставить", color = Color.White)
            }
            Button(
                onClick = { Haptics.click(view); onAdd(value) },
                enabled = value.trim().isNotEmpty() && !busy,
                shape = RoundedCornerShape(14.dp),
                colors = ButtonDefaults.buttonColors(
                    containerColor = colors.accent,
                    contentColor = Color.White,
                    disabledContainerColor = Color.White.copy(alpha = 0.12f),
                ),
                modifier = Modifier.weight(1f).height(48.dp),
            ) {
                Text("Добавить", fontWeight = FontWeight.SemiBold)
            }
        }
        if (error != null) {
            Text(
                error,
                color = colors.danger,
                style = MaterialTheme.typography.labelSmall,
                modifier = Modifier.padding(top = 10.dp),
            )
        }
    }
}

@Composable
private fun ScanFrame() {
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
        val infinite = androidx.compose.animation.core.rememberInfiniteTransition(label = "laser")
        val progress by infinite.animateFloat(
            initialValue = 0f,
            targetValue = 1f,
            animationSpec = androidx.compose.animation.core.infiniteRepeatable(
                androidx.compose.animation.core.tween(2200),
                androidx.compose.animation.core.RepeatMode.Reverse,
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
private fun CameraQrPreview(onPayload: (String) -> Unit) {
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
