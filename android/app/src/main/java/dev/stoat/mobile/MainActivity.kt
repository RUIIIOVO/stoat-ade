package dev.stoat.mobile

import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.os.Build
import android.os.Bundle
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalDensity
import androidx.core.view.WindowCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle

@OptIn(ExperimentalLayoutApi::class)
class MainActivity : ComponentActivity() {
    private val controller by viewModels<MobileController>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        if (Build.VERSION.SDK_INT >= 33) {
            setRecentsScreenshotEnabled(false)
        } else {
            // On older Android versions the system can take a task snapshot
            // before onPause. The window must be secure from its first frame.
            window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        }
        setContent {
            val state by controller.state.collectAsStateWithLifecycle()
            val issue by controller.issue.collectAsStateWithLifecycle()
            StoatTheme(state.prefs) {
                val dark = colors.dark
                val buttons = WindowInsets.tappableElement.getBottom(LocalDensity.current) > 0
                val backdrop = colors.canvas.toArgb()
                LaunchedEffect(dark, buttons) {
                    // Android 15 uses the window background to infer navigation contrast,
                    // even when the app's appearance differs from the system setting.
                    window.setBackgroundDrawable(ColorDrawable(backdrop))
                    val style =
                        if (dark) SystemBarStyle.dark(Color.TRANSPARENT)
                        else SystemBarStyle.light(Color.TRANSPARENT, Color.BLACK)
                    val nav =
                        if (buttons) SystemBarStyle.light(Color.TRANSPARENT, Color.BLACK) else style
                    enableEdgeToEdge(statusBarStyle = style, navigationBarStyle = nav)
                    val bars = WindowCompat.getInsetsController(window, window.decorView)
                    bars.isAppearanceLightStatusBars = !dark
                    bars.isAppearanceLightNavigationBars = buttons || !dark
                }
                Box(Modifier.fillMaxSize()) {
                    StoatScreen(state, controller, issue)
                    // Three-button navigation can keep a fixed dark icon tint on
                    // Android 15. Provide contrast without changing the gesture area.
                    if (buttons && dark && !WindowInsets.isImeVisible) {
                        Spacer(
                            Modifier.align(Alignment.BottomCenter)
                                .fillMaxWidth()
                                .windowInsetsBottomHeight(WindowInsets.tappableElement)
                                .background(colors.subtle)
                        )
                    }
                }
            }
        }
    }

    override fun onStart() {
        super.onStart()
        controller.foreground(true)
    }

    override fun onStop() {
        controller.foreground(false, suspendLink = !isChangingConfigurations)
        super.onStop()
    }
}
