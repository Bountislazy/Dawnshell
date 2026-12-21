use crate::icons;
use crate::ipc::{set_workspace_layout, WorkspaceLayout};
use crate::motion;
use gtk::prelude::*;
use gtk::{Box, Button, Image, Label, Orientation};
use std::cell::Cell;
use std::rc::Rc;

/// Satu tombol ringkas di samping workspace: klik sekali untuk langsung berganti
/// mode layout workspace aktif (`Drift` -> `Tile` -> `Float`), memakai ikon YAMIS.
#[derive(Clone)]
pub struct LayoutModeWidget {
    pub button: Button,
    icon: Image,
    label: Label,
    current: Rc<Cell<WorkspaceLayout>>,
}

impl LayoutModeWidget {
    pub fn new() -> Self {
        let icon = icons::image(&["layout-drift", "layout"], "view-paged-symbolic", 15);
        let label = Label::new(Some("Drift"));

        let inner = Box::new(Orientation::Horizontal, 6);
        inner.append(&icon);
        inner.append(&label);

        let button = Button::builder()
            .child(&inner)
            .css_classes(["layout-mode-btn", "mode-drift"])
            .build();

        let current = Rc::new(Cell::new(WorkspaceLayout::Drift));
        let widget = Self {
            button,
            icon,
            label,
            current,
        };

        let this = widget.clone();
        widget.button.connect_clicked(move |_| {
            let next = this.current.get().next();
            this.set_layout(next);
            set_workspace_layout(next);
        });

        widget.apply_visual(WorkspaceLayout::Drift);
        widget
    }

    /// Sinkronkan ikon, label, & gaya tombol saat workspace/layout berubah dari IPC Umbriel.
    pub fn set_layout(&self, layout: WorkspaceLayout) {
        if self.current.get() == layout {
            return;
        }
        self.current.set(layout);
        self.apply_visual(layout);
    }

    fn apply_visual(&self, layout: WorkspaceLayout) {
        let (custom_key, icon_name, text, tooltip) = match layout {
            WorkspaceLayout::Drift => (
                "layout-drift",
                "view-paged-symbolic",
                "Drift",
                "Layout Workspace: Drift / Scrolling (Klik: ganti ke Tile)",
            ),
            WorkspaceLayout::Tiling => (
                "layout-tile",
                "view-grid-symbolic",
                "Tile",
                "Layout Workspace: Tiling / Dwindle (Klik: ganti ke Float)",
            ),
            WorkspaceLayout::Floating => (
                "layout-float",
                "preferences-system-windows-actions",
                "Float",
                "Layout Workspace: Floating / Stacking (Klik: ganti ke Drift)",
            ),
        };

        icons::apply(&self.icon, &[custom_key, "layout"], icon_name);
        self.label.set_label(text);
        self.button.set_tooltip_text(Some(tooltip));
        motion::set_class(&self.button, "mode-drift", layout == WorkspaceLayout::Drift);
        motion::set_class(
            &self.button,
            "mode-tiling",
            layout == WorkspaceLayout::Tiling,
        );
        motion::set_class(
            &self.button,
            "mode-floating",
            layout == WorkspaceLayout::Floating,
        );
    }
}
