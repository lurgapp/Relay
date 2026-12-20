package dev.relay.mesh.ui.screens.chat

import android.widget.Toast
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import coil.compose.AsyncImage
import dev.relay.mesh.core.Message
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.util.Haptics
import dev.relay.mesh.util.formatBytes
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import kotlin.math.abs

@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun MediaGalleryViewer(
    items: List<Message>,
    initialIndex: Int,
    onDismiss: () -> Unit,
) {
    if (items.isEmpty()) return
    val context = LocalContext.current
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    val safeStart = initialIndex.coerceIn(0, items.lastIndex)
    val pagerState = rememberPagerState(initialPage = safeStart) { items.size }
    var controlsVisible by remember { mutableStateOf(true) }
    var currentZoom by remember { mutableFloatStateOf(1f) }
    var dragDismissY by remember { mutableFloatStateOf(0f) }

    val currentMsg = items.getOrNull(pagerState.currentPage) ?: return
    val currentMedia = currentMsg.media
    val currentPath = currentMedia?.filePath
    val currentIsVideo = isVideoMessage(currentMsg)
    val currentIsImage = isImageMessage(currentMsg)

    val downloadCurrent: () -> Unit = {
        val path = currentPath
        if (path != null) {
            Haptics.tick(view)
            scope.launch {
                val res = withContext(Dispatchers.IO) {
                    saveMediaToDevice(
                        context = context,
                        sourcePath = path,
                        preferredName = currentMedia.fileName,
                        declaredMime = currentMedia.mimeType,
                        isVideo = currentIsVideo,
                        isImage = currentIsImage,
                    )
                }
                res.onSuccess { msg ->
                    Toast.makeText(context, msg, Toast.LENGTH_SHORT).show()
                }.onFailure { err ->
                    Toast.makeText(context, "Ошибка сохранения: ${err.message}", Toast.LENGTH_SHORT).show()
                }
            }
        }
    }

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(
            usePlatformDefaultWidth = false,
            decorFitsSystemWindows = false,
        ),
    ) {
        val backdropAlpha = (1f - (abs(dragDismissY) / 550f).coerceIn(0f, 0.72f))
        Box(
            modifier = Modifier
                .fillMaxSize()
                .background(Color.Black.copy(alpha = backdropAlpha)),
        ) {
            HorizontalPager(
                state = pagerState,
                userScrollEnabled = currentZoom <= 1.05f,
                modifier = Modifier.fillMaxSize(),
            ) { page ->
                val item = items[page]
                val media = item.media
                val path = media?.filePath
                val isVideo = isVideoMessage(item)
                val isImage = isImageMessage(item)

                when {
                    path == null || !File(path).exists() -> {
                        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                            Text("Файл недоступен", color = Color.White.copy(alpha = 0.7f))
                        }
                    }
                    isVideo -> {
                        TelegramVideoPlayer(
                            path = path,
                            isActive = pagerState.currentPage == page,
                            controlsVisible = controlsVisible,
                            onToggleControls = { controlsVisible = !controlsVisible },
                            onAutoHideControls = { controlsVisible = false },
                        )
                    }
                    isImage -> {
                        ZoomablePhotoPage(
                            path = path,
                            isCurrentPage = pagerState.currentPage == page,
                            onToggleControls = { controlsVisible = !controlsVisible },
                            onZoomChanged = { zoom ->
                                if (pagerState.currentPage == page) currentZoom = zoom
                            },
                            onDragDismissY = { dy -> dragDismissY = dy },
                            onDismiss = onDismiss,
                        )
                    }
                    else -> {
                        FilePreviewCard(
                            fileName = media.fileName,
                            sizeBytes = media.sizeBytes.toLong(),
                            onDownload = downloadCurrent,
                        )
                    }
                }
            }

            // Telegram-style top bar overlay
            AnimatedVisibility(
                visible = controlsVisible,
                enter = fadeIn(),
                exit = fadeOut(),
                modifier = Modifier.align(Alignment.TopCenter),
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(
                            Brush.verticalGradient(
                                listOf(Color.Black.copy(alpha = 0.72f), Color.Transparent),
                            ),
                        )
                        .windowInsetsPadding(WindowInsets.safeDrawing)
                        .padding(horizontal = 8.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    IconButton(
                        onClick = onDismiss,
                        modifier = Modifier
                            .clip(CircleShape)
                            .background(Color.Black.copy(alpha = 0.35f)),
                    ) {
                        Icon(
                            Icons.AutoMirrored.Rounded.ArrowBack,
                            contentDescription = "Назад",
                            tint = Color.White,
                        )
                    }
                    Column(
                        modifier = Modifier
                            .weight(1f)
                            .padding(horizontal = 12.dp),
                    ) {
                        val title = when {
                            currentIsVideo -> currentMedia?.fileName?.takeIf { it.isNotBlank() } ?: "Видео"
                            currentIsImage -> if (items.size > 1) "${pagerState.currentPage + 1} из ${items.size}" else "Фото"
                            else -> currentMedia?.fileName?.takeIf { it.isNotBlank() } ?: "Файл"
                        }
                        Text(
                            text = title,
                            color = Color.White,
                            style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.SemiBold,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        val subtitle = buildList {
                            if (items.size > 1 && (currentIsVideo || !currentIsImage)) {
                                add("${pagerState.currentPage + 1} из ${items.size}")
                            }
                            if (currentMedia != null && currentMedia.sizeBytes > 0uL) {
                                add(formatBytes(currentMedia.sizeBytes.toLong()))
                            }
                        }.joinToString(" • ")
                        if (subtitle.isNotEmpty()) {
                            Text(
                                text = subtitle,
                                color = Color.White.copy(alpha = 0.72f),
                                style = MaterialTheme.typography.labelSmall,
                                maxLines = 1,
                            )
                        }
                    }
                    if (currentPath != null && File(currentPath).exists()) {
                        IconButton(
                            onClick = downloadCurrent,
                            modifier = Modifier
                                .clip(CircleShape)
                                .background(Color.Black.copy(alpha = 0.35f)),
                        ) {
                            Icon(
                                Icons.Rounded.Download,
                                contentDescription = "Скачать",
                                tint = Color.White,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ZoomablePhotoPage(
    path: String,
    isCurrentPage: Boolean,
    onToggleControls: () -> Unit,
    onZoomChanged: (Float) -> Unit,
    onDragDismissY: (Float) -> Unit,
    onDismiss: () -> Unit,
) {
    val view = LocalView.current
    var scale by remember(path, isCurrentPage) { mutableFloatStateOf(1f) }
    var pan by remember(path, isCurrentPage) { mutableStateOf(Offset.Zero) }
    var dragY by remember(path, isCurrentPage) { mutableFloatStateOf(0f) }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .pointerInput(path) {
                detectTapGestures(
                    onDoubleTap = {
                        Haptics.click(view)
                        if (scale > 1.1f) {
                            scale = 1f
                            pan = Offset.Zero
                        } else {
                            scale = 2.5f
                        }
                        onZoomChanged(scale)
                    },
                    onTap = { onToggleControls() },
                )
            }
            .pointerInput(path) {
                detectTransformGestures { _, gesturePan, gestureZoom, _ ->
                    val nextScale = (scale * gestureZoom).coerceIn(1f, 4f)
                    scale = nextScale
                    onZoomChanged(nextScale)
                    if (nextScale > 1.02f) {
                        pan = Offset(
                            (pan.x + gesturePan.x).coerceIn(-700f, 700f),
                            (pan.y + gesturePan.y).coerceIn(-900f, 900f),
                        )
                        dragY = 0f
                        onDragDismissY(0f)
                    } else {
                        pan = Offset.Zero
                        if (abs(gesturePan.y) > abs(gesturePan.x) * 1.2f) {
                            dragY += gesturePan.y
                            onDragDismissY(dragY)
                            if (abs(dragY) > 220f) onDismiss()
                        }
                    }
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        AsyncImage(
            model = File(path),
            contentDescription = "Фото",
            contentScale = ContentScale.Fit,
            modifier = Modifier
                .fillMaxSize()
                .graphicsLayer {
                    scaleX = scale
                    scaleY = scale
                    translationX = pan.x
                    translationY = pan.y + dragY
                },
        )
    }
}

@Composable
private fun FilePreviewCard(
    fileName: String,
    sizeBytes: Long,
    onDownload: () -> Unit,
) {
    val colors = LocalRelayColors.current
    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(32.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Box(
            modifier = Modifier
                .size(84.dp)
                .clip(RoundedCornerShape(24.dp))
                .background(colors.accent.copy(alpha = 0.16f)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                Icons.Rounded.Description,
                contentDescription = null,
                tint = colors.accent,
                modifier = Modifier.size(42.dp),
            )
        }
        Spacer(Modifier.height(18.dp))
        Text(
            text = fileName.ifBlank { "Файл" },
            color = Color.White,
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        Spacer(Modifier.height(6.dp))
        Text(
            text = formatBytes(sizeBytes),
            color = Color.White.copy(alpha = 0.65f),
            style = MaterialTheme.typography.bodySmall,
        )
        Spacer(Modifier.height(24.dp))
        Button(
            onClick = onDownload,
            shape = RoundedCornerShape(14.dp),
            colors = ButtonDefaults.buttonColors(containerColor = colors.accent, contentColor = Color.White),
        ) {
            Icon(Icons.Rounded.Download, contentDescription = null, modifier = Modifier.size(18.dp))
            Spacer(Modifier.size(8.dp))
            Text("Скачать", fontWeight = FontWeight.SemiBold)
        }
    }
}
