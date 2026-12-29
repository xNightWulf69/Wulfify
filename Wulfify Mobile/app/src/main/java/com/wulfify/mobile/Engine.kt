package com.wulfify.mobile

import android.app.Application
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

// The playback brain. When this phone is the output it drives ExoPlayer itself. When another device is
// the output it mirrors that device (track, position, queue, volume, shuffle, repeat) and sends it commands.
object Engine {
    lateinit var app: Application
    lateinit var player: ExoPlayer

    // ---- what the screens show ----
    var current by mutableStateOf<Track?>(null)
    var isPlaying by mutableStateOf(false)
    var posShown by mutableStateOf(0.0)
    var duration by mutableStateOf(0.0)
    var queueList by mutableStateOf(listOf<Track>())
    var volume by mutableStateOf(1f)
    var shuffle by mutableStateOf(false)
    var repeatOne by mutableStateOf(false)
    var repeatAll by mutableStateOf(false)
    var devices by mutableStateOf(listOf<SessionInfo>())
    var followId by mutableStateOf<String?>(null)
    var toastMsg by mutableStateOf<String?>(null)

    val following: Boolean get() = followId != null
    val followed: SessionInfo? get() = devices.firstOrNull { it.deviceId == followId }
    val outputName: String get() = followed?.deviceName ?: "This device"

    // ---- local queue ----
    private var context: List<Track> = emptyList()
    private var order: MutableList<Track> = mutableListOf()
    private var idx = 0
    private val upNext = mutableListOf<Track>()
    private val history = ArrayDeque<Track>()

    private var pinned = false
    private val holds = HashMap<String, Long>()
    private var reportedItem: String? = null
    private var lastReport = 0L
    private var lastPos = 0.0
    private var fadeFactor = 1f
    private var mapSrc: List<Track>? = null
    private var map: Map<String, Track> = emptyMap()

    // ---- play history, for a shuffle that brings up recent and often played songs less ----
    private var plays: HashMap<String, Pair<Int, Long>>? = null
    private var playsDirty = false
    private var playsSaved = 0L

    private fun playsMap(): HashMap<String, Pair<Int, Long>> {
        plays?.let { return it }
        val m = HashMap<String, Pair<Int, Long>>()
        runCatching {
            val o = org.json.JSONObject(java.io.File(app.filesDir, "plays.json").readText())
            for (k in o.keys()) {
                val a = o.getJSONArray(k)
                m[k] = a.getInt(0) to a.getLong(1)
            }
        }
        plays = m
        return m
    }

    private fun notePlayed(t: Track) {
        val m = playsMap()
        val old = m[t.key]
        m[t.key] = ((old?.first ?: 0) + 1) to Store.nowSecs()
        playsDirty = true
    }

    private fun savePlays(force: Boolean = false) {
        if (!playsDirty) return
        val now = System.currentTimeMillis()
        if (!force && now - playsSaved < 30_000) return
        playsSaved = now
        playsDirty = false
        val snap = HashMap(playsMap())
        Store.scope.launch(kotlinx.coroutines.Dispatchers.IO) {
            runCatching {
                val o = org.json.JSONObject()
                snap.forEach { (k, v) -> o.put(k, org.json.JSONArray().put(v.first).put(v.second)) }
                java.io.File(app.filesDir, "plays.json").writeText(o.toString())
            }
        }
    }

    // A random order over the whole list (fresh every time), where songs played recently or very often
    // tend to come later. Every song still comes up once.
    fun weightedShuffle(list: List<Track>): List<Track> {
        if (list.size < 2) return list.toList()
        val m = playsMap()
        val now = Store.nowSecs()
        val rnd = java.util.concurrent.ThreadLocalRandom.current()
        return list.map { t ->
            val (count, last) = m[t.key] ?: (0 to 0L)
            val hours = if (last > 0) ((now - last).coerceAtLeast(0)).toDouble() / 3600.0 else 1.0e6
            val recency = (hours / (hours + 12.0)).coerceIn(0.08, 1.0)
            val often = 1.0 / (1.0 + Math.log1p(count.toDouble()) * 0.35)
            val w = (recency * often).coerceAtLeast(0.02)
            val u = rnd.nextDouble().coerceAtLeast(1e-12)
            Math.pow(u, 1.0 / w) to t
        }.sortedByDescending { it.first }.map { it.second }
    }

    fun toast(m: String) {
        Store.scope.launch {
            toastMsg = m
            delay(3200)
            if (toastMsg == m) toastMsg = null
        }
    }

    private fun hold(k: String, ms: Long = 1500) { holds[k] = System.currentTimeMillis() + ms }
    private fun held(k: String) = (holds[k] ?: 0L) > System.currentTimeMillis()

    private val musicAttrs = AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MUSIC).build()

    // A player for this phone. Only the main player takes audio focus: the one fading out during a
    // crossfade gives it up, or the new song taking focus would pause it.
    private fun newPlayer(main: Boolean): ExoPlayer {
        val p = ExoPlayer.Builder(app, MusicRenderers(app))
            .setAudioAttributes(musicAttrs, main)
            .setHandleAudioBecomingNoisy(true)
            .build()
        p.skipSilenceEnabled = Store.settings.skipSilence
        if (main) p.addListener(listener)
        return p
    }

    private val listener = object : Player.Listener {
        override fun onPlaybackStateChanged(state: Int) {
            if (state == Player.STATE_ENDED && !following) onEnded()
        }
        override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) { if (!following) { isPlaying = playWhenReady; syncReport(true) } }
        override fun onPlayerError(error: PlaybackException) { onTrouble(error) }
    }

    // A song that can't be played. It used to be skipped after a moment, and when the cause was the
    // connection (a long pause, the phone just waking up, music just moved here from the PC) the next song
    // failed the same way, and the next: the player ran through the list without playing anything.
    // Now the same song is tried again at the same place. Only then:
    //  - server can't be reached: go on with a downloaded song if there is one, otherwise stop here, paused,
    //    so Play carries on with this song later;
    //  - broken song: skip it, but never more than twice in a row.
    private var tries = 0
    private var triesKey: String? = null
    private var skipRun = 0
    private var goodMs = 0L

    private fun onTrouble(error: PlaybackException) {
        val c = current ?: return
        if (following) return
        val pos = if (posShown > 1.0 && (c.dur <= 0 || posShown < c.dur - 2.0)) posShown else 0.0
        val network = error.errorCode in 2000..2999 && c.isRemote && c.key !in Store.downloaded
        if (triesKey != c.key) { triesKey = c.key; tries = 0 }
        goodMs = 0L
        if (tries < (if (network) 3 else 1)) {
            tries++
            val wait = if (network) 600L * tries else 300L
            val failed = player
            Store.scope.launch {
                delay(wait)
                // Paused, skipped or moved to another device in the meantime: leave it.
                if (following || current?.key != c.key || player !== failed || !player.playWhenReady || player.playerError == null) return@launch
                startTrack(c, pos, true)
            }
            return
        }
        if (network) {
            serverDown = true
            if (nextPlayableOffline()) {
                toast("Server can't be reached: playing downloaded songs only")
                next(true, keepOffline = true)
                return
            }
            stopOn(c, pos, "Server can't be reached. Press play to try again.")
            return
        }
        skipRun++
        if (skipRun <= 2 && hasNext()) { toast("Skipped a song that can't be played: ${c.title}"); next(true); return }
        stopOn(c, pos, "Cannot play this song: ${error.errorCodeName}")
    }

    // Stays on this song, paused at this place.
    private fun stopOn(c: Track, pos: Double, why: String) {
        skipRun = 0
        tries = 0
        dropTail()
        player.playWhenReady = false
        isPlaying = false
        if (current?.key == c.key) posShown = pos
        toast(why)
        syncReport(true)
    }

    private fun nextPlayableOffline(): Boolean =
        upNext.any { playableOffline(it) } || order.drop(idx + 1).any { playableOffline(it) }

    fun init(a: Application) {
        app = a
        AudioCache.init(a)
        player = newPlayer(true)
        shuffle = Store.settings.shuffle
        repeatOne = Store.settings.repeatOne
        repeatAll = Store.settings.repeatAll && !repeatOne
        startVolumeSync(a)
        applySettings()
        Store.scope.launch { ticker() }
        Store.scope.launch { fadeLoop() }
        PlayerWidget.start(a)
        Store.scope.launch { delay(1800); restoreLast() }
        Sync.ensureStarted()
    }

    fun applySettings() {
        if (!::player.isInitialized) return
        player.skipSilenceEnabled = Store.settings.skipSilence
        applyVolume()
    }

    // The volume is the phone's own media volume (like Spotify): the slider, the phone's volume keys and
    // the PC all change the same thing. The player itself only applies fades and same-loudness.
    private fun applyVolume() {
        val g = if (Store.settings.normalize) (current?.gain ?: 1f).coerceIn(0.2f, 1f) else 1f
        player.volume = (g * fadeFactor).coerceIn(0f, 1f)
    }

    private lateinit var audio: android.media.AudioManager
    private var volMax = 15
    private var volIndexSet = -1 // the step this app last set, so its own change isn't sent back

    private fun systemIndex(): Int = runCatching { audio.getStreamVolume(android.media.AudioManager.STREAM_MUSIC) }.getOrDefault(0)
    private fun systemLevel(): Float = systemIndex().toFloat() / volMax

    // Sets the phone's media volume (nearest step); no volume panel when the change came from elsewhere.
    private fun setSystemVolume(v: Float, showPanel: Boolean = false) {
        if (!::audio.isInitialized) return
        val i = Math.round(v.coerceIn(0f, 1f) * volMax)
        volIndexSet = i
        if (i != systemIndex()) runCatching {
            audio.setStreamVolume(android.media.AudioManager.STREAM_MUSIC, i, if (showPanel) android.media.AudioManager.FLAG_SHOW_UI else 0)
        }
    }

    // The phone's volume changed (volume keys, the volume panel, Bluetooth, or this app).
    private fun onSystemVolume() {
        val i = systemIndex()
        if (i == volIndexSet) return
        volIndexSet = i
        val v = i.toFloat() / volMax
        volume = v
        if (following) {
            // Controlling another device: the phone's volume keys change that device's volume.
            followed?.let { Sync.control(it.sessionId, Action.Volume(v)) }
            hold("volume", 1500)
        } else syncReport(true)
    }

    private fun startVolumeSync(a: Application) {
        audio = a.getSystemService(Context.AUDIO_SERVICE) as android.media.AudioManager
        volMax = runCatching { audio.getStreamMaxVolume(android.media.AudioManager.STREAM_MUSIC) }.getOrDefault(15).coerceAtLeast(1)
        volIndexSet = systemIndex()
        volume = systemLevel()
        val h = android.os.Handler(android.os.Looper.getMainLooper())
        a.contentResolver.registerContentObserver(android.provider.Settings.System.CONTENT_URI, true,
            object : android.database.ContentObserver(h) { override fun onChange(selfChange: Boolean) { onSystemVolume() } })
        val r = object : android.content.BroadcastReceiver() {
            override fun onReceive(c: Context, i: Intent) { h.post { onSystemVolume() } }
        }
        val f = android.content.IntentFilter("android.media.VOLUME_CHANGED_ACTION")
        if (android.os.Build.VERSION.SDK_INT >= 33) {
            a.registerReceiver(r, f, Context.RECEIVER_NOT_EXPORTED)
        } else {
            @Suppress("UnspecifiedRegisterReceiverFlag")
            a.registerReceiver(r, f)
        }
    }

    // ---- lookups ----
    fun lookup(key: String): Track? {
        if (mapSrc !== Store.tracks) { map = Store.tracks.associateBy { it.key }; mapSrc = Store.tracks }
        return map[key]
    }

    // Jellyfin ids can come with or without dashes and in any case, so also match them loosely.
    private var nmap: Map<String, Track> = emptyMap()
    private var nmapSrc: Any? = null
    private fun nid(x: String) = x.replace("-", "").lowercase()
    private fun byNorm(sid: String, id: String): Track? {
        if (nmapSrc !== Store.tracks) {
            nmap = Store.tracks.filter { it.kind == "jf" }.associateBy { "${it.serverId}:${nid(it.itemId)}" }
            nmapSrc = Store.tracks
        }
        return nmap["$sid:${nid(id)}"]
    }

    private fun resolveItem(itemId: String, f: SessionInfo? = null): Track? {
        val s = Store.firstJellyfin() ?: return null
        return lookup("jf:${s.id}:$itemId") ?: byNorm(s.id, itemId) ?: f?.let {
            Track("jf:${s.id}:$itemId", it.title, it.artist, it.album, "", "", "", it.duration, 0, "", itemId, 1f)
        }
    }

    // ---- resume where the last session left off ----
    private var lastSaved = 0L

    private fun saveResume() {
        val c = current ?: return
        if (following) return
        val now = System.currentTimeMillis()
        if (now - lastSaved < 5000) return
        lastSaved = now
        app.getSharedPreferences("wulfify_resume", 0).edit()
            .putString("key", c.key).putString("pos", posShown.toString())
            .putString("queue", upNext.joinToString("\n") { it.key }).apply()
    }

    // Puts the last song back, paused at the place where it stopped, with the songs that were queued by hand.
    private fun restoreLast(play: Boolean = false): Boolean {
        if (current != null || following) return false
        if (!play && devices.any { it.itemId != null && !it.paused }) return false
        val p = app.getSharedPreferences("wulfify_resume", 0)
        val key = p.getString("key", null) ?: return false
        val t = lookup(key) ?: return false
        val pos = p.getString("pos", "0")?.toDoubleOrNull() ?: 0.0
        val q = (p.getString("queue", "") ?: "").split("\n").filter { it.isNotEmpty() }.mapNotNull { lookup(it) }
        val all = Store.tracks
        context = all
        if (shuffle) {
            order = (listOf(t) + weightedShuffle(all.filter { it.key != t.key })).toMutableList()
            idx = 0
        } else {
            order = all.toMutableList()
            idx = all.indexOfFirst { it.key == t.key }.coerceAtLeast(0)
        }
        upNext.clear()
        upNext.addAll(q)
        history.clear()
        startTrack(t, if (pos > 2.0 && pos < t.dur - 2.0) pos else 0.0, play = play)
        return true
    }

    // Play from a widget when nothing is loaded yet: carry on from the last song and position (with its
    // queue), or start something. Prefers downloaded songs, which play without the server.
    fun resumeOrStart() {
        if (current != null) { playPause(true); return }
        if (restoreLast(play = true)) return
        val all = Store.tracks
        if (all.isEmpty()) return
        val dl = all.filter { !it.isRemote || it.key in Store.downloaded }
        playList(all, (dl.ifEmpty { all }).random())
    }

    // ---- ticker: position, fades, progress reports ----
    // While following another device: the shown position runs on its own clock and is only corrected
    // when it drifts more than a second and a half from what the server says, so the bar does not jump
    // every time a report arrives a little early or late.
    private var smoothItem: String? = null
    private var smoothAt = 0L

    private fun smoothFollow(f: SessionInfo) {
        val now = System.currentTimeMillis()
        val target = f.positionNow()
        val running = f.itemId != null && !f.paused
        val ahead = if (running && smoothAt > 0) posShown + (now - smoothAt) / 1000.0 else posShown
        smoothAt = now
        val snap = f.itemId != smoothItem || !running || kotlin.math.abs(ahead - target) > 1.5
        smoothItem = f.itemId
        var p = if (snap) target else ahead
        if (f.duration > 0) p = p.coerceAtMost(f.duration)
        posShown = p.coerceAtLeast(0.0)
    }

    private suspend fun ticker() {
        while (true) {
            // Five times a second while something plays or is followed; once a second when idle.
            delay(if (following || player.playWhenReady) 200 else 1000)
            savePlays()
            if (following) {
                val f = followed
                if (f != null && !held("seek")) smoothFollow(f)
            } else {
                if (current != null) {
                    // After an error the player can fall back to 0: the place reached is kept for the retry.
                    if (player.playerError == null) posShown = player.currentPosition / 1000.0
                    lastPos = posShown
                    // Eight seconds of real playing: the trouble is over.
                    if (player.playWhenReady && player.playbackState == Player.STATE_READY) {
                        goodMs += 200
                        if (goodMs >= 8000) { tries = 0; skipRun = 0 }
                    }
                    val d = if (player.duration > 0) player.duration / 1000.0 else (current?.dur ?: 0.0)
                    duration = d
                    countListen()
                    if (player.playWhenReady) ensureService()
                }
                syncReport(false)
                saveResume()
            }
            PlayerWidget.tick(app)
            runCatching { DiscordPresence.update() }
        }
    }

    // ---- crossfade (same as the desktop app) ----
    // Near the end of a song the next one starts on a fresh player and fades in while this one keeps
    // playing and fades out, so the two overlap. Runs every 30 ms while fading so the volume moves
    // smoothly (the old fade stepped five times a second, which could be heard as a stutter).
    private var tail: ExoPlayer? = null
    private var tailAt = 0L
    private var tailFrom = 1f
    private var fadeInAt = 0L
    private var crossedKey: String? = null
    private var crossing = false

    private fun fadeMs() = (Store.settings.fadeSecs * 1000f).toLong().coerceAtLeast(500L)

    private suspend fun fadeLoop() {
        while (true) {
            val busy = tail != null || fadeInAt > 0L || nearEnd()
            delay(if (busy) 30 else 250)
            try { fadeStep() } catch (_: Exception) {}
        }
    }

    private fun nearEnd(): Boolean {
        if (following || current == null || !player.playWhenReady) return false
        val d = player.duration
        return d > 0 && d - player.currentPosition < fadeMs() + 1500
    }

    private fun canCross(): Boolean =
        !repeatOne && (hasNext() || (repeatAll && order.isNotEmpty()))

    private fun fadeStep() {
        val now = System.currentTimeMillis()
        val ms = fadeMs()
        // The song fading out.
        tail?.let { t ->
            val k = ((now - tailAt).toFloat() / ms).coerceIn(0f, 1f)
            t.volume = (tailFrom * (1f - k)).coerceIn(0f, 1f)
            if (k >= 1f || t.playbackState == Player.STATE_ENDED || t.playbackState == Player.STATE_IDLE) dropTail()
        }
        if (following || current == null) return
        val d = player.duration
        val pos = player.currentPosition
        var f = 1f
        // The song fading in.
        if (fadeInAt > 0L) {
            val k = ((now - fadeInAt).toFloat() / ms).coerceIn(0f, 1f)
            f = k
            if (k >= 1f) fadeInAt = 0L
        }
        val on = Store.settings.fade && player.playWhenReady && d > ms * 2
        if (on && d - pos <= ms && tail == null) {
            if (canCross() && crossedKey != loadedKey) { crossfade(); return }
            // Last song: fade out to the end.
            if (!canCross()) f = minOf(f, ((d - pos).toFloat() / ms).coerceIn(0f, 1f))
        }
        if (kotlin.math.abs(f - fadeFactor) > 0.005f || (f == 1f && fadeFactor != 1f)) { fadeFactor = f; applyVolume() }
    }

    private fun crossfade() {
        crossedKey = loadedKey
        val old = player
        old.removeListener(listener)
        old.setAudioAttributes(musicAttrs, false)
        dropTail()
        tail = old
        tailAt = System.currentTimeMillis()
        tailFrom = old.volume
        player = newPlayer(true)
        PlaybackService.playerChanged()
        crossing = true
        fadeInAt = System.currentTimeMillis()
        fadeFactor = 0f
        try {
            if (repeatAll && upNext.isEmpty() && idx + 1 >= order.size && order.isNotEmpty()) restartList() else next(true)
        } finally { crossing = false }
        fadeInAt = System.currentTimeMillis()
        applyVolume()
    }

    // Stops the song that was fading out (also when the user skips, pauses or seeks).
    private fun dropTail() {
        val t = tail ?: return
        tail = null
        try { t.stop(); t.release() } catch (_: Exception) {}
    }

    // ---- reporting to the server so other devices can follow this one ----
    private fun makeReport(): Report? {
        val t = current ?: return null
        val s = Store.firstJellyfin() ?: return null
        if (t.kind != "jf" || t.serverId != s.id) return null
        // Only the next few songs are reported: the whole library would make every report huge.
        val q = (listOf(t) + queueList.take(60)).filter { it.kind == "jf" && it.serverId == s.id }.map { it.itemId }
        return Report(t.itemId, player.currentPosition / 1000.0, !player.playWhenReady, volume, repeatOne, shuffle, q, repeatAll)
    }

    private fun syncReport(force: Boolean) {
        if (following || !Sync.connected) return
        val r = makeReport()
        val now = System.currentTimeMillis()
        if (r == null) {
            reportedItem?.let { Sync.stopped(it, lastPos) }
            reportedItem = null
            return
        }
        if (reportedItem == r.item) {
            if (force || now - lastReport >= 2500) { Sync.progress(r); lastReport = now }
        } else {
            reportedItem?.let { Sync.stopped(it, lastPos) }
            Sync.start(r)
            reportedItem = r.item
            lastReport = now
        }
    }

    private fun stopReporting() {
        reportedItem?.let { Sync.stopped(it, lastPos) }
        reportedItem = null
    }

    // ---- playing here ----
    private fun rebuildQueue() { if (!following) queueList = upNext + order.drop(idx + 1) }

    private fun hasNext() = upNext.isNotEmpty() || idx + 1 < order.size

    // Set when a stream fails because the server can't be reached; cleared once the server is back.
    private var serverDown = false
    private fun playableOffline(t: Track) = !t.isRemote || t.key in Store.downloaded

    // The song loaded in this phone's player (current can show another device's song while following).
    private var loadedKey: String? = null

    // The song being listened to now, for Your Wrapped. Only time actually played counts.
    private var listen: Stats.Listen? = null

    fun finishListen() {
        listen?.let { Stats.finish(it) }
        listen = null
    }

    private fun countListen() {
        val l = listen ?: return
        if (!player.playWhenReady || player.playbackState != Player.STATE_READY) { l.lastPos = posShown; return }
        val d = posShown - l.lastPos
        if (d > 0 && d < 2.0) l.secs += d
        l.lastPos = posShown
    }

    private fun startTrack(t: Track, pos: Double = 0.0, play: Boolean = true) {
        goodMs = 0L
        val uri = Media.streamUri(t)
        if (uri == null) { toast("Track is not available"); return }
        finishListen()
        loadedKey = t.key
        listen = Stats.Listen(t.key, t.title, t.artist, t.album, t.dur).also { it.lastPos = pos }
        current = t
        duration = t.dur
        posShown = pos
        if (!crossing) { dropTail(); fadeInAt = 0L; fadeFactor = 1f }
        val md = MediaMetadata.Builder().setTitle(t.title).setArtist(t.artist).setAlbumTitle(t.album)
            .setArtworkUri(Media.cover(t, 600)?.let { Uri.parse(it) }).build()
        val item = MediaItem.Builder().setUri(uri).setMediaMetadata(md).build()
        val src = AudioCache.source(item, t.key, uri.startsWith("http"))
        if (src != null) player.setMediaSource(src, (pos * 1000).toLong())
        else player.setMediaItem(item, (pos * 1000).toLong())
        player.prepare()
        player.playWhenReady = play
        isPlaying = play
        applyVolume()
        rebuildQueue()
        if (play) notePlayed(t)
        // Lyrics for this song and the next are fetched in the background and saved, so opening them is instant.
        Lyrics.prefetch(t)
        queueList.firstOrNull()?.let { Lyrics.prefetch(it) }
        ensureService()
        syncReport(true)
    }

    // The playback service holds the media session that the notification, the lock screen and home
    // screen widgets read. Android stops it a while after playback is paused, and pressing play again
    // inside the app did not start it again, so music played with no session: widgets showed nothing
    // (online they hid it by reading Jellyfin instead). Every start of playback now makes sure it runs.
    private var serviceTryAt = 0L
    fun ensureService() {
        if (PlaybackService.running) return
        val now = System.currentTimeMillis()
        if (now - serviceTryAt < 3000) return
        serviceTryAt = now
        runCatching { app.startService(Intent(app, PlaybackService::class.java)) }
    }

    // Leaves "following" mode so this phone is the output again.
    private fun becomeOutput(stopRemote: Boolean = true) {
        val f = followed
        if (followId != null) {
            if (stopRemote && f != null && f.itemId != null && !f.paused) Sync.control(f.sessionId, Action.Stop)
            followId = null
            pinned = false
        }
    }

    fun playList(list: List<Track>, start: Track?, forceShuffle: Boolean? = null) {
        if (list.isEmpty()) return
        // While another device is the output, a song picked here starts on that device.
        val f = followed
        val srv = Store.firstJellyfin()
        if (following && f != null && srv != null && (start == null || (start.kind == "jf" && start.serverId == srv.id))) {
            val shuf = forceShuffle ?: shuffle
            if (forceShuffle != null && forceShuffle != shuffle) { Sync.control(f.sessionId, Action.Shuffle(forceShuffle)); shuffle = forceShuffle; hold("shuffle", 3000) }
            val base = if (start != null) {
                if (shuf) listOf(start) + weightedShuffle(list.filter { it.key != start.key })
                else list.drop(list.indexOfFirst { it.key == start.key }.coerceAtLeast(0))
            } else if (shuf) weightedShuffle(list) else list
            // The whole list: another Wulfify gets all of it, other players the first 100 (see Sync).
            val ids = base.filter { it.kind == "jf" && it.serverId == srv.id }.map { it.itemId }
            if (ids.isNotEmpty()) {
                Sync.control(f.sessionId, Action.Play(ids, 0, 0.0, "PlayNow"))
                (start ?: base.firstOrNull())?.let { current = it; duration = it.dur }
                posShown = 0.0
                isPlaying = true
                hold("pause", 3000)
                hold("seek", 2500)
                return
            }
        }
        becomeOutput()
        if (forceShuffle != null) setShuffleLocalFlag(forceShuffle)
        context = list
        if (shuffle) {
            val rest = weightedShuffle(list.filter { it.key != start?.key })
            order = (if (start != null) listOf(start) + rest else rest).toMutableList()
            idx = 0
        } else {
            order = list.toMutableList()
            idx = if (start != null) list.indexOfFirst { it.key == start.key }.coerceAtLeast(0) else 0
        }
        upNext.clear()
        history.clear()
        startTrack(order[idx])
    }

    // True when this list is the one that is playing, so its big button shows "pause" while every
    // other list shows "play" and starts itself with one tap.
    fun playingList(list: List<Track>): Boolean {
        if (!isPlaying) return false
        val c = current ?: return false
        if (following) return list.any { it.key == c.key }
        if (context.size != list.size) return false
        val keys = context.mapTo(HashSet()) { it.key }
        return list.all { it.key in keys }
    }

    // This list is the one loaded here, playing or paused (so its play button resumes instead of restarting).
    fun loadedList(list: List<Track>): Boolean {
        val c = current ?: return false
        if (following) return list.any { it.key == c.key }
        if (context.isEmpty() || context.size != list.size) return false
        val keys = context.mapTo(HashSet()) { it.key }
        return list.all { it.key in keys }
    }

    // The list that is playing was sorted differently on screen: with shuffle off, the songs still to come
    // follow the new order from the current song down.
    fun followSort(list: List<Track>) {
        if (following || context.isEmpty() || context.size != list.size) return
        if (context.zip(list).all { (a, b) -> a.key == b.key }) return
        val keys = context.mapTo(HashSet()) { it.key }
        if (!list.all { it.key in keys }) return
        context = list
        if (!shuffle) {
            val cur = current
            order = list.toMutableList()
            idx = if (cur != null) list.indexOfFirst { it.key == cur.key }.coerceAtLeast(0) else 0
            rebuildQueue()
            syncReport(true)
        }
    }

    fun playAll() { playList(Store.tracks, null) }

    // Play with nothing loaded: the last song if it is known, otherwise a random one.
    fun playLastOrRandom() {
        val all = Store.tracks
        if (all.isEmpty()) return
        val key = app.getSharedPreferences("wulfify_resume", 0).getString("key", null)
        val t = key?.let { lookup(it) } ?: all.random()
        playList(all, t)
    }

    fun playQueueNext(list: List<Track>) {
        if (list.isEmpty()) return
        if (following) {
            val ids = list.filter { it.kind == "jf" }.map { it.itemId }
            followed?.let { f -> if (ids.isNotEmpty()) Sync.control(f.sessionId, Action.Play(ids, 0, 0.0, "PlayNext")) }
        } else {
            upNext.addAll(0, list)
            rebuildQueue()
        }
        toast(if (list.size == 1) "Playing next" else "${list.size} songs play next")
    }

    fun addToQueue(list: List<Track>) {
        if (list.isEmpty()) return
        if (following) {
            val ids = list.filter { it.kind == "jf" }.map { it.itemId }
            followed?.let { f -> if (ids.isNotEmpty()) Sync.control(f.sessionId, Action.Play(ids, 0, 0.0, "PlayLast")) }
        } else {
            upNext.addAll(list)
            if (current == null) { next(false) } else rebuildQueue()
        }
        toast(if (list.size == 1) "Added to queue" else "${list.size} songs added to queue")
    }

    // Drag to reorder: moves one song of the queue to a new place. Songs keep the order shown on screen;
    // the number of songs queued by hand stays the same.
    fun moveInQueue(from: Int, to: Int) {
        if (following || from == to) return
        val combined = (upNext + order.drop(idx + 1)).toMutableList()
        if (from !in combined.indices || to !in combined.indices) return
        val item = combined.removeAt(from)
        combined.add(to, item)
        val manual = upNext.size
        val head = order.take(idx + 1)
        order = (head + combined.drop(manual)).toMutableList()
        upNext.clear()
        upNext.addAll(combined.take(manual))
        rebuildQueue()
        syncReport(true)
    }

    fun removeFromQueue(i: Int) {
        if (following || i !in queueList.indices) return
        if (i < upNext.size) upNext.removeAt(i) else {
            val j = idx + 1 + (i - upNext.size)
            if (j in order.indices) order.removeAt(j)
        }
        rebuildQueue()
    }

    // Plays a song of the queue and takes it out of its old place so it does not play again soon.
    fun playFromQueue(i: Int) {
        if (i !in queueList.indices) return
        if (following) {
            val f = followed ?: return
            val ids = queueList.drop(i).filter { it.kind == "jf" }.map { it.itemId }
            if (ids.isNotEmpty()) Sync.control(f.sessionId, Action.Play(ids, 0, 0.0, "PlayNow"))
            hold("pause")
            return
        }
        val t: Track
        if (i < upNext.size) {
            t = upNext.removeAt(i)
            current?.let { history.addLast(it) }
        } else {
            val j = idx + 1 + (i - upNext.size)
            t = order.removeAt(j)
            current?.let { history.addLast(it) }
            order.add(idx + 1, t)
            idx += 1
        }
        startTrack(t)
    }

    fun next(auto: Boolean = false, keepOffline: Boolean = false) {
        if (following) {
            followed?.let { Sync.control(it.sessionId, Action.Next) }
            hold("pause")
            return
        }
        if (Sync.connected && !keepOffline) serverDown = false
        var n: Track? = if (upNext.isNotEmpty()) upNext.removeAt(0) else if (idx + 1 < order.size) { idx += 1; order[idx] } else null
        // Offline: skip songs that can't play without the server.
        while (serverDown && n != null && !playableOffline(n)) {
            n = if (upNext.isNotEmpty()) upNext.removeAt(0) else if (idx + 1 < order.size) { idx += 1; order[idx] } else null
        }
        // The Next button at the end of the list carries on from the top (like the desktop app).
        if (n == null && !auto && order.isNotEmpty()) { restartList(); return }
        if (n == null) {
            if (auto) { player.pause(); player.seekTo(0); isPlaying = false; posShown = 0.0; syncReport(true) }
            return
        }
        current?.let { history.addLast(it) }
        startTrack(n)
    }

    fun prev() {
        if (following) {
            followed?.let { Sync.control(it.sessionId, Action.Prev) }
            hold("pause")
            return
        }
        if (player.currentPosition > 3000 || history.isEmpty()) { seekTo(0.0); return }
        val p = history.removeLast()
        // The song being left goes to the top of the queue, so it shows as next up and Next returns to it
        // (same as the desktop app). The place in the list stays where it was.
        current?.let { c -> if (upNext.firstOrNull()?.key != c.key && c.key != p.key) upNext.add(0, c) }
        startTrack(p)
    }

    // End of a song: repeat this song, or the next one. At the end of the list, "repeat list" starts it
    // again (reshuffled when shuffle is on); otherwise playback stops.
    private fun onEnded() {
        if (repeatOne) { crossedKey = null; player.seekTo(0); player.play(); return }
        if (repeatAll && upNext.isEmpty() && idx + 1 >= order.size && order.isNotEmpty()) { restartList(); return }
        next(true)
    }

    // Starts the list from the top again; a fresh shuffle when shuffle is on.
    private fun restartList() {
        val base = if (context.isNotEmpty()) context else order.toList()
        if (base.isEmpty()) return
        val cur = current
        order = if (shuffle) {
            // Avoid playing the song that just ended straight away again.
            val sh = weightedShuffle(base).toMutableList()
            if (sh.size > 1 && sh[0].key == cur?.key) sh.add(sh.removeAt(0))
            sh
        } else base.toMutableList()
        cur?.let { history.addLast(it) }
        idx = 0
        startTrack(order[0])
    }

    // ---- controls that work in both modes ----
    fun playPause(play: Boolean) {
        if (following) {
            val f = followed ?: return
            Sync.control(f.sessionId, if (play) Action.Unpause else Action.Pause)
            isPlaying = play
            hold("pause")
            return
        }
        if (current == null) { if (play) playLastOrRandom(); return }
        // The song shown can differ from the one loaded in the player: after following another device that
        // then went away, the phone still shows that device's song. Play then started the old song that
        // was still loaded here. Now it carries on with the song shown, from where it was.
        val c = current
        if (play && c != null && c.key != loadedKey) { resumeShown(c); return }
        // After a long pause the server can drop the stream, and the player stops with an error. Play then
        // used to fail and the error skipped to the next song. Now the same song is loaded again and carries
        // on from where it was paused.
        if (play && c != null && (player.playbackState == Player.STATE_IDLE || player.playerError != null)) {
            tries = 0
            startTrack(c, if (posShown > 1.0 && (c.dur <= 0 || posShown < c.dur - 2.0)) posShown else 0.0, true)
            return
        }
        if (play) { ensureService(); tries = 0 } else dropTail()
        player.playWhenReady = play
        isPlaying = play
        syncReport(true)
    }

    fun togglePlay() = playPause(!isPlaying)

    // Starts the shown song here, at the shown position, followed by the queue that was shown with it.
    private fun resumeShown(c: Track) {
        val rest = queueList.filter { it.key != c.key }
        context = listOf(c) + rest
        order = context.toMutableList()
        idx = 0
        upNext.clear()
        startTrack(c, if (posShown > 1.0 && (c.dur <= 0 || posShown < c.dur - 2.0)) posShown else 0.0, true)
    }

    fun seekTo(secs: Double) {
        val s = secs.coerceAtLeast(0.0)
        if (following) {
            val f = followed ?: return
            Sync.control(f.sessionId, Action.Seek(s))
            posShown = s
            hold("seek", 1200)
            return
        }
        dropTail()
        if (s * 1000 < player.duration - fadeMs()) crossedKey = null
        player.seekTo((s * 1000).toLong())
        posShown = s
        syncReport(true)
    }

    fun changeVolume(v: Float) {
        val x = v.coerceIn(0f, 1f)
        volume = x
        setSystemVolume(x)
        if (following) {
            followed?.let { Sync.control(it.sessionId, Action.Volume(x)) }
            hold("volume", 1500)
        } else {
            syncReport(true)
        }
    }

    private fun setShuffleLocalFlag(on: Boolean) {
        shuffle = on
        Store.updateSettings { it.copy(shuffle = on) }
    }

    fun changeShuffle(on: Boolean) {
        if (following) {
            followed?.let { Sync.control(it.sessionId, Action.Shuffle(on)) }
            shuffle = on
            hold("shuffle")
            return
        }
        setShuffleLocalFlag(on)
        val cur = current
        if (cur != null && order.isNotEmpty()) {
            if (on) {
                // Shuffles the whole list that is playing, not only the songs still to come.
                val pool = if (context.isNotEmpty()) context else order
                order = (listOf(cur) + weightedShuffle(pool.filter { it.key != cur.key })).toMutableList()
                idx = 0
            } else {
                order = context.toMutableList()
                idx = order.indexOfFirst { it.key == cur.key }.coerceAtLeast(0)
            }
            rebuildQueue()
        }
        syncReport(true)
    }

    fun toggleShuffle() = changeShuffle(!shuffle)

    // 0 = off, 1 = whole list, 2 = this song.
    val repeatMode: Int get() = if (repeatOne) 2 else if (repeatAll) 1 else 0

    fun setRepeatMode(mode: Int) {
        val m = mode.coerceIn(0, 2)
        if (following) {
            followed?.let { Sync.control(it.sessionId, Action.Repeat(m)) }
            repeatOne = m == 2
            repeatAll = m == 1
            hold("repeat")
            return
        }
        repeatOne = m == 2
        repeatAll = m == 1
        Store.updateSettings { it.copy(repeatOne = repeatOne, repeatAll = repeatAll) }
        syncReport(true)
    }

    // Off -> repeat the list -> repeat this song -> off (same as the desktop app).
    fun toggleRepeat() = setRepeatMode((repeatMode + 1) % 3)

    // ---- devices ----
    // Queues other Wulfify devices shared directly: device id -> (current item, the ids that follow).
    private val peerQueues = HashMap<String, Pair<String, List<String>>>()

    // Where the server did not pass the queue on, use the one the playing device shared.
    private fun withPeerQueues(list: List<SessionInfo>): List<SessionInfo> = list.map { d ->
        val pq = peerQueues[d.deviceId]
        if (d.queue.size >= 2 || pq == null || d.itemId == null || nid(pq.first) != nid(d.itemId)) d else d.copy(queue = pq.second)
    }

    fun onPeerQueue(device: String, item: String, ids: List<String>) {
        peerQueues[device] = item to ids
        devices = withPeerQueues(devices)
        if (following) mirror()
    }

    private val deviceSeen = HashMap<String, Long>()

    fun onSessions(list0: List<SessionInfo>) {
        // A device that blinks out of one list for a moment stays visible for a few seconds, so the device menu does not flicker.
        val now0 = System.currentTimeMillis()
        list0.forEach { deviceSeen[it.deviceId] = now0 }
        val kept = devices.filter { o -> list0.none { it.deviceId == o.deviceId } && now0 - (deviceSeen[o.deviceId] ?: 0L) < 10_000 }
        val list = withPeerQueues(list0 + kept)
        devices = list
        val playingNow = list.firstOrNull { it.itemId != null && !it.paused && it.isAudio }
        if (followId != null) {
            val f = followed
            if (f == null) {
                followId = null; pinned = false; isPlaying = false
            } else {
                if (!pinned && (f.itemId == null || f.paused) && playingNow != null && playingNow.deviceId != f.deviceId) followId = playingNow.deviceId
                mirror()
            }
        } else if (!player.playWhenReady && playingNow != null) {
            startFollowing(playingNow.deviceId, false)
        }
    }

    private fun startFollowing(deviceId: String, pin: Boolean) {
        followId = deviceId
        pinned = pin
        if (player.playWhenReady) player.pause()
        dropTail()
        stopReporting()
        mirror()
    }

    // Shows what the followed device is playing.
    private fun mirror() {
        val f = followed ?: return
        val t = f.itemId?.let { resolveItem(it, f) }
        if (t != null) current = t
        if (!held("pause")) isPlaying = f.itemId != null && !f.paused
        duration = if (f.duration > 0) f.duration else (t?.dur ?: duration)
        // The other device's volume shows here and becomes the phone's media volume too.
        if (!held("volume")) f.volume?.let { if (kotlin.math.abs(it - volume) > 0.004f) { volume = it; setSystemVolume(it) } }
        if (!held("shuffle")) shuffle = f.shuffle
        if (!held("repeat")) { repeatOne = f.repeatOne; repeatAll = f.repeatAll }
        val ids = f.queue
        val at = f.itemId?.let { ids.indexOf(it) } ?: -1
        queueList = ids.drop(if (at >= 0) at + 1 else 0).mapNotNull { resolveItem(it) }
        if (!held("seek")) smoothFollow(f)
    }

    private fun idsFor(f: SessionInfo): List<String> {
        val ids = f.queue
        val at = f.itemId?.let { ids.indexOf(it) } ?: -1
        return when {
            f.itemId == null -> emptyList()
            at >= 0 -> ids.drop(at)
            else -> listOf(f.itemId) + ids
        }
    }

    // Moves the audio to this phone.
    fun useThisDevice() {
        val f = followed ?: return
        val tracks = idsFor(f).mapNotNull { resolveItem(it, if (it == f.itemId) f else null) }
        if (tracks.isEmpty()) { becomeOutput(false); return }
        val pos = f.positionNow()
        val playing = !f.paused
        Sync.control(f.sessionId, Action.Stop)
        followId = null
        pinned = false
        shuffle = f.shuffle
        repeatOne = f.repeatOne
        repeatAll = f.repeatAll
        context = tracks
        order = tracks.toMutableList()
        idx = 0
        upNext.clear()
        history.clear()
        startTrack(tracks[0], pos, playing)
    }

    // Moves the audio to another device (or back here when the device is this phone).
    fun connectDevice(d: SessionInfo?) {
        if (d == null) { if (following) useThisDevice(); return }
        if (followId == d.deviceId) return
        if (followId == null) {
            val t = current
            val rep = makeReport()
            if (t != null && rep != null) {
                val ids = rep.queue
                Sync.control(d.sessionId, Action.Play(ids, 0, player.currentPosition / 1000.0, "PlayNow"))
                // Follow first, so pausing here is not mistaken for the song having stopped.
                followId = d.deviceId
                isPlaying = !rep.paused
                player.pause()
                stopReporting()
            } else if (t != null) toast("This song can only play on this phone")
            followId = d.deviceId
            pinned = true
            hold("pause", 3000)
            mirror()
        } else {
            val f = followed
            if (f != null) {
                val ids = idsFor(f)
                if (ids.isNotEmpty()) Sync.control(d.sessionId, Action.Play(ids, 0, f.positionNow(), "PlayNow"))
                Sync.control(f.sessionId, Action.Stop)
            }
            followId = d.deviceId
            pinned = true
            hold("pause", 3000)
            mirror()
        }
    }

    // ---- commands arriving from other devices (when this phone is the output) ----
    fun onRemotePlay(ids: List<String>, startIndex: Int, startSecs: Double, mode: String) {
        val tracks = ids.mapNotNull { resolveItem(it) }
        if (tracks.isEmpty()) return
        when (mode) {
            "PlayNext" -> { if (!following) { upNext.addAll(0, tracks); rebuildQueue() }; return }
            "PlayLast" -> { if (!following) { upNext.addAll(tracks); rebuildQueue() }; return }
        }
        followId = null
        pinned = false
        context = tracks
        order = tracks.toMutableList()
        idx = startIndex.coerceIn(0, tracks.size - 1)
        upNext.clear()
        history.clear()
        startTrack(order[idx], startSecs, true)
    }

    fun onRemoteState(command: String, seekSecs: Double) {
        if (following) return
        when (command) {
            "Pause" -> playPause(false)
            "Unpause" -> playPause(true)
            "PlayPause" -> togglePlay()
            "Stop" -> { playPause(false); toast("Playback moved to another device") }
            "NextTrack" -> next()
            "PreviousTrack" -> prev()
            "Seek" -> seekTo(seekSecs)
        }
    }

    // The PC changed this phone's volume: that is the phone's media volume.
    fun onRemoteVolume(v: Float) { if (!following) { volume = v.coerceIn(0f, 1f); setSystemVolume(volume); syncReport(true) } }
    fun onRemoteRepeat(mode: String) {
        if (following) return
        repeatOne = mode == "RepeatOne"
        repeatAll = mode == "RepeatAll"
        Store.updateSettings { it.copy(repeatOne = repeatOne, repeatAll = repeatAll) }
        syncReport(true)
    }
    fun onRemoteShuffle(on: Boolean) { if (!following) changeShuffle(on) }
}
