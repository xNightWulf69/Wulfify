package com.wulfify.mobile

import org.json.JSONObject
import java.io.File

// The public addresses of covers for the Discord status, shared between your Wulfify devices, so a cover one of
// them uploaded is never uploaded again by another. The desktop app has the same rules (covershare.rs): keep the
// two alike.
//
// The devices store pictures differently, so a cover is recognised by its album's name and what it looks like:
// the average colour of 4 x 4 fields. One line per cover: "<name> <look> <address>".
//
// Every device keeps its own list and a copy of the others' (shared_covers.json), so all of it works without the
// server. On Jellyfin a device writes only its own list ("wulfify-cov-<device>") and names it in the shared
// preferences as "cv|<device>" = "<how many>-<check>". So nothing can be overwritten by another.
class CoverLists {
    class Print(val name: String, val look: String)
    class Other(val v: String, val lines: List<String>)

    private var own = ArrayList<String>()
    private val others = HashMap<String, Other>()

    fun ownText() = own.joinToString("\n")
    fun index() = "${own.size}-${md5Hex(ownText()).take(8)}"

    private fun all() = own.asSequence() + others.values.asSequence().flatMap { it.lines.asSequence() }

    fun find(p: Print): String? = all().mapNotNull { parts(it) }.firstOrNull { it[0] == p.name && sameLook(it[1], p.look) }?.let { HOST + it[2] }

    fun has(url: String): Boolean {
        if (!url.startsWith(HOST)) return true
        val u = url.removePrefix(HOST)
        return all().any { it.endsWith(u) && parts(it)?.get(2) == u }
    }

    // Returns false when it can't be shared, or already is.
    fun add(p: Print, url: String): Boolean {
        val line = "${p.name} ${p.look} ${if (url.startsWith(HOST)) url.removePrefix(HOST) else ""}"
        if (parts(line) == null || find(p) != null) return false
        own.add(line)
        own = cut(own)
        return true
    }

    // This device's list as the server has it: kept too, in case the app's data was cleared.
    fun mergeOwn(text: String) {
        val here = own.toHashSet()
        own = cut(ArrayList(lines(text).filter { it !in here } + own))
    }

    // Must this device's list be sent, and which lists have to be fetched?
    fun compare(server: Map<String, String>, me: String): Pair<Boolean, List<Pair<String, String>>> {
        val send = server[me]?.let { it != index() } ?: own.isNotEmpty()
        return send to server.filter { (d, v) -> d != me && others[d]?.v != v }.toList()
    }

    fun setOther(dev: String, v: String, text: String) { others[dev] = Other(v, cut(ArrayList(lines(text)))) }

    fun toJson(): String {
        val o = JSONObject()
        for ((k, x) in others) o.put(k, JSONObject().put("v", x.v).put("t", x.lines.joinToString("\n")))
        return JSONObject().put("own", ownText()).put("others", o).toString()
    }

    companion object {
        private const val HOST = "https://i.ibb.co/"
        private const val MAX = 5000

        fun fromJson(t: String): CoverLists {
            val l = CoverLists()
            val v = JSONObject(t)
            l.own = ArrayList(lines(v.optString("own")))
            v.optJSONObject("others")?.let { o -> for (k in o.keys()) o.optJSONObject(k)?.let { l.setOther(k, it.optString("v"), it.optString("t")) } }
            return l
        }

        // The name counts without spaces, signs and capitals. Without an album the song does.
        private fun nameKey(album: String, title: String): String {
            val low = (if (album.isBlank()) title else album).trim().lowercase()
            val plain = low.filter { it.isLetterOrDigit() }
            return md5Hex((if (album.isBlank()) "t:" else "a:") + plain.ifEmpty { low }).take(12)
        }

        // `argb`: one number for every point, row by row.
        fun printOf(album: String, title: String, w: Int, h: Int, argb: IntArray): Print? {
            if (w < 4 || h < 4 || argb.size < w * h) return null
            val look = StringBuilder(48)
            for (cy in 0..3) for (cx in 0..3) {
                var r = 0L; var g = 0L; var b = 0L; var n = 0L
                for (y in cy * h / 4 until (cy + 1) * h / 4) for (x in cx * w / 4 until (cx + 1) * w / 4) {
                    val c = argb[y * w + x]
                    r += (c shr 16) and 255; g += (c shr 8) and 255; b += c and 255; n++
                }
                for (s in longArrayOf(r, g, b)) look.append((s / n / 16).toString(16))
            }
            return Print(nameKey(album, title), look.toString())
        }

        // The same picture, saved or shrunk another way: every value at most one step off.
        private fun sameLook(a: String, b: String) =
            a.length == b.length && a.indices.all { val x = Character.digit(a[it], 16); val y = Character.digit(b[it], 16); x >= 0 && y >= 0 && Math.abs(x - y) <= 1 }

        private fun parts(line: String): List<String>? {
            val p = line.split(' ')
            val ok = p.size == 3 && p[0].length == 12 && p[1].length == 48 && p[2].isNotEmpty() && p[2].length < 200 &&
                p[2].all { it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' || it in "/._-%" }
            return if (ok) p else null
        }

        // Only lines that make sense: they come from the server.
        private fun lines(text: String) = text.split('\n').filter { parts(it) != null }

        private fun cut(v: ArrayList<String>) = if (v.size > MAX) ArrayList(v.subList(v.size - MAX, v.size)) else v
    }
}

// This phone's copy of the lists, in a file, and passing them on through Jellyfin. Used on background threads.
object CoverShare {
    private var lists: CoverLists? = null

    private fun file() = File(Store.app.filesDir, "shared_covers.json")
    private fun docId(dev: String) = "wulfify-cov-" + dev.filter { it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' || it == '-' || it == '_' }

    private fun open(): CoverLists = lists ?: (runCatching { CoverLists.fromJson(file().readText()) }.getOrNull() ?: CoverLists()).also { lists = it }

    private fun save(l: CoverLists) {
        runCatching { val tmp = File(file().path + ".tmp"); tmp.writeText(l.toJson()); tmp.renameTo(file()) }
    }

    @Synchronized fun find(p: CoverLists.Print): String? = open().find(p)
    @Synchronized fun has(url: String): Boolean = open().has(url)

    // Something new goes to the other devices straight away. Without a connection the next sync does it (run).
    fun add(p: CoverLists.Print, url: String) {
        val new = synchronized(this) { open().let { l -> l.add(p, url).also { if (it) save(l) } } }
        if (new) PlaylistSync.push(PlaylistSync.Op.Covers)
    }

    @Synchronized private fun ownWith(text: String): Pair<String, String> = open().let { l -> l.mergeOwn(text); save(l); l.ownText() to l.index() }
    @Synchronized private fun compare(server: Map<String, String>) = open().compare(server, PlaySync.deviceId())
    @Synchronized private fun setOther(dev: String, v: String, text: String) { open().let { it.setOther(dev, v, text); save(it) } }

    // Sends this phone's list (on the background worker).
    fun push(s: Server) {
        val me = PlaySync.deviceId()
        val (text, index) = ownWith(JF.getText(s, docId(me)))
        JF.putText(s, docId(me), text)
        JF.setSharedPref(s, "cv|$me", index)
    }

    // Runs on a background thread when the shared preferences are read.
    fun run(s: Server, prefs: JSONObject) {
        val server = HashMap<String, String>()
        for (k in prefs.keys()) if (k.startsWith("cv|")) server[k.removePrefix("cv|")] = prefs.optString(k)
        val (send, get) = compare(server)
        for ((dev, v) in get) setOther(dev, v, JF.getText(s, docId(dev)))
        if (send) PlaylistSync.push(PlaylistSync.Op.Covers)
    }
}
