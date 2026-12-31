package com.wulfify.mobile

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File

// The public picture addresses of covers, for the Discord status. Finding one means an upload, so:
//  - an address is remembered in a file: each cover is uploaded once, not once every time the app starts;
//  - the next songs' covers are found ahead of time (DiscordPresence asks for them);
//  - one that could not be found is tried again after a while, instead of never.
// Used on the main thread; `find` runs in the background.
class DiscordCovers(
    private val file: () -> File, private val scope: CoroutineScope, private val now: () -> Long = System::currentTimeMillis,
    private val onFound: () -> Unit,
) {
    // `keep`: worth remembering after a restart.
    class Found(val url: String, val keep: Boolean)

    private val known = HashMap<String, String>()
    private val kept = LinkedHashMap<String, String>()
    private val busy = HashSet<String>()
    private val failed = HashMap<String, Pair<Int, Long>>()
    private var loaded = false

    private fun load() {
        if (loaded) return
        loaded = true
        runCatching { val o = JSONObject(file().readText()); for (k in o.keys()) kept[k] = o.getString(k) }
    }

    fun get(k: String): String? { load(); return known[k] ?: kept[k] }

    // Is it being looked for right now? Then it is worth waiting a moment for.
    fun coming(k: String) = k in busy

    fun busy() = busy.isNotEmpty()

    // Not known, not being looked for, and not waiting for its next try.
    fun needs(k: String): Boolean {
        if (get(k) != null || k in busy) return false
        val f = failed[k] ?: return true
        // After 4 seconds, 20 seconds, a minute, and then every five.
        return now() - f.second >= when (f.first) { 1 -> 4_000L; 2 -> 20_000L; 3 -> 60_000L; else -> 300_000L }
    }

    fun want(k: String, find: () -> Found?) {
        if (!needs(k)) return
        val f = failed[k]
        busy.add(k)
        scope.launch {
            val r = withContext(Dispatchers.IO) { runCatching { find() }.getOrNull() }
            busy.remove(k)
            if (r == null) failed[k] = ((f?.first ?: 0) + 1) to now()
            else {
                failed.remove(k)
                known[k] = r.url
                if (r.keep) { kept[k] = r.url; save() }
            }
            onFound()
        }
    }

    private fun save() {
        while (kept.size > 4000) kept.remove(kept.keys.first())
        val o = JSONObject()
        for ((k, v) in kept) o.put(k, v)
        val text = o.toString()
        scope.launch(Dispatchers.IO) { synchronized(this@DiscordCovers) { runCatching { val tmp = File(file().path + ".tmp"); tmp.writeText(text); tmp.renameTo(file()) } } }
    }
}
