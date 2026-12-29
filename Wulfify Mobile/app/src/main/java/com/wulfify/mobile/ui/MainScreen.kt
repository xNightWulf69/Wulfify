package com.wulfify.mobile.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.EaseInQuad
import androidx.compose.animation.core.EaseOutCubic
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Favorite
import androidx.compose.material.icons.rounded.Home
import androidx.compose.material.icons.rounded.LibraryMusic
import androidx.compose.material.icons.rounded.PlaylistPlay
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.graphics.Color
import com.wulfify.mobile.Engine

private class Tab(val id: Int, val label: String, val icon: ImageVector)

// What the main area shows. A detail page counts as the same screen while it is the same object.
private data class Screen(val tab: Int, val detail: Detail?)

private val tabs = listOf(
    Tab(Nav.HOME, "Home", Icons.Rounded.Home), Tab(Nav.SEARCH, "Search", Icons.Rounded.Search),
    Tab(Nav.LIBRARY, "All tracks", Icons.Rounded.LibraryMusic), Tab(Nav.LIKED, "Liked", Icons.Rounded.Favorite),
    Tab(Nav.PLAYLISTS, "Playlists", Icons.Rounded.PlaylistPlay),
)

// Pages opened from Home light up the Home button.
private fun navOwner(tab: Int) = if (tab >= Nav.ALBUMS) Nav.HOME else tab

@Composable
private fun BottomNav() {
    Row(
        // Room for the phone's own back / home bar is left below the panel, so the panel floats above it.
        Modifier.fillMaxWidth().navigationBarsPadding().padding(horizontal = 10.dp, vertical = 4.dp).glass(22.dp).padding(vertical = 6.dp),
        horizontalArrangement = Arrangement.SpaceAround,
    ) {
        tabs.forEach { t ->
            val on = navOwner(Nav.tab) == t.id
            Column(
                Modifier.clip(RoundedCornerShape(14.dp)).clickable { Nav.tab = t.id; Nav.detail = null }.padding(horizontal = 8.dp, vertical = 4.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Icon(t.icon, t.label, tint = if (on) ACCENT else MUTED, modifier = Modifier.size(24.dp))
                Text(t.label, color = if (on) ACCENT else MUTED, fontSize = 11.sp)
            }
        }
    }
}

@Composable
fun MainScreen() {
    BackHandler(enabled = Nav.showNow && !Nav.showSettings) { Nav.showNow = false }
    BackHandler(enabled = !Nav.showNow && !Nav.showSettings && Nav.detail != null) { Nav.detail = null }
    BackHandler(enabled = !Nav.showNow && !Nav.showSettings && Nav.detail == null && Nav.tab >= Nav.ALBUMS) { Nav.tab = Nav.HOME }

    AppBackground {
        Box(Modifier.fillMaxSize()) {
            Column(Modifier.fillMaxSize().statusBarsPadding()) {
                // Switching page: the old one slides all the way down and out, then the new one slides up and
                // in (1 second in all, same as the desktop app). Each page starts scrolled to the top.
                Box(Modifier.weight(1f).clipToBounds()) {
                    AnimatedContent(
                        targetState = Screen(Nav.tab, Nav.detail),
                        transitionSpec = {
                            (slideInVertically(tween(500, delayMillis = 500, easing = EaseOutCubic)) { h -> (h * 0.6f).toInt() } +
                                fadeIn(tween(500, delayMillis = 500))) togetherWith
                                (slideOutVertically(tween(450, easing = EaseInQuad)) { h -> h } + fadeOut(tween(450)))
                        },
                        label = "page",
                    ) { sc ->
                        val d = sc.detail
                        Box(Modifier.fillMaxSize()) {
                            if (d != null) DetailPage(d) else when (sc.tab) {
                                Nav.HOME -> HomePage()
                                Nav.SEARCH -> SearchPage()
                                Nav.LIBRARY -> LibraryPage()
                                Nav.LIKED -> LikedPage()
                                Nav.ALBUMS -> AlbumsPage()
                                Nav.ARTISTS -> ArtistsPage()
                                Nav.WRAPPED -> WrappedPage()
                                Nav.HEALTH -> HealthPage()
                                Nav.ADD -> AddMusicPage()
                                else -> PlaylistsPage()
                            }
                        }
                    }
                }
                MiniPlayer()
                BottomNav()
            }

            AnimatedVisibility(Nav.showNow, enter = slideInVertically { it }, exit = slideOutVertically { it }) { NowPlayingScreen() }
            if (Nav.showSettings) SettingsScreen()

            TrackMenuSheet()
            RemoveDownloadsDialog()
            DownloadDialog()
            PlaylistPickerSheet()
            AddSongsSheet()
            QueueSheet()
            DevicesSheet()
            PlaylistDialogs()
            EditDetailsDialog()
            SongInfoSheet()

            Engine.toastMsg?.let { m ->
                Box(Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(bottom = 150.dp, start = 24.dp, end = 24.dp)) {
                    Text(
                        m, color = TEXT, fontSize = 14.sp,
                        modifier = Modifier.glass(16.dp).background(Color(30, 30, 34, 200)).padding(horizontal = 16.dp, vertical = 10.dp),
                    )
                }
            }
        }
    }
}
