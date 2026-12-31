# Wulfify Mobile (Android)

The phone version of Wulfify: same look (dark glass panels, banners, heart icons, grey accent), same library
features, and the same Jellyfin device sync as the desktop app. Written in Kotlin with Jetpack Compose, Media3
(ExoPlayer) for audio, OkHttp for the network and Coil for pictures.

## Build

1. Install Android Studio (Koala or newer). Open this folder (`WulfifyMobile`).
2. Let Gradle sync (it creates the Gradle wrapper and downloads the libraries).
3. Run on a phone or emulator (Android 8.0 / API 26 or newer).
4. Small, fast build: switch the build variant to **release** (Build > Select Build Variant, or View > Tool Windows > Build Variants), then Build > Build Bundle(s) / APK(s) > Build APK(s). Or from a terminal: `./gradlew assembleRelease`. The APK is in `app/build/outputs/apk/release/app-release.apk`. Release is shrunk (R8) and signed with the debug key, so it installs directly. A debug build is larger and slower.

This project has not been compiled yet. If Android Studio reports an error, send it to me and I will fix it.

## Screens

- Bottom navigation: Home, Search, All tracks, Liked, Playlists. Home has Albums, Artists, Downloaded,
  Your Wrapped, Library health and Settings, plus recently played. The gear (top right) opens Settings.
- Mini player above the navigation bar: cover, title, artist (or the device it is playing on), like, play/pause, next, thin progress line. Tap it for the full player.
- Full player: large cover, like, seek bar, shuffle, previous, play/pause, next, repeat one, device picker, download, lyrics, queue.
- Lyrics sit in a glass panel in place of the cover. The gear in the panel has the sync delay and the text size.
- Queue and devices open as bottom sheets. Long-press a song to select several; the three-dot menu on a row opens the song menu.

## Features (same as desktop)

- Library from Jellyfin and Subsonic/Navidrome servers, plus music on the phone (each folder is an album).
- All tracks, liked songs, playlists (Jellyfin playlists appear automatically; create, add, remove, rename and delete are sent to Jellyfin), Albums and Artists grids with playlist-style detail pages.
- Artist tags are split on commas, with a protected-names list (Settings > Library). Albums are grouped by folder (phone) or by album name and primary artist (server), so featured artists do not split an album.
- Artist pictures from Jellyfin, then Deezer and TheAudioDB; artists with no picture show a song cover.
- Sorting (title, album, release, date added, duration, source), download filter, banner headers that crop instead of squashing.
- Offline downloads (the original file up to 160 kbps, a 128 kbps Opus copy above that), per song, per selection and per playlist/album/artist. Downloaded songs play from the phone first.
- Synced lyrics from lrclib.net with the same matching rules as the desktop app.
- Queue: play next, add to queue, tap a queued song to play it and take it out of its old place.

## Playing across devices

Uses the same Jellyfin Sessions protocol as the desktop app, so the phone and the desktop appear to each other as devices on the same Jellyfin server (the first Jellyfin server in your list).

- Whichever device is playing is the audio output. Every other device shows the same track, position, play/pause, volume, shuffle, repeat and queue, and its controls act on the output device.
- The device button in the full player (and the volume slider in that sheet) chooses where the audio plays. "This phone" brings it back.
- Starting a song on the phone stops the other device and the others follow the phone.
- Only songs that exist on the Jellyfin server can be handed between devices.

## Differences from the desktop app

- Fade between songs instead of a true overlapping crossfade, and no beat matching (Media3 plays one song at a time; the desktop app has two audio voices).
- Skip silence uses ExoPlayer's silence skipping (it skips silent parts anywhere in a song, which includes the quiet end).
- Same-volume playback uses the loudness data from your Jellyfin server (run the library scan there). It can quieten loud songs but cannot boost quiet ones.
- Phone albums use cover.png (or cover.jpg, folder.jpg ...) in the folder when Android lets the app read it (allow "photos and images" access when asked), otherwise the picture embedded in the songs. Server albums use the Jellyfin cover.
- Cross-device control needs a real Jellyfin server (Navidrome's Jellyfin API has no remote control).
- Plain HTTP servers (http://192.168...) are allowed.

## Changes in 0.4.0 (matching desktop 0.5.1)

- Shuffle: a fresh random order every time over the whole list, weighted so songs played recently or very
  often come up later (play history is kept on the phone). Turning shuffle on mid-list shuffles the whole list.
- Shuffle off: re-sorting the list that is playing changes what comes next, from the current song down.
- Long lists between devices: a whole playlist or library (more than 100 songs) started on another Wulfify
  device is sent as one message, in both directions, so shuffle covers every song.
- Following another device: the position bar runs on its own clock and only corrects itself when it is more
  than 1.5 s off, so it no longer jumps.
- Full player: album name under the title and each artist under it; tapping one opens its page.
  Albums kept in folders are named by their album tag, not the folder name.
- Lyrics are fetched in the background when a song starts (and for the next song) and saved, so they open
  at once. "No lyrics found" is remembered for 3 days; Retry looks again.
- Song menu: Edit details (title, artists, album, album artist, year) for Jellyfin songs, saved on the server.
- While anything downloads, the Download button on list pages becomes "Stop downloading".
- Inter font (same as the desktop app), rounder menus and dialogs.
- Page switches: the old page slides down and fades out, the new one slides up and fades in. Each page now
  opens scrolled to the top.
- Repeat has three states, like the desktop app: off (the list ends after its last song), repeat list
  (starts again from the top, reshuffled when shuffle is on) and repeat this song. The button cycles
  off, list, song and syncs all three with the PC and the widget. Next at the end of a list starts it again.

## 0.4.1
- Settings > Style (new tab), the same colours as the desktop app: text, muted, dimmed, accent, highlight,
  controls, player buttons, panels, borders, selected row (with its own see-through slider; the playing
  song's row uses a lighter version) and the two flowing-background colours, plus a "Panel transparency"
  slider, a "Flowing background" switch and "Reset style to defaults". Tap a colour to open its sliders.
  Saved in style.json; changes show straight away.
- Flowing background: soft blobs of the two flow colours drifting over a dark base (about 30 frames a
  second while on screen). Panels are the panel colour at the chosen transparency with a thin border.
- Lyrics, smooth version: every line is laid out at the large size and scaled down, so lines keep their
  place and the size change is smooth; the glide to the next line is a fixed 0.55 s ease; scrolling by hand
  holds the view for 3 seconds after you let go.

## 0.4.2
- Settings > Style > Background picture: choose your own PNG, JPEG or WebP (the tab shows the size that
  fills this phone's screen); used when the flowing background is off, cropped to fill.
- Long press a banner (Your music, Liked songs, Downloaded songs or a playlist) for "Choose banner image..."
  and "Use default banner". The menu shows the size that fills the banner on this phone (at least 176 dp
  tall in pixels). Pictures are copied into the app, so the original can be moved or deleted.

## 0.4.3
- Lighter on the phone (nothing looks different):
  - The download button's pulsing animation only exists while that song downloads. Before, every server
    song row ran it all the time, which kept the screen redrawing at full rate whenever a list was open.
  - The flowing background moves on about 30 times a second and stops by itself while the app is in the
    background or the screen is off (it used to keep its timer running).
  - The playback ticker checks once a second instead of five times while nothing plays.
  - The in-memory picture cache is capped at 15 % of the app's memory instead of 25 % (covers on screen
    are unaffected; pictures scrolled away are reloaded from the disk cache).
- Unchanged: syncing with the PC (repeat modes, Jellyfin sessions, media controls).

## 0.4.4
- Settings > Style > Frost: with a picture background, panels can show a blurred copy of the picture
  behind them, lined up with it (like the desktop app). 0 % (the default) is clear glass, as before;
  100 % is heavily frosted. The blurred copy is made once (a small picture, rebuilt when the picture,
  the amount or the screen size changes), so nothing extra runs per frame. Not used with the flowing
  background or on the Now Playing screen.
- The bottom navigation panel now floats above the phone's back / home bar instead of stretching down
  behind it.

## 0.5.0 (matching desktop 0.6.x)

- Previous puts the song you are leaving at the top of the queue, so it shows as next up and Next goes
  back to it (before, a song that came from the queue was lost).
- New bottom bar like the desktop sidebar: Home, Search, All tracks, Liked, Playlists. Albums and Artists
  moved to Home.
- Home: greeting, six picture tiles (long press a tile to use your own picture) and Recently played.
- Your Wrapped: plays are logged in plays.log in the app's files (30 seconds of listening, or half of a
  short song, counts; skips and paused time don't). Pick this year, this month, all time or an earlier
  year: minutes, plays, songs, artists, days listened, biggest day, top songs / artists / albums,
  minutes by month (or day / year), listening by hour and new artists found. Same rules as the desktop
  app, but each device keeps its own log.
- Library health: duplicate songs (suggests which copy to keep), songs missing details (Edit for
  Jellyfin songs) and songs with no length. Delete removes Jellyfin songs from the server and its disk
  (needs "Allow media deletion" for your Jellyfin user) after asking; songs on the phone or Subsonic
  are only taken out of the library.
- When Jellyfin reports library changes, the song list re-syncs quietly 20 seconds after the last change.

## 0.5.1

- Downloads are found again if their files ended up in another server folder (for example after removing
  and adding the server again); they are moved back to where the library expects them.
- Downloaded songs keep their cover: it's saved next to the song when downloading (and fetched for
  songs downloaded earlier the next time the server is reachable). Other covers you've seen also show
  offline now, because saved covers are used even when the server marks them as old.
- Lyrics are saved with each download (and for earlier downloads the next time the server is
  reachable), so they show offline too.
- Removing downloads (the Remove downloads button, the tick on a song, the player's download button
  and Settings > Remove all) now asks first.
- Settings > Storage shows downloaded files that don't match any song in the library, with a button to
  delete them.

## 0.5.2

- Download quality: songs up to 160 kbps are downloaded as the original file (nothing lost to converting,
  and less work for the server). Bigger songs (FLAC, 256 or 320 kbps) are saved as a 128 kbps copy:
  Opus, or Vorbis if the server can't make Opus (Navidrome: Opus, then MP3, depending on what the server
  allows). Before, every download was converted to 96 kbps, which was worse than 128 kbps originals.
- When the server can't be reached, Next and auto-play skip songs that aren't downloaded instead of
  trying each one (and waiting for it to time out). Normal behaviour returns once the server is back.
- Settings > Storage > "Download all again" re-downloads everything with the new rule. Old copies keep
  playing until their replacement has finished.

## 0.6.5

- Version numbers now match the desktop app (this is the release after 0.5.3).
- Fixed: after playback had been paused for a while, Android stopped the playback service, and pressing
  play in the app did not start it again. Music then played with no media session, so the notification,
  lock screen controls and home screen widgets showed nothing (online, widgets hid this by reading
  Jellyfin). Every start of playback now makes sure the service is running.
- New home screen widget (long press the home screen, Widgets, Wulfify). Placed at 5x2 it shows the
  cover, song, artist and album, a progress bar you can tap to seek, the times, and shuffle / previous /
  play / next / repeat. It resizes down to 2x1: narrower widgets drop shuffle and repeat, then the cover;
  one row high shows the cover, song and play (with previous and next when there is room). It reads the
  player directly, so it works offline, and shows the last song (paused) when nothing has played yet;
  Play carries on from there. With the app closed, its buttons open an invisible page that starts
  playback (WidgetActionActivity), because Android may refuse to start playback from the background.
- Fixed: the playing notification sometimes never appeared. The media session is now handed to the
  playback service as soon as it is created, instead of waiting for another app to connect to it.

## 0.6.9

- Crash fix: Discord's SDK asks DiscordSocialSdkInit for the app context through the attached Activity and
  crashes when none was attached (playback started from the widget with the app closed). The status now
  only starts once an Activity was attached (MainActivity or WidgetActionActivity). Widget buttons always
  go through WidgetActionActivity, which also makes starting the playback service from the widget allowed.
- Your Wrapped counts the PC too (PlaySync.kt; the same server records as the desktop app, see its README).
  Home's Recently played also includes the other devices' plays.
- Play after a long pause: if the server dropped the stream the song is loaded again at the same place
  (once more on an error within 15 s of pressing play) instead of the error skipping to the next song.
- A list's play button resumes that list's queue when it is the one loaded (playing or paused), instead
  of starting it again with a new shuffle. Shuffle play moved into the 3-dot menu.
- Smaller sort chips (Pill small = true).
- Now playing: the blurred cover behind the player is brighter (alpha 0.85, lighter dark overlay).

## 0.6.8

- The Discord SDK's voice-chat parts are kept out of the app's manifest (tools:node="remove"): no
  microphone, Bluetooth or audio-settings permissions and no microphone service, since Wulfify only sets
  the status.
- Playlists can be reordered: Playlists > Reorder, then drag the handles. The order is shared with the PC
  in the Jellyfin shared preferences ("pl|order": time in ms, then one key per line, the server playlist id
  or n:name for local ones); the newest change wins (settings plOrderAt). Playlists the other device
  doesn't know keep their place.
- Discord: optional "Find on Spotify" button (Settings > Discord, on by default), added with the SDK's
  ActivityButton; same Spotify search link as the desktop app. Discord only shows it to other people.

## 0.6.7

- The APK only includes 64-bit ARM (arm64-v8a) native code (ndk abiFilters), so Discord's SDK adds about
  a quarter of what it did with all four processor types. 32-bit phones and x86 emulators are not supported.
- Gradle is pinned to 8.14.3 with the Gradle wrapper (gradle/wrapper). The Android Gradle plugin used
  here (8.5.2) can't build native code on Gradle 9 (NoSuchMethodError Project.exec while configuring
  C/C++), which the Discord part needs. In Android Studio: Settings > Build, Execution, Deployment >
  Build Tools > Gradle > Distribution: Wrapper.
- Discord status from the phone (Settings > Discord): "Listening to" with the song, artist, cover and time
  bar, through the Discord app on the phone (installed and signed in, no extra sign-in). Built on Discord's
  Social SDK (1.10+), which is NOT in this project: download the SDK for C++ from your application's Discord
  Social SDK > Downloads page on discord.com/developers and copy discord_partner_sdk.aar into app/libs (see
  app/libs/PUT_DISCORD_SDK_HERE.txt). With the file there, Gradle builds src/main/cpp (needs the NDK and
  CMake; Android Studio offers to install them). Without it the app builds as before and the Discord tab
  says the SDK is missing. The application ID and ImgBB key come from the PC (shared preferences on the
  Jellyfin server, dc|client and dc|imgbb) unless typed in; the phone sets dc|phone so the PC stops showing
  the phone's song. Covers: ImgBB upload (once per cover) when a key is set, otherwise Deezer.
- Real crossfade, as on the PC: near the end of a song the next one starts on a second player and fades in
  while the current one fades out (the media session moves to the new player). The fade runs every 30 ms
  instead of five times a second, which fixes the stutter near the end of songs.
- The lyrics, queue and download icons are the same as the desktop app's (ui/WulfIcons.kt).

## 0.6.6

- Settings > Widget: background colour and transparency, accent, player buttons, text and border colours
  for the home screen widget, with a preview. Defaults: the original widget look with the background at 13 %.
- The playing notification shows the Wulfify wolf as its small icon, and its shuffle / repeat buttons now
  show the current state clearly: off is the faded icon with a line through it, on is the icon on a filled
  square, and "repeat this song" shows a 1.
- Every song list (playlists, albums, artists, liked, downloaded, all tracks) has a search box under the
  banner that filters by title, artist or album. Play and shuffle then play what the search shows.
- The list's download button is now a download icon and asks first, showing roughly how much space the
  songs will take. Removing downloads moved into the list's 3-dot menu (and still asks first).
- Fixed: tapping the playing notification did nothing (the media session had no page to open), and
  Samsung's Now Bar did not show the song. The notification now opens Wulfify on the now playing screen.
- Fixed: after following another device that then went away, pressing play started the old song still
  loaded on the phone instead of the song shown. Play now carries on with the song shown, from where it was.
- Volume works like Spotify: the volume slider is the phone's media volume. The phone's volume keys move
  the slider, and the PC sees the change; while controlling the PC, the volume keys change the PC's
  volume, and the PC's volume shows on the phone's media volume. (The old separate in-app volume is gone,
  so music may be louder the first time if it was turned down inside the app.)
- Song changes animate (0.3 s, same as the desktop app): covers cross-fade once the next cover has loaded
  (no more empty square), titles and artists slide up and fade, the lyrics cross-fade and the queue
  slides up as the song that started leaves it.

## 0.7.2

- Discord covers: a status with a cover is sent again after 10 and 40 seconds, because Discord shows the logo when it
  fails to fetch the picture and never says so; the status isn't cleared for the moment between two songs; Deezer is
  only asked when there is no ImgBB key, and then loosely too (DeezerCover.kt); the PC's application ID and ImgBB key are kept on the phone; Settings >
  Discord says where the cover came from or why there is none. Covers are made ready for the next 10 songs instead of
  2, slowly, and uploads stop for a while when ImgBB says its limit is reached (UploadPace.kt).
- Discord covers are shared with the PC through Jellyfin, so each is uploaded once by either (CoverShare.kt, and
  covershare.rs on the PC). Everything is kept on the phone too and works without the server.

## 0.7.1

- Discord covers (DiscordCovers.kt): addresses are kept in discord_covers.json, so a cover is uploaded once instead
  of after every start; the next two songs' covers are found ahead; a failed one is tried again after a while; the
  status waits up to 6 seconds for a cover that is on its way instead of showing the logo first. Uploads are 256 px.

## 0.7.0

- Playback errors (Engine.onTrouble): the same song is tried again at the same place (three times for a
  network error). If the server stays away, a downloaded song plays or playback stops on this song, paused.
  Broken songs are skipped at most twice in a row. Before, one failed stream after a long pause ran through
  the whole list.
- Skip silence (MusicRenderers.kt) only cuts what can't be heard. ExoPlayer's own settings are for speech and cut
  pieces out of slow fades, which sounded sped up.
- Widget: the play button also pauses again (it always asked to play).
- Widget: state changes are passed on from the start of the process (WulfifyApp.deliverStateChanges), so it
  follows playback started from the widget itself. It is also redrawn when the screen comes on, when the app
  is left, once a minute while playing, and every half hour by Android.
- Removing downloads takes the songs out of a running "Download all"; removing a list stops it.
- Your own lyrics (OwnLyrics.kt): load a .lrc / .txt file or paste, from the gear on the lyrics page. Shared
  with the desktop app through Jellyfin.
- Settings: a list of sections, each a page of cards.
- Search (SearchQuery.kt): "--name" leaves songs out, as in "love --Taylor Swift". Same rules as on the desktop.
- Add music (Home): search YouTube or bring in a Spotify playlist (link or CSV); Wulfify on the PC downloads what is
  picked. ui/AddMusic.kt is the page, MusicFinder.kt searches YouTube and reads playlists, SongMatch.kt has the
  desktop app's matching rules (keep the two alike), PlaylistImport.kt is the open playlist, and Requests.kt sends
  the picked songs through Jellyfin and follows how the PC is doing.
- Library health no longer lists songs the server is still reading as "won't play".
- Smaller buttons (Pill): the text's line height is set, so the padding is what you see. Filters and tabs use
  small = true.
