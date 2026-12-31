use crate::theme;
use gtk::cairo;
use gtk::prelude::*;
use gtk::{Application, ApplicationWindow, DrawingArea};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::f64::consts::{FRAC_PI_2, PI};

const CORNER_R: i32 = 16;

/// 4 sudut membulat (concave cutout) tipis di pojok layar agar frame desktop menyatu penuh
/// seperti `screenCorners/` di iNiR. 100% click-through & 0% CPU idle.
#[allow(dead_code)]
#[derive(Clone)]
pub struct ScreenCorners {
    _windows: [ApplicationWindow; 4],
}

#[allow(dead_code)]
impl ScreenCorners {
    pub fn new(app: &Application) -> Self {
        let specs = [
            (Edge::Top, Edge::Left, 0.0, 0.0, false, false),
            (Edge::Top, Edge::Right, 1.0, 0.0, true, false),
            (Edge::Bottom, Edge::Left, 0.0, 1.0, false, true),
            (Edge::Bottom, Edge::Right, 1.0, 1.0, true, true),
        ];

        let wins = specs.map(|(v_edge, h_edge, _, _, flip_x, flip_y)| {
            let win = ApplicationWindow::builder()
                .application(app)
                .decorated(false)
                .resizable(false)
                .build();
            win.init_layer_shell();
            win.set_namespace("dawnshell-corners");
            win.set_layer(Layer::Overlay);
            win.set_keyboard_mode(KeyboardMode::None);
            win.set_exclusive_zone(-1);
            win.set_anchor(v_edge, true);
            win.set_anchor(h_edge, true);

            let area = DrawingArea::builder()
                .content_width(CORNER_R)
                .content_height(CORNER_R)
                .can_target(false)
                .build();
            area.set_draw_func(move |_, cr, w, h| {
                let r = w.min(h) as f64;
                let _ = cr.save();
                cr.set_operator(cairo::Operator::Clear);
                let _ = cr.paint();
                let _ = cr.restore();

                let _ = cr.save();
                cr.set_operator(cairo::Operator::Over);
                if flip_x {
                    cr.translate(r, 0.0);
                    cr.scale(-1.0, 1.0);
                }
                if flip_y {
                    cr.translate(0.0, r);
                    cr.scale(1.0, -1.0);
                }
                cr.new_path();
                cr.move_to(0.0, 0.0);
                cr.line_to(r, 0.0);
                cr.arc_negative(r, r, r, -FRAC_PI_2, PI);
                cr.close_path();

                // Depth black: hitam pekat di ujung, sedikit memudar ke
                // dalam agar terlihat seperti bezel monitor rounded asli.
                let grad = cairo::RadialGradient::new(0.0, 0.0, 0.0, 0.0, 0.0, r);
                grad.add_color_stop_rgb(0.0, 0.0, 0.0, 0.0);
                grad.add_color_stop_rgb(0.75, 0.01, 0.01, 0.012);
                grad.add_color_stop_rgb(1.0, 0.03, 0.03, 0.035);
                let _ = cr.set_source(&grad);
                let _ = cr.fill();
                let _ = cr.restore();
            });

            let weak_area = area.downgrade();
            theme::on_change(move || {
                if let Some(a) = weak_area.upgrade() {
                    a.queue_draw();
                }
            });

            win.set_child(Some(&area));
            win.connect_realize(|w| {
                if let Some(surface) = w.surface() {
                    let empty = cairo::Region::create();
                    surface.set_input_region(&empty);
                }
            });
            win.present();
            win
        });

        Self { _windows: wins }
    }
}
