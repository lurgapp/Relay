package dev.relay.mesh.ui.components

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.AccessTime
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.DoneAll
import androidx.compose.material.icons.rounded.ErrorOutline
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import dev.relay.mesh.core.MessageStatus
import dev.relay.mesh.ui.theme.LocalRelayColors

@Composable
fun DeliveryTicks(
    status: MessageStatus,
    tint: Color,
    deliveredTint: Color,
    modifier: Modifier = Modifier,
) {
    val local = LocalRelayColors.current
    AnimatedContent(
        targetState = status,
        transitionSpec = {
            (fadeIn() + scaleIn(initialScale = 0.7f)) togetherWith (fadeOut() + scaleOut(targetScale = 0.7f))
        },
        label = "delivery-ticks",
        modifier = modifier,
    ) { state ->
        when (state) {
            MessageStatus.QUEUED -> Icon(
                imageVector = Icons.Rounded.AccessTime,
                contentDescription = "В очереди",
                tint = tint,
                modifier = Modifier.size(14.dp),
            )
            MessageStatus.SENT -> Icon(
                imageVector = Icons.Rounded.Check,
                contentDescription = "Отправлено соседу",
                tint = tint,
                modifier = Modifier.size(15.dp),
            )
            MessageStatus.DELIVERED -> Icon(
                imageVector = Icons.Rounded.DoneAll,
                contentDescription = "Доставлено",
                tint = deliveredTint,
                modifier = Modifier.size(16.dp),
            )
            MessageStatus.FAILED -> Icon(
                imageVector = Icons.Rounded.ErrorOutline,
                contentDescription = "Ошибка",
                tint = local.danger,
                modifier = Modifier.size(14.dp),
            )
            MessageStatus.RECEIVED -> Unit
        }
    }
}
