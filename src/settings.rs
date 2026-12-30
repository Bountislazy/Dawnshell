use crate::motion::IrisOrigin;
use crate::theme::ThemeId;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// Preset animasi shell terpusat (`Settings > Animasi`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AnimationPreset {
    /// Spring physics + Circular Iris Reveal penuh (Hakuspace)
    #[default]
    Lengkap,
    /// Spring physics tanpa Iris Reveal dengan durasi dipangkas (lebih ringan CPU)
    Ringan,
    /// Semua animasi nonaktif, tampilan langsung final (reduced motion)
    Mati,
}

impl AnimationPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Lengkap => "Hidup",
            Self::Ringan => "Hidup",
            Self::Mati => "Mati",
        }
    }
}

/// Pilihan sumber ikon di DawnShell (Default bawaan aplikasi vs Custom YAMIS & folder lokal).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum IconMode {
    /// Ikon tema kustom (YAMIS monochrome + override `~/.config/dawnshell/icons/`)
    #[default]
    Custom,
    /// Ikon asli bawaan masing-masing aplikasi (`Adwaita` + `hicolor` penuh warna)
    AppDefault,
}

impl IconMode {
    pub const ALL: [Self; 2] = [Self::AppDefault, Self::Custom];

    pub fn label(self) -> &'static str {
        match self {
            Self::AppDefault => "Default Aplikasi",
            Self::Custom => "Custom (YAMIS)",
        }
    }
}

/// Satu aplikasi yang di-pin di dock (persisten di `settings.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedApp {
    pub name: String,
    pub bin: String,
    pub app_id: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default = "default_glyph")]
    pub fallback_glyph: String,
}

fn default_glyph() -> String {
    "󰣆".to_string()
}

/// Posisi bar di tepi layar (otomatis membalik sudut rounded keluar bar & arah popup).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BarEdge {
    #[default]
    Top,
    Bottom,
}

impl BarEdge {
    pub const ALL: [Self; 2] = [Self::Top, Self::Bottom];

    pub fn label(self) -> &'static str {
        match self {
            Self::Top => "Atas",
            Self::Bottom => "Bawah",
        }
    }
}

/// Gaya tampilan status bar: hanya Full Bar dan macOS (mode lain
/// dihapus demi stabilitas; nilai lama island/pill dibaca sebagai Full Bar).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BarStyle {
    /// Full Bar: frame solid dengan border & sudut rounded keluar;
    /// kartu popup bar menempel (pengecualian attach).
    #[default]
    #[serde(alias = "island", alias = "pill")]
    Frame,
    /// macOS: tanpa background bar, popup mengambang.
    Transparent,
}

impl BarStyle {
    #[allow(dead_code)]
    pub const ALL: [Self; 2] = [Self::Frame, Self::Transparent];

    pub fn label(self) -> &'static str {
        match self {
            Self::Frame => "Full Bar",
            Self::Transparent => "macOS",
        }
    }

    pub fn is_detached(self) -> bool {
        !matches!(self, Self::Frame)
    }
}

/// Profil filter layar untuk Mode Baca (kenyamanan mata jangka panjang).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReadingPreset {
    /// Kertas hangat matte (~3300K, puncak putih lembut 86% + lift bayangan halus)
    #[default]
    WarmPaper,
    /// Sepia klasik lebih dalam (~2750K, puncak putih 82% untuk baca malam)
    Sepia,
    /// Redup lembut (~4300K, puncak putih 75% untuk fokus tanpa terlalu kuning)
    SoftFocus,
}

impl ReadingPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::WarmPaper => "Kertas Hangat",
            Self::Sepia => "Sepia Klasik",
            Self::SoftFocus => "Redup Lembut",
        }
    }
}

/// Gaya tampilan App Launcher (4 varian kurasi).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LauncherStyle {
    /// V1 — Fullscreen Spotlight: grid ikon mengambang langsung di atas wallpaper blur + search pill & kapsul power
    #[default]
    Spotlight,
    /// V2 — Split Sidebar & Pinned: sidebar kategori & power di kiri, Pinned + pustaka grid di kanan
    Sidebar,
    /// V3 — Command Palette: daftar aplikasi vertikal & shortcut di kiri, pratinjau + kontrol sesi di kanan
    Palette,
    /// V4 — Bento Grid: 2 kartu hero besar + pustaka grid di kiri, kolom kartu Logout/Restart/Power di kanan
    Bento,
}

impl LauncherStyle {
    pub const ALL: [Self; 4] = [Self::Spotlight, Self::Sidebar, Self::Palette, Self::Bento];

    pub fn label(self) -> &'static str {
        match self {
            Self::Spotlight => "Fullscreen Spotlight",
            Self::Sidebar => "Split Sidebar & Pinned",
            Self::Palette => "Command Palette",
            Self::Bento => "Bento Grid",
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::Spotlight => "V1",
            Self::Sidebar => "V2",
            Self::Palette => "V3",
            Self::Bento => "V4",
        }
    }

    pub fn desc(self) -> &'static str {
        match self {
            Self::Spotlight => "Grid ikon mengambang di atas blur, search pill atas & kapsul power bawah",
            Self::Sidebar => "Kategori & power bertumpuk di kiri, aplikasi Pinned & pustaka grid di kanan",
            Self::Palette => "Daftar vertikal + shortcut keyboard di kiri, kartu pratinjau & sesi di kanan",
            Self::Bento => "Grid asimetris 2 kartu utama besar & kolom kanan penuh untuk kontrol daya",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Spotlight => "view-grid-symbolic",
            Self::Sidebar => "sidebar-show-symbolic",
            Self::Palette => "view-list-symbolic",
            Self::Bento => "applications-utilities-symbolic",
        }
    }
}

/// Gaya tampilan Dock (berlaku untuk semua tema warna).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DockStyle {
    /// Menempel tepi bawah dengan telinga concave (bawaan).
    #[default]
    Classic,
    /// Mengambang glossy ala macOS lama: gradien kilap + pantulan.
    Glossy,
    /// Kapsul pill penuh mengambang.
    Pill,
    /// Kaca transparan terang dengan garis tepi halus.
    Glass,
    /// Tanpa latar, ikon saja.
    Minimal,
}

impl DockStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::Classic => "Klasik",
            Self::Glossy => "Glossy",
            Self::Pill => "Pill",
            Self::Glass => "Glass",
            Self::Minimal => "Minimal",
        }
    }

    pub fn css_class(self) -> &'static str {
        match self {
            Self::Classic => "dock-style-classic",
            Self::Glossy => "dock-style-glossy",
            Self::Pill => "dock-style-pill",
            Self::Glass => "dock-style-glass",
            Self::Minimal => "dock-style-minimal",
        }
    }
}

/// Gaya tampilan album art di Control Center.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MediaArtStyle {
    /// Gambar album penuh (cover-crop persegi rounded tanpa garis hitam)
    #[default]
    Full,
    /// Gambar album bulat yang berputar mulus saat musik diputar
    RoundedSpin,
}

/// Gaya layout Control Center (kartu di tengah layar vs sidebar penuh atas-bawah).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ControlCenterStyle {
    /// Kartu mengambang di tengah layar (default)
    #[default]
    Center,
    /// Panel samping penuh atas ke bawah menempel di sisi kanan bar
    Sidebar,
}

#[allow(dead_code)]
impl ControlCenterStyle {
    pub const ALL: [Self; 2] = [Self::Center, Self::Sidebar];

    pub fn label(self) -> &'static str {
        match self {
            Self::Center => "Tengah",
            Self::Sidebar => "Sidebar (Kanan)",
        }
    }
}

#[allow(dead_code)]
impl MediaArtStyle {
    pub const ALL: [Self; 2] = [Self::Full, Self::RoundedSpin];

    pub fn label(self) -> &'static str {
        match self {
            Self::Full => "Penuh",
            Self::RoundedSpin => "Bulat Berputar",
        }
    }
}

/// Mode skrip tampilan lirik tersinkron (Kanji/Asli, Romaji dari Aeri, atau keduanya).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LyricsScript {
    #[default]
    Original,
    Romaji,
    Both,
}

impl LyricsScript {
    pub const ALL: [Self; 3] = [Self::Original, Self::Romaji, Self::Both];

    pub fn label(self) -> &'static str {
        match self {
            Self::Original => "Kanji / Asli",
            Self::Romaji => "Romaji",
            Self::Both => "Keduanya",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Original => "Kanji",
            Self::Romaji => "Romaji",
            Self::Both => "Kanji+Rom",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Original => Self::Romaji,
            Self::Romaji => Self::Both,
            Self::Both => Self::Original,
        }
    }
}

/// Perataan horizontal teks pada widget Lirik desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LyricsAlign {
    Left,
    #[default]
    Center,
    Right,
}

impl LyricsAlign {
    pub const ALL: [Self; 3] = [Self::Left, Self::Center, Self::Right];

    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Kiri",
            Self::Center => "Tengah",
            Self::Right => "Kanan",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Left => "format-justify-left-symbolic",
            Self::Center => "format-justify-center-symbolic",
            Self::Right => "format-justify-right-symbolic",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Left => Self::Center,
            Self::Center => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

/// Pilihan layout pemilih wallpaper (Mod+W).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WallpaperLayout {
    /// Grid kartu standar
    #[default]
    Grid,
    /// Carousel miring (skewed strips) ala Serpantinum
    Slanted,
}

impl WallpaperLayout {
    pub const ALL: [Self; 2] = [Self::Grid, Self::Slanted];

    pub fn label(self) -> &'static str {
        match self {
            Self::Grid => "Grid",
            Self::Slanted => "Carousel Miring",
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_wallpaper_fit() -> String {
    "cover".to_string()
}

fn default_dock_icon_size() -> i32 {
    24
}

fn default_dock_scale() -> f32 {
    1.0
}

fn default_launcher_cols() -> usize {
    7
}

fn default_anim_speed() -> f32 {
    1.0
}

fn default_kitty_font_family() -> String {
    "JetBrainsMono Nerd Font".to_string()
}

fn default_kitty_font_size() -> f32 {
    12.0
}

fn default_kitty_opacity() -> f32 {
    0.90
}

fn default_kitty_padding() -> i32 {
    12
}

fn default_kitty_cursor_shape() -> String {
    "beam".to_string()
}

fn default_fastfetch_style() -> String {
    "minimal".to_string()
}

fn default_lock_dim_opacity() -> f32 {
    0.42
}

fn default_cc_width_pct() -> f32 {
    27.0
}

fn default_citation_style() -> String {
    "APA".to_string()
}

fn default_dim_battery_secs() -> u32 {
    180
}

fn default_sleep_battery_secs() -> u32 {
    600
}

fn default_dim_charging_secs() -> u32 {
    300
}

fn default_sleep_charging_secs() -> u32 {
    1200
}

fn default_dim_percent() -> u8 {
    15
}

fn default_night_light_temp() -> u32 {
    3800
}

fn default_night_light_start_hour() -> u8 {
    19
}

fn default_night_light_end_hour() -> u8 {
    6
}

/// Konfigurasi modular DawnShell, tersimpan di `~/.config/dawnshell/settings.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // Tampilan & Ikon
    pub theme: ThemeId,
    pub icon_mode: IconMode,

    // Profil Pengguna (Control Center, Dynamic Island, Fullbar, & Lockscreen ~/.face)
    pub profile_name: Option<String>,
    pub profile_avatar: Option<String>,
    // Background gambar kustom (PNG/JPG/WebP) untuk kartu Wi-Fi besar di Control Center
    pub wifi_card_bg: Option<String>,
    // Gaya album art di Control Center (Full cover vs Rounded berputar)
    #[serde(default)]
    pub media_art_style: MediaArtStyle,
    // Gaya layout Control Center (Tengah vs Sidebar penuh kanan)
    #[serde(default)]
    pub cc_style: ControlCenterStyle,
    // Settings menempel di bawah (attach, menggantikan dock saat terbuka)
    // dengan kartu + animasi seperti widget jam; false = kartu tengah.
    #[serde(default)]
    pub settings_attach_bottom: bool,
    // Urutan custom tile cepat di Control Center (edit mode)
    #[serde(default)]
    pub cc_tile_order: Option<Vec<String>>,

    // Mode tampilan Orbital View untuk Audio, Kalender, Baterai, Wi-Fi, & Bluetooth (default: aktif)
    #[serde(default = "default_true")]
    pub orbital_audio: bool,
    #[serde(default = "default_true")]
    pub orbital_calendar: bool,
    #[serde(default = "default_true")]
    pub orbital_battery: bool,
    #[serde(default = "default_true")]
    pub orbital_wifi: bool,
    #[serde(default = "default_true")]
    pub orbital_bluetooth: bool,
    // Widget WARP & Cloud: off = tombol hilang + fungsi nonaktif total
    #[serde(default = "default_true")]
    pub warp_enabled: bool,
    #[serde(default = "default_true")]
    pub cloud_enabled: bool,

    // Bar & Jam
    pub bar_position: BarEdge,
    #[serde(default)]
    pub bar_style: BarStyle,
    #[serde(default = "default_true")]
    pub bar_show_layout: bool,
    #[serde(default = "default_true")]
    pub bar_show_capture: bool,
    #[serde(default)]
    pub bar_compact: bool,
    #[serde(default)]
    pub bar_auto_hide: bool,
    #[serde(default = "default_true")]
    pub bar_reserve_space: bool,
    #[serde(default = "default_true")]
    pub clock_24h: bool,
    #[serde(default)]
    pub clock_show_seconds: bool,
    #[serde(default = "default_true")]
    pub clock_show_date: bool,
    #[serde(default = "default_true")]
    pub clock_bar_analog: bool,
    #[serde(default = "default_true")]
    pub clock_animations: bool,
    #[serde(default = "default_true")]
    pub overview_custom: bool,

    // Dock & Pinned Apps
    #[serde(default = "default_true")]
    pub dock_auto_hide: bool,
    #[serde(default = "default_true")]
    pub dock_visible: bool,
    #[serde(default = "default_true")]
    pub dock_show_running: bool,
    #[serde(default = "default_dock_icon_size")]
    pub dock_icon_size: i32,
    #[serde(default)]
    pub dock_style: DockStyle,
    /// Skala keseluruhan dock (0.6-1.0) untuk mengecilkan dock.
    #[serde(default = "default_dock_scale")]
    pub dock_scale: f32,
    pub pinned_apps: Option<Vec<PinnedApp>>,

    // App Launcher
    #[serde(default)]
    pub launcher_style: LauncherStyle,
    #[serde(default = "default_launcher_cols")]
    pub launcher_cols: usize,
    #[serde(default = "default_true")]
    pub launcher_blur_backdrop: bool,
    #[serde(default = "default_true")]
    pub launcher_close_on_launch: bool,

    // Wallpaper
    pub wallpaper: Option<String>,
    pub wallpaper_dir: Option<String>,
    #[serde(default)]
    pub wallpaper_layout: WallpaperLayout,
    /// Framing wallpaper: "cover" (default), "contain", atau "fill".
    #[serde(default = "default_wallpaper_fit")]
    pub wallpaper_fit: String,
    /// Jeda wallpaper live saat desktop tertutup window maximized/fullscreen.
    #[serde(default = "default_true")]
    pub live_wallpaper_pause_covered: bool,
    pub wallhaven_api_key: Option<String>,

    // Capture (Screenshot & Rekam Layar)
    #[serde(default = "default_true")]
    pub capture_auto_copy: bool,
    #[serde(default = "default_true")]
    pub capture_show_review: bool,
    #[serde(default = "default_true")]
    pub capture_default_audio_internal: bool,
    #[serde(default)]
    pub capture_default_audio_mic: bool,
    #[serde(default)]
    pub capture_screenshots_dir: Option<String>,
    #[serde(default)]
    pub capture_recordings_dir: Option<String>,

    // Animasi / Motion
    #[serde(default = "default_true")]
    pub animations: bool,
    #[serde(default)]
    pub anim_preset: AnimationPreset,
    #[serde(default = "default_anim_speed")]
    pub anim_slowdown: f32,
    #[serde(default)]
    pub iris_origin: IrisOrigin,
    #[serde(default = "default_anim_speed")]
    pub anim_speed: f32,

    // Terminal Kitty & Fastfetch
    #[serde(default = "default_true")]
    pub kitty_sync_theme: bool,
    #[serde(default = "default_kitty_font_family")]
    pub kitty_font_family: String,
    #[serde(default = "default_kitty_font_size")]
    pub kitty_font_size: f32,
    #[serde(default = "default_kitty_opacity")]
    pub kitty_opacity: f32,
    #[serde(default = "default_kitty_padding")]
    pub kitty_padding: i32,
    #[serde(default = "default_kitty_cursor_shape")]
    pub kitty_cursor_shape: String,
    #[serde(default = "default_true")]
    pub fastfetch_enabled: bool,
    #[serde(default = "default_fastfetch_style")]
    pub fastfetch_style: String,
    #[serde(default = "default_true")]
    pub fastfetch_show_logo: bool,

    // Lockscreen & Redactor Kustomisasi
    #[serde(default)]
    pub lock_show_seconds: bool,
    #[serde(default = "default_true")]
    pub lock_show_date: bool,
    #[serde(default = "default_true")]
    pub lock_show_battery: bool,
    #[serde(default = "default_true")]
    pub lock_show_avatar: bool,
    #[serde(default = "default_true")]
    pub lock_show_power: bool,
    #[serde(default = "default_anim_speed")]
    pub lock_clock_scale: f32,
    #[serde(default = "default_lock_dim_opacity")]
    pub lock_dim_opacity: f32,

    // Zotero, skala font shell & Control Center fleksibel
    #[serde(default = "default_true")]
    pub zotero_show_in_bar: bool,
    #[serde(default = "default_citation_style")]
    pub zotero_citation_style: String,
    #[serde(default = "default_anim_speed")]
    pub font_scale: f32,
    #[serde(default = "default_cc_width_pct")]
    pub cc_width_pct: f32,
    #[serde(default = "default_anim_speed")]
    pub cc_item_scale: f32,
    #[serde(default)]
    pub lyrics_script: LyricsScript,
    #[serde(default)]
    pub lyrics_align: LyricsAlign,

    // Manajemen Layar & Daya (Dim Screen & Sleep terpisah untuk Baterai vs Charging)
    /// Batas waktu idle (detik) sebelum layar diredupkan saat menggunakan baterai (0 = Tidak Pernah).
    #[serde(default = "default_dim_battery_secs")]
    pub screen_dim_battery_secs: u32,
    /// Batas waktu idle (detik) sebelum sleep/suspend saat menggunakan baterai (0 = Tidak Pernah).
    #[serde(default = "default_sleep_battery_secs")]
    pub screen_sleep_battery_secs: u32,
    /// Batas waktu idle (detik) sebelum layar diredupkan saat mengisi daya / AC (0 = Tidak Pernah).
    #[serde(default = "default_dim_charging_secs")]
    pub screen_dim_charging_secs: u32,
    /// Batas waktu idle (detik) sebelum sleep/suspend saat mengisi daya / AC (0 = Tidak Pernah).
    #[serde(default = "default_sleep_charging_secs")]
    pub screen_sleep_charging_secs: u32,
    /// Jika aktif, layar tetap menyala terus saat sedang mengisi daya (abaikan timer dim & sleep charging).
    #[serde(default)]
    pub keep_awake_on_charging: bool,
    /// Target kecerahan (%) saat layar diredupkan (5..=50%).
    #[serde(default = "default_dim_percent")]
    pub screen_dim_percent: u8,

    // Night Light & Mode Baca (hardware Wayland gamma LUT `zwlr_gamma_control_manager_v1`)
    #[serde(default)]
    pub night_light_enabled: bool,
    /// Suhu warna Night Light dalam Kelvin (2200K..=6500K, default 3800K).
    #[serde(default = "default_night_light_temp")]
    pub night_light_temp: u32,
    /// Aktifkan Night Light otomatis sesuai jam malam.
    #[serde(default)]
    pub night_light_schedule: bool,
    #[serde(default = "default_night_light_start_hour")]
    pub night_light_start_hour: u8,
    #[serde(default = "default_night_light_end_hour")]
    pub night_light_end_hour: u8,
    /// Mode Baca: filter kertas hangat / sepia / redup lembut ramah mata.
    #[serde(default)]
    pub reading_mode_enabled: bool,
    #[serde(default)]
    pub reading_mode_preset: ReadingPreset,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeId::Nord,
            icon_mode: IconMode::Custom,
            profile_name: None,
            profile_avatar: None,
            wifi_card_bg: None,
            media_art_style: MediaArtStyle::Full,
            cc_style: ControlCenterStyle::Center,
            settings_attach_bottom: false,
            cc_tile_order: None,
            orbital_audio: true,
            orbital_calendar: true,
            orbital_battery: true,
            orbital_wifi: true,
            orbital_bluetooth: true,
            warp_enabled: true,
            cloud_enabled: true,
            bar_position: BarEdge::Top,
            bar_style: BarStyle::Frame,
            bar_show_layout: true,
            bar_show_capture: true,
            bar_compact: false,
            bar_auto_hide: false,
            bar_reserve_space: true,
            clock_24h: true,
            clock_show_seconds: false,
            clock_show_date: true,
            clock_bar_analog: true,
            clock_animations: true,
            overview_custom: true,
            dock_auto_hide: true,
            dock_visible: true,
            dock_show_running: true,
            dock_icon_size: 24,
            dock_style: DockStyle::Classic,
            dock_scale: 1.0,
            pinned_apps: None,
            launcher_style: LauncherStyle::Spotlight,
            launcher_cols: 7,
            launcher_blur_backdrop: true,
            launcher_close_on_launch: true,
            wallpaper: None,
            wallpaper_dir: None,
            wallpaper_layout: WallpaperLayout::Grid,
            wallpaper_fit: default_wallpaper_fit(),
            live_wallpaper_pause_covered: true,
            wallhaven_api_key: None,
            capture_auto_copy: true,
            capture_show_review: true,
            capture_default_audio_internal: true,
            capture_default_audio_mic: false,
            capture_screenshots_dir: None,
            capture_recordings_dir: None,
            animations: true,
            anim_preset: AnimationPreset::Lengkap,
            anim_slowdown: 1.0,
            iris_origin: IrisOrigin::TopRight,
            anim_speed: 1.0,
            kitty_sync_theme: true,
            kitty_font_family: default_kitty_font_family(),
            kitty_font_size: 12.0,
            kitty_opacity: 0.90,
            kitty_padding: 12,
            kitty_cursor_shape: default_kitty_cursor_shape(),
            fastfetch_enabled: true,
            fastfetch_style: default_fastfetch_style(),
            fastfetch_show_logo: true,
            lock_show_seconds: false,
            lock_show_date: true,
            lock_show_battery: true,
            lock_show_avatar: true,
            lock_show_power: true,
            lock_clock_scale: 1.0,
            lock_dim_opacity: default_lock_dim_opacity(),
            zotero_show_in_bar: true,
            zotero_citation_style: default_citation_style(),
            font_scale: 1.0,
            cc_width_pct: default_cc_width_pct(),
            cc_item_scale: 1.0,
            lyrics_script: LyricsScript::Original,
            lyrics_align: LyricsAlign::Center,
            screen_dim_battery_secs: default_dim_battery_secs(),
            screen_sleep_battery_secs: default_sleep_battery_secs(),
            screen_dim_charging_secs: default_dim_charging_secs(),
            screen_sleep_charging_secs: default_sleep_charging_secs(),
            keep_awake_on_charging: false,
            screen_dim_percent: default_dim_percent(),
            night_light_enabled: false,
            night_light_temp: default_night_light_temp(),
            night_light_schedule: false,
            night_light_start_hour: default_night_light_start_hour(),
            night_light_end_hour: default_night_light_end_hour(),
            reading_mode_enabled: false,
            reading_mode_preset: ReadingPreset::WarmPaper,
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        let Some(path) = config_path() else {
            return Self::default();
        };
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        let has_preset = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| v.get("anim_preset").cloned())
            .is_some();
        let mut s: Self = serde_json::from_str(&text).unwrap_or_default();
        if !has_preset && !s.animations {
            s.anim_preset = AnimationPreset::Mati;
        }
        s.sanitize();
        s
    }

    pub fn sanitize(&mut self) {
        self.animations = self.anim_preset != AnimationPreset::Mati;
        self.anim_slowdown = self.anim_slowdown.clamp(1.0, 1.7);
        self.anim_speed = self.anim_speed.clamp(0.25, 3.0);
        self.dock_icon_size = self.dock_icon_size.clamp(16, 40);
        self.dock_scale = self.dock_scale.clamp(0.6, 1.0);
        self.launcher_cols = self.launcher_cols.clamp(4, 9);
        self.kitty_font_size = self.kitty_font_size.clamp(8.0, 24.0);
        self.kitty_opacity = self.kitty_opacity.clamp(0.4, 1.0);
        self.lock_clock_scale = self.lock_clock_scale.clamp(0.7, 1.4);
        self.lock_dim_opacity = self.lock_dim_opacity.clamp(0.15, 0.80);
        self.kitty_padding = self.kitty_padding.clamp(0, 36);
        self.screen_dim_battery_secs = self.screen_dim_battery_secs.min(14_400);
        self.screen_sleep_battery_secs = self.screen_sleep_battery_secs.min(14_400);
        self.screen_dim_charging_secs = self.screen_dim_charging_secs.min(14_400);
        self.screen_sleep_charging_secs = self.screen_sleep_charging_secs.min(14_400);
        self.screen_dim_percent = self.screen_dim_percent.clamp(5, 50);
        self.night_light_temp = self.night_light_temp.clamp(2200, 6500);
        self.night_light_start_hour = self.night_light_start_hour.min(23);
        self.night_light_end_hour = self.night_light_end_hour.min(23);
        if self.kitty_font_family.trim().is_empty() {
            self.kitty_font_family = default_kitty_font_family();
        }
    }

    pub fn config_file_path() -> Option<PathBuf> {
        config_path()
    }

    pub fn avatar_file_path() -> Option<PathBuf> {
        Some(config_path()?.parent()?.join("avatar.png"))
    }

    pub fn display_name(&self) -> String {
        if let Some(name) = self.profile_name.as_deref().map(str::trim) {
            if !name.is_empty() {
                return name.to_string();
            }
        }
        std::env::var("USER")
            .ok()
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| "User".to_string())
    }

    pub fn save(&self) {
        let Some(path) = config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }
}

fn config_path() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return Some(PathBuf::from(xdg).join("dawnshell/settings.json"));
        }
    }
    let home = std::env::var("HOME").ok()?;
    Some(PathBuf::from(home).join(".config/dawnshell/settings.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip_json() {
        let s = Settings {
            theme: ThemeId::NordLight,
            icon_mode: IconMode::AppDefault,
            profile_name: Some("Bagus".to_string()),
            profile_avatar: Some("/home/bagus/.config/dawnshell/avatar.png".to_string()),
            wifi_card_bg: Some("/home/bagus/Pictures/wifi.png".to_string()),
            media_art_style: MediaArtStyle::RoundedSpin,
            cc_style: ControlCenterStyle::Sidebar,
            settings_attach_bottom: true,
            cc_tile_order: Some(vec!["night".to_string(), "theme".to_string()]),
            orbital_audio: true,
            orbital_calendar: true,
            orbital_battery: true,
            orbital_wifi: true,
            orbital_bluetooth: true,
            warp_enabled: true,
            cloud_enabled: true,
            bar_position: BarEdge::Bottom,
            bar_style: BarStyle::Transparent,
            bar_show_layout: false,
            bar_show_capture: true,
            bar_compact: true,
            bar_auto_hide: true,
            bar_reserve_space: false,
            clock_24h: false,
            clock_show_seconds: true,
            clock_show_date: false,
            clock_bar_analog: false,
            clock_animations: false,
            overview_custom: false,
            dock_auto_hide: false,
            dock_visible: true,
            dock_show_running: false,
            dock_icon_size: 28,
            dock_style: DockStyle::Glossy,
            dock_scale: 0.8,
            launcher_style: LauncherStyle::Palette,
            launcher_cols: 6,
            launcher_blur_backdrop: false,
            launcher_close_on_launch: false,
            animations: true,
            anim_preset: AnimationPreset::Ringan,
            anim_slowdown: 1.35,
            iris_origin: IrisOrigin::Center,
            anim_speed: 1.5,
            kitty_sync_theme: true,
            kitty_font_family: "FantasqueSansM Nerd Font".to_string(),
            kitty_font_size: 13.0,
            kitty_opacity: 0.85,
            kitty_padding: 14,
            kitty_cursor_shape: "block".to_string(),
            fastfetch_enabled: true,
            fastfetch_style: "detailed".to_string(),
            fastfetch_show_logo: false,
            lock_show_seconds: true,
            lock_show_date: true,
            lock_show_battery: false,
            lock_show_avatar: true,
            lock_show_power: false,
            lock_clock_scale: 1.15,
            lock_dim_opacity: 0.55,
            zotero_show_in_bar: false,
            zotero_citation_style: "Chicago".to_string(),
            font_scale: 1.1,
            cc_width_pct: 30.0,
            cc_item_scale: 1.15,
            lyrics_script: LyricsScript::Both,
            lyrics_align: LyricsAlign::Left,
            screen_dim_battery_secs: 120,
            screen_sleep_battery_secs: 300,
            screen_dim_charging_secs: 600,
            screen_sleep_charging_secs: 1800,
            keep_awake_on_charging: true,
            screen_dim_percent: 20,
            night_light_enabled: true,
            night_light_temp: 3400,
            night_light_schedule: true,
            night_light_start_hour: 20,
            night_light_end_hour: 7,
            reading_mode_enabled: true,
            reading_mode_preset: ReadingPreset::Sepia,
            wallpaper: Some("/home/bagus/Pictures/nord.png".to_string()),
            wallpaper_dir: Some("/home/bagus/Pictures/Wallpapers".to_string()),
            wallpaper_layout: WallpaperLayout::Slanted,
            wallpaper_fit: "contain".to_string(),
            live_wallpaper_pause_covered: false,
            wallhaven_api_key: None,
            capture_auto_copy: false,
            capture_show_review: true,
            capture_default_audio_internal: false,
            capture_default_audio_mic: true,
            capture_screenshots_dir: Some("/home/bagus/Pictures/Shots".to_string()),
            capture_recordings_dir: Some("/home/bagus/Videos/Recs".to_string()),
            pinned_apps: Some(vec![PinnedApp {
                name: "Kitty".to_string(),
                bin: "kitty".to_string(),
                app_id: "kitty".to_string(),
                icon: Some("kitty".to_string()),
                fallback_glyph: "󰄛".to_string(),
            }]),
        };
        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
    }
}
