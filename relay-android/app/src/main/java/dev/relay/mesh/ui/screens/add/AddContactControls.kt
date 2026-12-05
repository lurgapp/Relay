package dev.relay.mesh.ui.screens.add

import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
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
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ContentPaste
import androidx.compose.material.icons.rounded.Keyboard
import androidx.compose.material.icons.rounded.QrCodeScanner
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.relay.mesh.ui.theme.LocalRelayColors
import dev.relay.mesh.util.Haptics

@Composable
internal fun SegmentSwitch(selected: Int, onSelect: (Int) -> Unit, modifier: Modifier = Modifier, dark: Boolean) {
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
internal fun SegmentItem(
    label: String,
    icon: ImageVector,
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
internal fun ManualKeyPanel(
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
            "Вставьте строку контакта relay://peer?v=2&… или приглашение в группу relay://group?v=2&…",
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
            placeholder = { Text("relay://peer?v=2&… или relay://group?v=2&…", color = Color.White.copy(alpha = 0.35f)) },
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
            OutlinedButton(
                onClick = {
                    Haptics.click(view)
                    clipboard.getText()?.text?.let { value = it }
                },
                shape = RoundedCornerShape(14.dp),
                border = BorderStroke(1.dp, Color.White.copy(alpha = 0.2f)),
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
