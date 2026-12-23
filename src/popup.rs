use crate::motion;
use crate::motion::attached_shape::{
    compute_placement, AttachEdge, AttachedShape, AutoPlacement, DockSide, CARD_PADDING,
    EAR_RADIUS,
};
use gtk::prelude::*;
use gtk::{
    gdk, glib, Application, ApplicationWindow, Box, EventControllerKey, Overflow, Overlay,
    Revealer, RevealerTransitionType, Widget,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarPosition {
    Top,
    Bottom,
}

type StateListener = std::boxed::Box<dyn Fn(Option<&str>)>;
type AutoCloseCallback = Rc<RefCell<Option<std::boxed::Box<dyn Fn()>>>>;

const DETACHED_GAP: i32 = 8;
const DETACHED_EDGE_MARGIN: i32 = 0;

/// Satu kartu popup mandiri yang menempel ke bar (mode Frame) atau mengambang terpisah (mode iOS):
/// - Ukuran lebar & tinggi mengikuti isi kartu masing-masing
/// - Sudut rounded keluar/kedalam menyesuaikan otomatis posisi widget pemicu di bar
/// - Slide sederhana gaya Monolith (`translateY`) di dalam `Overflow::Hidden`
pub struct PopupCard {
    pub window: ApplicationWindow,
    clip_box: Box,
    revealer: Revealer,
    wrapper: Overlay,
    shape: AttachedShape,
    content: Widget,
    card_width: i32,
    position: Cell<BarPosition>,
    detached: Cell<bool>,
    edge_clearance: Cell<i32>,
    is_open: Rc<Cell<bool>>,
    anim_gen: Rc<Cell<u64>>,
    closing_until: Rc<Cell<Option<Instant>>>,
    placement: Cell<AutoPlacement>,
    on_auto_close: AutoCloseCallback,
}

impl PopupCard {
    pub fn new(
        app: &Application,
        position: BarPosition,
        card_width: i32,
        css_class: &str,
        content: &impl IsA<Widget>,
    ) -> Rc<Self> {
        let window = ApplicationWindow::builder()
            .application(app)
            .decorated(false)
            .resizable(false)
            .build();

        window.init_layer_shell();
        window.set_namespace("dawnshell-popup");
        window.set_layer(Layer::Top);
        window.set_keyboard_mode(KeyboardMode::OnDemand);
        window.set_exclusive_zone(0);

        let (edge, pos_class) = match position {
            BarPosition::Top => {
                window.set_anchor(Edge::Top, true);
                window.set_margin(Edge::Top, -1);
                (AttachEdge::Top, "from-top")
            }
            BarPosition::Bottom => {
                window.set_anchor(Edge::Bottom, true);
                window.set_margin(Edge::Bottom, -1);
                (AttachEdge::Bottom, "from-bottom")
            }
        };

        let initial_placement = AutoPlacement {
            side: DockSide::Right,
            left_margin: 0,
        };
        apply_layer_placement(&window, initial_placement, card_width, false);

        let content_widget = content.clone().upcast::<Widget>();
        content_widget.set_width_request((card_width - 2 * CARD_PADDING).max(160));

        let shape = AttachedShape::new(edge, initial_placement.side);
        apply_content_margins(&content_widget, shape.content_margins());

        let wrapper = Overlay::builder()
            .css_classes(["popup-container", pos_class, css_class])
            .build();
        wrapper.set_child(Some(&shape.area));
        wrapper.add_overlay(&content_widget);
        wrapper.set_measure_overlay(&content_widget, true);

        let revealer = Revealer::builder()
            .transition_type(match position {
                BarPosition::Top => RevealerTransitionType::SlideDown,
                BarPosition::Bottom => RevealerTransitionType::SlideUp,
            })
            .transition_duration(motion::dur(300))
            .reveal_child(false)
            .child(&wrapper)
            .build();

        let clip_box = Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .overflow(Overflow::Hidden)
            .css_classes(["popup-clip"])
            .build();
        clip_box.append(&revealer);

        if motion::reduced_motion() {
            window.add_css_class("reduced-motion");
        }

        window.set_child(Some(&clip_box));

        let is_open = Rc::new(Cell::new(false));
        let anim_gen = Rc::new(Cell::new(0u64));
        let closing_until: Rc<Cell<Option<Instant>>> = Rc::new(Cell::new(None));
        let on_auto_close: AutoCloseCallback = Rc::new(RefCell::new(None));

        // Auto-close saat klik di luar kartu
        let win_focus = window.clone();
        let rev_focus = revealer.clone();
        let wrap_focus = wrapper.clone();
        let open_focus = is_open.clone();
        let gen_focus = anim_gen.clone();
        let close_until_focus = closing_until.clone();
        let cb_focus = on_auto_close.clone();
        window.connect_is_active_notify(move |win| {
            if !win.is_active() && open_focus.get() {
                close_card_inner(
                    &win_focus,
                    &rev_focus,
                    &wrap_focus,
                    &open_focus,
                    &gen_focus,
                    &close_until_focus,
                );
                if let Some(cb) = cb_focus.borrow().as_ref() {
                    cb();
                }
            }
        });

        // Tutup halus dengan tombol Escape
        let key_ctrl = EventControllerKey::new();
        let win_esc = window.clone();
        let rev_esc = revealer.clone();
        let wrap_esc = wrapper.clone();
        let open_esc = is_open.clone();
        let gen_esc = anim_gen.clone();
        let close_until_esc = closing_until.clone();
        let cb_esc = on_auto_close.clone();
        key_ctrl.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape && open_esc.get() {
                close_card_inner(
                    &win_esc,
                    &rev_esc,
                    &wrap_esc,
                    &open_esc,
                    &gen_esc,
                    &close_until_esc,
                );
                if let Some(cb) = cb_esc.borrow().as_ref() {
                    cb();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(key_ctrl);

        Rc::new(Self {
            window,
            clip_box,
            revealer,
            wrapper,
            shape,
            content: content_widget,
            card_width,
            position: Cell::new(position),
            detached: Cell::new(false),
            edge_clearance: Cell::new(0),
            is_open,
            anim_gen,
            closing_until,
            placement: Cell::new(initial_placement),
            on_auto_close,
        })
    }

    pub fn set_detached(&self, detached: bool) {
        if self.detached.replace(detached) == detached {
            return;
        }
        // Reset animasi & tutup segera agar tidak ada state sisa dari mode sebelumnya
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);
        self.is_open.set(false);
        self.closing_until.set(None);
        motion::set_class(&self.wrapper, "open", false);
        self.window.set_visible(false);

        motion::set_class(&self.wrapper, "detached", detached);
        motion::set_class(&self.clip_box, "detached", detached);
        if detached {
            self.revealer.set_transition_type(RevealerTransitionType::None);
            self.revealer.set_transition_duration(0);
            self.revealer.set_reveal_child(true);
        } else {
            self.revealer.set_transition_type(match self.position.get() {
                BarPosition::Top => RevealerTransitionType::SlideDown,
                BarPosition::Bottom => RevealerTransitionType::SlideUp,
            });
            self.revealer.set_transition_duration(motion::dur(300));
            self.revealer.set_reveal_child(false);
        }
        self.clip_box.set_overflow(if detached {
            Overflow::Visible
        } else {
            Overflow::Hidden
        });
        self.shape.area.set_visible(!detached);

        self.apply_edge_margins(self.position.get(), detached);
        apply_layer_placement(&self.window, self.placement.get(), self.card_width, detached);
        let margins = if detached {
            (CARD_PADDING, CARD_PADDING, CARD_PADDING, CARD_PADDING)
        } else {
            self.shape.content_margins()
        };
        apply_content_margins(&self.content, margins);
        self.content.queue_resize();
        self.wrapper.queue_resize();
        self.clip_box.queue_resize();
        self.window.queue_resize();
        if !detached {
            self.shape.area.queue_draw();
        }
    }

    pub fn set_edge_clearance(&self, clearance: i32) {
        let clamped = clearance.max(0);
        if self.edge_clearance.replace(clamped) != clamped {
            self.apply_edge_margins(self.position.get(), self.detached.get());
        }
    }

    fn apply_edge_margins(&self, position: BarPosition, detached: bool) {
        let extra = self.edge_clearance.get();
        let gap = if detached {
            DETACHED_GAP + extra
        } else {
            extra.saturating_sub(1).max(0)
        };
        match position {
            BarPosition::Top => {
                self.window.set_anchor(Edge::Bottom, false);
                self.window.set_anchor(Edge::Top, true);
                self.window.set_margin(Edge::Bottom, 0);
                self.window.set_margin(Edge::Top, gap);
                motion::set_class(&self.wrapper, "from-top", true);
                motion::set_class(&self.wrapper, "from-bottom", false);
            }
            BarPosition::Bottom => {
                self.window.set_anchor(Edge::Top, false);
                self.window.set_anchor(Edge::Bottom, true);
                self.window.set_margin(Edge::Top, 0);
                self.window.set_margin(Edge::Bottom, gap);
                motion::set_class(&self.wrapper, "from-top", false);
                motion::set_class(&self.wrapper, "from-bottom", true);
            }
        }
    }

    pub fn set_bar_position(&self, position: BarPosition) {
        self.position.set(position);
        if self.is_open.get() {
            self.close();
        }
        let detached = self.detached.get();
        self.apply_edge_margins(position, detached);
        let edge = match position {
            BarPosition::Top => AttachEdge::Top,
            BarPosition::Bottom => AttachEdge::Bottom,
        };
        self.shape.set_edge(edge);
        if !detached {
            self.revealer.set_transition_type(match position {
                BarPosition::Top => RevealerTransitionType::SlideDown,
                BarPosition::Bottom => RevealerTransitionType::SlideUp,
            });
        }
        let margins = if detached {
            (CARD_PADDING, CARD_PADDING, CARD_PADDING, CARD_PADDING)
        } else {
            self.shape.content_margins()
        };
        apply_content_margins(&self.content, margins);
        self.wrapper.queue_resize();
        if !detached {
            self.shape.area.queue_draw();
        }
    }

    pub fn is_open(&self) -> bool {
        self.is_open.get()
    }

    fn remaining_close_ms(&self) -> u64 {
        self.closing_until
            .get()
            .and_then(|until| until.checked_duration_since(Instant::now()))
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    fn sync_to_widget(&self, trigger: &impl IsA<Widget>, bar_root: &impl IsA<Widget>) {
        let bar_w = bar_root.width() as f32;
        let next = if let Some(bounds) = trigger.compute_bounds(bar_root) {
            compute_placement(bounds.x(), bounds.width(), bar_w, self.card_width as f32)
        } else {
            AutoPlacement {
                side: DockSide::Right,
                left_margin: 0,
            }
        };

        if self.placement.get() != next {
            if !self.is_open.get() && self.window.is_visible() {
                self.window.set_visible(false);
            }
            let detached = self.detached.get();
            self.placement.set(next);
            apply_layer_placement(&self.window, next, self.card_width, detached);
            self.shape.set_side(next.side);
            let margins = if detached {
                (CARD_PADDING, CARD_PADDING, CARD_PADDING, CARD_PADDING)
            } else {
                self.shape.content_margins()
            };
            apply_content_margins(&self.content, margins);
            self.wrapper.queue_resize();
            if !detached {
                self.shape.area.queue_draw();
            }
        }
    }

    fn open(&self) {
        self.is_open.set(true);
        self.closing_until.set(None);
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);

        let detached = self.detached.get();
        let reduced = motion::reduced_motion();

        if reduced {
            self.revealer.set_transition_duration(0);
            self.revealer.set_reveal_child(true);
            motion::set_class(&self.wrapper, "open", true);
            self.window.present();
            return;
        }

        if detached {
            // Mode macOS (detached): animasi floating fade+scale CSS tetap utuh
            self.revealer.set_transition_type(RevealerTransitionType::None);
            self.revealer.set_transition_duration(0);
            self.revealer.set_reveal_child(true);
            motion::set_class(&self.wrapper, "open", false);
            self.window.present();

            let gen_ref = self.anim_gen.clone();
            let ticks = Cell::new(0u8);
            self.wrapper.add_tick_callback(move |widget, _| {
                if gen_ref.get() != gen {
                    return glib::ControlFlow::Break;
                }
                let n = ticks.get().saturating_add(1);
                ticks.set(n);
                if n >= 2 {
                    motion::set_class(widget, "open", true);
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            });
        } else {
            // Mode Fullbar (attached): slide fisik murni via GTK4 Revealer native!
            let tt = match self.position.get() {
                BarPosition::Top => RevealerTransitionType::SlideDown,
                BarPosition::Bottom => RevealerTransitionType::SlideUp,
            };
            self.revealer.set_transition_type(tt);
            self.revealer.set_transition_duration(0);
            self.revealer.set_reveal_child(false);
            motion::set_class(&self.wrapper, "open", true);
            self.window.present();

            let rev = self.revealer.clone();
            let gen_ref = self.anim_gen.clone();
            let ticks = Cell::new(0u8);
            self.window.add_tick_callback(move |_, _| {
                if gen_ref.get() != gen {
                    return glib::ControlFlow::Break;
                }
                let n = ticks.get().saturating_add(1);
                ticks.set(n);
                if n >= 1 {
                    rev.set_transition_duration(motion::dur(300));
                    rev.set_reveal_child(true);
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            });
        }
    }

    fn close(&self) {
        close_card_inner(
            &self.window,
            &self.revealer,
            &self.wrapper,
            &self.is_open,
            &self.anim_gen,
            &self.closing_until,
        );
    }
}

/// Koordinator antar kartu popup terpisah:
/// memastikan hanya satu kartu terbuka pada satu waktu, dan saat berpindah dari satu menu
/// ke menu lain, kartu lama menutup selesai terlebih dahulu baru kartu baru bergeser membuka.
pub struct PopupManager {
    cards: Rc<RefCell<HashMap<String, Rc<PopupCard>>>>,
    last_closed: Rc<RefCell<Option<(String, Instant)>>>,
    switch_gen: Rc<Cell<u64>>,
    listeners: Rc<RefCell<Vec<StateListener>>>,
}

impl PopupManager {
    pub fn new() -> Rc<Self> {
        Rc::new(Self {
            cards: Rc::new(RefCell::new(HashMap::new())),
            last_closed: Rc::new(RefCell::new(None)),
            switch_gen: Rc::new(Cell::new(0)),
            listeners: Rc::new(RefCell::new(Vec::new())),
        })
    }

    pub fn register(&self, name: &str, card: Rc<PopupCard>) {
        let name_owned = name.to_string();
        let last_closed = self.last_closed.clone();
        let listeners = self.listeners.clone();
        let cards_ref = self.cards.clone();

        *card.on_auto_close.borrow_mut() = Some(std::boxed::Box::new(move || {
            *last_closed.borrow_mut() = Some((name_owned.clone(), Instant::now()));
            let any_open = cards_ref
                .borrow()
                .iter()
                .find(|(_, c)| c.is_open())
                .map(|(k, _)| k.clone());
            notify_listeners(&listeners, any_open.as_deref());
        }));

        self.cards.borrow_mut().insert(name.to_string(), card);
    }

    pub fn connect_state_changed<F>(&self, cb: F)
    where
        F: Fn(Option<&str>) + 'static,
    {
        self.listeners.borrow_mut().push(std::boxed::Box::new(cb));
    }

    pub fn set_reduced_motion(&self, reduced: bool) {
        for card in self.cards.borrow().values() {
            motion::set_class(&card.window, "reduced-motion", reduced);
        }
    }

    pub fn set_bar_position(&self, position: BarPosition) {
        for card in self.cards.borrow().values() {
            card.set_bar_position(position);
        }
    }

    pub fn set_detached(&self, detached: bool) {
        for card in self.cards.borrow().values() {
            card.set_detached(detached);
        }
    }

    pub fn set_macos(&self, macos: bool) {
        for card in self.cards.borrow().values() {
            motion::set_class(&card.wrapper, "macos", macos);
        }
    }

    pub fn set_edge_clearance(&self, clearance: i32) {
        for card in self.cards.borrow().values() {
            card.set_edge_clearance(clearance);
        }
    }

    pub fn close_all(&self) {
        let mut any = false;
        for card in self.cards.borrow().values() {
            if card.is_open() {
                card.close();
                any = true;
            }
        }
        if any {
            notify_listeners(&self.listeners, None);
        }
    }

    /// Buka/tutup kartu `name`. Jika kartu lain sedang terbuka (atau baru saja mulai menutup),
    /// tunggu kartu lama selesai menutup baru jalankan `on_open` dan geser buka kartu `name`.
    pub fn toggle_for<F>(
        &self,
        name: &str,
        trigger: &impl IsA<Widget>,
        bar_root: &impl IsA<Widget>,
        on_open: F,
    ) where
        F: FnOnce() + 'static,
    {
        let Some(target) = self.cards.borrow().get(name).cloned() else {
            return;
        };

        let gen = self.switch_gen.get().wrapping_add(1);
        self.switch_gen.set(gen);

        // Jika kartu yang sama sedang terbuka -> tutup saja
        if target.is_open() {
            target.close();
            *self.last_closed.borrow_mut() = Some((name.to_string(), Instant::now()));
            notify_listeners(&self.listeners, None);
            return;
        }

        // Cegah buka-ulang seketika jika klik tombol bar baru saja memicu auto-close kartu ini
        let just_closed_same = self.last_closed.borrow().as_ref().is_some_and(|(n, t)| {
            n == name && t.elapsed() < Duration::from_millis(180)
        });
        if just_closed_same {
            *self.last_closed.borrow_mut() = None;
            return;
        }

        // Tutup kartu lain yang masih terbuka atau hitung sisa waktu tutupnya
        let mut wait_ms: u64 = 0;
        let others: Vec<(String, Rc<PopupCard>)> = self
            .cards
            .borrow()
            .iter()
            .filter(|(k, _)| k.as_str() != name)
            .map(|(k, c)| (k.clone(), c.clone()))
            .collect();

        for (other_name, other_card) in others {
            if other_card.is_open() {
                other_card.close();
                *self.last_closed.borrow_mut() = Some((other_name, Instant::now()));
                wait_ms = wait_ms.max(motion::dur(motion::EXIT_MS) as u64);
            } else {
                wait_ms = wait_ms.max(other_card.remaining_close_ms());
            }
        }

        target.sync_to_widget(trigger, bar_root);

        if wait_ms == 0 {
            on_open();
            target.open();
            notify_listeners(&self.listeners, Some(name));
            return;
        }

        // Kartu lama sedang menutup -> tunggu selesai, lalu buka kartu baru secara berurutan
        notify_listeners(&self.listeners, None);
        let switch_gen = self.switch_gen.clone();
        let listeners = self.listeners.clone();
        let name_owned = name.to_string();
        let mut on_open = Some(on_open);

        glib::timeout_add_local_once(Duration::from_millis(wait_ms + 16), move || {
            if switch_gen.get() != gen {
                return;
            }
            if let Some(f) = on_open.take() {
                f();
            }
            target.open();
            notify_listeners(&listeners, Some(&name_owned));
        });
    }
}

fn apply_layer_placement(
    window: &ApplicationWindow,
    placement: AutoPlacement,
    card_width: i32,
    detached: bool,
) {
    let ear = if detached { 0 } else { EAR_RADIUS as i32 };
    let side_margin = if detached { DETACHED_EDGE_MARGIN } else { 0 };
    match placement.side {
        DockSide::Right => {
            window.set_anchor(Edge::Left, false);
            window.set_anchor(Edge::Right, true);
            window.set_margin(Edge::Left, 0);
            window.set_margin(Edge::Right, side_margin);
            window.set_default_width(card_width + ear);
        }
        DockSide::Left => {
            window.set_anchor(Edge::Right, false);
            window.set_anchor(Edge::Left, true);
            window.set_margin(Edge::Left, side_margin);
            window.set_margin(Edge::Right, 0);
            window.set_default_width(card_width + ear);
        }
        DockSide::Center => {
            window.set_anchor(Edge::Right, false);
            window.set_anchor(Edge::Left, true);
            let center_left = if detached {
                placement.left_margin + EAR_RADIUS as i32
            } else {
                placement.left_margin
            };
            window.set_margin(Edge::Left, center_left);
            window.set_margin(Edge::Right, 0);
            window.set_default_width(card_width + 2 * ear);
        }
    }
}

fn apply_content_margins(widget: &Widget, (start, end, top, bottom): (i32, i32, i32, i32)) {
    widget.set_margin_start(start);
    widget.set_margin_end(end);
    widget.set_margin_top(top);
    widget.set_margin_bottom(bottom);
}

fn close_card_inner(
    window: &ApplicationWindow,
    revealer: &Revealer,
    wrapper: &Overlay,
    is_open: &Cell<bool>,
    anim_gen: &Rc<Cell<u64>>,
    closing_until: &Rc<Cell<Option<Instant>>>,
) {
    is_open.set(false);
    let gen = anim_gen.get().wrapping_add(1);
    anim_gen.set(gen);

    let is_detached = wrapper.has_css_class("detached");
    if is_detached {
        motion::set_class(wrapper, "open", false);
    } else {
        revealer.set_transition_duration(motion::dur(220));
        revealer.set_reveal_child(false);
    }

    let exit_ms = motion::dur(if is_detached { motion::EXIT_MS } else { 220 });
    if exit_ms == 0 {
        closing_until.set(None);
        window.set_visible(false);
        return;
    }

    let wait_ms = exit_ms as u64 + 20;
    closing_until.set(Some(Instant::now() + Duration::from_millis(wait_ms)));

    let win = window.clone();
    let gen_ref = anim_gen.clone();
    let until_ref = closing_until.clone();
    glib::timeout_add_local_once(Duration::from_millis(wait_ms), move || {
        if gen_ref.get() == gen {
            until_ref.set(None);
            win.set_visible(false);
        }
    });
}

fn notify_listeners(listeners: &RefCell<Vec<StateListener>>, active_page: Option<&str>) {
    for cb in listeners.borrow().iter() {
        cb(active_page);
    }
}
