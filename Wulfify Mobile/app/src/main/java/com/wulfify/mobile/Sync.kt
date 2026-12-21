package com.wulfify.mobile

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import org.json.JSONArray
import org.json.JSONObject

// Cross-device playback control using the Jellyfin Sessions API (the same protocol as the desktop app).
// Every install logs in with its own DeviceId, registers as remote-controllable, reports what it plays,
// polls the other sessions and listens on a WebSocket for commands sent to this device.

private const val TICKS = 10_000_000.0

data class SessionInfo(
    val sessionId: String,
    val deviceId: String,
    val deviceName: String,
    val client: String,
    val itemId: String?,
    val title: String,
    val artist: String,
    val album: String,
    val duration: Double,
    val position: Double,
    val paused: Boolean,
    val volume: Float?,
    val repeatOne: Boolean,
    val shuffle: Boolean,
    val isAudio: Boolean,
    val repeatAll: Boolean = false,
    val queue: List<String>,
    val fetchedMs: Long,
) {
    fun positionNow(): Double {
        var p = position
        if (!paused && itemId != null) p += (System.currentTimeMillis() - fetchedMs) / 1000.0
        if (duration > 0) p = p.coerceAtMost(duration)
        return p.coerceAtLeast(0.0)
    }
}

sealed class Action {
    class Play(val ids: List<String>, val startIndex: Int, val startSecs: Double, val mode: String) : Action()
    // 0 = off, 1 = whole list, 2 = this song
    class Repeat(val mode: Int) : Action()
    class Shuffle(val on: Boolean) : Action()
    object Pause : Action()
    object Unpause : Action()
    object Stop : Action()
    object Next : Action()
    object Prev : Action()
    class Seek(val secs: Double) : Action()
    class Volume(val v: Float) : Action()
}

class Report(
    val item: String,
    val position: Double,
    val paused: Boolean,
    val volume: Float,
    val repeatOne: Boolean,
    val shuffle: Boolean,
    val queue: List<String>,
    val repeatAll: Boolean = false,
)

private sealed class Cmd {
    class Start(val r: Report) : Cmd()
    class Progress(val r: Report) : Cmd()
    class Stopped(val item: String, val position: Double) : Cmd()
    class Control(val session: String, val action: Action) : Cmd()
}

object Sync {
    var status by mutableStateOf("")
    var connected by mutableStateOf(false)
    var hidden by mutableStateOf(listOf<String>()) // sessions the server has but this device cannot control, with the reason

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var job: Job? = null
    private var wsJob: Job? = null
    private var cmds = Channel<Cmd>(Channel.UNLIMITED)
    // When the socket last delivered a session list; while it keeps doing so, polling is only a slow safety net.
    @Volatile private var pushedAt = 0L
    private var runningFor = ""

    private fun main(f: () -> Unit) { Store.scope.launch { f() } }

    // (Re)starts the worker for the first Jellyfin server.
    fun ensureStarted() {
        val s = Store.firstJellyfin()
        if (s == null) { stop(); return }
        if (job?.isActive == true && runningFor == s.id) return
        stop()
        runningFor = s.id
        cmds = Channel(Channel.UNLIMITED)
        job = scope.launch { worker(s) }
    }

    fun stop() {
        job?.cancel(); job = null
        wsJob?.cancel(); wsJob = null
        connected = false
        runningFor = ""
        main { Engine.onSessions(emptyList()) }
    }

    fun start(r: Report) { cmds.trySend(Cmd.Start(r)) }
    fun progress(r: Report) { cmds.trySend(Cmd.Progress(r)) }
    fun stopped(item: String, position: Double) { cmds.trySend(Cmd.Stopped(item, position)) }
    fun control(session: String, action: Action) { cmds.trySend(Cmd.Control(session, action)) }

    private fun ticks(secs: Double) = (secs.coerceAtLeast(0.0) * TICKS).toLong()
    private fun psid() = "%032x".format(System.nanoTime())

    private fun playBody(r: Report, ps: String): String {
        val q = JSONArray().apply { r.queue.forEach { put(JSONObject().put("Id", it).put("PlaylistItemId", it)) } }
        return JSONObject().apply {
            put("ItemId", r.item); put("MediaSourceId", r.item); put("PositionTicks", ticks(r.position))
            put("IsPaused", r.paused); put("IsMuted", false); put("VolumeLevel", Math.round(r.volume.coerceIn(0f, 1f) * 100f))
            put("CanSeek", true); put("PlayMethod", "DirectStream"); put("PlaySessionId", ps)
            put("QueueableMediaTypes", JSONArray().put("Audio"))
            put("RepeatMode", if (r.repeatOne) "RepeatOne" else if (r.repeatAll) "RepeatAll" else "RepeatNone")
            put("PlaybackOrder", if (r.shuffle) "Shuffle" else "Default")
            put("NowPlayingQueue", q)
        }.toString()
    }

    // Sends the queue this phone is playing from straight to the other Wulfify devices. The server does not always
    // pass the queue on in the device list, so this is a second way for them to learn it.
    private fun shareQueue(s: Server, r: Report) {
        val text = JSONObject().put("d", Store.deviceId).put("i", r.item).put("q", JSONArray(r.queue.take(60))).toString()
        runCatching { JF.pingOthers(s, text, "wulfify-queue") }
    }

    private fun postCapabilities(s: Server) {
        val full = JSONObject().apply {
            put("PlayableMediaTypes", JSONArray().put("Audio"))
            put("SupportedCommands", JSONArray(listOf("Play", "PlayState", "SetVolume", "SetRepeatMode", "SetShuffleQueue", "SetPlaybackOrder")))
            put("SupportsMediaControl", true)
            put("SupportsPersistentIdentifier", false)
        }.toString()
        try {
            JF.raw(s, "POST", "/Sessions/Capabilities/Full", body = full)
        } catch (e: Exception) {
            val minimal = JSONObject().apply {
                put("PlayableMediaTypes", JSONArray().put("Audio"))
                put("SupportedCommands", JSONArray().put("SetVolume"))
                put("SupportsMediaControl", true)
                put("SupportsPersistentIdentifier", false)
            }.toString()
            JF.raw(s, "POST", "/Sessions/Capabilities/Full", body = minimal)
        }
    }

    private fun pollSessions(s: Server): List<SessionInfo> {
        val q = if (s.userId.isNotEmpty()) listOf("ControllableByUserId" to s.userId) else emptyList()
        return parseSessions(JSONArray(JF.raw(s, "GET", "/Sessions", q)), "")
    }

    // Reads a session list (from /Sessions or pushed over the socket). `onlyUser` limits it to one user's sessions.
    private fun parseSessions(arr: JSONArray, onlyUser: String): List<SessionInfo> {
        val now = System.currentTimeMillis()
        val out = ArrayList<SessionInfo>()
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            val deviceId = o.optString("DeviceId")
            if (deviceId == Store.deviceId) continue
            if (onlyUser.isNotEmpty() && o.optString("UserId").replace("-", "").lowercase() != onlyUser.replace("-", "").lowercase()) continue
            if (!o.optBoolean("SupportsRemoteControl", false)) continue
            val sid = o.optString("Id")
            if (sid.isEmpty()) continue
            val ps = o.optJSONObject("PlayState") ?: JSONObject()
            val item = o.optJSONObject("NowPlayingItem")
            val itemId = item?.optString("Id")?.takeIf { it.isNotEmpty() }
            val isAudio = item?.optString("MediaType") == "Audio" || item?.optString("Type") == "Audio"
            val qa = o.optJSONArray("NowPlayingQueue")
            val queue = (0 until (qa?.length() ?: 0)).mapNotNull { j -> qa!!.getJSONObject(j).optString("Id").takeIf { it.isNotEmpty() } }
            val arts = item?.optJSONArray("Artists")
            val artist = (0 until (arts?.length() ?: 0)).map { j -> arts!!.getString(j) }.joinToString(", ")
                .ifEmpty { item?.optString("AlbumArtist") ?: "" }
            out.add(SessionInfo(
                sessionId = sid, deviceId = deviceId, deviceName = o.optString("DeviceName"), client = o.optString("Client"),
                itemId = itemId, title = item?.optString("Name") ?: "", artist = artist, album = item?.optString("Album") ?: "",
                duration = (item?.optDouble("RunTimeTicks", 0.0) ?: 0.0) / TICKS,
                position = ps.optDouble("PositionTicks", 0.0) / TICKS,
                paused = ps.optBoolean("IsPaused", false),
                volume = if (ps.has("VolumeLevel") && !ps.isNull("VolumeLevel")) (ps.optDouble("VolumeLevel") / 100.0).coerceIn(0.0, 1.0).toFloat() else null,
                repeatOne = ps.optString("RepeatMode") == "RepeatOne",
                shuffle = ps.optString("PlaybackOrder") == "Shuffle" || ps.optString("ShuffleMode") == "Shuffle",
                repeatAll = ps.optString("RepeatMode") == "RepeatAll",
                isAudio = isAudio, queue = queue, fetchedMs = now,
            ))
        }
        return out.sortedBy { it.deviceName.lowercase() }
    }

    // Sessions that exist on the server but are not offered as devices, with the reason (for the device list).
    private fun hiddenSessions(s: Server, visible: List<SessionInfo>): List<String> {
        val ids = visible.map { it.sessionId }.toSet()
        val arr = JSONArray(JF.raw(s, "GET", "/Sessions"))
        val out = ArrayList<String>()
        for (i in 0 until arr.length()) {
            val o = arr.getJSONObject(i)
            if (o.optString("DeviceId") == Store.deviceId || o.optString("Id") in ids) continue
            val name = o.optString("DeviceName").ifBlank { "Device" } + " (" + o.optString("Client") + ")"
            val reason = if (!o.optBoolean("SupportsRemoteControl", false)) "remote control is not available (app closed or not connected)"
                else "signed in as user \"" + o.optString("UserName") + "\", this phone uses \"" + s.user + "\""
            out.add("$name: $reason")
        }
        return out
    }

    private fun isWulfify(s: Server, session: String): Boolean = runCatching {
        val arr = JSONArray(JF.raw(s, "GET", "/Sessions"))
        (0 until arr.length()).any { arr.getJSONObject(it).optString("Id") == session && arr.getJSONObject(it).optString("Client") == "Wulfify" }
    }.getOrDefault(false)

    private fun control(s: Server, session: String, a: Action) {
        fun playstate(cmd: String, seek: Long? = null) {
            JF.raw(s, "POST", "/Sessions/$session/Playing/$cmd", if (seek != null) listOf("seekPositionTicks" to seek.toString()) else emptyList())
        }
        fun command(name: String, args: JSONObject) {
            JF.raw(s, "POST", "/Sessions/$session/Command", body = JSONObject().put("Name", name).put("Arguments", args).toString())
        }
        when (a) {
            is Action.Play -> {
                // The play command carries the ids in the address, which only fits about 100. Another Wulfify
                // gets the whole list (a full playlist or library) as a message instead; other players get
                // the song asked for and up to 99 after it.
                if (a.ids.size > 100 && isWulfify(s, session)) {
                    val text = JSONObject().put("ids", JSONArray(a.ids)).put("s", a.startIndex).put("t", a.startSecs).put("m", a.mode).toString()
                    JF.raw(s, "POST", "/Sessions/$session/Message", body = JSONObject().put("Header", "wulfify-play").put("Text", text).put("TimeoutMs", 1).toString())
                    return
                }
                var ids = a.ids
                var start = a.startIndex
                if (ids.size > 100) {
                    val s0 = start.coerceIn(0, ids.size - 1)
                    ids = ids.subList(s0, minOf(s0 + 100, ids.size))
                    start = 0
                }
                val q = arrayListOf("playCommand" to a.mode, "itemIds" to ids.joinToString(","), "startPositionTicks" to ticks(a.startSecs).toString())
                if (start > 0) q.add("startIndex" to start.toString())
                JF.raw(s, "POST", "/Sessions/$session/Playing", q)
            }
            is Action.Repeat -> command("SetRepeatMode", JSONObject().put("RepeatMode", when (a.mode) { 1 -> "RepeatAll"; 2 -> "RepeatOne"; else -> "RepeatNone" }))
            is Action.Shuffle -> command("SetShuffleQueue", JSONObject().put("ShuffleMode", if (a.on) "Shuffle" else "Sorted"))
            Action.Pause -> playstate("Pause")
            Action.Unpause -> playstate("Unpause")
            Action.Stop -> playstate("Stop")
            Action.Next -> playstate("NextTrack")
            Action.Prev -> playstate("PreviousTrack")
            is Action.Seek -> playstate("Seek", ticks(a.secs))
            is Action.Volume -> command("SetVolume", JSONObject().put("Volume", Math.round(a.v.coerceIn(0f, 1f) * 100f).toString()))
        }
    }

    private suspend fun worker(s: Server) {
        while (scope.isActive) {
            try { withContext(Dispatchers.IO) { if (s.token.isEmpty()) JF.login(s) }; break }
            catch (e: Exception) {
                main { status = "Device sync login failed: ${e.message?.take(80)}" }
                delay(8000)
            }
        }
        try { postCapabilities(s) } catch (e: Exception) { main { status = "Could not register for remote control" } }
        wsJob = scope.launch { wsLoop(s) }
        main { status = "Connected as ${Store.deviceName}"; connected = true }

        var nextPoll = System.currentTimeMillis()
        var quick = 0
        var ps = ""
        var cur = ""
        var fails = 0
        var polls = 0
        var sharedKey = ""
        var sharedAt = 0L
        var capsAt = System.currentTimeMillis()
        while (scope.isActive) {
            // Register again now and then: if the server forgot this phone (restart, idle clean-up), the other devices could no longer see it.
            if (System.currentTimeMillis() - capsAt > 120_000) {
                capsAt = System.currentTimeMillis()
                runCatching { withContext(Dispatchers.IO) { postCapabilities(s) } }
            }
            val cmd = withTimeoutOrNull(100) { cmds.receive() }
            try {
                when (cmd) {
                    is Cmd.Start -> {
                        ps = psid(); cur = cmd.r.item
                        JF.raw(s, "POST", "/Sessions/Playing", body = playBody(cmd.r, ps))
                        sharedKey = cmd.r.item + "|" + cmd.r.queue.joinToString(","); sharedAt = System.currentTimeMillis()
                        shareQueue(s, cmd.r)
                    }
                    is Cmd.Progress -> {
                        // Share the queue when it changed, and now and then so a device that just opened learns it too.
                        val key = cmd.r.item + "|" + cmd.r.queue.joinToString(",")
                        if (key != sharedKey || System.currentTimeMillis() - sharedAt > 15_000) {
                            sharedKey = key; sharedAt = System.currentTimeMillis()
                            shareQueue(s, cmd.r)
                        }
                        if (cur != cmd.r.item) {
                            ps = psid(); cur = cmd.r.item
                            JF.raw(s, "POST", "/Sessions/Playing", body = playBody(cmd.r, ps))
                        } else JF.raw(s, "POST", "/Sessions/Playing/Progress", body = playBody(cmd.r, ps))
                    }
                    is Cmd.Stopped -> {
                        val b = JSONObject().put("ItemId", cmd.item).put("MediaSourceId", cmd.item)
                            .put("PositionTicks", ticks(cmd.position)).put("PlaySessionId", ps).toString()
                        JF.raw(s, "POST", "/Sessions/Playing/Stopped", body = b)
                        cur = ""
                    }
                    is Cmd.Control -> {
                        try { control(s, cmd.session, cmd.action) }
                        catch (e: Exception) { main { status = "Command failed: ${e.message?.take(80)}" } }
                        nextPoll = System.currentTimeMillis() + 250
                        quick = 3
                    }
                    null -> {}
                }
            } catch (e: Exception) {
                main { status = "Sync error: ${e.message?.take(80)}" }
            }
            if (System.currentTimeMillis() >= nextPoll) {
                try {
                    val list = pollSessions(s)
                    fails = 0
                    if (polls++ % 6 == 0) {
                        val h = runCatching { hiddenSessions(s, list) }.getOrDefault(emptyList())
                        main { hidden = h }
                    }
                    main { Engine.onSessions(list) }
                } catch (e: Exception) {
                    fails++
                    if (fails == 3) main { status = "Device list unavailable: ${e.message?.take(80)}" }
                }
                val live = pushedAt > 0 && System.currentTimeMillis() - pushedAt < 6000
                val wait = if (quick > 0) { quick--; 300L } else if (live) 30_000L else 700L
                nextPoll = System.currentTimeMillis() + wait
            }
        }
    }

    // ---- WebSocket: commands sent to this device by other devices ----

    private suspend fun wsLoop(s: Server) {
        var wait = 2000L
        while (scope.isActive) {
            val started = System.currentTimeMillis()
            val closed = Channel<Unit>(Channel.CONFLATED)
            val base = s.url.replaceFirst("https://", "wss://").replaceFirst("http://", "ws://")
            val req = Request.Builder().url("$base/socket?deviceId=${Store.deviceId}")
                .header("Authorization", JF.authHeader(s.token)).build()
            var every = 20_000L
            val ws = Http.client.newBuilder().readTimeout(0, java.util.concurrent.TimeUnit.MILLISECONDS).build()
                .newWebSocket(req, object : WebSocketListener() {
                    override fun onMessage(webSocket: WebSocket, text: String) {
                        handleWs(text, s)?.let { secs -> every = (secs / 2 * 1000L).coerceAtLeast(5000L); webSocket.send(KEEPALIVE) }
                    }
                    override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                        main { status = "Remote control link lost: ${t.message?.take(60)}" }
                        closed.trySend(Unit)
                    }
                    override fun onClosed(webSocket: WebSocket, code: Int, reason: String) { closed.trySend(Unit) }
                    override fun onClosing(webSocket: WebSocket, code: Int, reason: String) { webSocket.close(1000, null); closed.trySend(Unit) }
                })
            ws.send(KEEPALIVE)
            // Ask the server to push the device list about once a second, instead of this phone asking for it.
            ws.send("{\"MessageType\":\"SessionsStart\",\"Data\":\"0,1000\"}")
            try {
                while (scope.isActive) {
                    val gone = withTimeoutOrNull(every) { closed.receive() }
                    if (gone != null) break
                    ws.send(KEEPALIVE)
                }
            } finally {
                ws.cancel()
            }
            wait = if (System.currentTimeMillis() - started > 30_000) 2000L else (wait * 2).coerceAtMost(30_000L)
            delay(wait)
        }
    }

    private const val KEEPALIVE = "{\"MessageType\":\"KeepAlive\"}"

    // Returns the keep-alive interval (seconds) when the server asks for one.
    private fun handleWs(text: String, s: Server): Long? {
        val v = runCatching { JSONObject(text) }.getOrNull() ?: return null
        val data = v.optJSONObject("Data")
        when (v.optString("MessageType")) {
            "ForceKeepAlive" -> return v.optLong("Data", 60)
            "Sessions" -> {
                val arr = v.optJSONArray("Data") ?: return null
                val list = runCatching { parseSessions(arr, s.userId) }.getOrNull() ?: return null
                // If the user filter dropped everything that could be controlled, do not trust this push; polling covers it.
                if (list.isEmpty() && runCatching { parseSessions(arr, "") }.getOrDefault(emptyList()).isNotEmpty()) return null
                pushedAt = System.currentTimeMillis()
                main { Engine.onSessions(list) }
            }
            "Play" -> {
                data ?: return null
                val a = data.optJSONArray("ItemIds") ?: return null
                val ids = (0 until a.length()).map { a.getString(it) }
                if (ids.isEmpty()) return null
                val idx = data.optInt("StartIndex", 0)
                val secs = data.optDouble("StartPositionTicks", 0.0) / TICKS
                val mode = data.optString("PlayCommand", "PlayNow")
                main { Engine.onRemotePlay(ids, idx, secs, mode) }
            }
            "Playstate" -> {
                data ?: return null
                main { Engine.onRemoteState(data.optString("Command"), data.optDouble("SeekPositionTicks", 0.0) / TICKS) }
            }
            "GeneralCommand" -> {
                data ?: return null
                val args = data.optJSONObject("Arguments")
                when (data.optString("Name")) {
                    "SetVolume" -> {
                        val vol = args?.optString("Volume")?.toDoubleOrNull()
                        if (vol != null) main { Engine.onRemoteVolume((vol / 100.0).coerceIn(0.0, 1.0).toFloat()) }
                    }
                    "SetRepeatMode" -> main { Engine.onRemoteRepeat(args?.optString("RepeatMode") ?: "RepeatNone") }
                    "SetShuffleQueue" -> main { Engine.onRemoteShuffle(args?.optString("ShuffleMode") == "Shuffle") }
                    "SetPlaybackOrder" -> main { Engine.onRemoteShuffle(args?.optString("PlaybackOrder") == "Shuffle") }
                    // Another Wulfify device changed likes or playlists and is telling this one to look again.
                    "DisplayMessage" -> if (args?.optString("Header") == "wulfify-queue") {
                        runCatching {
                            val o = JSONObject(args.optString("Text"))
                            val qa = o.optJSONArray("q")
                            val ids = (0 until (qa?.length() ?: 0)).map { qa!!.getString(it) }
                            main { Engine.onPeerQueue(o.optString("d"), o.optString("i"), ids) }
                        }
                    } else if (args?.optString("Header") == "wulfify-play") {
                        // Another Wulfify started a long list (a whole playlist or library) on this phone.
                        runCatching {
                            val o = JSONObject(args.optString("Text"))
                            val qa = o.optJSONArray("ids")
                            val ids = (0 until (qa?.length() ?: 0)).map { qa!!.getString(it) }
                            val mode = o.optString("m").ifEmpty { "PlayNow" }
                            if (ids.isNotEmpty()) main { Engine.onRemotePlay(ids, o.optInt("s", 0), o.optDouble("t", 0.0), mode) }
                        }
                    } else if (args?.optString("Header") == "wulfify-sync") {
                        when (val txt = args.optString("Text")) {
                            "offsets" -> Library.onOffsetsChanged()
                            else -> Library.onDataChanged(txt != "favs")
                        }
                    }
                }
            }
            // Jellyfin itself tells us when a like changed (for example in its web page).
            "UserDataChanged" -> Library.onDataChanged(false)
            "LibraryChanged" -> Library.onDataChanged(true)
        }
        return null
    }
}
