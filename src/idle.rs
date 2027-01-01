//! Manajemen layar & daya native Wayland (`ext_idle_notifier_v1`) untuk DawnShell.
//!
//! Fitur:
//! - Mendukung dua profil daya terpisah: **Mengisi Daya (Charging / AC)** dan **Baterai (On Battery)**
//! - Timer terpisah untuk **Dim Screen (redup layar)** dan **Sleep (suspend)** pada tiap mode daya
//! - Opsi **`keep_awake_on_charging`**: tetap menyala terus saat terhubung ke charger (mengabaikan
//!   timer dim & sleep charging, memulihkan kecerahan bila sebelumnya redup, serta menahan idle logind)
//! - Sinkron dengan tombol manual **Stay awake** di Control Center
//! - **100% native Wayland wire protocol** (tanpa dependensi eksternal `swayidle` / crate tambahan),
//!   event-driven via POSIX `poll(2)` pada 1 thread ringan sehingga tidak pernah memblokir GTK4.

use crate::settings::Settings;
use std::fs;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerMode {
    Charging,
    OnBattery,
}

impl PowerMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Charging => "Mengisi Daya (AC)",
            Self::OnBattery => "Baterai",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdleConfig {
    pub dim_battery_secs: u32,
    pub sleep_battery_secs: u32,
    pub dim_charging_secs: u32,
    pub sleep_charging_secs: u32,
    pub keep_awake_on_charging: bool,
    pub dim_percent: u8,
}

impl From<&Settings> for IdleConfig {
    fn from(s: &Settings) -> Self {
        Self {
            dim_battery_secs: s.screen_dim_battery_secs,
            sleep_battery_secs: s.screen_sleep_battery_secs,
            dim_charging_secs: s.screen_dim_charging_secs,
            sleep_charging_secs: s.screen_sleep_charging_secs,
            keep_awake_on_charging: s.keep_awake_on_charging,
            dim_percent: s.screen_dim_percent.clamp(5, 50),
        }
    }
}

/// Hasil timeout efektif (dalam detik) yang sedang berlaku berdasarkan mode daya & opsi keep awake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectiveTimeouts {
    pub dim_secs: Option<u32>,
    pub sleep_secs: Option<u32>,
    pub inhibited_by_charging: bool,
}

pub fn effective_timeouts(
    cfg: IdleConfig,
    power: PowerMode,
    manual_stay_awake: bool,
) -> EffectiveTimeouts {
    if manual_stay_awake {
        return EffectiveTimeouts {
            dim_secs: None,
            sleep_secs: None,
            inhibited_by_charging: false,
        };
    }

    match power {
        PowerMode::Charging => {
            if cfg.keep_awake_on_charging {
                EffectiveTimeouts {
                    dim_secs: None,
                    sleep_secs: None,
                    inhibited_by_charging: true,
                }
            } else {
                normalize_pair(cfg.dim_charging_secs, cfg.sleep_charging_secs, false)
            }
        }
        PowerMode::OnBattery => normalize_pair(cfg.dim_battery_secs, cfg.sleep_battery_secs, false),
    }
}

fn normalize_pair(dim_raw: u32, sleep_raw: u32, inhibited_by_charging: bool) -> EffectiveTimeouts {
    let sleep_secs = (sleep_raw > 0).then_some(sleep_raw);
    let dim_secs = match (dim_raw > 0, sleep_secs) {
        (false, _) => None,
        (true, Some(sl)) if dim_raw >= sl => None, // Jangan redup tepat/setelah jadwal sleep
        (true, _) => Some(dim_raw),
    };
    EffectiveTimeouts {
        dim_secs,
        sleep_secs,
        inhibited_by_charging,
    }
}

/// Format durasi detik menjadi teks ringkas Bahasa Indonesia (mis. `30 dtk`, `3 mnt`, `1 jam`, `Nonaktif`).
pub fn format_timeout_label(secs: u32) -> String {
    if secs == 0 {
        "Nonaktif".to_string()
    } else if secs < 60 {
        format!("{secs} dtk")
    } else if secs % 3600 == 0 {
        format!("{} jam", secs / 3600)
    } else if secs % 60 == 0 {
        format!("{} mnt", secs / 60)
    } else {
        format!("{}m {}d", secs / 60, secs % 60)
    }
}

/// Ringkasan kebijakan aktif untuk ditampilkan di Settings (status live).
pub fn describe_effective_policy(s: &Settings, power: PowerMode) -> String {
    let manual = STATE
        .get()
        .and_then(|st| st.inner.lock().ok().map(|g| g.manual_stay_awake))
        .unwrap_or(false);
    let eff = effective_timeouts(IdleConfig::from(s), power, manual);
    if manual {
        return "Stay Awake manual aktif (Control Center)".to_string();
    }
    if eff.inhibited_by_charging {
        return "Keep Awake aktif saat mengisi daya".to_string();
    }
    let dim = eff
        .dim_secs
        .map(format_timeout_label)
        .unwrap_or_else(|| "Off".to_string());
    let slp = eff
        .sleep_secs
        .map(format_timeout_label)
        .unwrap_or_else(|| "Off".to_string());
    format!("Redup {dim} • Sleep {slp}")
}

/// Deteksi status daya saat ini dari `/sys/class/power_supply/*`.
///
/// Menangani laptop yang sedang dicas (termasuk status `Full` atau batas charge `Not charging`
/// saat kabel AC tetap terpasang) maupun PC desktop tanpa baterai.
pub fn current_power_mode() -> PowerMode {
    detect_power_mode_in(Path::new("/sys/class/power_supply"))
}

fn detect_power_mode_in(root: &Path) -> PowerMode {
    let Ok(entries) = fs::read_dir(root) else {
        return PowerMode::Charging;
    };

    let mut mains_seen = false;
    let mut mains_online = false;
    let mut battery_seen = false;
    let mut battery_discharging = false;

    for entry in entries.flatten() {
        let dir = entry.path();
        let kind = fs::read_to_string(dir.join("type"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();

        match kind.as_str() {
            "Mains" | "USB" | "USB_PD" | "USB_DCP" | "USB_CDP" | "USB_ACA" => {
                mains_seen = true;
                if let Ok(online) = fs::read_to_string(dir.join("online")) {
                    if online.trim() == "1" {
                        mains_online = true;
                    }
                }
            }
            "Battery" => {
                // Abaikan baterai periferal (mouse/keyboard/stylus) yang scope-nya "Device"
                let scope = fs::read_to_string(dir.join("scope"))
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default();
                if scope.eq_ignore_ascii_case("Device") {
                    continue;
                }
                battery_seen = true;
                if let Ok(status) = fs::read_to_string(dir.join("status")) {
                    if status.trim().eq_ignore_ascii_case("Discharging") {
                        battery_discharging = true;
                    }
                }
            }
            _ => {}
        }
    }

    if mains_seen {
        if mains_online {
            PowerMode::Charging
        } else {
            PowerMode::OnBattery
        }
    } else if battery_seen {
        if battery_discharging {
            PowerMode::OnBattery
        } else {
            PowerMode::Charging
        }
    } else {
        // Desktop PC tanpa baterai -> selalu dianggap daya AC
        PowerMode::Charging
    }
}

struct SharedState {
    config: IdleConfig,
    manual_stay_awake: bool,
}

struct IdleHandle {
    inner: Mutex<SharedState>,
    wake_tx: Mutex<UnixStream>,
}

static STATE: OnceLock<IdleHandle> = OnceLock::new();

/// Jalankan manajer idle & layar DawnShell (dipanggil sekali saat startup).
pub fn init(settings: &Settings) {
    let initial = IdleConfig::from(settings);
    if let Some(handle) = STATE.get() {
        if let Ok(mut g) = handle.inner.lock() {
            g.config = initial;
        }
        notify_worker(handle);
        return;
    }

    let Ok((wake_rx, wake_tx)) = UnixStream::pair() else {
        return;
    };
    let _ = wake_rx.set_nonblocking(true);
    let _ = wake_tx.set_nonblocking(true);

    let handle = IdleHandle {
        inner: Mutex::new(SharedState {
            config: initial,
            manual_stay_awake: false,
        }),
        wake_tx: Mutex::new(wake_tx),
    };

    if STATE.set(handle).is_ok() {
        let _ = thread::Builder::new()
            .name("dawnshell-idle".to_string())
            .spawn(move || worker_loop(wake_rx));
    }
}

/// Perbarui konfigurasi dim/sleep/keep-awake secara instan tanpa restart shell.
pub fn apply_settings(settings: &Settings) {
    let next = IdleConfig::from(settings);
    if let Some(handle) = STATE.get() {
        if let Ok(mut g) = handle.inner.lock() {
            if g.config == next {
                return;
            }
            g.config = next;
        }
        notify_worker(handle);
    } else {
        init(settings);
    }
}

/// Sinkronkan toggle manual "Stay awake" dari Control Center.
pub fn set_manual_stay_awake(active: bool) {
    if let Some(handle) = STATE.get() {
        if let Ok(mut g) = handle.inner.lock() {
            if g.manual_stay_awake == active {
                return;
            }
            g.manual_stay_awake = active;
        }
        notify_worker(handle);
    }
}

fn notify_worker(handle: &IdleHandle) {
    if let Ok(mut tx) = handle.wake_tx.lock() {
        let _ = tx.write_all(&[1u8]);
    }
}

fn read_snapshot() -> (IdleConfig, bool) {
    STATE
        .get()
        .and_then(|h| h.inner.lock().ok().map(|g| (g.config, g.manual_stay_awake)))
        .unwrap_or((
            IdleConfig {
                dim_battery_secs: 180,
                sleep_battery_secs: 600,
                dim_charging_secs: 300,
                sleep_charging_secs: 1200,
                keep_awake_on_charging: false,
                dim_percent: 15,
            },
            false,
        ))
}

// ==============================================================================
// POSIX poll(2) FFI minimal (tanpa crate eksternal)
// ==============================================================================
#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

const POLLIN: i16 = 0x0001;
const POLLERR: i16 = 0x0008;
const POLLHUP: i16 = 0x0010;

extern "C" {
    fn poll(fds: *mut PollFd, nfds: usize, timeout: i32) -> i32;
}

// ==============================================================================
// Wayland wire client minimal untuk `ext_idle_notifier_v1`
// ==============================================================================
const WL_DISPLAY_ID: u32 = 1;
const WL_REGISTRY_ID: u32 = 2;
const WL_SYNC_CB_ID: u32 = 3;
const WL_SEAT_ID: u32 = 4;
const EXT_IDLE_NOTIFIER_ID: u32 = 5;

struct WaylandIdleClient {
    stream: UnixStream,
    read_buf: Vec<u8>,
    next_id: u32,
    free_ids: Vec<u32>,
    dim_notif_id: Option<u32>,
    sleep_notif_id: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IdleEvent {
    DimIdled,
    DimResumed,
    SleepIdled,
    SleepResumed,
}

impl WaylandIdleClient {
    fn connect() -> Option<Self> {
        let sock_path = wayland_socket_path()?;
        let mut stream = UnixStream::connect(&sock_path).ok()?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));

        // wl_display.get_registry(new_id=2) + wl_display.sync(new_id=3)
        send_wl_msg(&mut stream, WL_DISPLAY_ID, 1, &WL_REGISTRY_ID.to_ne_bytes()).ok()?;
        send_wl_msg(&mut stream, WL_DISPLAY_ID, 0, &WL_SYNC_CB_ID.to_ne_bytes()).ok()?;

        let mut read_buf = Vec::with_capacity(4096);
        let mut seat_global: Option<(u32, u32)> = None;
        let mut idle_global: Option<(u32, u32)> = None;
        let mut synced = false;

        let mut tmp = [0u8; 4096];
        while !synced {
            let n = stream.read(&mut tmp).ok()?;
            if n == 0 {
                return None;
            }
            read_buf.extend_from_slice(&tmp[..n]);
            while let Some((oid, op, payload)) = pop_wl_packet(&mut read_buf) {
                if oid == WL_REGISTRY_ID && op == 0 {
                    if let Some((name, iface, ver)) = parse_registry_global(&payload) {
                        if iface == "wl_seat" && seat_global.is_none() {
                            seat_global = Some((name, ver.min(1)));
                        } else if iface == "ext_idle_notifier_v1" && idle_global.is_none() {
                            idle_global = Some((name, ver.min(1)));
                        }
                    }
                } else if oid == WL_SYNC_CB_ID && op == 0 {
                    synced = true;
                }
            }
        }

        let (seat_name, seat_ver) = seat_global?;
        let (idle_name, idle_ver) = idle_global?;

        // Bind wl_seat -> 4, ext_idle_notifier_v1 -> 5
        let seat_bind = encode_registry_bind(seat_name, "wl_seat", seat_ver, WL_SEAT_ID);
        let idle_bind = encode_registry_bind(
            idle_name,
            "ext_idle_notifier_v1",
            idle_ver,
            EXT_IDLE_NOTIFIER_ID,
        );
        send_wl_msg(&mut stream, WL_REGISTRY_ID, 0, &seat_bind).ok()?;
        send_wl_msg(&mut stream, WL_REGISTRY_ID, 0, &idle_bind).ok()?;

        let _ = stream.set_read_timeout(None);
        let _ = stream.set_nonblocking(true);

        Some(Self {
            stream,
            read_buf,
            // ID client Wayland wajib berurutan tanpa celah setelah EXT_IDLE_NOTIFIER_ID (5)
            next_id: EXT_IDLE_NOTIFIER_ID + 1,
            free_ids: Vec::new(),
            dim_notif_id: None,
            sleep_notif_id: None,
        })
    }

    fn alloc_id(&mut self) -> u32 {
        if let Some(reused) = self.free_ids.pop() {
            return reused;
        }
        let id = self.next_id;
        self.next_id = id.saturating_add(1);
        id
    }

    fn clear_notifications(&mut self) -> std::io::Result<()> {
        if let Some(id) = self.dim_notif_id.take() {
            // ext_idle_notification_v1::destroy (opcode 0)
            send_wl_msg(&mut self.stream, id, 0, &[])?;
        }
        if let Some(id) = self.sleep_notif_id.take() {
            send_wl_msg(&mut self.stream, id, 0, &[])?;
        }
        Ok(())
    }

    fn configure(&mut self, eff: EffectiveTimeouts) -> std::io::Result<()> {
        self.clear_notifications()?;

        if let Some(dim_s) = eff.dim_secs {
            let id = self.alloc_id();
            let timeout_ms = dim_s.saturating_mul(1000).max(1000);
            let mut payload = Vec::with_capacity(12);
            payload.extend_from_slice(&id.to_ne_bytes());
            payload.extend_from_slice(&timeout_ms.to_ne_bytes());
            payload.extend_from_slice(&WL_SEAT_ID.to_ne_bytes());
            // ext_idle_notifier_v1::get_idle_notification (opcode 1)
            send_wl_msg(&mut self.stream, EXT_IDLE_NOTIFIER_ID, 1, &payload)?;
            self.dim_notif_id = Some(id);
        }

        if let Some(sleep_s) = eff.sleep_secs {
            let id = self.alloc_id();
            let timeout_ms = sleep_s.saturating_mul(1000).max(1000);
            let mut payload = Vec::with_capacity(12);
            payload.extend_from_slice(&id.to_ne_bytes());
            payload.extend_from_slice(&timeout_ms.to_ne_bytes());
            payload.extend_from_slice(&WL_SEAT_ID.to_ne_bytes());
            send_wl_msg(&mut self.stream, EXT_IDLE_NOTIFIER_ID, 1, &payload)?;
            self.sleep_notif_id = Some(id);
        }

        Ok(())
    }

    /// Membaca paket Wayland yang tersedia (non-blocking). Mengembalikan `Err` jika koneksi putus.
    fn drain_events(&mut self, out: &mut Vec<IdleEvent>) -> Result<(), ()> {
        let mut tmp = [0u8; 4096];
        loop {
            match self.stream.read(&mut tmp) {
                Ok(0) => return Err(()),
                Ok(n) => self.read_buf.extend_from_slice(&tmp[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => return Err(()),
            }
        }

        while let Some((oid, op, payload)) = pop_wl_packet(&mut self.read_buf) {
            if Some(oid) == self.dim_notif_id {
                match op {
                    0 => out.push(IdleEvent::DimIdled),
                    1 => out.push(IdleEvent::DimResumed),
                    _ => {}
                }
            } else if Some(oid) == self.sleep_notif_id {
                match op {
                    0 => out.push(IdleEvent::SleepIdled),
                    1 => out.push(IdleEvent::SleepResumed),
                    _ => {}
                }
            } else if oid == WL_DISPLAY_ID && op == 1 {
                // wl_display::delete_id -> daur ulang ID yang sudah dihapus server
                if payload.len() >= 4 {
                    let deleted =
                        u32::from_ne_bytes([payload[0], payload[1], payload[2], payload[3]]);
                    if deleted > EXT_IDLE_NOTIFIER_ID {
                        self.free_ids.push(deleted);
                    }
                }
            } else if oid == WL_DISPLAY_ID && op == 0 {
                // wl_display::error -> log agar mudah didiagnosis lalu sambung ulang
                if payload.len() >= 12 {
                    let eo = u32::from_ne_bytes([payload[0], payload[1], payload[2], payload[3]]);
                    let ec = u32::from_ne_bytes([payload[4], payload[5], payload[6], payload[7]]);
                    let sl = u32::from_ne_bytes([payload[8], payload[9], payload[10], payload[11]])
                        as usize;
                    let msg = if sl > 1 && payload.len() >= 12 + sl - 1 {
                        String::from_utf8_lossy(&payload[12..12 + sl - 1]).into_owned()
                    } else {
                        String::new()
                    };
                    eprintln!("[DawnShell idle] wl_display error obj={eo} code={ec}: {msg}");
                }
                return Err(());
            }
        }
        Ok(())
    }
}

fn wayland_socket_path() -> Option<PathBuf> {
    let disp = std::env::var("WAYLAND_DISPLAY").ok()?;
    if disp.is_empty() {
        return None;
    }
    let p = PathBuf::from(&disp);
    if p.is_absolute() {
        return Some(p);
    }
    let xdg = std::env::var("XDG_RUNTIME_DIR").ok()?;
    Some(PathBuf::from(xdg).join(disp))
}

fn send_wl_msg(stream: &mut UnixStream, oid: u32, op: u16, payload: &[u8]) -> std::io::Result<()> {
    let total_len = 8 + payload.len();
    let header_word2 = ((total_len as u32) << 16) | (op as u32);
    let mut pkt = Vec::with_capacity(total_len);
    pkt.extend_from_slice(&oid.to_ne_bytes());
    pkt.extend_from_slice(&header_word2.to_ne_bytes());
    pkt.extend_from_slice(payload);
    stream.write_all(&pkt)
}

fn encode_wl_string(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let len_with_nul = bytes.len() + 1;
    let padded = (len_with_nul + 3) & !3;
    let mut out = Vec::with_capacity(4 + padded);
    out.extend_from_slice(&(len_with_nul as u32).to_ne_bytes());
    out.extend_from_slice(bytes);
    out.resize(4 + padded, 0);
    out
}

fn encode_registry_bind(name: u32, iface: &str, version: u32, new_id: u32) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&name.to_ne_bytes());
    out.extend_from_slice(&encode_wl_string(iface));
    out.extend_from_slice(&version.to_ne_bytes());
    out.extend_from_slice(&new_id.to_ne_bytes());
    out
}

fn pop_wl_packet(buf: &mut Vec<u8>) -> Option<(u32, u16, Vec<u8>)> {
    if buf.len() < 8 {
        return None;
    }
    let oid = u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]);
    let szop = u32::from_ne_bytes([buf[4], buf[5], buf[6], buf[7]]);
    let sz = (szop >> 16) as usize;
    let op = (szop & 0xffff) as u16;
    if sz < 8 || buf.len() < sz {
        return None;
    }
    let payload = buf[8..sz].to_vec();
    buf.drain(..sz);
    Some((oid, op, payload))
}

fn parse_registry_global(payload: &[u8]) -> Option<(u32, String, u32)> {
    if payload.len() < 8 {
        return None;
    }
    let name = u32::from_ne_bytes([payload[0], payload[1], payload[2], payload[3]]);
    let slen = u32::from_ne_bytes([payload[4], payload[5], payload[6], payload[7]]) as usize;
    if slen == 0 {
        return None;
    }
    let padded = (slen + 3) & !3;
    if payload.len() < 8 + padded + 4 {
        return None;
    }
    let iface = std::str::from_utf8(&payload[8..8 + slen - 1])
        .ok()?
        .to_string();
    let v_off = 8 + padded;
    let ver = u32::from_ne_bytes([
        payload[v_off],
        payload[v_off + 1],
        payload[v_off + 2],
        payload[v_off + 3],
    ]);
    Some((name, iface, ver))
}

// ==============================================================================
// Dim Screen (backlight) & Sleep (systemd / elogind)
// ==============================================================================
struct BacklightState {
    saved_raw: Option<u32>,
}

impl BacklightState {
    fn new() -> Self {
        Self { saved_raw: None }
    }

    fn dim(&mut self, target_percent: u8) {
        if self.saved_raw.is_some() {
            return;
        }
        let Some((cur, max)) = read_backlight_raw() else {
            return;
        };
        if max == 0 {
            return;
        }
        let pct = target_percent.clamp(5, 50) as u64;
        let target = ((max as u64 * pct) / 100).max(1) as u32;
        if cur <= target {
            // Layar sudah lebih redup dari target: jangan diterangkan
            return;
        }

        self.saved_raw = Some(cur);
        // Transisi redup halus 4 langkah singkat (~120ms) agar nyaman di mata
        const STEPS: u32 = 4;
        for step in 1..=STEPS {
            let val = cur - ((cur - target) * step / STEPS);
            set_backlight_raw(val.max(1));
            if step < STEPS {
                thread::sleep(Duration::from_millis(30));
            }
        }
    }

    fn restore(&mut self) {
        if let Some(prev) = self.saved_raw.take() {
            set_backlight_raw(prev);
        }
    }
}

impl Drop for BacklightState {
    fn drop(&mut self) {
        self.restore();
    }
}

fn read_backlight_raw() -> Option<(u32, u32)> {
    // Prioritas baca langsung sysfs (0 subprocess)
    if let Ok(entries) = fs::read_dir("/sys/class/backlight") {
        for entry in entries.flatten() {
            let dir = entry.path();
            let cur = fs::read_to_string(dir.join("brightness"))
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok());
            let max = fs::read_to_string(dir.join("max_brightness"))
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok());
            if let (Some(c), Some(m)) = (cur, max) {
                if m > 0 {
                    return Some((c, m));
                }
            }
        }
    }
    // Fallback `brightnessctl`
    let cur = Command::new("brightnessctl")
        .arg("g")
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse::<u32>()
                .ok()
        })?;
    let max = Command::new("brightnessctl")
        .arg("m")
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse::<u32>()
                .ok()
        })?;
    Some((cur, max))
}

fn set_backlight_raw(val: u32) {
    let _ = Command::new("brightnessctl")
        .args(["-q", "set", &val.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn trigger_system_sleep() {
    if Path::new("/run/systemd/system").exists() {
        let _ = Command::new("systemctl")
            .arg("suspend")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    } else {
        let _ = Command::new("loginctl")
            .arg("suspend")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    // Pastikan layar kembali menyala saat bangun dari sleep
    let _ = Command::new("umbriel")
        .args(["msg", "dpms-on"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

struct ChargingInhibitor {
    child: Option<Child>,
}

impl ChargingInhibitor {
    fn new() -> Self {
        Self { child: None }
    }

    fn set_active(&mut self, active: bool) {
        if active {
            if self.child.is_none() {
                self.child = Command::new("systemd-inhibit")
                    .args([
                        "--what=idle",
                        "--who=DawnShell",
                        "--why=Keep awake while charging",
                        "sleep",
                        "infinity",
                    ])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .ok();
            }
        } else if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for ChargingInhibitor {
    fn drop(&mut self) {
        self.set_active(false);
    }
}

// ==============================================================================
// Worker Thread Utama (event-driven via poll)
// ==============================================================================
fn worker_loop(mut wake_rx: UnixStream) {
    let mut backlight = BacklightState::new();
    let mut charging_inhibit = ChargingInhibitor::new();
    let mut events = Vec::new();

    loop {
        let Some(mut client) = WaylandIdleClient::connect() else {
            // Compositor mungkin belum siap: tunggu sebentar lalu coba lagi
            thread::sleep(Duration::from_secs(3));
            continue;
        };

        let mut last_applied: Option<EffectiveTimeouts> = None;

        loop {
            let (cfg, manual_awake) = read_snapshot();
            let power = current_power_mode();
            let eff = effective_timeouts(cfg, power, manual_awake);

            charging_inhibit.set_active(eff.inhibited_by_charging);

            if last_applied != Some(eff) {
                // Jika dim dimatikan atau keep-awake aktif saat sedang redup -> segera pulihkan layar
                if eff.dim_secs.is_none() {
                    backlight.restore();
                }
                if client.configure(eff).is_err() {
                    break;
                }
                last_applied = Some(eff);
            }

            let mut fds = [
                PollFd {
                    fd: client.stream.as_raw_fd(),
                    events: POLLIN,
                    revents: 0,
                },
                PollFd {
                    fd: wake_rx.as_raw_fd(),
                    events: POLLIN,
                    revents: 0,
                },
            ];

            // Timeout 3 detik untuk mendeteksi colok/cabut charger tanpa subprocess
            let ret = unsafe { poll(fds.as_mut_ptr(), fds.len(), 3000) };
            if ret < 0 {
                thread::sleep(Duration::from_millis(250));
                continue;
            }

            if (fds[1].revents & POLLIN) != 0 {
                let mut drain = [0u8; 64];
                while wake_rx.read(&mut drain).is_ok_and(|n| n > 0) {}
            }

            if (fds[0].revents & (POLLERR | POLLHUP)) != 0 {
                backlight.restore();
                break;
            }

            if (fds[0].revents & POLLIN) != 0 {
                events.clear();
                if client.drain_events(&mut events).is_err() {
                    backlight.restore();
                    break;
                }
                for ev in events.drain(..) {
                    match ev {
                        IdleEvent::DimIdled => {
                            // Validasi ulang mode daya tepat sebelum meredupkan layar
                            let (c, m) = read_snapshot();
                            let cur_eff = effective_timeouts(c, current_power_mode(), m);
                            if cur_eff.dim_secs.is_some() {
                                backlight.dim(c.dim_percent);
                            }
                        }
                        IdleEvent::DimResumed | IdleEvent::SleepResumed => {
                            backlight.restore();
                        }
                        IdleEvent::SleepIdled => {
                            let (c, m) = read_snapshot();
                            let cur_eff = effective_timeouts(c, current_power_mode(), m);
                            if cur_eff.sleep_secs.is_some() {
                                trigger_system_sleep();
                                // Setelah bangun: pulihkan kecerahan & mulai ulang siklus timer agar tidak re-sleep
                                backlight.restore();
                                last_applied = None;
                            }
                        }
                    }
                }
            }
        }

        // Sambung ulang setelah jeda singkat bila socket Wayland terputus
        thread::sleep(Duration::from_secs(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_cfg() -> IdleConfig {
        IdleConfig {
            dim_battery_secs: 120,
            sleep_battery_secs: 600,
            dim_charging_secs: 300,
            sleep_charging_secs: 1200,
            keep_awake_on_charging: false,
            dim_percent: 15,
        }
    }

    #[test]
    fn separate_timeouts_for_battery_and_charging() {
        let cfg = sample_cfg();
        let bat = effective_timeouts(cfg, PowerMode::OnBattery, false);
        assert_eq!(bat.dim_secs, Some(120));
        assert_eq!(bat.sleep_secs, Some(600));
        assert!(!bat.inhibited_by_charging);

        let chg = effective_timeouts(cfg, PowerMode::Charging, false);
        assert_eq!(chg.dim_secs, Some(300));
        assert_eq!(chg.sleep_secs, Some(1200));
        assert!(!chg.inhibited_by_charging);
    }

    #[test]
    fn keep_awake_on_charging_only_affects_charging_mode() {
        let mut cfg = sample_cfg();
        cfg.keep_awake_on_charging = true;

        let chg = effective_timeouts(cfg, PowerMode::Charging, false);
        assert_eq!(chg.dim_secs, None);
        assert_eq!(chg.sleep_secs, None);
        assert!(chg.inhibited_by_charging);

        // Saat dicabut (on battery), timer baterai tetap berlaku penuh
        let bat = effective_timeouts(cfg, PowerMode::OnBattery, false);
        assert_eq!(bat.dim_secs, Some(120));
        assert_eq!(bat.sleep_secs, Some(600));
        assert!(!bat.inhibited_by_charging);
    }

    #[test]
    fn manual_stay_awake_overrides_both_power_modes() {
        let cfg = sample_cfg();
        for mode in [PowerMode::Charging, PowerMode::OnBattery] {
            let eff = effective_timeouts(cfg, mode, true);
            assert_eq!(eff.dim_secs, None);
            assert_eq!(eff.sleep_secs, None);
            assert!(!eff.inhibited_by_charging);
        }
    }

    #[test]
    fn dim_skipped_when_greater_or_equal_to_sleep() {
        let mut cfg = sample_cfg();
        cfg.dim_battery_secs = 600;
        cfg.sleep_battery_secs = 600;
        let eff = effective_timeouts(cfg, PowerMode::OnBattery, false);
        assert_eq!(eff.dim_secs, None);
        assert_eq!(eff.sleep_secs, Some(600));
    }

    #[test]
    fn timeout_label_formatting() {
        assert_eq!(format_timeout_label(0), "Nonaktif");
        assert_eq!(format_timeout_label(30), "30 dtk");
        assert_eq!(format_timeout_label(180), "3 mnt");
        assert_eq!(format_timeout_label(3600), "1 jam");
    }

    #[test]
    fn wayland_registry_global_parser_roundtrip() {
        let mut payload = Vec::new();
        payload.extend_from_slice(&43u32.to_ne_bytes());
        payload.extend_from_slice(&encode_wl_string("ext_idle_notifier_v1"));
        payload.extend_from_slice(&2u32.to_ne_bytes());
        let parsed = parse_registry_global(&payload).unwrap();
        assert_eq!(parsed, (43, "ext_idle_notifier_v1".to_string(), 2));
    }

    #[test]
    fn initial_wayland_client_id_is_contiguous() {
        assert_eq!(WL_DISPLAY_ID, 1);
        assert_eq!(WL_REGISTRY_ID, 2);
        assert_eq!(WL_SYNC_CB_ID, 3);
        assert_eq!(WL_SEAT_ID, 4);
        assert_eq!(EXT_IDLE_NOTIFIER_ID, 5);
        assert_eq!(EXT_IDLE_NOTIFIER_ID + 1, 6);
    }
}
