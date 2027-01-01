use crate::context_menu::{self, MenuItem};
use gtk::prelude::*;
use gtk::{gdk, glib, Box, Button, Grid, Label, Orientation, PositionType};
use std::cell::Cell;
use std::rc::Rc;

const MONTHS: [&str; 12] = [
    "Januari",
    "Februari",
    "Maret",
    "April",
    "Mei",
    "Juni",
    "Juli",
    "Agustus",
    "September",
    "Oktober",
    "November",
    "Desember",
];
const DAYS: [&str; 7] = [
    "Senin", "Selasa", "Rabu", "Kamis", "Jumat", "Sabtu", "Minggu",
];
const DAY_NAMES: [&str; 7] = ["MIN", "SEN", "SEL", "RAB", "KAM", "JUM", "SAB"];

#[derive(Clone, Copy, PartialEq)]
struct Ymd {
    y: i32,
    m: i32,
    d: i32,
}

pub struct CalendarPopup {
    pub content: Box,
    day_num_label: Label,
    weekday_label: Label,
    month_year_label: Label,
    agenda_label: Label,
    month_label: Label,
    year_label: Label,
    grid: Grid,
    view: Rc<Cell<(i32, i32)>>,
    selected: Rc<Cell<Ymd>>,
    last_shown: Cell<Option<(i32, i32, i32)>>,
}

fn today() -> Ymd {
    glib::DateTime::now_local()
        .map(|n| Ymd {
            y: n.year(),
            m: n.month(),
            d: n.day_of_month(),
        })
        .unwrap_or(Ymd {
            y: 2026,
            m: 1,
            d: 1,
        })
}

fn days_in_month(y: i32, m: i32) -> i32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
    }
}

/// Hari dalam seminggu, 0 = Minggu (algoritma Sakamoto)
fn weekday(y: i32, m: i32, d: i32) -> i32 {
    let t = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let yy = if m < 3 { y - 1 } else { y };
    (yy + yy / 4 - yy / 100 + yy / 400 + t[(m - 1) as usize] + d) % 7
}

impl CalendarPopup {
    pub fn new() -> Self {
        let content = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(12)
            .css_classes(["calendar-popup"])
            .build();
        let cal_row = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(14)
            .build();

        let t = today();
        let view = Rc::new(Cell::new((t.y, t.m)));
        let selected = Rc::new(Cell::new(t));

        // Panel kiri
        let side = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(4)
            .valign(gtk::Align::Fill)
            .vexpand(true)
            .width_request(180)
            .css_classes(["calendar-side"])
            .build();
        let day_num_label = Label::builder()
            .halign(gtk::Align::Start)
            .css_classes(["calendar-day-num"])
            .build();
        let weekday_label = Label::builder()
            .halign(gtk::Align::Start)
            .css_classes(["calendar-weekday"])
            .build();
        let month_year_label = Label::builder()
            .halign(gtk::Align::Start)
            .css_classes(["calendar-month-year"])
            .build();
        let agenda_label = Label::builder()
            .label("Tidak ada agenda")
            .halign(gtk::Align::Start)
            .css_classes(["calendar-agenda"])
            .build();
        let today_btn = Button::builder()
            .label("Hari Ini")
            .hexpand(true)
            .margin_top(8)
            .css_classes(["calendar-today-btn"])
            .build();

        side.append(
            &Label::builder()
                .label("● HARI INI")
                .halign(gtk::Align::Start)
                .css_classes(["calendar-eyebrow"])
                .build(),
        );
        side.append(&day_num_label);
        side.append(&weekday_label);
        side.append(&month_year_label);
        side.append(
            &gtk::Separator::builder()
                .orientation(Orientation::Horizontal)
                .css_classes(["calendar-sep"])
                .build(),
        );
        side.append(&agenda_label);
        for (time, title) in read_agenda_ics(today()) {
            let row = Box::builder()
                .orientation(Orientation::Horizontal)
                .spacing(8)
                .css_classes(["calendar-agenda-row"])
                .build();
            row.append(
                &Label::builder()
                    .label("●")
                    .css_classes(["calendar-agenda-dot"])
                    .build(),
            );
            row.append(
                &Label::builder()
                    .label(&time)
                    .css_classes(["calendar-agenda-time"])
                    .build(),
            );
            row.append(
                &Label::builder()
                    .label(&title)
                    .css_classes(["calendar-agenda-title"])
                    .build(),
            );
            side.append(&row);
        }
        side.append(&today_btn);

        // Panel kanan: header dua kapsul + grid
        let right = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(8)
            .hexpand(true)
            .build();
        let header = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .build();
        let month_label = Label::builder().css_classes(["calendar-nav-label"]).build();
        let year_label = Label::builder().css_classes(["calendar-nav-label"]).build();
        let nav = |label: &Label| {
            let b = Box::builder()
                .orientation(Orientation::Horizontal)
                .spacing(4)
                .hexpand(true)
                .css_classes(["calendar-nav"])
                .build();
            let prev = Button::builder()
                .label("‹")
                .css_classes(["calendar-nav-btn"])
                .build();
            let next = Button::builder()
                .label("›")
                .css_classes(["calendar-nav-btn"])
                .build();
            label.set_hexpand(true);
            b.append(&prev);
            b.append(label);
            b.append(&next);
            (b, prev, next)
        };
        let (month_nav, month_prev, month_next) = nav(&month_label);
        let (year_nav, year_prev, year_next) = nav(&year_label);
        header.append(&month_nav);
        header.append(&year_nav);

        let grid = Grid::builder()
            .column_spacing(2)
            .row_spacing(2)
            .column_homogeneous(true)
            .css_classes(["calendar-grid"])
            .build();
        right.append(&header);
        right.append(&grid);

        cal_row.append(&side);
        cal_row.append(&right);
        content.append(&cal_row);

        let this = Self {
            content,
            day_num_label,
            weekday_label,
            month_year_label,
            agenda_label,
            month_label,
            year_label,
            grid,
            view,
            selected,
            last_shown: Cell::new(None),
        };

        // Navigasi bulan/tahun
        let wire = |btn: &Button, dm: i32, dy: i32, this: &Self| {
            let view = this.view.clone();
            let grid = this.grid.clone();
            let ml = this.month_label.clone();
            let yl = this.year_label.clone();
            let sel = this.selected.clone();
            let dn = this.day_num_label.clone();
            let wd = this.weekday_label.clone();
            let my = this.month_year_label.clone();
            let ag = this.agenda_label.clone();
            btn.connect_clicked(move |_| {
                let (y, m) = view.get();
                let mut nm = m + dm;
                let mut ny = y + dy;
                if nm < 1 {
                    nm = 12;
                    ny -= 1;
                }
                if nm > 12 {
                    nm = 1;
                    ny += 1;
                }
                view.set((ny, nm));
                render(&grid, &ml, &yl, &view, &sel, &dn, &wd, &my, &ag);
            });
        };
        wire(&month_prev, -1, 0, &this);
        wire(&month_next, 1, 0, &this);
        wire(&year_prev, 0, -1, &this);
        wire(&year_next, 0, 1, &this);

        // Hari Ini: reset pilihan
        {
            let view = this.view.clone();
            let grid = this.grid.clone();
            let ml = this.month_label.clone();
            let yl = this.year_label.clone();
            let sel = this.selected.clone();
            let dn = this.day_num_label.clone();
            let wd = this.weekday_label.clone();
            let my = this.month_year_label.clone();
            let ag = this.agenda_label.clone();
            today_btn.connect_clicked(move |_| {
                let t = today();
                sel.set(t);
                view.set((t.y, t.m));
                render(&grid, &ml, &yl, &view, &sel, &dn, &wd, &my, &ag);
            });
        }

        // Klik kanan: Lompat ke Hari Ini & Salin Tanggal
        let content_ctx = this.content.clone();
        context_menu::attach_right_click(&content_ctx, move |target, x, y| {
            let items = vec![
                MenuItem::header("Kalender"),
                MenuItem::action("edit-copy-symbolic", "Salin Tanggal Hari Ini", || {
                    if let (Some(display), Ok(now)) =
                        (gdk::Display::default(), glib::DateTime::now_local())
                    {
                        let t = today();
                        let _ = now;
                        display.clipboard().set_text(&format!(
                            "{}, {} {} {}",
                            DAYS[((weekday(t.y, t.m, t.d) + 6) % 7) as usize],
                            t.d,
                            MONTHS[(t.m - 1) as usize],
                            t.y
                        ));
                    }
                }),
            ];
            let rect = gdk::Rectangle::new(x.round() as i32, y.round() as i32, 1, 1);
            context_menu::show::<fn()>(target, Some(rect), PositionType::Bottom, items, None);
        });

        this.refresh();
        this
    }

    pub fn refresh(&self) {
        let t = today();
        if self.last_shown.get() == Some((t.y, t.m, t.d)) {
            return;
        }
        self.last_shown.set(Some((t.y, t.m, t.d)));
        self.selected.set(t);
        self.view.set((t.y, t.m));
        render(
            &self.grid,
            &self.month_label,
            &self.year_label,
            &self.view,
            &self.selected,
            &self.day_num_label,
            &self.weekday_label,
            &self.month_year_label,
            &self.agenda_label,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render(
    grid: &Grid,
    month_label: &Label,
    year_label: &Label,
    view: &Rc<Cell<(i32, i32)>>,
    selected: &Rc<Cell<Ymd>>,
    day_num: &Label,
    weekday_l: &Label,
    month_year: &Label,
    agenda: &Label,
) {
    let (y, m) = view.get();
    let sel = selected.get();
    month_label.set_label(MONTHS[(m - 1) as usize]);
    year_label.set_label(&y.to_string());
    day_num.set_label(&sel.d.to_string());
    weekday_l.set_label(DAYS[((weekday(sel.y, sel.m, sel.d) + 6) % 7) as usize]);
    month_year.set_label(&format!("{} {}", MONTHS[(sel.m - 1) as usize], sel.y));
    let items = read_agenda_ics(sel);
    agenda.set_label(&if items.is_empty() {
        "Tidak ada agenda".to_string()
    } else {
        format!("AGENDA HARIAN   {} Jadwal", items.len())
    });

    while let Some(child) = grid.first_child() {
        grid.remove(&child);
    }
    for (i, name) in DAY_NAMES.iter().enumerate() {
        let l = Label::builder()
            .label(*name)
            .css_classes(if i == 0 {
                vec!["calendar-day-name", "weekend"]
            } else {
                vec!["calendar-day-name"]
            })
            .build();
        grid.attach(&l, i as i32, 0, 1, 1);
    }

    let first_wd = weekday(y, m, 1); // 0 = Minggu
    let dim = days_in_month(y, m);
    let (py, pm) = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
    let pdim = days_in_month(py, pm);
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };

    for cell in 0..42 {
        let (cy, cm, cd, other) = if cell < first_wd {
            (py, pm, pdim - first_wd + 1 + cell, true)
        } else if cell < first_wd + dim {
            (y, m, cell - first_wd + 1, false)
        } else {
            (ny, nm, cell - first_wd - dim + 1, true)
        };
        let is_sel = Ymd {
            y: cy,
            m: cm,
            d: cd,
        } == sel;
        let btn = Button::builder()
            .label(cd.to_string())
            .can_focus(false)
            .css_classes({
                let mut v = vec!["calendar-day"];
                if other {
                    v.push("other-month");
                }
                if is_sel {
                    v.push("selected");
                }
                v
            })
            .build();
        {
            let view = view.clone();
            let selected = selected.clone();
            let grid = grid.clone();
            let ml = month_label.clone();
            let yl = year_label.clone();
            let dn = day_num.clone();
            let wd = weekday_l.clone();
            let my = month_year.clone();
            let ag = agenda.clone();
            btn.connect_clicked(move |_| {
                selected.set(Ymd {
                    y: cy,
                    m: cm,
                    d: cd,
                });
                if other {
                    view.set((cy, cm));
                }
                render(&grid, &ml, &yl, &view, &selected, &dn, &wd, &my, &ag);
            });
        }
        grid.attach(&btn, cell % 7, 1 + cell / 7, 1, 1);
    }
}

fn read_agenda_ics(sel: Ymd) -> Vec<(String, String)> {
    let home = std::env::var("HOME").unwrap_or_default();
    let path = format!("{home}/.config/dawnshell/agenda.ics");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let target = format!("{:04}{:02}{:02}", sel.y, sel.m, sel.d);
    let mut out = Vec::new();
    let mut cur_date = String::new();
    let mut cur_time = String::new();
    let mut cur_title = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line == "BEGIN:VEVENT" {
            cur_date.clear();
            cur_time.clear();
            cur_title.clear();
        } else if let Some(v) = line.strip_prefix("DTSTART") {
            if let Some((_, val)) = v.split_once(':') {
                let val = val.trim();
                if val.len() >= 8 {
                    cur_date = val[..8].to_string();
                }
                if val.len() >= 13 {
                    cur_time = format!("{}:{}", &val[9..11], &val[11..13]);
                }
            }
        } else if let Some(v) = line.strip_prefix("SUMMARY:") {
            cur_title = v.trim().to_string();
        } else if line == "END:VEVENT" && cur_date == target && !cur_title.is_empty() {
            out.push((
                if cur_time.is_empty() {
                    "--:--".into()
                } else {
                    cur_time.clone()
                },
                cur_title.clone(),
            ));
        }
    }
    out.sort();
    out
}
