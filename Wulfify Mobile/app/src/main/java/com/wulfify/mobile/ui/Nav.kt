package com.wulfify.mobile.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.wulfify.mobile.Track

sealed class Detail {
    object Liked : Detail()
    object Downloaded : Detail()
    class Playlist(val id: String) : Detail()
    class Album(val key: String) : Detail()
    class Artist(val key: String) : Detail()
}

class TrackMenuReq(val track: Track, val playlistId: String?)

// Screen-level state shared by all pages.
object Nav {
    // Bottom bar: Home, Search, All tracks, Liked, Playlists. Albums, Artists, Wrapped and Library health
    // open from Home (like the desktop app's sidebar and Home page).
    const val HOME = 0
    const val SEARCH = 1
    const val LIBRARY = 2
    const val LIKED = 3
    const val PLAYLISTS = 4
    const val ALBUMS = 5
    const val ARTISTS = 6
    const val WRAPPED = 7
    const val HEALTH = 8
    const val ADD = 9
    var tab by mutableStateOf(HOME)
    var detail by mutableStateOf<Detail?>(null)
    var showNow by mutableStateOf(false)
    var showSettings by mutableStateOf(false)
    var settingsTab by mutableStateOf(-1) // the open section (SettingsScreen.kt); -1 = the list of sections
    var showQueue by mutableStateOf(false)
    var showDevices by mutableStateOf(false)
    var menu by mutableStateOf<TrackMenuReq?>(null)
    var pickFor by mutableStateOf<List<String>?>(null) // track keys waiting for a playlist choice
    var addSongsTo by mutableStateOf<String?>(null) // playlist id
    var renameId by mutableStateOf<String?>(null)
    var newPlaylist by mutableStateOf(false)
    var songInfo by mutableStateOf<SongInfoReq?>(null) // a song to download whose details are open (AddMusic.kt)
    var editTrack by mutableStateOf<Track?>(null) // song whose details are being edited
}
