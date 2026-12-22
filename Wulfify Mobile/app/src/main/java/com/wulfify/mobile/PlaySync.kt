package com.wulfify.mobile

import kotlinx.coroutines.launch
import org.json.JSONObject
import java.io.File
import java.time.Instant
import java.time.ZoneId
import java.util.UUID

// Your Wrapped counts every device. Each device puts its own plays on the Jellyfin server, one record
// per year ("wulfify-plays-<device>-<year>", the same as the desktop app), and lists itself in the shared
// preferences as "pd|<device>" = "label|year:count,...". The other devices' plays are kept here in
// plays_shared/<device>-<year>.log and added to Your Wrapped. Songs are matched across devices by their
// server item id ("i:<id>"), or by title and artist for files only on one device ("t:<title>|<artist>").
object PlaySync {
    fun deviceId(): String {
        val p = Store.app.getSharedPreferences("wulfify_plays", 0)
        p.getString("dev", null)?.let { return it }
        val id = "phone-" + UUID.randomUUID().toString().replace("-", "").take(12)
        p.edit().putString("dev", id).apply()
        return id
    }

    // The name a song has on every device.
    fun canon(key: String, title: String, artist: String): String {
        if (key.startsWith("jf:") || key.startsWith("sub:")) {
            val id = key.substringAfterLast(':')
            if (id.isNotEmpty()) return "i:$id"
        }
        return "t:" + title.trim().lowercase() + "|" + artist.trim().lowercase()
    }

    private fun clean(s: String) = s.replace('\t', ' ').replace('\n', ' ').replace('\r', ' ')

    private fun yearOf(start: Long) = Instant.ofEpochSecond(start).atZone(ZoneId.systemDefault()).year

    private fun dir() = File(Store.app.filesDir, "plays_shared")

    private fun file(dev: String, year: Int) = File(dir(), dev.filter { it.isLetterOrDigit() || it == '-' || it == '_' } + "-" + year + ".log")

    private fun count(dev: String, year: Int): Int =
        runCatching { file(dev, year).readLines().count { it.isNotBlank() } }.getOrDefault(0)

    private fun parse(v: String): Map<Int, Int> =
        v.substringAfter('|', "").split(',').mapNotNull {
            val y = it.substringBefore(':').trim().toIntOrNull() ?: return@mapNotNull null
            val n = it.substringAfter(':', "").trim().toIntOrNull() ?: return@mapNotNull null
            y to n
        }.toMap()

    // Runs on a background thread when the shared preferences are read.
    fun run(s: Server, prefs: JSONObject) {
        val me = deviceId()
        // Upload: this phone's years whose count differs from what the server lists for it.
        val years = Stats.load().groupBy { yearOf(it.start) }.toSortedMap()
        val mine = parse(prefs.optString("pd|$me"))
        val index = "Phone|" + years.entries.joinToString(",") { "${it.key}:${it.value.size}" }
        var pushed = false
        for ((y, plays) in years) {
            if (mine[y] == plays.size) continue
            val body = buildString {
                for (p in plays) append("${p.start}\t${p.secs.toLong()}\t${clean(canon(p.key, p.title, p.artist))}\t${clean(p.title)}\t${clean(p.artist)}\t${clean(p.album)}\n")
            }
            JF.putPlays(s, me, y, body)
            pushed = true
        }
        if (pushed) {
            JF.setSharedPref(s, "pd|$me", index)
            runCatching { JF.pingOthers(s, "offsets") }
        }
        // Download: other devices' years whose count differs from the copy kept here.
        var got = false
        for (k in prefs.keys()) {
            if (!k.startsWith("pd|")) continue
            val dev = k.removePrefix("pd|")
            if (dev == me) continue
            for ((y, n) in parse(prefs.optString(k))) {
                if (count(dev, y) == n) continue
                val body = JF.getPlays(s, dev, y)
                dir().mkdirs()
                file(dev, y).writeText(body)
                got = true
            }
        }
        if (got) Store.scope.launch { Stats.sharedChanged() }
    }

    // The other devices' plays, each song given this phone's key where the library has it.
    fun loadShared(): List<Stats.Play> {
        val files = dir().listFiles() ?: return emptyList()
        val byItem = HashMap<String, String>()
        val byName = HashMap<String, String>()
        for (t in Store.tracks) {
            val c = canon(t.key, t.title, t.artist)
            if (c.startsWith("i:")) byItem[c.removePrefix("i:")] = t.key
            byName.putIfAbsent(canon("", t.title, t.artist), t.key)
        }
        val out = ArrayList<Stats.Play>()
        for (f in files) {
            runCatching {
                f.readLines().forEach { l ->
                    val p = l.split('\t')
                    if (p.size < 3) return@forEach
                    val st = p[0].toLongOrNull() ?: return@forEach
                    val se = p[1].toDoubleOrNull() ?: return@forEach
                    val k = p[2]
                    val key = (if (k.startsWith("i:")) byItem[k.removePrefix("i:")] else byName[k]) ?: k
                    out.add(Stats.Play(st, se, key, p.getOrElse(3) { "" }, p.getOrElse(4) { "" }, p.getOrElse(5) { "" }))
                }
            }
        }
        return out
    }
}
