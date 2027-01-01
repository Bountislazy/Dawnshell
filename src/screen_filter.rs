//! Filter layar hardware native Wayland (`zwlr_gamma_control_manager_v1`) untuk DawnShell:
//! - **Night Light:** penyesuaian suhu warna hangat (2200K–6500K) + jadwal otomatis malam
//! - **Mode Baca (Reading Mode):** 3 profil kertas ramah mata (`WarmPaper`, `Sepia`, `SoftFocus`)
//!   dengan pelembutan puncak putih & kurva kontras lembut
//! - **Transisi halus (~300ms ease-out)** antar mode tanpa kedipan tajam
//! - **100% pure Rust** (tanpa butuh `wlsunset`/`gammastep`/crate tambahan) & **0% CPU saat stabil**.

use crate::settings::{ReadingPreset, Settings};
use std::collections::HashMap;
use std::ffi::CString;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenFilterConfig {
    pub night_light_enabled: bool,
    pub night_light_temp: u32,
    pub night_light_schedule: bool,
    pub night_light_start_hour: u8,
    pub night_light_end_hour: u8,
    pub reading_mode_enabled: bool,
    pub reading_mode_preset: ReadingPreset,
}

impl From<&Settings> for ScreenFilterConfig {
    fn from(s: &Settings) -> Self {
        Self {
            night_light_enabled: s.night_light_enabled,
            night_light_temp: s.night_light_temp.clamp(2200, 6500),
            night_light_schedule: s.night_light_schedule,
            night_light_start_hour: s.night_light_start_hour.min(23),
            night_light_end_hour: s.night_light_end_hour.min(23),
            reading_mode_enabled: s.reading_mode_enabled,
            reading_mode_preset: s.reading_mode_preset,
        }
    }
}

/// Parameter kurva LUT 1D untuk setiap kanal warna layar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GammaProfile {
    pub r_scale: f64,
    pub g_scale: f64,
    pub b_scale: f64,
    /// Angkat sedikit titik hitam (mis. 0.025) agar kontras teks di Mode Baca terasa seperti kertas matte.
    pub black_lift: f64,
    /// Puncak putih maksimum (1.0 untuk normal/Night Light, 0.75–0.86 untuk Mode Baca).
    pub white_ceiling: f64,
    /// Kurva gamma halus (1.0 netral, >1.0 memperlembut midtone).
    pub gamma_exp: f64,
}

impl GammaProfile {
    pub const NEUTRAL: Self = Self {
        r_scale: 1.0,
        g_scale: 1.0,
        b_scale: 1.0,
        black_lift: 0.0,
        white_ceiling: 1.0,
        gamma_exp: 1.0,
    };

    pub fn from_kelvin(kelvin: u32) -> Self {
        let (r, g, b) = kelvin_to_rgb(kelvin);
        Self {
            r_scale: r,
            g_scale: g,
            b_scale: b,
            black_lift: 0.0,
            white_ceiling: 1.0,
            gamma_exp: 1.0,
        }
    }

    pub fn from_reading_preset(preset: ReadingPreset) -> Self {
        match preset {
            ReadingPreset::WarmPaper => {
                let (r, g, b) = kelvin_to_rgb(3300);
                Self {
                    r_scale: r,
                    g_scale: g,
                    b_scale: b,
                    black_lift: 0.024,
                    white_ceiling: 0.86,
                    gamma_exp: 1.06,
                }
            }
            ReadingPreset::Sepia => {
                let (r, g, b) = kelvin_to_rgb(2750);
                Self {
                    r_scale: r,
                    g_scale: g,
                    b_scale: b,
                    black_lift: 0.032,
                    white_ceiling: 0.82,
                    gamma_exp: 1.10,
                }
            }
            ReadingPreset::SoftFocus => {
                let (r, g, b) = kelvin_to_rgb(4300);
                Self {
                    r_scale: r,
                    g_scale: g,
                    b_scale: b,
                    black_lift: 0.018,
                    white_ceiling: 0.76,
                    gamma_exp: 1.05,
                }
            }
        }
    }

    pub fn lerp(self, other: Self, t: f64) -> Self {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: f64, b: f64| a + (b - a) * t;
        Self {
            r_scale: mix(self.r_scale, other.r_scale),
            g_scale: mix(self.g_scale, other.g_scale),
            b_scale: mix(self.b_scale, other.b_scale),
            black_lift: mix(self.black_lift, other.black_lift),
            white_ceiling: mix(self.white_ceiling, other.white_ceiling),
            gamma_exp: mix(self.gamma_exp, other.gamma_exp),
        }
    }

    fn is_close(self, other: Self) -> bool {
        (self.r_scale - other.r_scale).abs() < 1e-4
            && (self.g_scale - other.g_scale).abs() < 1e-4
            && (self.b_scale - other.b_scale).abs() < 1e-4
            && (self.black_lift - other.black_lift).abs() < 1e-4
            && (self.white_ceiling - other.white_ceiling).abs() < 1e-4
            && (self.gamma_exp - other.gamma_exp).abs() < 1e-4
    }
}

/// Konversi suhu warna Kelvin (2000K..6500K) ke pengali RGB (0.0..=1.0) — Tanner Helland.
pub fn kelvin_to_rgb(kelvin: u32) -> (f64, f64, f64) {
    let k = kelvin.clamp(2000, 6500) as f64;
    if k >= 6500.0 {
        return (1.0, 1.0, 1.0);
    }
    let temp = k / 100.0;
    let r = 1.0_f64;
    let g = ((99.470_802_586_1 * temp.ln() - 161.119_568_166_1) / 255.0).clamp(0.0, 1.0);
    let b = if temp <= 19.0 {
        0.0
    } else {
        ((138.517_731_223_1 * (temp - 10.0).ln() - 305.044_792_730_7) / 255.0).clamp(0.0, 1.0)
    };
    (r, g, b)
}

/// Cek apakah jam lokal saat ini berada dalam rentang jadwal malam (`start_hour`..`end_hour`).
pub fn is_hour_in_schedule(hour: u8, start_hour: u8, end_hour: u8) -> bool {
    let h = hour % 24;
    let s = start_hour % 24;
    let e = end_hour % 24;
    if s == e {
        return true;
    }
    if s < e {
        h >= s && h < e
    } else {
        // Melewati tengah malam (mis. 19:00 .. 06:00)
        h >= s || h < e
    }
}

/// Tentukan profil gamma aktif berdasarkan konfigurasi & jam lokal.
/// `None` berarti filter nonaktif (lepas kontrol gamma agar layar kembali ke profil standar compositor).
pub fn resolve_active_profile(cfg: ScreenFilterConfig, local_hour: u8) -> Option<GammaProfile> {
    if cfg.reading_mode_enabled {
        return Some(GammaProfile::from_reading_preset(cfg.reading_mode_preset));
    }
    let scheduled_on = cfg.night_light_schedule
        && is_hour_in_schedule(
            local_hour,
            cfg.night_light_start_hour,
            cfg.night_light_end_hour,
        );
    if cfg.night_light_enabled || scheduled_on {
        return Some(GammaProfile::from_kelvin(cfg.night_light_temp));
    }
    None
}

/// Ringkasan status filter layar untuk UI Settings & Control Center.
pub fn describe_status(s: &Settings) -> (&'static str, String) {
    let cfg = ScreenFilterConfig::from(s);
    if cfg.reading_mode_enabled {
        return (
            "Mode Baca",
            format!("Aktif • {}", cfg.reading_mode_preset.label()),
        );
    }
    let scheduled_now = cfg.night_light_schedule
        && is_hour_in_schedule(
            current_local_hour(),
            cfg.night_light_start_hour,
            cfg.night_light_end_hour,
        );
    if cfg.night_light_enabled {
        return ("Night Light", format!("Aktif • {}K", cfg.night_light_temp));
    }
    if scheduled_now {
        return (
            "Night Light",
            format!(
                "Jadwal Aktif • {}K ({:02}:00–{:02}:00)",
                cfg.night_light_temp, cfg.night_light_start_hour, cfg.night_light_end_hour
            ),
        );
    }
    if cfg.night_light_schedule {
        return (
            "Terjadwal",
            format!(
                "Otomatis {:02}:00–{:02}:00 ({}K)",
                cfg.night_light_start_hour, cfg.night_light_end_hour, cfg.night_light_temp
            ),
        );
    }
    ("Nonaktif", "Warna layar normal (6500K)".to_string())
}

/// Hasilkan tabel LUT 16-bit (R, G, B berurutan) sesuai spesifikasi `zwlr_gamma_control_v1`.
fn build_lut_bytes(size: usize, p: GammaProfile) -> Vec<u8> {
    let denom = (size.saturating_sub(1)).max(1) as f64;
    let span = (p.white_ceiling - p.black_lift).max(0.05);
    let mut bytes = Vec::with_capacity(size * 3 * 2);

    for scale in [p.r_scale, p.g_scale, p.b_scale] {
        for i in 0..size {
            let x = i as f64 / denom;
            let shaped = if (p.gamma_exp - 1.0).abs() < 1e-4 {
                x
            } else {
                x.powf(p.gamma_exp)
            };
            let v = ((p.black_lift + shaped * span) * scale).clamp(0.0, 1.0);
            let u = (v * 65535.0).round() as u16;
            bytes.extend_from_slice(&u.to_ne_bytes());
        }
    }
    bytes
}

// ==============================================================================
// Global Handle + Worker Thread
// ==============================================================================
struct FilterHandle {
    config: Mutex<ScreenFilterConfig>,
    wake_tx: Mutex<UnixStream>,
}

static STATE: OnceLock<FilterHandle> = OnceLock::new();

pub fn init(settings: &Settings) {
    let initial = ScreenFilterConfig::from(settings);
    if let Some(h) = STATE.get() {
        if let Ok(mut g) = h.config.lock() {
            *g = initial;
        }
        notify_worker(h);
        return;
    }

    let Ok((wake_rx, wake_tx)) = UnixStream::pair() else {
        return;
    };
    let _ = wake_rx.set_nonblocking(true);
    let _ = wake_tx.set_nonblocking(true);

    let handle = FilterHandle {
        config: Mutex::new(initial),
        wake_tx: Mutex::new(wake_tx),
    };
    if STATE.set(handle).is_ok() {
        let _ = thread::Builder::new()
            .name("dawnshell-gamma".to_string())
            .spawn(move || worker_loop(wake_rx));
    }
}

pub fn apply_settings(settings: &Settings) {
    let next = ScreenFilterConfig::from(settings);
    if let Some(h) = STATE.get() {
        if let Ok(mut g) = h.config.lock() {
            if *g == next {
                return;
            }
            *g = next;
        }
        notify_worker(h);
    } else {
        init(settings);
    }
}

fn notify_worker(h: &FilterHandle) {
    if let Ok(mut tx) = h.wake_tx.lock() {
        let _ = tx.write_all(&[1u8]);
    }
}

fn read_config() -> ScreenFilterConfig {
    STATE
        .get()
        .and_then(|h| h.config.lock().ok().map(|g| *g))
        .unwrap_or(ScreenFilterConfig {
            night_light_enabled: false,
            night_light_temp: 3800,
            night_light_schedule: false,
            night_light_start_hour: 19,
            night_light_end_hour: 6,
            reading_mode_enabled: false,
            reading_mode_preset: ReadingPreset::WarmPaper,
        })
}

// ==============================================================================
// Minimal POSIX FFI (poll, localtime_r, memfd_create, sendmsg SCM_RIGHTS)
// ==============================================================================
#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

#[repr(C)]
struct Tm {
    tm_sec: i32,
    tm_min: i32,
    tm_hour: i32,
    tm_mday: i32,
    tm_mon: i32,
    tm_year: i32,
    tm_wday: i32,
    tm_yday: i32,
    tm_isdst: i32,
    tm_gmtoff: isize,
    tm_zone: *const i8,
}

#[repr(C)]
struct IoVec {
    iov_base: *mut u8,
    iov_len: usize,
}

#[repr(C)]
struct MsgHdr {
    msg_name: *mut u8,
    msg_namelen: u32,
    msg_iov: *mut IoVec,
    msg_iovlen: usize,
    msg_control: *mut u8,
    msg_controllen: usize,
    msg_flags: i32,
}

#[repr(C)]
struct CMsgHdr {
    cmsg_len: usize,
    cmsg_level: i32,
    cmsg_type: i32,
}

const POLLIN: i16 = 0x0001;
const POLLERR: i16 = 0x0008;
const POLLHUP: i16 = 0x0010;
const SOL_SOCKET: i32 = 1;
const SCM_RIGHTS: i32 = 1;
const MFD_CLOEXEC: u32 = 0x0001;

extern "C" {
    fn poll(fds: *mut PollFd, nfds: usize, timeout: i32) -> i32;
    fn time(tloc: *mut isize) -> isize;
    fn localtime_r(timep: *const isize, result: *mut Tm) -> *mut Tm;
    fn memfd_create(name: *const i8, flags: u32) -> i32;
    fn sendmsg(sockfd: i32, msg: *const MsgHdr, flags: i32) -> isize;
}

pub fn current_local_hour() -> u8 {
    unsafe {
        let now = time(std::ptr::null_mut());
        let mut tm = std::mem::zeroed::<Tm>();
        if !localtime_r(&now, &mut tm).is_null() {
            return (tm.tm_hour.clamp(0, 23)) as u8;
        }
    }
    12
}

fn cmsg_align(len: usize) -> usize {
    let align = std::mem::size_of::<usize>();
    (len + align - 1) & !(align - 1)
}

fn send_wl_msg_with_fd(stream: &UnixStream, oid: u32, op: u16, fd: i32) -> std::io::Result<()> {
    let mut pkt = [0u8; 8];
    let header_word2 = (8u32 << 16) | (op as u32);
    pkt[0..4].copy_from_slice(&oid.to_ne_bytes());
    pkt[4..8].copy_from_slice(&header_word2.to_ne_bytes());

    let mut iov = IoVec {
        iov_base: pkt.as_mut_ptr(),
        iov_len: pkt.len(),
    };

    let cmsg_hdr_sz = cmsg_align(std::mem::size_of::<CMsgHdr>());
    let cmsg_space = cmsg_hdr_sz + cmsg_align(std::mem::size_of::<i32>());
    let cmsg_len = cmsg_hdr_sz + std::mem::size_of::<i32>();
    let mut cbuf = vec![0u8; cmsg_space];

    unsafe {
        let chdr = cbuf.as_mut_ptr() as *mut CMsgHdr;
        (*chdr).cmsg_len = cmsg_len;
        (*chdr).cmsg_level = SOL_SOCKET;
        (*chdr).cmsg_type = SCM_RIGHTS;
        let data_ptr = cbuf.as_mut_ptr().add(cmsg_hdr_sz) as *mut i32;
        *data_ptr = fd;

        let hdr = MsgHdr {
            msg_name: std::ptr::null_mut(),
            msg_namelen: 0,
            msg_iov: &mut iov,
            msg_iovlen: 1,
            msg_control: cbuf.as_mut_ptr(),
            msg_controllen: cmsg_space,
            msg_flags: 0,
        };
        let sent = sendmsg(stream.as_raw_fd(), &hdr, 0);
        if sent < 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

fn create_memfd_with_bytes(data: &[u8]) -> Option<File> {
    let name = CString::new("dawnshell-gamma").ok()?;
    let fd = unsafe { memfd_create(name.as_ptr(), MFD_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    file.write_all(data).ok()?;
    file.seek(SeekFrom::Start(0)).ok()?;
    Some(file)
}

// ==============================================================================
// Wayland Wire Client untuk `zwlr_gamma_control_manager_v1`
// ==============================================================================
const WL_DISPLAY_ID: u32 = 1;
const WL_REGISTRY_ID: u32 = 2;

struct OutputGamma {
    output_id: u32,
    control_id: Option<u32>,
    gamma_size: Option<usize>,
    failed: bool,
}

struct WaylandGammaClient {
    stream: UnixStream,
    read_buf: Vec<u8>,
    next_id: u32,
    free_ids: Vec<u32>,
    gamma_mgr_id: Option<u32>,
    outputs: HashMap<u32, OutputGamma>, // key = global_name
}

impl WaylandGammaClient {
    fn connect() -> Option<Self> {
        let sock_path = wayland_socket_path()?;
        let mut stream = UnixStream::connect(&sock_path).ok()?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));

        // wl_display.get_registry(2) + wl_display.sync(3)
        send_wl_msg(&mut stream, WL_DISPLAY_ID, 1, &WL_REGISTRY_ID.to_ne_bytes()).ok()?;
        let sync_id = 3u32;
        send_wl_msg(&mut stream, WL_DISPLAY_ID, 0, &sync_id.to_ne_bytes()).ok()?;

        let mut client = Self {
            stream,
            read_buf: Vec::with_capacity(4096),
            next_id: 4,
            free_ids: Vec::new(),
            gamma_mgr_id: None,
            outputs: HashMap::new(),
        };

        let mut gamma_global: Option<(u32, u32)> = None;
        let mut output_globals: Vec<(u32, u32)> = Vec::new();
        let mut synced = false;
        let mut tmp = [0u8; 4096];

        while !synced {
            let n = client.stream.read(&mut tmp).ok()?;
            if n == 0 {
                return None;
            }
            client.read_buf.extend_from_slice(&tmp[..n]);
            while let Some((oid, op, payload)) = pop_wl_packet(&mut client.read_buf) {
                if oid == WL_REGISTRY_ID && op == 0 {
                    if let Some((name, iface, ver)) = parse_registry_global(&payload) {
                        if iface == "zwlr_gamma_control_manager_v1" && gamma_global.is_none() {
                            gamma_global = Some((name, ver.min(1)));
                        } else if iface == "wl_output" {
                            output_globals.push((name, ver.min(1)));
                        }
                    }
                } else if oid == sync_id && op == 0 {
                    synced = true;
                }
            }
        }

        let (gm_name, gm_ver) = gamma_global?;
        let mgr_id = client.alloc_id();
        let bind_gm =
            encode_registry_bind(gm_name, "zwlr_gamma_control_manager_v1", gm_ver, mgr_id);
        send_wl_msg(&mut client.stream, WL_REGISTRY_ID, 0, &bind_gm).ok()?;
        client.gamma_mgr_id = Some(mgr_id);

        for (out_name, out_ver) in output_globals {
            let _ = client.bind_output(out_name, out_ver);
        }

        let _ = client.stream.set_read_timeout(None);
        let _ = client.stream.set_nonblocking(true);
        Some(client)
    }

    fn alloc_id(&mut self) -> u32 {
        if let Some(reused) = self.free_ids.pop() {
            return reused;
        }
        let id = self.next_id;
        self.next_id = id.saturating_add(1);
        id
    }

    fn bind_output(&mut self, global_name: u32, ver: u32) -> std::io::Result<()> {
        if self.outputs.contains_key(&global_name) {
            return Ok(());
        }
        let out_id = self.alloc_id();
        let payload = encode_registry_bind(global_name, "wl_output", ver.min(1), out_id);
        send_wl_msg(&mut self.stream, WL_REGISTRY_ID, 0, &payload)?;
        self.outputs.insert(
            global_name,
            OutputGamma {
                output_id: out_id,
                control_id: None,
                gamma_size: None,
                failed: false,
            },
        );
        Ok(())
    }

    /// Pastikan semua `wl_output` memiliki handle `zwlr_gamma_control_v1` & `gamma_size`.
    fn acquire_all_controls(&mut self) -> Result<(), ()> {
        let Some(mgr_id) = self.gamma_mgr_id else {
            return Err(());
        };
        let keys: Vec<u32> = self.outputs.keys().copied().collect();
        let mut need_sync = false;
        for k in keys {
            let needs = self
                .outputs
                .get(&k)
                .is_some_and(|o| o.control_id.is_none() && !o.failed);
            if needs {
                let ctrl_id = self.alloc_id();
                let out_id = self.outputs[&k].output_id;
                let mut payload = [0u8; 8];
                payload[0..4].copy_from_slice(&ctrl_id.to_ne_bytes());
                payload[4..8].copy_from_slice(&out_id.to_ne_bytes());
                // zwlr_gamma_control_manager_v1::get_gamma_control (opcode 0)
                send_wl_msg(&mut self.stream, mgr_id, 0, &payload).map_err(|_| ())?;
                if let Some(o) = self.outputs.get_mut(&k) {
                    o.control_id = Some(ctrl_id);
                    o.gamma_size = None;
                }
                need_sync = true;
            }
        }
        if need_sync {
            self.roundtrip_blocking()?;
        }
        Ok(())
    }

    /// Lepas semua handle `zwlr_gamma_control_v1` sehingga compositor otomatis mengembalikan LUT standar.
    fn release_all_controls(&mut self) -> Result<(), ()> {
        let mut to_destroy = Vec::new();
        for o in self.outputs.values_mut() {
            if let Some(cid) = o.control_id.take() {
                to_destroy.push(cid);
            }
            o.gamma_size = None;
            o.failed = false;
        }
        for cid in to_destroy {
            // zwlr_gamma_control_v1::destroy (opcode 1)
            send_wl_msg(&mut self.stream, cid, 1, &[]).map_err(|_| ())?;
        }
        Ok(())
    }

    fn apply_profile(&mut self, profile: GammaProfile) -> Result<(), ()> {
        self.acquire_all_controls()?;
        let targets: Vec<(u32, usize)> = self
            .outputs
            .values()
            .filter_map(|o| {
                if o.failed {
                    return None;
                }
                Some((o.control_id?, o.gamma_size?))
            })
            .collect();

        for (ctrl_id, size) in targets {
            let bytes = build_lut_bytes(size, profile);
            let Some(file) = create_memfd_with_bytes(&bytes) else {
                continue;
            };
            send_wl_msg_with_fd(&self.stream, ctrl_id, 0, file.as_raw_fd()).map_err(|_| ())?;
        }
        Ok(())
    }

    fn roundtrip_blocking(&mut self) -> Result<(), ()> {
        let sync_id = self.alloc_id();
        send_wl_msg(&mut self.stream, WL_DISPLAY_ID, 0, &sync_id.to_ne_bytes()).map_err(|_| ())?;

        let _ = self.stream.set_nonblocking(false);
        let _ = self
            .stream
            .set_read_timeout(Some(Duration::from_millis(1500)));
        let mut tmp = [0u8; 4096];
        let mut done = false;
        while !done {
            let n = self.stream.read(&mut tmp).map_err(|_| ())?;
            if n == 0 {
                return Err(());
            }
            self.read_buf.extend_from_slice(&tmp[..n]);
            done = self.process_buffered_events(Some(sync_id))?;
        }
        let _ = self.stream.set_read_timeout(None);
        let _ = self.stream.set_nonblocking(true);
        Ok(())
    }

    /// Membaca event non-blocking. Mengembalikan `Ok(true)` jika ada output baru yang perlu di-apply.
    fn drain_events(&mut self) -> Result<bool, ()> {
        let mut tmp = [0u8; 4096];
        loop {
            match self.stream.read(&mut tmp) {
                Ok(0) => return Err(()),
                Ok(n) => self.read_buf.extend_from_slice(&tmp[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => return Err(()),
            }
        }
        let before = self.outputs.len();
        let _ = self.process_buffered_events(None)?;
        Ok(self.outputs.len() != before)
    }

    fn process_buffered_events(&mut self, wait_sync_id: Option<u32>) -> Result<bool, ()> {
        let mut sync_hit = false;
        while let Some((oid, op, payload)) = pop_wl_packet(&mut self.read_buf) {
            if Some(oid) == wait_sync_id && op == 0 {
                sync_hit = true;
            } else if oid == WL_DISPLAY_ID && op == 1 {
                if payload.len() >= 4 {
                    let deleted =
                        u32::from_ne_bytes([payload[0], payload[1], payload[2], payload[3]]);
                    if deleted >= 4 {
                        self.free_ids.push(deleted);
                    }
                }
            } else if oid == WL_DISPLAY_ID && op == 0 {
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
                    eprintln!("[DawnShell gamma] wl_display error obj={eo} code={ec}: {msg}");
                }
                return Err(());
            } else if oid == WL_REGISTRY_ID && op == 0 {
                if let Some((name, iface, ver)) = parse_registry_global(&payload) {
                    if iface == "wl_output" {
                        let _ = self.bind_output(name, ver);
                    }
                }
            } else if oid == WL_REGISTRY_ID && op == 1 {
                if payload.len() >= 4 {
                    let removed =
                        u32::from_ne_bytes([payload[0], payload[1], payload[2], payload[3]]);
                    if let Some(o) = self.outputs.remove(&removed) {
                        if let Some(cid) = o.control_id {
                            let _ = send_wl_msg(&mut self.stream, cid, 1, &[]);
                        }
                    }
                }
            } else {
                // Event dari salah satu `zwlr_gamma_control_v1` (op 0 = gamma_size, op 1 = failed)
                for o in self.outputs.values_mut() {
                    if o.control_id == Some(oid) {
                        if op == 0 && payload.len() >= 4 {
                            let sz = u32::from_ne_bytes([
                                payload[0], payload[1], payload[2], payload[3],
                            ]) as usize;
                            if sz >= 2 {
                                o.gamma_size = Some(sz);
                            }
                        } else if op == 1 {
                            o.failed = true;
                            let _ = send_wl_msg(&mut self.stream, oid, 1, &[]);
                            o.control_id = None;
                        }
                        break;
                    }
                }
            }
        }
        Ok(sync_hit)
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

fn ease_out_cubic(t: f64) -> f64 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

fn worker_loop(mut wake_rx: UnixStream) {
    loop {
        let Some(mut client) = WaylandGammaClient::connect() else {
            thread::sleep(Duration::from_secs(3));
            continue;
        };

        let mut current_profile = GammaProfile::NEUTRAL;
        let mut active_control = false;
        let mut force_reapply = false;

        loop {
            let cfg = read_config();
            let target_opt = resolve_active_profile(cfg, current_local_hour());
            let target_profile = target_opt.unwrap_or(GammaProfile::NEUTRAL);

            if force_reapply
                || !current_profile.is_close(target_profile)
                || (active_control != target_opt.is_some())
            {
                force_reapply = false;
                let from = current_profile;
                // Transisi warna halus (~260ms, 13 langkah) agar nyaman di mata
                const STEPS: usize = 13;
                let mut err = false;
                for step in 1..=STEPS {
                    let frac = ease_out_cubic(step as f64 / STEPS as f64);
                    let p = from.lerp(target_profile, frac);
                    if client.apply_profile(p).is_err() {
                        err = true;
                        break;
                    }
                    if step < STEPS {
                        thread::sleep(Duration::from_millis(20));
                    }
                }
                if err {
                    break;
                }
                current_profile = target_profile;
                if target_opt.is_none() {
                    if client.release_all_controls().is_err() {
                        break;
                    }
                    active_control = false;
                } else {
                    active_control = true;
                }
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

            // Jika jadwal aktif, bangun 30 detik sekali untuk cek pergantian jam; bila tidak, tidur total (-1)!
            let timeout_ms = if cfg.night_light_schedule { 30_000 } else { -1 };
            let ret = unsafe { poll(fds.as_mut_ptr(), fds.len(), timeout_ms) };
            if ret < 0 {
                thread::sleep(Duration::from_millis(250));
                continue;
            }

            if (fds[1].revents & POLLIN) != 0 {
                let mut drain = [0u8; 64];
                while wake_rx.read(&mut drain).is_ok_and(|n| n > 0) {}
            }

            if (fds[0].revents & (POLLERR | POLLHUP)) != 0 {
                break;
            }

            if (fds[0].revents & POLLIN) != 0 {
                match client.drain_events() {
                    Ok(outputs_changed) => {
                        if outputs_changed && active_control {
                            force_reapply = true;
                        }
                    }
                    Err(()) => break,
                }
            }
        }

        thread::sleep(Duration::from_secs(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kelvin_to_rgb_bounds_and_monotonic_warmth() {
        assert_eq!(kelvin_to_rgb(6500), (1.0, 1.0, 1.0));
        let (r_warm, g_warm, b_warm) = kelvin_to_rgb(3500);
        let (r_deep, g_deep, b_deep) = kelvin_to_rgb(2500);
        assert_eq!(r_warm, 1.0);
        assert_eq!(r_deep, 1.0);
        assert!(b_deep < b_warm && b_warm < 1.0);
        assert!(g_deep < g_warm && g_warm < 1.0);
    }

    #[test]
    fn schedule_handles_midnight_wrap_and_daytime() {
        // 19:00 .. 06:00
        assert!(is_hour_in_schedule(19, 19, 6));
        assert!(is_hour_in_schedule(23, 19, 6));
        assert!(is_hour_in_schedule(0, 19, 6));
        assert!(is_hour_in_schedule(5, 19, 6));
        assert!(!is_hour_in_schedule(6, 19, 6));
        assert!(!is_hour_in_schedule(14, 19, 6));
    }

    #[test]
    fn reading_mode_takes_priority_over_night_light() {
        let cfg = ScreenFilterConfig {
            night_light_enabled: true,
            night_light_temp: 4000,
            night_light_schedule: false,
            night_light_start_hour: 19,
            night_light_end_hour: 6,
            reading_mode_enabled: true,
            reading_mode_preset: ReadingPreset::Sepia,
        };
        let p = resolve_active_profile(cfg, 12).unwrap();
        assert_eq!(p, GammaProfile::from_reading_preset(ReadingPreset::Sepia));
        assert!(p.white_ceiling < 0.85);
        assert!(p.black_lift > 0.02);
    }

    #[test]
    fn build_lut_bytes_size_and_endpoints() {
        let bytes = build_lut_bytes(256, GammaProfile::NEUTRAL);
        assert_eq!(bytes.len(), 256 * 3 * 2);
        let first = u16::from_ne_bytes([bytes[0], bytes[1]]);
        let last_r = u16::from_ne_bytes([bytes[255 * 2], bytes[255 * 2 + 1]]);
        assert_eq!(first, 0);
        assert_eq!(last_r, 65535);
    }
}
