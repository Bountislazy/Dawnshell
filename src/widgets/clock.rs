use crate::motion;
use crate::motion::digit::DigitText;
use crate::motion::reveal::SwapLabel;
use crate::widgets::desktop_widgets::build_analog_canvas;
use gtk::prelude::*;
use gtk::{glib, Align, Box, Button, Label, Orientation};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

/// Widget Jam & Tanggal di tengah Bar bergaya Serpantinum (`PillFace` / `MaterialFace`):
/// - Waktu utama dengan `DigitText` scroll halus (`--accent` tebal)
/// - Pembatas vertikal tipis `.clock-sep`
/// - Tanggal gaya Serpantinum ringkas (`20 DEC • SUN`) dengan `SwapLabel`
#[derive(Clone)]
pub struct ClockWidget {
    pub button: Button,
    date: SwapLabel,
    sep: Box,
    time: DigitText,
    analog: gtk::DrawingArea,
    pulse: Label,
    use_24h: Rc<Cell<bool>>,
    show_seconds: Rc<Cell<bool>>,
    show_date: Rc<Cell<bool>>,
}

impl ClockWidget {
    pub fn new<F>(on_click: F) -> Self
    where
        F: Fn(&Button) + 'static,
    {
        let use_24h = Rc::new(Cell::new(true));
        let show_seconds = Rc::new(Cell::new(false));
        let show_date = Rc::new(Cell::new(true));

        let (date_str, time_str) = current_date_time(use_24h.get(), show_seconds.get());

        let time = DigitText::new(&time_str, "clock-time", motion::DIGIT_MS);
        let sep = Box::builder()
            .width_request(2)
            .height_request(12)
            .valign(Align::Center)
            .css_classes(["clock-sep"])
            .build();
        let date = SwapLabel::new(&date_str, "clock-date", motion::MORPH_MS, None);

        let (analog, analog_state) = build_analog_canvas(24);
        analog.set_valign(Align::Center);
        let pulse = Label::builder()
            .label("●")
            .valign(Align::Center)
            .css_classes(["clock-pulse"])
            .build();

        let inner = Box::builder()
            .orientation(Orientation::Horizontal)
            .spacing(8)
            .valign(Align::Center)
            .css_classes(["clock"])
            .build();
        inner.append(&analog);
        inner.append(&time.container);
        inner.append(&pulse);
        inner.append(&sep);
        inner.append(&date.stack);

        let button = Button::builder()
            .child(&inner)
            .can_focus(false)
            .tooltip_text("Buka Kalender")
            .css_classes(["clock-btn"])
            .build();

        button.connect_clicked(move |btn| {
            on_click(btn);
        });

        let date_tick = date.clone();
        let time_tick = time.clone();
        let u24 = use_24h.clone();
        let sec = show_seconds.clone();
        // Hanya memperbarui slot digit yang benar-benar berubah (0% kerja saat nilai sama)
        let analog_tick = analog.clone();
        glib::timeout_add_local(Duration::from_secs(1), move || {
            let (next_date, next_time) = current_date_time(u24.get(), sec.get());
            date_tick.set_text(&next_date);
            time_tick.set_text(&next_time);
            if analog_tick.is_visible() {
                if let Ok(now) = glib::DateTime::now_local() {
                    analog_state.set((now.hour() as f64, now.minute() as f64, now.second() as f64));
                    analog_tick.queue_draw();
                }
            }
            glib::ControlFlow::Continue
        });

        Self {
            button,
            analog,
            pulse,
            date,
            sep,
            time,
            use_24h,
            show_seconds,
            show_date,
        }
    }

    pub fn apply_config(
        &self,
        show_date: bool,
        use_24h: bool,
        show_seconds: bool,
        show_analog: bool,
        animations: bool,
    ) {
        self.show_date.set(show_date);
        self.use_24h.set(use_24h);
        self.show_seconds.set(show_seconds);
        self.analog.set_visible(show_analog);
        self.pulse.set_visible(animations);
        motion::set_class(&self.button, "clock-anim", animations);
        self.sep.set_visible(show_date);
        self.date.stack.set_visible(show_date);

        let (next_date, next_time) = current_date_time(use_24h, show_seconds);
        self.date.set_text(&next_date);
        self.time.set_text(&next_time);
    }
}

fn current_date_time(use_24h: bool, show_seconds: bool) -> (String, String) {
    match glib::DateTime::now_local() {
        Ok(now) => {
            let date = now
                .format("%a %b %-d")
                .map(|s| s.to_string())
                .unwrap_or_else(|_| "---".to_string());
            let fmt = match (use_24h, show_seconds) {
                (true, true) => "%H:%M:%S",
                (true, false) => "%H:%M",
                (false, true) => "%I:%M:%S %p",
                (false, false) => "%I:%M %p",
            };
            let time = now
                .format(fmt)
                .map(|s| s.to_string())
                .unwrap_or_else(|_| "--:--".to_string());
            (date, time)
        }
        Err(_) => ("---".to_string(), "--:--".to_string()),
    }
}
