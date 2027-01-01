use crate::motion::attached_shape::{compute_iris_metrics, IrisOrigin, IRIS_FEATHER_STOPS};
use gtk::gdk;
use gtk::glib;
use gtk::graphene::{Point, Rect};
use gtk::gsk;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::{Cell, RefCell};

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct SpringTransformBin {
        pub child: RefCell<Option<gtk::Widget>>,
        pub tx: Cell<f32>,
        pub ty: Cell<f32>,
        pub scale: Cell<f32>,
        pub alpha: Cell<f32>,
        pub iris_active: Cell<bool>,
        pub iris_reveal: Cell<f64>,
        pub iris_origin: Cell<IrisOrigin>,
        pub iris_ox: Cell<f64>,
        pub iris_oy: Cell<f64>,
        pub iris_ref_w: Cell<f64>,
        pub iris_ref_h: Cell<f64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SpringTransformBin {
        const NAME: &'static str = "DawnShellSpringTransformBin";
        type Type = super::SpringTransformBin;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_layout_manager_type::<gtk::BinLayout>();
        }
    }

    impl ObjectImpl for SpringTransformBin {
        fn constructed(&self) {
            self.parent_constructed();
            self.scale.set(1.0);
            self.alpha.set(1.0);
            self.iris_reveal.set(1.0);
        }

        fn dispose(&self) {
            if let Some(child) = self.child.borrow_mut().take() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for SpringTransformBin {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let child_opt = self.child.borrow().clone();
            let Some(child) = child_opt else {
                return;
            };
            let alpha = self.alpha.get().clamp(0.0, 1.0);
            if alpha <= 0.001 {
                return;
            }
            let tx = self.tx.get();
            let ty = self.ty.get();
            let scale = self.scale.get().max(0.01);
            let iris_active = self.iris_active.get();
            let iris_reveal = self.iris_reveal.get();

            let identity_tf = tx.abs() < 0.01 && ty.abs() < 0.01 && (scale - 1.0).abs() < 0.0005;
            let full_alpha = alpha >= 0.9995;

            if identity_tf && full_alpha && (!iris_active || iris_reveal >= 0.999) {
                self.obj().snapshot_child(&child, snapshot);
                return;
            }

            let w = self.obj().width() as f32;
            let h = self.obj().height() as f32;
            if w <= 0.5 || h <= 0.5 {
                return;
            }

            let iris_metrics = if iris_active {
                let ref_w = self.iris_ref_w.get();
                let ref_h = self.iris_ref_h.get();
                let ew = if ref_w > 0.5 { ref_w } else { w as f64 };
                let eh = if ref_h > 0.5 { ref_h } else { h as f64 };
                let m = compute_iris_metrics(
                    self.iris_ox.get(),
                    self.iris_oy.get(),
                    ew,
                    eh,
                    iris_reveal,
                    self.iris_origin.get(),
                );
                if m.hidden {
                    return;
                }
                if m.full {
                    None
                } else {
                    Some(m)
                }
            } else {
                None
            };

            let cx = w * 0.5;
            let cy = h * 0.5;

            snapshot.save();
            if !full_alpha {
                snapshot.push_opacity(alpha as f64);
            }
            if !identity_tf {
                let tf = gsk::Transform::new()
                    .translate(&Point::new(cx + tx, cy + ty))
                    .scale(scale, scale)
                    .translate(&Point::new(-cx, -cy));
                snapshot.transform(Some(&tf));
            }

            if let Some(m) = iris_metrics {
                let r = m.radius.max(0.5) as f32;
                let icx = m.cx as f32;
                let icy = m.cy as f32;
                // Clip lingkaran GPU di luar radius agar fragmen luar dilewati
                let circle_rect = Rect::new(icx - r, icy - r, r * 2.0, r * 2.0);
                snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(circle_rect, r));

                // Masker gradien radial smoothstep feather `0.03` + fade `smoothstep(0.0, 0.2, p)`
                let inner_ratio = (m.inner_radius / m.radius.max(0.5)).clamp(0.0, 0.999) as f32;
                let span = (1.0 - inner_ratio).max(0.001);
                let fade = m.fade_alpha as f32;

                let mut stops = Vec::with_capacity(IRIS_FEATHER_STOPS.len() + 1);
                if inner_ratio > 0.001 {
                    stops.push(gsk::ColorStop::new(
                        0.0,
                        gdk::RGBA::new(1.0, 1.0, 1.0, fade),
                    ));
                }
                for (t_stop, s) in IRIS_FEATHER_STOPS {
                    let off = (inner_ratio + (t_stop as f32) * span).clamp(0.0, 1.0);
                    let a = ((s as f32) * fade).clamp(0.0, 1.0);
                    stops.push(gsk::ColorStop::new(off, gdk::RGBA::new(1.0, 1.0, 1.0, a)));
                }

                snapshot.push_mask(gsk::MaskMode::Alpha);
                let bounds = Rect::new(0.0, 0.0, w, h);
                snapshot.append_radial_gradient(
                    &bounds,
                    &Point::new(icx, icy),
                    r,
                    r,
                    0.0,
                    1.0,
                    &stops,
                );
                snapshot.pop(); // selesai merekam mask -> mulai merekam source

                self.obj().snapshot_child(&child, snapshot);

                snapshot.pop(); // selesai mask node
                snapshot.pop(); // selesai rounded clip
            } else {
                self.obj().snapshot_child(&child, snapshot);
            }

            if !full_alpha {
                snapshot.pop();
            }
            snapshot.restore();
        }
    }
}

glib::wrapper! {
    /// Kontainer 1-anak yang menerapkan transformasi GPU (`translate`, `scale`, `opacity`)
    /// dan Circular Iris Reveal (`push_rounded_clip` + `push_mask` feather `0.03`) di fase
    /// `snapshot` GSK tanpa relayout maupun reparse CSS per frame.
    pub struct SpringTransformBin(ObjectSubclass<imp::SpringTransformBin>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl SpringTransformBin {
    pub fn new(child: &impl IsA<gtk::Widget>) -> Self {
        let this: Self = glib::Object::new();
        this.set_child(Some(child));
        this
    }

    pub fn set_child(&self, child: Option<&impl IsA<gtk::Widget>>) {
        let imp = self.imp();
        if let Some(old) = imp.child.borrow_mut().take() {
            old.unparent();
        }
        if let Some(c) = child {
            let w = c.as_ref().clone();
            w.set_parent(self);
            *imp.child.borrow_mut() = Some(w);
        }
    }

    pub fn set_transform(&self, tx: f32, ty: f32, scale: f32, alpha: f32) {
        let imp = self.imp();
        imp.tx.set(tx);
        imp.ty.set(ty);
        imp.scale.set(scale);
        imp.alpha.set(alpha);
        self.queue_draw();
    }

    /// Terapkan Circular Iris Reveal pada area lokal `(ox, oy, ref_w, ref_h)`
    /// (bila `ref_w/ref_h == 0.0`, memakai ukuran widget aktual penuh).
    pub fn set_iris_rect(
        &self,
        ox: f64,
        oy: f64,
        ref_w: f64,
        ref_h: f64,
        reveal: f64,
        origin: IrisOrigin,
    ) {
        let imp = self.imp();
        imp.iris_active.set(true);
        imp.iris_reveal.set(reveal.clamp(0.0, 1.0));
        imp.iris_origin.set(origin);
        imp.iris_ox.set(ox);
        imp.iris_oy.set(oy);
        imp.iris_ref_w.set(ref_w.max(0.0));
        imp.iris_ref_h.set(ref_h.max(0.0));
        self.queue_draw();
    }

    /// Terapkan Circular Iris Reveal pada seluruh area widget `(0, 0, w, h)`.
    pub fn set_iris(&self, reveal: f64, origin: IrisOrigin, ref_w: f64, ref_h: f64) {
        self.set_iris_rect(0.0, 0.0, ref_w, ref_h, reveal, origin);
    }

    /// Nonaktifkan Iris Reveal (kembali ke fast-path 0% overhead).
    pub fn clear_iris(&self) {
        let imp = self.imp();
        if imp.iris_active.replace(false) {
            imp.iris_reveal.set(1.0);
            self.queue_draw();
        }
    }

    pub fn reset_transform(&self) {
        let imp = self.imp();
        imp.tx.set(0.0);
        imp.ty.set(0.0);
        imp.scale.set(1.0);
        imp.alpha.set(1.0);
        imp.iris_active.set(false);
        imp.iris_reveal.set(1.0);
        self.queue_draw();
    }
}
