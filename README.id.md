# DawnShell

[English](README.md) | **Bahasa Indonesia**

Desktop shell Wayland berbasis Rust dengan GTK4, gtk4-layer-shell, dan Cairo untuk **Umbriel**.

## Screenshot

![Home](screenshoot/Home.png)
![Control Center](screenshoot/Control%20Center.png)
![Media Playing](screenshoot/Media%20Playing.png)

## Fitur

- Status bar (mode frame dan transparan `macOS`, posisi atas/bawah)
- Popup 3D Orbital untuk Audio, Kalender, dan Baterai (bisa diganti ke tampilan klasik)
- Control Center (tengah atau sidebar kanan, tile bisa digeser, pemutar musik, menu daya)
- Sidebar overview kiri (`Alt+Tab`) dengan snapshot layar per workspace via `grim`
- Wallpaper picker statis & live (`Mod+W`) dengan mode grid, slanted carousel, dan pencarian Wallhaven
- Dock auto-hide, app launcher (`Mod`), lockscreen, desktop widgets, screenshot/recorder (`Print` / `Mod+Shift+S`), EQ EasyEffects & lirik, backup Google Drive (`rclone`), dan 20 tema

## Instalasi (Arch / CachyOS)

```bash
git clone https://github.com/Bountislazy/Dawnshell.git
cd Dawnshell
chmod +x install.sh
./install.sh
```

Setelah selesai, log out lalu pilih sesi **`Umbriel (DawnShell)`** di display manager.

Pastikan `~/.local/bin` sudah ada di `$PATH`.

## Keybindings

| Tombol | Fungsi |
|---|---|
| `Mod` | App Launcher |
| `Mod + W` | Wallpaper Picker |
| `Alt + Tab` | Workspace Overview (tahan `Alt` + tekan `Tab` untuk pindah) |
| `Print` / `Mod + Shift + S` | Screenshot & Recorder |
| `XF86Audio*` / `XF86MonBrightness*` | OSD Volume & Kecerahan |

## Development

```bash
cargo run
cargo test
CARGO_BUILD_JOBS=2 cargo build --release
```

## Credits

- **Umbriel** oleh **Noctalia** — compositor Wayland yang digunakan shell ini
- **Monolith** — referensi ide untuk layout, animasi, dan control center
- **Serpantinum** — referensi ide untuk tema, slanted wallpaper picker, lockscreen, desktop widgets, dan pemutar musik
