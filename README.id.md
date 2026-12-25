# DawnShell

[English](README.md) | **Bahasa Indonesia**

Desktop shell Wayland berbasis Rust dengan GTK4, gtk4-layer-shell, dan Cairo untuk **Umbriel**.

## Screenshot

![Home](screenshoot/Home.png)
![Control Center](screenshoot/Control%20Center.png)
![Media Playing](screenshoot/Media%20Playing.png)
![Launcher](screenshoot/Launcher.png)
![Wallpaper Picker](screenshoot/Wallpaper.png)

## Fitur

- Status bar (mode frame dan transparan `macOS` dengan widget putih seragam, posisi atas/bawah) dengan animasi fluid spring saat hover/tekan
- Popup 3D Orbital untuk Audio, Jaringan, Kalender, dan Baterai (bisa diganti ke tampilan klasik) — matahari bercahaya di pusat, bintang-bintang berkelap-kelip, dan planet dengan skala kedalaman di orbit miring
- Control Center (tengah atau sidebar kanan, tile bisa digeser, pemutar musik, menu daya) yang menyesuaikan display scale agar tidak ada yang keluar layar di scale 110–150%. Di mode bar `macOS` ia menjadi kartu kaca mengambang ringkas di bawah bar (seragam dengan semua card popup dan workspace live); di mode Frame/full bar ia tetap panel full-height yang menyatu fluid ke bar tanpa menutupinya
- Sidebar overview kiri (`Alt+Tab`) dengan snapshot layar per workspace via `grim`
- Wallpaper picker statis & live (`Mod+W`) dengan mode grid, slanted carousel, pencarian Wallhaven, dan tema warna dinamis dari matugen
- Dock auto-hide dengan gaya yang bisa dipilih untuk semua tema: **Classic** (menempel), **Glossy** (mengambang berkilau), **Pill** (kapsul), **Glass**, dan **Minimal**
- Widget Cloudflare WARP (`1.1.1.1`) dengan kartu gaya baterai, mode WARP / WARP+DoH / DNS saja, dan connect sekali klik
- Popup musik dengan EQ EasyEffects 10-band — ganti preset membuat tiap band morph dengan sapuan listrik — dan lirik tersinkronisasi dari LRCLIB (judul dibersihkan otomatis, fallback lirik polos)
- Pengaturan Display & Input: natural scroll touchpad dan display scale (80–150%) yang diterapkan langsung lewat Umbriel
- Widget AI agent opsional (API Anthropic via `ANTHROPIC_API_KEY`, atau model Ollama lokal)
- App launcher (`Mod`), lockscreen, desktop widgets, screenshot/recorder (`Print` / `Mod+Shift+S`), backup Google Drive (`rclone`), dan 20 tema

- Widget backup cloud tiga platform — **Google Drive, Nextcloud, Dropbox** — login API key dengan validasi, info tutorial per platform, sinkronisasi manual
- Kartu profil di bar berisi spesifikasi laptop & user; sudut layar rounded depth-black seperti monitor rounded asli
- Notifikasi OSD screenshot/rekaman, dock yang tumbuh ke atas dari tepi layar, dan kartu popup kaca yang tetap terbaca di wallpaper matugen terang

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
