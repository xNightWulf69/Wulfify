package com.wulfify.mobile

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Handler
import android.os.HandlerThread
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.MultipartBody
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.net.URLEncoder

// Discord status from the phone ("Listening to" the song, artist, cover and time bar), the same as the
// desktop app. It goes through the Discord app on this phone (it must be installed and signed in), using
// Discord's Social SDK. The SDK is not part of this project: put discord_partner_sdk.aar in app/libs and
// rebuild. Without it the app builds and works as before, and Settings > Discord says the SDK is missing.
object DiscordPresence {
    // Filled from the PC's settings (shared through the server), used when the phone's own fields are empty.
    var pcAppId by mutableStateOf("")
    var pcImgbb by mutableStateOf("")
    // Shown in Settings: why there is no status right now, or that it works.
    var status by mutableStateOf("")

    val available: Boolean by lazy { runCatching { System.loadLibrary("wulfify_discord") }.isSuccess }

    private external fun nativeInit(appId: Long)
    private external fun nativeSet(title: String, artist: String, album: String, startMs: Long, endMs: Long, cover: String, buttonUrl: String)
    private external fun nativeClear()
    private external fun nativeTick()
    private external fun nativeLast(): String
    private external fun nativeType(): Int

    // What Discord last answered (read on the discord thread), shown under the status in Settings.
    var answer by mutableStateOf("")
    @Volatile private var type = 2

    // Every call into Discord's library happens on this one thread.
    private val thread by lazy { HandlerThread("discord").also { it.start() } }
    private val handler by lazy { Handler(thread.looper) }
    private var initId = 0L
    private var ticking = false
    // Discord's SDK needs one of Wulfify's screens (an Activity) before it starts: without one it crashes
    // the whole app (it asks that screen for the app's context). When playback is started from the widget
    // or the notification with the app closed, the status waits until a screen has been opened.
    @Volatile private var attached = false

    fun appId(): String = Store.settings.discordAppId.trim().ifEmpty { pcAppId.trim() }
    fun imgbb(): String = Store.settings.discordImgbb.trim().ifEmpty { pcImgbb.trim() }

    // On, with an application ID, and the SDK present: the phone sets its own status.
    fun wanted(): Boolean = Store.settings.discord && available && appId().toLongOrNull() != null

    // The SDK reaches the Discord app through the app's activity.
    fun attach(a: Activity) {
        if (!available) return
        runCatching {
            Class.forName("com.discord.socialsdk.DiscordSocialSdkInit")
                .getMethod("setEngineActivity", Activity::class.java)
                .invoke(null, a)
            attached = true
        }.onFailure { status = "Discord's SDK could not start: ${it.javaClass.simpleName}" }
    }

    private fun ensureInit(id: Long) {
        if (!attached) return
        if (initId == id) return
        initId = id
        handler.post { runCatching { nativeInit(id) }.onFailure { status = "Discord's SDK could not start" } }
        if (!ticking) {
            ticking = true
            var n = 0
            val r = object : Runnable {
                override fun run() {
                    runCatching { nativeTick() }
                    if (++n % 10 == 0) runCatching {
                        val a = nativeLast()
                        val t = nativeType()
                        Store.scope.launch {
                            answer = a
                            // Discord refused "Listening": send the status again as "Playing".
                            if (t != type) { type = t; sentAt = 0L; last = null }
                        }
                    }
                    handler.postDelayed(this, 100)
                }
            }
            handler.post(r)
        }
    }

    private data class Want(val title: String, val artist: String, val album: String, val start: Long, val end: Long, val cover: String?, val button: String)

    private var last: Want? = null
    private var shown = false
    private var sentAt = 0L
    private val covers = DiscordCovers({ File(Store.app.filesDir, "discord_covers.json") }, Store.scope) { sentAt = 0L }
    // The song the status is about, and since when: a cover that is on its way gets a moment to arrive.
    private var songKey = ""
    private var songAt = 0L
    private var aheadKey = ""

    // Tells the PC (through the server's shared preferences) whether the phone sets its own status.
    private var toldPc: Boolean? = null

    private fun tellPc() {
        val w = wanted()
        if (toldPc == w) return
        toldPc = w
        Store.scope.launch(Dispatchers.IO) {
            Store.servers.filter { it.kind == "jellyfin" }.forEach { s ->
                runCatching { JF.setSharedPref(s, "dc|phone", if (w) "1.0" else "0.0") }.onFailure { toldPc = null }
            }
        }
    }

    // Called by the engine a few times a second.
    fun update() {
        tellPc()
        if (!Store.settings.discord) { if (shown) clear(); status = ""; return }
        if (!available) { status = "Needs Discord's SDK in the app (see the README)."; return }
        val id = appId().toLongOrNull()
        if (id == null) { if (shown) clear(); status = "Enter your Discord application ID."; return }
        if (!attached) { status = "Starts the next time Wulfify is opened."; return }
        ensureInit(id)
        val t = Engine.current
        val playing = t != null && Engine.isPlaying && !Engine.following
        if (!playing || t == null) { if (shown) clear(); status = "Shows while a song plays on this phone."; return }
        status = "On: Discord shows the song playing on this phone."
        val now = System.currentTimeMillis()
        val start = now - (Engine.posShown * 1000).toLong()
        val dur = if (Engine.duration > 0) Engine.duration else t.dur
        if (t.key != songKey) { songKey = t.key; songAt = now }
        val k = coverKey(t)
        findCover(t, k)
        // The next songs' covers, so they are ready when those songs start.
        val next = Engine.queueList.take(2)
        val ahead = next.joinToString("|") { it.key }
        if (ahead != aheadKey && !covers.coming(k)) { aheadKey = ahead; next.forEach { findCover(it, coverKey(it)) } }
        val cover = covers.get(k)
        // Without this Discord showed the app's logo first and the cover a few seconds later, or not at all.
        if (cover == null && covers.coming(k) && now - songAt < 6000) return
        val button = if (Store.settings.discordSpotify) spotifySearch(t.title, t.artist) else ""
        val w = Want(t.title, t.artist, t.album, start, start + (dur.coerceAtLeast(1.0) * 1000).toLong(), cover, button)
        val l = last
        val changed = l == null || !shown || l.title != w.title || l.artist != w.artist || l.album != w.album ||
            l.cover != w.cover || l.button != w.button || kotlin.math.abs(l.start - w.start) > 3000
        if (!changed || now - sentAt < 2000) return
        last = w
        shown = true
        sentAt = now
        handler.post {
            runCatching { nativeSet(fit(w.title), fit(w.artist.ifEmpty { "Unknown artist" }), fit(w.album), w.start, w.end, w.cover ?: "", w.button) }
        }
    }

    // A Spotify search for the song (title and first artist), the same link as the desktop app uses.
    fun spotifySearch(title: String, artist: String): String {
        val first = artist.split(',', ';', '&').first().trim()
        val q = if (first.isEmpty()) title.trim() else "${title.trim()} $first"
        val sb = StringBuilder("https://open.spotify.com/search/")
        for (b in q.toByteArray(Charsets.UTF_8)) {
            val c = b.toInt() and 0xff
            if ((c in 'A'.code..'Z'.code) || (c in 'a'.code..'z'.code) || (c in '0'.code..'9'.code) || c == '-'.code || c == '_'.code || c == '.'.code || c == '~'.code) sb.append(c.toChar())
            else sb.append('%').append(String.format("%02X", c))
            if (sb.length > 500) break
        }
        return sb.toString()
    }

    private fun clear() {
        shown = false
        last = null
        handler.post { runCatching { nativeClear() } }
    }

    // Discord wants 2 to 128 characters.
    private fun fit(s: String): String {
        val x = if (s.length > 128) s.take(127) + "." else s
        return if (x.isEmpty()) "" else x.padEnd(2, ' ')
    }

    // Your own cover when there is an ImgBB key, otherwise Deezer's. Without an album the song counts, or every
    // such song of an artist would get the same picture.
    private fun coverKey(t: Track): String =
        if (imgbb().isNotEmpty() && t.coverId.isNotEmpty()) "imgbb|${t.serverId}|${t.coverId}"
        else "dz|${t.artist.lowercase()}|${t.album.ifBlank { "/" + t.title }.lowercase()}"

    private fun findCover(t: Track, k: String) {
        val key = imgbb()
        covers.want(k) {
            val own = k.startsWith("imgbb|")
            val up = if (own) runCatching { upload(t, key) }.getOrNull() else null
            if (up != null) DiscordCovers.Found(up, true)
            else deezer(t.artist, t.album, t.title)?.let { DiscordCovers.Found(it, !own) }
        }
    }

    // Discord shows covers small, so this is plenty, and a small picture is up in a moment.
    private const val COVER_PX = 256

    // Discord fetches the picture as soon as it gets the address, and keeps showing the logo if that is too early.
    private fun waitUntilUp(url: String) {
        repeat(4) {
            if (runCatching { Http.client.newCall(Request.Builder().url(url).build()).execute().use { it.isSuccessful } }.getOrDefault(false)) return
            Thread.sleep(500)
        }
    }

    private fun coverBytes(t: Track): ByteArray? {
        val src = Media.cover(t, COVER_PX) ?: return null
        return when {
            src.startsWith("http") -> Http.getBytes(src)
            src.startsWith("file://") -> File(Uri.parse(src).path ?: return null).takeIf { it.exists() }?.readBytes()
            else -> Store.app.contentResolver.openInputStream(Uri.parse(src))?.use { it.readBytes() }
        }
    }

    private fun upload(t: Track, key: String): String? {
        val raw = coverBytes(t) ?: return null
        val bmp = BitmapFactory.decodeByteArray(raw, 0, raw.size) ?: return null
        val scale = minOf(1f, COVER_PX.toFloat() / maxOf(bmp.width, bmp.height))
        val small = if (scale < 1f) Bitmap.createScaledBitmap(bmp, (bmp.width * scale).toInt().coerceAtLeast(1), (bmp.height * scale).toInt().coerceAtLeast(1), true) else bmp
        val out = ByteArrayOutputStream()
        small.compress(Bitmap.CompressFormat.JPEG, 85, out)
        val body = MultipartBody.Builder().setType(MultipartBody.FORM)
            .addFormDataPart("image", "cover.jpg", out.toByteArray().toRequestBody("image/jpeg".toMediaType()))
            .build()
        val req = Request.Builder().url("https://api.imgbb.com/1/upload?key=" + URLEncoder.encode(key, "UTF-8")).post(body).build()
        val txt = Http.client.newCall(req).execute().use { r -> if (r.isSuccessful) r.body?.string() else null } ?: return null
        val data = JSONObject(txt).optJSONObject("data") ?: return null
        val u = data.optJSONObject("image")?.optString("url")?.takeIf { it.isNotEmpty() } ?: data.optString("url")
        return u.takeIf { it.startsWith("https://") }?.also { waitUntilUp(it) }
    }

    private fun deezer(artist: String, album: String, title: String): String? {
        val a1 = artist.split(',').first().trim()
        fun get(q: String, albumSearch: Boolean): String? {
            val url = "https://api.deezer.com/search${if (albumSearch) "/album" else ""}?q=" + URLEncoder.encode(q, "UTF-8") + "&limit=1"
            val first = JSONObject(Http.getText(url) ?: return null).optJSONArray("data")?.optJSONObject(0) ?: return null
            val c = if (albumSearch) first.optString("cover_big") else first.optJSONObject("album")?.optString("cover_big")
            return c?.takeIf { it.startsWith("https://") }
        }
        if (album.isNotBlank()) get("artist:\"$a1\" album:\"$album\"", true)?.let { return it }
        return get("artist:\"$a1\" track:\"$title\"", false)
    }
}
