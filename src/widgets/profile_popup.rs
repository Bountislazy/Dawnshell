use crate::settings::Settings;
use crate::widgets::avatar::AvatarView;
use gtk::prelude::*;
use gtk::{gdk, Align, Box, Grid, Label, Orientation};
use std::cell::RefCell;
use std::rc::Rc;

/// Kartu profil: spesifikasi laptop + user. Muncul dari avatar bar
/// lewat PopupManager yang sama dengan kartu Wi-Fi (slide identik).
pub struct ProfilePopup {
    pub content: Box,
    avatar: AvatarView,
    name_lbl: Label,
    sub_lbl: Label,
    rows: Grid,
    settings: Rc<RefCell<Settings>>,
}

impl ProfilePopup {
    pub fn new(settings: Rc<RefCell<Settings>>) -> Self {
        let content = Box::new(Orientation::Vertical, 8);

        let header = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(12)
            .css_classes(["popup-header"])
            .build();
        let avatar = AvatarView::new(52, settings.borrow().profile_avatar.as_deref());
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
            .css_classes(["profile-name"])
            .build();
        let sub_lbl = Label::builder()
            .halign(Align::Start)
            .css_classes(["profile-sub"])
            .build();
        titles.append(&name_lbl);
        titles.append(&sub_lbl);
        header.append(&titles);
        content.append(&header);

        let rows = Grid::builder()
            .row_spacing(8)
            .column_spacing(8)
            .column_homogeneous(true)
            .css_classes(["profile-grid"])
            .build();
        content.append(&rows);

        let this = Self { content, avatar, name_lbl, sub_lbl, rows, settings };
        this.refresh();
        this
    }

    pub fn refresh(&self) {
        let (name, avatar_path) = {
            let s = self.settings.borrow();
            (s.display_name(), s.profile_avatar.clone())
        };
        self.avatar.set_path(avatar_path.as_deref());
        self.name_lbl.set_label(&name);
        let user = std::env::var("USER").unwrap_or_else(|_| "user".to_string());
        self.sub_lbl.set_label(&format!("{user}@{}", hostname()));

        while let Some(child) = self.rows.first_child() {
            self.rows.remove(&child);
        }
        for (i, (label, value)) in spec_rows().into_iter().enumerate() {
            let cell = Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(3)
                .hexpand(true)
                .css_classes(["profile-cell"])
                .build();
            cell.append(
                &Label::builder()
                    .label(label.to_uppercase())
                    .halign(Align::Start)
                    .css_classes(["profile-key"])
                    .build(),
            );
            cell.append(
                &Label::builder()
                    .label(&value)
                    .halign(Align::Start)
                    .wrap(true)
                    .css_classes(["profile-val"])
                    .build(),
            );
            self.rows.attach(&cell, (i % 2) as i32, (i / 2) as i32, 1, 1);
        }
    }
}

fn read_trim(path: &str) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn hostname() -> String {
    read_trim("/etc/hostname")
        .or_else(|| read_trim("/proc/sys/kernel/hostname"))
        .unwrap_or_else(|| "localhost".to_string())
}

fn spec_rows() -> Vec<(&'static str, String)> {
    let mut rows: Vec<(&'static str, String)> = Vec::new();

    let vendor = read_trim("/sys/devices/virtual/dmi/id/sys_vendor").unwrap_or_default();
    let product = read_trim("/sys/devices/virtual/dmi/id/product_name").unwrap_or_default();
    let device = format!("{vendor} {product}").trim().to_string();
    if !device.is_empty() {
        rows.push(("Laptop", device));
    }

    let os = std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|text| {
            text.lines()
                .find_map(|l| l.strip_prefix("PRETTY_NAME="))
                .map(|v| v.trim_matches('"').to_string())
        })
        .unwrap_or_else(|| "Linux".to_string());
    let kernel = read_trim("/proc/sys/kernel/osrelease").unwrap_or_default();
    rows.push(("OS", format!("{os} · kernel {kernel}")));

    if let Some(cpu) = std::fs::read_to_string("/proc/cpuinfo").ok().and_then(|text| {
        text.lines()
            .find_map(|l| l.strip_prefix("model name"))
            .and_then(|v| v.split(':').nth(1))
            .map(|v| v.trim().to_string())
    }) {
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0);
        rows.push(("CPU", format!("{cpu} ({cores} thread)")));
    }

    if let Some(gpu) = gpu_name() {
        rows.push(("GPU", gpu));
    }

    if let Some(mem) = std::fs::read_to_string("/proc/meminfo").ok().and_then(|text| {
        let get = |key: &str| {
            text.lines()
                .find(|l| l.starts_with(key))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse::<f64>().ok())
        };
        match (get("MemTotal:"), get("MemAvailable:")) {
            (Some(total), Some(avail)) => Some(format!(
                "{:.1} / {:.1} GiB terpakai",
                (total - avail) / 1_048_576.0,
                total / 1_048_576.0
            )),
            _ => None,
        }
    }) {
        rows.push(("RAM", mem));
    }

    if let Some(disk) = disk_usage() {
        rows.push(("Disk /", disk));
    }

    if let Some(mon) = gdk::Display::default()
        .and_then(|d| d.monitors().item(0).and_downcast::<gdk::Monitor>())
    {
        let g = mon.geometry();
        let scale = mon.scale_factor();
        rows.push((
            "Layar",
            format!(
                "{}×{} @{}x{}",
                g.width() * scale,
                g.height() * scale,
                scale,
                mon.refresh_rate() / 1000
            ),
        ));
    }

    if let Some(up) = read_trim("/proc/uptime")
        .and_then(|v| v.split_whitespace().next().and_then(|s| s.parse::<f64>().ok()))
    {
        let secs = up as u64;
        rows.push((
            "Uptime",
            format!("{}j {}m", secs / 3600, (secs % 3600) / 60),
        ));
    }

    let shell = std::env::var("SHELL").unwrap_or_default();
    if !shell.is_empty() {
        rows.push(("Shell", shell.rsplit('/').next().unwrap_or(&shell).to_string()));
    }
    rows.push(("Desktop", "DawnShell · Umbriel (Wayland)".to_string()));
    rows
}

fn gpu_name() -> Option<String> {
    let rd = std::fs::read_dir("/sys/class/drm").ok()?;
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let vendor = read_trim(&format!("/sys/class/drm/{name}/device/vendor"))?;
        return Some(match vendor.as_str() {
            "0x1002" => "AMD Radeon (integrated)".to_string(),
            "0x8086" => "Intel integrated graphics".to_string(),
            "0x10de" => "NVIDIA GPU".to_string(),
            other => format!("GPU {other}"),
        });
    }
    None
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
        Some(format!("{} / {} ({})", parts[1], parts[0], parts[2]))
    } else {
        None
    }
}
