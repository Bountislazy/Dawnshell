use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Region {
    pub fn from_points(x1: f64, y1: f64, x2: f64, y2: f64) -> Self {
        let min_x = x1.min(x2).round().max(0.0) as i32;
        let min_y = y1.min(y2).round().max(0.0) as i32;
        let max_x = x1.max(x2).round().max(0.0) as i32;
        let max_y = y1.max(y2).round().max(0.0) as i32;
        Self {
            x: min_x,
            y: min_y,
            w: (max_x - min_x).max(0),
            h: (max_y - min_y).max(0),
        }
    }

    pub fn is_valid(self) -> bool {
        self.w >= 8 && self.h >= 8
    }

    /// Format geometri standar `grim -g` dan `wf-recorder -g`: `x,y WxH`.
    pub fn to_grim_geometry(self) -> String {
        format!("{},{} {}x{}", self.x, self.y, self.w, self.h)
    }

    /// Geometri genap (w & h kelipatan 2) agar encoder H.264 (`wf-recorder`) tidak menolak ukuran ganjil.
    pub fn even_for_video(self) -> Self {
        Self {
            x: self.x,
            y: self.y,
            w: (self.w & !1).max(2),
            h: (self.h & !1).max(2),
        }
    }

    /// Format region untuk `gpu-screen-recorder -w region -region WxH+X+Y`.
    pub fn to_gsr_region(self) -> String {
        let e = self.even_for_video();
        format!("{}x{}+{}+{}", e.w, e.h, e.x, e.y)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    Screenshot,
    Record,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureScope {
    Area,
    Fullscreen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecorderBackend {
    WfRecorder,
    GpuScreenRecorder,
}

impl RecorderBackend {
    pub fn label(self) -> &'static str {
        match self {
            Self::GpuScreenRecorder => "GPU Recorder",
            Self::WfRecorder => "WF-Recorder",
        }
    }
}

struct ActiveRecording {
    child: Child,
    output_path: PathBuf,
    pa_modules: Vec<String>,
}

/// Penjaga proses rekaman layar yang thread-safe:
/// - Mengadopsi `pactl module-null-sink` + `module-loopback` dari Serpantinum saat merekam audio internal + mic
/// - Menghentikan bersih via `SIGINT` + `wait()` lalu `pactl unload-module` (tanpa zombie process).
#[derive(Clone, Default)]
pub struct RecordingController {
    active: Arc<Mutex<Option<ActiveRecording>>>,
}

impl RecordingController {
    pub fn new() -> Self {
        Self {
            active: Arc::new(Mutex::new(None)),
        }
    }

    pub fn is_recording(&self) -> bool {
        self.active.lock().is_ok_and(|g| g.is_some())
    }

    /// Mulai merekam layar (`Fullscreen` atau `Area`) ke `~/Videos/Recordings/`
    /// dengan opsi audio `internal` dan `mic` independen seperti Serpantinum.
    pub fn start(
        &self,
        scope: CaptureScope,
        region: Option<Region>,
        internal_audio: bool,
        mic_audio: bool,
        backend: Option<RecorderBackend>,
    ) -> Result<PathBuf, String> {
        let mut guard = self
            .active
            .lock()
            .map_err(|_| "Gagal mengunci status rekaman".to_string())?;
        if guard.is_some() {
            return Err("Perekaman layar sudah berjalan".to_string());
        }

        let backend = backend.or_else(detect_recorder).ok_or_else(|| {
            "Backend perekam (`wf-recorder` atau `gpu-screen-recorder`) belum terpasang di PATH.\n\
             Pasang salah satu (mis. `sudo pacman -S wf-recorder`) untuk merekam layar."
                .to_string()
        })?;

        let out_dir = recordings_dir();
        fs::create_dir_all(&out_dir).map_err(|e| format!("Gagal membuat folder rekaman: {e}"))?;
        let out_path = unique_path(out_dir.join(format!("Recording_{}.mp4", timestamp_slug())));

        let (child, pa_modules) = match backend {
            RecorderBackend::WfRecorder => {
                spawn_wf_recorder(&out_path, scope, region, internal_audio, mic_audio)?
            }
            RecorderBackend::GpuScreenRecorder => (
                spawn_gpu_screen_recorder(&out_path, scope, region, internal_audio, mic_audio)?,
                Vec::new(),
            ),
        };

        *guard = Some(ActiveRecording {
            child,
            output_path: out_path.clone(),
            pa_modules,
        });
        Ok(out_path)
    }

    /// Hentikan rekaman secara bersih (`SIGINT` + `wait()`) dan bongkar loopback PulseAudio.
    pub fn stop(&self) -> Result<PathBuf, String> {
        let active = {
            let mut guard = self
                .active
                .lock()
                .map_err(|_| "Gagal mengunci status rekaman".to_string())?;
            guard.take()
        };

        let Some(mut rec) = active else {
            return Err("Tidak ada rekaman yang sedang berjalan".to_string());
        };

        let pid = rec.child.id();
        let _ = Command::new("kill")
            .args(["-INT", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();

        let _ = rec.child.wait();
        for mod_id in rec.pa_modules {
            let _ = Command::new("pactl")
                .args(["unload-module", &mod_id])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        Ok(rec.output_path)
    }
}

/// Cek apakah binary tersedia di `PATH` tanpa spawn shell.
pub fn has_bin(name: &str) -> bool {
    let Some(paths) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&paths) {
        if dir.join(name).is_file() {
            return true;
        }
    }
    false
}

pub fn available_recorders() -> Vec<RecorderBackend> {
    let mut list = Vec::new();
    if has_bin("gpu-screen-recorder") {
        list.push(RecorderBackend::GpuScreenRecorder);
    }
    if has_bin("wf-recorder") {
        list.push(RecorderBackend::WfRecorder);
    }
    list
}

pub fn detect_recorder() -> Option<RecorderBackend> {
    available_recorders().into_iter().next()
}

/// Tangkap layar penuh ke file freeze sementara sebelum overlay tampil (gaya Serpantinum).
pub fn capture_fullscreen_freeze() -> Result<PathBuf, String> {
    let tmp = temp_capture_path("freeze");
    capture_screen(&tmp, CaptureScope::Fullscreen, None)?;
    Ok(tmp)
}

/// Ambil screenshot dari `freeze_src` (cepat <10ms) atau tangkap baru, lalu
/// otomatis simpan ke `~/Pictures/Screenshots/Screenshot_YYYY-MM-DD-HHMMSS.png`
/// Simpan screenshot otomatis ke folder Screenshots
/// (`~/Pictures/Screenshots/Screenshot_YYYY-MM-DD-HHMMSS.png` atau folder kustom),
/// dan salin ke clipboard (`wl-copy --type image/png`) bila `auto_copy` aktif.
pub fn save_screenshot_from_source_opts(
    freeze_src: Option<&Path>,
    scope: CaptureScope,
    region: Option<Region>,
    auto_copy: bool,
) -> Result<(PathBuf, bool), String> {
    let out_dir = screenshots_dir();
    fs::create_dir_all(&out_dir).map_err(|e| format!("Gagal membuat folder screenshot: {e}"))?;
    let save_path = unique_path(out_dir.join(format!("Screenshot_{}.png", timestamp_slug())));

    extract_region_or_capture(freeze_src, &save_path, scope, region)?;
    let copied = if auto_copy {
        copy_image_file(&save_path).is_ok()
    } else {
        false
    };
    Ok((save_path, copied))
}

#[allow(dead_code)]
pub fn save_screenshot_from_source(
    freeze_src: Option<&Path>,
    scope: CaptureScope,
    region: Option<Region>,
) -> Result<(PathBuf, bool), String> {
    save_screenshot_from_source_opts(freeze_src, scope, region, true)
}

/// Ambil gambar ke file sementara dari `freeze_src` atau capture baru.
pub fn capture_temp_from_source(
    freeze_src: Option<&Path>,
    scope: CaptureScope,
    region: Option<Region>,
) -> Result<PathBuf, String> {
    let tmp = temp_capture_path("scan");
    extract_region_or_capture(freeze_src, &tmp, scope, region)?;
    Ok(tmp)
}

fn extract_region_or_capture(
    freeze_src: Option<&Path>,
    dest: &Path,
    scope: CaptureScope,
    region: Option<Region>,
) -> Result<(), String> {
    if let Some(src) = freeze_src.filter(|p| p.is_file()) {
        return match scope {
            CaptureScope::Fullscreen => fs::copy(src, dest)
                .map(|_| ())
                .map_err(|e| format!("Gagal menyalin screenshot: {e}")),
            CaptureScope::Area => {
                let reg = region
                    .filter(|r| r.is_valid())
                    .ok_or_else(|| "Area seleksi terlalu kecil".to_string())?;
                crop_png_via_pixbuf(src, dest, reg)
            }
        };
    }

    capture_screen(dest, scope, region)
}

/// Salin file gambar PNG ke clipboard Wayland (`wl-copy --type image/png`).
pub fn copy_image_file(png_path: &Path) -> Result<(), String> {
    if !has_bin("wl-copy") {
        return Err("Tool `wl-copy` (wl-clipboard) belum terpasang di PATH".to_string());
    }
    copy_png_to_clipboard(png_path)
}

/// Buka gambar di `satty` (bila tersedia) dan simpan hasil ke `~/Pictures/Screenshots/`.
pub fn annotate_image_file(src_png: &Path) -> Result<PathBuf, String> {
    if !has_bin("satty") {
        return Err("Tool `satty` belum terpasang di PATH".to_string());
    }
    let out_dir = screenshots_dir();
    fs::create_dir_all(&out_dir).map_err(|e| format!("Gagal membuat folder screenshot: {e}"))?;
    let save_path = unique_path(out_dir.join(format!("Screenshot_{}.png", timestamp_slug())));

    let mut cmd = Command::new("satty");
    cmd.args([
        "--filename",
        src_png.to_string_lossy().as_ref(),
        "--output-filename",
        save_path.to_string_lossy().as_ref(),
        "--init-tool",
        "brush",
    ]);
    if has_bin("wl-copy") {
        cmd.args(["--copy-command", "wl-copy --type image/png"]);
    }
    let status = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("Gagal menjalankan satty: {e}"))?;

    if status.success() && save_path.is_file() {
        Ok(save_path)
    } else {
        Err("Satty ditutup sebelum menyimpan".to_string())
    }
}

/// Ekstrak teks dari file PNG menggunakan `tesseract` (+ preprocessing ImageMagick opsional).
pub fn ocr_image_file(raw: &Path) -> Result<(String, bool), String> {
    if !has_bin("tesseract") {
        return Err(
            "Tool `tesseract` belum terpasang di PATH.\n\
             Pasang `tesseract` (+ paket bahasa, mis. `sudo pacman -S tesseract tesseract-data-eng`) untuk OCR."
                .to_string(),
        );
    }

    let pre = preprocess_for_scan(raw);
    let target = pre.as_deref().unwrap_or(raw);

    let out = Command::new("tesseract")
        .args([target.to_string_lossy().as_ref(), "stdout", "--psm", "6"])
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("Gagal menjalankan tesseract: {e}"))?;

    if let Some(p) = pre {
        let _ = fs::remove_file(p);
    }

    if !out.status.success() {
        return Err("Tesseract gagal membaca teks".to_string());
    }

    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() {
        return Err("Tidak ada teks yang terdeteksi di area ini".to_string());
    }

    let copied = copy_text_to_clipboard(&text).is_ok();
    Ok((text, copied))
}

/// Scan QR code dari file PNG (`zbarimg`, + retry ImageMagick opsional).
pub fn qr_image_file(raw: &Path) -> Result<(String, bool), String> {
    if !has_bin("zbarimg") {
        return Err("Tool `zbarimg` (zbar) belum terpasang di PATH".to_string());
    }

    let out = Command::new("zbarimg")
        .args(["--quiet", "--raw", raw.to_string_lossy().as_ref()])
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("Gagal menjalankan zbarimg: {e}"))?;

    let mut text = String::from_utf8_lossy(&out.stdout).trim().to_string();

    if text.is_empty() {
        if let Some(pre) = preprocess_for_scan(raw) {
            if let Ok(retry) = Command::new("zbarimg")
                .args(["--quiet", "--raw", pre.to_string_lossy().as_ref()])
                .stderr(Stdio::null())
                .output()
            {
                text = String::from_utf8_lossy(&retry.stdout).trim().to_string();
            }
            let _ = fs::remove_file(pre);
        }
    }

    if text.is_empty() {
        return Err("Tidak ada QR code yang terdeteksi".to_string());
    }

    let copied = copy_text_to_clipboard(&text).is_ok();
    Ok((text, copied))
}

/// Salin teks apa pun ke clipboard (`wl-copy`).
pub fn copy_text(text: &str) -> Result<(), String> {
    copy_text_to_clipboard(text)
}

/// Salin file (gambar/video) sebagai `text/uri-list` agar dapat langsung di-paste di file manager/aplikasi.
pub fn copy_file_uri(path: &Path) -> Result<(), String> {
    if !has_bin("wl-copy") {
        return Err("Tool `wl-copy` belum terpasang di PATH".to_string());
    }
    let uri = format!("file://{}\r\n", path.display());
    let mut child = Command::new("wl-copy")
        .args(["--type", "text/uri-list"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Gagal menjalankan wl-copy: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(uri.as_bytes())
            .map_err(|e| format!("Gagal menulis URI ke clipboard: {e}"))?;
    }
    let status = child
        .wait()
        .map_err(|e| format!("wl-copy gagal selesai: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("wl-copy gagal menyalin file".to_string())
    }
}

/// Simpan teks hasil OCR / QR ke `~/Pictures/Screenshots/<prefix>_<timestamp>.txt`.
pub fn save_text_file(text: &str, prefix: &str) -> Result<PathBuf, String> {
    let out_dir = screenshots_dir();
    fs::create_dir_all(&out_dir).map_err(|e| format!("Gagal membuat folder tujuan: {e}"))?;
    let out_path = unique_path(out_dir.join(format!("{prefix}_{}.txt", timestamp_slug())));
    fs::write(&out_path, text).map_err(|e| format!("Gagal menyimpan file teks: {e}"))?;
    Ok(out_path)
}

pub fn format_file_size(path: &Path) -> String {
    let Ok(meta) = fs::metadata(path) else {
        return String::new();
    };
    let bytes = meta.len();
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

pub fn screenshots_folder() -> PathBuf {
    screenshots_dir()
}

pub fn recordings_folder() -> PathBuf {
    recordings_dir()
}

/// Kirim notifikasi desktop ringan via `notify-send` bila tersedia.
pub fn notify(title: &str, body: &str) {
    // OSD DawnShell sendiri (notify-send tak ada daemon-nya)
    let exe = std::env::current_exe().unwrap_or_else(|_| "dawnshell".into());
    let _ = Command::new(exe)
        .args(["osd", "notify", title, body])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// Tangkap layar via `grim`, atau otomatis fallback ke portal native `org.freedesktop.portal.Screenshot`.
fn capture_screen(dest: &Path, scope: CaptureScope, region: Option<Region>) -> Result<(), String> {
    if scope == CaptureScope::Area && !region.is_some_and(Region::is_valid) {
        return Err("Area seleksi terlalu kecil".to_string());
    }

    if has_bin("grim") {
        return capture_with_grim(dest, scope, region);
    }

    capture_via_portal(dest, scope, region)
}

fn capture_with_grim(
    dest: &Path,
    scope: CaptureScope,
    region: Option<Region>,
) -> Result<(), String> {
    let mut cmd = Command::new("grim");
    cmd.args(["-l", "0"]);
    if scope == CaptureScope::Area {
        let reg = region
            .filter(|r| r.is_valid())
            .ok_or_else(|| "Area seleksi terlalu kecil".to_string())?;
        cmd.args(["-g", &reg.to_grim_geometry()]);
    }
    cmd.arg(dest);

    let status = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("Gagal menjalankan grim: {e}"))?;

    if status.success() && dest.is_file() {
        Ok(())
    } else {
        Err("grim gagal menangkap layar".to_string())
    }
}

/// Fallback native Wayland/Umbriel menggunakan `org.freedesktop.portal.Screenshot` (tanpa grim/slurp).
fn capture_via_portal(
    dest: &Path,
    scope: CaptureScope,
    region: Option<Region>,
) -> Result<(), String> {
    let ctx = glib::MainContext::new();
    let uri_res: Result<String, String> = ctx
        .with_thread_default(|| {
            let conn = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)
                .map_err(|e| format!("Gagal koneksi Session D-Bus: {e}"))?;
            let sender = conn
                .unique_name()
                .map(|s| s.trim_start_matches(':').replace('.', "_"))
                .unwrap_or_else(|| "dawnshell".to_string());
            let ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            let token = format!("ds_{}_{ms}", std::process::id());
            let req_path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");

            let loop_ = glib::MainLoop::new(Some(&ctx), false);
            let outcome: Arc<Mutex<Option<Result<String, String>>>> = Arc::new(Mutex::new(None));

            let out_sig = outcome.clone();
            let loop_sig = loop_.clone();
            let sub_id = conn.signal_subscribe(
                Some("org.freedesktop.portal.Desktop"),
                Some("org.freedesktop.portal.Request"),
                Some("Response"),
                Some(&req_path),
                None,
                gio::DBusSignalFlags::NONE,
                move |_, _, _, _, _, params| {
                    let parsed = parse_portal_screenshot_response(params);
                    if let Ok(mut guard) = out_sig.lock() {
                        *guard = Some(parsed);
                    }
                    loop_sig.quit();
                },
            );

            let opts = glib::VariantDict::new(None);
            opts.insert("handle_token", token.as_str());
            opts.insert("interactive", false);
            let opts_var = opts.end();
            let args = glib::Variant::tuple_from_iter(["".to_variant(), opts_var]);

            if let Err(e) = conn.call_sync(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                "org.freedesktop.portal.Screenshot",
                "Screenshot",
                Some(&args),
                Some(glib::VariantTy::new("(o)").expect("valid dbus type")),
                gio::DBusCallFlags::NONE,
                4000,
                gio::Cancellable::NONE,
            ) {
                conn.signal_unsubscribe(sub_id);
                return Err(format!("Portal screenshot gagal: {e}"));
            }

            let loop_to = loop_.clone();
            let out_to = outcome.clone();
            let timer_src = glib::timeout_source_new(
                Duration::from_secs(5),
                None,
                glib::Priority::DEFAULT,
                move || {
                    if let Ok(mut slot) = out_to.lock() {
                        if slot.is_none() {
                            *slot = Some(Err("Portal screenshot timeout".to_string()));
                        }
                    }
                    loop_to.quit();
                    glib::ControlFlow::Break
                },
            );
            timer_src.attach(Some(&ctx));

            loop_.run();
            timer_src.destroy();
            conn.signal_unsubscribe(sub_id);

            let taken = outcome.lock().ok().and_then(|mut g| g.take());
            taken.unwrap_or_else(|| Err("Portal screenshot tidak memberi respon".to_string()))
        })
        .map_err(|_| "Gagal menjalankan MainContext portal".to_string())?;

    let uri = uri_res?;
    let portal_path = gio::File::for_uri(&uri)
        .path()
        .ok_or_else(|| format!("URI portal tidak valid: {uri}"))?;

    let res = match scope {
        CaptureScope::Fullscreen => fs::copy(&portal_path, dest)
            .map(|_| ())
            .map_err(|e| format!("Gagal menyalin screenshot portal: {e}")),
        CaptureScope::Area => {
            let reg = region
                .filter(|r| r.is_valid())
                .ok_or_else(|| "Area seleksi terlalu kecil".to_string())?;
            crop_png_via_pixbuf(&portal_path, dest, reg)
        }
    };

    let _ = fs::remove_file(&portal_path);
    res
}

fn parse_portal_screenshot_response(params: &glib::Variant) -> Result<String, String> {
    let code = params.child_value(0).get::<u32>().unwrap_or(2);
    if code != 0 {
        return Err("Pengambilan screenshot dibatalkan".to_string());
    }
    let dict = params.child_value(1);
    for i in 0..dict.n_children() {
        let entry = dict.child_value(i);
        if entry.n_children() < 2 {
            continue;
        }
        if entry.child_value(0).get::<String>().as_deref() == Some("uri") {
            if let Some(val) = entry.child_value(1).get::<glib::Variant>() {
                if let Some(uri) = val.get::<String>() {
                    return Ok(uri);
                }
            }
        }
    }
    Err("Portal tidak mengembalikan file screenshot".to_string())
}

fn crop_png_via_pixbuf(src: &Path, dest: &Path, reg: Region) -> Result<(), String> {
    let full = gtk::gdk_pixbuf::Pixbuf::from_file(src)
        .map_err(|e| format!("Gagal membaca gambar hasil capture: {e}"))?;
    let max_w = full.width();
    let max_h = full.height();
    let x = reg.x.clamp(0, (max_w - 1).max(0));
    let y = reg.y.clamp(0, (max_h - 1).max(0));
    let w = reg.w.clamp(1, (max_w - x).max(1));
    let h = reg.h.clamp(1, (max_h - y).max(1));

    let cropped = full.new_subpixbuf(x, y, w, h);
    cropped
        .savev(dest, "png", &[])
        .map_err(|e| format!("Gagal menyimpan crop PNG: {e}"))?;
    Ok(())
}

/// Preprocessing ringan memakai ImageMagick (`magick` / `convert`) untuk menajamkan teks OCR & QR.
fn preprocess_for_scan(src: &Path) -> Option<PathBuf> {
    let bin = if has_bin("magick") {
        "magick"
    } else if has_bin("convert") {
        "convert"
    } else {
        return None;
    };

    let dst = temp_capture_path("pre");
    let ok = Command::new(bin)
        .args([
            src.to_string_lossy().as_ref(),
            "-colorspace",
            "Gray",
            "-resize",
            "200%",
            "-sharpen",
            "0x1",
            dst.to_string_lossy().as_ref(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());

    if ok && dst.is_file() {
        Some(dst)
    } else {
        let _ = fs::remove_file(&dst);
        None
    }
}

fn copy_png_to_clipboard(path: &Path) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| format!("Gagal membaca file PNG: {e}"))?;
    let mut child = Command::new("wl-copy")
        .args(["--type", "image/png"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Gagal menjalankan wl-copy: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(&bytes)
            .map_err(|e| format!("Gagal menulis gambar ke clipboard: {e}"))?;
    }
    let status = child
        .wait()
        .map_err(|e| format!("wl-copy gagal selesai: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("wl-copy gagal menyalin gambar".to_string())
    }
}

fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    if !has_bin("wl-copy") {
        return Err("Tool `wl-copy` belum terpasang di PATH".to_string());
    }
    let mut child = Command::new("wl-copy")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Gagal menjalankan wl-copy: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|e| format!("Gagal menulis teks ke clipboard: {e}"))?;
    }
    let status = child
        .wait()
        .map_err(|e| format!("wl-copy gagal selesai: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("wl-copy gagal menyalin teks".to_string())
    }
}

fn spawn_wf_recorder(
    out_path: &Path,
    scope: CaptureScope,
    region: Option<Region>,
    internal_audio: bool,
    mic_audio: bool,
) -> Result<(Child, Vec<String>), String> {
    let mut cmd = Command::new("wf-recorder");
    cmd.args(["-f", out_path.to_string_lossy().as_ref()]);

    if scope == CaptureScope::Area {
        let reg = region
            .filter(|r| r.is_valid())
            .ok_or_else(|| "Area rekaman terlalu kecil".to_string())?
            .even_for_video();
        cmd.args(["-g", &reg.to_grim_geometry()]);
    }

    let mut modules = Vec::new();
    match (internal_audio, mic_audio) {
        (true, true) => {
            let desk = default_internal_monitor().unwrap_or_else(|| "default_output".to_string());
            let mic = default_external_mic().unwrap_or_else(|| "default_input".to_string());
            let sink_name = format!("ds_rec_mix_{}", std::process::id());
            if let Some(m_null) = pactl_load(&[
                "module-null-sink",
                &format!("sink_name={sink_name}"),
                &format!("sink_properties=device.description={sink_name}"),
            ]) {
                modules.push(m_null);
                if let Some(m1) = pactl_load(&[
                    "module-loopback",
                    &format!("source={desk}"),
                    &format!("sink={sink_name}"),
                ]) {
                    modules.push(m1);
                }
                if let Some(m2) = pactl_load(&[
                    "module-loopback",
                    &format!("source={mic}"),
                    &format!("sink={sink_name}"),
                ]) {
                    modules.push(m2);
                }
                cmd.arg(format!("--audio={sink_name}.monitor"));
            } else {
                cmd.arg(format!("--audio={desk}"));
            }
        }
        (true, false) => {
            if let Some(dev) = default_internal_monitor() {
                cmd.arg(format!("--audio={dev}"));
            } else {
                cmd.arg("--audio");
            }
        }
        (false, true) => {
            if let Some(dev) = default_external_mic() {
                cmd.arg(format!("--audio={dev}"));
            } else {
                cmd.arg("--audio");
            }
        }
        (false, false) => {}
    }

    let child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Gagal memulai wf-recorder: {e}"))?;

    Ok((child, modules))
}

fn spawn_gpu_screen_recorder(
    out_path: &Path,
    scope: CaptureScope,
    region: Option<Region>,
    internal_audio: bool,
    mic_audio: bool,
) -> Result<Child, String> {
    let mut cmd = Command::new("gpu-screen-recorder");
    match scope {
        CaptureScope::Fullscreen => {
            cmd.args(["-w", "screen"]);
        }
        CaptureScope::Area => {
            let reg = region
                .filter(|r| r.is_valid())
                .ok_or_else(|| "Area rekaman terlalu kecil".to_string())?;
            cmd.args(["-w", "region", "-region", &reg.to_gsr_region()]);
        }
    }
    cmd.args([
        "-c",
        "mp4",
        "-f",
        "60",
        "-ac",
        "aac",
        "-o",
        out_path.to_string_lossy().as_ref(),
    ]);

    match (internal_audio, mic_audio) {
        (true, true) => {
            let desk = default_internal_monitor().unwrap_or_else(|| "default_output".to_string());
            let mic = default_external_mic().unwrap_or_else(|| "default_input".to_string());
            cmd.args(["-a", &format!("{desk}|{mic}")]);
        }
        (true, false) => {
            let desk = default_internal_monitor().unwrap_or_else(|| "default_output".to_string());
            cmd.args(["-a", &desk]);
        }
        (false, true) => {
            let mic = default_external_mic().unwrap_or_else(|| "default_input".to_string());
            cmd.args(["-a", &mic]);
        }
        (false, false) => {}
    }

    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Gagal memulai gpu-screen-recorder: {e}"))
}

fn pactl_load(args: &[&str]) -> Option<String> {
    let out = Command::new("pactl")
        .arg("load-module")
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let id = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if id.is_empty() {
        None
    } else {
        Some(id)
    }
}

fn default_internal_monitor() -> Option<String> {
    let out = Command::new("pactl")
        .arg("get-default-sink")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let sink = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if sink.is_empty() {
        None
    } else {
        Some(format!("{sink}.monitor"))
    }
}

fn default_external_mic() -> Option<String> {
    let out = Command::new("pactl")
        .arg("get-default-source")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let src = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if src.is_empty() {
        None
    } else {
        Some(src)
    }
}

static CUSTOM_DIRS: Mutex<(Option<PathBuf>, Option<PathBuf>)> = Mutex::new((None, None));

pub fn set_custom_dirs(screenshots: Option<&str>, recordings: Option<&str>) {
    let clean = |v: Option<&str>| -> Option<PathBuf> {
        v.map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    };
    if let Ok(mut guard) = CUSTOM_DIRS.lock() {
        *guard = (clean(screenshots), clean(recordings));
    }
}

fn screenshots_dir() -> PathBuf {
    if let Ok(guard) = CUSTOM_DIRS.lock() {
        if let Some(ref p) = guard.0 {
            return p.clone();
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    PathBuf::from(home).join("Pictures/Screenshots")
}

fn recordings_dir() -> PathBuf {
    if let Ok(guard) = CUSTOM_DIRS.lock() {
        if let Some(ref p) = guard.1 {
            return p.clone();
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    PathBuf::from(home).join("Videos/Recordings")
}

fn unique_path(candidate: PathBuf) -> PathBuf {
    if !candidate.exists() {
        return candidate;
    }
    let stem = candidate
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "capture".to_string());
    let ext = candidate
        .extension()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "png".to_string());
    let parent = candidate.parent().unwrap_or_else(|| Path::new("/tmp"));
    for n in 1..1000 {
        let alt = parent.join(format!("{stem}-{n}.{ext}"));
        if !alt.exists() {
            return alt;
        }
    }
    candidate
}

fn temp_capture_path(tag: &str) -> PathBuf {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("dawnshell-{tag}-{}-{ms}.png", std::process::id()))
}

fn timestamp_slug() -> String {
    glib::DateTime::now_local()
        .and_then(|dt| dt.format("%Y-%m-%d-%H%M%S"))
        .map(|s| s.to_string())
        .unwrap_or_else(|_| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs().to_string())
                .unwrap_or_else(|_| "0".to_string())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_normalizes_reverse_drag_and_even_video_dimensions() {
        let reg = Region::from_points(400.0, 300.0, 100.0, 101.0);
        assert_eq!(
            reg,
            Region {
                x: 100,
                y: 101,
                w: 300,
                h: 199
            }
        );
        assert!(reg.is_valid());
        assert_eq!(reg.to_grim_geometry(), "100,101 300x199");
        assert_eq!(reg.to_gsr_region(), "300x198+100+101");
    }

    #[test]
    fn tiny_region_is_rejected() {
        let tiny = Region::from_points(10.0, 10.0, 14.0, 14.0);
        assert!(!tiny.is_valid());
    }
}
