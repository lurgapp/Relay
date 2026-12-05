package dev.relay.mesh.ui.components

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

@Composable
fun EphemeralCountdown(
    ttlAfterReadSec: UInt?,
    deleteAtMs: Long?,
    tint: Color,
    modifier: Modifier = Modifier,
) {
    val ttlSec = ttlAfterReadSec?.toLong() ?: return
    if (ttlSec <= 0L) return

    var nowMs by remember(deleteAtMs) { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(deleteAtMs, ttlSec) {
        if (deleteAtMs == null) return@LaunchedEffect
        val stepMs = if (ttlSec <= 120L) 200L else 1000L
        while (true) {
            val current = System.currentTimeMillis()
            nowMs = current
            if (current >= deleteAtMs) break
            delay(stepMs)
        }
    }

    val totalMs = (ttlSec * 1000L).toFloat().coerceAtLeast(1f)
    val fraction = if (deleteAtMs == null) {
        1f
    } else {
        ((deleteAtMs - nowMs).coerceAtLeast(0L).toFloat() / totalMs).coerceIn(0f, 1f)
    }

    Canvas(modifier = modifier.size(11.dp)) {
        val strokePx = 1.6.dp.toPx()
        drawArc(
            color = tint.copy(alpha = 0.24f),
            startAngle = 0f,
            sweepAngle = 360f,
            useCenter = false,
            style = Stroke(width = strokePx),
        )
        drawArc(
            color = if (deleteAtMs == null) tint.copy(alpha = 0.65f) else tint,
            startAngle = -90f,
            sweepAngle = 360f * fraction,
            useCenter = false,
            style = Stroke(width = strokePx, cap = StrokeCap.Round),
        )
    }
}

fun formatAutoDeleteShort(seconds: UInt?): String? {
    val sec = seconds?.toLong() ?: return null
    if (sec <= 0L) return null
    return when {
        sec % 86400L == 0L -> "${sec / 86400L}д"
        sec % 3600L == 0L -> "${sec / 3600L}ч"
        sec % 60L == 0L -> "${sec / 60L}м"
        else -> "${sec}с"
    }
}
