use crate::motion;
use crate::settings::Settings;
use gtk::prelude::*;
use gtk::{glib, Align, Application, ApplicationWindow, Box, GestureClick, Label, Orientation};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

const AUTO_DISMISS_MS: u64 = 3800;

/// Tampilkan sapaan singkat saat DawnShell pertama kali menyala (ala `iNiR BootGreeting.qml`):
/// - Kartu rounded `22px` flat tonal dengan hairline `sheen` tanpa outline ramai
/// - Membaca nama dari `Settings::display_name()` + waktu lokal (`Pagi`/`Siang`/`Sore`/`Malam`)
/// - Auto fade-out halus lalu `window.close()` (**0 timer** setelah selesai).
pub fn show_once(app: &Application, settings: &Settings) {
    let window = ApplicationWindow::builder()
        .application(app)
        .decorated(false)
        .resizable(false)
        .css_classes(["boot-greeting-window"])
        .build();

    window.init_layer_shell();
    window.set_namespace("dawnshell-boot-greeting");
    window.set_layer(Layer::Overlay);
    window.set_keyboard_mode(KeyboardMode::None);
    window.set_exclusive_zone(0);
    window.set_anchor(Edge::Top, true);
    window.set_margin(Edge::Top, 64);

    let (greeting, date_text) = local_greeting_and_date();
    let title = format!("{greeting}, {}", settings.display_name());

    let card = Box::builder()
        .orientation(Orientation::Horizontal)
        .spacing(12)
        .halign(Align::Center)
        .valign(Align::Center)
        .css_classes(["boot-greeting-card"])
        .build();

    let dot = Box::builder()
        .width_request(10)
        .height_request(10)
        .valign(Align::Center)
        .css_classes(["boot-greeting-dot"])
        .build();

    let text_col = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(2)
        .valign(Align::Center)
        .build();
    text_col.append(
        &Label::builder()
            .label(&title)
            .halign(Align::Start)
            .css_classes(["boot-greeting-title"])
            .build(),
    );
    text_col.append(
        &Label::builder()
            .label(&date_text)
            .halign(Align::Start)
            .css_classes(["boot-greeting-sub"])
            .build(),
    );

    card.append(&dot);
    card.append(&text_col);

    if motion::reduced_motion() {
        card.add_css_class("reduced-motion");
    }

    window.set_child(Some(&card));

    let dismissed = Rc::new(Cell::new(false));
    let dismiss = {
        let d = dismissed.clone();
        let c = card.clone();
        let w = window.clone();
        Rc::new(move || {
            if d.replace(true) {
                return;
            }
            c.remove_css_class("open");
            let dur = motion::dur(240);
            if dur == 0 {
                w.close();
                return;
            }
            let win_close = w.clone();
            glib::timeout_add_local_once(Duration::from_millis(dur as u64), move || {
                win_close.close();
            });
        })
    };

    // Klik kartu untuk menutup lebih cepat
    let click = GestureClick::builder().button(1).build();
    let d_click = dismiss.clone();
    click.connect_released(move |_, _, _, _| d_click());
    card.add_controller(click);

    window.present();

    let c_open = card.clone();
    glib::idle_add_local_once(move || {
        c_open.add_css_class("open");
    });

    glib::timeout_add_local_once(Duration::from_millis(AUTO_DISMISS_MS), move || {
        dismiss();
    });
}

fn local_greeting_and_date() -> (&'static str, String) {
    let Ok(now) = glib::DateTime::now_local() else {
        return ("Halo", "Selamat datang kembali".to_string());
    };
    let greeting = greeting_for_hour(now.hour());
    let date_text = now
        .format("%A, %d %B · %H:%M")
        .map(|s| s.to_string())
        .unwrap_or_else(|_| "Selamat datang kembali".to_string());
    (greeting, date_text)
}

fn greeting_for_hour(hour: i32) -> &'static str {
    match hour {
        5..=10 => "Selamat pagi",
        11..=14 => "Selamat siang",
        15..=17 => "Selamat sore",
        _ => "Selamat malam",
    }
}

#[cfg(test)]
mod tests {
    use super::greeting_for_hour;

    #[test]
    fn maps_hours_to_indonesian_greetings() {
        assert_eq!(greeting_for_hour(7), "Selamat pagi");
        assert_eq!(greeting_for_hour(12), "Selamat siang");
        assert_eq!(greeting_for_hour(16), "Selamat sore");
        assert_eq!(greeting_for_hour(22), "Selamat malam");
        assert_eq!(greeting_for_hour(2), "Selamat malam");
    }
}
