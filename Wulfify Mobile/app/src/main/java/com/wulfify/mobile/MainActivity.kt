package com.wulfify.mobile

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat
import com.wulfify.mobile.ui.MainScreen
import com.wulfify.mobile.ui.WulfifyTheme

class MainActivity : ComponentActivity() {
    private val notifPermission = registerForActivityResult(ActivityResultContracts.RequestPermission()) { }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        DiscordPresence.attach(this)
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
        )
        if (Build.VERSION.SDK_INT >= 33 &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) notifPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        Sync.ensureStarted()
        openFrom(intent)
        setContent { WulfifyTheme { MainScreen() } }
    }

    // Leaving the app (usually to the home screen): the widget is about to be seen.
    override fun onStop() {
        super.onStop()
        PlayerWidget.refresh(this, force = true)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        openFrom(intent)
    }

    // Opened from the playing notification or the Now Bar: show the now playing screen.
    private fun openFrom(i: Intent?) {
        if (i?.action == ACTION_OPEN_PLAYER && Engine.current != null) com.wulfify.mobile.ui.Nav.showNow = true
    }

    companion object {
        const val ACTION_OPEN_PLAYER = "com.wulfify.mobile.OPEN_PLAYER"
    }
}
