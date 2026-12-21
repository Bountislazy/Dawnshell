use gtk::prelude::*;
use gtk::{
    gdk, Align, Box, Button, Image, Label, Orientation, Popover, PositionType, Separator, Widget,
};
use std::rc::Rc;

/// Item dalam context menu modular DawnShell.
pub enum MenuItem {
    Header(String),
    Separator,
    Action {
        icon: &'static str,
        label: String,
        danger: bool,
        on_click: std::boxed::Box<dyn Fn()>,
    },
}

impl MenuItem {
    pub fn header(text: impl Into<String>) -> Self {
        Self::Header(text.into())
    }

    pub fn sep() -> Self {
        Self::Separator
    }

    pub fn action(icon: &'static str, label: impl Into<String>, f: impl Fn() + 'static) -> Self {
        Self::Action {
            icon,
            label: label.into(),
            danger: false,
            on_click: std::boxed::Box::new(f),
        }
    }

    pub fn danger(icon: &'static str, label: impl Into<String>, f: impl Fn() + 'static) -> Self {
        Self::Action {
            icon,
            label: label.into(),
            danger: true,
            on_click: std::boxed::Box::new(f),
        }
    }
}

/// Tampilkan context menu ringan berpola Nord/Monolith di `parent`.
/// Popover otomatis di-unparent setelah ditutup agar tidak meninggalkan memori berlebih.
pub fn show<F>(
    parent: &impl IsA<Widget>,
    pointing_to: Option<gdk::Rectangle>,
    position: PositionType,
    items: Vec<MenuItem>,
    on_close: Option<F>,
) where
    F: Fn() + 'static,
{
    if items.is_empty() {
        return;
    }

    let popover = Popover::builder()
        .has_arrow(false)
        .autohide(true)
        .position(position)
        .halign(Align::Start)
        .css_classes(["ctx-menu"])
        .build();

    if let Some(rect) = pointing_to {
        popover.set_pointing_to(Some(&rect));
    }

    let list = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(2)
        .css_classes(["ctx-list"])
        .build();

    for item in items {
        match item {
            MenuItem::Header(text) => {
                let lbl = Label::builder()
                    .label(&text)
                    .halign(Align::Start)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .max_width_chars(24)
                    .css_classes(["ctx-header"])
                    .build();
                list.append(&lbl);
            }
            MenuItem::Separator => {
                let sep = Separator::builder()
                    .orientation(Orientation::Horizontal)
                    .css_classes(["ctx-sep"])
                    .build();
                list.append(&sep);
            }
            MenuItem::Action {
                icon,
                label,
                danger,
                on_click,
            } => {
                let row = Box::builder()
                    .orientation(Orientation::Horizontal)
                    .spacing(8)
                    .build();

                let icon_img = Image::builder()
                    .icon_name(icon)
                    .pixel_size(15)
                    .css_classes(["ctx-icon"])
                    .build();
                let text_lbl = Label::builder()
                    .label(&label)
                    .halign(Align::Start)
                    .hexpand(true)
                    .css_classes(["ctx-label"])
                    .build();
                row.append(&icon_img);
                row.append(&text_lbl);

                let btn = Button::builder()
                    .child(&row)
                    .css_classes(if danger {
                        vec!["ctx-item", "danger"]
                    } else {
                        vec!["ctx-item"]
                    })
                    .build();

                let pop_ref = popover.clone();
                let cb = Rc::new(on_click);
                btn.connect_clicked(move |_| {
                    pop_ref.popdown();
                    cb();
                });
                list.append(&btn);
            }
        }
    }

    popover.set_child(Some(&list));
    popover.set_parent(parent);

    let on_close = on_close.map(Rc::new);
    popover.connect_closed(move |pop| {
        if let Some(cb) = &on_close {
            cb();
        }
        pop.unparent();
    });

    popover.popup();
}

/// Pasang pemicu klik kanan (mouse button 3) ke widget manapun dengan satu baris.
pub fn attach_right_click<W, F>(widget: &W, handler: F)
where
    W: IsA<Widget>,
    F: Fn(&W, f64, f64) + 'static,
{
    let gesture = gtk::GestureClick::builder().button(3).build();
    let w_clone = widget.clone();
    gesture.connect_pressed(move |g, _, x, y| {
        g.set_state(gtk::EventSequenceState::Claimed);
        handler(&w_clone, x, y);
    });
    widget.add_controller(gesture);
}
