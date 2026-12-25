use crate::context_menu::{self, MenuItem};
use gtk::prelude::*;
use gtk::{gdk, glib, Box, Button, Calendar, Label, Orientation, PositionType};
use std::cell::Cell;

pub struct CalendarPopup {
    pub content: Box,
    day_num_label: Label,
    weekday_label: Label,
    month_year_label: Label,
    calendar: Calendar,
    // Tanggal terakhir yang sudah ditampilkan; refresh() saat popup dibuka
    // dilewati bila hari belum berganti (hindari select_day + set_label +
    // relayout grid kalender di jalur buka popup).
    last_shown: Cell<Option<(i32, i32, i32)>>,
}

impl CalendarPopup {
    pub fn new() -> Self {
        // Layout melebar (horizontal) agar ringkas secara vertikal dan tidak menutupi tengah layar
        let content = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .css_classes(["calendar-popup"])
            .build();
        let cal_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(14)
            .build();

        let (day_num, weekday, month_year) = today_parts();

        let side = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(4)
            .valign(gtk::Align::Center)
            .width_request(116)
            .css_classes(["calendar-side"])
            .build();

        let day_num_label = Label::builder()
            .label(&day_num)
            .halign(gtk::Align::Start)
            .css_classes(["calendar-day-num"])
            .build();

        let weekday_label = Label::builder()
            .label(&weekday)
            .halign(gtk::Align::Start)
            .css_classes(["calendar-weekday"])
            .build();

        let month_year_label = Label::builder()
            .label(&month_year)
            .halign(gtk::Align::Start)
            .css_classes(["calendar-month-year"])
            .build();

        let today_btn = Button::builder()
            .label("Hari Ini")
            .halign(gtk::Align::Start)
            .margin_top(8)
            .css_classes(["calendar-today-btn"])
            .build();

        side.append(&day_num_label);
        side.append(&weekday_label);
        side.append(&month_year_label);
        side.append(&today_btn);

        let calendar = Calendar::builder()
            .show_heading(true)
            .show_day_names(true)
            .hexpand(true)
            .css_classes(["calendar-view"])
            .build();

        let cal_btn = calendar.clone();
        let dn_btn = day_num_label.clone();
        let wd_btn = weekday_label.clone();
        let my_btn = month_year_label.clone();
        today_btn.connect_clicked(move |_| {
            jump_to_today(&cal_btn, &dn_btn, &wd_btn, &my_btn);
        });

        cal_row.append(&side);
        cal_row.append(&calendar);
        content.append(&cal_row);

        // Klik kanan pada kartu Kalender: Lompat ke Hari Ini & Salin Tanggal
        let cal_ctx = calendar.clone();
        let dn_ctx = day_num_label.clone();
        let wd_ctx = weekday_label.clone();
        let my_ctx = month_year_label.clone();
        context_menu::attach_right_click(&content, move |target, x, y| {
            let cal_j = cal_ctx.clone();
            let dn_j = dn_ctx.clone();
            let wd_j = wd_ctx.clone();
            let my_j = my_ctx.clone();

            let items = vec![
                MenuItem::header("Kalender"),
                MenuItem::action("x-office-calendar", "Lompat ke Hari Ini", move || {
                    jump_to_today(&cal_j, &dn_j, &wd_j, &my_j);
                }),
                MenuItem::action("edit-copy-symbolic", "Salin Tanggal Hari Ini", || {
                    if let (Some(display), Ok(now)) =
                        (gdk::Display::default(), glib::DateTime::now_local())
                    {
                        if let Ok(formatted) = now.format("%A, %d %B %Y") {
                            display.clipboard().set_text(&formatted);
                        }
                    }
                }),
            ];

            let rect = gdk::Rectangle::new(x.round() as i32, y.round() as i32, 1, 1);
            context_menu::show::<fn()>(target, Some(rect), PositionType::Bottom, items, None);
        });

        Self {
            content,
            day_num_label,
            weekday_label,
            month_year_label,
            calendar,
            last_shown: Cell::new(today_ymd()),
        }
    }

    pub fn refresh(&self) {
        let today = today_ymd();
        if today.is_some() && today == self.last_shown.get() {
            return;
        }
        self.last_shown.set(today);
        jump_to_today(
            &self.calendar,
            &self.day_num_label,
            &self.weekday_label,
            &self.month_year_label,
        );
    }
}

fn jump_to_today(
    calendar: &Calendar,
    day_num_label: &Label,
    weekday_label: &Label,
    month_year_label: &Label,
) {
    let (day_num, weekday, month_year) = match glib::DateTime::now_local() {
        Ok(now) => {
            calendar.select_day(&now);
            today_parts_from(&now)
        }
        Err(_) => today_parts(),
    };
    day_num_label.set_label(&day_num);
    weekday_label.set_label(&weekday);
    month_year_label.set_label(&month_year);
}

fn today_ymd() -> Option<(i32, i32, i32)> {
    glib::DateTime::now_local()
        .ok()
        .map(|now| (now.year(), now.month(), now.day_of_month()))
}

fn today_parts_from(now: &glib::DateTime) -> (String, String, String) {
    let day = now.format("%d").map(|s| s.to_string()).unwrap_or_default();
    let weekday = now.format("%A").map(|s| s.to_string()).unwrap_or_default();
    let month_year = now
        .format("%B %Y")
        .map(|s| s.to_string())
        .unwrap_or_default();
    (day, weekday, month_year)
}

fn today_parts() -> (String, String, String) {
    match glib::DateTime::now_local() {
        Ok(now) => today_parts_from(&now),
        Err(_) => ("--".to_string(), "Hari Ini".to_string(), "".to_string()),
    }
}
