<p align="center">
  <img src="assets/icon.webp" alt="Wulfify" width="120">
</p>

<h1 align="center">Wulfify</h1>

<p align="center">
  <b>A Spotify-style music player for the music you own.</b><br>
  Local files or your own Jellyfin / Navidrome server. Synced lyrics, your own Wrapped, every colour yours.<br>
  No subscription, no ads, nothing tracked.
</p>

<p align="center">
  <a href="../../releases/latest"><b>Download the latest release</b></a>
  &nbsp;&middot;&nbsp; Windows 10 / 11 (64-bit) &nbsp;&middot;&nbsp; Android 8+
</p>

<p align="center">
  <img alt="Written in Rust" src="https://img.shields.io/badge/written%20in-Rust-dea584?logo=rust&logoColor=white">
  <img alt="Rust share" src="https://img.shields.io/badge/Rust-99.8%25%20of%20the%20code-dea584">
  <img alt="Platform" src="https://img.shields.io/badge/platform-Windows%20%7C%20Android-24b0fa">
</p>

---

## What it is

Wulfify looks and feels like the streaming apps you know, but everything it plays is yours: files on
your PC, or the library on your own Jellyfin or Navidrome server. Liked songs, playlists and where you
stopped listening stay in sync between your PC and your phone.

The Windows app is written in **Rust** with a native [egui](https://github.com/emilk/egui) interface.
There is no web browser inside it (no Electron), so it starts fast and uses around 70 MB of memory.
The Android app is a native Kotlin app.

## Wulfify for Windows

**Library**
- MP3, FLAC, M4A/AAC, ALAC, OGG Vorbis, WAV and more
- Your PC files and your Jellyfin / Navidrome library in one list
- Liked songs and playlists sync with Jellyfin both ways; new, removed and edited server songs appear by themselves

**Playback**
- Crossfade, skip silence and the same loudness for every song
- Smarter shuffle, three repeat modes and a queue you can reorder
- Previous puts the song you left at the top of the queue, so Next goes back to it
- Output device picker; SteelSeries GG users can switch Sonar between earphones and speakers

**Lyrics**
- Synced, word-by-word lyrics found automatically and saved for offline use
- Click a line to jump there; timing offset per song, synced to every device

**The island**
- A small now-playing pill at the top of the screen, over other windows and (optionally) borderless or fullscreen games
- Show or hide it with a hotkey (Ctrl+Alt+H by default)

**Home, Wrapped and library health**
- Home with Albums, Artists, Downloaded, Your Wrapped and Library health tiles, plus Recently played
- Your Wrapped for this month, any year or all time: top songs, artists and albums, minutes, plays, listening by hour and month, your biggest day and new artists
- Library health finds duplicates (and suggests which copy to keep), songs with missing details and songs that won't play

**Tools**
- Search YouTube and YouTube Music and save clean audio files with cover art
- Tag editor for local and Jellyfin songs

**Windows and Discord**
- Media keys, the Windows media overlay and taskbar buttons
- Close to the tray and keep listening
- Discord "Listening to" status with the song, artist, cover and a progress bar

**Make it yours**
- 13 colours you can change, a flowing two-colour background or your own wallpaper with frosted glass panels
- Right-click any playlist banner or Home tile to give it your own picture

## Wulfify Mobile (Android)

- Your Jellyfin or Navidrome library on your phone, with the same likes, playlists and lyrics offsets as your PC
- Control what's playing on your PC, or take playback over onto the phone
- **Offline downloads**: songs up to 160 kbps are saved as the original file; bigger ones as a small 128 kbps Opus copy. Covers and lyrics are saved with them
- Plays downloaded songs with no server, and skips songs that need one while you're offline
- **Home screen widget**: cover, song, tap-to-seek progress bar, and shuffle / previous / play / next / repeat. Resizes from 2x1 to 5x2
- Home, Your Wrapped and Library health, just like on your PC
- Notification and lock screen controls

## Install

1. Go to [Releases](../../releases/latest).
2. **Windows:** download `Wulfify_Windows_vX.Y.Z.exe` and run it. Windows SmartScreen may warn about
   an unknown publisher because the app isn't code-signed; choose **More info > Run anyway**.
3. **Android:** download `Wulfify_Android_vX.Y.Z.apk` on your phone and open it. Allow installing
   from your browser or file manager when Android asks.

Both apps use the same version number. A release may only contain one of them when the other hasn't
changed; the newest of each is always the one to get.

## Build from source

Requirements: [Rust](https://rustup.rs/) (stable) and, on Windows, Visual Studio Build Tools with the
**Desktop development with C++** workload.

```powershell
git clone <this repository>
cd Wulfify
cargo build --release
```

The finished program is `target\release\Wulfify.exe`.

## Your data

Your library, playlists, play history and settings are stored on your own devices. Nothing is sent
anywhere except to the servers you add yourself, the lyrics lookup, and Discord / ImgBB if you turn
the Discord status on.

## Language breakdown (Windows app)

| Language | Share of source | Files |
|---|---|---|
| Rust | 99.8 % (about 14,400 lines) | 25 |
| TOML (Cargo.toml) | 0.2 % | 1 |

## Credits

Built with [egui / eframe](https://github.com/emilk/egui), [rodio](https://github.com/RustAudio/rodio) and
[Symphonia](https://github.com/pdeljanov/Symphonia), [lofty](https://github.com/Serial-ATA/lofty-rs),
[ureq](https://github.com/algesten/ureq), [tungstenite](https://github.com/snapview/tungstenite-rs) and
other great Rust crates.

Made by **xNightWulf**.
