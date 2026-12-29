package com.wulfify.mobile

import android.content.Intent
import android.os.Bundle
import androidx.compose.runtime.snapshotFlow
import androidx.media3.session.CommandButton
import androidx.media3.session.DefaultMediaNotificationProvider
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionResult
import com.google.common.collect.ImmutableList
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import androidx.media3.common.ForwardingPlayer
import androidx.media3.common.Player
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService

// Keeps playback alive in the background and shows the lock screen / notification controls.
class PlaybackService : MediaSessionService() {
    companion object {
        // True while the service (and so the media session) exists. Engine starts it when it isn't.
        @Volatile var running = false
            private set
        private var inst: PlaybackService? = null

        // Crossfading swaps in a fresh player for the next song (the old one fades out on its own), so
        // the session is pointed at the new one.
        fun playerChanged() {
            val s = inst ?: return
            s.session?.player = s.wrap(Engine.player)
        }
    }

    private var session: MediaSession? = null
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)

    private val aShufOn = "wulfify.shuffle_on"
    private val aShufOff = "wulfify.shuffle_off"
    private val aRepAll = "wulfify.repeat_all"
    private val aRepOne = "wulfify.repeat_one"
    private val aRepOff = "wulfify.repeat_off"

    // Shuffle and repeat buttons for other apps (the notification, the now playing widgets). Each one
    // offers the action for the NEXT state, for example "Shuffle on" while shuffle is off.
    private var pushCount = 0L

    // Media3 does not rebuild the platform playback state when only the custom layout changes, so the
    // other apps would keep the old buttons. Changing the session extras makes it rebuild right away.
    private fun push() {
        val sn = session ?: return
        sn.setCustomLayout(layout())
        pushCount += 1
        sn.setSessionExtras(Bundle().apply { putLong("wulfify.layout", pushCount) })
    }

    // The buttons show the CURRENT state, with clear icons: off is the faded icon with a line through it,
    // on is the icon on a filled square, and "repeat this song" has a 1. Tapping moves to the next state.
    private fun layout(): ImmutableList<CommandButton> {
        val sh = if (Engine.shuffle)
            CommandButton.Builder().setDisplayName("Shuffle is on").setSessionCommand(SessionCommand(aShufOff, Bundle.EMPTY)).setIconResId(R.drawable.ic_n_shuffle_on).build()
        else
            CommandButton.Builder().setDisplayName("Shuffle is off").setSessionCommand(SessionCommand(aShufOn, Bundle.EMPTY)).setIconResId(R.drawable.ic_n_shuffle).build()
        // Repeat cycles off -> whole list -> this song -> off.
        val (rName, rAct, rIcon) = when (Engine.repeatMode) {
            0 -> Triple("Repeat is off", aRepAll, R.drawable.ic_n_repeat)
            1 -> Triple("Repeating the list", aRepOne, R.drawable.ic_n_repeat_on)
            else -> Triple("Repeating this song", aRepOff, R.drawable.ic_n_repeat_one_on)
        }
        val rp = CommandButton.Builder().setDisplayName(rName).setSessionCommand(SessionCommand(rAct, Bundle.EMPTY)).setIconResId(rIcon).build()
        return ImmutableList.of(sh, rp)
    }

    private fun wrap(p: Player): Player = object : ForwardingPlayer(p) {
        override fun getAvailableCommands(): Player.Commands =
            super.getAvailableCommands().buildUpon()
                .add(Player.COMMAND_SEEK_TO_NEXT)
                .add(Player.COMMAND_SEEK_TO_PREVIOUS)
                .add(Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM)
                .add(Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM)
                .build()

        override fun isCommandAvailable(command: Int): Boolean = availableCommands.contains(command)
        override fun hasNextMediaItem(): Boolean = true
        override fun hasPreviousMediaItem(): Boolean = true
        override fun play() { Engine.playPause(true) }
        override fun pause() { Engine.playPause(false) }
        override fun seekToNext() { Engine.next() }
        override fun seekToNextMediaItem() { Engine.next() }
        override fun seekToPrevious() { Engine.prev() }
        override fun seekToPreviousMediaItem() { Engine.prev() }
        override fun seekTo(positionMs: Long) { Engine.seekTo(positionMs / 1000.0) }
    }

    @androidx.annotation.OptIn(markerClass = [androidx.media3.common.util.UnstableApi::class])
    override fun onCreate() {
        super.onCreate()
        running = true
        // The small icon in the status bar and at the top of the notification: the Wulfify wolf.
        setMediaNotificationProvider(
            DefaultMediaNotificationProvider.Builder(this).build().apply { setSmallIcon(R.drawable.ic_stat_wulfify) }
        )
        inst = this
        val wrapped = wrap(Engine.player)
        val cb = object : MediaSession.Callback {
            override fun onConnect(session: MediaSession, controller: MediaSession.ControllerInfo): MediaSession.ConnectionResult {
                val cmds = MediaSession.ConnectionResult.DEFAULT_SESSION_COMMANDS.buildUpon()
                    .add(SessionCommand(aShufOn, Bundle.EMPTY)).add(SessionCommand(aShufOff, Bundle.EMPTY))
                    .add(SessionCommand(aRepAll, Bundle.EMPTY)).add(SessionCommand(aRepOne, Bundle.EMPTY)).add(SessionCommand(aRepOff, Bundle.EMPTY))
                    .build()
                return MediaSession.ConnectionResult.AcceptedResultBuilder(session)
                    .setAvailableSessionCommands(cmds)
                    .setCustomLayout(layout())
                    .build()
            }

            override fun onCustomCommand(session: MediaSession, controller: MediaSession.ControllerInfo, customCommand: SessionCommand, args: Bundle): ListenableFuture<SessionResult> {
                when (customCommand.customAction) {
                    aShufOn -> Engine.changeShuffle(true)
                    aShufOff -> Engine.changeShuffle(false)
                    aRepAll -> Engine.setRepeatMode(1)
                    aRepOne -> Engine.setRepeatMode(2)
                    aRepOff -> Engine.setRepeatMode(0)
                }
                push()
                return Futures.immediateFuture(SessionResult(SessionResult.RESULT_SUCCESS))
            }
        }
        // Tapping the notification (or the Now Bar) opens Wulfify on the now playing screen. Without this the
        // notification had nothing to open, and Samsung's Now Bar does not show media that can't be opened.
        val open = android.app.PendingIntent.getActivity(
            this, 0,
            Intent(this, MainActivity::class.java).setAction(MainActivity.ACTION_OPEN_PLAYER)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP),
            android.app.PendingIntent.FLAG_IMMUTABLE or android.app.PendingIntent.FLAG_UPDATE_CURRENT,
        )
        session = MediaSession.Builder(this, wrapped).setCallback(cb).setSessionActivity(open).build()
        // Hand the session to the service straight away. Media3 only shows the playing notification for
        // sessions it has been given, and otherwise waits for an app to connect to it first, which is
        // why the notification sometimes never appeared.
        session?.let { addSession(it) }
        // The notification controller that unlocks the buttons connects a moment after the session
        // exists, so offer them again a few times at the start.
        scope.launch {
            for (d in longArrayOf(1000L, 2000L, 4000L, 8000L)) {
                kotlinx.coroutines.delay(d)
                push()
            }
        }
        scope.launch {
            snapshotFlow { Triple(Engine.shuffle, Engine.repeatOne, Engine.repeatAll) }.distinctUntilChanged().collect { push() }
        }
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? = session

    override fun onTaskRemoved(rootIntent: Intent?) {
        val p = Engine.player
        if (!p.playWhenReady) { Engine.finishListen(); stopSelf() }
    }

    override fun onDestroy() {
        Engine.finishListen()
        scope.cancel()
        session?.release()
        session = null
        if (inst === this) inst = null
        running = false
        PlayerWidget.refresh(this, force = true)
        super.onDestroy()
    }
}
