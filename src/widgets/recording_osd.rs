use crate::motion;
use gtk::prelude::*;
use gtk::{glib, Align, Application, ApplicationWindow, Box, Button, Label, Orientation};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Kapsul indikator rekam layar mengambang ala `iNiR RecordingOsd.qml`:
/// - Pill `999px` flat tonal dengan hairline `sheen` tipis tanpa outline ramai
/// - Dot merah pulse halus + timer `MM:SS` (atau `HH:MM:SS` bila ≥ 1 jam)
/// - Klik kapsul untuk menghentikan rekaman
/// - **0 timer** saat tidak merekam.
#[derive(Clone)]
pub struct RecordingOsd {
    window: ApplicationWindow,
    pill: Button,
    timer_lbl: Label,
    active: Rc<Cell<bool>>,
    anim_gen: Rc<Cell<u64>>,
}

impl RecordingOsd {
    pub fn new<F>(app: &Application, on_stop: F) -> Self
    where
        F: Fn() + 'static,
    {
        let window = ApplicationWindow::builder()
            .application(app)
            .decorated(false)
            .resizable(false)
            .css_classes(["rec-osd-window"])
            .build();

        window.init_layer_shell();
        window.set_namespace("dawnshell-recording-osd");
        window.set_layer(Layer::Overlay);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_exclusive_zone(0);
        window.set_anchor(Edge::Top, true);
        window.set_margin(Edge::Top, 46);

        let inner = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .halign(Align::Center)
            .valign(Align::Center)
            .build();

        let dot = Box::builder()
            .width_request(9)
            .height_request(9)
            .valign(Align::Center)
            .css_classes(["rec-osd-dot"])
            .build();

        let rec_tag = Label::builder()
            .label("REC")
            .valign(Align::Center)
            .css_classes(["rec-osd-tag"])
            .build();

        let timer_lbl = Label::builder()
            .label("00:00")
            .valign(Align::Center)
            .css_classes(["rec-osd-time"])
            .build();

        inner.append(&dot);
        inner.append(&rec_tag);
        inner.append(&timer_lbl);

        let pill = Button::builder()
            .child(&inner)
            .can_focus(false)
            .tooltip_text("Sedang merekam — klik untuk berhenti")
            .css_classes(["rec-osd-pill"])
            .build();

        pill.connect_clicked(move |_| on_stop());

        if motion::reduced_motion() {
            pill.add_css_class("reduced-motion");
        }

        window.set_child(Some(&pill));

        Self {
            window,
            pill,
            timer_lbl,
            active: Rc::new(Cell::new(false)),
            anim_gen: Rc::new(Cell::new(0)),
        }
    }

    #[allow(dead_code)]
    pub fn set_reduced_motion(&self, reduced: bool) {
        motion::set_class(&self.pill, "reduced-motion", reduced);
    }

    pub fn set_recording(&self, active: bool) {
        if self.active.replace(active) == active {
            return;
        }
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);

        if !active {
            self.pill.remove_css_class("open");
            let dur = motion::dur(180);
            if dur == 0 || !self.window.is_visible() {
                self.window.set_visible(false);
                self.timer_lbl.set_label("00:00");
                return;
            }
            let win = self.window.clone();
            let lbl = self.timer_lbl.clone();
            let gen_ref = self.anim_gen.clone();
            glib::timeout_add_local_once(Duration::from_millis(dur as u64), move || {
                if gen_ref.get() == gen {
                    win.set_visible(false);
                    lbl.set_label("00:00");
                }
            });
            return;
        }

        let started = Instant::now();
        self.timer_lbl.set_label("00:00");
        self.pill.remove_css_class("open");
        self.window.present();

        let pill = self.pill.clone();
        let gen_ref = self.anim_gen.clone();
        glib::idle_add_local_once(move || {
            if gen_ref.get() == gen {
                pill.add_css_class("open");
            }
        });

        let active_flag = self.active.clone();
        let lbl = self.timer_lbl.clone();
        glib::timeout_add_local(Duration::from_secs(1), move || {
            if !active_flag.get() {
                return glib::ControlFlow::Break;
            }
            lbl.set_label(&format_elapsed(started.elapsed().as_secs()));
            glib::ControlFlow::Continue
        });
    }
}

fn format_elapsed(total_secs: u64) -> String {
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::format_elapsed;

    #[test]
    fn formats_recording_elapsed() {
        assert_eq!(format_elapsed(0), "00:00");
        assert_eq!(format_elapsed(75), "01:15");
        assert_eq!(format_elapsed(3661), "01:01:01");
    }
}
