# DawnShell

**English** | [Bahasa Indonesia](README.id.md)

Wayland desktop shell built in Rust with GTK4, gtk4-layer-shell, and Cairo for **Umbriel**.

## Screenshots

![Home](screenshoot/Home.png)
![Control Center](screenshoot/Control%20Center.png)
![Media Playing](screenshoot/Media%20Playing.png)

## Features

- Status bar (frame and transparent `macOS` mode, top/bottom)
- 3D Orbital popups for Audio, Calendar, and Battery (toggleable with classic view)
- Control Center (centered or right sidebar, draggable tiles, media player, power menu)
- Left sidebar overview (`Alt+Tab`) with cached workspace screenshots via `grim`
- Static & live wallpaper picker (`Mod+W`) with grid, slanted carousel, and Wallhaven search
- Auto-hiding dock, app launcher (`Mod`), lockscreen, desktop widgets, screenshot/recorder (`Print` / `Mod+Shift+S`), EasyEffects EQ & lyrics, Google Drive backup (`rclone`), and 20 themes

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
