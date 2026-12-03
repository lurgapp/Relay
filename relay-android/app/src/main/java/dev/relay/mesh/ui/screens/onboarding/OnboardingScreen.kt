package dev.relay.mesh.ui.screens.onboarding

import android.Manifest
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowForward
import androidx.compose.material.icons.rounded.Bluetooth
import androidx.compose.material.icons.rounded.GraphicEq
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.relay.mesh.RelayRuntime
import dev.relay.mesh.ui.components.glassSurface
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.ui.viewmodel.OnboardingViewModel
import dev.relay.mesh.ui.viewmodel.RelayViewModelFactory
import dev.relay.mesh.util.Haptics
import androidx.lifecycle.viewmodel.compose.viewModel
import kotlinx.coroutines.delay

private fun requiredPermissions(): Array<String> {
    val permissions = mutableListOf<String>()
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
        permissions += Manifest.permission.BLUETOOTH_SCAN
        permissions += Manifest.permission.BLUETOOTH_CONNECT
        permissions += Manifest.permission.BLUETOOTH_ADVERTISE
    } else {
        permissions += Manifest.permission.ACCESS_FINE_LOCATION
    }
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        permissions += Manifest.permission.NEARBY_WIFI_DEVICES
        permissions += Manifest.permission.POST_NOTIFICATIONS
    } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
        permissions += Manifest.permission.ACCESS_FINE_LOCATION
    }
    permissions += Manifest.permission.RECORD_AUDIO
    return permissions.distinct().toTypedArray()
}

@Composable
fun OnboardingScreen(onDone: () -> Unit) {
    val repository = RelayRuntime.repository
    val vm: OnboardingViewModel = viewModel(factory = RelayViewModelFactory(repository))
    val view = LocalView.current
    val colors = LocalRelayColors.current
    val focus = LocalFocusManager.current
    var name by rememberSaveable { mutableStateOf("") }
    var step by rememberSaveable { mutableStateOf(0) }
    var identityCreated by rememberSaveable { mutableStateOf(false) }
    val busy by vm.busy.collectAsStateWithLifecycle()
    val error by vm.error.collectAsStateWithLifecycle()
    val permissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) {
        Haptics.confirm(view)
        onDone()
    }

    val infinite = rememberInfiniteTransition(label = "onboarding")
    val orbit by infinite.animateFloat(
        initialValue = 0f,
        targetValue = 360f,
        animationSpec = infiniteRepeatable(tween(14000), RepeatMode.Restart),
        label = "orbit",
    )
    val pulse by infinite.animateFloat(
        initialValue = 0.85f,
        targetValue = 1.06f,
        animationSpec = infiniteRepeatable(tween(2400), RepeatMode.Reverse),
        label = "pulse",
    )

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(
                Brush.radialGradient(
                    colors = listOf(Color(0xFF12332C), Color(0xFF080B10), Color.Black),
                    radius = 1200f,
                ),
            ),
    ) {
        Canvas(Modifier.fillMaxSize().alpha(0.65f)) {
            val center = Offset(size.width * 0.5f, size.height * 0.27f)
            val base = size.minDimension * 0.22f
            for (i in 0..4) {
                drawCircle(
                    color = colors.accent.copy(alpha = 0.045f + i * 0.018f),
                    radius = base * (1f + i * 0.38f) * pulse,
                    center = center,
                    style = Stroke(width = 1.dp.toPx()),
                )
            }
            repeat(3) { index ->
                val angle = Math.toRadians((orbit + index * 120.0))
                drawCircle(
                    color = colors.accent.copy(alpha = 0.8f),
                    radius = 3.4.dp.toPx(),
                    center = Offset(
                        center.x + kotlin.math.cos(angle).toFloat() * base * 1.55f,
                        center.y + kotlin.math.sin(angle).toFloat() * base * 1.55f,
                    ),
                )
            }
        }

        Column(
            modifier = Modifier
                .fillMaxSize()
                .windowInsetsPadding(WindowInsets.safeDrawing)
                .padding(horizontal = 24.dp)
                .imePadding(),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Spacer(Modifier.height(48.dp))
            Box(
                Modifier
                    .size(84.dp)
                    .clip(CircleShape)
                    .background(colors.accent.copy(alpha = 0.12f)),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    imageVector = Icons.Rounded.GraphicEq,
                    contentDescription = null,
                    tint = colors.accent,
                    modifier = Modifier.size(42.dp),
                )
            }
            Spacer(Modifier.height(22.dp))
            Text(
                text = "Relay",
                style = MaterialTheme.typography.displayLarge,
                color = Color.White,
                letterSpacing = (-1.5).sp,
            )
            Text(
                text = "Связь без интернета. Без серверов. Без аккаунтов.",
                color = colors.muted,
                style = MaterialTheme.typography.bodyMedium,
                textAlign = TextAlign.Center,
                modifier = Modifier.padding(top = 8.dp, start = 16.dp, end = 16.dp),
            )
            Spacer(Modifier.weight(1f))

            AnimatedContent(
                targetState = step,
                transitionSpec = {
                    (fadeIn(tween(260)) + slideInHorizontally { it / 6 }) togetherWith
                        (fadeOut(tween(160)) + slideOutHorizontally { -it / 8 })
                },
                label = "onboarding-step",
            ) { current ->
                if (current == 0) {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .glassSurface(RoundedCornerShape(28.dp))
                            .padding(22.dp),
                    ) {
                        Text(
                            text = "Как вас зовут?",
                            style = MaterialTheme.typography.titleLarge,
                            color = Color.White,
                        )
                        Text(
                            text = "Имя видно только устройствам, с которыми вы обмениваетесь сообщениями.",
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.muted,
                            modifier = Modifier.padding(top = 6.dp, bottom = 18.dp),
                        )
                        OutlinedTextField(
                            value = name,
                            onValueChange = { if (it.length <= 48) name = it },
                            placeholder = { Text("Например, Нора") },
                            singleLine = true,
                            shape = RoundedCornerShape(16.dp),
                            colors = OutlinedTextFieldDefaults.colors(
                                focusedBorderColor = colors.accent,
                                unfocusedBorderColor = Color.White.copy(alpha = 0.14f),
                                focusedTextColor = Color.White,
                                unfocusedTextColor = Color.White,
                                cursorColor = colors.accent,
                                focusedContainerColor = Color.White.copy(alpha = 0.03f),
                                unfocusedContainerColor = Color.White.copy(alpha = 0.02f),
                            ),
                            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                            keyboardActions = KeyboardActions(onDone = {
                                focus.clearFocus()
                                if (name.isNotBlank()) {
                                    Haptics.click(view)
                                    vm.createIdentity(name) {
                                        identityCreated = true
                                        step = 1
                                    }
                                }
                            }),
                            modifier = Modifier.fillMaxWidth(),
                        )
                        AnimatedVisibility(error != null) {
                            Text(
                                text = error.orEmpty(),
                                color = colors.danger,
                                style = MaterialTheme.typography.labelSmall,
                                modifier = Modifier.padding(top = 8.dp),
                            )
                        }
                        Spacer(Modifier.height(18.dp))
                        Button(
                            onClick = {
                                focus.clearFocus()
                                Haptics.click(view)
                                vm.createIdentity(name) {
                                    identityCreated = true
                                    step = 1
                                }
                            },
                            enabled = !busy && name.trim().length >= 2,
                            shape = RoundedCornerShape(16.dp),
                            colors = ButtonDefaults.buttonColors(
                                containerColor = colors.accent,
                                contentColor = Color(0xFF04221C),
                                disabledContainerColor = Color.White.copy(alpha = 0.08f),
                                disabledContentColor = Color.White.copy(alpha = 0.35f),
                            ),
                            modifier = Modifier.fillMaxWidth().height(56.dp),
                        ) {
                            if (busy) {
                                CircularProgressIndicator(
                                    strokeWidth = 2.dp,
                                    color = Color(0xFF04221C),
                                    modifier = Modifier.size(20.dp),
                                )
                            } else {
                                Text("Создать ключи", fontWeight = FontWeight.SemiBold)
                                Spacer(Modifier.size(8.dp))
                                Icon(Icons.Rounded.ArrowForward, contentDescription = null, modifier = Modifier.size(18.dp))
                            }
                        }
                        Text(
                            text = "Ключи Ed25519 и X25519 генерируются на этом устройстве за миллисекунды. Их нельзя восстановить по номеру телефона.",
                            color = colors.muted.copy(alpha = 0.75f),
                            style = MaterialTheme.typography.labelSmall,
                            modifier = Modifier.padding(top = 12.dp),
                        )
                    }
                } else {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .glassSurface(RoundedCornerShape(28.dp))
                            .padding(22.dp),
                    ) {
                        Text(
                            text = "Разрешите эфир",
                            style = MaterialTheme.typography.titleLarge,
                            color = Color.White,
                        )
                        Text(
                            text = "Relay не использует интернет. Всё общение идёт напрямую по Bluetooth LE и Wi-Fi Direct.",
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.muted,
                            modifier = Modifier.padding(top = 6.dp, bottom = 16.dp),
                        )
                        PermissionRow(Icons.Rounded.Bluetooth, "Bluetooth LE", "Обнаружение и передача пакетов")
                        PermissionRow(Icons.Rounded.Wifi, "Wi-Fi Direct", "Быстрая передача фото и голосовых")
                        PermissionRow(Icons.Rounded.GraphicEq, "Микрофон", "Только когда вы удерживаете кнопку записи")
                        Spacer(Modifier.height(18.dp))
                        Button(
                            onClick = {
                                Haptics.click(view)
                                permissionLauncher.launch(requiredPermissions())
                            },
                            shape = RoundedCornerShape(16.dp),
                            colors = ButtonDefaults.buttonColors(
                                containerColor = colors.accent,
                                contentColor = Color(0xFF04221C),
                            ),
                            modifier = Modifier.fillMaxWidth().height(56.dp),
                        ) {
                            Text("Разрешить и войти в эфир", fontWeight = FontWeight.SemiBold)
                        }
                        TextButton(
                            onClick = {
                                Haptics.click(view)
                                onDone()
                            },
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Text("Настроить позже", color = colors.muted)
                        }
                    }
                }
            }
            Spacer(Modifier.height(32.dp))
            Text(
                text = "Локальный эфир · TTL 2 прыжка · Store-Carry-Forward",
                color = colors.muted.copy(alpha = 0.55f),
                style = MaterialTheme.typography.labelSmall,
                textAlign = TextAlign.Center,
            )
            Spacer(Modifier.height(24.dp))
        }
    }

    LaunchedEffect(identityCreated) {
        if (identityCreated) delay(50)
    }
}

@Composable
private fun PermissionRow(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    title: String,
    description: String,
) {
    val colors = LocalRelayColors.current
    Row(
        modifier = Modifier.fillMaxWidth().padding(vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Box(
            Modifier
                .size(38.dp)
                .clip(RoundedCornerShape(12.dp))
                .background(colors.accent.copy(alpha = 0.1f)),
            contentAlignment = Alignment.Center,
        ) {
            Icon(icon, contentDescription = null, tint = colors.accent, modifier = Modifier.size(20.dp))
        }
        Column {
            Text(title, color = Color.White, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
            Text(description, color = colors.muted, style = MaterialTheme.typography.labelSmall)
        }
    }
}
