//! Aplikasi pengaturan mandiri DawnShell (`dawnshell-settings`):
//! - Berjalan sebagai proses GTK4 terpisah (`id.dawnshell.Settings`) sehingga seluruh RAM
//!   14 tab, atlas ikon, Pango, dan pipeline Vulkan kembali 100% ke OS begitu jendela ditutup.
//! - Setiap perubahan langsung tersimpan di `~/.config/dawnshell/settings.json` dan diterapkan
//!   real-time ke daemon `dawnshell` via perintah `dawnshell reload-settings`.
use dawnshell::settings::Settings;
use dawnshell::widgets::settings::SettingsWindow;
use dawnshell::{configure_allocator, configure_renderer, matugen, motion, theme};
use gtk::prelude::*;
use gtk::{gio, glib, Application};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::thread;
use std::time::Duration;

const SETTINGS_APP_ID: &str = "id.dawnshell.Settings";

fn resolve_shell_bin() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        let sibling = exe.with_file_name("dawnshell");
        if sibling.is_file() {
            return sibling;
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let local = PathBuf::from(home).join(".local/bin/dawnshell");
        if local.is_file() {
            return local;
        }
    }
    PathBuf::from("dawnshell")
}

fn notify_shell(args: &[&str]) {
    let bin = resolve_shell_bin();
    let owned: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
    thread::spawn(move || {
        let _ = Command::new(bin)
            .args(&owned)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    });
}

fn notify_shell_sync(args: &[&str]) {
    let bin = resolve_shell_bin();
    let _ = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn main() {
    configure_allocator();
    configure_renderer();

    let initial_settings = Settings::load();
    motion::apply_settings(
        initial_settings.anim_preset,
        initial_settings.anim_slowdown,
        initial_settings.iris_origin,
        initial_settings.anim_speed,
    );

    let app = Application::builder()
        .application_id(SETTINGS_APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();

    let init_theme = initial_settings.theme;
    let init_icon_mode = initial_settings.icon_mode;
    let init_font_scale = initial_settings.font_scale;
    let init_wall = initial_settings.wallpaper.clone();
    app.connect_startup(move |_| {
        if init_theme == theme::ThemeId::Wallpaper {
            matugen::apply_from_wallpaper(init_wall.as_deref().map(std::path::Path::new));
        }
        theme::init_settings_app(init_theme, init_icon_mode);
        theme::set_font_scale(init_font_scale);
    });

    // Pastikan dock selalu dipulihkan bila proses keluar (termasuk tutup dari compositor).
    app.connect_shutdown(|_| {
        notify_shell_sync(&["dock-suppress", "off"]);
    });

    let win_slot: Rc<RefCell<Option<SettingsWindow>>> = Rc::new(RefCell::new(None));
    let state_slot: Rc<RefCell<Option<Rc<RefCell<Settings>>>>> = Rc::new(RefCell::new(None));
    let reload_gen = Rc::new(Cell::new(0u64));

    let win_cmd = win_slot.clone();
    let state_cmd = state_slot.clone();
    let reload_cmd = reload_gen.clone();

    app.connect_command_line(move |app, cmd| {
        let args: Vec<String> = cmd
            .arguments()
            .iter()
            .skip(1)
            .map(|a| a.to_string_lossy().to_string())
            .collect();
        let tab_arg: Option<String> = args
            .iter()
            .find(|a| !a.starts_with('-') && *a != "settings")
            .cloned();

        let first_launch = win_cmd.borrow().is_none();
        if first_launch {
            let shared = Rc::new(RefCell::new(Settings::load()));
            *state_cmd.borrow_mut() = Some(shared.clone());

            let win_ref = win_cmd.clone();
            let gen_ref = reload_cmd.clone();
            let app_quit = app.clone();

            let sw = SettingsWindow::new(
                app,
                shared,
                move |next| {
                    // Perbarui tampilan jendela Settings lokal secara instan
                    if theme::current_id() != next.theme {
                        theme::apply(next.theme);
                    }
                    if theme::current_icon_mode() != next.icon_mode {
                        theme::apply_icon_mode(next.icon_mode);
                    }
                    theme::set_font_scale(next.font_scale);
                    motion::apply_settings(
                        next.anim_preset,
                        next.anim_slowdown,
                        next.iris_origin,
                        next.anim_speed,
                    );
                    if let Some(w) = win_ref.borrow().as_ref() {
                        w.set_reduced_motion(motion::reduced_motion());
                    }

                    // Debounce 45ms agar geseran slider mengirim satu reload bersih ke daemon shell
                    let g = gen_ref.get().wrapping_add(1);
                    gen_ref.set(g);
                    let g_chk = gen_ref.clone();
                    glib::timeout_add_local_once(Duration::from_millis(45), move || {
                        if g_chk.get() == g {
                            notify_shell(&["reload-settings"]);
                        }
                    });
                },
                || notify_shell(&["wallpaper"]),
                || notify_shell(&["clear-wallpaper"]),
                || notify_shell(&["launcher"]),
                || notify_shell(&["capture"]),
                |suppressed| {
                    notify_shell(&["dock-suppress", if suppressed { "on" } else { "off" }]);
                },
                move || {
                    app_quit.quit();
                },
            );
            *win_cmd.borrow_mut() = Some(sw);
        } else if let Some(shared) = state_cmd.borrow().as_ref() {
            // Segarkan snapshot jika Settings diubah dari Control Center / CLI sebelum dipanggil ulang
            *shared.borrow_mut() = Settings::load();
        }

        if let Some(sw) = win_cmd.borrow().as_ref() {
            if first_launch {
                sw.open(tab_arg.as_deref());
            } else if let Some(ref tab) = tab_arg {
                sw.open(Some(tab.as_str()));
            } else {
                sw.toggle();
            }
        }

        glib::ExitCode::SUCCESS.into()
    });

    app.run();
}
