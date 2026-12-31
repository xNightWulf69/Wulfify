# Wulfify

A Spotify-inspired local music player written in Rust with a native egui interface and Rodio audio playback.

## What's included

- Import individual audio files or recursively scan a folder.
- Persistent local library and user-created playlists.
- Add tracks to playlists, remove tracks from a playlist, or remove tracks from the library.
- Search by title, artist, album, or file path.
- Read embedded title, artist, album, album-artist and year tags when available; fall back to filename/folder names when tags are missing.
- Extract and display embedded album artwork when present.
- Bottom-centred playback controls, seek/progress bar, elapsed time, total duration, volume, previous/next, shuffle and repeat.
- Dark interface with consistent icon-like controls and album-art placeholders.
- Library and playlists are saved in the operating system's application data directory.

## Build on Windows 11

1. Install Rust using https://rustup.rs/.
2. Install Visual Studio Build Tools with the **Desktop development with C++** workload and Windows SDK.
3. Open PowerShell in this folder and run:

```powershell
cargo check
cargo run --release
```

To build the executable:

```powershell
cargo build --release
```

The executable is at `target\release\Wulfify.exe`.

## Supported formats

The decoder is built with Rodio's Symphonia format support. Actual codec support depends on the selected format and decoder features; MP3, FLAC, WAV, OGG, M4A/AAC, Opus and AIFF are intended targets. Metadata and artwork availability depends on the tags embedded in each file. Tracks without embedded artwork use a built-in placeholder.

## Spotify integration limitation

This application plays local files. It does not stream Spotify catalogue music or authenticate a Spotify account. The Spotify developer portal shortcut is informational only. Spotify Web API access can provide eligible account and playlist metadata under Spotify's current developer terms, but it does not provide a general-purpose way for a third-party desktop app to decode protected Spotify streams.

## Data

The library and playlists are stored as JSON under the application data directory (`Wulfify/Wulfify/library.json`). Embedded artwork is extracted beside the source audio file so the player can display it without modifying the audio file itself.

## Playing across devices (Jellyfin)

With a Jellyfin server added, every running copy of Wulfify is a device on that server and all
of them stay in sync:

- Whichever device is playing is the audio output. Every other device automatically shows the same
  track, artist, position, play/pause state, volume, shuffle, repeat and upcoming queue.
- Controls work from any device (play/pause, next, previous, seek, volume, shuffle, repeat,
  double-clicking a track, queueing). They act on the device that is playing.
- The device button in the player bar (left of the lyrics button) chooses where the audio plays.
  Picking a device moves the current track, position and queue there; "This device" brings it back.
- Two copies on one PC are two devices (each gets its own device id).
- Devices use the first Jellyfin server in your server list. Navidrome's Jellyfin API does not
  implement remote control, so this needs a real Jellyfin server.

## Jellyfin playlists

- Playlists on your Jellyfin server appear in the sidebar automatically (after a sync, at startup and
  about once a minute). The server is the source of truth for linked playlists.
- Playlists you create in the app are created on Jellyfin as well, once they have their name. Adding or
  removing tracks, renaming and deleting are sent to the server too (renaming and deleting need
  sufficient permission on the server; if the server refuses, a message is shown).
- Tracks that are not on the Jellyfin server (local files) stay in the playlist locally only.

## Offline downloads

- Click the download icon at the right of a Jellyfin track row (All tracks or any playlist), or use
  "Download for offline use" in the right-click menu (works on a multi-selection). Click the icon again,
  or choose "Remove download", to delete the offline copy.
- To save disk space, Jellyfin re-encodes the track to Ogg Vorbis at 96 kbps (Navidrome/Subsonic: MP3
  at 96 kbps). If the server cannot do that, the original file is downloaded instead.
- Downloaded tracks play from disk first, so they also work while the server is unreachable. They are
  stored in the app data folder under "downloads". The bitrate is the DOWNLOAD_KBPS constant in server.rs.

## Settings

Open Settings with the gear icon in the sidebar header.

- Mixing: "Skip silence at the end of songs" starts the next song as soon as the audible part of a song is
  over, and "Crossfade between songs" blends the end of one song into the next over 1 to 12 seconds.
  Songs are analysed the first time they play (the result is cached in analysis.json), and the next song
  is fetched a little before it is needed.
- Sound: "Play all songs at the same volume" measures every song once (EBU R128 loudness) and plays it
  louder or quieter to reach the target loudness.
- Library: artist names that contain a comma and must not be split, and a button to fetch artist pictures again.

## Albums and artists

- "Albums" and "Artists" sit under "All tracks" in the sidebar and show a grid. Clicking an item opens a
  playlist-style page with its songs.
- Artist tags are split on commas ("Eminem, Dr Dre, 50 Cent" is three artists). Names listed under
  Settings > Library are kept whole.
- Album covers use cover.png (or cover.jpg, folder.jpg, ...) inside the album folder first, then embedded artwork.
- Artist pictures come from your Jellyfin server and are cached in the app data folder.

## Lyrics

The lyrics page fills the page like the others, between the sidebar and the queue. Sync and text size are in
the gear menu at the top right of the lyrics page.

## Notes for 0.3.1

- Assets are now WebP (bg, icon, banner_0..3, heart_fill, heart_line); `assets/icon.ico` is still used for the exe icon.
- Local files re-read their tags on every start and after every sync, so tag edits show up without re-importing.
- Albums are grouped by name plus the primary artist, so featured artists no longer split an album.
- Artist pictures are matched by a normalised name (P!nk matches P1nk) and searched on the server; failed lookups are retried on the next start.
- Track table has a download column. Click its icon to filter (all / downloaded / not downloaded); drag its left edge to resize.
- Playlists have a Download button that downloads (or removes) the whole playlist.
- Local albums are now the folders the files are in (folder name = album name). Artists with no server picture fall back to the cover of one of their songs.

## Notes for 0.4.0

### Island
- A small now-playing pill at the top centre of the primary monitor (Settings > App to turn it off).
- Playing: cover, title and a 3-bar equaliser animation. The equaliser is drawn in code and is not linked
  to the audio; it redraws about 12 times a second.
- Paused: nothing is drawn, but hovering the top centre of the screen still opens the controls.
- Hover: seek bar, previous / play / next, shuffle, repeat and the heart.
- Hidden while a fullscreen app (game, video) is in front and while Wulfify itself is in front.

### Windows media controls
- Wulfify shows up in the Windows media flyout and on the lock screen, and media keys work through it.
- The old global media hotkeys are removed (they blocked the media keys for other apps).

### Close to tray
- Settings > App > "Close to tray instead of quitting". The close button then hides Wulfify and the music
  keeps playing. Left-click the tray icon to bring it back; right-click it for Play/Pause, Next, Previous and Quit.

### YouTube
- "YouTube" in the sidebar searches YouTube Music (Songs) or regular YouTube (Videos).
- Download opens a Save box: title, artist, album, album artist, year, track number and the cover
  (video thumbnail cropped square, the album folder's cover, or any image file).
- Saved as `<music folder>\<album>\<title>.m4a` (music folder is D:\Music by default, Settings > App).
  The audio is YouTube's 128 kbps AAC copied without re-encoding. All YouTube metadata is removed and only the
  fields from the Save box are written. A file with the same name is replaced.
- A cover.png is written to the album folder when it does not have a cover yet.
- New songs appear in All tracks, Albums and Artists straight away.
- The download queue shows under the YouTube entry in the sidebar while something is downloading.
- Helper programs are downloaded with the button in Settings > App (or on the YouTube page) into the app
  data folder under "tools": yt-dlp, QuickJS (a small JavaScript runtime yt-dlp needs for YouTube) and,
  only if ffmpeg is not already on your PATH, ffmpeg. The same button updates yt-dlp later.

## Notes for 0.4.1

- Songs saved from YouTube (and songs you edit) are announced to Jellyfin, and Wulfify syncs again a few
  times over the next two to three minutes until the server has them. If the quick update is not enough,
  a full library scan is requested (both need an administrator account on the server).
- When the server has the same file as a local song in the music folder, the local entry is replaced by
  the server one, so songs are no longer listed twice. Likes, playlists and the queue move over.
- Right-click a song > "Edit details": title, artist, album, album artist, year, track number and cover.
  Files named <album>\<title> are moved or renamed to match. Works for server songs too when their file
  is in the music folder on this PC.
- YouTube page: real Open and Download buttons, separators between results, and square cover art on the
  Songs tab (16:9 on Videos). Both tabs save the audio only.
- Island: hangs from the top edge like a notch, shows the artist under the title, and no longer has
  black corners (the window is cut to the shape).

## Notes for 0.4.2

- Island: volume slider under the artist (click the speaker to mute; scrolling over the island also
  changes the volume).
- Shuffle off: the play button starts at the top of the list as sorted on screen; double-clicking a song
  plays on down the list from there. With nothing loaded, the player-bar play button resumes the last song,
  or plays the list on screen.
- Shuffle on: a fresh random order of the whole list every time (playlists, albums, artists, all tracks),
  weighted so songs played recently or very often tend to come later. Every song still plays once per round.
  Play history is kept in plays.json in the app data folder.
- Playing on another Wulfify device now sends the whole list, not just the next 100 songs.
- The like heart has its own column between Title and Album. Click its header to sort liked songs first.
- Fix: messages from the previous song (position, "finished") could make the player skip through several
  songs in a row. They are ignored until the new song has started. Skip silence also ignores analyses that
  claim more than half of a song is silent.
- With a Jellyfin server set up, songs saved from YouTube are not added as local songs; they appear once the
  server has them. Without a server they are added locally as before.

## Notes for 0.4.3

- Island: the slim (playing) notch is about half as tall. Hovering grows it smoothly into the full controls
  and it shrinks back the same way; it also slides in and out when playback starts and stops. The window keeps
  one size and only its outline changes, so the animation does not stutter.
- YouTube: the active tab is white with black text, the other dark with white text. Lighter separators.
  15 results per search (the RESULTS constant in youtube.rs). Leaving the page clears it (results,
  thumbnails, search box) to free memory; downloads keep going.
- Opening a playlist, album, artist or other list always starts the track list at the top.

## Notes for 0.4.4

- Hide the island to click what is under it: press the hotkey (Ctrl+Alt+H by default; Settings > App has
  a few other choices or Off), right-click the island, or use "Show / hide island" in the tray menu. The same
  hotkey (or the tray item, or the button in Settings > App) brings it back.

## Notes for 0.4.5

- Editing a song that is on Jellyfin now asks Jellyfin to re-read that song's tags (and cover) from the
  file, so artist, album and other changes show up there. This needs an administrator account.
- The big play button only shows pause for the list that is actually playing. Pressing it on another list
  (All tracks while a playlist plays, for example) starts that list.
- Play button with shuffle on: starts with a random song (weighted) of the whole list, also when the music
  plays on another device that has shuffle on.
- Turning shuffle on starts a fresh weighted shuffle of the whole list. With shuffle off, the queue is the
  list from the current song down, in the order it is sorted on screen; re-sorting the playing list
  (title A-Z / Z-A, album, date...) updates what comes next.
- Queue: the drag handle is on the right. The row follows the mouse while you drag it and the other rows
  slide out of the way.
- Fix: scrolling at the bottom of a list no longer keeps going.

## Notes for 0.5.0

- Font: Inter (Regular and SemiBold, Latin characters only, about 135 KB in total; licence in
  assets/fonts/Inter-OFL.txt). Titles and other important text use SemiBold. Other scripts and symbols
  still fall back to the built-in fonts.
- Player bar: the source sits under the cover; title, album and artists are stacked closer together.
  Click the album or any of the artists (comma-separated artists are separate links) to open its page.
- Albums are named after the album tag, not the folder name (folders cannot hold : or ?). Grouping still
  follows the folders.
- Lyrics slide up over the track list (same size, following the sidebar and queue) and slide back down.
- Smoother movement: page fade when switching lists, sidebar collapse/expand slides, toasts fade in and out,
  row hover fades.
- Ctrl+F jumps to the search box of the page that is open (also on the YouTube page). Esc in the box
  clears the search.
- Menus, dialogs and pop-ups use the same border, corner radius and shadow as the main panels. Save and
  Cancel buttons in dialogs are white (main action) and dark (cancel).
- Track rows are 52 px (were 60), still with a gap between highlighted rows.
- The sidebar shows "N tracks" under a playlist name (no "Playlist").
- Playing on another device: the position bar follows a smooth local clock instead of jumping with every
  report from that device.
- Editing a Jellyfin song whose file is not reachable from this PC now changes its details (and cover) on
  the server directly. When the file is in the music folder, the file itself is changed as before.

## Notes for 0.5.1

- Page switch: the old page slides down and fades out, then the new one slides up and fades in (about 0.7 s).
- Start-up no longer plays a split second of the last song before pausing: it is loaded paused.
- While offline downloads are running, the Download button (playlists, Liked, albums, artists) becomes
  "Stop downloading", which cancels everything queued and stops the ones in progress.
- Queue: every row has an X to the right of the drag handle. In "Next in queue" it removes the song from
  the queue; in "Next from list / shuffle" it skips that song this time (the playlist is not changed).
- Player bar: the heart sits just after the longest of title, album and artists.
- Lyrics are looked up in the background when a song starts (and for the next song) and saved, so opening
  the lyrics is instant. "No lyrics found" is remembered for three days; Retry always looks again.
- Clicking the magnifying glass in the search bar clears the search.
- Taskbar: hovering Wulfify's taskbar button shows previous / play-pause / next buttons under the preview.
- Tray menu Quit now really quits, straight away: music stops and the island and tray icon go at once, your place
  is saved, then the app ends (with a 3 second safety timer in case it is slow to react while hidden).
- Settings > App: "Keep the island over fullscreen games and apps". The island stays on top of borderless
  and fullscreen windows without activating itself, so the game stays the active window. Exclusive
  fullscreen games draw over everything, so use borderless there. The hotkey and right-click still hide it.
- Tray: Wulfify no longer minimises itself when it goes to the tray. A minimised window could stop getting
  frames, so the tray menu (Show, Play / Pause, Next, Previous, island, Quit), media keys and the next song
  waited or did nothing. The window now stays open far off screen (out of the taskbar and Alt+Tab), so
  everything keeps running, and Show puts it back where it was (maximised if it was).
- After a restart, the big play button on a list that holds the restored song carries on with that song
  (paused at the saved place) instead of starting the list again. Pressing play while a restored server song
  is still downloading now starts it when it arrives.
- Island: stays up while Wulfify itself is in front. Opening it now morphs: the cover, title, artist and
  equaliser move and grow from their slim places into their open places (and shrink back), and the
  rest (heart, volume, seek bar, buttons) fades in once there is room.
- Tray, round two: the taskbar preview buttons talked to Explorer every frame while their button did not
  exist (in the tray), which held up the whole app. They now only update when something changes, never
  from the tray, and wait a few seconds after a failure. "Show" (menu or left click) brings the window
  back straight from the tray's own handler, and every tray command asks for the next frame at once.
- Coming back from the tray: the page is drawn for a few frames while the window is still out of sight,
  then it comes back, so it never flashes just the background first.
- Lyrics: drawn by hand now. Every line keeps a fixed slot, so a line growing or shrinking never pushes the
  others; the view glides to the current line; size and colour ease in and out; lines fade near the edges.
  Scrolling by hand holds the view for 3 seconds. Smooth frames only while something moves.
- Page change: the old page slides all the way down and out (0.45 s), then the new one slides up and in
  (0.5 s); 1 second in all.
- Repeat has three states: off (a list ends after its last song; with shuffle, after every song played
  once), repeat list (keeps going forever, reshuffling each round with shuffle on) and repeat this song.
  The button cycles off, list, song; the song state shows a small 1.
- Search: typing no longer stops when nothing matches (the box had an automatic id that changed when the
  Download button disappeared with the results).
- Settings > App: "Flowing glass background": slowly flowing blue and purple light (taken from the
  background picture) with frosted-glass panels over it. Drawn tiny and stretched, about 20 times a second,
  only while Wulfify is on screen.
- Lyrics, round two: text is always laid out at the large size and scaled down as a picture, so the size
  change is perfectly smooth; the glide to the next line is a fixed 0.55 s ease (no creeping tail) and is
  placed at fractions of a pixel; up to 120 frames a second while it moves.
- Flowing glass, round two: brighter colours, larger and faster movement, and a slow wave warp so the
  colours swirl and stream. Panels follow glassmorphism / liquid glass: an extra-blurred view of the
  background (slightly magnified, like a lens), only a faint dark wash, a sheen fading down from the top
  edge, a thin bright rim and a soft shadow underneath.
- Flowing glass, round three: the blue is the Wulfify icon's blue (36, 176, 250); bright overlaps keep
  their colour instead of washing out to white; the panels are dark tinted glass (the background glows
  through dimmed, with a dark wash), so the app stays a dark theme.
- Flowing glass, round four: the panels' copy of the background is darkened into tinted glass when it is
  made (about half brightness over deep navy), and drawn as it is, instead of relying on see-through
  layers on top, which came out much lighter on screen than intended.
- Flowing glass, round five: the panes are the moving background itself (enlarged 2 %, like a lens)
  under a see-through blue-black filter with a faint rim. Darkness is GLASS_DARK in main.rs.
- Settings > Style (new tab): the flowing glass switch (moved from App), a "Panel transparency" slider
  (0 % solid to 100 % clear, used with both backgrounds) and colour pickers for text, muted, dimmed,
  accent, highlight, controls (the greys of rails, borders and buttons), the panel tint and the two
  flowing-background colours, plus "Reset style to defaults". Saved with the other settings; changes
  show straight away. Colours live in src/theme.rs.
- Style, round two: new colours for Borders (panel, menu and dialog outlines), Player buttons (play /
  pause, previous, next, and shuffle / repeat while off; on still uses Accent; the play symbol turns
  dark or light to stay readable), Hovered row and Selected row (each with its own see-through slider;
  the playing song uses a lighter Selected). Buttons, queue and sidebar tiles now all use the same
  Controls shade (hover is a little lighter), so buttons match the "All tracks" style tiles.
- Own pictures: Settings > Style > Background picture (PNG, JPEG or WebP; at least 1920 x 1080, larger for
  1440p / 4K) is used when the flowing background is off. Right click a playlist banner (also Liked songs,
  Downloaded songs and Your music) to choose its picture (at least 300 px tall; 3000 x 300 suits wide
  windows) or go back to the default. Pictures keep their proportions and are cropped to fill. The chosen
  file is copied into Wulfify's data folder (images), so moving the original is fine.
- Lighter on the computer (nothing looks different):
  - The song list is no longer filtered and sorted from the whole library on every frame; it is rebuilt
    when the page, search, sort or library changes (and at least once a second).
  - Songs scrolled out of view are skipped instead of being built every frame.
  - The queue looks songs up in a table instead of searching the whole library for each row every frame.
  - Small covers (song rows, queue) use 128 px copies instead of 600 / 300 px ones (much less memory).
  - The flowing background works out its wave once per row and column instead of per pixel, and hands
    its picture over without copying.
  - The GPU's 4x multisampling is off (egui already smooths edges itself): less GPU work and memory.
- Vsync is off: NVIDIA's OpenGL driver tends to keep a CPU thread spinning while it waits for the screen
  refresh, for both windows on every frame. Windows' compositor keeps the window tear-free and the app
  paces its own frames, so nothing looks different.
- Ctrl+Shift+P shows frames per second and frame times in the top right corner (to track down CPU use).
- Frame pacing fix: egui shortens every "repaint after" by its guess of one frame (1/60 s), so the flowing
  background ran at 60 frames a second instead of 30 and the seek-bar pace at about 20 instead of 15.
  repaint_after() in main.rs adds the guess back, so the intended rates are kept (half the frames with the
  flowing background on).
- At most 60 frames a second (moving the mouse over the window used to redraw at up to 240). The lyrics
  glide also runs at 60.
- Less memory:
  - The built-in background picture was 7001 x 4001: about 106 MB once decoded, decoded twice (sharp and
    blurred) and kept as a texture that size. It is now 3840 x 2195 (still sharp on 4K screens): about
    a third of the memory, and much quicker to load (this was likely the short CPU spike when switching
    to the picture background). The app icon went from 1254 to 512 px.
  - Covers not drawn for two minutes are let go (checked every 15 s); scrolling through many albums or
    songs used to keep every cover until Wulfify closed.
- Settings > Style > Frost (picture background only): how blurred the picture looks through the panels,
  from 0 % (clear glass, the picture stays sharp) to 100 % (heavily frosted). 80 % is the old look.
  Built from a 640 px copy of the picture, so moving the slider is quick and nothing extra runs per frame.
- Faster YouTube search and song details:
  - yt-dlp now uses the unpacked Windows build (tools\yt-dlp\yt-dlp.exe). The single-file yt-dlp.exe
    unpacked a whole Python runtime to a temp folder on every start, adding a second or more to every
    search and lookup. Existing installs switch over by themselves the first time the YouTube page opens
    (about 30 MB, in the background); searching works with the old one meanwhile. "Update yt-dlp"
    fetches the latest unpacked build.
  - Song details for the Save box skip YouTube's player script (only needed for the audio links).
  - Resting the mouse on a result for a moment fetches its details early, and details are remembered,
    so the Save box usually opens already filled in.

## 0.6.0
- Sidebar: Home, All tracks, Liked songs and your playlists. Everything else is on Home.
- Home: picture tiles for Albums, Artists, Your Wrapped, Downloaded, YouTube and Library health (right
  click a tile to choose its own picture, at least 900 x 450), plus Recently played. The YouTube row
  still appears in the sidebar while songs are downloading, with their progress.
- Listening history (plays.log in the data folder): a play counts after 30 seconds of listening (or half
  of a short song); paused time and skips do not count.
- Your Wrapped: this month, any year or all time. Top artist banner, minutes, plays, different songs,
  artists and days listened; top 10 (or 50) songs, artists and albums with pictures; minutes by month /
  day / year; when in the day you listen; biggest day, first song of the period and new artists found.
- Library health: duplicates (same title and first artist, lengths within 3 s; the most complete copy is
  suggested to keep and the rest are ticked), songs missing a title, artist, album, year or cover (Edit
  details opens the tag editor) and songs that report no length. Deleting asks first: server songs are
  deleted on Jellyfin (permanent; the user needs "Allow media deletion"), files on this PC go to the
  Recycle Bin. The check runs in the background and again after the library changes.
- Server library refresh: when Jellyfin reports library changes (new, removed or edited songs) Wulfify
  re-reads the song list quietly about 20 seconds after the last change, and once shortly after start-up.
- Discord "Listening to" status (Settings > App): song, artist, album cover (looked up on Deezer) and a
  progress bar; cleared when paused. Needs a Discord application's ID (steps are in Settings).
- SteelSeries GG output switch: the speaker button next to the volume lists your real output devices and
  switches the one behind Sonar's channel for Wulfify (Aux by default; set in Settings > App). In Sonar's
  streamer mode it switches the personal (monitoring) mix. Shown only when GG is installed.
- New dependencies: chrono (local dates for stats), native-tls (GG's local HTTPS address).
- Discord covers: catbox.moe links open in a browser but Discord cannot load them (a "?"), so own covers
  now go to ImgBB instead: with a free ImgBB API key (Settings > App) each album's cover is shrunk to
  512 px and uploaded once, and the link is kept in discord_covers.json. Without a key, Deezer covers are
  used. Only cover pictures are uploaded.
- Previous puts the song it leaves back at the top of the queue, so Next returns to it and the queue
  panel shows it as next up. It stays queued like any other song (remove or move it in the panel).
- Pointing-hand mouse pointer over everything clickable: sidebar rows, player controls, the song /
  artist / album links in the player, seek and volume bars, tiles, menus, buttons and the island. Song
  rows, panel backgrounds and text boxes keep their normal pointer.

### 0.6.5

- Wulfify no longer keeps the folder it was started from locked (Windows holds a program's working
  folder open while it runs). It now moves to its own data folder at start-up, so the build folder can be
  deleted or renamed while Wulfify is open. Nothing was ever read from that folder.
- install.bat: builds Wulfify and copies it to %LOCALAPPDATA%\Programs\Wulfify with a Start menu
  shortcut (desktop shortcut optional). Run the installed copy and the source folder, including
  target\, can be deleted at any time. (target\release\build\...\out only holds the exe icon and file
  details made while building; nothing runs from it.)

### 0.7.2

- Discord covers are shared with the phone (covershare.rs, CoverShare.kt there), so each is uploaded to ImgBB once by
  either. Both keep everything on disk in shared_covers.json and work without the server; on Jellyfin each device
  writes its own list (wulfify-cov-<device>, named in the shared preferences as cv|<device>) and fetches the others'.
  Covers are recognised by album name and a fingerprint of 4 x 4 colours, as the files differ between devices.
- With an ImgBB key Deezer is never used. Covers are made ready for the next 10 songs, slowly, and uploads stop for a
  while when ImgBB says its limit is reached (Pace in discord.rs). Settings > Discord says how the current cover went.
- The status waits up to 10 seconds for its cover, is sent again after 10 and 40 seconds, and stays between two songs.
- The application ID and ImgBB key are sent to the server again when they are missing there.

### 0.7.1

- Discord covers (discord.rs): found in the background and the next song's ahead of time; the status is sent again when
  the cover comes in later (a cover that loaded after the song started was never passed on); it waits up to 6 seconds
  for one that is on its way instead of showing the logo; a failed one is tried again. Uploads are 256 px.

### 0.7.0

- Seek bar: songs are opened with their file size (Decoder::try_from), so jumping back works in every format.
  In .m4a files it used to end the song, which skipped to the next one. A drag moves the song once, on release.
- Playback: a song that will not start is fetched and tried again at the same place; at most two songs in a row
  are skipped. A lost output device is opened again. Late messages from this PC no longer reach the device the
  music was moved to, and when that device goes away its song stays here, paused, with its queue.
- Settings: new window that can be moved and resized (settings_ui.rs, cards.rs) with Playback, Library, Island, YouTube, Discord, App, Style.
- Island: left / right position, top or bottom edge. At the bottom it stands on the taskbar or sits
  inside it as a rounded pill (a topmost window over the taskbar), and turns into the flat-edged shape on the
  screen's edge when a fullscreen or borderless app covers the taskbar.
- YouTube > Spotify playlist (spotlink.rs, spotify.rs): finds the songs of a public playlist you don't have.
  Songs are compared leniently (spotlink.rs: brackets, feat., remastered, punctuation and starred-out words
  don't matter; remixes and live versions do). YouTube Music is asked directly for artist, album and length,
  with yt-dlp as the fallback. import_state.rs keeps an unfinished import in import.json, carries on at the next
  start, deletes cut-off files and drops everything once the playlist is finished. Approved matches download to <app data>\waiting and only join the library once their details are saved.
  A link gives the first 100 songs; a CSV export has no limit.
- Your own lyrics (ownlyrics.rs, lyrics_edit.rs): load a .lrc / .txt file or paste, shared through Jellyfin.
- Age-restricted songs can use your own YouTube sign-in (Settings > YouTube; Firefox, Vivaldi or a cookies file). It
  is only tried after YouTube asks for an age check.
- After saving a song the Jellyfin music library is scanned at once (server.rs, jf_scan_music) instead of through the
  file update message, which Jellyfin holds back for a minute. The Sync button does the same first.
- Library health skips songs the server got in the last half hour, and a known length is kept while the server
  reads a file again.
- Songs picked in Wulfify Mobile (Home > Add music) are downloaded by this PC (phone.rs). They come through Jellyfin,
  so they wait while the PC is off. With several PCs, one does the downloading. Settings > YouTube turns it off.
- Search (search.rs): "--name" leaves songs out, as in "--Eminem --Jessie Reyez" or "love --Taylor Swift".
- Lyrics close when something in the sidebar is clicked. Removing a list of downloads stops its running download.

### 0.6.9

- Your Wrapped counts the phone too. Each device puts its plays on Jellyfin, one DisplayPreferences record
  per device per year ("wulfify-plays-<device>-<year>", CustomPrefs "p" = the play lines), and lists
  itself in the shared preferences as "pd|<device>" = "label|year:count,...". A year is uploaded when its
  count differs from that index, and another device's year is downloaded into plays_shared/ when its count
  differs from the copy kept here. Songs are matched across devices by server item id ("i:<id>") or by
  title and artist ("t:<title>|<artist>"), then given this PC's own key where the library has the song.
- The big play button resumes a list paused from that same list with the same queue and shuffle order
  (it used to shuffle again). Holding it for half a second starts the list again with shuffle on and a
  fresh order.
- Pointer: an interactable Area's background registers as a click area with the id
  layer_id.with("move"); it no longer counts as a button, so the sidebar and other panels keep the arrow.

### 0.6.8

- Playlists can be reordered in the sidebar: drag one up or down (it swaps past the middle of the next
  row, and the list scrolls near its edges), or right-click > Move up / Move down. The order is shared
  with the phone in the Jellyfin shared preferences ("pl|order"; newest change wins, settings
  pl_order_at). Playlists the other device doesn't know keep their place.
- Discord: optional "Find on Spotify" button (Settings > App, on by default, settings discord_spotify).
  It links to https://open.spotify.com/search/<title first-artist>. Discord only shows buttons to other
  people, not on your own status. The setup text now names Discord's renamed Activity Sharing setting.

### 0.6.7

- Settings fits any screen: the window is never taller or wider than Wulfify's window, and each tab's
  contents scroll when they don't fit (the tabs stay at the top).
- Discord: the application ID and ImgBB key are shared with Wulfify Mobile through the Jellyfin shared
  preferences (dc|client, dc|imgbb), so its own Discord status needs no typing. While this PC isn't
  playing and the phone doesn't set its own status (dc|phone), the PC's status shows what another Wulfify
  device plays, or the device this PC controls.
- The queue's open / closed state is saved (settings.json show_queue).
- Seek bar: the player area starts 10 px higher (see-through) and the click band is centred on the rail,
  so its top half is clickable and the area below it no longer seeks.
- Under the cover: only the song's source (server / local), centred under the art.
- The pointing hand only shows over things that can be pressed: window backgrounds, the list banner and
  the empty space under lists keep the arrow.
- Island: a brief gap with no song (or a short pause) between songs no longer makes it close and reopen.
- GPU memory: one background texture per kind is kept (the old one is freed), the blurred/sharp ones are
  freed while the flowing background is on, and the Settings preview reads the picture size from the
  file header instead of loading another copy.

### 0.6.6

- Output device without SteelSeries GG: the speaker button next to the volume lists Windows' output
  devices and plays Wulfify through the one picked (other apps are not affected); the song carries on at
  the same place on the new device, and the choice is remembered.
- Settings > App > "SteelSeries GG (Sonar) support" (on by default when GG is installed): when on, the
  button switches the device behind the chosen Sonar channel (Aux by default), as before.
- Song changes animate (0.3 s) in the player bar, the queue and the lyrics: the old song slides and fades
  out while the new one slides and fades in (src/songfade.rs). In the island only the cover, title and
  artist cross-fade, in their current places (open or slim); the notch and equaliser don't move.
- Fixed: switching list again before the new page had finished sliding up showed only the next page's
  slide-in. The page on screen now drops out from where it is.
