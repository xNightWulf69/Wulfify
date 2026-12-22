package com.wulfify.mobile

import android.app.Activity
import android.os.Bundle

// The music widget's buttons open this when Wulfify's playback service isn't running (the app was
// closed, or the phone restarted). It has no screen: it does the action and closes. Starting playback
// from a page is always allowed, while starting it from the background often isn't.
class WidgetActionActivity : Activity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Lets the Discord status start with playback from the widget (Discord's SDK needs a screen).
        runCatching { DiscordPresence.attach(this) }
        runCatching { act(intent?.getStringExtra(EXTRA_ACTION) ?: "play") }
        finish()
        overridePendingTransition(0, 0)
    }

    private fun act(action: String) {
        when (action) {
            "play" -> Engine.resumeOrStart()
            "pause" -> Engine.playPause(false)
            "toggle" -> if (Engine.isPlaying) Engine.playPause(false) else Engine.resumeOrStart()
            "next" -> if (Engine.current == null) Engine.resumeOrStart() else Engine.next()
            "prev" -> if (Engine.current == null) Engine.resumeOrStart() else Engine.prev()
            "shuffle" -> Engine.changeShuffle(!Engine.shuffle)
            "repeat" -> Engine.setRepeatMode((Engine.repeatMode + 1) % 3)
        }
    }

    companion object {
        const val EXTRA_ACTION = "action"
    }
}
