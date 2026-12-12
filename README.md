# musicplayer
<img width="1920" height="1080" alt="image" src="https://github.com/user-attachments/assets/bab2a5a8-91cb-4ada-88b6-271a69d01f91" />

A desktop music player built in Rust (`iced`) **100% by vibecoding** for my personal setup. I made it for myself and my daily workflow, but if anyone wants it or is curious, well, here it is as-is.

> **Environment note:** Built and tested **only for Hyprland** (Wayland). I don't know if it works properly, breaks, or what might fail on other compositors, desktop environments, or systems.

## Features

* **Music Folder Selection:** Pick and manage your music folders to load your local library.
* **Native Hyprland Transparency:** Built to work seamlessly with native transparency/opacity in Hyprland.
* **Playback & Queue:** Play, pause, skip tracks, seek on the progress bar, and build a queue with "play next" priority (`#1`, `#2`, etc.) and context menus.
* **Playlists:** Playlist management (including deleting playlists) and smooth browsing across large libraries with virtualized scrolling in the songs view.
* **MPRIS Support:** Integration for system-level control and status.
* **Discord Rich Presence (`src/discord_rpc.rs`):** Shows the current track, artist, playback/timestamp state, and cover art on your Discord profile (falling back to `cover_default` when none is found or a lookup fails).
* **Tailored to My Workspace:** Designed to fit into my Hyprland config and personal desktop scripts/tools.

## Build & Run

If you want to try it with your own Discord app:

```bash
MUSICPLAYER_DISCORD_CLIENT_ID="YOUR_CLIENT_ID" cargo build --release
./target/release/musicplayer
