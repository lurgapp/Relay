package dev.relay.mesh.ui.screens.chat

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowUpward
import androidx.compose.material.icons.rounded.AttachFile
import androidx.compose.material.icons.rounded.ChevronLeft
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.DeleteOutline
import androidx.compose.material.icons.rounded.KeyboardArrowUp
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.LockOpen
import androidx.compose.material.icons.rounded.Mic
import androidx.compose.material.icons.rounded.Send
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalTextToolbar
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import dev.relay.mesh.core.Message
import dev.relay.mesh.ui.text.RelayTextToolbar
import dev.relay.mesh.ui.text.applyInlineFormat
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.util.Haptics
import dev.relay.mesh.util.formatDuration

@Composable
internal fun Composer(
    inputState: TextFieldState,
    inputFocus: FocusRequester,
    allowMedia: Boolean,
    onPickPhoto: () -> Unit,
    recording: Boolean,
    locked: Boolean,
    elapsedMs: Long,
    amplitudes: FloatArray,
    cancelProgress: Float,
    onSend: () -> Unit,
    onCancelRecording: () -> Unit,
    onSendRecording: () -> Unit,
    micModifier: Modifier,
    modifier: Modifier = Modifier,
) {
    val colors = LocalRelayColors.current
    val view = LocalView.current
    val toolbar = remember(view, inputState) {
        RelayTextToolbar(
            view = view,
            selection = { inputState.selection },
            onFormat = { format -> applyInlineFormat(inputState, format) },
        )
    }
    DisposableEffect(toolbar) { onDispose { toolbar.hide() } }

    val showSend = !recording && inputState.text.isNotBlank()
    val pillShape = RoundedCornerShape(24.dp)

    val recPulse = rememberInfiniteTransition(label = "rec-dot-pulse")
    val recDotAlpha by recPulse.animateFloat(
        initialValue = 1f,
        targetValue = 0.25f,
        animationSpec = infiniteRepeatable(tween(520), RepeatMode.Reverse),
        label = "rec-dot-alpha",
    )

    Row(
        modifier
            .fillMaxWidth()
            .background(colors.surface)
            .border(1.dp, colors.cardLine.copy(alpha = 0.75f))
            .padding(horizontal = 9.dp, vertical = 8.dp),
        verticalAlignment = Alignment.Bottom,
    ) {
        Row(
            Modifier
                .weight(1f)
                .clip(pillShape)
                .background(colors.surfaceAlt)
                .border(1.dp, colors.cardLine.copy(alpha = 0.55f), pillShape)
                .padding(2.dp),
            verticalAlignment = Alignment.Bottom,
        ) {
            if (recording && locked) {
                IconButton(
                    onClick = onCancelRecording,
                    modifier = Modifier.size(38.dp),
                ) {
                    Icon(
                        Icons.Rounded.DeleteOutline,
                        contentDescription = "Удалить голосовое",
                        tint = colors.danger,
                        modifier = Modifier.size(21.dp),
                    )
                }
            } else if (!recording) {
                IconButton(
                    onClick = { Haptics.click(view); onPickPhoto() },
                    modifier = Modifier
                        .size(38.dp)
                        .alpha(if (allowMedia) 1f else 0.45f)
                        .focusProperties { canFocus = false },
                ) {
                    Icon(
                        Icons.Rounded.AttachFile,
                        contentDescription = "Прикрепить сжатое фото",
                        tint = colors.muted,
                        modifier = Modifier.size(20.dp),
                    )
                }
            }

            if (recording) {
                Row(
                    Modifier
                        .weight(1f)
                        .height(40.dp)
                        .padding(horizontal = if (locked) 2.dp else 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(
                        Modifier
                            .size(9.dp)
                            .clip(CircleShape)
                            .background(colors.danger.copy(alpha = recDotAlpha)),
                    )
                    Spacer(Modifier.width(8.dp))
                    Text(
                        text = formatDuration(elapsedMs),
                        color = colors.text,
                        style = MaterialTheme.typography.bodyMedium.copy(fontFeatureSettings = "tnum"),
                        fontWeight = FontWeight.SemiBold,
                    )
                    Spacer(Modifier.width(10.dp))
                    if (locked) {
                        Canvas(Modifier.weight(1f).height(24.dp)) {
                            val step = size.width / amplitudes.size
                            amplitudes.forEachIndexed { index, amplitude ->
                                val h = (3.dp.toPx() + amplitude * (size.height - 4.dp.toPx())).coerceAtMost(size.height)
                                val x = index * step + step / 2f
                                drawLine(
                                    color = colors.accent.copy(alpha = 0.9f),
                                    start = Offset(x, size.height / 2f - h / 2f),
                                    end = Offset(x, size.height / 2f + h / 2f),
                                    strokeWidth = 2.2.dp.toPx(),
                                    cap = StrokeCap.Round,
                                )
                            }
                        }
                    } else {
                        Box(
                            Modifier
                                .weight(1f)
                                .graphicsLayer {
                                    translationX = -cancelProgress * 36.dp.toPx()
                                    alpha = (1f - cancelProgress * 0.25f).coerceIn(0.45f, 1f)
                                },
                            contentAlignment = Alignment.CenterEnd,
                        ) {
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(2.dp),
                            ) {
                                Icon(
                                    Icons.Rounded.ChevronLeft,
                                    contentDescription = null,
                                    tint = if (cancelProgress > 0.4f) colors.danger else colors.muted,
                                    modifier = Modifier.size(16.dp),
                                )
                                Text(
                                    text = if (cancelProgress > 0.6f) "Отпустите для отмены" else "Влево — отмена",
                                    color = if (cancelProgress > 0.4f) colors.danger else colors.muted,
                                    style = MaterialTheme.typography.labelMedium,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                        }
                    }
                }
            } else {
                CompositionLocalProvider(LocalTextToolbar provides toolbar) {
                    BasicTextField(
                        state = inputState,
                        textStyle = MaterialTheme.typography.bodyLarge.copy(color = colors.text),
                        cursorBrush = SolidColor(colors.accent),
                        lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = 6),
                        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                        onKeyboardAction = KeyboardActionHandler { _ -> onSend() },
                        modifier = Modifier
                            .weight(1f)
                            .focusRequester(inputFocus)
                            .padding(horizontal = 3.dp, vertical = 10.dp),
                        decorator = { inner ->
                            Box {
                                if (inputState.text.isEmpty()) {
                                    Text(
                                        "Сообщение…",
                                        color = colors.muted,
                                        style = MaterialTheme.typography.bodyLarge,
                                    )
                                }
                                inner()
                            }
                        },
                    )
                }
            }

            AnimatedContent(
                targetState = Pair(showSend, recording && locked),
                transitionSpec = {
                    (fadeIn(tween(160)) + scaleIn(initialScale = 0.72f, animationSpec = tween(160))) togetherWith
                        (fadeOut(tween(110)) + scaleOut(targetScale = 0.72f, animationSpec = tween(110)))
                },
                contentAlignment = Alignment.Center,
                label = "composer-action",
                modifier = Modifier.padding(end = 1.dp, bottom = 1.dp).size(40.dp),
            ) { (sendingText, isLockedRec) ->
                if (sendingText || isLockedRec) {
                    Box(
                        Modifier
                            .fillMaxSize()
                            .clip(CircleShape)
                            .background(colors.accent)
                            .focusProperties { canFocus = false }
                            .clickable(onClick = if (isLockedRec) onSendRecording else onSend),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            if (isLockedRec) Icons.Rounded.ArrowUpward else Icons.Rounded.Send,
                            contentDescription = "Отправить",
                            tint = Color.White,
                            modifier = Modifier.size(19.dp),
                        )
                    }
                } else {
                    Box(
                        Modifier
                            .fillMaxSize()
                            .clip(CircleShape)
                            .background(colors.accent)
                            .alpha(if (!recording && !allowMedia) 0.55f else 1f)
                            .then(micModifier),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            Icons.Rounded.Mic,
                            contentDescription = "Голосовое сообщение",
                            tint = Color.White,
                            modifier = Modifier.size(20.dp),
                        )
                    }
                }
            }
        }
    }
}

@Composable
internal fun ReplyBar(message: Message, onCancel: () -> Unit) {
    val colors = LocalRelayColors.current
    Row(
        Modifier.fillMaxWidth().background(colors.surface).padding(horizontal = 14.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.width(2.5.dp).height(28.dp).clip(RoundedCornerShape(2.dp)).background(colors.accent))
        Spacer(Modifier.width(9.dp))
        Column(Modifier.weight(1f)) {
            Text("Ответ", color = colors.accent, style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.SemiBold)
            Text(
                message.text.ifBlank { if (message.media != null) "Вложение" else "Сообщение" },
                color = colors.muted,
                style = MaterialTheme.typography.bodyMedium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        IconButton(onClick = onCancel, modifier = Modifier.size(28.dp)) {
            Icon(Icons.Rounded.Close, contentDescription = "Отменить ответ", tint = colors.muted, modifier = Modifier.size(18.dp))
        }
    }
}

@Composable
internal fun FloatingVoiceRecorderOverlay(
    voiceLevel: Float,
    lockProgress: Float,
    cancelProgress: Float,
    modifier: Modifier = Modifier,
) {
    val colors = LocalRelayColors.current
    val animatedLevel by animateFloatAsState(
        targetValue = voiceLevel,
        animationSpec = spring(dampingRatio = 0.62f, stiffness = 420f),
        label = "voice-orb-level",
    )
    val orbScale = 1f + animatedLevel * 0.28f
    val haloScale = 1.15f + animatedLevel * 0.55f
    val orbColor = if (cancelProgress > 0.65f) colors.danger else colors.accent

    Column(
        modifier = modifier,
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        val lockOffsetY by animateFloatAsState(
            targetValue = (1f - lockProgress) * 6f,
            animationSpec = spring(stiffness = 500f),
            label = "lock-pill-y",
        )
        Column(
            modifier = Modifier
                .offset { IntOffset(0, lockOffsetY.toInt()) }
                .alpha((1f - cancelProgress * 1.4f).coerceIn(0f, 1f))
                .clip(RoundedCornerShape(999.dp))
                .background(colors.surface)
                .border(1.dp, colors.cardLine, RoundedCornerShape(999.dp))
                .padding(horizontal = 9.dp, vertical = 9.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Icon(
                imageVector = if (lockProgress > 0.72f) Icons.Rounded.Lock else Icons.Rounded.LockOpen,
                contentDescription = "Фиксация записи",
                tint = if (lockProgress > 0.4f) colors.accent else colors.text,
                modifier = Modifier.size(18.dp),
            )
            Icon(
                imageVector = Icons.Rounded.KeyboardArrowUp,
                contentDescription = null,
                tint = colors.muted,
                modifier = Modifier.size(15.dp),
            )
        }

        Box(
            modifier = Modifier
                .size(96.dp)
                .graphicsLayer {
                    translationX = -cancelProgress * 26.dp.toPx()
                },
            contentAlignment = Alignment.Center,
        ) {
            Box(
                Modifier
                    .size(66.dp)
                    .scale(haloScale)
                    .clip(CircleShape)
                    .background(orbColor.copy(alpha = 0.24f)),
            )
            Box(
                Modifier
                    .size(66.dp)
                    .scale(orbScale)
                    .clip(CircleShape)
                    .background(
                        Brush.radialGradient(
                            listOf(orbColor, orbColor.copy(alpha = 0.88f)),
                        ),
                    ),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    Icons.Rounded.Mic,
                    contentDescription = "Идёт запись",
                    tint = Color.White,
                    modifier = Modifier.size(28.dp),
                )
            }
        }
    }
}
