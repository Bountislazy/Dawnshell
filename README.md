# DawnShell

**English** | [Bahasa Indonesia](README.id.md)

Wayland desktop shell built in Rust with GTK4, gtk4-layer-shell, and Cairo for **Umbriel**.

## Screenshots

![Home](screenshoot/Home.png)
![Control Center](screenshoot/Control%20Center.png)
![Media Playing](screenshoot/Media%20Playing.png)
![Launcher](screenshoot/Launcher.png)
![Wallpaper Picker](screenshoot/Wallpaper.png)

## Features

- Status bar (frame and transparent `macOS` mode with uniform white widgets, top/bottom) with fluid spring hover/press animations
- 3D Orbital popups for Audio, Network, Calendar, and Battery (toggleable with classic view) — a glowing sun core, twinkling starfield, and depth-scaled planets on a tilted orbit
- Control Center (centered or right sidebar, draggable tiles, media player, power menu) that auto-scales with display scale so nothing falls off-screen at 110–150% scale. In `macOS` bar mode it becomes a compact floating glass card under the bar (matching every popup card and the live workspace overview); in Frame/full-bar mode it stays a full-height panel that morphs fluidly into the bar without covering it
- Left sidebar overview (`Alt+Tab`) with cached workspace screenshots via `grim`
- Static & live wallpaper picker (`Mod+W`) with grid, slanted carousel, and Wallhaven search, plus matugen-generated dynamic color themes
- Auto-hiding dock with selectable styles for every theme: **Classic** (attached), **Glossy** (floating sheen), **Pill** (capsule), **Glass**, and **Minimal**
- Cloudflare WARP widget (`1.1.1.1`) with battery-style card, WARP / WARP+DoH / DNS-only modes, and one-tap connect
- Music popup with EasyEffects 10-band EQ — preset switching morphs each band with an electric sweep — and synced lyrics from LRCLIB (with title cleanup and plain-lyrics fallback)
- Settings for Display & Input: touchpad natural scroll and display scale (80–150%) applied live through Umbriel
- Optional AI agent widget (Anthropic API via `ANTHROPIC_API_KEY`, or a local Ollama model)
- App launcher (`Mod`), lockscreen, desktop widgets, screenshot/recorder (`Print` / `Mod+Shift+S`), Google Drive backup (`rclone`), and 20 themes

- Cloud backup widget with three platforms — **Google Drive, Nextcloud, Dropbox** — API-key login with validation, tutorial info per platform, sync on demand
- Profile card in the bar showing laptop & user specs; depth-black rounded screen corners like a real rounded monitor
- Screenshot/recording OSD notifications, dock that grows upward from the screen edge, and glass popup cards that stay readable on light matugen wallpapers

## Install (Arch / CachyOS)

```bash
git clone https://github.com/Bountislazy/Dawnshell.git
cd Dawnshell
chmod +x install.sh
./install.sh
```

Then log out and select **`Umbriel (DawnShell)`** in your display manager.

Make sure `~/.local/bin` is in your `$PATH`.

## Keybindings

| Key | Action |
|---|---|
| `Mod` | App Launcher |
| `Mod + W` | Wallpaper Picker |
| `Alt + Tab` | Workspace Overview (hold `Alt` + tap `Tab` to switch) |
| `Print` / `Mod + Shift + S` | Screenshot & Recorder |
| `XF86Audio*` / `XF86MonBrightness*` | Volume & Brightness OSD |

## Development

```bash
cargo run
cargo test
CARGO_BUILD_JOBS=2 cargo build --release
```

## Credits

- **Umbriel** by **Noctalia** — Wayland compositor powering this shell
- **Monolith** — inspiration and reference for layout, motion, and control center design
- **Serpantinum** — inspiration for themes, slanted wallpaper picker, lockscreen, desktop widgets, and music player design
