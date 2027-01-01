use crate::settings::Settings;
use crate::widgets::avatar::AvatarView;
use gtk::prelude::*;
use gtk::{gdk, glib, pango, Align, Box, Grid, Label, Orientation};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{mpsc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

struct StaticSpecs {
    user: String,
    hostname: String,
    os_short: String,
    device: String,
    cpu: String,
    kernel_short: String,
    display: String,
}

struct DiskCache {
    value: String,
    fetched_at: Option<Instant>,
    in_flight: bool,
}

fn disk_cache() -> &'static Mutex<DiskCache> {
    static CACHE: OnceLock<Mutex<DiskCache>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(DiskCache {
            value: "—".to_string(),
            fetched_at: None,
            in_flight: false,
        })
    })
}

fn static_specs() -> &'static StaticSpecs {
    static SPECS: OnceLock<StaticSpecs> = OnceLock::new();
    SPECS.get_or_init(|| {
        let user = std::env::var("USER").unwrap_or_else(|_| "user".to_string());
        let hostname = read_trim("/etc/hostname")
            .or_else(|| read_trim("/proc/sys/kernel/hostname"))
            .unwrap_or_else(|| "localhost".to_string());

        let os_raw = std::fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|text| {
                text.lines()
                    .find_map(|l| {
                        l.strip_prefix("PRETTY_NAME=")
                            .or_else(|| l.strip_prefix("NAME="))
                    })
                    .map(|v| v.trim_matches('"').to_string())
            })
            .unwrap_or_else(|| "Linux".to_string());
        let os_short = os_raw
            .split(" Linux")
            .next()
            .unwrap_or(&os_raw)
            .trim()
            .to_string();

        let vendor = read_trim("/sys/devices/virtual/dmi/id/sys_vendor").unwrap_or_default();
        let product = read_trim("/sys/devices/virtual/dmi/id/product_name").unwrap_or_default();
        let device = clean_device_name(&vendor, &product);

        let cpu_raw = std::fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|text| {
                text.lines()
                    .find_map(|l| l.strip_prefix("model name"))
                    .and_then(|v| v.split(':').nth(1))
                    .map(|v| v.trim().to_string())
            })
            .unwrap_or_else(|| "CPU".to_string());
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(0);
        let cpu = clean_cpu_name(&cpu_raw, cores);

        let kernel_raw = read_trim("/proc/sys/kernel/osrelease").unwrap_or_default();
        let kernel_short = short_kernel(&kernel_raw);

        let display = read_display_label();

        StaticSpecs {
            user,
            hostname,
            os_short,
            device,
            cpu,
            kernel_short,
            display,
        }
    })
}

/// Kartu profil ringkas & senada dengan Control Center (lebar identik `396px`,
/// grid flat tonal 2×2 satu baris, 0 blokir I/O di main thread agar morph mulus).
pub struct ProfilePopup {
    pub content: Box,
    avatar: AvatarView,
    name_lbl: Label,
    sub_lbl: Label,
    uptime_lbl: Label,
    ram_lbl: Label,
    disk_lbl: Label,
    settings: Rc<RefCell<Settings>>,
}

impl ProfilePopup {
    pub fn new(settings: Rc<RefCell<Settings>>) -> Self {
        let specs = static_specs();
        let content = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(10)
            .css_classes(["profile-card"])
            .build();

        // 1. Header ringkas: Avatar + Identitas + Pill Uptime
        let header = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(12)
            .valign(Align::Center)
            .css_classes(["profile-header"])
            .build();

        let avatar = AvatarView::new(46, settings.borrow().profile_avatar.as_deref());
        avatar.area.set_valign(Align::Center);
        header.append(&avatar.area);

        let titles = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(2)
            .valign(Align::Center)
            .hexpand(true)
            .build();
        let name_lbl = Label::builder()
            .halign(Align::Start)
            .ellipsize(pango::EllipsizeMode::End)
            .css_classes(["profile-name"])
            .build();
        let sub_lbl = Label::builder()
            .label(&format!(
                "{}@{} · {}",
                specs.user, specs.hostname, specs.os_short
            ))
            .halign(Align::Start)
            .ellipsize(pango::EllipsizeMode::End)
            .css_classes(["profile-sub"])
            .build();
        titles.append(&name_lbl);
        titles.append(&sub_lbl);
        header.append(&titles);

        let uptime_pill = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .valign(Align::Center)
            .css_classes(["profile-uptime-pill"])
            .build();
        let dot = Box::builder()
            .width_request(6)
            .height_request(6)
            .valign(Align::Center)
            .css_classes(["profile-uptime-dot"])
            .build();
        let uptime_lbl = Label::builder()
            .label(&read_uptime())
            .css_classes(["profile-uptime-val"])
            .build();
        uptime_pill.append(&dot);
        uptime_pill.append(&uptime_lbl);
        header.append(&uptime_pill);
        content.append(&header);

        // 2. Grid 2×2 tonal datar (4 metrik inti, masing-masing 1 baris tetap — bebas reflow)
        let grid = Grid::builder()
            .row_spacing(8)
            .column_spacing(8)
            .column_homogeneous(true)
            .css_classes(["profile-grid"])
            .build();

        let (dev_cell, _) = build_metric_tile("PERANGKAT", &specs.device);
        let (cpu_cell, _) = build_metric_tile("PROSESOR", &specs.cpu);
        let (ram_cell, ram_lbl) = build_metric_tile("MEMORI", &read_mem_usage());
        let (disk_cell, disk_lbl) = build_metric_tile("PENYIMPANAN", "—");

        grid.attach(&dev_cell, 0, 0, 1, 1);
        grid.attach(&cpu_cell, 1, 0, 1, 1);
        grid.attach(&ram_cell, 0, 1, 1, 1);
        grid.attach(&disk_cell, 1, 1, 1, 1);
        content.append(&grid);

        // 3. Footer 1 baris: sesi + kernel + resolusi
        let footer = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .valign(Align::Center)
            .css_classes(["profile-footer"])
            .build();
        footer.append(
            &Label::builder()
                .label("DawnShell · Umbriel")
                .halign(Align::Start)
                .hexpand(true)
                .ellipsize(pango::EllipsizeMode::End)
                .css_classes(["profile-footer-text"])
                .build(),
        );
        let right_meta = if specs.kernel_short.is_empty() {
            specs.display.clone()
        } else {
            format!("Kernel {} · {}", specs.kernel_short, specs.display)
        };
        footer.append(
            &Label::builder()
                .label(&right_meta)
                .halign(Align::End)
                .ellipsize(pango::EllipsizeMode::End)
                .css_classes(["profile-footer-meta"])
                .build(),
        );
        content.append(&footer);

        let this = Self {
            content,
            avatar,
            name_lbl,
            sub_lbl,
            uptime_lbl,
            ram_lbl,
            disk_lbl,
            settings,
        };
        this.refresh();
        this
    }

    pub fn refresh(&self) {
        let (name, avatar_path) = {
            let s = self.settings.borrow();
            (s.display_name(), s.profile_avatar.clone())
        };
        self.avatar.set_path(avatar_path.as_deref());
        set_label_if_changed(&self.name_lbl, &name);

        let specs = static_specs();
        let sub = format!("{}@{} · {}", specs.user, specs.hostname, specs.os_short);
        set_label_if_changed(&self.sub_lbl, &sub);
        set_label_if_changed(&self.uptime_lbl, &read_uptime());
        set_label_if_changed(&self.ram_lbl, &read_mem_usage());

        self.refresh_disk_async();
    }

    fn refresh_disk_async(&self) {
        let should_fetch = {
            let Ok(mut cache) = disk_cache().lock() else {
                return;
            };
            set_label_if_changed(&self.disk_lbl, &cache.value);
            let stale = cache
                .fetched_at
                .map(|t| t.elapsed() >= Duration::from_secs(30))
                .unwrap_or(true);
            if stale && !cache.in_flight {
                cache.in_flight = true;
                true
            } else {
                false
            }
        };

        if !should_fetch {
            return;
        }

        let (tx, rx) = mpsc::channel::<Option<String>>();
        thread::spawn(move || {
            let _ = tx.send(disk_usage());
        });

        let lbl = self.disk_lbl.clone();
        glib::timeout_add_local(Duration::from_millis(40), move || match rx.try_recv() {
            Ok(res) => {
                if let Ok(mut cache) = disk_cache().lock() {
                    cache.in_flight = false;
                    cache.fetched_at = Some(Instant::now());
                    if let Some(val) = res {
                        cache.value = val;
                    }
                    set_label_if_changed(&lbl, &cache.value);
                }
                glib::ControlFlow::Break
            }
            Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(mpsc::TryRecvError::Disconnected) => {
                if let Ok(mut cache) = disk_cache().lock() {
                    cache.in_flight = false;
                }
                glib::ControlFlow::Break
            }
        });
    }
}

fn build_metric_tile(label: &str, value: &str) -> (Box, Label) {
    let cell = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(3)
        .hexpand(true)
        .css_classes(["profile-cell"])
        .build();
    cell.append(
        &Label::builder()
            .label(label)
            .halign(Align::Start)
            .css_classes(["profile-key"])
            .build(),
    );
    let val_lbl = Label::builder()
        .label(value)
        .halign(Align::Start)
        .ellipsize(pango::EllipsizeMode::End)
        .css_classes(["profile-val"])
        .build();
    cell.append(&val_lbl);
    (cell, val_lbl)
}

fn set_label_if_changed(lbl: &Label, text: &str) {
    if lbl.text().as_str() != text {
        lbl.set_label(text);
    }
}

fn read_trim(path: &str) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn read_display_label() -> String {
    let hz = gdk::Display::default()
        .and_then(|d| d.monitors().item(0).and_downcast::<gdk::Monitor>())
        .map(|m| m.refresh_rate() / 1000)
        .unwrap_or(0);

    // Prioritaskan resolusi fisik panel dari DRM agar fractional scaling (mis. 1.25x) tetap akurat
    let native = std::fs::read_dir("/sys/class/drm").ok().and_then(|rd| {
        for entry in rd.flatten() {
            let p = entry.path();
            if read_trim(&p.join("status").to_string_lossy()).as_deref() == Some("connected") {
                if let Ok(modes) = std::fs::read_to_string(p.join("modes")) {
                    if let Some(first) = modes
                        .lines()
                        .next()
                        .map(str::trim)
                        .filter(|s| s.contains('x'))
                    {
                        return Some(first.replace('x', "×"));
                    }
                }
            }
        }
        None
    });

    let res = native.or_else(|| {
        gdk::Display::default()
            .and_then(|d| d.monitors().item(0).and_downcast::<gdk::Monitor>())
            .map(|mon| {
                let g = mon.geometry();
                format!("{}×{}", g.width(), g.height())
            })
    });

    match (res, hz > 0) {
        (Some(r), true) => format!("{r} {hz}Hz"),
        (Some(r), false) => r,
        _ => "Wayland".to_string(),
    }
}

fn read_uptime() -> String {
    read_trim("/proc/uptime")
        .and_then(|v| {
            v.split_whitespace()
                .next()
                .and_then(|s| s.parse::<f64>().ok())
        })
        .map(|up| {
            let secs = up as u64;
            let hours = secs / 3600;
            let mins = (secs % 3600) / 60;
            if hours > 0 {
                format!("{hours}j {mins}m")
            } else {
                format!("{mins}m")
            }
        })
        .unwrap_or_else(|| "0m".to_string())
}

fn read_mem_usage() -> String {
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| {
            let get = |key: &str| {
                text.lines()
                    .find(|l| l.starts_with(key))
                    .and_then(|l| l.split_whitespace().nth(1))
                    .and_then(|v| v.parse::<f64>().ok())
            };
            match (get("MemTotal:"), get("MemAvailable:")) {
                (Some(total), Some(avail)) => Some(format!(
                    "{:.1} / {:.1} GiB",
                    (total - avail) / 1_048_576.0,
                    total / 1_048_576.0
                )),
                _ => None,
            }
        })
        .unwrap_or_else(|| "—".to_string())
}

fn disk_usage() -> Option<String> {
    let out = std::process::Command::new("df")
        .args(["-h", "--output=size,used,pcent", "/"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().nth(1)?;
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.len() == 3 {
        Some(format!("{} / {} · {}", parts[1], parts[0], parts[2]))
    } else {
        None
    }
}

fn clean_device_name(vendor: &str, product: &str) -> String {
    let v = vendor.trim();
    let p = product.trim();
    let combined = if p.is_empty() {
        v.to_string()
    } else if v.is_empty() || p.to_ascii_lowercase().starts_with(&v.to_ascii_lowercase()) {
        p.to_string()
    } else {
        format!("{v} {p}")
    };
    let collapsed = combined.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        "Linux PC".to_string()
    } else {
        collapsed
    }
}

fn clean_cpu_name(raw: &str, cores: usize) -> String {
    let mut s = raw
        .replace("(R)", "")
        .replace("(TM)", "")
        .replace("Processor", "");
    if let Some(idx) = s.find(" with ") {
        s.truncate(idx);
    }
    if let Some(idx) = s.find(" @ ") {
        s.truncate(idx);
    }
    let clean = s
        .replace("CPU", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let base = if clean.is_empty() { "CPU" } else { &clean };
    if cores > 0 {
        format!("{base} · {cores}T")
    } else {
        base.to_string()
    }
}

fn short_kernel(raw: &str) -> String {
    raw.split('-').next().unwrap_or(raw).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_verbose_cpu_and_kernel_strings() {
        assert_eq!(
            clean_cpu_name("AMD Ryzen 5 7535HS with Radeon Graphics", 12),
            "AMD Ryzen 5 7535HS · 12T"
        );
        assert_eq!(
            clean_cpu_name("Intel(R) Core(TM) i7-12700H CPU @ 2.30GHz", 20),
            "Intel Core i7-12700H · 20T"
        );
        assert_eq!(short_kernel("6.18.2-2-cachyos"), "6.18.2");
        assert_eq!(
            clean_device_name("LENOVO", "Lenovo IdeaPad Slim 5"),
            "Lenovo IdeaPad Slim 5"
        );
    }
}
