mod bar;
mod island;
mod capture;
mod cloud;
mod gdrive;
mod dropbox;
mod nextcloud;
mod s3;
mod context_menu;
mod desktop;
mod dock;
mod easyeffects;
mod game_mode;
mod icons;
mod idle;
mod ipc;
mod kitty;
mod matugen;
mod motion;
mod popup;
mod screen_filter;
mod settings;
mod theme;
mod wallpaper_luma;
mod widgets;

use bar::BarHandle;
use gtk::prelude::*;
use gtk::{gio, glib, Application};
use ipc::{spawn_ipc_listener, IpcEvent};
use settings::{BarEdge, Settings};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use widgets::boot_greeting;
use widgets::capture_ui::CaptureOverlay;
use widgets::cheatsheet::Cheatsheet;
use widgets::clipboard_popup::ClipboardPopup;
use widgets::control_center::ControlCenter;
use widgets::desktop_widgets::DesktopWidgets;
use widgets::launcher::AppLauncher;
use widgets::lockscreen::Lockscreen;
use widgets::osd::{self, OsdEvent, OsdHandle};
use widgets::radial_menu::RadialAction;
use widgets::recording_osd::RecordingOsd;
use widgets::screen_corners::ScreenCorners;
use widgets::screen_draw::ScreenDrawOverlay;
use widgets::settings::SettingsWindow;
use widgets::sidebar_overview::SidebarOverview;
use widgets::wallpaper_picker::WallpaperPicker;
use widgets::workspace_strip::WorkspaceStrip;

const APP_ID: &str = "id.dawnshell.Bar";

fn main() {
    // Default ke renderer OpenGL (`gl`) yang jauh lebih hemat RAM daripada Vulkan swapchain di iGPU AMD,
    // tetap 100% GPU-accelerated dan dapat di-override lewat `GSK_RENDERER=vulkan`.
    if std::env::var_os("GSK_RENDERER").is_none() {
        std::env::set_var("GSK_RENDERER", "gl");
    }

    let initial_settings = Settings::load();
    motion::apply_settings(
        initial_settings.anim_preset,
        initial_settings.anim_slowdown,
        initial_settings.iris_origin,
        initial_settings.anim_speed,
    );
    capture::set_custom_dirs(
        initial_settings.capture_screenshots_dir.as_deref(),
        initial_settings.capture_recordings_dir.as_deref(),
    );
    kitty::apply(&initial_settings);
    easyeffects::ensure_presets_installed();
    idle::init(&initial_settings);
    screen_filter::init(&initial_settings);

    // `HANDLES_COMMAND_LINE` memungkinkan `dawnshell-ctl wallpaper` (Mod+W),
    // `dawnshell-ctl launcher` (Mod), `dawnshell-ctl control`, `dawnshell-ctl capture`, dan `settings`.
    let app = Application::builder()
        .application_id(APP_ID)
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
        theme::init(init_theme, init_icon_mode);
        theme::set_font_scale(init_font_scale);
    });

    let started = Rc::new(Cell::new(false));
    let wall_slot: Rc<RefCell<Option<WallpaperPicker>>> = Rc::new(RefCell::new(None));
    let launcher_slot: Rc<RefCell<Option<AppLauncher>>> = Rc::new(RefCell::new(None));
    let control_slot: Rc<RefCell<Option<ControlCenter>>> = Rc::new(RefCell::new(None));
    let capture_slot: Rc<RefCell<Option<CaptureOverlay>>> = Rc::new(RefCell::new(None));
    let settings_slot: Rc<RefCell<Option<SettingsWindow>>> = Rc::new(RefCell::new(None));
    let overview_slot: Rc<RefCell<Option<SidebarOverview>>> = Rc::new(RefCell::new(None));
    let ws_strip_slot: Rc<RefCell<Option<WorkspaceStrip>>> = Rc::new(RefCell::new(None));
    let clipboard_slot: Rc<RefCell<Option<ClipboardPopup>>> = Rc::new(RefCell::new(None));
    let draw_slot: Rc<RefCell<Option<ScreenDrawOverlay>>> = Rc::new(RefCell::new(None));
    let cheatsheet_slot: Rc<RefCell<Option<Cheatsheet>>> = Rc::new(RefCell::new(None));
    let gamemode_slot: Rc<RefCell<Option<game_mode::GameMode>>> = Rc::new(RefCell::new(None));
    let shared_settings_global: Rc<RefCell<Option<Rc<RefCell<Settings>>>>> = Rc::new(RefCell::new(None));
    let lock_slot: Rc<RefCell<Option<Lockscreen>>> = Rc::new(RefCell::new(None));
    let widgets_slot: Rc<RefCell<Option<DesktopWidgets>>> = Rc::new(RefCell::new(None));
    let osd_slot: Rc<RefCell<Option<OsdHandle>>> = Rc::new(RefCell::new(None));
    let bar_global: Rc<RefCell<Option<BarHandle>>> = Rc::new(RefCell::new(None));

    let started_cmd = started.clone();
    let wall_cmd = wall_slot.clone();
    let launcher_cmd = launcher_slot.clone();
    let control_cmd = control_slot.clone();
    let capture_cmd = capture_slot.clone();
    let settings_cmd = settings_slot.clone();
    let overview_cmd = overview_slot.clone();
    let ws_strip_cmd = ws_strip_slot.clone();
    let clipboard_cmd = clipboard_slot.clone();
    let draw_cmd = draw_slot.clone();
    let cheatsheet_cmd = cheatsheet_slot.clone();
    let gamemode_cmd = gamemode_slot.clone();
    let shared_settings_cmd = shared_settings_global.clone();
    let lock_cmd = lock_slot.clone();
    let widgets_cmd = widgets_slot.clone();
    let osd_cmd = osd_slot.clone();
    let bar_cmd = bar_global.clone();
    app.connect_command_line(move |app, cmd| {
        let args: Vec<String> = cmd
            .arguments()
            .iter()
            .skip(1)
            .map(|a| a.to_string_lossy().to_string())
            .collect();

        let want_wallpaper = args.iter().any(|s| s == "wallpaper" || s == "--wallpaper");
        let want_launcher = args.iter().any(|s| s == "launcher" || s == "--launcher");
        let want_control = args.iter().any(|s| s == "control" || s == "--control");
        let want_capture = args.iter().any(|s| s == "capture" || s == "--capture");
        let want_settings = args.iter().any(|s| s == "settings" || s == "--settings");
        let want_lock = args.iter().any(|s| s == "lock" || s == "--lock");
        let want_music = args.iter().any(|s| s == "music" || s == "--music");
        let want_profile = args.iter().any(|s| s == "profile" || s == "--profile");
        let want_battery = args.iter().any(|s| s == "battery" || s == "--battery");
        let want_wifi = args.iter().any(|s| s == "wifi" || s == "--wifi");
        let want_audio = args.iter().any(|s| s == "audio" || s == "--audio");
        let want_calendar = args.iter().any(|s| s == "calendar" || s == "--calendar");
        let want_island = args.iter().any(|s| s == "island" || s == "--island");
        let want_zotero = args.iter().any(|s| s == "zotero" || s == "--zotero");
        let want_widgets = args.iter().any(|s| s == "widgets" || s == "--widgets");
        let want_cloud = args.iter().any(|s| s == "cloud" || s == "--cloud");
        let want_overview = args.iter().any(|s| s == "overview" || s == "--overview");
        let want_ws_strip = args
            .iter()
            .any(|s| s == "workspace-strip" || s == "--workspace-strip" || s == "ws-strip");
        let want_clipboard = args.iter().any(|s| s == "clipboard" || s == "--clipboard");
        let want_radial = args.iter().any(|s| s == "radial" || s == "--radial");
        let want_ocr = args.iter().any(|s| s == "ocr" || s == "--ocr");
        let want_draw = args.iter().any(|s| s == "draw" || s == "drawing" || s == "--draw");
        let want_cheatsheet = args.iter().any(|s| s == "cheatsheet" || s == "--cheatsheet");
        let want_gamemode = args.iter().any(|s| s == "gamemode" || s == "--gamemode");
        let want_nightlight = args
            .iter()
            .any(|s| s == "nightlight" || s == "night-light" || s == "--nightlight");
        let want_reading = args
            .iter()
            .any(|s| s == "reading" || s == "reading-mode" || s == "--reading");
        let settings_tab_arg: Option<String> = args
            .iter()
            .position(|s| s == "settings" || s == "--settings")
            .and_then(|idx| args.get(idx + 1).cloned());
        let anim_preset_arg: Option<String> = args
            .iter()
            .position(|s| s == "anim-preset" || s == "--anim-preset")
            .and_then(|idx| args.get(idx + 1).cloned());

        if !started_cmd.replace(true) {
            let shared_settings = Rc::new(RefCell::new(initial_settings.clone()));
            *shared_settings_cmd.borrow_mut() = Some(shared_settings.clone());
            let bar_slot: Rc<RefCell<Option<BarHandle>>> = Rc::new(RefCell::new(None));

            let open_settings_any = {
                let set = settings_cmd.clone();
                let wall = wall_cmd.clone();
                let launch = launcher_cmd.clone();
                let cc = control_cmd.clone();
                let cap = capture_cmd.clone();
                move || {
                    if let Some(w) = wall.borrow().as_ref() {
                        w.close();
                    }
                    if let Some(l) = launch.borrow().as_ref() {
                        l.close();
                    }
                    if let Some(c) = cc.borrow().as_ref() {
                        c.close();
                    }
                    if let Some(k) = cap.borrow().as_ref() {
                        k.close();
                    }
                    if let Some(sw) = set.borrow().as_ref() {
                        sw.open(None);
                    }
                }
            };
            let open_settings_desktop = open_settings_any.clone();
            let open_settings_dock = open_settings_any.clone();
            let open_settings_cc = open_settings_any;

            let open_control_desktop = {
                let slot = control_cmd.clone();
                let set = settings_cmd.clone();
                move || {
                    if let Some(sw) = set.borrow().as_ref() {
                        sw.close();
                    }
                    if let Some(cc) = slot.borrow().as_ref() {
                        cc.toggle();
                    }
                }
            };
            let open_wall_desktop = {
                let slot = wall_cmd.clone();
                let set = settings_cmd.clone();
                move || {
                    if let Some(sw) = set.borrow().as_ref() {
                        sw.close();
                    }
                    if let Some(picker) = slot.borrow().as_ref() {
                        picker.toggle();
                    }
                }
            };
            let open_wall_cc = {
                let slot = wall_cmd.clone();
                let set = settings_cmd.clone();
                move || {
                    if let Some(sw) = set.borrow().as_ref() {
                        sw.close();
                    }
                    if let Some(picker) = slot.borrow().as_ref() {
                        picker.open();
                    }
                }
            };
            let open_launcher_dock = {
                let slot = launcher_cmd.clone();
                let set = settings_cmd.clone();
                move || {
                    if let Some(sw) = set.borrow().as_ref() {
                        sw.close();
                    }
                    if let Some(launcher) = slot.borrow().as_ref() {
                        launcher.toggle();
                    }
                }
            };
            let open_launcher_desktop = open_launcher_dock.clone();
            let open_launcher_settings = open_launcher_dock.clone();
            let open_wall_settings = open_wall_cc.clone();

            let open_capture_any = {
                let cap = capture_cmd.clone();
                let wall = wall_cmd.clone();
                let launch = launcher_cmd.clone();
                let cc = control_cmd.clone();
                let set = settings_cmd.clone();
                move || {
                    if let Some(w) = wall.borrow().as_ref() {
                        w.close();
                    }
                    if let Some(l) = launch.borrow().as_ref() {
                        l.close();
                    }
                    if let Some(c) = cc.borrow().as_ref() {
                        c.close();
                    }
                    if let Some(sw) = set.borrow().as_ref() {
                        sw.close();
                    }
                    if let Some(k) = cap.borrow().as_ref() {
                        k.toggle();
                    }
                }
            };
            let open_capture_desktop = open_capture_any.clone();
            let open_capture_cc = open_capture_any.clone();
            let open_capture_settings = open_capture_any.clone();
            let open_capture_bar = open_capture_any;

            let stop_recording_bar = {
                let cap = capture_cmd.clone();
                move || {
                    if let Some(k) = cap.borrow().as_ref() {
                        k.stop_recording();
                    }
                }
            };

            let before_control_bar = {
                let wall = wall_cmd.clone();
                let launch = launcher_cmd.clone();
                let cap = capture_cmd.clone();
                let set = settings_cmd.clone();
                move || {
                    if let Some(w) = wall.borrow().as_ref() {
                        w.close();
                    }
                    if let Some(l) = launch.borrow().as_ref() {
                        l.close();
                    }
                    if let Some(k) = cap.borrow().as_ref() {
                        k.close();
                    }
                    if let Some(sw) = set.borrow().as_ref() {
                        sw.close();
                    }
                }
            };

            let desktop_handle = desktop::build_desktop(
                app,
                shared_settings.clone(),
                open_control_desktop,
                open_settings_desktop,
                open_wall_desktop,
                open_launcher_desktop,
                open_capture_desktop,
            );
            let desktop_clear = desktop_handle.clone();
            let desktop_apply = desktop_handle.clone();
            let picker = WallpaperPicker::new(app, desktop_handle.clone(), shared_settings.clone());
            *wall_cmd.borrow_mut() = Some(picker.clone());

            let dock_handle = dock::build_dock(
                app,
                shared_settings.clone(),
                open_settings_dock,
                open_launcher_dock,
            );
            let launcher = AppLauncher::new(app, dock_handle.clone(), shared_settings.clone());
            *launcher_cmd.borrow_mut() = Some(launcher.clone());

            let bar_rec = bar_slot.clone();
            let stop_recording_osd = stop_recording_bar.clone();
            let rec_osd = RecordingOsd::new(app, stop_recording_osd);
            let rec_osd_cb = rec_osd.clone();
            let capture_overlay =
                CaptureOverlay::new(app, shared_settings.clone(), move |recording| {
                    if let Some(bar) = bar_rec.borrow().as_ref() {
                        bar.set_recording(recording);
                    }
                    rec_osd_cb.set_recording(recording);
                });
            *capture_cmd.borrow_mut() = Some(capture_overlay);

            let control_center = ControlCenter::new(
                app,
                shared_settings.clone(),
                open_wall_cc,
                open_capture_cc,
                open_settings_cc,
            );
            *control_cmd.borrow_mut() = Some(control_center);

            // `Lockscreen` dibuat lazy (hanya dialokasikan saat pertama kali dikunci)
            // agar hemat RAM & GPU surface saat idle.
            let desktop_widgets = DesktopWidgets::new(app, shared_settings.clone());
            *widgets_cmd.borrow_mut() = Some(desktop_widgets);

            let bar_apply = bar_slot.clone();
            let dock_apply = dock_handle.clone();
            let launcher_apply = launcher.clone();
            let picker_apply = picker;
            let cc_apply = control_cmd.clone();
            let set_apply = settings_cmd.clone();
            let lock_apply = lock_cmd.clone();
            let widgets_apply = widgets_cmd.clone();
            let gm_apply = gamemode_cmd.clone();
            let osd_handle = OsdHandle::new(app, &shared_settings.borrow());
            *osd_cmd.borrow_mut() = Some(osd_handle);
            let osd_apply = osd_cmd.clone();
            let last_settings = Rc::new(RefCell::new(shared_settings.borrow().clone()));
            let kitty_debounce_gen = Rc::new(Cell::new(0u64));

            let settings_window = SettingsWindow::new(
                app,
                shared_settings.clone(),
                dock_handle.clone(),
                move |next| {
                    if theme::current_id() != next.theme {
                        theme::apply(next.theme);
                    }
                    if theme::current_icon_mode() != next.icon_mode {
                        theme::apply_icon_mode(next.icon_mode);
                    }
                    theme::set_font_scale(next.font_scale);
                    idle::apply_settings(next);
                    screen_filter::apply_settings(next);
                    motion::apply_settings(
                        next.anim_preset,
                        next.anim_slowdown,
                        next.iris_origin,
                        next.anim_speed,
                    );
                    if let Some(gm) = gm_apply.borrow().as_ref() {
                        gm.set_user_animations(next.anim_preset != settings::AnimationPreset::Mati);
                    }
                    capture::set_custom_dirs(
                        next.capture_screenshots_dir.as_deref(),
                        next.capture_recordings_dir.as_deref(),
                    );
                    // Debounce 180ms agar geseran slider tidak menulis config & pkill Kitty berulang kali
                    let k_gen = kitty_debounce_gen.get().wrapping_add(1);
                    kitty_debounce_gen.set(k_gen);
                    let k_ref = kitty_debounce_gen.clone();
                    let k_snap = next.clone();
                    glib::timeout_add_local_once(Duration::from_millis(180), move || {
                        if k_ref.get() == k_gen {
                            kitty::apply(&k_snap);
                        }
                    });

                    let reduced = motion::reduced_motion();
                    if let Some(bar) = bar_apply.borrow().as_ref() {
                        bar.set_reduced_motion(reduced);
                        bar.apply_settings(next);
                    }
                    dock_apply.set_reduced_motion(reduced);
                    dock_apply.apply_settings(next);
                    dock_apply.refresh_icons();
                    launcher_apply.set_reduced_motion(reduced);
                    picker_apply.set_reduced_motion(reduced);
                    if let Some(cc) = cc_apply.borrow().as_ref() {
                        cc.set_reduced_motion(reduced);
                        cc.apply_settings(next);
                    }
                    if let Some(sw) = set_apply.borrow().as_ref() {
                        sw.set_reduced_motion(reduced);
                    }
                    if let Some(lk) = lock_apply.borrow().as_ref() {
                        lk.apply_settings();
                    }
                    if let Some(dw) = widgets_apply.borrow().as_ref() {
                        dw.refresh_theme_and_avatar();
                    }
                    // Deteksi wallpaper dari nilai, bukan judul OSD.
                    let (wall_changed, diff) = {
                        let mut prev = last_settings.borrow_mut();
                        let changed = prev.wallpaper != next.wallpaper;
                        let msg = describe_settings_diff(&prev, next);
                        *prev = next.clone();
                        (changed, msg)
                    };
                    if wall_changed {
                        // Settings sudah persist oleh caller; jangan save lagi.
                        desktop_apply.apply_wallpaper(
                            desktop::WallpaperSpec::from_path(
                                next.wallpaper.as_deref().map(std::path::PathBuf::from),
                            ),
                            desktop::ApplyOptions { force: false, persist: false },
                        );
                    }
                    if let Some(osd) = osd_apply.borrow().as_ref() {
                        osd.apply_settings(next);
                        if let Some((title, body)) = diff {
                            osd.show(OsdEvent::Notification {
                                title: title.to_string(),
                                body,
                            });
                        }
                    }
                },
                open_wall_settings,
                move || desktop_clear.set_wallpaper(None),
                open_launcher_settings,
                open_capture_settings,
            );
            *settings_cmd.borrow_mut() = Some(settings_window);

            let control_for_bar = control_cmd
                .borrow()
                .as_ref()
                .expect("control_center initialized")
                .clone();
            let on_radial_action = {
                let clip = clipboard_cmd.clone();
                let cap = capture_cmd.clone();
                let draw = draw_cmd.clone();
                let wall = wall_cmd.clone();
                let launch = launcher_cmd.clone();
                let cc = control_cmd.clone();
                let set = settings_cmd.clone();
                move |action: RadialAction| {
                    if let Some(w) = wall.borrow().as_ref() {
                        w.close();
                    }
                    if let Some(l) = launch.borrow().as_ref() {
                        l.close();
                    }
                    if let Some(c) = cc.borrow().as_ref() {
                        c.close();
                    }
                    if let Some(sw) = set.borrow().as_ref() {
                        sw.close();
                    }
                    match action {
                        RadialAction::Clipboard => {
                            if let Some(k) = cap.borrow().as_ref() {
                                k.close();
                            }
                            if let Some(d) = draw.borrow().as_ref() {
                                d.close();
                            }
                            if let Some(cb) = clip.borrow().as_ref() {
                                cb.toggle();
                            }
                        }
                        RadialAction::Ocr => {
                            if let Some(d) = draw.borrow().as_ref() {
                                d.close();
                            }
                            if let Some(k) = cap.borrow().as_ref() {
                                k.open_for_ocr();
                            }
                        }
                        RadialAction::Drawing => {
                            if let Some(k) = cap.borrow().as_ref() {
                                k.close();
                            }
                            if let Some(d) = draw.borrow().as_ref() {
                                d.toggle();
                            }
                        }
                    }
                }
            };
            let bar_handle = bar::build_bar(
                app,
                &shared_settings.borrow(),
                control_for_bar,
                before_control_bar,
                open_capture_bar,
                stop_recording_bar,
                on_radial_action,
            );
            {
                let desktop_cards = desktop_handle.clone();
                bar_handle.connect_popup_state(move |active| {
                    desktop_cards.set_card_open(active.is_some());
                });
            }
            *bar_slot.borrow_mut() = Some(bar_handle.clone());
            *bar_cmd.borrow_mut() = Some(bar_handle.clone());

            let _screen_corners = ScreenCorners::new(app);
            boot_greeting::show_once(app, &shared_settings.borrow());
            let clipboard = ClipboardPopup::new(app);
            *clipboard_cmd.borrow_mut() = Some(clipboard);
            let draw_overlay = ScreenDrawOverlay::new(app);
            *draw_cmd.borrow_mut() = Some(draw_overlay);
            let cheatsheet = Cheatsheet::new(app);
            *cheatsheet_cmd.borrow_mut() = Some(cheatsheet);
            let gm = game_mode::GameMode::new(
                desktop_handle.clone(),
                initial_settings.anim_preset != settings::AnimationPreset::Mati,
            );
            *gamemode_cmd.borrow_mut() = Some(gm.clone());

            let overview = SidebarOverview::new(app);
            *overview_cmd.borrow_mut() = Some(overview.clone());
            let ws_strip = WorkspaceStrip::new(app);
            *ws_strip_cmd.borrow_mut() = Some(ws_strip.clone());
            let last_ws: Rc<RefCell<Vec<ipc::Workspace>>> = Rc::new(RefCell::new(Vec::new()));
            let last_wins: Rc<RefCell<Vec<ipc::WindowInfo>>> = Rc::new(RefCell::new(Vec::new()));

            // Satu koneksi IPC Umbriel terpusat untuk Bar, Dock, Overview, WorkspaceStrip, GameMode, dan penjaga batas bar floating
            let rx = spawn_ipc_listener();
            glib::timeout_add_local(Duration::from_millis(100), move || {
                while let Ok(event) = rx.try_recv() {
                    match event {
                        IpcEvent::Workspaces(ws_list) => {
                            bar_handle.update_workspaces(&ws_list);
                            *last_ws.borrow_mut() = ws_list;
                            overview.update(&last_ws.borrow(), &last_wins.borrow());
                            ws_strip.update(&last_ws.borrow(), &last_wins.borrow());
                        }
                        IpcEvent::Windows(win_list) => {
                            if bar_handle.position() == BarEdge::Top {
                                ipc::clamp_floating_below_bar(&win_list, bar_handle.bar_height());
                            }
                            dock_handle.update_windows(&win_list);
                            bar_handle.update_active_app(&win_list);
                            gm.update_windows(&win_list);
                            desktop_handle.set_covered(win_list.iter().any(|w| {
                                w.visible
                                    && !w.minimized
                                    && (w.maximized
                                        || w.fullscreen
                                        || (w.width >= 1400 && w.height >= 850))
                            }));
                            *last_wins.borrow_mut() = win_list;
                            overview.update(&last_ws.borrow(), &last_wins.borrow());
                            ws_strip.update(&last_ws.borrow(), &last_wins.borrow());
                        }
                    }
                }
                glib::ControlFlow::Continue
            });

            // Scheduler ringan untuk auto-backup Google Drive (hanya bekerja bila `interval_mins > 0`)
            let osd_cloud = osd_cmd.clone();
            let cloud_settings = shared_settings.clone();
            let last_cloud_run = Rc::new(Cell::new(std::time::Instant::now()));
            glib::timeout_add_local(Duration::from_secs(60), move || {
                let cfg = cloud::load_config();
                if cloud_settings.borrow().cloud_enabled
                    && cfg.enabled
                    && cfg.interval_mins > 0
                    && last_cloud_run.get().elapsed() >= Duration::from_secs(cfg.interval_mins as u64 * 60)
                {
                    last_cloud_run.set(std::time::Instant::now());
                    let rx = cloud::spawn_sync(cfg);
                    let osd_ref = osd_cloud.clone();
                    glib::timeout_add_local(Duration::from_millis(200), move || match rx.try_recv() {
                        Ok(cloud::SyncEvent::Finished { summary, .. }) => {
                            if let Some(osd) = osd_ref.borrow().as_ref() {
                                osd.show(OsdEvent::Notification {
                                    title: "Google Drive Backup".to_string(),
                                    body: summary,
                                });
                            }
                            glib::ControlFlow::Break
                        }
                        Ok(cloud::SyncEvent::Started(_)) => glib::ControlFlow::Continue,
                        Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
                    });
                }
                glib::ControlFlow::Continue
            });
        }

        if want_radial {
            if let Some(bar) = bar_cmd.borrow().as_ref() {
                bar.toggle_radial();
            }
        } else if want_ocr {
            if let Some(bar) = bar_cmd.borrow().as_ref() {
                bar.close_radial();
            }
            if let Some(d) = draw_cmd.borrow().as_ref() {
                d.close();
            }
            if let Some(k) = capture_cmd.borrow().as_ref() {
                k.open_for_ocr();
            }
        } else if want_draw {
            if let Some(bar) = bar_cmd.borrow().as_ref() {
                bar.close_radial();
            }
            if let Some(k) = capture_cmd.borrow().as_ref() {
                k.close();
            }
            if let Some(d) = draw_cmd.borrow().as_ref() {
                d.toggle();
            }
        } else if want_wallpaper {
            if let Some(launcher) = launcher_cmd.borrow().as_ref() {
                launcher.close();
            }
            if let Some(cc) = control_cmd.borrow().as_ref() {
                cc.close();
            }
            if let Some(cap) = capture_cmd.borrow().as_ref() {
                cap.close();
            }
            if let Some(sw) = settings_cmd.borrow().as_ref() {
                sw.close();
            }
            if let Some(picker) = wall_cmd.borrow().as_ref() {
                picker.toggle();
            }
        } else if want_launcher {
            if let Some(picker) = wall_cmd.borrow().as_ref() {
                picker.close();
            }
            if let Some(cc) = control_cmd.borrow().as_ref() {
                cc.close();
            }
            if let Some(cap) = capture_cmd.borrow().as_ref() {
                cap.close();
            }
            if let Some(sw) = settings_cmd.borrow().as_ref() {
                sw.close();
            }
            if let Some(launcher) = launcher_cmd.borrow().as_ref() {
                launcher.toggle();
            }
        } else if want_control {
            if let Some(picker) = wall_cmd.borrow().as_ref() {
                picker.close();
            }
            if let Some(launcher) = launcher_cmd.borrow().as_ref() {
                launcher.close();
            }
            if let Some(cap) = capture_cmd.borrow().as_ref() {
                cap.close();
            }
            if let Some(sw) = settings_cmd.borrow().as_ref() {
                sw.close();
            }
            if let Some(cc) = control_cmd.borrow().as_ref() {
                cc.toggle();
            }
        } else if want_capture {
            if let Some(picker) = wall_cmd.borrow().as_ref() {
                picker.close();
            }
            if let Some(launcher) = launcher_cmd.borrow().as_ref() {
                launcher.close();
            }
            if let Some(cc) = control_cmd.borrow().as_ref() {
                cc.close();
            }
            if let Some(sw) = settings_cmd.borrow().as_ref() {
                sw.close();
            }
            if let Some(cap) = capture_cmd.borrow().as_ref() {
                cap.toggle();
            }
        } else if want_nightlight {
            if let Some(st) = shared_settings_cmd.borrow().as_ref() {
                let snap = {
                    let mut s = st.borrow_mut();
                    s.night_light_enabled = !s.night_light_enabled;
                    if s.night_light_enabled {
                        s.reading_mode_enabled = false;
                    }
                    s.save();
                    s.clone()
                };
                screen_filter::apply_settings(&snap);
                if let Some(cc) = control_cmd.borrow().as_ref() {
                    cc.apply_settings(&snap);
                }
                if let Some(osd) = osd_cmd.borrow().as_ref() {
                    let body = if snap.night_light_enabled {
                        format!("Aktif • {}K", snap.night_light_temp)
                    } else {
                        "Nonaktif".to_string()
                    };
                    osd.show(OsdEvent::Notification {
                        title: "Night Light".to_string(),
                        body,
                    });
                }
            }
        } else if want_reading {
            if let Some(st) = shared_settings_cmd.borrow().as_ref() {
                let snap = {
                    let mut s = st.borrow_mut();
                    s.reading_mode_enabled = !s.reading_mode_enabled;
                    s.save();
                    s.clone()
                };
                screen_filter::apply_settings(&snap);
                if let Some(cc) = control_cmd.borrow().as_ref() {
                    cc.apply_settings(&snap);
                }
                if let Some(osd) = osd_cmd.borrow().as_ref() {
                    let body = if snap.reading_mode_enabled {
                        format!("Aktif • {}", snap.reading_mode_preset.label())
                    } else {
                        "Nonaktif".to_string()
                    };
                    osd.show(OsdEvent::Notification {
                        title: "Mode Baca".to_string(),
                        body,
                    });
                }
            }
        } else if let Some(preset_str) = anim_preset_arg {
            let next_preset = match preset_str.to_ascii_lowercase().as_str() {
                "lengkap" | "full" => Some(settings::AnimationPreset::Lengkap),
                "ringan" | "light" => Some(settings::AnimationPreset::Ringan),
                "mati" | "off" | "none" => Some(settings::AnimationPreset::Mati),
                _ => None,
            };
            if let (Some(preset), Some(st)) = (next_preset, shared_settings_cmd.borrow().as_ref()) {
                let snap = {
                    let mut s = st.borrow_mut();
                    s.anim_preset = preset;
                    s.animations = preset != settings::AnimationPreset::Mati;
                    s.sanitize();
                    s.save();
                    s.clone()
                };
                motion::apply_settings(
                    snap.anim_preset,
                    snap.anim_slowdown,
                    snap.iris_origin,
                    snap.anim_speed,
                );
                let reduced = motion::reduced_motion();
                if let Some(bar) = bar_cmd.borrow().as_ref() {
                    bar.set_reduced_motion(reduced);
                }
                if let Some(l) = launcher_cmd.borrow().as_ref() {
                    l.set_reduced_motion(reduced);
                }
                if let Some(w) = wall_cmd.borrow().as_ref() {
                    w.set_reduced_motion(reduced);
                }
                if let Some(c) = control_cmd.borrow().as_ref() {
                    c.set_reduced_motion(reduced);
                }
                if let Some(sw) = settings_cmd.borrow().as_ref() {
                    sw.set_reduced_motion(reduced);
                }
                if let Some(gm) = gamemode_cmd.borrow().as_ref() {
                    gm.set_user_animations(!reduced);
                }
                if let Some(osd) = osd_cmd.borrow().as_ref() {
                    osd.set_reduced_motion(reduced);
                    osd.show(OsdEvent::Notification {
                        title: "Preset Animasi".to_string(),
                        body: format!("{} • Slowdown {:.2}x", snap.anim_preset.label(), snap.anim_slowdown),
                    });
                }
            }
        } else if want_settings {
            if let Some(picker) = wall_cmd.borrow().as_ref() {
                picker.close();
            }
            if let Some(launcher) = launcher_cmd.borrow().as_ref() {
                launcher.close();
            }
            if let Some(cc) = control_cmd.borrow().as_ref() {
                cc.close();
            }
            if let Some(cap) = capture_cmd.borrow().as_ref() {
                cap.close();
            }
            if let Some(sw) = settings_cmd.borrow().as_ref() {
                if let Some(ref tab) = settings_tab_arg {
                    sw.open(Some(tab.as_str()));
                } else {
                    sw.toggle();
                }
            }
        } else if want_lock {
            if let Some(picker) = wall_cmd.borrow().as_ref() {
                picker.close();
            }
            if let Some(launcher) = launcher_cmd.borrow().as_ref() {
                launcher.close();
            }
            if let Some(cc) = control_cmd.borrow().as_ref() {
                cc.close();
            }
            if let Some(cap) = capture_cmd.borrow().as_ref() {
                cap.close();
            }
            if let Some(sw) = settings_cmd.borrow().as_ref() {
                sw.close();
            }
            if lock_cmd.borrow().is_none() {
                let ss = shared_settings_cmd
                    .borrow()
                    .clone()
                    .unwrap_or_else(|| Rc::new(RefCell::new(Settings::load())));
                let lk = Lockscreen::new(app, ss);
                *lock_cmd.borrow_mut() = Some(lk);
            }
            if let Some(lk) = lock_cmd.borrow().as_ref() {
                lk.lock();
            }
        } else if want_music {
            if let Some(picker) = wall_cmd.borrow().as_ref() {
                picker.close();
            }
            if let Some(launcher) = launcher_cmd.borrow().as_ref() {
                launcher.close();
            }
            if let Some(cc) = control_cmd.borrow().as_ref() {
                cc.close();
            }
            if let Some(cap) = capture_cmd.borrow().as_ref() {
                cap.close();
            }
            if let Some(sw) = settings_cmd.borrow().as_ref() {
                sw.close();
            }
            if let Some(bar) = bar_cmd.borrow().as_ref() {
                bar.toggle_music();
            }
        } else if want_profile {
            if let Some(picker) = wall_cmd.borrow().as_ref() {
                picker.close();
            }
            if let Some(launcher) = launcher_cmd.borrow().as_ref() {
                launcher.close();
            }
            if let Some(cap) = capture_cmd.borrow().as_ref() {
                cap.close();
            }
            if let Some(sw) = settings_cmd.borrow().as_ref() {
                sw.close();
            }
            if let Some(bar) = bar_cmd.borrow().as_ref() {
                bar.toggle_profile();
            }
        } else if want_battery {
            if let Some(picker) = wall_cmd.borrow().as_ref() {
                picker.close();
            }
            if let Some(launcher) = launcher_cmd.borrow().as_ref() {
                launcher.close();
            }
            if let Some(cap) = capture_cmd.borrow().as_ref() {
                cap.close();
            }
            if let Some(sw) = settings_cmd.borrow().as_ref() {
                sw.close();
            }
            if let Some(bar) = bar_cmd.borrow().as_ref() {
                bar.toggle_battery();
            }
        } else if want_wifi {
            if let Some(picker) = wall_cmd.borrow().as_ref() {
                picker.close();
            }
            if let Some(launcher) = launcher_cmd.borrow().as_ref() {
                launcher.close();
            }
            if let Some(cap) = capture_cmd.borrow().as_ref() {
                cap.close();
            }
            if let Some(sw) = settings_cmd.borrow().as_ref() {
                sw.close();
            }
            if let Some(bar) = bar_cmd.borrow().as_ref() {
                bar.toggle_wifi();
            }
        } else if want_audio {
            if let Some(bar) = bar_cmd.borrow().as_ref() {
                bar.toggle_audio();
            }
        } else if want_calendar {
            if let Some(bar) = bar_cmd.borrow().as_ref() {
                bar.toggle_calendar();
            }
        } else if want_island {
            crate::island::window::toggle_expanded();
        } else if want_zotero {
            if let Some(bar) = bar_cmd.borrow().as_ref() {
                bar.toggle_zotero();
            }
        } else if want_overview {
            if let Some(picker) = wall_cmd.borrow().as_ref() {
                picker.close();
            }
            if let Some(launcher) = launcher_cmd.borrow().as_ref() {
                launcher.close();
            }
            if let Some(cc) = control_cmd.borrow().as_ref() {
                cc.close();
            }
            if let Some(cap) = capture_cmd.borrow().as_ref() {
                cap.close();
            }
            if let Some(sw) = settings_cmd.borrow().as_ref() {
                sw.close();
            }
            if let Some(ws) = ws_strip_cmd.borrow().as_ref() {
                ws.close();
            }
            let custom_on = shared_settings_cmd
                .borrow()
                .as_ref()
                .map(|s| s.borrow().overview_custom)
                .unwrap_or(true);
            if custom_on {
                if let Some(ov) = overview_cmd.borrow().as_ref() {
                    ov.toggle();
                }
            } else {
                // Overview custom mati: jatuhkan ke overview bawaan Umbriel.
                let _ = std::process::Command::new("umbriel")
                    .args(["msg", "overview-toggle"])
                    .spawn();
            }
        } else if want_ws_strip {
            if let Some(picker) = wall_cmd.borrow().as_ref() {
                picker.close();
            }
            if let Some(launcher) = launcher_cmd.borrow().as_ref() {
                launcher.close();
            }
            if let Some(cc) = control_cmd.borrow().as_ref() {
                cc.close();
            }
            if let Some(cap) = capture_cmd.borrow().as_ref() {
                cap.close();
            }
            if let Some(sw) = settings_cmd.borrow().as_ref() {
                sw.close();
            }
            if let Some(ov) = overview_cmd.borrow().as_ref() {
                ov.close();
            }
            if let Some(ws) = ws_strip_cmd.borrow().as_ref() {
                ws.toggle();
            }
        } else if want_clipboard {
            if let Some(cs) = cheatsheet_cmd.borrow().as_ref() {
                cs.close();
            }
            if let Some(cp) = clipboard_cmd.borrow().as_ref() {
                cp.toggle();
            }
        } else if want_cheatsheet {
            if let Some(cp) = clipboard_cmd.borrow().as_ref() {
                cp.close();
            }
            if let Some(cs) = cheatsheet_cmd.borrow().as_ref() {
                cs.toggle();
            }
        } else if want_gamemode {
            if let Some(gm) = gamemode_cmd.borrow().as_ref() {
                let on = gm.toggle_manual();
                if let Some(osd) = osd_cmd.borrow().as_ref() {
                    osd.show(OsdEvent::Notification {
                        title: "Game Mode".to_string(),
                        body: if on {
                            "Aktif — animasi & live wallpaper dijeda".to_string()
                        } else {
                            "Nonaktif — animasi & live wallpaper kembali normal".to_string()
                        },
                    });
                }
            }
        } else if want_widgets {
            if let Some(picker) = wall_cmd.borrow().as_ref() {
                picker.close();
            }
            if let Some(launcher) = launcher_cmd.borrow().as_ref() {
                launcher.close();
            }
            if let Some(cc) = control_cmd.borrow().as_ref() {
                cc.close();
            }
            if let Some(cap) = capture_cmd.borrow().as_ref() {
                cap.close();
            }
            if let Some(sw) = settings_cmd.borrow().as_ref() {
                sw.close();
            }
            if let Some(ov) = overview_cmd.borrow().as_ref() {
                ov.close();
            }
            if let Some(ws) = ws_strip_cmd.borrow().as_ref() {
                ws.close();
            }
            if let Some(cp) = clipboard_cmd.borrow().as_ref() {
                cp.close();
            }
            if let Some(cs) = cheatsheet_cmd.borrow().as_ref() {
                cs.close();
            }
            if let Some(dw) = widgets_cmd.borrow().as_ref() {
                if args.iter().any(|s| s == "reset") {
                    dw.reset_default();
                } else if args.iter().any(|s| s == "preset") {
                    dw.apply_dashboard_preset();
                } else if args.iter().any(|s| s == "on") {
                    dw.set_enabled(true);
                } else if args.iter().any(|s| s == "off") {
                    dw.set_enabled(false);
                } else if args.iter().any(|s| s == "toggle-visible") {
                    dw.set_enabled(!dw.is_enabled());
                } else {
                    dw.toggle_edit_mode();
                }
            }
        } else if want_cloud {
            let cfg = cloud::load_config();
            let rx = cloud::spawn_sync(cfg);
            let osd_ref = osd_cmd.clone();
            glib::timeout_add_local(Duration::from_millis(120), move || match rx.try_recv() {
                Ok(cloud::SyncEvent::Finished { summary, .. }) => {
                    if let Some(osd) = osd_ref.borrow().as_ref() {
                        osd.show(OsdEvent::Notification {
                            title: "Google Drive Backup".to_string(),
                            body: summary,
                        });
                    }
                    glib::ControlFlow::Break
                }
                Ok(cloud::SyncEvent::Started(_)) => glib::ControlFlow::Continue,
                Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
            });
        } else if let Some(osd_ev) = osd::handle_cli_args(&args) {
            if let Some(osd) = osd_cmd.borrow().as_ref() {
                osd.show(osd_ev);
            }
        }

        glib::ExitCode::SUCCESS.into()
    });

    app.run();
}

fn describe_settings_diff(prev: &Settings, next: &Settings) -> Option<(&'static str, String)> {
    let on_off = |b: bool| if b { "Aktif" } else { "Nonaktif" };

    if prev.theme != next.theme {
        return Some(("Tema Diterapkan", format!("Palet warna: {}", next.theme.label())));
    }
    if prev.icon_mode != next.icon_mode {
        return Some(("Ikon Diterapkan", format!("Gaya ikon: {}", next.icon_mode.label())));
    }
    if prev.wifi_card_bg != next.wifi_card_bg {
        let msg = if next.wifi_card_bg.is_some() {
            "Gambar background kartu Wi-Fi diperbarui"
        } else {
            "Background kartu Wi-Fi dikembalikan ke default"
        };
        return Some(("Kartu Wi-Fi Diterapkan", msg.to_string()));
    }
    if prev.media_art_style != next.media_art_style {
        return Some((
            "Album Art Diterapkan",
            format!("Gaya: {}", next.media_art_style.label()),
        ));
    }
    if prev.profile_avatar != next.profile_avatar {
        return Some((
            "Profil Diterapkan",
            if next.profile_avatar.is_some() {
                "Foto profil berhasil diperbarui".to_string()
            } else {
                "Foto profil dihapus".to_string()
            },
        ));
    }
    if prev.profile_name != next.profile_name {
        return Some(("Profil Diterapkan", format!("Nama: {}", next.display_name())));
    }
    if prev.bar_style != next.bar_style {
        return Some(("Status Bar Diterapkan", format!("Gaya: {}", next.bar_style.label())));
    }
    if prev.bar_position != next.bar_position {
        return Some(("Status Bar Diterapkan", format!("Posisi: {}", next.bar_position.label())));
    }
    if prev.bar_compact != next.bar_compact {
        return Some(("Status Bar Diterapkan", format!("Mode kompak: {}", on_off(next.bar_compact))));
    }
    if prev.bar_auto_hide != next.bar_auto_hide {
        return Some(("Status Bar Diterapkan", format!("Auto-hide: {}", on_off(next.bar_auto_hide))));
    }
    if prev.bar_reserve_space != next.bar_reserve_space {
        return Some(("Status Bar Diterapkan", format!("Reserve space: {}", on_off(next.bar_reserve_space))));
    }
    if prev.bar_show_layout != next.bar_show_layout {
        return Some(("Status Bar Diterapkan", format!("Tombol layout: {}", on_off(next.bar_show_layout))));
    }
    if prev.bar_show_capture != next.bar_show_capture {
        return Some(("Status Bar Diterapkan", format!("Tombol capture: {}", on_off(next.bar_show_capture))));
    }
    if prev.clock_24h != next.clock_24h {
        return Some(("Jam Diterapkan", format!("Format: {}", if next.clock_24h { "24 Jam" } else { "12 Jam" })));
    }
    if prev.clock_show_seconds != next.clock_show_seconds {
        return Some(("Jam Diterapkan", format!("Detik: {}", on_off(next.clock_show_seconds))));
    }
    if prev.clock_show_date != next.clock_show_date {
        return Some(("Jam Diterapkan", format!("Tanggal: {}", on_off(next.clock_show_date))));
    }
    if prev.dock_auto_hide != next.dock_auto_hide {
        return Some(("Dock Diterapkan", format!("Auto-hide: {}", on_off(next.dock_auto_hide))));
    }
    if prev.dock_visible != next.dock_visible {
        return Some(("Dock Diterapkan", format!("Visibilitas: {}", on_off(next.dock_visible))));
    }
    if prev.dock_show_running != next.dock_show_running {
        return Some(("Dock Diterapkan", format!("App berjalan: {}", on_off(next.dock_show_running))));
    }
    if prev.dock_icon_size != next.dock_icon_size {
        return Some(("Dock Diterapkan", format!("Ukuran ikon: {} px", next.dock_icon_size)));
    }
    if prev.launcher_style != next.launcher_style {
        return Some((
            "Gaya Launcher Diterapkan",
            format!("{} — {}", next.launcher_style.badge(), next.launcher_style.label()),
        ));
    }
    if prev.launcher_cols != next.launcher_cols {
        return Some(("Launcher Diterapkan", format!("Kolom grid: {}", next.launcher_cols)));
    }
    if prev.launcher_blur_backdrop != next.launcher_blur_backdrop {
        return Some(("Launcher Diterapkan", format!("Blur latar: {}", on_off(next.launcher_blur_backdrop))));
    }
    if prev.launcher_close_on_launch != next.launcher_close_on_launch {
        return Some(("Launcher Diterapkan", format!("Tutup saat launch: {}", on_off(next.launcher_close_on_launch))));
    }
    if prev.kitty_sync_theme != next.kitty_sync_theme {
        return Some(("Kitty Diterapkan", format!("Sinkron tema: {}", on_off(next.kitty_sync_theme))));
    }
    if prev.kitty_font_family != next.kitty_font_family {
        return Some(("Kitty Diterapkan", format!("Font: {}", next.kitty_font_family)));
    }
    if (prev.kitty_font_size - next.kitty_font_size).abs() > 0.01 {
        return Some(("Kitty Diterapkan", format!("Ukuran font: {:.1} pt", next.kitty_font_size)));
    }
    if (prev.kitty_opacity - next.kitty_opacity).abs() > 0.005 {
        return Some(("Kitty Diterapkan", format!("Transparansi: {}%", (next.kitty_opacity * 100.0).round() as i32)));
    }
    if prev.kitty_padding != next.kitty_padding {
        return Some(("Kitty Diterapkan", format!("Padding: {} px", next.kitty_padding)));
    }
    if prev.kitty_cursor_shape != next.kitty_cursor_shape {
        return Some(("Kitty Diterapkan", format!("Kursor: {}", next.kitty_cursor_shape)));
    }
    if prev.fastfetch_enabled != next.fastfetch_enabled {
        return Some(("Fastfetch Diterapkan", format!("Kelola config: {}", on_off(next.fastfetch_enabled))));
    }
    if prev.fastfetch_style != next.fastfetch_style {
        return Some(("Fastfetch Diterapkan", format!("Gaya: {}", next.fastfetch_style)));
    }
    if prev.fastfetch_show_logo != next.fastfetch_show_logo {
        return Some(("Fastfetch Diterapkan", format!("Logo ASCII: {}", on_off(next.fastfetch_show_logo))));
    }
    if prev.anim_preset != next.anim_preset {
        return Some((
            "Preset Animasi",
            format!("Mode: {}", next.anim_preset.label()),
        ));
    }
    if (prev.anim_slowdown - next.anim_slowdown).abs() > 0.01 {
        return Some((
            "Slowdown Animasi",
            format!("Perlambatan global: {:.2}x", next.anim_slowdown),
        ));
    }
    if prev.iris_origin != next.iris_origin {
        return Some((
            "Iris Reveal",
            format!("Titik asal: {}", next.iris_origin.label()),
        ));
    }
    if prev.animations != next.animations {
        return Some(("Animasi Diterapkan", format!("Animasi UI: {}", on_off(next.animations))));
    }
    if (prev.anim_speed - next.anim_speed).abs() > 0.01 {
        return Some(("Animasi Diterapkan", format!("Kecepatan: {:.2}x", next.anim_speed)));
    }
    if prev.capture_auto_copy != next.capture_auto_copy
        || prev.capture_show_review != next.capture_show_review
        || prev.capture_default_audio_internal != next.capture_default_audio_internal
        || prev.capture_default_audio_mic != next.capture_default_audio_mic
        || prev.capture_screenshots_dir != next.capture_screenshots_dir
        || prev.capture_recordings_dir != next.capture_recordings_dir
    {
        return Some(("Capture Diterapkan", "Pengaturan screenshot & rekam diperbarui".to_string()));
    }
    if prev.wallpaper != next.wallpaper {
        return Some(("Wallpaper Diterapkan", "Wallpaper baru langsung aktif".to_string()));
    }
    if prev.wallpaper_dir != next.wallpaper_dir {
        return Some(("Folder Wallpaper", "Folder koleksi wallpaper diperbarui".to_string()));
    }
    if prev.wallpaper_layout != next.wallpaper_layout {
        return Some(("Layout Wallpaper", format!("Layout: {}", next.wallpaper_layout.label())));
    }
    if prev.keep_awake_on_charging != next.keep_awake_on_charging {
        return Some((
            "Manajemen Layar",
            format!(
                "Tetap menyala saat mengisi daya: {}",
                on_off(next.keep_awake_on_charging)
            ),
        ));
    }
    if prev.screen_dim_battery_secs != next.screen_dim_battery_secs {
        return Some((
            "Redup Layar (Baterai)",
            format!("Timeout: {}", idle::format_timeout_label(next.screen_dim_battery_secs)),
        ));
    }
    if prev.screen_sleep_battery_secs != next.screen_sleep_battery_secs {
        return Some((
            "Sleep (Baterai)",
            format!("Timeout: {}", idle::format_timeout_label(next.screen_sleep_battery_secs)),
        ));
    }
    if prev.screen_dim_charging_secs != next.screen_dim_charging_secs {
        return Some((
            "Redup Layar (Charging)",
            format!("Timeout: {}", idle::format_timeout_label(next.screen_dim_charging_secs)),
        ));
    }
    if prev.screen_sleep_charging_secs != next.screen_sleep_charging_secs {
        return Some((
            "Sleep (Charging)",
            format!("Timeout: {}", idle::format_timeout_label(next.screen_sleep_charging_secs)),
        ));
    }
    if prev.screen_dim_percent != next.screen_dim_percent {
        return Some((
            "Kecerahan Redup",
            format!("Target redup layar: {}%", next.screen_dim_percent),
        ));
    }
    if prev.night_light_enabled != next.night_light_enabled {
        return Some((
            "Night Light",
            if next.night_light_enabled {
                format!("Aktif • {}K", next.night_light_temp)
            } else {
                "Nonaktif".to_string()
            },
        ));
    }
    if prev.night_light_temp != next.night_light_temp {
        return Some((
            "Suhu Night Light",
            format!("Suhu warna: {}K", next.night_light_temp),
        ));
    }
    if prev.night_light_schedule != next.night_light_schedule
        || prev.night_light_start_hour != next.night_light_start_hour
        || prev.night_light_end_hour != next.night_light_end_hour
    {
        return Some((
            "Jadwal Night Light",
            if next.night_light_schedule {
                format!(
                    "Aktif {:02}:00–{:02}:00",
                    next.night_light_start_hour, next.night_light_end_hour
                )
            } else {
                "Jadwal otomatis dimatikan".to_string()
            },
        ));
    }
    if prev.reading_mode_enabled != next.reading_mode_enabled {
        return Some((
            "Mode Baca",
            if next.reading_mode_enabled {
                format!("Aktif • {}", next.reading_mode_preset.label())
            } else {
                "Nonaktif".to_string()
            },
        ));
    }
    if prev.reading_mode_preset != next.reading_mode_preset {
        return Some((
            "Profil Mode Baca",
            format!("Profil: {}", next.reading_mode_preset.label()),
        ));
    }
    if prev != next {
        return Some(("Pengaturan Diterapkan", "Perubahan disimpan & langsung aktif".to_string()));
    }
    None
}
