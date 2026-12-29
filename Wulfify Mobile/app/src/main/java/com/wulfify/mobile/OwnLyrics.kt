package com.wulfify.mobile

import android.content.Context
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.launch
import org.json.JSONObject
import java.io.File

// Lyrics added by hand (from a .lrc or .txt file, or pasted). They win over anything found online and are
// kept in files/own_lyrics, one file per song. With a Jellyfin server they are shared with the other Wulfify
// devices, the same way as the desktop app does it: the text sits in a preferences record of its own
// ("wulfify-ly-<md5 of the song's key>"), and the shared preferences list each one as "ly|<key>" = the time
// it was last changed (ms). The newest change wins; removing them is a change to an empty text.
object OwnLyrics {
    private const val MAX = 200_000

    // Goes up with every change, so an open lyrics page loads again.
    var version by mutableStateOf(0)
        private set

    private class Own(val key: String, val at: Long, val text: String)

    // The same song has the same key on every device.
    private fun keyOf(t: Track) = Lyrics.syncKey(t).removePrefix("lo|")

    private fun dir() = File(Store.app.filesDir, "own_lyrics")
    private fun file(key: String) = File(dir(), md5Hex(key) + ".json")
    private fun docId(key: String) = "wulfify-ly-" + md5Hex(key)

    private fun read(f: File): Own? = runCatching {
        if (!f.exists()) return null
        val o = JSONObject(f.readText())
        Own(o.getString("key"), o.getLong("at"), o.getString("text"))
    }.getOrNull()

    private fun write(key: String, at: Long, text: String) {
        dir().mkdirs()
        file(key).writeText(JSONObject().put("key", key).put("at", at).put("text", text).toString())
    }

    fun textFor(t: Track): String? = read(file(keyOf(t)))?.text?.takeIf { it.isNotBlank() }

    fun stateFor(t: Track): LyricsState? = textFor(t)?.let { toState(it) }

    // Saves (or, with an empty text, removes) the lyrics of a song and shares the change.
    fun save(t: Track, text: String) {
        val key = keyOf(t)
        val at = System.currentTimeMillis()
        if (runCatching { write(key, at, text) }.isFailure) { Engine.toast("Could not save the lyrics"); return }
        Lyrics.dropFromMemory(t)
        // A timing change made for the old lyrics doesn't belong to these.
        if (Math.abs(Store.offsets[Lyrics.syncKey(t)] ?: 0.0) > 0.001) PlaylistSync.setOffset(t, 0.0)
        PlaylistSync.push(PlaylistSync.Op.OwnLyric(key))
        version++
        Engine.toast(if (text.isEmpty()) "Your lyrics were removed" else "Lyrics saved")
    }

    // Tidies pasted text or a file: line ends, a byte-order mark, and a sensible limit.
    fun tidy(s: String): String = s.removePrefix("\uFEFF").replace("\r\n", "\n").replace('\r', '\n').trim().take(MAX)

    // Text files are usually UTF-8, but Windows programs also write UTF-16.
    fun readFile(ctx: Context, uri: Uri): String? = runCatching {
        val b = ctx.contentResolver.openInputStream(uri)?.use { it.readBytes() } ?: return null
        if (b.size > 4_000_000) return null
        val utf16 = b.size > 2 && ((b[0] == 0xFF.toByte() && b[1] == 0xFE.toByte()) || (b[0] == 0xFE.toByte() && b[1] == 0xFF.toByte()))
        tidy(String(b, if (utf16) Charsets.UTF_16 else Charsets.UTF_8)).takeIf { it.isNotEmpty() }
    }.getOrNull()

    private val wordTime = Regex("<[0-9:.]+>")
    private val offsetTag = Regex("^\\s*\\[offset:\\s*([+-]?[0-9.]+)\\s*]\\s*$", RegexOption.MULTILINE)

    // Lines that start with a time like [01:23.45] make synced lyrics; anything else is shown as plain text.
    fun toState(text: String): LyricsState {
        val lines = Lyrics.parseLrc(text)
        if (lines.size < 2) return LyricsState.Plain(text)
        // [offset:500] in the file: every line half a second earlier.
        val off = (offsetTag.find(text)?.groupValues?.get(1)?.toDoubleOrNull() ?: 0.0) / 1000.0
        return LyricsState.Synced(lines.map { l ->
            LyricLine((l.t - off).coerceAtLeast(0.0), l.text.replace(wordTime, "").replace(Regex("\\s+"), " ").trim())
        })
    }

    // Sends one song's lyrics to the server (on the background worker).
    fun push(s: Server, key: String) {
        val o = read(file(key)) ?: return
        JF.putText(s, docId(key), o.text)
        JF.setSharedPref(s, "ly|$key", o.at.toString())
    }

    // Runs on a background thread when the shared preferences are read: gets what is newer on the server and
    // sends what is newer here.
    fun run(s: Server, prefs: JSONObject) {
        val seen = HashSet<String>()
        var got = false
        for (k in prefs.keys()) {
            if (!k.startsWith("ly|")) continue
            val key = k.removePrefix("ly|")
            val at = prefs.optString(k).trim().toLongOrNull() ?: continue
            seen.add(key)
            val mine = read(file(key))
            if (mine == null || mine.at < at) { write(key, at, JF.getText(s, docId(key))); got = true }
            else if (mine.at > at) PlaylistSync.push(PlaylistSync.Op.OwnLyric(key))
        }
        dir().listFiles()?.mapNotNull { read(it) }?.filter { it.key !in seen && it.text.isNotEmpty() }
            ?.forEach { PlaylistSync.push(PlaylistSync.Op.OwnLyric(it.key)) }
        if (got) Store.scope.launch { Lyrics.clearMemory(); version++ }
    }
}
