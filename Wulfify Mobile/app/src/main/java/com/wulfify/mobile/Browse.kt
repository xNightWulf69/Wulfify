package com.wulfify.mobile

import java.io.File

class AlbumEntry(val key: String, val name: String, val artist: String, val keys: List<String>, val coverTrack: Track?)
class ArtistEntry(val key: String, val name: String, val keys: List<String>, val coverTrack: Track?)
class BrowseData(val albums: List<AlbumEntry>, val artists: List<ArtistEntry>)

// Albums and artists derived from the track list.
//  - Artist tags are split on commas ("Eminem, Dr Dre, 50 Cent" is three artists), except protected names.
//  - Songs on the phone are grouped by the folder they are in (the folder is the album).
//  - Server songs are grouped by album name and primary artist, so featured artists do not split an album.
object Browse {
    private var src: List<Track>? = null
    private var srcNoSplit = ""
    private var cached = BrowseData(emptyList(), emptyList())

    fun init() {}

    fun data(): BrowseData {
        val tracks = Store.tracks
        val ns = Store.settings.noSplit
        if (src !== tracks || srcNoSplit != ns) {
            cached = build(tracks, protectedNames(ns))
            src = tracks
            srcNoSplit = ns
        }
        return cached
    }

    fun protectedNames(text: String) = text.lines().map { it.trim() }.filter { it.isNotEmpty() }

    fun splitArtists(s: String, protected: List<String>): List<String> {
        var work = s
        val lower = s.lowercase()
        if (lower.length == s.length) {
            for (p in protected) {
                val pl = p.lowercase()
                if (pl.isEmpty()) continue
                var from = 0
                while (from < lower.length) {
                    val i = lower.indexOf(pl, from)
                    if (i < 0) break
                    val b = i + pl.length
                    work = work.substring(0, i) + work.substring(i, b).replace(',', '\u0001') + work.substring(b)
                    from = b
                }
            }
        }
        val out = ArrayList<String>()
        for (part in work.split(',')) {
            val name = part.trim().replace('\u0001', ',')
            if (name.isEmpty()) continue
            if (out.none { it.equals(name, ignoreCase = true) }) out.add(name)
        }
        return out
    }

    private fun build(tracks: List<Track>, prot: List<String>): BrowseData {
        fun primary(t: Track): String {
            val aa = splitArtists(t.albumArtist.trim(), prot)
            val src = if (aa.isNotEmpty()) aa else splitArtists(t.artist, prot)
            return src.firstOrNull() ?: ""
        }
        // How often each primary artist owns an album name (server songs).
        val ownerCounts = HashMap<String, HashMap<String, Pair<Int, String>>>()
        for (t in tracks) {
            if (!t.isRemote) continue
            val album = t.album.trim().lowercase()
            if (album.isEmpty()) continue
            val p = primary(t)
            if (p.isEmpty()) continue
            val m = ownerCounts.getOrPut(album) { HashMap() }
            val e = m[p.lowercase()]
            m[p.lowercase()] = ((e?.first ?: 0) + 1) to p
        }

        class A(val key: String, var name: String, var artist: String, val keys: MutableList<String> = mutableListOf(), var cover: Track? = null, var coverScore: Int = -1)
        val albums = LinkedHashMap<String, A>()
        val folderOwners = HashMap<String, HashMap<String, Int>>()
        // Album tags seen in each folder: the album is shown by its tag (which can hold : ? and so on),
        // not by the folder name, which cannot.
        val folderTags = HashMap<String, HashMap<String, Int>>()
        val artists = HashMap<String, ArtistEntryBuilder>()

        for (t in tracks) {
            val names = splitArtists(t.artist, prot)
            for (n in names) {
                val k = n.lowercase()
                val e = artists.getOrPut(k) { ArtistEntryBuilder(k, n) }
                e.keys.add(t.key)
                if (e.cover == null && t.coverId.isNotEmpty()) e.cover = t
            }
            // Songs on the phone, and server songs that report their folder, are grouped by folder.
            val local = !t.isRemote || t.folder.isNotBlank()
            val albumName = when {
                !t.isRemote -> t.album
                t.folder.isNotBlank() -> t.folder.trimEnd('/', '\\').substringAfterLast('/').substringAfterLast('\\').ifEmpty { t.album.trim() }
                else -> t.album.trim()
            }
            if (albumName.isEmpty()) continue
            val own = primary(t)
            val key: String
            var ownerName = own
            if (local) {
                key = "dir\u0001" + t.folder.lowercase()
                folderOwners.getOrPut(key) { HashMap() }.merge(own, 1, Int::plus)
                t.album.trim().takeIf { it.isNotEmpty() }?.let { folderTags.getOrPut(key) { HashMap() }.merge(it, 1, Int::plus) }
            } else {
                val involved = HashSet<String>()
                names.forEach { involved.add(it.lowercase()) }
                splitArtists(t.albumArtist.trim(), prot).forEach { involved.add(it.lowercase()) }
                val cands = ownerCounts[albumName.lowercase()]?.filterKeys { it in involved }?.values
                ownerName = cands?.sortedWith(compareByDescending<Pair<Int, String>> { it.first }.thenBy { it.second })?.firstOrNull()?.second ?: own
                key = albumName.lowercase() + "\u0001" + ownerName.lowercase()
            }
            val a = albums.getOrPut(key) { A(key, albumName, ownerName) }
            a.keys.add(t.key)
            if (t.coverId.isNotEmpty() && a.cover == null) a.cover = t
        }
        for ((k, a) in albums) {
            if (k.startsWith("dir\u0001")) {
                folderOwners[k]?.maxByOrNull { it.value }?.key?.takeIf { it.isNotEmpty() }?.let { a.artist = it }
                folderTags[k]?.maxByOrNull { it.value }?.key?.let { a.name = it }
            }
        }
        val albumList = albums.values.map { AlbumEntry(it.key, it.name, it.artist, it.keys, it.cover) }
            .sortedWith(compareBy({ it.name.lowercase() }, { it.artist.lowercase() }))
        val artistList = artists.values.map { ArtistEntry(it.key, it.name, it.keys, it.cover) }.sortedBy { it.key }
        return BrowseData(albumList, artistList)
    }

    private class ArtistEntryBuilder(val key: String, val name: String) {
        val keys = mutableListOf<String>()
        var cover: Track? = null
    }

    fun artistImagePath(e: ArtistEntry): String? = Store.artistImages[e.key]?.takeIf { File(it).exists() }
}
