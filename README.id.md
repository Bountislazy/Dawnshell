# DawnShell `v0.2.1`

[English](README.md) | **Bahasa Indonesia**

Desktop shell Wayland berbasis Rust dengan GTK4, `gtk4-layer-shell`, dan Cairo untuk **Umbriel**.

## Screenshot

![Home](screenshoot/Home.png)
![Control Center](screenshoot/Control%20Center.png)
![Media Playing](screenshoot/Media%20Playing.png)
![Launcher](screenshoot/Launcher.png)
![Wallpaper Picker](screenshoot/Wallpaper.png)
![Settings](screenshoot/Settings.png)

## Fitur

- **Single Morphing Bar Popout Host & Sistem Animasi:** Seluruh popup bar (`Control Center`, `Wi-Fi`, `Baterai`, `Audio`, `Musik`, `Kalender`, `Profil`, `WARP`, `Cloud`) berbagi satu host layer-shell yang me-morph mulus antar menu dengan telinga concave Cairo dinamis, kurva Material 3 Expressive (spatial/effects), animasi VSync, serta efek radial ripple Cairo
- **Status Bar & Workspaces:** Mode bar Frame & transparan `macOS` (atas/bawah, kompak, auto-hide, toggle reserve space), kapsul workspace elastis dengan scroll roda mouse untuk pindah workspace, kapsul Now Playing native `gio::DBus` (UTF-8 penuh untuk Jepang/Korea/emoji), serta popup 3D Orbital yang dapat diatur terpusat dari Settings
- **Control Center Baru (Siap Skala 1.25×):** Menempel rata di pojok kanan bawah bar dengan tab segmented `Controls` / `Overview` / `Monitor`, kartu hero Wi-Fi (gambar/GIF), 8 quick toggle tegas dengan panah opsi berantai, 3 slider seragam (Volume, Microphone, Brightness), 5 tombol daya dengan pengaman tekan-tahan `HeatHold`, dan tab **Monitor** bergaya Task Manager (grafik area CPU + kartu Memori, Jaringan, Baterai, Uptime)
- **15 Widget Desktop Interaktif & Redactor:** Geser, resize bebas mengecil/membesar di semua sisi & sudut, putar (`15°`), atur urutan layer depan/belakang, ganti gaya, atau pasang **Preset Dashboard** 1-klik:
  - **Jam** (4 gaya), **System Hub** (CPU / RAM / Disk + suhu live), **Quick Tasks** (checklist interaktif), **Now Playing + Dual-Wave Visualizer**, **Focus Session** (timer Pomodoro), **Kalender Minggu & Agenda**, **Jaringan Live**, **Cuaca** (prakiraan 4 slot jam), **Synced Lyrics** (transparan teks saja atau kartu, jumlah baris 1–11 otomatis mengikuti tinggi widget, rata Kiri/Tengah/Kanan, dan pilihan **Kanji / Romaji / Keduanya** langsung dari cache **Aeri (`ytm-rs`)** maupun LRCLIB), **Baterai**, **Music Visualizer 5 Gaya** (FFT PipeWire 60/120 FPS), **Catatan**, **Profil**, **Uptime**, dan **Cloud**
- **OSD Menempel Tepi Layar:** Kartu vertikal menempel rata tepi kiri dengan telinga concave Cairo untuk Volume & Brightness (`% → batang cair anti-aliased → ikon`) serta kapsul horizontal flat-tonal untuk Lampu Keyboard, Mode Pesawat, dan Notifikasi
- **Popup Musik Horizontal & EQ:** Layout 2 kolom dengan piringan vinyl berputar, Equalizer 10-band EasyEffects dengan efek morph sapuan listrik, dan lirik tersinkronisasi (Aeri + LRCLIB)
- **Wallpaper Picker & Tema:** Wallpaper statis & video live (`Mod+W`, mode grid & slanted carousel, pencarian Wallhaven, framing cover/contain/fill, jeda otomatis saat tertutup), tema dinamis **Matugen** mengikuti wallpaper, beragam tema pilihan (`Nord`, `Slate Amber`, `Tokyo`, `Mocha`, terang/gelap), serta tipografi `Red Hat Display` / `Ubuntu` / `Spline Sans Mono`
- **Settings Modular:** Pencarian live (`Ctrl+F` / `/`), Display & Input (skala layar `80–150%`, natural scroll, tap-to-click), pengelola Widget Desktop, Dock (`Classic`, `Glossy`, `Pill`, `Glass`, `Minimal`), Bar, Launcher, Lockscreen, Capture, sinkronisasi Kitty/Fastfetch, Cloud Backup (`Google Drive`, `Nextcloud`, `Dropbox`), dan Zotero
- **Perlengkapan Desktop:** App Launcher (`Mod`), Workspace Overview (`Alt+Tab` / `Mod+O`), Workspace Strip, Clipboard (`Mod+V`), Cheatsheet (`Mod+/`), Lockscreen, Screenshot & Perekam Layar (`Print` / `Mod+Shift+S`) dengan Recording OSD mengambang, Boot Greeting, dan sudut layar rounded depth-black

## Instalasi (Arch / CachyOS / Void Linux)

DawnShell dilengkapi **installer menu interaktif** (`install.sh`) agar Anda bisa mengatur terminal, profil config Umbriel, preset widget desktop, tema ikon, greeter login (`greetd` + `cage` + **ReGreet** GUI bertema DawnShell, atau `tuigreet`), serta fitur opsional sebelum instalasi—sekaligus memenuhi seluruh kebutuhan shell secara otomatis: dependensi inti Wayland/GTK4/PipeWire, font lengkap + Nerd Symbols (`Red Hat Display`, `Ubuntu`, `Spline Sans Mono`, `JetBrainsMono Nerd`, `Nerd Fonts Symbols`, `Noto CJK & Emoji`), paket ikon & kursor lengkap (`YAMIS Monochrome`, `Papirus`, `Breeze`, `Adwaita` + `Legacy`, kursor `Adwaita`, logo SVG DawnShell), sesi login Wayland, aktivasi greeter otomatis, dan service sistem.

```bash
git clone https://github.com/Bountislazy/Dawnshell.git
cd Dawnshell
chmod +x install.sh
./install.sh            # Buka menu interaktif
./install.sh --check    # Cek kesiapan dependensi, font & ikon
./install.sh --full     # Instalasi otomatis profil Lengkap
./install.sh --minimal  # Instalasi otomatis profil Minimal
```

Setelah selesai, log out lalu pilih sesi **`Umbriel (DawnShell)`** di display manager. Pastikan `~/.local/bin` sudah ada di `$PATH`.

## Keybindings

| Tombol | Fungsi |
|---|---|
| `Mod` | App Launcher |
| `Mod + 1..9` | Pindah ke workspace `1..9` (otomatis buat jika belum ada) |
| `Mod + Shift + 1..9` | Pindahkan jendela aktif ke workspace `1..9` |
| `Mod + W` | Wallpaper Picker |
| `Alt + Tab` / `Mod + O` | Workspace Overview |
| `Mod + V` | Riwayat Clipboard |
| `Mod + /` | Cheatsheet Pintasan |
| `Print` / `Mod + Shift + S` | Screenshot & Perekam Layar |
| `XF86Audio*` / `XF86MonBrightness*` | OSD Volume & Kecerahan |

## Development

```bash
cargo run
cargo test
CARGO_BUILD_JOBS=2 cargo build --release
```

## Credits

- **Umbriel** oleh **Noctalia** — compositor Wayland yang digunakan shell ini
- **Caelestia** & **iNiR** — referensi animasi morph bar popout, kurva Material 3 Expressive, HeatHold, dan tampilan flat-tonal
- **Monolith** & **Serpantinum** — referensi layout, tema, slanted wallpaper picker, lockscreen, desktop widgets, dan pemutar musik
