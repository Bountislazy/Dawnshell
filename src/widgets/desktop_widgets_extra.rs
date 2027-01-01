use crate::motion;
use crate::settings::{LyricsAlign, LyricsScript, Settings};
use crate::theme;
use crate::widgets::desktop_widgets::{LiveBinding, WidgetStore};
use crate::widgets::music_popup::{
    fetch_best_lyrics, fetch_mpris_track, fmt_us, format_lyric_for_script, LyricLine, TrackInfo,
};
use crate::widgets::visualizer::{read_spectrum_snapshot, AudioLease};
use gtk::cairo;
use gtk::gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use gtk::{
    glib, Align, Box, Button, DrawingArea, Entry, Grid, Image, Justification, Label, Orientation,
    Overflow, PolicyType, ProgressBar, ScrolledWindow,
};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc, Mutex, OnceLock,
};
use std::thread;
use std::time::{Duration, Instant};

// ============================================================================
// 1. Async Shared Feeds (0 UI-thread blocking, 0 background thread saat idle)
// ============================================================================

#[derive(Clone, Default)]
struct MediaSnapshot {
    track: TrackInfo,
    art_path: Option<PathBuf>,
    lyrics: Arc<Vec<LyricLine>>,
    lyrics_key: String,
    sampled_at: Option<Instant>,
}

struct SharedMedia {
    snap: Mutex<MediaSnapshot>,
    clients: AtomicUsize,
    running: AtomicBool,
}

fn shared_media() -> &'static Arc<SharedMedia> {
    static INST: OnceLock<Arc<SharedMedia>> = OnceLock::new();
    INST.get_or_init(|| {
        Arc::new(SharedMedia {
            snap: Mutex::new(MediaSnapshot::default()),
            clients: AtomicUsize::new(0),
            running: AtomicBool::new(false),
        })
    })
}

struct MediaLease;

impl MediaLease {
    fn acquire() -> Self {
        let m = shared_media();
        m.clients.fetch_add(1, Ordering::SeqCst);
        if !m.running.swap(true, Ordering::SeqCst) {
            let m_bg = m.clone();
            thread::spawn(move || media_poll_loop(m_bg));
        }
        Self
    }
}

impl Drop for MediaLease {
    fn drop(&mut self) {
        shared_media().clients.fetch_sub(1, Ordering::SeqCst);
    }
}

fn media_poll_loop(shared: Arc<SharedMedia>) {
    let mut last_art_url: Option<String> = None;
    let mut cached_art_path: Option<PathBuf> = None;
    let mut last_lyrics_key = String::new();
    let mut cached_lyrics: Arc<Vec<LyricLine>> = Arc::new(Vec::new());

    while shared.clients.load(Ordering::SeqCst) > 0 {
        let track = fetch_mpris_track();
        let sampled_at = Instant::now();

        // Muat album art (file:// atau http/https via cache curl) di thread latar
        if track.art_url != last_art_url {
            last_art_url = track.art_url.clone();
            cached_art_path = track.art_url.as_deref().and_then(resolve_art_file);
        }

        // Ambil lirik tersinkron LRCLIB hanya saat lagu berubah
        let lkey = if !track.title.is_empty() {
            format!("{}|{}", track.artist, track.title)
        } else {
            String::new()
        };
        if lkey != last_lyrics_key {
            last_lyrics_key = lkey.clone();
            cached_lyrics = if lkey.is_empty() {
                Arc::new(Vec::new())
            } else {
                Arc::new(fetch_best_lyrics(
                    &track.artist,
                    &track.title,
                    track.length_us,
                ))
            };
        }

        if let Ok(mut guard) = shared.snap.lock() {
            guard.track = track;
            guard.art_path = cached_art_path.clone();
            guard.lyrics = Arc::clone(&cached_lyrics);
            guard.lyrics_key = lkey;
            guard.sampled_at = Some(sampled_at);
        }

        for _ in 0..12 {
            if shared.clients.load(Ordering::SeqCst) == 0 {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    shared.running.store(false, Ordering::SeqCst);
}

fn resolve_art_file(url: &str) -> Option<PathBuf> {
    if let Some(rest) = url.strip_prefix("file://") {
        let decoded = rest.replace("%20", " ");
        let p = PathBuf::from(decoded);
        return p.is_file().then_some(p);
    }
    if url.starts_with("http://") || url.starts_with("https://") {
        let cache_dir = cache_dir()?.join("art");
        let _ = fs::create_dir_all(&cache_dir);
        let mut h: u64 = 14695981039346656037;
        for b in url.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(1099511628211);
        }
        let target = cache_dir.join(format!("{h:016x}.img"));
        if target.is_file() {
            return Some(target);
        }
        let ok = Command::new("curl")
            .args(["-sL", "--max-time", "5", "-o"])
            .arg(&target)
            .arg(url)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if ok && target.is_file() {
            return Some(target);
        }
    }
    None
}

fn mpris_play_pause(bus: &str) {
    let b = bus.to_string();
    thread::spawn(move || {
        let _ = Command::new("busctl")
            .args([
                "--user",
                "call",
                &b,
                "/org/mpris/MediaPlayer2",
                "org.mpris.MediaPlayer2.Player",
                "PlayPause",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    });
}

// --- Shared Weather Feed (cache disk + refresh 15 menit, 0 blokir UI) ---

#[derive(Debug, Clone, Serialize, Deserialize)]
struct HourlySlot {
    time: String,
    temp_c: String,
    icon: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WeatherData {
    city: String,
    condition: String,
    humidity: String,
    temp_c: String,
    icon: String,
    hourly: Vec<HourlySlot>,
}

impl Default for WeatherData {
    fn default() -> Self {
        Self {
            city: "Memuat cuaca...".to_string(),
            condition: "Menghubungkan".to_string(),
            humidity: "--".to_string(),
            temp_c: "--°C".to_string(),
            icon: "weather-few-clouds-symbolic".to_string(),
            hourly: vec![
                HourlySlot {
                    time: "+3j".into(),
                    temp_c: "--°".into(),
                    icon: "weather-few-clouds-symbolic".into(),
                },
                HourlySlot {
                    time: "+6j".into(),
                    temp_c: "--°".into(),
                    icon: "weather-few-clouds-symbolic".into(),
                },
                HourlySlot {
                    time: "+9j".into(),
                    temp_c: "--°".into(),
                    icon: "weather-clear-night-symbolic".into(),
                },
                HourlySlot {
                    time: "+12j".into(),
                    temp_c: "--°".into(),
                    icon: "weather-clear-symbolic".into(),
                },
            ],
        }
    }
}

struct SharedWeather {
    data: Mutex<WeatherData>,
    clients: AtomicUsize,
    running: AtomicBool,
}

fn shared_weather() -> &'static Arc<SharedWeather> {
    static INST: OnceLock<Arc<SharedWeather>> = OnceLock::new();
    INST.get_or_init(|| {
        let initial = load_cached_weather().unwrap_or_default();
        Arc::new(SharedWeather {
            data: Mutex::new(initial),
            clients: AtomicUsize::new(0),
            running: AtomicBool::new(false),
        })
    })
}

struct WeatherLease;

impl WeatherLease {
    fn acquire() -> Self {
        let w = shared_weather();
        w.clients.fetch_add(1, Ordering::SeqCst);
        if !w.running.swap(true, Ordering::SeqCst) {
            let w_bg = w.clone();
            thread::spawn(move || weather_poll_loop(w_bg));
        }
        Self
    }
}

impl Drop for WeatherLease {
    fn drop(&mut self) {
        shared_weather().clients.fetch_sub(1, Ordering::SeqCst);
    }
}

fn weather_cache_path() -> Option<PathBuf> {
    Some(cache_dir()?.join("weather.json"))
}

fn load_cached_weather() -> Option<WeatherData> {
    let txt = fs::read_to_string(weather_cache_path()?).ok()?;
    serde_json::from_str(&txt).ok()
}

fn save_cached_weather(data: &WeatherData) {
    let Some(p) = weather_cache_path() else {
        return;
    };
    if let Some(parent) = p.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(data) {
        let _ = fs::write(p, json);
    }
}

fn weather_poll_loop(shared: Arc<SharedWeather>) {
    while shared.clients.load(Ordering::SeqCst) > 0 {
        if let Some(fresh) = fetch_wttr_weather() {
            save_cached_weather(&fresh);
            if let Ok(mut g) = shared.data.lock() {
                *g = fresh;
            }
        }
        // Tunggu 15 menit (900 detik), cek client tiap detik agar cepat berhenti saat widget dihapus
        for _ in 0..900 {
            if shared.clients.load(Ordering::SeqCst) == 0 {
                break;
            }
            thread::sleep(Duration::from_secs(1));
        }
    }
    shared.running.store(false, Ordering::SeqCst);
}

fn fetch_wttr_weather() -> Option<WeatherData> {
    let out = Command::new("curl")
        .args([
            "-sL",
            "--max-time",
            "7",
            "-A",
            "DawnShell/0.1",
            "https://wttr.in/?format=j1",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let cur = v.get("current_condition")?.get(0)?;
    let area = v.get("nearest_area").and_then(|a| a.get(0));
    let city = area
        .and_then(|a| a.get("areaName"))
        .and_then(|a| a.get(0))
        .and_then(|a| a.get("value"))
        .and_then(|s| s.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("Lokasi Anda")
        .to_string();

    let temp_num = cur.get("temp_C").and_then(|s| s.as_str()).unwrap_or("--");
    let humidity = cur
        .get("humidity")
        .and_then(|s| s.as_str())
        .unwrap_or("--")
        .to_string();
    let condition = cur
        .get("weatherDesc")
        .and_then(|a| a.get(0))
        .and_then(|o| o.get("value"))
        .and_then(|s| s.as_str())
        .unwrap_or("Cerah")
        .trim()
        .to_string();
    let code = cur
        .get("weatherCode")
        .and_then(|s| s.as_str())
        .unwrap_or("113");
    let now_hour = glib::DateTime::now_local().map(|d| d.hour()).unwrap_or(12);
    let is_night = !(6..18).contains(&now_hour);
    let icon = weather_code_icon(code, is_night).to_string();

    let mut hourly = Vec::new();
    if let Some(days) = v.get("weather").and_then(|w| w.as_array()) {
        for (d_idx, day) in days.iter().take(2).enumerate() {
            if let Some(slots) = day.get("hourly").and_then(|h| h.as_array()) {
                for slot in slots {
                    let raw_t: i32 = slot
                        .get("time")
                        .and_then(|s| s.as_str())
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                    let hr = raw_t / 100;
                    if d_idx == 0 && hr < now_hour {
                        continue;
                    }
                    let t_c = slot.get("tempC").and_then(|s| s.as_str()).unwrap_or("--");
                    let sc = slot
                        .get("weatherCode")
                        .and_then(|s| s.as_str())
                        .unwrap_or("113");
                    let slot_night = !(6..18).contains(&hr);
                    hourly.push(HourlySlot {
                        time: format!("{hr:02}:00"),
                        temp_c: format!("{t_c}°"),
                        icon: weather_code_icon(sc, slot_night).to_string(),
                    });
                    if hourly.len() >= 4 {
                        break;
                    }
                }
            }
            if hourly.len() >= 4 {
                break;
            }
        }
    }

    Some(WeatherData {
        city,
        condition,
        humidity,
        temp_c: format!("{temp_num}°C"),
        icon,
        hourly,
    })
}

fn weather_code_icon(code: &str, night: bool) -> &'static str {
    match code {
        "113" => {
            if night {
                "weather-clear-night-symbolic"
            } else {
                "weather-clear-symbolic"
            }
        }
        "116" => {
            if night {
                "weather-few-clouds-night-symbolic"
            } else {
                "weather-few-clouds-symbolic"
            }
        }
        "119" | "122" => "weather-overcast-symbolic",
        "143" | "248" | "260" => "weather-fog-symbolic",
        "200" | "386" | "389" | "392" | "395" => "weather-storm-symbolic",
        "179" | "227" | "230" | "323" | "326" | "329" | "332" | "335" | "338" | "368" | "371" => {
            "weather-snow-symbolic"
        }
        _ => "weather-showers-symbolic",
    }
}

// --- Shared Wi-Fi SSID Feed (async, tidak memblokir UI) ---

struct SharedNetInfo {
    ssid: Mutex<String>,
    clients: AtomicUsize,
    running: AtomicBool,
}

fn shared_net() -> &'static Arc<SharedNetInfo> {
    static INST: OnceLock<Arc<SharedNetInfo>> = OnceLock::new();
    INST.get_or_init(|| {
        Arc::new(SharedNetInfo {
            ssid: Mutex::new("Jaringan".to_string()),
            clients: AtomicUsize::new(0),
            running: AtomicBool::new(false),
        })
    })
}

struct NetLease;

impl NetLease {
    fn acquire() -> Self {
        let n = shared_net();
        n.clients.fetch_add(1, Ordering::SeqCst);
        if !n.running.swap(true, Ordering::SeqCst) {
            let n_bg = n.clone();
            thread::spawn(move || {
                while n_bg.clients.load(Ordering::SeqCst) > 0 {
                    let name = detect_network_name();
                    if let Ok(mut g) = n_bg.ssid.lock() {
                        *g = name;
                    }
                    for _ in 0..8 {
                        if n_bg.clients.load(Ordering::SeqCst) == 0 {
                            break;
                        }
                        thread::sleep(Duration::from_secs(1));
                    }
                }
                n_bg.running.store(false, Ordering::SeqCst);
            });
        }
        Self
    }
}

impl Drop for NetLease {
    fn drop(&mut self) {
        shared_net().clients.fetch_sub(1, Ordering::SeqCst);
    }
}

fn detect_network_name() -> String {
    // Cek koneksi aktif terlebih dahulu (~15ms, tanpa memicu rescan Wi-Fi)
    if let Ok(out) = Command::new("nmcli")
        .args(["-t", "-f", "NAME,TYPE", "connection", "show", "--active"])
        .output()
    {
        if out.status.success() {
            let txt = String::from_utf8_lossy(&out.stdout);
            let mut fallback: Option<String> = None;
            for line in txt.lines() {
                if let Some((name, kind)) = line.split_once(':') {
                    let n = name.trim();
                    if n.is_empty() || kind == "loopback" || kind == "tun" || kind == "wireguard" {
                        continue;
                    }
                    if kind == "802-11-wireless" {
                        return n.to_string();
                    }
                    if fallback.is_none() {
                        fallback = Some(n.to_string());
                    }
                }
            }
            if let Some(name) = fallback {
                return name;
            }
        }
    }
    if let Ok(out) = Command::new("nmcli")
        .args([
            "-t",
            "-f",
            "ACTIVE,SSID",
            "dev",
            "wifi",
            "list",
            "--rescan",
            "no",
        ])
        .output()
    {
        if out.status.success() {
            let txt = String::from_utf8_lossy(&out.stdout);
            for line in txt.lines() {
                if let Some(ssid) = line.strip_prefix("yes:") {
                    let s = ssid.trim();
                    if !s.is_empty() {
                        return s.to_string();
                    }
                }
            }
        }
    }
    "Offline".to_string()
}

fn cache_dir() -> Option<PathBuf> {
    std::env::var("XDG_CACHE_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|h| PathBuf::from(h).join(".cache"))
        })
        .map(|b| b.join("dawnshell"))
}

// ============================================================================
// 2. SYSTEM HUB (Upgraded Usage widget: Header + Temp + 3 Metric Cards)
// ============================================================================

pub(crate) fn build_system_hub_face(style: u8) -> (Box, Option<LiveBinding>) {
    if style == 1 {
        let row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(12)
            .css_classes(["dw-card", "dw-compact-pill"])
            .build();
        let val = Label::builder()
            .label("CPU --% · RAM -- GB · Disk --%")
            .css_classes(["dw-mono-sub"])
            .build();
        row.append(&val);
        let binding = LiveBinding {
            update: std::boxed::Box::new(move |m| {
                let t = m
                    .cpu_temp_c
                    .map(|c| format!(" · {c}°C"))
                    .unwrap_or_default();
                val.set_label(&format!(
                    "CPU {}% · RAM {:.1} GB · Disk {}%{t}",
                    m.cpu_pct, m.ram_used_gb, m.disk_pct
                ));
            }),
        };
        return (row, Some(binding));
    }

    let card = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(10)
        .width_request(310)
        .css_classes(["dw-card", "dw-syshub-card"])
        .build();

    let head = Box::new(Orientation::Horizontal, 8);
    head.append(
        &Label::builder()
            .label("SYSTEM HUB")
            .halign(Align::Start)
            .hexpand(true)
            .css_classes(["dw-eyebrow"])
            .build(),
    );
    let temp_box = Box::new(Orientation::Horizontal, 4);
    temp_box.set_valign(Align::Center);
    let temp_dot = Box::builder()
        .width_request(6)
        .height_request(6)
        .valign(Align::Center)
        .css_classes(["dw-accent-dot"])
        .build();
    let temp_lbl = Label::builder()
        .label("--°C")
        .css_classes(["dw-accent-mono"])
        .build();
    temp_box.append(&temp_dot);
    temp_box.append(&temp_lbl);
    head.append(&temp_box);
    card.append(&head);

    let grid = Grid::builder()
        .column_spacing(8)
        .column_homogeneous(true)
        .hexpand(true)
        .build();

    let make_tile = |name: &str, bar_cls: &str| {
        let tile = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(4)
            .css_classes(["dw-metric-tile"])
            .build();
        tile.append(
            &Label::builder()
                .label(name)
                .halign(Align::Start)
                .css_classes(["dw-metric-label"])
                .build(),
        );
        let val = Label::builder()
            .label("--")
            .halign(Align::Start)
            .css_classes(["dw-metric-val"])
            .build();
        let bar = ProgressBar::builder()
            .fraction(0.0)
            .css_classes(["dw-mini-bar", bar_cls])
            .build();
        tile.append(&val);
        tile.append(&bar);
        (tile, val, bar)
    };

    let (cpu_tile, cpu_val, cpu_bar) = make_tile("CPU", "tone-accent");
    let (ram_tile, ram_val, ram_bar) = make_tile("RAM", "tone-cyan");
    let (disk_tile, disk_val, disk_bar) = make_tile("Disk", "tone-warm");
    grid.attach(&cpu_tile, 0, 0, 1, 1);
    grid.attach(&ram_tile, 1, 0, 1, 1);
    grid.attach(&disk_tile, 2, 0, 1, 1);
    card.append(&grid);

    let binding = LiveBinding {
        update: std::boxed::Box::new(move |m| {
            cpu_val.set_label(&format!("{}%", m.cpu_pct));
            cpu_bar.set_fraction((m.cpu_pct as f64 / 100.0).clamp(0.0, 1.0));
            ram_val.set_label(&format!("{:.1} GB", m.ram_used_gb));
            ram_bar.set_fraction((m.ram_pct as f64 / 100.0).clamp(0.0, 1.0));
            disk_val.set_label(&format!("{}%", m.disk_pct));
            disk_bar.set_fraction((m.disk_pct as f64 / 100.0).clamp(0.0, 1.0));
            if let Some(c) = m.cpu_temp_c {
                temp_lbl.set_label(&format!("{c}°C"));
                temp_box.set_visible(true);
            } else {
                temp_box.set_visible(false);
            }
        }),
    };
    (card, Some(binding))
}

// ============================================================================
// 3. QUICK TASKS (Interactive Checklist persisted to WidgetInstance::text)
// ============================================================================

#[derive(Clone)]
struct TaskItem {
    done: bool,
    text: String,
}

fn parse_tasks(raw: Option<&str>) -> Vec<TaskItem> {
    let default_raw = "[x] Cek konfigurasi Umbriel & bar\n[ ] Atur preset equalizer audio\n[ ] Rapikan workspace harian";
    let src = raw.filter(|s| !s.trim().is_empty()).unwrap_or(default_raw);
    src.lines()
        .filter_map(|line| {
            let t = line.trim();
            if t.is_empty() {
                return None;
            }
            if let Some(rest) = t.strip_prefix("[x] ").or_else(|| t.strip_prefix("[X] ")) {
                Some(TaskItem {
                    done: true,
                    text: rest.trim().to_string(),
                })
            } else if let Some(rest) = t.strip_prefix("[ ] ") {
                Some(TaskItem {
                    done: false,
                    text: rest.trim().to_string(),
                })
            } else {
                Some(TaskItem {
                    done: false,
                    text: t.to_string(),
                })
            }
        })
        .collect()
}

fn serialize_tasks(items: &[TaskItem]) -> String {
    items
        .iter()
        .map(|it| format!("{} {}", if it.done { "[x]" } else { "[ ]" }, it.text))
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn build_tasks_face(
    id: u64,
    text: Option<String>,
    style: u8,
    store: Rc<RefCell<WidgetStore>>,
    dirty: Rc<Cell<bool>>,
) -> Box {
    let card = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(8)
        .width_request(if style == 1 { 256 } else { 310 })
        .css_classes(["dw-card", "dw-tasks-card"])
        .build();

    let head = Box::new(Orientation::Horizontal, 8);
    head.append(
        &Label::builder()
            .label("QUICK TASKS")
            .halign(Align::Start)
            .hexpand(true)
            .css_classes(["dw-eyebrow"])
            .build(),
    );
    let count_lbl = Label::builder()
        .label("0 / 0 done")
        .css_classes(["dw-accent-mono"])
        .build();
    let add_toggle = Button::builder()
        .child(
            &Image::builder()
                .icon_name("list-add-symbolic")
                .pixel_size(12)
                .build(),
        )
        .can_focus(false)
        .tooltip_text("Tambah tugas")
        .css_classes(["dw-mini-icon-btn"])
        .build();
    head.append(&count_lbl);
    head.append(&add_toggle);
    card.append(&head);

    let list_box = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(6)
        .build();
    card.append(&list_box);

    let add_row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(6)
        .visible(false)
        .build();
    let add_entry = Entry::builder()
        .placeholder_text("Tugas baru + Enter...")
        .hexpand(true)
        .css_classes(["dw-inline-entry"])
        .build();
    add_row.append(&add_entry);
    card.append(&add_row);

    let tasks: Rc<RefCell<Vec<TaskItem>>> = Rc::new(RefCell::new(parse_tasks(text.as_deref())));

    let render: Rc<dyn Fn()> = {
        let tasks = tasks.clone();
        let list_box = list_box.clone();
        let count_lbl = count_lbl.clone();
        let store = store.clone();
        let dirty = dirty.clone();
        let render_slot: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
        let slot_in = render_slot.clone();

        let f: Rc<dyn Fn()> = Rc::new(move || {
            while let Some(ch) = list_box.first_child() {
                list_box.remove(&ch);
            }
            let snapshot = tasks.borrow().clone();
            let done_n = snapshot.iter().filter(|t| t.done).count();
            count_lbl.set_label(&format!("{done_n} / {} done", snapshot.len()));

            for (idx, item) in snapshot.iter().enumerate() {
                let row = Box::builder()
                    .orientation(Orientation::Horizontal)
                    .spacing(8)
                    .valign(Align::Center)
                    .css_classes(["dw-task-row"])
                    .build();
                motion::set_class(&row, "done", item.done);

                let chk = Label::builder()
                    .label(if item.done { "✓" } else { "" })
                    .width_request(16)
                    .height_request(16)
                    .halign(Align::Center)
                    .valign(Align::Center)
                    .css_classes(["dw-task-circle"])
                    .build();
                let lbl = Label::builder()
                    .label(&item.text)
                    .halign(Align::Start)
                    .xalign(0.0)
                    .hexpand(true)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .css_classes(["dw-task-label"])
                    .build();
                let tog_inner = Box::new(Orientation::Horizontal, 8);
                tog_inner.set_hexpand(true);
                tog_inner.append(&chk);
                tog_inner.append(&lbl);

                let tog_btn = Button::builder()
                    .child(&tog_inner)
                    .hexpand(true)
                    .can_focus(false)
                    .css_classes(["dw-task-btn"])
                    .build();
                {
                    let tasks_c = tasks.clone();
                    let store_c = store.clone();
                    let dirty_c = dirty.clone();
                    let slot_c = slot_in.clone();
                    tog_btn.connect_clicked(move |_| {
                        {
                            let mut guard = tasks_c.borrow_mut();
                            if let Some(t) = guard.get_mut(idx) {
                                t.done = !t.done;
                            }
                            let ser = serialize_tasks(&guard);
                            if let Some(it) =
                                store_c.borrow_mut().items.iter_mut().find(|i| i.id == id)
                            {
                                it.text = Some(ser);
                            }
                            dirty_c.set(true);
                        }
                        if let Some(cb) = slot_c.borrow().as_ref() {
                            cb();
                        }
                    });
                }

                let del_btn = Button::builder()
                    .child(
                        &Image::builder()
                            .icon_name("window-close-symbolic")
                            .pixel_size(11)
                            .build(),
                    )
                    .can_focus(false)
                    .tooltip_text("Hapus tugas")
                    .css_classes(["dw-task-del"])
                    .build();
                {
                    let tasks_c = tasks.clone();
                    let store_c = store.clone();
                    let dirty_c = dirty.clone();
                    let slot_c = slot_in.clone();
                    del_btn.connect_clicked(move |_| {
                        {
                            let mut guard = tasks_c.borrow_mut();
                            if idx < guard.len() {
                                guard.remove(idx);
                            }
                            let ser = serialize_tasks(&guard);
                            if let Some(it) =
                                store_c.borrow_mut().items.iter_mut().find(|i| i.id == id)
                            {
                                it.text = Some(ser);
                            }
                            dirty_c.set(true);
                        }
                        if let Some(cb) = slot_c.borrow().as_ref() {
                            cb();
                        }
                    });
                }

                row.append(&tog_btn);
                row.append(&del_btn);
                list_box.append(&row);
            }
        });
        *render_slot.borrow_mut() = Some(f.clone());
        f
    };

    render();

    {
        let row_r = add_row.clone();
        let entry_r = add_entry.clone();
        add_toggle.connect_clicked(move |_| {
            let next = !row_r.is_visible();
            row_r.set_visible(next);
            if next {
                entry_r.grab_focus();
            }
        });
    }
    {
        let tasks_c = tasks.clone();
        let store_c = store.clone();
        let dirty_c = dirty.clone();
        let render_c = render.clone();
        let row_r = add_row.clone();
        add_entry.connect_activate(move |entry| {
            let val = entry.text().trim().to_string();
            if val.is_empty() {
                row_r.set_visible(false);
                return;
            }
            {
                let mut guard = tasks_c.borrow_mut();
                guard.push(TaskItem {
                    done: false,
                    text: val,
                });
                let ser = serialize_tasks(&guard);
                if let Some(it) = store_c.borrow_mut().items.iter_mut().find(|i| i.id == id) {
                    it.text = Some(ser);
                }
                dirty_c.set(true);
            }
            entry.set_text("");
            row_r.set_visible(false);
            render_c();
        });
    }

    card
}

// ============================================================================
// 4. FOCUS SESSION (Interactive Pomodoro Timer, 0 extra timers)
// ============================================================================

pub(crate) fn build_focus_face(style: u8) -> (Box, Option<LiveBinding>) {
    let focus_secs: i32 = if style == 1 { 50 * 60 } else { 25 * 60 };
    let break_secs: i32 = if style == 1 { 10 * 60 } else { 5 * 60 };

    let card = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(12)
        .width_request(310)
        .valign(Align::Center)
        .css_classes(["dw-card", "dw-focus-card"])
        .build();

    let left = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(4)
        .hexpand(true)
        .build();

    left.append(
        &Label::builder()
            .label("FOCUS SESSION")
            .halign(Align::Start)
            .css_classes(["dw-eyebrow", "accent"])
            .build(),
    );
    let timer_lbl = Label::builder()
        .label(&format!("{:02}:00", focus_secs / 60))
        .halign(Align::Start)
        .css_classes(["dw-focus-time"])
        .build();
    left.append(&timer_lbl);

    let meta_row = Box::new(Orientation::Horizontal, 6);
    meta_row.set_valign(Align::Center);
    let mut dots = Vec::new();
    for i in 0..4 {
        let d = Box::builder()
            .width_request(6)
            .height_request(6)
            .valign(Align::Center)
            .css_classes(["dw-focus-dot"])
            .build();
        motion::set_class(&d, "active", i == 0);
        meta_row.append(&d);
        dots.push(d);
    }
    let mode_lbl = Label::builder()
        .label("Deep Work")
        .margin_start(4)
        .css_classes(["dw-sub"])
        .build();
    meta_row.append(&mode_lbl);
    left.append(&meta_row);

    let btns = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .valign(Align::Center)
        .build();
    let play_icon = Image::builder()
        .icon_name("media-playback-start-symbolic")
        .pixel_size(14)
        .build();
    let play_btn = Button::builder()
        .child(&play_icon)
        .width_request(34)
        .height_request(34)
        .can_focus(false)
        .tooltip_text("Mulai / Jeda Focus")
        .css_classes(["dw-circle-btn", "accent-ring"])
        .build();
    let reset_btn = Button::builder()
        .child(
            &Image::builder()
                .icon_name("view-refresh-symbolic")
                .pixel_size(13)
                .build(),
        )
        .width_request(34)
        .height_request(34)
        .can_focus(false)
        .tooltip_text("Reset sesi")
        .css_classes(["dw-circle-btn"])
        .build();
    btns.append(&play_btn);
    btns.append(&reset_btn);

    card.append(&left);
    card.append(&btns);

    let running = Rc::new(Cell::new(false));
    let on_break = Rc::new(Cell::new(false));
    let remaining = Rc::new(Cell::new(focus_secs));
    let session_idx = Rc::new(Cell::new(0usize));

    {
        let r = running.clone();
        let ic = play_icon.clone();
        let pb = play_btn.clone();
        play_btn.connect_clicked(move |_| {
            let next = !r.get();
            r.set(next);
            ic.set_icon_name(Some(if next {
                "media-playback-pause-symbolic"
            } else {
                "media-playback-start-symbolic"
            }));
            motion::set_class(&pb, "running", next);
        });
    }
    {
        let r = running.clone();
        let ob = on_break.clone();
        let rem = remaining.clone();
        let ic = play_icon.clone();
        let pb = play_btn.clone();
        let tl = timer_lbl.clone();
        let ml = mode_lbl.clone();
        reset_btn.connect_clicked(move |_| {
            r.set(false);
            ob.set(false);
            rem.set(focus_secs);
            ic.set_icon_name(Some("media-playback-start-symbolic"));
            motion::set_class(&pb, "running", false);
            tl.set_label(&format!("{:02}:00", focus_secs / 60));
            ml.set_label("Deep Work");
        });
    }

    let binding = LiveBinding {
        update: std::boxed::Box::new(move |_| {
            if !running.get() {
                return;
            }
            let cur = remaining.get();
            if cur > 1 {
                let next = cur - 1;
                remaining.set(next);
                timer_lbl.set_label(&format!("{:02}:{:02}", next / 60, next % 60));
            } else {
                let was_break = on_break.get();
                if !was_break {
                    let s = (session_idx.get() + 1) % 4;
                    session_idx.set(s);
                    for (i, d) in dots.iter().enumerate() {
                        motion::set_class(d, "active", i <= s);
                    }
                    on_break.set(true);
                    remaining.set(break_secs);
                    mode_lbl.set_label("Short Break");
                    let _ = Command::new("notify-send")
                        .args([
                            "Focus Session",
                            "Sesi fokus selesai — saatnya istirahat sejenak.",
                        ])
                        .spawn();
                } else {
                    on_break.set(false);
                    remaining.set(focus_secs);
                    mode_lbl.set_label("Deep Work");
                    let _ = Command::new("notify-send")
                        .args(["Focus Session", "Istirahat selesai — lanjut Deep Work."])
                        .spawn();
                }
                let next = remaining.get();
                timer_lbl.set_label(&format!("{:02}:{:02}", next / 60, next % 60));
            }
        }),
    };
    (card, Some(binding))
}

// ============================================================================
// 5. CALENDAR WEEK + AGENDA (Upgraded Calendar widget matching mockup)
// ============================================================================

pub(crate) fn build_calendar_week_face(
    id: u64,
    text: Option<String>,
    store: Rc<RefCell<WidgetStore>>,
    dirty: Rc<Cell<bool>>,
) -> (Box, Option<LiveBinding>) {
    let card = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(10)
        .width_request(310)
        .css_classes(["dw-card", "dw-calweek-card"])
        .build();

    let head = Box::new(Orientation::Horizontal, 8);
    let month_lbl = Label::builder()
        .label("December 2026")
        .halign(Align::Start)
        .hexpand(true)
        .css_classes(["dw-card-heading"])
        .build();
    let week_pill = Label::builder()
        .label("Week --")
        .css_classes(["dw-accent-pill"])
        .build();
    head.append(&month_lbl);
    head.append(&week_pill);
    card.append(&head);

    let week_grid = Grid::builder()
        .column_spacing(4)
        .column_homogeneous(true)
        .hexpand(true)
        .build();
    let day_letters = ["S", "M", "T", "W", "T", "F", "S"];
    let mut cells: Vec<(Box, Label)> = Vec::with_capacity(7);
    for (i, ch) in day_letters.iter().enumerate() {
        let cell = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(2)
            .halign(Align::Fill)
            .css_classes(["dw-week-cell"])
            .build();
        cell.append(
            &Label::builder()
                .label(*ch)
                .halign(Align::Center)
                .css_classes(["dw-week-dow"])
                .build(),
        );
        let num = Label::builder()
            .label("--")
            .halign(Align::Center)
            .css_classes(["dw-week-num"])
            .build();
        cell.append(&num);
        week_grid.attach(&cell, i as i32, 0, 1, 1);
        cells.push((cell, num));
    }
    card.append(&week_grid);

    // Agenda list (disimpan di `inst.text`, format "Judul | 20:00")
    let sep = Box::builder()
        .height_request(1)
        .hexpand(true)
        .css_classes(["dw-divider"])
        .build();
    card.append(&sep);

    let agenda_box = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(5)
        .build();
    let default_agenda = "Fokus Harian | 09:00\nReview & Sinkronisasi | 20:00";
    let src = text
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(default_agenda);
    for (idx, line) in src.lines().take(3).enumerate() {
        let (title, time) = line
            .split_once('|')
            .map(|(a, b)| (a.trim(), b.trim()))
            .unwrap_or((line.trim(), ""));
        if title.is_empty() {
            continue;
        }
        let row = Box::new(Orientation::Horizontal, 8);
        row.append(
            &Label::builder()
                .label(title)
                .halign(Align::Start)
                .hexpand(true)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["dw-agenda-title"])
                .build(),
        );
        if !time.is_empty() {
            row.append(
                &Label::builder()
                    .label(time)
                    .css_classes([if idx == 0 {
                        "dw-accent-mono"
                    } else {
                        "dw-cyan-mono"
                    }])
                    .build(),
            );
        }
        agenda_box.append(&row);
    }
    let _ = (id, store, dirty);
    card.append(&agenda_box);

    let last_day = Rc::new(Cell::new(-1i32));
    let binding = LiveBinding {
        update: std::boxed::Box::new(move |m| {
            if last_day.get() == m.day_of_year {
                return;
            }
            last_day.set(m.day_of_year);
            month_lbl.set_label(&m.month_year);
            week_pill.set_label(&format!("Week {}", m.week_num));

            if let Ok(now) = glib::DateTime::now_local() {
                // glib day_of_week: 1=Mon .. 7=Sun -> offset ke Minggu (0..6)
                let sun_off = now.day_of_week() % 7;
                for (i, (cell, num_lbl)) in cells.iter().enumerate() {
                    let delta = i as i32 - sun_off;
                    let d = now.add_days(delta).ok();
                    let dom = d.map(|x| x.day_of_month()).unwrap_or(1);
                    num_lbl.set_label(&dom.to_string());
                    motion::set_class(cell, "today", delta == 0);
                }
            }
        }),
    };
    (card, Some(binding))
}

// ============================================================================
// 6. NETWORK LIVE SPEED (Wi-Fi SSID + ↓/↑ Live Rate + Online Pill)
// ============================================================================

pub(crate) fn build_network_face(style: u8) -> (Box, Option<LiveBinding>) {
    let lease = NetLease::acquire();
    let card = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(12)
        .width_request(if style == 1 { 230 } else { 310 })
        .valign(Align::Center)
        .css_classes(["dw-card", "dw-net-card"])
        .build();

    let icon_wrap = Box::builder()
        .width_request(34)
        .height_request(34)
        .halign(Align::Center)
        .valign(Align::Center)
        .css_classes(["dw-icon-circle"])
        .build();
    let wifi_icon = Image::builder()
        .icon_name("network-wireless-signal-excellent-symbolic")
        .pixel_size(15)
        .hexpand(true)
        .vexpand(true)
        .halign(Align::Center)
        .valign(Align::Center)
        .css_classes(["dw-accent-icon"])
        .build();
    icon_wrap.append(&wifi_icon);

    let mid = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(2)
        .hexpand(true)
        .valign(Align::Center)
        .build();
    let ssid_lbl = Label::builder()
        .label("Jaringan")
        .halign(Align::Start)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["dw-net-ssid"])
        .build();
    let speed_lbl = Label::builder()
        .label("↓ 0 KB/s · ↑ 0 KB/s")
        .halign(Align::Start)
        .css_classes(["dw-mono-sub"])
        .build();
    mid.append(&ssid_lbl);
    mid.append(&speed_lbl);

    let status_pill = Label::builder()
        .label("Online")
        .valign(Align::Center)
        .css_classes(["dw-online-pill"])
        .build();

    card.append(&icon_wrap);
    card.append(&mid);
    if style == 0 {
        card.append(&status_pill);
    }

    let binding = LiveBinding {
        update: std::boxed::Box::new(move |m| {
            let _keep = &lease;
            let ssid = shared_net()
                .ssid
                .lock()
                .map(|s| s.clone())
                .unwrap_or_else(|_| "Jaringan".to_string());
            ssid_lbl.set_label(&ssid);
            speed_lbl.set_label(&format!(
                "↓ {}  ·  ↑ {}",
                fmt_net_rate(m.net_rx_bps),
                fmt_net_rate(m.net_tx_bps)
            ));
            status_pill.set_label(if m.net_online { "Online" } else { "Offline" });
            motion::set_class(&status_pill, "offline", !m.net_online);
        }),
    };
    (card, Some(binding))
}

fn fmt_net_rate(bps: f64) -> String {
    let mbps = (bps * 8.0) / 1_000_000.0;
    if mbps >= 1.0 {
        format!("{mbps:.1} Mbps")
    } else {
        let kbps = bps / 1024.0;
        if kbps >= 1.0 {
            format!("{kbps:.0} KB/s")
        } else {
            "0 KB/s".to_string()
        }
    }
}

// ============================================================================
// 7. WEATHER (Current City + Temp + Humidity + 4-Hour Forecast Strip)
// ============================================================================

pub(crate) fn build_weather_face(style: u8) -> (Box, Option<LiveBinding>) {
    let lease = WeatherLease::acquire();
    let card = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(10)
        .width_request(if style == 1 { 250 } else { 310 })
        .css_classes(["dw-card", "dw-weather-card"])
        .build();

    let top = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(10)
        .valign(Align::Center)
        .build();

    let icon_wrap = Box::builder()
        .width_request(36)
        .height_request(36)
        .css_classes(["dw-icon-circle"])
        .build();
    let cur_icon = Image::builder()
        .icon_name("weather-few-clouds-symbolic")
        .pixel_size(18)
        .hexpand(true)
        .vexpand(true)
        .halign(Align::Center)
        .valign(Align::Center)
        .css_classes(["dw-accent-icon"])
        .build();
    icon_wrap.append(&cur_icon);

    let info = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(1)
        .hexpand(true)
        .build();
    let city_lbl = Label::builder()
        .label("Memuat...")
        .halign(Align::Start)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["dw-card-heading"])
        .build();
    let desc_lbl = Label::builder()
        .label("-- · --% RH")
        .halign(Align::Start)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["dw-sub"])
        .build();
    info.append(&city_lbl);
    info.append(&desc_lbl);

    let temp_lbl = Label::builder()
        .label("--°C")
        .css_classes(["dw-weather-temp"])
        .build();

    top.append(&icon_wrap);
    top.append(&info);
    top.append(&temp_lbl);
    card.append(&top);

    let mut slot_widgets: Vec<(Label, Image, Label)> = Vec::new();
    if style == 0 {
        let sep = Box::builder()
            .height_request(1)
            .hexpand(true)
            .css_classes(["dw-divider"])
            .build();
        card.append(&sep);

        let grid = Grid::builder()
            .column_spacing(6)
            .column_homogeneous(true)
            .hexpand(true)
            .build();
        for i in 0..4 {
            let col = Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(4)
                .halign(Align::Center)
                .build();
            let t_lbl = Label::builder()
                .label("--:00")
                .css_classes(["dw-mono-sub"])
                .build();
            let ic = Image::builder()
                .icon_name("weather-few-clouds-symbolic")
                .pixel_size(15)
                .css_classes(["dw-cyan-icon"])
                .build();
            let tmp = Label::builder()
                .label("--°")
                .css_classes(["dw-weather-slot-temp"])
                .build();
            col.append(&t_lbl);
            col.append(&ic);
            col.append(&tmp);
            grid.attach(&col, i as i32, 0, 1, 1);
            slot_widgets.push((t_lbl, ic, tmp));
        }
        card.append(&grid);
    }

    let binding = LiveBinding {
        update: std::boxed::Box::new(move |_| {
            let _keep = &lease;
            let data = shared_weather()
                .data
                .lock()
                .map(|d| d.clone())
                .unwrap_or_default();
            city_lbl.set_label(&data.city);
            desc_lbl.set_label(&format!("{} · {}% RH", data.condition, data.humidity));
            temp_lbl.set_label(&data.temp_c);
            cur_icon.set_icon_name(Some(&data.icon));
            for (idx, (tl, ic, tmp)) in slot_widgets.iter().enumerate() {
                if let Some(slot) = data.hourly.get(idx) {
                    tl.set_label(&slot.time);
                    ic.set_icon_name(Some(&slot.icon));
                    tmp.set_label(&slot.temp_c);
                }
            }
        }),
    };
    (card, Some(binding))
}

// ============================================================================
// 8. NOW PLAYING + WAVE VISUALIZER (MPRIS + Live Dual-Wave Cairo Curve)
// ============================================================================

pub(crate) fn build_media_face(style: u8) -> (Box, Option<LiveBinding>) {
    let media_lease = MediaLease::acquire();
    // AudioLease (parecord + Goertzel DSP) hanya aktif saat musik benar-benar sedang diputar
    // pada style 0 (wave visualizer) dan reduced-motion mati -> 0 proses latar saat jeda/idle.
    let audio_lease: Rc<RefCell<Option<AudioLease>>> = Rc::new(RefCell::new(None));

    let card = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(10)
        .width_request(310)
        .css_classes(if style == 0 {
            vec!["dw-card", "dw-media-card", "accent-frame"]
        } else {
            vec!["dw-card", "dw-media-card"]
        })
        .build();

    let top = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(10)
        .valign(Align::Center)
        .build();

    let art_pix: Rc<RefCell<Option<Pixbuf>>> = Rc::new(RefCell::new(None));
    let art_area = DrawingArea::builder()
        .content_width(44)
        .content_height(44)
        .valign(Align::Center)
        .build();
    {
        let pb_ref = art_pix.clone();
        art_area.set_draw_func(move |_, cr, w, h| {
            let wf = w as f64;
            let hf = h as f64;
            draw_rounded(cr, 0.0, 0.0, wf, hf, 10.0);
            cr.clip();
            if let Some(ref pb) = *pb_ref.borrow() {
                let pw = pb.width() as f64;
                let ph = pb.height() as f64;
                if pw > 0.0 && ph > 0.0 {
                    let s = (wf / pw).max(hf / ph);
                    cr.translate((wf - pw * s) * 0.5, (hf - ph * s) * 0.5);
                    cr.scale(s, s);
                    cr.set_source_pixbuf(pb, 0.0, 0.0);
                    let _ = cr.paint();
                    return;
                }
            }
            let pal = theme::current_palette();
            let (sr, sg, sb) = hex_rgb(pal.surface);
            let (ar, ag, ab) = hex_rgb(pal.accent);
            cr.set_source_rgb(sr, sg, sb);
            let _ = cr.paint();
            cr.set_source_rgba(ar, ag, ab, 0.85);
            cr.arc(wf * 0.5, hf * 0.5, wf * 0.18, 0.0, TAU);
            let _ = cr.fill();
        });
    }

    let meta = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(1)
        .hexpand(true)
        .build();
    meta.append(
        &Label::builder()
            .label("NOW PLAYING")
            .halign(Align::Start)
            .css_classes(["dw-eyebrow", "accent"])
            .build(),
    );
    let title_lbl = Label::builder()
        .label("Tidak ada pemutar aktif")
        .halign(Align::Start)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["dw-card-heading"])
        .build();
    let artist_lbl = Label::builder()
        .label("Putar musik untuk menampilkan")
        .halign(Align::Start)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["dw-sub"])
        .build();
    meta.append(&title_lbl);
    meta.append(&artist_lbl);

    let play_icon = Image::builder()
        .icon_name("media-playback-start-symbolic")
        .pixel_size(15)
        .build();
    let play_btn = Button::builder()
        .child(&play_icon)
        .width_request(36)
        .height_request(36)
        .can_focus(false)
        .tooltip_text("Play / Pause")
        .css_classes(["dw-play-fab"])
        .build();

    let bus_slot: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    {
        let bus_c = bus_slot.clone();
        play_btn.connect_clicked(move |_| {
            if let Some(ref b) = *bus_c.borrow() {
                mpris_play_pause(b);
            }
        });
    }

    top.append(&art_area);
    top.append(&meta);
    top.append(&play_btn);
    card.append(&top);

    let is_playing = Rc::new(Cell::new(false));
    let wave_ctrl: Option<(DrawingArea, Rc<Cell<f64>>, Rc<Cell<f64>>, Rc<Cell<bool>>)> =
        if style == 0 {
            let wave_box = Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(4)
                .css_classes(["dw-wave-panel"])
                .build();
            let whead = Box::new(Orientation::Horizontal, 6);
            whead.append(
                &Label::builder()
                    .label("WAVE VISUALIZER")
                    .halign(Align::Start)
                    .hexpand(true)
                    .css_classes(["dw-eyebrow"])
                    .build(),
            );
            let live_lbl = Label::builder()
                .label("48 kHz · Live")
                .css_classes(["dw-cyan-mono"])
                .build();
            whead.append(&live_lbl);
            wave_box.append(&whead);

            let wave_area = DrawingArea::builder()
                .content_height(38)
                .hexpand(true)
                .build();
            let phase = Rc::new(Cell::new(0.0_f64));
            let amp_smooth = Rc::new(Cell::new(0.14_f64));
            let tick_active = Rc::new(Cell::new(false));
            let playing_draw = is_playing.clone();
            let phase_draw = phase.clone();
            let amp_draw = amp_smooth.clone();
            wave_area.set_draw_func(move |_, cr, w, h| {
                draw_dual_wave(
                    cr,
                    w as f64,
                    h as f64,
                    phase_draw.get(),
                    amp_draw.get(),
                    playing_draw.get(),
                );
            });
            wave_box.append(&wave_area);
            card.append(&wave_box);
            Some((wave_area, phase, amp_smooth, tick_active))
        } else {
            None
        };

    let prog_row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(8)
        .valign(Align::Center)
        .build();
    let pos_lbl = Label::builder()
        .label("00:00")
        .css_classes(["dw-mono-sub"])
        .build();
    let bar = ProgressBar::builder()
        .fraction(0.0)
        .hexpand(true)
        .valign(Align::Center)
        .css_classes(["dw-mini-bar", "tone-accent"])
        .build();
    let len_lbl = Label::builder()
        .label("00:00")
        .css_classes(["dw-mono-sub"])
        .build();
    prog_row.append(&pos_lbl);
    prog_row.append(&bar);
    prog_row.append(&len_lbl);
    card.append(&prog_row);

    let last_art_path: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
    let binding = LiveBinding {
        update: std::boxed::Box::new(move |_| {
            let _keep_m = &media_lease;
            let (track, art_path, sampled_at) = shared_media()
                .snap
                .lock()
                .map(|s| (s.track.clone(), s.art_path.clone(), s.sampled_at))
                .unwrap_or_else(|_| (TrackInfo::default(), None, None));

            let prev_playing = is_playing.replace(track.playing);
            *bus_slot.borrow_mut() = track.bus_name.clone();
            let icon_name = if track.playing {
                "media-playback-pause-symbolic"
            } else {
                "media-playback-start-symbolic"
            };
            if play_icon.icon_name().as_deref() != Some(icon_name) {
                play_icon.set_icon_name(Some(icon_name));
            }

            // Sinkronkan AudioLease + tick gelombang on-demand (0Hz & 0 parecord saat musik dijeda/idle)
            let want_live_wave = style == 0 && track.playing && !motion::reduced_motion();
            {
                let mut lease_slot = audio_lease.borrow_mut();
                if want_live_wave && lease_slot.is_none() {
                    *lease_slot = Some(AudioLease::acquire());
                } else if !want_live_wave && lease_slot.is_some() {
                    *lease_slot = None;
                }
            }
            if let Some((ref wave_area, ref phase, ref amp_smooth, ref tick_active)) = wave_ctrl {
                if want_live_wave && wave_area.is_mapped() && !tick_active.replace(true) {
                    let phase_t = phase.clone();
                    let amp_t = amp_smooth.clone();
                    let playing_t = is_playing.clone();
                    let active_t = tick_active.clone();
                    wave_area.add_tick_callback(move |area, _| {
                        if !area.is_mapped() {
                            active_t.set(false);
                            return glib::ControlFlow::Break;
                        }
                        if motion::reduced_motion() {
                            amp_t.set(0.14);
                            area.queue_draw();
                            active_t.set(false);
                            return glib::ControlFlow::Break;
                        }
                        let playing = playing_t.get();
                        let cur = amp_t.get();
                        if playing {
                            let (_, energy) = read_spectrum_snapshot();
                            let target_amp = (0.32 + energy as f64 * 1.15).clamp(0.28, 1.0);
                            amp_t.set(cur + (target_amp - cur) * 0.18);
                            phase_t.set((phase_t.get() + 0.085) % (TAU * 16.0));
                            area.queue_draw();
                            glib::ControlFlow::Continue
                        } else {
                            // Decay mulus ke posisi tenang lalu hentikan tick sepenuhnya (0Hz saat jeda)
                            let next = cur + (0.14 - cur) * 0.22;
                            if (next - 0.14).abs() < 0.004 {
                                amp_t.set(0.14);
                                area.queue_draw();
                                active_t.set(false);
                                return glib::ControlFlow::Break;
                            }
                            amp_t.set(next);
                            phase_t.set((phase_t.get() + 0.022) % (TAU * 16.0));
                            area.queue_draw();
                            glib::ControlFlow::Continue
                        }
                    });
                } else if !want_live_wave && !tick_active.get() && (prev_playing != track.playing) {
                    amp_smooth.set(0.14);
                    wave_area.queue_draw();
                }
            }

            if track.title.is_empty() {
                if title_lbl.text().as_str() != "Tidak ada pemutar aktif" {
                    title_lbl.set_label("Tidak ada pemutar aktif");
                }
                if artist_lbl.text().as_str() != "Putar musik untuk menampilkan" {
                    artist_lbl.set_label("Putar musik untuk menampilkan");
                }
                if pos_lbl.text().as_str() != "00:00" {
                    pos_lbl.set_label("00:00");
                }
                if len_lbl.text().as_str() != "00:00" {
                    len_lbl.set_label("00:00");
                }
                if bar.fraction() != 0.0 {
                    bar.set_fraction(0.0);
                }
            } else {
                if title_lbl.text().as_str() != track.title {
                    title_lbl.set_label(&track.title);
                }
                let sub = if track.artist.is_empty() {
                    track.player_name.clone()
                } else {
                    format!("{} · {}", track.artist, track.player_name)
                };
                if artist_lbl.text().as_str() != sub {
                    artist_lbl.set_label(&sub);
                }

                let extra_us = if track.playing {
                    sampled_at
                        .map(|t| t.elapsed().as_micros() as i64)
                        .unwrap_or(0)
                } else {
                    0
                };
                let cur_us = (track.position_us + extra_us).clamp(0, track.length_us.max(1));
                let pos_s = fmt_us(cur_us);
                let len_s = fmt_us(track.length_us);
                if pos_lbl.text().as_str() != pos_s {
                    pos_lbl.set_label(&pos_s);
                }
                if len_lbl.text().as_str() != len_s {
                    len_lbl.set_label(&len_s);
                }
                let frac = if track.length_us > 0 {
                    (cur_us as f64 / track.length_us as f64).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                if (bar.fraction() - frac).abs() > 0.0005 {
                    bar.set_fraction(frac);
                }
            }

            if *last_art_path.borrow() != art_path {
                *last_art_path.borrow_mut() = art_path.clone();
                let pb = art_path
                    .as_deref()
                    .and_then(|p| Pixbuf::from_file_at_scale(p, 96, 96, true).ok());
                *art_pix.borrow_mut() = pb;
                art_area.queue_draw();
            }
        }),
    };
    (card, Some(binding))
}

fn draw_dual_wave(cr: &cairo::Context, w: f64, h: f64, phase: f64, amp_scale: f64, playing: bool) {
    if w < 12.0 || h < 10.0 {
        return;
    }
    let pal = theme::current_palette();
    let (ar, ag, ab) = hex_rgb(pal.accent);
    let (cr_c, cg_c, cb_c) = hex_rgb(pal.green);
    let mid = h * 0.5;
    let max_amp = (h * 0.36) * amp_scale;
    let steps = 48usize;

    // Garis tengah lembut
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.06);
    cr.set_line_width(1.0);
    cr.move_to(0.0, mid);
    cr.line_to(w, mid);
    let _ = cr.stroke();

    let draw_curve = |freq: f64, shift: f64, gain: f64, rgba: (f64, f64, f64, f64), lw: f64| {
        cr.set_source_rgba(rgba.0, rgba.1, rgba.2, rgba.3);
        cr.set_line_width(lw);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.new_path();
        for i in 0..=steps {
            let t = i as f64 / steps as f64;
            let env = (t * PI).sin().powf(0.75);
            let y = mid
                + env
                    * max_amp
                    * gain
                    * ((t * TAU * freq + phase + shift).sin() * 0.65
                        + (t * TAU * (freq * 1.7) - phase * 1.3 + shift).cos() * 0.35);
            let x = t * w;
            if i == 0 {
                cr.move_to(x, y);
            } else {
                cr.line_to(x, y);
            }
        }
        let _ = cr.stroke();
    };

    // Gelombang sekunder (hijau/cyan lembut)
    draw_curve(
        1.8,
        1.4,
        0.78,
        (cr_c, cg_c, cb_c, if playing { 0.65 } else { 0.32 }),
        1.8,
    );
    // Gelombang primer (aksen tema)
    draw_curve(
        1.3,
        0.0,
        1.0,
        (ar, ag, ab, if playing { 0.95 } else { 0.55 }),
        2.4,
    );
}

// ============================================================================
// 9. SYNCED LYRICS (Jumlah baris dinamis mengikuti tinggi widget + rata Kiri/Tengah/Kanan)
// ============================================================================

const MAX_LYRIC_SLOTS: usize = 11;

fn apply_label_align(lbl: &Label, align: LyricsAlign) {
    let (h, x, j) = match align {
        LyricsAlign::Left => (Align::Fill, 0.0, Justification::Left),
        LyricsAlign::Center => (Align::Fill, 0.5, Justification::Center),
        LyricsAlign::Right => (Align::Fill, 1.0, Justification::Right),
    };
    lbl.set_halign(h);
    lbl.set_xalign(x);
    lbl.set_justify(j);
}

/// Hitung jumlah baris lirik yang muat secara proporsional dari tinggi widget saat ini:
/// - Tinggi kecil (<= 88px): 1 baris (hanya baris aktif + sub-romaji opsional)
/// - Semakin ditarik tinggi: otomatis menampilkan 3, 5, 7, 9, hingga 11 baris!
pub(crate) fn lyrics_line_count_for_height(
    height_px: f64,
    is_card: bool,
    has_romaji_sub: bool,
) -> usize {
    let overhead = if is_card { 62.0 } else { 18.0 };
    let active_h = if is_card {
        if has_romaji_sub {
            58.0
        } else {
            44.0
        }
    } else if has_romaji_sub {
        64.0
    } else {
        42.0
    };
    let dim_line_h = if is_card { 36.0 } else { 30.0 };
    let avail = (height_px - overhead - active_h).max(0.0);
    let pairs = (avail / (2.0 * dim_line_h)).floor().clamp(0.0, 5.0) as usize;
    (1 + pairs * 2).min(MAX_LYRIC_SLOTS)
}

pub(crate) fn build_lyrics_face(
    style: u8,
    settings: Rc<RefCell<Settings>>,
    editing: Rc<Cell<bool>>,
    explicit_h: Rc<Cell<Option<i32>>>,
) -> (Box, Option<LiveBinding>) {
    let media_lease = MediaLease::acquire();
    let is_card = (style % 2) == 1;

    let root = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(if is_card { 6 } else { 4 })
        .width_request(340)
        .height_request(if is_card { 196 } else { 136 })
        .hexpand(true)
        .vexpand(true)
        .valign(Align::Fill)
        .halign(Align::Fill)
        .css_classes(if is_card {
            vec!["dw-card", "dw-lyrics-card"]
        } else {
            vec!["dw-lyrics-bare"]
        })
        .build();

    let badge_lbl = Label::builder()
        .label("LRC")
        .css_classes(["dw-lrc-badge"])
        .build();

    if is_card {
        let head = Box::new(Orientation::Horizontal, 8);
        head.append(
            &Image::builder()
                .icon_name("audio-x-generic-symbolic")
                .pixel_size(13)
                .css_classes(["dw-accent-icon"])
                .build(),
        );
        head.append(
            &Label::builder()
                .label("SYNCED LYRICS")
                .halign(Align::Start)
                .hexpand(true)
                .css_classes(["dw-eyebrow"])
                .build(),
        );
        head.append(&badge_lbl);
        root.append(&head);
    }

    let lines_box = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(if is_card { 4 } else { 3 })
        .hexpand(true)
        .vexpand(true)
        .valign(Align::Center)
        .halign(Align::Fill)
        .build();

    let mut line_labels: Vec<Label> = Vec::with_capacity(MAX_LYRIC_SLOTS);
    let mut sub_rom_labels: Vec<Label> = Vec::with_capacity(MAX_LYRIC_SLOTS);
    for _ in 0..MAX_LYRIC_SLOTS {
        let main_lbl = Label::builder()
            .label("")
            .hexpand(true)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .visible(false)
            .css_classes([if is_card {
                "dw-lyric-line"
            } else {
                "dw-lyric-bare-dim"
            }])
            .build();
        let sub_lbl = Label::builder()
            .label("")
            .hexpand(true)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .visible(false)
            .css_classes(["dw-lyric-bare-sub"])
            .build();
        lines_box.append(&main_lbl);
        lines_box.append(&sub_lbl);
        line_labels.push(main_lbl);
        sub_rom_labels.push(sub_lbl);
    }
    let lines_clip = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::External)
        .vscrollbar_policy(PolicyType::External)
        .propagate_natural_width(false)
        .propagate_natural_height(false)
        .kinetic_scrolling(false)
        .overflow(Overflow::Hidden)
        .hexpand(true)
        .vexpand(true)
        .can_target(false)
        .child(&lines_box)
        .css_classes(["dw-clip-scroll"])
        .build();
    root.append(&lines_clip);

    let root_ref = root.clone();
    let last_align: Cell<Option<LyricsAlign>> = Cell::new(None);
    let binding = LiveBinding {
        update: std::boxed::Box::new(move |_| {
            let _keep = &media_lease;
            let (script, align) = {
                let s = settings.borrow();
                (s.lyrics_script, s.lyrics_align)
            };
            if last_align.get() != Some(align) {
                last_align.set(Some(align));
                for slot in 0..MAX_LYRIC_SLOTS {
                    apply_label_align(&line_labels[slot], align);
                    apply_label_align(&sub_rom_labels[slot], align);
                }
            }
            if is_card {
                let btxt = match script {
                    LyricsScript::Original => "KANJI",
                    LyricsScript::Romaji => "ROMAJI",
                    LyricsScript::Both => "KANJI+ROM",
                };
                if badge_lbl.text().as_str() != btxt {
                    badge_lbl.set_label(btxt);
                }
            }

            // Tinggi efektif menentukan jumlah baris lirik secara langsung!
            let eff_h = explicit_h.get().map(|h| h as f64).unwrap_or_else(|| {
                let live = root_ref.height() as f64;
                if live > 36.0 {
                    live
                } else if is_card {
                    196.0
                } else {
                    126.0
                }
            });
            let visible_lines =
                lyrics_line_count_for_height(eff_h, is_card, script == LyricsScript::Both);
            let active_slot = visible_lines / 2;

            let snap = shared_media()
                .snap
                .lock()
                .map(|s| s.clone())
                .unwrap_or_default();

            let is_edit = editing.get();
            if snap.lyrics.is_empty() {
                for slot in 0..MAX_LYRIC_SLOTS {
                    let lbl = &line_labels[slot];
                    let sub = &sub_rom_labels[slot];
                    if sub.is_visible() {
                        sub.set_visible(false);
                    }
                    if slot == active_slot && (is_card || is_edit) {
                        let msg = if is_edit {
                            format!("♪ Lirik ({visible_lines} baris • tarik atas/bawah untuk ubah)")
                        } else if snap.track.title.is_empty() {
                            "Putar lagu untuk lirik tersinkron".to_string()
                        } else {
                            "Mencari lirik tersinkron...".to_string()
                        };
                        if lbl.text().as_str() != msg {
                            lbl.set_label(&msg);
                        }
                        if !lbl.is_visible() {
                            lbl.set_visible(true);
                        }
                        motion::set_class(lbl, "active", false);
                        if !is_card {
                            motion::set_class(lbl, "dw-lyric-bare-active", false);
                            motion::set_class(lbl, "dw-lyric-bare-hero", false);
                            motion::set_class(lbl, "dw-lyric-bare-dim", true);
                        }
                    } else if lbl.is_visible() {
                        lbl.set_visible(false);
                    }
                }
                return;
            }

            let extra_us = if snap.track.playing {
                snap.sampled_at
                    .map(|t| t.elapsed().as_micros() as i64)
                    .unwrap_or(0)
            } else {
                0
            };
            let pos_ms = (snap.track.position_us + extra_us) / 1000;
            let synced = snap
                .lyrics
                .first()
                .is_some_and(|l| l.time_ms < i64::MAX / 4);
            let cur_idx = if synced {
                snap.lyrics
                    .iter()
                    .rposition(|l| l.time_ms <= pos_ms + 250)
                    .unwrap_or(0)
            } else {
                0
            };

            let pick_main = |line: &LyricLine| -> String {
                match script {
                    LyricsScript::Romaji => format_lyric_for_script(line, LyricsScript::Romaji),
                    LyricsScript::Original | LyricsScript::Both => line.text.clone(),
                }
            };

            for slot in 0..MAX_LYRIC_SLOTS {
                let lbl = &line_labels[slot];
                let sub = &sub_rom_labels[slot];
                if slot >= visible_lines {
                    if lbl.is_visible() {
                        lbl.set_visible(false);
                    }
                    if sub.is_visible() {
                        sub.set_visible(false);
                    }
                    continue;
                }

                let rel = slot as isize - active_slot as isize;
                let target_idx = cur_idx as isize + rel;
                let is_active = rel == 0 && synced;

                if target_idx >= 0 && (target_idx as usize) < snap.lyrics.len() {
                    let line = &snap.lyrics[target_idx as usize];
                    let txt = pick_main(line);
                    if lbl.text().as_str() != txt {
                        lbl.set_label(&txt);
                    }
                    if !lbl.is_visible() {
                        lbl.set_visible(true);
                    }
                    if is_card {
                        motion::set_class(lbl, "active", is_active);
                    } else {
                        let single = visible_lines == 1;
                        motion::set_class(lbl, "dw-lyric-bare-hero", is_active && single);
                        motion::set_class(lbl, "dw-lyric-bare-active", is_active && !single);
                        motion::set_class(lbl, "dw-lyric-bare-dim", !is_active);
                    }

                    // Sub-baris Romaji tepat di bawah baris aktif saat mode `Keduanya`
                    if rel == 0 && script == LyricsScript::Both {
                        let rom = format_lyric_for_script(line, LyricsScript::Romaji);
                        let show_sub = !rom.is_empty() && rom != line.text;
                        if sub.is_visible() != show_sub {
                            sub.set_visible(show_sub);
                        }
                        if show_sub && sub.text().as_str() != rom {
                            sub.set_label(&rom);
                        }
                    } else if sub.is_visible() {
                        sub.set_visible(false);
                    }
                } else {
                    if lbl.is_visible() {
                        lbl.set_visible(false);
                    }
                    if sub.is_visible() {
                        sub.set_visible(false);
                    }
                }
            }
        }),
    };
    (root, Some(binding))
}

// ============================================================================
// Helpers
// ============================================================================

fn draw_rounded(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
    cr.new_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}

fn hex_rgb(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() < 6 {
        return (0.53, 0.75, 0.82);
    }
    let b = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(160) as f64 / 255.0;
    (b(0), b(2), b(4))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyrics_line_count_scales_with_widget_height() {
        assert_eq!(lyrics_line_count_for_height(64.0, false, false), 1);
        assert_eq!(lyrics_line_count_for_height(130.0, false, false), 3);
        assert_eq!(lyrics_line_count_for_height(200.0, false, false), 5);
        assert_eq!(lyrics_line_count_for_height(320.0, false, false), 9);
        assert_eq!(lyrics_line_count_for_height(420.0, false, false), 11);
        assert_eq!(lyrics_line_count_for_height(130.0, true, false), 1);
        assert_eq!(lyrics_line_count_for_height(200.0, true, false), 3);
    }
}
