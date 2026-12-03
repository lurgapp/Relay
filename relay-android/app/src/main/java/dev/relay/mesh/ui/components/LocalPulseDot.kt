package dev.relay.mesh.ui.components

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

@Composable
fun LocalPulseDot(active: Boolean, color: Color, modifier: Modifier = Modifier) {
    NearbyPulse(active = active, color = color, size = 7.dp, modifier = modifier)
}
