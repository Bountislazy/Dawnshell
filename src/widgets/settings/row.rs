use crate::dock::detect_default_pinned;
use crate::motion;
use crate::settings::{PinnedApp, Settings};
use gtk::prelude::*;
use gtk::{
    gio, glib, Align, ApplicationWindow, Box, Button, Image, Label, Orientation, ScrolledWindow,
    Switch,
};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

type ChangeCallback = Rc<dyn Fn(&Settings)>;
type ActionCallback = Rc<dyn Fn()>;
type SyncList = Rc<RefCell<Vec<std::boxed::Box<dyn Fn(&Settings)>>>>;

#[derive(Clone)]
pub struct SearchEntry {
    pub tab_id: &'static str,
    pub tab_title: &'static str,
    pub section: String,
    pub title: String,
    pub desc: String,
    pub keywords: String,
    pub row_box: Box,
    pub scroller: ScrolledWindow,
    pub flash_gen: Rc<RefCell<u64>>,
}

impl SearchEntry {
    pub fn flash_highlight(&self) {
        let next_gen = {
            let mut g = self.flash_gen.borrow_mut();
            *g = g.wrapping_add(1);
            *g
        };
        self.row_box.add_css_class("sp-row-highlight");
        let row = self.row_box.clone();
        let gen_ref = self.flash_gen.clone();
        glib::timeout_add_local_once(Duration::from_millis(1600), move || {
            if *gen_ref.borrow() == next_gen {
                row.remove_css_class("sp-row-highlight");
            }
        });
    }
}

/// Konteks bersama untuk semua tab modular Settings agar perubahan langsung
/// tersimpan ke `settings.json`, memanggil `on_change`, dan sinkron saat dibuka ulang / di-reset.
#[derive(Clone)]
pub struct SettingsCtx {
    pub state: Rc<RefCell<Settings>>,
    pub on_change: ChangeCallback,
    pub window: ApplicationWindow,
    pub open_wallpaper: ActionCallback,
    pub clear_wallpaper: ActionCallback,
    pub open_launcher: ActionCallback,
    pub open_capture: ActionCallback,
    pub close_settings: ActionCallback,
    pub search_index: Rc<RefCell<Vec<SearchEntry>>>,
    sync_hooks: SyncList,
}

impl SettingsCtx {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        state: Rc<RefCell<Settings>>,
        on_change: ChangeCallback,
        window: ApplicationWindow,
        open_wallpaper: ActionCallback,
        clear_wallpaper: ActionCallback,
        open_launcher: ActionCallback,
        open_capture: ActionCallback,
        close_settings: ActionCallback,
    ) -> Self {
        Self {
            state,
            on_change,
            window,
            open_wallpaper,
            clear_wallpaper,
            open_launcher,
            open_capture,
            close_settings,
            search_index: Rc::new(RefCell::new(Vec::new())),
            sync_hooks: Rc::new(RefCell::new(Vec::new())),
        }
    }

    pub fn pinned_apps_snapshot(&self) -> Vec<PinnedApp> {
        self.state
            .borrow()
            .pinned_apps
            .clone()
            .unwrap_or_else(detect_default_pinned)
    }

    pub fn unpin_app(&self, app_id: &str) {
        self.update(|s| {
            let mut list = s.pinned_apps.clone().unwrap_or_else(detect_default_pinned);
            list.retain(|p| !p.app_id.eq_ignore_ascii_case(app_id));
            s.pinned_apps = Some(list);
        });
    }

    pub fn reset_default_pins(&self) {
        self.update(|s| {
            s.pinned_apps = None;
        });
    }

    /// Mutasi pengaturan, simpan ke disk, dan beritahu shell tanpa memicu loop.
    pub fn update<F: FnOnce(&mut Settings)>(&self, edit: F) {
        let snap = {
            let mut s = self.state.borrow_mut();
            edit(&mut s);
            s.sanitize();
            s.save();
            s.clone()
        };
        (self.on_change)(&snap);
    }

    pub fn on_sync<F: Fn(&Settings) + 'static>(&self, hook: F) {
        self.sync_hooks
            .borrow_mut()
            .push(std::boxed::Box::new(hook));
    }

    pub fn sync_all(&self) {
        let snap = self.state.borrow().clone();
        for hook in self.sync_hooks.borrow().iter() {
            hook(&snap);
        }
    }

    pub fn reset_all_to_default(&self) {
        let snap = {
            let mut s = self.state.borrow_mut();
            *s = Settings::default();
            s.save();
            s.clone()
        };
        (self.on_change)(&snap);
        self.sync_all();
    }
}

pub const ICON_BOX_SIZE: i32 = 38;

/// Membuat container halaman scrollable bergaya `GuideScrollView` Serpantinum.
pub fn make_tab_page() -> (ScrolledWindow, Box) {
    let scroller = ScrolledWindow::builder()
        .hexpand(true)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .css_classes(["sp-scroll"])
        .build();

    let body = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(12)
        .hexpand(true)
        .valign(Align::Start)
        .css_classes(["sp-tab-body"])
        .build();

    scroller.set_child(Some(&body));
    (scroller, body)
}

/// Hero card header tab bergaya flat tonal iNiR (`PillTheme`: card ~22px, sheen tipis, tanpa outline ramai).
pub fn tab_header(title: &str, subtitle: &str) -> Box {
    let wrap = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(14)
        .valign(Align::Center)
        .hexpand(true)
        .css_classes(["sp-tab-header", "sp-hero-card"])
        .build();

    let text_col = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(4)
        .hexpand(true)
        .valign(Align::Center)
        .build();

    text_col.append(
        &Label::builder()
            .label(title)
            .halign(Align::Start)
            .css_classes(["sp-tab-title"])
            .build(),
    );
    text_col.append(
        &Label::builder()
            .label(subtitle)
            .halign(Align::Start)
            .wrap(true)
            .css_classes(["sp-tab-subtitle"])
            .build(),
    );

    let accent_dot = Box::builder()
        .width_request(10)
        .height_request(10)
        .valign(Align::Center)
        .halign(Align::End)
        .css_classes(["sp-hero-dot"])
        .build();

    wrap.append(&text_col);
    wrap.append(&accent_dot);
    wrap
}

pub fn section_heading(title: &str) -> Label {
    Label::builder()
        .label(title)
        .halign(Align::Start)
        .css_classes(["sp-section-title"])
        .build()
}

/// Kartu `SettingsBlob` bergaya Serpantinum: mengelompokkan beberapa `SettingsRow`
/// dalam 1 blok rounded dengan divider 1px otomatis di antara baris.
pub struct SettingsBlob {
    pub container: Box,
    count: usize,
}

impl SettingsBlob {
    pub fn new() -> Self {
        let container = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(0)
            .hexpand(true)
            .css_classes(["sp-blob"])
            .build();
        Self {
            container,
            count: 0,
        }
    }

    pub fn add_row(&mut self, row: &Box) {
        if self.count > 0 {
            let div = Box::builder()
                .height_request(1)
                .hexpand(true)
                .css_classes(["sp-row-divider"])
                .build();
            self.container.append(&div);
        }
        self.container.append(row);
        self.count += 1;
    }

    pub fn add_widget(&mut self, widget: &impl IsA<gtk::Widget>) {
        if self.count > 0 {
            let div = Box::builder()
                .height_request(1)
                .hexpand(true)
                .css_classes(["sp-row-divider"])
                .build();
            self.container.append(&div);
        }
        self.container.append(widget);
        self.count += 1;
    }
}

pub struct RowSpec<'a> {
    pub tab_id: &'static str,
    pub tab_title: &'static str,
    pub section: &'a str,
    pub icon: &'a str,
    pub title: &'a str,
    pub desc: &'a str,
    pub keywords: &'a str,
}

/// Membangun satu baris `SettingsRow` bergaya Serpantinum (ikon kiri, judul+deskripsi tengah,
/// kontrol kanan) sekaligus mendaftarkannya ke indeks pencarian `GuideSearch`.
pub fn build_row(
    ctx: &SettingsCtx,
    scroller: &ScrolledWindow,
    spec: RowSpec<'_>,
    control: &impl IsA<gtk::Widget>,
) -> (Box, Label) {
    let row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(14)
        .hexpand(true)
        .halign(Align::Fill)
        .valign(Align::Center)
        .css_classes(["sp-row"])
        .build();

    let icon_wrap = Box::builder()
        .orientation(Orientation::Horizontal)
        .width_request(ICON_BOX_SIZE)
        .height_request(ICON_BOX_SIZE)
        .halign(Align::Start)
        .valign(Align::Center)
        .hexpand(false)
        .css_classes(["sp-row-icon"])
        .build();
    let img = Image::builder()
        .icon_name(spec.icon)
        .pixel_size(17)
        .halign(Align::Center)
        .valign(Align::Center)
        .hexpand(false)
        .vexpand(false)
        .build();
    // Gunakan margin otomatis / CenterBox agar ikon tepat di tengah tanpa membocorkan hexpand
    let icon_center = gtk::CenterBox::builder()
        .width_request(ICON_BOX_SIZE)
        .height_request(ICON_BOX_SIZE)
        .hexpand(false)
        .vexpand(false)
        .build();
    icon_center.set_center_widget(Some(&img));
    icon_wrap.append(&icon_center);

    let text_col = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(2)
        .hexpand(true)
        .halign(Align::Fill)
        .valign(Align::Center)
        .build();

    let title_lbl = Label::builder()
        .label(spec.title)
        .halign(Align::Start)
        .xalign(0.0)
        .wrap(true)
        .css_classes(["sp-row-title"])
        .build();
    let desc_lbl = Label::builder()
        .label(spec.desc)
        .halign(Align::Start)
        .xalign(0.0)
        .wrap(true)
        .visible(!spec.desc.is_empty())
        .css_classes(["sp-row-desc"])
        .build();

    text_col.append(&title_lbl);
    text_col.append(&desc_lbl);

    let ctrl_wrap = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(6)
        .hexpand(false)
        .halign(Align::End)
        .valign(Align::Center)
        .build();
    ctrl_wrap.append(control);

    row.append(&icon_wrap);
    row.append(&text_col);
    row.append(&ctrl_wrap);

    ctx.search_index.borrow_mut().push(SearchEntry {
        tab_id: spec.tab_id,
        tab_title: spec.tab_title,
        section: spec.section.to_string(),
        title: spec.title.to_string(),
        desc: spec.desc.to_string(),
        keywords: spec.keywords.to_string(),
        row_box: row.clone(),
        scroller: scroller.clone(),
        flash_gen: Rc::new(RefCell::new(0)),
    });

    (row, desc_lbl)
}

/// Switch standar bergaya Serpantinum yang aman terhadap update programatik (`sync_hooks`).
pub fn make_synced_switch<G, S>(ctx: &SettingsCtx, getter: G, setter: S) -> Switch
where
    G: Fn(&Settings) -> bool + 'static,
    S: Fn(&mut Settings, bool) + 'static,
{
    let initial = getter(&ctx.state.borrow());
    let sw = Switch::builder()
        .active(initial)
        .can_focus(false)
        .valign(Align::Center)
        .css_classes(["settings-switch"])
        .build();
    let syncing = Rc::new(RefCell::new(false));

    {
        let ctx_c = ctx.clone();
        let sync_flag = syncing.clone();
        sw.connect_state_set(move |_, active| {
            if *sync_flag.borrow() {
                return glib::Propagation::Proceed;
            }
            ctx_c.update(|s| setter(s, active));
            glib::Propagation::Proceed
        });
    }

    {
        let sw_sync = sw.clone();
        let sync_flag = syncing;
        ctx.on_sync(move |s| {
            let want = getter(s);
            if sw_sync.is_active() != want {
                *sync_flag.borrow_mut() = true;
                sw_sync.set_active(want);
                *sync_flag.borrow_mut() = false;
            }
        });
    }

    sw
}

/// Barisan tombol pilihan chip/segmented yang sinkron otomatis dengan `SettingsCtx`.
pub fn make_chip_selector<T, G, S>(
    ctx: &SettingsCtx,
    options: &[(&str, T)],
    getter: G,
    setter: S,
) -> Box
where
    T: Copy + PartialEq + 'static,
    G: Fn(&Settings) -> T + 'static,
    S: Fn(&mut Settings, T) + 'static,
{
    let row = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(3)
        .valign(Align::Center)
        .css_classes(["sp-chip-group"])
        .build();

    let current = getter(&ctx.state.borrow());
    let mut pairs: Vec<(T, Button)> = Vec::new();
    for &(label, val) in options {
        let btn = Button::builder()
            .label(label)
            .can_focus(false)
            .css_classes(["sp-chip"])
            .build();
        motion::set_class(&btn, "active", val == current);
        row.append(&btn);
        pairs.push((val, btn));
    }

    let pairs_rc = Rc::new(pairs);
    let setter_rc = Rc::new(setter);

    for &(val, ref btn) in pairs_rc.iter() {
        let ctx_c = ctx.clone();
        let all = pairs_rc.clone();
        let set_fn = setter_rc.clone();
        btn.connect_clicked(move |_| {
            ctx_c.update(|s| set_fn(s, val));
            for &(v, ref b) in all.iter() {
                motion::set_class(b, "active", v == val);
            }
        });
    }

    {
        let all = pairs_rc;
        ctx.on_sync(move |s| {
            let cur = getter(s);
            for &(v, ref b) in all.iter() {
                motion::set_class(b, "active", v == cur);
            }
        });
    }

    row
}

pub fn make_action_button(icon_name: &str, label: &str, css_class: &str) -> Button {
    let inner = Box::new(Orientation::Horizontal, 6);
    inner.set_halign(Align::Center);
    inner.append(&Image::builder().icon_name(icon_name).pixel_size(14).build());
    inner.append(&Label::new(Some(label)));

    Button::builder()
        .child(&inner)
        .can_focus(false)
        .css_classes([css_class])
        .build()
}

pub fn make_icon_action_button(icon_name: &str, tooltip: &str) -> Button {
    Button::builder()
        .child(&Image::builder().icon_name(icon_name).pixel_size(14).build())
        .tooltip_text(tooltip)
        .can_focus(false)
        .css_classes(["sp-icon-action-btn"])
        .build()
}

pub fn pick_folder<F>(parent: &ApplicationWindow, title: &str, initial: Option<PathBuf>, on_pick: F)
where
    F: FnOnce(PathBuf) + 'static,
{
    let dialog = gtk::FileDialog::builder().title(title).modal(true).build();
    if let Some(dir) = initial.filter(|p| p.is_dir()) {
        dialog.set_initial_folder(Some(&gio::File::for_path(dir)));
    }
    let mut cb = Some(on_pick);
    dialog.select_folder(Some(parent), gio::Cancellable::NONE, move |res| {
        if let Ok(file) = res {
            if let Some(path) = file.path() {
                if let Some(f) = cb.take() {
                    f(path);
                }
            }
        }
    });
}
