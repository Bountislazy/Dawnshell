use super::monitor::read_uptime;
use crate::widgets::battery_popup::PowerProfile;
use gtk::gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use gtk::{gio, glib};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone)]
pub(super) struct MprisState {
    pub(super) bus_name: Option<String>,
    pub(super) playing: bool,
    pub(super) title: String,
    pub(super) artist: String,
    pub(super) art_url: Option<String>,
}

impl Default for MprisState {
    fn default() -> Self {
        Self {
            bus_name: None,
            playing: false,
            title: "Nothing playing".to_string(),
            artist: "Play something and it shows up here".to_string(),
            art_url: None,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct ControlSnapshot {
    pub(super) wifi_on: bool,
    pub(super) wifi_sub: String,
    pub(super) bt_available: bool,
    pub(super) bt_on: bool,
    pub(super) bt_sub: String,
    pub(super) airplane_on: bool,
    pub(super) power_profile: PowerProfile,
    pub(super) vol_pct: i32,
    pub(super) vol_muted: bool,
    pub(super) mic_pct: i32,
    pub(super) mic_muted: bool,
    pub(super) bright_pct: Option<i32>,
    pub(super) mpris: MprisState,
    pub(super) uptime: String,
}

pub(super) enum ControlCmd {
    Refresh(u64),
    ToggleWifi(u64, bool),
    ToggleBluetooth(u64, bool),
    ToggleAirplane(u64, bool),
    CyclePower(u64, PowerProfile),
    SetVolume(i32),
    SetMic(i32),
    SetBrightness(i32),
    MprisAction(u64, String, &'static str),
}

pub(super) fn read_control_snapshot() -> ControlSnapshot {
    let (wifi_on, wifi_sub) = read_wifi_state();
    let (bt_available, bt_on, bt_sub) = read_bluetooth_state();
    let airplane_on = !wifi_on && (!bt_available || !bt_on);
    let power_profile = Command::new("powerprofilesctl")
        .arg("get")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| PowerProfile::parse(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or(PowerProfile::Balanced);

    let (vol_pct, vol_muted) = read_wpctl_volume("@DEFAULT_AUDIO_SINK@");
    let (mic_pct, mic_muted) = read_wpctl_volume("@DEFAULT_AUDIO_SOURCE@");
    let bright_pct = read_backlight_percent();
    let mpris = read_mpris_state();

    ControlSnapshot {
        wifi_on,
        wifi_sub,
        bt_available,
        bt_on,
        bt_sub,
        airplane_on,
        power_profile,
        vol_pct,
        vol_muted,
        mic_pct,
        mic_muted,
        bright_pct,
        mpris,
        uptime: read_uptime(),
    }
}

fn read_wifi_state() -> (bool, String) {
    let enabled = Command::new("nmcli")
        .args(["radio", "wifi"])
        .output()
        .ok()
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "enabled");
    if !enabled {
        return (false, "Off".to_string());
    }
    let ssid = Command::new("nmcli")
        .args(["-t", "-f", "ACTIVE,SSID", "dev", "wifi"])
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .find_map(|l| l.strip_prefix("yes:"))
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "On".to_string());
    (true, ssid)
}

fn read_bluetooth_state() -> (bool, bool, String) {
    let has_adapter = fs::read_dir("/sys/class/bluetooth")
        .ok()
        .is_some_and(|mut rd| rd.next().is_some());
    if !has_adapter {
        return (false, false, "No adapter".to_string());
    }
    let powered = Command::new("bluetoothctl")
        .arg("show")
        .output()
        .ok()
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).contains("Powered: yes"));
    (
        true,
        powered,
        if powered { "On" } else { "Off" }.to_string(),
    )
}

fn read_wpctl_volume(target: &str) -> (i32, bool) {
    Command::new("wpctl")
        .args(["get-volume", target])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            let text = String::from_utf8_lossy(&o.stdout);
            let muted = text.contains("[MUTED]");
            let pct = text
                .split_whitespace()
                .nth(1)
                .and_then(|v| v.parse::<f32>().ok())
                .map(|v| (v * 100.0).round() as i32)
                .unwrap_or(0)
                .clamp(0, 100);
            (pct, muted)
        })
        .unwrap_or((0, true))
}

fn find_backlight() -> Option<(String, PathBuf)> {
    let entries = fs::read_dir("/sys/class/backlight").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        if path.join("brightness").is_file() && path.join("max_brightness").is_file() {
            return Some((name, path));
        }
    }
    None
}

fn read_backlight_percent() -> Option<i32> {
    let (_, path) = find_backlight()?;
    let cur: f64 = fs::read_to_string(path.join("brightness"))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    let max: f64 = fs::read_to_string(path.join("max_brightness"))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    if max <= 0.0 {
        return None;
    }
    Some(((cur / max) * 100.0).round().clamp(0.0, 100.0) as i32)
}

/// Cari object path sesi logind yang punya seat (sesi grafis).
/// Penting: shell yang di-restart lewat SSH berada di sesi tanpa seat,
/// sehingga `session/auto` ditolak logind ("Your session has no seat")
/// dan slider brightness tidak mengubah apa pun. Memanggil SetBrightness
/// pada object sesi grafis (seat0) tetap diizinkan untuk user yang sama.
fn seat_session_path(conn: &gio::DBusConnection) -> Option<String> {
    let reply = conn
        .call_sync(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
            "ListSessions",
            None,
            None,
            gio::DBusCallFlags::NONE,
            1000,
            gio::Cancellable::NONE,
        )
        .ok()?;
    let sessions = reply
        .child_value(0)
        .get::<Vec<(String, u32, String, String, String)>>()?;
    sessions
        .into_iter()
        .find(|(_, _, _, seat, _)| !seat.is_empty())
        .map(|(_, _, _, _, path)| path)
}

pub(super) fn set_backlight_percent(pct: i32) {
    let Some((name, path)) = find_backlight() else {
        return;
    };
    let Ok(max) = fs::read_to_string(path.join("max_brightness"))
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .ok_or(())
    else {
        return;
    };
    let target = ((max as f64 * pct.clamp(5, 100) as f64) / 100.0)
        .round()
        .clamp(1.0, max as f64) as u32;

    // Jalur tercepat: tulis sysfs langsung bila izin udev mengizinkan.
    if fs::write(path.join("brightness"), target.to_string()).is_ok() {
        return;
    }
    // Jalur logind pada sesi grafis (seat), bukan session/auto.
    if let Ok(conn) = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE) {
        let session = seat_session_path(&conn)
            .unwrap_or_else(|| "/org/freedesktop/login1/session/auto".to_string());
        let args = ("backlight", name.as_str(), target).to_variant();
        let _ = conn.call_sync(
            Some("org.freedesktop.login1"),
            session.as_str(),
            "org.freedesktop.login1.Session",
            "SetBrightness",
            Some(&args),
            None,
            gio::DBusCallFlags::NONE,
            1000,
            gio::Cancellable::NONE,
        );
    }
}

fn read_mpris_state() -> MprisState {
    let Ok(conn) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
        return MprisState::default();
    };
    let Ok(reply) = conn.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "ListNames",
        None,
        None,
        gio::DBusCallFlags::NONE,
        600,
        gio::Cancellable::NONE,
    ) else {
        return MprisState::default();
    };

    let Some(names_var) = reply.child_value(0).get::<Vec<String>>() else {
        return MprisState::default();
    };

    let players: Vec<String> = names_var
        .into_iter()
        .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
        .collect();

    let mut fallback: Option<MprisState> = None;
    for bus in players {
        let status = get_mpris_prop(&conn, &bus, "PlaybackStatus")
            .and_then(|v| v.get::<String>())
            .unwrap_or_default();
        let playing = status == "Playing";

        let (title, artist, art_url) = get_mpris_prop(&conn, &bus, "Metadata")
            .map(|v| parse_mpris_metadata(&v))
            .unwrap_or_default();

        // Jika URL gambar berupa http/https, cache lokal di worker thread agar UI tidak nge-lag
        let resolved_art = art_url.and_then(|u| resolve_art_to_local_path(&u));

        let state = MprisState {
            bus_name: Some(bus),
            playing,
            title: if title.is_empty() {
                "Media aktif".to_string()
            } else {
                title
            },
            artist: if artist.is_empty() {
                if playing {
                    "Sedang diputar".to_string()
                } else {
                    "Dijeda".to_string()
                }
            } else {
                artist
            },
            art_url: resolved_art,
        };

        if playing {
            return state;
        }
        if fallback.is_none() {
            fallback = Some(state);
        }
    }

    fallback.unwrap_or_default()
}

fn get_mpris_prop(conn: &gio::DBusConnection, bus: &str, prop: &str) -> Option<glib::Variant> {
    let args = ("org.mpris.MediaPlayer2.Player", prop).to_variant();
    let reply = conn
        .call_sync(
            Some(bus),
            "/org/mpris/MediaPlayer2",
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&args),
            None,
            gio::DBusCallFlags::NONE,
            500,
            gio::Cancellable::NONE,
        )
        .ok()?;
    reply.child_value(0).get::<glib::Variant>()
}

fn parse_mpris_metadata(meta: &glib::Variant) -> (String, String, Option<String>) {
    let mut title = String::new();
    let mut artist = String::new();
    let mut art_url: Option<String> = None;
    let n = meta.n_children();
    for i in 0..n {
        let entry = meta.child_value(i);
        if entry.n_children() < 2 {
            continue;
        }
        let Some(key) = entry.child_value(0).get::<String>() else {
            continue;
        };
        let Some(val) = entry.child_value(1).get::<glib::Variant>() else {
            continue;
        };
        if key == "xesam:title" {
            if let Some(t) = val.get::<String>() {
                title = t;
            }
        } else if key == "xesam:artist" {
            if let Some(arr) = val.get::<Vec<String>>() {
                artist = arr.join(", ");
            }
        } else if key == "mpris:artUrl" {
            if let Some(u) = val.get::<String>() {
                if !u.trim().is_empty() {
                    art_url = Some(u);
                }
            }
        }
    }
    (title, artist, art_url)
}

fn resolve_art_to_local_path(url: &str) -> Option<String> {
    if let Some(rest) = url.strip_prefix("file://") {
        let file = gio::File::for_uri(url);
        if let Some(p) = file.path() {
            if p.exists() {
                return Some(p.to_string_lossy().to_string());
            }
        }
        let decoded = rest.replace("%20", " ");
        if Path::new(&decoded).exists() {
            return Some(decoded);
        }
        return None;
    }
    if url.starts_with("http://") || url.starts_with("https://") {
        let hash = url
            .bytes()
            .fold(14695981039346656037u64, |acc, b| acc.wrapping_mul(1099511628211) ^ b as u64);
        let cache_path = format!("/tmp/dawnshell-art-{hash:x}");
        if Path::new(&cache_path).exists() {
            return Some(cache_path);
        }
        let ok = Command::new("curl")
            .args(["-fsSL", "--max-time", "4", "-o", &cache_path, url])
            .status()
            .is_ok_and(|s| s.success());
        if ok && Path::new(&cache_path).exists() {
            return Some(cache_path);
        }
        let _ = fs::remove_file(&cache_path);
        return None;
    }
    if Path::new(url).exists() {
        return Some(url.to_string());
    }
    None
}

pub(super) fn load_album_art_pixbuf(path: &str, size: i32) -> Option<Pixbuf> {
    Pixbuf::from_file_at_scale(path, size, size, true).ok()
}

pub(super) fn call_mpris_method(bus: &str, method: &str) {
    let Ok(conn) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
        return;
    };
    let iface = if method == "Raise" {
        "org.mpris.MediaPlayer2"
    } else {
        "org.mpris.MediaPlayer2.Player"
    };
    let _ = conn.call_sync(
        Some(bus),
        "/org/mpris/MediaPlayer2",
        iface,
        method,
        None,
        None,
        gio::DBusCallFlags::NONE,
        600,
        gio::Cancellable::NONE,
    );
}


pub(super) fn toggle_dnd_daemon(on: bool) {
    let _ = Command::new("makoctl")
        .args(["mode", if on { "-a" } else { "-r" }, "do-not-disturb"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let _ = Command::new("dunstctl")
        .args(["set-paused", if on { "true" } else { "false" }])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

pub(super) fn toggle_night_light(on: bool) {
    if on {
        let _ = Command::new("wlsunset")
            .args(["-T", "4500"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    } else {
        let _ = Command::new("pkill")
            .args(["-x", "wlsunset"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

pub(super) fn lock_session() {
    for (bin, args) in [
        ("dawnshell-ctl", &["lock"][..]),
        ("hyprlock", &[][..]),
        ("swaylock", &[][..]),
        ("loginctl", &["lock-session"][..]),
    ] {
        if Command::new(bin)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
        {
            return;
        }
    }
}


pub(super) fn spawn_detached(bin: &str, args: &[&str]) {
    let _ = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}
