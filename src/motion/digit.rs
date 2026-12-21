use crate::motion;
use gtk::prelude::*;
use gtk::{Box, Label, Orientation, Stack, StackTransitionType};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Slot karakter tunggal dengan transisi slide-up (terinspirasi dari `digitfade.rs` Monolith).
/// Hanya karakter yang benar-benar berubah yang dianimasikan; sisanya diam (0% CPU).
struct DigitSlot {
    stack: Stack,
    labels: [Label; 2],
    active: Cell<usize>,
    ch: Cell<char>,
}

impl DigitSlot {
    fn new(initial: char, css_class: &str, duration_ms: u32) -> Self {
        let mut buf = [0u8; 4];
        let text = initial.encode_utf8(&mut buf);

        let make = |s: &str| {
            Label::builder()
                .label(s)
                .css_classes([css_class])
                .build()
        };

        let a = make(text);
        let b = make(text);
        let duration = motion::dur(duration_ms);
        let transition = if duration == 0 {
            StackTransitionType::None
        } else {
            StackTransitionType::SlideUp
        };

        let stack = Stack::builder()
            .transition_type(transition)
            .transition_duration(duration)
            .hhomogeneous(true)
            .vhomogeneous(true)
            .build();
        stack.add_named(&a, Some("a"));
        stack.add_named(&b, Some("b"));
        stack.set_visible_child_name("a");

        Self {
            stack,
            labels: [a, b],
            active: Cell::new(0),
            ch: Cell::new(initial),
        }
    }

    fn set_char(&self, next_ch: char) {
        if self.ch.get() == next_ch {
            return;
        }
        self.ch.set(next_ch);

        let next = 1 - self.active.get();
        self.active.set(next);

        let mut buf = [0u8; 4];
        self.labels[next].set_label(next_ch.encode_utf8(&mut buf));
        self.stack
            .set_visible_child_name(if next == 0 { "a" } else { "b" });
    }
}

enum Slot {
    Dynamic(DigitSlot),
    Static(char),
}

/// Deretan angka modular (mis. `"15:24"`) di mana setiap digit yang berubah bergulir halus
/// ke atas seperti Monolith `digitfade`, sementara tanda pemisah (`:`) tetap ringan sebagai label statis.
#[derive(Clone)]
pub struct DigitText {
    pub container: Box,
    css_class: &'static str,
    duration_ms: u32,
    slots: Rc<RefCell<Vec<Slot>>>,
    last_text: Rc<RefCell<String>>,
}

impl DigitText {
    pub fn new(initial: &str, css_class: &'static str, duration_ms: u32) -> Self {
        let container = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(0)
            .css_classes(["digit-text"])
            .build();

        let this = Self {
            container,
            css_class,
            duration_ms,
            slots: Rc::new(RefCell::new(Vec::new())),
            last_text: Rc::new(RefCell::new(String::new())),
        };
        this.rebuild(initial);
        this
    }

    /// Perbarui string; no-op jika identik, hanya gulir digit yang berubah jika pola panjang sama.
    pub fn set_text(&self, text: &str) {
        if self.last_text.borrow().as_str() == text {
            return;
        }

        let compatible = {
            let slots = self.slots.borrow();
            slots.len() == text.chars().count()
                && slots.iter().zip(text.chars()).all(|(slot, ch)| match slot {
                    Slot::Dynamic(_) => ch.is_ascii_digit(),
                    Slot::Static(s) => *s == ch,
                })
        };

        if !compatible {
            self.rebuild(text);
            return;
        }

        *self.last_text.borrow_mut() = text.to_string();
        for (slot, ch) in self.slots.borrow().iter().zip(text.chars()) {
            if let Slot::Dynamic(ds) = slot {
                ds.set_char(ch);
            }
        }
    }

    fn rebuild(&self, text: &str) {
        while let Some(child) = self.container.first_child() {
            self.container.remove(&child);
        }

        let mut slots = self.slots.borrow_mut();
        slots.clear();

        for ch in text.chars() {
            if ch.is_ascii_digit() {
                let ds = DigitSlot::new(ch, self.css_class, self.duration_ms);
                self.container.append(&ds.stack);
                slots.push(Slot::Dynamic(ds));
            } else {
                let mut buf = [0u8; 4];
                let text: &str = ch.encode_utf8(&mut buf);
                let lbl = Label::builder()
                    .label(text)
                    .css_classes([self.css_class])
                    .build();
                self.container.append(&lbl);
                slots.push(Slot::Static(ch));
            }
        }

        *self.last_text.borrow_mut() = text.to_string();
    }
}
