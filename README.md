# DawnShell `v0.2.1`

**English** | [Bahasa Indonesia](README.id.md)

Wayland desktop shell built in Rust with GTK4, `gtk4-layer-shell`, and Cairo for **Umbriel**.

## Screenshots

![Home](screenshoot/Home.png)
![Control Center](screenshoot/Control%20Center.png)
![Media Playing](screenshoot/Media%20Playing.png)
![Launcher](screenshoot/Launcher.png)
![Wallpaper Picker](screenshoot/Wallpaper.png)
![Settings](screenshoot/Settings.png)

## Features

- **Single Morphing Bar Popout Host & Motion System:** All bar popups (`Control Center`, `Wi-Fi`, `Battery`, `Audio`, `Music`, `Calendar`, `Profile`, `WARP`, `Cloud`) share one continuous morphing layer-shell host with dynamic Cairo concave ears, Material 3 Expressive spatial/effects curves, VSync tick animations, and Cairo radial ripple feedback
- **Status Bar & Workspaces:** Frame and transparent `macOS` bar modes (top/bottom, compact, auto-hide, toggleable reserve space), elastic trailing-pill workspaces with mouse-wheel switching, native `gio::DBus` Now Playing capsule (full UTF-8 CJK/emoji support), and 3D Orbital popups toggleable from Settings
- **Redesigned Control Center (1.25× Ready):** Flush right-attached popout under the bar with segmented `Controls` / `Overview` / `Monitor` tabs, GIF/image Wi-Fi hero card, 8 crisp quick toggles with chained-option indicators, unified 3-slider card (Volume, Microphone, Brightness), 5 uniform power buttons with `HeatHold` press-and-hold safety, and a Task Manager–style **Monitor** tab (live CPU area chart + Memory, Network, Battery, Uptime cards)
- **15 Interactive Desktop Widgets & Redactor:** Drag, freely resize (shrink & expand all 4 sides/corners), rotate (`15°`), reorder z-layers, switch styles, or apply the 1-click **Dashboard Preset**:
  - **Clock** (4 styles), **System Hub** (CPU / RAM / Disk + live temp), **Quick Tasks** (interactive checklist), **Now Playing + Dual-Wave Visualizer**, **Focus Session** (Pomodoro timer), **Calendar Week + Agenda**, **Live Network Speed**, **Weather** (4-hour forecast), **Synced Lyrics** (transparent text-only or card, height-adaptive 1–11 lines, Left/Center/Right alignment, and **Kanji / Romaji / Both** directly synced from **Aeri (`ytm-rs`)** cache or LRCLIB), **Battery**, **5-Style Music Visualizer** (60/120 FPS PipeWire FFT), **Notes**, **Profile**, **Uptime**, and **Cloud**
- **Seamless Edge-Attached OSD:** Flush left-edge Cairo concave-ear vertical card for Volume & Brightness (`% → anti-aliased liquid bar → icon`) and centered flat-tonal horizontal pill for Keyboard Backlight, Airplane Mode, and Notifications
- **Horizontal Music Player & EQ:** 2-column popup with spinning vinyl art, EasyEffects 10-band EQ with electric morph sweep, and synced lyrics (Aeri + LRCLIB)
- **Wallpaper Picker & Themes:** Static & live video wallpaper picker (`Mod+W`, grid & slanted carousel, Wallhaven search, cover/contain/fill framing, auto-pause when covered), **Matugen** dynamic wallpaper theming, plus curated palettes (`Nord`, `Slate Amber`, `Tokyo`, `Mocha`, light themes, etc.) and `Red Hat Display` / `Ubuntu` / `Spline Sans Mono` typography
- **Polished Modular Settings:** Live search (`Ctrl+F` / `/`), Display & Input (Umbriel fractional scaling `80–150%`, natural scroll, tap-to-click), Widget Desktop manager, Dock (`Classic`, `Glossy`, `Pill`, `Glass`, `Minimal`), Bar, Launcher, Lockscreen, Capture, Kitty/Fastfetch sync, Cloud Backup (`Google Drive`, `Nextcloud`, `Dropbox`), and Zotero
- **Desktop Essentials:** App launcher (`Mod`), workspace overview (`Alt+Tab` / `Mod+O`), workspace strip, clipboard manager (`Mod+V`), cheatsheet (`Mod+/`), lockscreen, screenshot & screen recorder (`Print` / `Mod+Shift+S`) with floating Recording OSD, boot greeting, and depth-black rounded screen corners

## Install (Arch / CachyOS / Void Linux)

DawnShell ships with an **interactive TUI installer** (`install.sh`) that lets you pick your terminal, Umbriel config profile, desktop widget preset, icon theme, greeter (`greetd` + `cage` + **ReGreet** GUI themed for DawnShell, or `tuigreet`), and optional modules before installing—automatically provisioning core Wayland/GTK4/PipeWire dependencies, full UI fonts + Nerd Symbols (`Red Hat Display`, `Ubuntu`, `Spline Sans Mono`, `JetBrainsMono Nerd`, `Nerd Fonts Symbols`, `Noto CJK & Emoji`), complete icon/cursor stack (`YAMIS Monochrome`, `Papirus`, `Breeze`, `Adwaita` + `Legacy`, `Adwaita` cursors, DawnShell SVG logo), Wayland login session, greeter setup, and system services.

```bash
git clone https://github.com/Bountislazy/Dawnshell.git
cd Dawnshell
chmod +x install.sh
./install.sh            # Interactive menu
./install.sh --check    # Check current dependencies, fonts & icons
./install.sh --full     # Non-interactive full install
./install.sh --minimal  # Non-interactive minimal install
```

Then log out and select **`Umbriel (DawnShell)`** in your display manager. Make sure `~/.local/bin` is in your `$PATH`.

## Keybindings

| Key | Action |
|---|---|
| `Mod` | App Launcher |
| `Mod + 1..9` | Switch to workspace `1..9` (auto-creates if missing) |
| `Mod + Shift + 1..9` | Move focused window to workspace `1..9` |
| `Mod + W` | Wallpaper Picker |
| `Alt + Tab` / `Mod + O` | Workspace Overview |
| `Mod + V` | Clipboard History |
| `Mod + /` | Keybindings Cheatsheet |
| `Print` / `Mod + Shift + S` | Screenshot & Screen Recorder |
| `XF86Audio*` / `XF86MonBrightness*` | Volume & Brightness OSD |

## Development

```bash
cargo run
cargo test
CARGO_BUILD_JOBS=2 cargo build --release
```

## Credits

- **Umbriel** by **Noctalia** — Wayland compositor powering this shell
- **Caelestia** & **iNiR** — inspiration for continuous bar popout morphing, Material 3 Expressive motion, HeatHold, and flat-tonal UI design
- **Monolith** & **Serpantinum** — inspiration for layout, themes, slanted wallpaper picker, lockscreen, desktop widgets, and music player design
