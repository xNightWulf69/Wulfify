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
  <img alt="Windows app: Rust" src="https://img.shields.io/badge/Windows%20app-Rust-dea584?logo=rust&logoColor=white">
  <img alt="Android app: Kotlin" src="https://img.shields.io/badge/Android%20app-Kotlin-7f52ff?logo=kotlin&logoColor=white">
  <img alt="Top language" src="https://img.shields.io/github/languages/top/xNightWulf69/Wulfify">
  <img alt="Platform" src="https://img.shields.io/badge/platform-Windows%20%7C%20Android-24b0fa">
</p>

---

## What it is

Wulfify looks and feels like the streaming apps you know, but everything it plays is yours: files on
your PC, or the library on your own Jellyfin or Navidrome server. Liked songs, playlists and where you
stopped listening stay in sync between your PC and your phone.

- **Wulfify for Windows** is written entirely in **Rust**, with a native [egui](https://github.com/emilk/egui)
  interface drawn on the GPU. There is no web browser inside it (no Electron), so it's a single small
  program that starts quickly.
- **Wulfify for Android** is a native **Kotlin** app built with Jetpack Compose and Media3 (ExoPlayer).
  The optional Discord status adds a small C++ bridge to Discord's own SDK.

## Wulfify for Windows

**Library**
- MP3, FLAC, M4A/AAC, ALAC, OGG Vorbis, WAV and more
- Your PC files and your Jellyfin / Navidrome library in one list
- Liked songs and playlists sync with Jellyfin both ways; new, removed and edited server songs appear by themselves
- Leave things out of a search with `--`: `love --Taylor Swift` finds "love" but nothing by her

**Playback**
- Crossfade, skip silence and the same loudness for every song
- Smarter shuffle, three repeat modes and a queue you can reorder
- Previous puts the song you left at the top of the queue, so Next goes back to it
- Output device picker; SteelSeries GG users can switch the device behind a Sonar channel

**Add music**
- Search YouTube and YouTube Music and save clean audio files with cover art and details (uses yt-dlp and ffmpeg, downloaded for you the first time)
- Import a Spotify playlist from its link or a CSV export: Wulfify compares it with your library and finds the songs you're missing on YouTube. You approve them, and check their details before they join your library
- Downloads carry on where they were after a restart or a lost connection
- Downloads the songs you pick on your phone, even from the tray

**Lyrics**
- Synced, word-by-word lyrics found automatically and saved for offline use
- Click a line to jump there; timing offset per song, synced to every device
- Add your own from a `.lrc` or `.txt` file, or paste them; shared with your other devices through Jellyfin

**The island**
- A small now-playing pill over your other windows and (optionally) borderless or fullscreen games
- Top or bottom of the screen, as far left or right as you like. At the bottom it can stand on the taskbar or sit inside it
- Show or hide it with a hotkey (Ctrl+Alt+H by default)

**Home, Wrapped and library health**
- Home with Albums, Artists, Downloaded, Your Wrapped and Library health tiles, plus Recently played
- Your Wrapped for this month, any year or all time: top songs, artists and albums, minutes, plays, listening by hour and month, your biggest day and new artists. It counts what you play on your PC and your phone
- Library health finds duplicates (and suggests which copy to keep), songs with missing details and songs that won't play
- Tag editor for local and Jellyfin songs

**Windows and Discord**
- Media keys, the Windows media overlay and taskbar buttons
- Close to the tray and keep listening
- Discord status with the song, artist, cover and a progress bar

**Make it yours**
- 13 colours you can change, a flowing two-colour background or your own wallpaper with frosted glass panels
- Right-click any playlist banner or Home tile to give it your own picture

## Wulfify for Android

**Library and playback**
- Your Jellyfin or Navidrome library on your phone, plus the music saved on it
- The same likes, playlists, lyrics and Wrapped as on your PC, through Jellyfin
- Control what's playing on your PC, or take playback over onto the phone
- Real crossfade between songs, the same as on the PC, and skip silence
- Search everywhere, or inside any playlist, album or artist, with the same `--` to leave things out
- Volume works like Spotify: the slider is your phone's media volume

**Add music from your phone**
- Search YouTube or bring in a Spotify playlist, check the details, and Wulfify on your PC downloads the songs into your library
- Works from anywhere you can reach your Jellyfin server. If your PC is off, the songs wait until it's on

**Offline downloads**
- Songs up to 160 kbps are saved as the original file; bigger ones as a small 128 kbps Opus copy. Covers and lyrics are saved with them
- Plays downloaded songs with no server, and skips songs that need one while you're offline

**Widget, lock screen and Discord**
- **Home screen widget**: cover, song, tap-to-seek progress bar, and shuffle / previous / play / next / repeat. Resizes from 2x1 to 5x2, with your own colours
- Notification, lock screen and Samsung Now Bar controls
- **Discord status** through the Discord app on your phone, using the settings from your PC

**The rest**
- Home, Your Wrapped and Library health, just like on your PC
- Your own lyrics from a file or pasted
- Change the colours, background and pictures

## Install

1. Go to [Releases](../../releases/latest).
2. **Windows:** download `Wulfify_Windows_vX.Y.Z.exe` and run it. Windows SmartScreen may warn about
   an unknown publisher because the app isn't code-signed; choose **More info > Run anyway**.
3. **Android:** download `Wulfify_Android_vX.Y.Z.apk` on your phone and open it. Allow installing
   from your browser or file manager when Android asks.

Both apps use the same version number. A release may only contain one of them when the other hasn't
changed; the newest of each is always the one to get.

## Build from source

The repository has one folder per app:

| Folder | App | Language |
|---|---|---|
| `Wulfify` | Windows | Rust |
| `Wulfify Mobile` | Android | Kotlin (plus an optional C++ bridge for Discord) |

### Windows (`Wulfify`)

You need:
- [Rust](https://rustup.rs/) (stable)
- [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with the
  **Desktop development with C++** workload (Rust uses its linker on Windows)

```powershell
git clone https://github.com/xNightWulf69/Wulfify.git
cd Wulfify\Wulfify
cargo build --release
```

The finished program is `target\release\Wulfify.exe`. It's a single file: copy it anywhere and run it.
The first release build takes a few minutes because of full link-time optimisation; later builds are faster.

### Android (`Wulfify Mobile`)

You need:
- [Android Studio](https://developer.android.com/studio) (it includes the Android SDK and a suitable JDK)

**With Android Studio:**
1. **File > Open** and choose the `Wulfify Mobile` folder.
2. Let it sync. The project uses the Gradle wrapper, so the right Gradle version (8.14.3) is downloaded
   for you. If it asks, use **Settings > Build, Execution, Deployment > Build Tools > Gradle >
   Distribution: Wrapper**.
3. **Build > Build App Bundle(s) / APK(s) > Build APK(s)**, or press Run with your phone connected.

**From the command line** (JDK 17 or newer on your PATH, and the Android SDK installed):

```powershell
cd "Wulfify\Wulfify Mobile"
.\gradlew.bat assembleRelease
```

On macOS or Linux use `./gradlew assembleRelease`. The APK is
`app/build/outputs/apk/release/app-release.apk`. Release builds are signed with the debug key so they
install straight away; use your own signing key if you publish your own build.

**Optional: Discord status on the phone.** This uses Discord's Social SDK, which isn't included in this
repository: each developer downloads it from their own Discord developer account. Without it the app builds and works normally;
the Discord setting just says the SDK is missing. To add it:
1. On [discord.com/developers](https://discord.com/developers/applications), open (or create) your
   application, turn on the **Discord Social SDK** and download the SDK for C++ (version 1.10 or newer)
   from its **Downloads** page.
2. Copy `discord_partner_sdk.aar` into `Wulfify Mobile/app/libs`.
3. Build as above. Android Studio may offer to install the **NDK** and **CMake** the first time; accept.

## Your data

Your library, playlists, play history and settings are stored on your own devices, and on your own Jellyfin
server when you use one to keep them in sync. Nothing is sent to the developer.

Wulfify looks some things up online, and only sends what each lookup needs:

| For | Asks |
|---|---|
| Lyrics | LRCLIB, NetEase, KuGou and lyrics.ovh, with the song and artist |
| Artist pictures | Deezer and TheAudioDB, with the artist's name |
| Finding and downloading songs | YouTube, and SponsorBlock for the parts that aren't music |
| Spotify playlists | Spotify's public page for the link you paste. No account needed |
| Discord status, if you turn it on | Discord, Deezer and ImgBB (for covers) |

## Credits

Windows: [egui / eframe](https://github.com/emilk/egui), [rodio](https://github.com/RustAudio/rodio) and
[Symphonia](https://github.com/pdeljanov/Symphonia), [lofty](https://github.com/Serial-ATA/lofty-rs),
[ureq](https://github.com/algesten/ureq), [tungstenite](https://github.com/snapview/tungstenite-rs) and
other great Rust crates.

Android: [Jetpack Compose](https://developer.android.com/compose),
[Media3 / ExoPlayer](https://developer.android.com/media/media3), [OkHttp](https://square.github.io/okhttp/)
and [Coil](https://coil-kt.github.io/coil/).

Made by **xNightWulf**.
