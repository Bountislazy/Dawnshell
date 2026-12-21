use crate::motion;
use gtk::prelude::*;
use gtk::{glib, Label, Revealer, RevealerTransitionType, Stack, StackTransitionType, Widget};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Buat `Revealer` yang otomatis mematikan transisi jika `reduced_motion()` aktif.
pub fn slide_revealer(
    transition: RevealerTransitionType,
    enter_ms: u32,
    initially_revealed: bool,
) -> Revealer {
    let duration = motion::dur(enter_ms);
    let kind = if duration == 0 {
        RevealerTransitionType::None
    } else {
        transition
    };

    Revealer::builder()
        .transition_type(kind)
        .transition_duration(duration)
        .reveal_child(initially_revealed)
        .build()
}

/// Set status `Revealer` dengan durasi asimetris ala Monolith (`enter_ms` saat muncul,
/// `exit_ms` yang lebih singkat saat menutup).
pub fn set_revealed_timed(revealer: &Revealer, reveal: bool, enter_ms: u32, exit_ms: u32) {
    let ms = if reveal { enter_ms } else { exit_ms };
    revealer.set_transition_duration(motion::dur(ms));
    revealer.set_reveal_child(reveal);
}

/// Buat `Stack` dengan transisi tertentu yang menghormati `reduced_motion()`.
pub fn transition_stack(
    transition: StackTransitionType,
    duration_ms: u32,
    interpolate_size: bool,
    vhomogeneous: bool,
    hhomogeneous: bool,
) -> Stack {
    let duration = motion::dur(duration_ms);
    let kind = if duration == 0 {
        StackTransitionType::None
    } else {
        transition
    };

    Stack::builder()
        .transition_type(kind)
        .transition_duration(duration)
        .interpolate_size(interpolate_size && duration > 0)
        .vhomogeneous(vhomogeneous)
        .hhomogeneous(hhomogeneous)
        .build()
}

/// Buat `Stack` crossfade yang menghormati `reduced_motion()`.
#[allow(dead_code)]
pub fn crossfade_stack(
    duration_ms: u32,
    interpolate_size: bool,
    vhomogeneous: bool,
    hhomogeneous: bool,
) -> Stack {
    transition_stack(
        StackTransitionType::Crossfade,
        duration_ms,
        interpolate_size,
        vhomogeneous,
        hhomogeneous,
    )
}

/// Picu animasi masuk ringan berbasis CSS (`.anim-enter` -> dihapus pada frame idle berikutnya)
/// tanpa membebani CPU.
#[allow(dead_code)]
pub fn fade_in_widget(widget: &impl IsA<Widget>) {
    if motion::reduced_motion() {
        return;
    }
    widget.add_css_class("anim-enter");
    let weak = widget.downgrade();
    glib::idle_add_local_once(move || {
        if let Some(w) = weak.upgrade() {
            w.remove_css_class("anim-enter");
        }
    });
}

/// Label modular dengan transisi crossfade ringan antar perubahan teks.
/// Digunakan oleh judul jendela, tanggal jam, atau teks status tanpa duplikasi boilerplate.
#[derive(Clone)]
pub struct SwapLabel {
    pub stack: Stack,
    labels: [Label; 2],
    active: Rc<Cell<usize>>,
    current: Rc<RefCell<String>>,
}

impl SwapLabel {
    pub fn new(
        initial: &str,
        css_class: &str,
        duration_ms: u32,
        ellipsize: Option<(gtk::pango::EllipsizeMode, i32)>,
    ) -> Self {
        Self::with_transition(
            initial,
            css_class,
            StackTransitionType::SlideUp,
            duration_ms,
            ellipsize,
        )
    }

    pub fn with_transition(
        initial: &str,
        css_class: &str,
        transition: StackTransitionType,
        duration_ms: u32,
        ellipsize: Option<(gtk::pango::EllipsizeMode, i32)>,
    ) -> Self {
        let make = |text: &str| {
            let mut builder = Label::builder()
                .label(text)
                .css_classes([css_class])
                .xalign(0.0);
            if let Some((mode, max_chars)) = ellipsize {
                builder = builder.ellipsize(mode).max_width_chars(max_chars);
            }
            builder.build()
        };

        let a = make(initial);
        let b = make("");
        let stack = transition_stack(transition, duration_ms, false, true, false);
        stack.add_named(&a, Some("a"));
        stack.add_named(&b, Some("b"));
        stack.set_visible_child_name("a");

        Self {
            stack,
            labels: [a, b],
            active: Rc::new(Cell::new(0)),
            current: Rc::new(RefCell::new(initial.to_string())),
        }
    }

    /// Perbarui teks dengan crossfade; no-op jika teks sama.
    pub fn set_text(&self, text: &str) {
        if self.current.borrow().as_str() == text {
            return;
        }
        *self.current.borrow_mut() = text.to_string();

        let next = 1 - self.active.get();
        self.active.set(next);
        let name = if next == 0 { "a" } else { "b" };
        self.labels[next].set_label(text);
        self.stack.set_visible_child_name(name);
    }

    /// Terapkan atau hapus CSS class pada kedua label agar warna/gaya konsisten saat crossfade.
    #[allow(dead_code)]
    pub fn set_label_class(&self, class: &str, enabled: bool) {
        motion::set_class(&self.labels[0], class, enabled);
        motion::set_class(&self.labels[1], class, enabled);
    }
}
