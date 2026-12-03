package dev.relay.mesh.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.relay.mesh.util.initials

private val avatarGradients = listOf(
    listOf(Color(0xFF2AAE9B), Color(0xFF0E5F58)),
    listOf(Color(0xFF7A6BFF), Color(0xFF3B2D9C)),
    listOf(Color(0xFFFF9A5A), Color(0xFFB44E28)),
    listOf(Color(0xFF58A6FF), Color(0xFF1D4E96)),
    listOf(Color(0xFFE874C8), Color(0xFF8B286E)),
    listOf(Color(0xFFC9D75B), Color(0xFF6D7B16)),
)

@Composable
fun MeshAvatar(
    name: String,
    id: String,
    size: Dp = 48.dp,
    modifier: Modifier = Modifier,
) {
    val hash = (id.hashCode() and Int.MAX_VALUE) % avatarGradients.size
    val colors = avatarGradients[hash]
    Box(
        modifier = modifier
            .size(size)
            .clip(CircleShape)
            .background(Brush.linearGradient(colors)),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text = initials(name),
            color = Color.White,
            fontWeight = FontWeight.SemiBold,
            fontSize = (size.value * 0.32f).sp,
            style = MaterialTheme.typography.titleMedium,
        )
    }
}
