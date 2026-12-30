//! Widget Compact Dynamic Island: label status ringkas.
use gtk::prelude::*;
use gtk::{Box, Label, Orientation};

pub fn build() -> (Box, Label) {
    let label = Label::new(Some("●"));
    label.add_css_class("dynamic-island-label");
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_max_width_chars(28);
    let row = Box::new(Orientation::Horizontal, 6);
    row.add_css_class("dynamic-island");
    row.set_halign(gtk::Align::Center);
    row.set_valign(gtk::Align::Center);
    label.set_hexpand(true);
    label.set_halign(gtk::Align::Center);
    label.set_valign(gtk::Align::Center);
    row.append(&label);
    (row, label)
}
