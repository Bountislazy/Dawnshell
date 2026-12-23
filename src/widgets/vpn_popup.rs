use crate::icons;
use gtk::prelude::*;
use gtk::{glib, Align, Box, Button, Image, Label, Orientation, ProgressBar};
use std::cell::Cell;
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

const MODES: [(&str, &str, &str); 3] = [
    ("WARP", "warp", "network-vpn-symbolic"),
    ("WARP+DoH", "warp+doh", "security-high-symbolic"),
    ("DNS saja", "doh", "network-server-symbolic"),
];

pub struct VpnPopup {
    pub content: Box,
    status_label: Label,
    detail_label: Label,
    bar: ProgressBar,
    mode_val: Label,
    dns_val: Label,
    mode_buttons: Vec<Button>,
    connect_btn: Button,
    gen: Rc<Cell<u64>>,
    connected: Rc<Cell<bool>>,
}

impl VpnPopup {
    pub fn new() -> Self {
        let content = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(10)
            .css_classes(["battery-popup", "vpn-popup"])
            .build();

        let header = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .css_classes(["popup-header"])
            .build();
        header.append(
            &Label::builder()
                .label("1.1.1.1 WARP")
                .hexpand(true)
                .halign(Align::Start)
                .css_classes(["popup-title"])
                .build(),
        );
        let refresh_btn = Button::builder()
            .child(
                &Image::builder()
                    .icon_name("view-refresh-symbolic")
                    .pixel_size(15)
                    .build(),
            )
            .tooltip_text("Perbarui status")
            .css_classes(["popup-icon-btn"])
            .build();
        header.append(&refresh_btn);
        content.append(&header);

        // Hero card ala Baterai: ikon badge + judul besar + status + bar animasi
        let hero = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .css_classes(["battery-hero", "vpn-hero"])
            .build();
        let hero_top = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(12)
            .valign(Align::Center)
            .build();
        let icon_wrap = Box::builder()
            .halign(Align::Center)
            .valign(Align::Center)
            .css_classes(["battery-hero-icon-wrap", "vpn-hero-icon-wrap"])
            .build();
        let hero_icon = icons::image(&["vpn", "shield"], "network-vpn-symbolic", 24);
        hero_icon.add_css_class("battery-hero-icon");
        hero_icon.add_css_class("vpn-hero-icon");
        hero_icon.set_halign(Align::Center);
        hero_icon.set_valign(Align::Center);
        hero_icon.set_hexpand(true);
        icon_wrap.append(&hero_icon);

        let hero_text = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(1)
            .hexpand(true)
            .build();
        hero_text.append(
            &Label::builder()
                .label("1.1.1.1")
                .halign(Align::Start)
                .css_classes(["battery-hero-pct"])
                .build(),
        );
        let status_label = Label::builder()
            .label("Memuat status WARP...")
            .halign(Align::Start)
            .css_classes(["battery-hero-status"])
            .build();
        hero_text.append(&status_label);
        let detail_label = Label::builder()
            .label("Cloudflare WARP")
            .halign(Align::Start)
            .wrap(true)
            .css_classes(["battery-hero-eta"])
            .build();
        hero_text.append(&detail_label);
        hero_top.append(&icon_wrap);
        hero_top.append(&hero_text);

        let bar = ProgressBar::builder()
            .fraction(0.0)
            .css_classes(["battery-level-bar", "vpn-level-bar"])
            .build();
        hero.append(&hero_top);
        hero.append(&bar);
        content.append(&hero);

        // Mini stat cards ala Baterai
        let make_stat = |label: &str| {
            let card = Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(2)
                .css_classes(["battery-stat-card"])
                .build();
            card.append(
                &Label::builder()
                    .label(label)
                    .halign(Align::Start)
                    .css_classes(["battery-stat-lbl"])
                    .build(),
            );
            let val = Label::builder()
                .label("--")
                .halign(Align::Start)
                .css_classes(["battery-stat-val"])
                .build();
            card.append(&val);
            (card, val)
        };
        let stats = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .homogeneous(true)
            .build();
        let (mode_card, mode_val) = make_stat("Mode");
        let (region_card, region_val) = make_stat("Region");
        region_val.set_label("Otomatis");
        let (dns_card, dns_val) = make_stat("DNS");
        stats.append(&mode_card);
        stats.append(&region_card);
        stats.append(&dns_card);
        content.append(&stats);

        // Segmented mode ala Profil Daya
        content.append(
            &Label::builder()
                .label("Mode Koneksi")
                .halign(Align::Start)
                .css_classes(["battery-section-lbl"])
                .build(),
        );
        let mode_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(6)
            .homogeneous(true)
            .css_classes(["battery-profile-row"])
            .build();
        let mut mode_buttons = Vec::new();
        for (label, _mode, icon) in MODES {
            let inner = Box::builder()
                .orientation(Orientation::Vertical)
                .spacing(4)
                .halign(Align::Center)
                .valign(Align::Center)
                .build();
            inner.append(
                &Image::builder().icon_name(icon).pixel_size(16).build(),
            );
            inner.append(
                &Label::builder()
                    .label(label)
                    .css_classes(["battery-profile-lbl"])
                    .build(),
            );
            let btn = Button::builder()
                .child(&inner)
                .css_classes(["battery-profile-btn", "vpn-mode-btn"])
                .build();
            mode_row.append(&btn);
            mode_buttons.push(btn);
        }
        content.append(&mode_row);

        let connect_btn = Button::builder()
            .label("Connect")
            .css_classes(["wifi-connect-btn", "vpn-connect-btn"])
            .build();
        content.append(&connect_btn);

        let this = Self {
            content,
            status_label,
            detail_label,
            bar,
            mode_val,
            dns_val,
            mode_buttons,
            connect_btn,
            gen: Rc::new(Cell::new(0)),
            connected: Rc::new(Cell::new(false)),
        };

        for (i, btn) in this.mode_buttons.iter().enumerate() {
            let ctx = this.ctx();
            let mode = MODES[i].1.to_string();
            btn.connect_clicked(move |_| {
                ctx.status.set_label("Mengatur mode...");
                run_async(vec!["mode".into(), mode.clone()], &ctx);
            });
        }
        {
            let ctx = this.ctx();
            let connected = this.connected.clone();
            this.connect_btn.connect_clicked(move |_| {
                if connected.get() {
                    ctx.status.set_label("Memutuskan WARP...");
                    animate_bar(&ctx.bar, 0.15);
                    run_async(vec!["disconnect".into()], &ctx);
                } else {
                    ctx.status.set_label("Menghubungkan WARP...");
                    animate_bar(&ctx.bar, 0.65);
                    run_async(vec!["connect".into()], &ctx);
                }
            });
        }
        {
            let ctx = this.ctx();
            refresh_btn.connect_clicked(move |_| load_status_async(&ctx));
        }

        this.refresh();
        this
    }

    fn ctx(&self) -> Ctx {
        Ctx {
            status: self.status_label.clone(),
            detail: self.detail_label.clone(),
            bar: self.bar.clone(),
            mode_val: self.mode_val.clone(),
            dns_val: self.dns_val.clone(),
            mode_buttons: self.mode_buttons.clone(),
            connect_btn: self.connect_btn.clone(),
            gen: self.gen.clone(),
            connected: self.connected.clone(),
        }
    }

    pub fn refresh(&self) {
        load_status_async(&self.ctx());
    }
}

#[derive(Clone)]
struct Ctx {
    status: Label,
    detail: Label,
    bar: ProgressBar,
    mode_val: Label,
    dns_val: Label,
    mode_buttons: Vec<Button>,
    connect_btn: Button,
    gen: Rc<Cell<u64>>,
    connected: Rc<Cell<bool>>,
}

/// Animasi bar fluid (ease-out) menuju target.
fn animate_bar(bar: &ProgressBar, target: f64) {
    let start = bar.fraction();
    let bar = bar.clone();
    let step = Rc::new(Cell::new(0u32));
    glib::timeout_add_local(Duration::from_millis(16), move || {
        let n = step.get() + 1;
        step.set(n);
        let t = (n as f64 / 28.0).min(1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        bar.set_fraction(start + (target - start) * eased);
        if t >= 1.0 {
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
}

fn run_warp(args: &[String]) -> String {
    match Command::new("warp-cli").arg("--accept-tos").args(args).output() {
        Ok(out) => {
            String::from_utf8_lossy(&out.stdout).to_string()
                + &String::from_utf8_lossy(&out.stderr)
        }
        Err(_) => "NOT_INSTALLED".to_string(),
    }
}

fn load_status_async(ctx: &Ctx) {
    let my_gen = ctx.gen.get().wrapping_add(1);
    ctx.gen.set(my_gen);
    let (tx, rx) = mpsc::channel::<String>();
    thread::spawn(move || {
        let status = run_warp(&["status".into()]);
        let mode = if status.trim() == "NOT_INSTALLED" {
            String::new()
        } else {
            run_warp(&["mode".into()])
        };
        let _ = tx.send(format!("{status}\n@@MODE@@\n{mode}"));
    });
    poll(ctx, my_gen, rx, false);
}

fn run_async(args: Vec<String>, ctx: &Ctx) {
    let my_gen = ctx.gen.get().wrapping_add(1);
    ctx.gen.set(my_gen);
    let (tx, rx) = mpsc::channel::<String>();
    thread::spawn(move || {
        if args.first().map(|s| s.as_str()) == Some("connect") {
            let _ = run_warp(&[
                "registration".into(),
                "new".into(),
            ]);
        }
        let _ = tx.send(run_warp(&args));
    });
    poll(ctx, my_gen, rx, true);
}

fn poll(ctx: &Ctx, my_gen: u64, rx: mpsc::Receiver<String>, reload: bool) {
    let ctx = ctx.clone();
    glib::timeout_add_local(Duration::from_millis(200), move || {
        if ctx.gen.get() != my_gen {
            return glib::ControlFlow::Break;
        }
        match rx.try_recv() {
            Ok(text) => {
                if reload && text.trim() != "NOT_INSTALLED" {
                    load_status_async(&ctx);
                } else {
                    apply_status(&ctx, &text);
                }
                glib::ControlFlow::Break
            }
            Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
        }
    });
}

fn apply_status(ctx: &Ctx, text: &str) {
    let (status_text, mode_text) = match text.split_once("@@MODE@@") {
        Some((s, m)) => (s, m),
        None => (text, ""),
    };
    if status_text.trim() == "NOT_INSTALLED" {
        ctx.connected.set(false);
        ctx.status.set_label("WARP belum terinstall");
        ctx.detail.set_label(
            "yay -S cloudflare-warp-bin, lalu sudo systemctl enable --now warp-svc",
        );
        animate_bar(&ctx.bar, 0.0);
        ctx.connect_btn.set_label("Connect");
        ctx.connect_btn.set_sensitive(false);
        for b in &ctx.mode_buttons {
            b.set_sensitive(false);
        }
        return;
    }
    ctx.connect_btn.set_sensitive(true);
    for b in &ctx.mode_buttons {
        b.set_sensitive(true);
    }
    let lower = status_text.to_lowercase();
    let connected = lower.contains("connected") && !lower.contains("disconnected");
    ctx.connected.set(connected);
    if connected {
        ctx.status.set_label("Terhubung — trafik terenkripsi");
        animate_bar(&ctx.bar, 1.0);
        ctx.connect_btn.set_label("Disconnect");
    } else if lower.contains("connecting") {
        ctx.status.set_label("Menghubungkan...");
        animate_bar(&ctx.bar, 0.65);
        ctx.connect_btn.set_label("Connect");
    } else if lower.contains("registration") {
        ctx.status.set_label("Belum terdaftar — klik Connect");
        animate_bar(&ctx.bar, 0.0);
        ctx.connect_btn.set_label("Connect");
    } else {
        ctx.status.set_label("Mati — klik Connect untuk aktif");
        animate_bar(&ctx.bar, 0.0);
        ctx.connect_btn.set_label("Connect");
    }
    ctx.detail.set_label("Cloudflare WARP • region otomatis terdekat");

    // Mode aktif dari `warp-cli mode`
    let mode_lower = mode_text.to_lowercase();
    let active = if mode_lower.contains("warp+doh") || mode_lower.contains("warp with doh") {
        Some(1)
    } else if mode_lower.contains("doh") {
        Some(2)
    } else if mode_lower.contains("warp") {
        Some(0)
    } else {
        None
    };
    for (i, btn) in ctx.mode_buttons.iter().enumerate() {
        if Some(i) == active {
            btn.add_css_class("active");
        } else {
            btn.remove_css_class("active");
        }
    }
    ctx.mode_val.set_label(match active {
        Some(0) => "WARP",
        Some(1) => "WARP+DoH",
        Some(2) => "DNS",
        _ => "--",
    });
    ctx.dns_val.set_label(match active {
        Some(1) | Some(2) => "1.1.1.1",
        Some(0) => "WARP",
        _ => "--",
    });
}
