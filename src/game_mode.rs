use crate::desktop::DesktopHandle;
use crate::ipc::WindowInfo;
use crate::motion;
use std::cell::Cell;
use std::rc::Rc;

/// Pengelola Game Mode & Fullscreen Power Saver (terinspirasi iNiR `GameMode` + `WidgetPowerManager`).
/// - Otomatis mendeteksi jendela fullscreen dari IPC Umbriel
/// - Menjeda animasi UI & live video wallpaper saat aktif untuk menghemat GPU/CPU/RAM
/// - Dapat juga di-toggle manual lewat `dawnshell-ctl gamemode`
#[derive(Clone)]
pub struct GameMode {
    manual: Rc<Cell<bool>>,
    auto_fullscreen: Rc<Cell<bool>>,
    active: Rc<Cell<bool>>,
    user_animations_enabled: Rc<Cell<bool>>,
    desktop: DesktopHandle,
}

impl GameMode {
    pub fn new(desktop: DesktopHandle, animations_enabled: bool) -> Self {
        Self {
            manual: Rc::new(Cell::new(false)),
            auto_fullscreen: Rc::new(Cell::new(false)),
            active: Rc::new(Cell::new(false)),
            user_animations_enabled: Rc::new(Cell::new(animations_enabled)),
            desktop,
        }
    }

    #[allow(dead_code)]
    pub fn set_user_animations(&self, enabled: bool) {
        self.user_animations_enabled.set(enabled);
        if !self.active.get() {
            motion::set_animations_enabled(enabled);
        }
    }

    #[allow(dead_code)]
    pub fn is_active(&self) -> bool {
        self.active.get()
    }

    pub fn toggle_manual(&self) -> bool {
        let next = !self.manual.get();
        self.manual.set(next);
        self.apply();
        self.active.get()
    }

    pub fn update_windows(&self, windows: &[WindowInfo]) {
        let has_fs = windows
            .iter()
            .any(|w| w.fullscreen && w.visible && !w.minimized);
        if self.auto_fullscreen.replace(has_fs) != has_fs {
            self.apply();
        }
    }

    fn apply(&self) {
        let should_be_active = self.manual.get() || self.auto_fullscreen.get();
        if self.active.replace(should_be_active) == should_be_active {
            return;
        }
        if should_be_active {
            motion::set_animations_enabled(false);
            self.desktop.set_paused(true);
        } else {
            motion::set_animations_enabled(self.user_animations_enabled.get());
            self.desktop.set_paused(false);
        }
    }
}
