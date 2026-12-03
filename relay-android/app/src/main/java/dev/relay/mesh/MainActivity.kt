package dev.relay.mesh

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.GraphicEq
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import dev.relay.mesh.ui.screens.chat.ChatScreen
import dev.relay.mesh.ui.screens.chats.ChatsScreen
import dev.relay.mesh.ui.screens.onboarding.OnboardingScreen
import dev.relay.mesh.ui.screens.settings.SettingsScreen
import dev.relay.mesh.ui.screens.add.AddContactScreen
import dev.relay.mesh.ui.theme.RelayTheme
import dev.relay.mesh.ui.theme.RelayThemeMode
import dev.relay.mesh.ui.theme.ThemeController

class MainActivity : ComponentActivity() {
    private var requestedRoute by mutableStateOf<String?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        ThemeController.init(this)
        if (getSharedPreferences("relay_privacy", MODE_PRIVATE).getBoolean("screen_security", false)) {
            window.addFlags(android.view.WindowManager.LayoutParams.FLAG_SECURE)
        }
        requestedRoute = intent?.getStringExtra("route")
        setContent {
            val mode by ThemeController.mode.collectAsStateWithLifecycle()
            val amoled by ThemeController.amoled.collectAsStateWithLifecycle()
            val systemDark = isSystemInDarkTheme()
            val dark = when (mode) {
                RelayThemeMode.System -> systemDark
                RelayThemeMode.Light -> false
                RelayThemeMode.Dark -> true
            }
            RelayTheme(darkTheme = dark, amoled = amoled && dark) {
                RelayRoot(requestedRoute)
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        requestedRoute = intent.getStringExtra("route")
    }
}

@Composable
private fun RelayRoot(requestedRoute: String?) {
    val repository = RelayRuntime.repository
    val context = LocalContext.current
    val prefs = remember { context.getSharedPreferences("relay_ui", Context.MODE_PRIVATE) }
    val ready by repository.ready.collectAsStateWithLifecycle()
    var onboarded by rememberSaveable { mutableStateOf(prefs.getBoolean("onboarded", false)) }
    val identity by repository.identity.collectAsStateWithLifecycle()

    AnimatedContent(
        targetState = when {
            !ready -> "loading"
            identity == null || !onboarded -> "onboarding"
            else -> "app"
        },
        transitionSpec = { fadeIn(tween(420)) togetherWith fadeOut(tween(260)) },
        label = "app-gate",
    ) { stage ->
        when (stage) {
            "loading" -> Splash()
            "onboarding" -> OnboardingScreen(
                onDone = {
                    prefs.edit().putBoolean("onboarded", true).apply()
                    onboarded = true
                },
            )
            else -> MainNavigation(hasIdentity = identity != null, requestedRoute = requestedRoute)
        }
    }
}

@Composable
private fun MainNavigation(hasIdentity: Boolean, requestedRoute: String?) {
    val nav = rememberNavController()
    LaunchedEffect(requestedRoute) {
        if (requestedRoute == "settings") nav.navigate("settings") { launchSingleTop = true }
    }
    NavHost(
        navController = nav,
        startDestination = "chats",
        enterTransition = {
            slideInHorizontally(tween(320)) { it } + fadeIn(tween(240))
        },
        exitTransition = {
            slideOutHorizontally(tween(320)) { -it / 4 } + fadeOut(tween(240))
        },
        popEnterTransition = {
            slideInHorizontally(tween(320)) { -it / 4 } + fadeIn(tween(200))
        },
        popExitTransition = {
            slideOutHorizontally(tween(320)) { it } + fadeOut(tween(200))
        },
    ) {
        composable("chats") {
            ChatsScreen(
                onOpenChat = { chatId -> nav.navigate("chat/${Uri.encode(chatId)}") },
                onOpenAdd = { nav.navigate("add") },
                onOpenSettings = { nav.navigate("settings") },
            )
        }
        composable(
            route = "chat/{chatId}",
            arguments = listOf(navArgument("chatId") { type = NavType.StringType }),
        ) { entry ->
            val chatId = Uri.decode(entry.arguments?.getString("chatId").orEmpty())
            ChatScreen(chatId = chatId, onBack = { nav.popBackStack() })
        }
        composable("add") {
            AddContactScreen(
                onClose = { nav.popBackStack() },
                onContactAdded = { chatId ->
                    nav.popBackStack()
                    nav.navigate("chat/${Uri.encode(chatId)}") { launchSingleTop = true }
                },
            )
        }
        composable("settings") {
            SettingsScreen(onBack = { nav.popBackStack() })
        }
    }
    if (!hasIdentity) {
        // Keys vanished (e.g. storage cleared). The onboarding gate above will
        // recover on the next launch; keep the UI honest for this frame.
    }
}

@Composable
private fun Splash() {
    val colors = MaterialTheme.colorScheme
    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black),
        contentAlignment = Alignment.Center,
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Box(
                Modifier
                    .size(92.dp)
                    .background(
                        Brush.radialGradient(listOf(Color(0xFF153D34), Color.Transparent)),
                    ),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    Icons.Rounded.GraphicEq,
                    contentDescription = null,
                    tint = Color(0xFF5BE7C4),
                    modifier = Modifier.size(44.dp),
                )
            }
            Spacer(Modifier.height(14.dp))
            Text("Relay", color = Color.White, style = MaterialTheme.typography.headlineLarge)
            Spacer(Modifier.height(4.dp))
            Text("поднимаем локальный эфир", color = Color(0xFF8D96A2), style = MaterialTheme.typography.labelSmall)
        }
    }
}
