use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::{mpsc, OnceLock};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceLayout {
    Floating,
    Drift,
    Tiling,
}

impl WorkspaceLayout {
    pub fn from_umbriel(name: Option<&str>) -> Self {
        match name {
            Some("stacking") => Self::Floating,
            Some("dwindle" | "master") => Self::Tiling,
            _ => Self::Drift,
        }
    }

    pub fn as_umbriel(self) -> &'static str {
        match self {
            Self::Floating => "stacking",
            Self::Drift => "scrolling",
            Self::Tiling => "dwindle",
        }
    }

    /// Siklus 1-klik: Drift -> Tile -> Float -> Drift
    pub fn next(self) -> Self {
        match self {
            Self::Drift => Self::Tiling,
            Self::Tiling => Self::Floating,
            Self::Floating => Self::Drift,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Workspace {
    pub id: i32,
    pub output: Option<String>,
    pub name: Option<String>,
    pub focused: bool,
    pub occupied: bool,
    pub urgent: bool,
    pub layout: WorkspaceLayout,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub id: String,
    pub app_id: String,
    pub title: String,
    pub pid: u32,
    pub active: bool,
    pub minimized: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    pub floating: bool,
    pub title_bar: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub visible: bool,
    pub urgent: bool,
    pub workspace: Option<String>,
}

#[derive(Debug, Clone)]
pub enum IpcEvent {
    Workspaces(Vec<Workspace>),
    Windows(Vec<WindowInfo>),
}

/// Menentukan lokasi socket IPC Umbriel
fn socket_path() -> Option<String> {
    if let Ok(s) = std::env::var("UMBRIEL_SOCKET") {
        if !s.is_empty() {
            return Some(s);
        }
    }
    let rt = std::env::var("XDG_RUNTIME_DIR").ok()?;
    let wd = std::env::var("WAYLAND_DISPLAY")
        .ok()
        .filter(|s| !s.is_empty())?;
    let name = wd.rsplit('/').next().unwrap_or(&wd);
    let axis = format!("{rt}/bedrock-{name}.sock");
    if std::path::Path::new(&axis).exists() {
        return Some(axis);
    }
    Some(format!("{rt}/umbriel-{name}.sock"))
}

/// Satu thread penulis khusus untuk mengirim action tanpa spawn thread tiap klik
fn action_sender() -> &'static mpsc::Sender<Value> {
    static TX: OnceLock<mpsc::Sender<Value>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Value>();
        thread::spawn(move || {
            for req in rx {
                let Some(path) = socket_path() else { continue };
                if let Ok(mut s) = UnixStream::connect(path) {
                    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                    let _ = s.write_all(format!("{req}\n").as_bytes());
                }
            }
        });
        tx
    })
}

/// Satu thread terpusat untuk memantau Workspaces & Windows langsung via Unix Socket
pub fn spawn_ipc_listener() -> mpsc::Receiver<IpcEvent> {
    let (tx, rx) = mpsc::channel::<IpcEvent>();

    thread::spawn(move || {
        // Backend Hyprland: polling hyprctl bila sesi Hyprland terdeteksi,
        // agar DawnShell stabil di WM mana pun tanpa bergantung Umbriel.
        if std::env::var_os("NIRI_SOCKET").is_some() {
            let mut last_ws: Vec<Workspace> = Vec::new();
            let mut last_wins: Vec<WindowInfo> = Vec::new();
            loop {
                if let Some((ws, wins)) = niri_snapshot() {
                    if ws != last_ws {
                        last_ws = ws.clone();
                        let _ = tx.send(IpcEvent::Workspaces(ws));
                    }
                    if wins != last_wins {
                        last_wins = wins.clone();
                        let _ = tx.send(IpcEvent::Windows(wins));
                    }
                }
                thread::sleep(Duration::from_millis(700));
            }
        }
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            let mut last_ws: Vec<Workspace> = Vec::new();
            let mut last_wins: Vec<WindowInfo> = Vec::new();
            loop {
                if let Some((ws, wins)) = hyprland_snapshot() {
                    if ws != last_ws {
                        last_ws = ws.clone();
                        let _ = tx.send(IpcEvent::Workspaces(ws));
                    }
                    if wins != last_wins {
                        last_wins = wins.clone();
                        let _ = tx.send(IpcEvent::Windows(wins));
                    }
                }
                thread::sleep(Duration::from_millis(700));
            }
        }
        let mut last_ws: Vec<Workspace> = Vec::new();
        let mut last_wins: Vec<WindowInfo> = Vec::new();
        let mut backoff_ms: u64 = 500;

        loop {
            if let Some(mut s) = socket_path().and_then(|p| UnixStream::connect(p).ok()) {
                let req = json!({
                    "cmd": "subscribe",
                    "events": ["workspaces", "windows"]
                });

                if s.write_all(format!("{req}\n").as_bytes()).is_ok() {
                    backoff_ms = 500;
                    let mut raw_workspaces = Value::Null;
                    let mut raw_windows = Value::Null;

                    for line in BufReader::new(s).lines().map_while(Result::ok) {
                        let Ok(v) = serde_json::from_str::<Value>(&line) else {
                            continue;
                        };
                        match v["event"].as_str() {
                            Some("workspaces") => raw_workspaces = v["data"].clone(),
                            Some("windows") => raw_windows = v["data"].clone(),
                            _ => continue,
                        }

                        if !raw_workspaces.is_null() {
                            let ws_list = parse_workspaces(&raw_workspaces, &raw_windows);
                            if ws_list != last_ws {
                                last_ws = ws_list.clone();
                                if tx.send(IpcEvent::Workspaces(ws_list)).is_err() {
                                    return;
                                }
                            }
                        }

                        if !raw_windows.is_null() {
                            let wins = parse_windows(&raw_windows, &raw_workspaces);
                            if wins != last_wins {
                                last_wins = wins.clone();
                                if tx.send(IpcEvent::Windows(wins)).is_err() {
                                    return;
                                }
                            }
                        }
                    }
                }
            }

            // Reset cache saat koneksi terputus agar snapshot pasca-restart selalu segar
            last_ws.clear();
            last_wins.clear();
            thread::sleep(Duration::from_millis(backoff_ms));
            backoff_ms = (backoff_ms * 2).min(2000);
        }
    });

    rx
}

fn is_hyprland() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
}

fn hypr_dispatch(expr: &str) {
    let expr = expr.to_string();
    thread::spawn(move || {
        let _ = std::process::Command::new("hyprctl")
            .args(["dispatch", &expr])
            .output();
    });
}

#[allow(dead_code)]
fn hypr_keyword(key: &str, value: &str) {
    let (key, value) = (key.to_string(), value.to_string());
    thread::spawn(move || {
        let _ = std::process::Command::new("hyprctl")
            .args(["keyword", &key, &value])
            .output();
    });
}

/// Terapkan mode layout widget ke Hyprland:
/// Drift = layout scrolling, Tile = dwindle (semua window tiling),
/// Float = semua window workspace aktif menjadi floating.
fn hypr_set_layout(layout: WorkspaceLayout) {
    thread::spawn(move || {
        let run = |args: &[&str]| {
            let _ = std::process::Command::new("hyprctl").args(args).output();
        };
        match layout {
            WorkspaceLayout::Drift => {
                run(&["eval", "hl.config({ general = { layout = \"master\" } })"]);
            }
            WorkspaceLayout::Tiling => {
                run(&["eval", "hl.config({ general = { layout = \"dwindle\" } })"]);
                if let Some(clients) = hyprctl_json("clients") {
                    if let Some(arr) = clients.as_array() {
                        for c in arr {
                            if c["floating"].as_bool() == Some(true) {
                                if let Some(addr) = c["address"].as_str() {
                                    run(&["dispatch", &format!(
                                        "hl.dsp.window.float({{ action = \"off\", window = \"address:{addr}\" }})"
                                    )]);
                                }
                            }
                        }
                    }
                }
            }
            WorkspaceLayout::Floating => {
                if let Some(clients) = hyprctl_json("clients") {
                    let active_ws = hyprctl_json("activeworkspace").and_then(|w| w["id"].as_i64());
                    if let Some(arr) = clients.as_array() {
                        for c in arr {
                            let same_ws = c["workspace"]["id"].as_i64() == active_ws;
                            if same_ws && c["floating"].as_bool() != Some(true) {
                                if let Some(addr) = c["address"].as_str() {
                                    run(&["dispatch", &format!(
                                        "hl.dsp.window.float({{ action = \"on\", window = \"address:{addr}\" }})"
                                    )]);
                                }
                            }
                        }
                    }
                }
            }
        }
    });
}

/// Mengirim perintah pindah workspace langsung ke socket Umbriel (mendukung multi-monitor)
pub fn switch_workspace(id: i32, output: Option<String>) {
    if std::env::var_os("NIRI_SOCKET").is_some() {
        let _ = std::process::Command::new("niri")
            .args(["msg", "action", "focus-workspace", &id.to_string()])
            .spawn();
        return;
    }
    if is_hyprland() {
        hypr_dispatch(&format!("hl.dsp.focus({{ workspace = {id} }})"));
        return;
    }
    let mut req = json!({
        "cmd": "action",
        "action": "workspace-switch",
        "workspace": id
    });
    if let (Some(obj), Some(out)) = (req.as_object_mut(), output) {
        if !out.is_empty() {
            obj.insert("output".to_string(), Value::String(out));
        }
    }
    let _ = action_sender().send(req);
}

/// Pindah ke workspace berikutnya atau sebelumnya (mis. via scroll roda mouse di kapsul workspace)
pub fn cycle_workspace(next: bool) {
    if std::env::var_os("NIRI_SOCKET").is_some() {
        let _ = std::process::Command::new("niri")
            .args([
                "msg",
                "action",
                if next {
                    "focus-workspace-down"
                } else {
                    "focus-workspace-up"
                },
            ])
            .spawn();
        return;
    }
    if is_hyprland() {
        let dir = if next { "+1" } else { "-1" };
        hypr_dispatch(&format!("workspace e{dir}"));
        return;
    }
    let req = json!({
        "cmd": "action",
        "action": if next { "workspace-next" } else { "workspace-previous" }
    });
    let _ = action_sender().send(req);
}

/// Mengubah mode layout workspace aktif (`Floating`/`stacking`, `Drift`/`scrolling`, `Tiling`/`dwindle`)
pub fn set_workspace_layout(layout: WorkspaceLayout) {
    if is_hyprland() {
        hypr_set_layout(layout);
        return;
    }
    let req = json!({
        "cmd": "action",
        "action": "workspace-set-layout",
        "layout": layout.as_umbriel()
    });
    let _ = action_sender().send(req);
}

/// Fokuskan window (sekaligus mengembalikan dari kondisi minimized jika sedang di-minimize)
pub fn focus_window(id: &str) {
    if is_hyprland() {
        hypr_dispatch(&format!("hl.dsp.focus({{ window = \"address:{id}\" }})"));
        return;
    }
    let req = json!({
        "cmd": "action",
        "action": "window-focus",
        "window": id
    });
    let _ = action_sender().send(req);
}

/// Minimize window tertentu
pub fn minimize_window(id: &str) {
    let req = json!({
        "cmd": "action",
        "action": "window-minimize",
        "window": id
    });
    let _ = action_sender().send(req);
}

/// Tutup window secara normal lewat Umbriel (`window-close`)
pub fn close_window(id: &str) {
    if is_hyprland() {
        hypr_dispatch(&format!(
            "hl.dsp.window.close({{ window = \"address:{id}\" }})"
        ));
        return;
    }
    let req = json!({
        "cmd": "action",
        "action": "window-close",
        "window": id
    });
    let _ = action_sender().send(req);
}

/// Hentikan paksa aplikasi (`End Task`): kirim `window-kill` ke Umbriel + `SIGKILL` ke PID jika valid
pub fn kill_window(id: &str, pid: u32) {
    let req = json!({
        "cmd": "action",
        "action": "window-kill",
        "window": id
    });
    let _ = action_sender().send(req);

    if pid > 1 {
        thread::spawn(move || {
            let _ = std::process::Command::new("kill")
                .args(["-9", &pid.to_string()])
                .output();
        });
    }
}

/// Buka/tutup mode Overview Umbriel
pub fn toggle_overview() {
    let req = json!({
        "cmd": "action",
        "action": "overview-toggle"
    });
    let _ = action_sender().send(req);
}

/// Geser window floating sebesar `(dx, dy)` piksel logis lewat IPC Umbriel.
pub fn move_window_by(id: &str, dx: i32, dy: i32) {
    let req = json!({
        "cmd": "action",
        "action": "window-move-by",
        "window": id,
        "dx": dx,
        "dy": dy
    });
    let _ = action_sender().send(req);
}

/// Hitung koreksi vertikal (`dy > 0`) jika window floating menembus ke belakang top bar
/// sehingga titlebar dan tombolnya tidak pernah terhalang bar.
pub fn floating_top_correction(win: &WindowInfo, bar_height: i32) -> i32 {
    if !win.floating || !win.visible || win.minimized || win.fullscreen || bar_height <= 0 {
        return 0;
    }
    // Tinggi titlebar Umbriel (30px) + border atas (2px) berada di atas koordinat `win.y`
    let frame_top = if win.title_bar { win.y - 32 } else { win.y };
    if frame_top < bar_height {
        bar_height - frame_top
    } else {
        0
    }
}

/// Dorong turun window floating yang menembus area reserve space bar.
pub fn clamp_floating_below_bar(windows: &[WindowInfo], bar_height: i32) {
    for w in windows {
        let dy = floating_top_correction(w, bar_height);
        if dy > 0 {
            move_window_by(&w.id, 0, dy);
        }
    }
}

fn items<'a>(data: &'a Value, key: &str) -> &'a [Value] {
    data[key]
        .as_array()
        .or_else(|| data.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn parse_workspaces(ws_data: &Value, win_data: &Value) -> Vec<Workspace> {
    let occupied_ws: HashSet<&str> = items(win_data, "windows")
        .iter()
        .filter(|w| w["minimized"].as_bool() != Some(true))
        .filter_map(|w| w["workspace"].as_str())
        .collect();

    let mut workspaces = Vec::new();
    for w in items(ws_data, "workspaces") {
        let Some(id_u64) = w["index"].as_u64() else {
            continue;
        };
        let id = id_u64 as i32;
        let output = w["output"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let focused = w["focused"].as_bool() == Some(true) || w["active"].as_bool() == Some(true);
        let urgent = w["urgent"].as_bool() == Some(true);
        let named = w["named"].as_bool() == Some(true);
        let name = if named {
            w["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        } else {
            Some(id.to_string())
        };
        let ws_key = w["id"].as_str();
        let occupied = ws_key.is_some_and(|k| occupied_ws.contains(k))
            || w["focused_window"]
                .as_str()
                .is_some_and(|fw| !fw.is_empty());
        let layout = WorkspaceLayout::from_umbriel(w["layout"].as_str());

        workspaces.push(Workspace {
            id,
            output,
            name,
            focused,
            occupied,
            urgent,
            layout,
        });
    }
    workspaces.sort_by(|a, b| a.output.cmp(&b.output).then(a.id.cmp(&b.id)));
    workspaces
}

fn parse_windows(win_data: &Value, ws_data: &Value) -> Vec<WindowInfo> {
    let wins = items(win_data, "windows");
    let any_active = wins
        .iter()
        .any(|w| w["minimized"].as_bool() != Some(true) && w["active"].as_bool() == Some(true));

    // Saat popup GTK memegang fokus keyboard, jaga status `active` tetap pada window
    // yang focused di workspace aktif (pola Monolith).
    let here_ws = items(ws_data, "workspaces")
        .iter()
        .find(|ws| ws["focused"].as_bool() == Some(true))
        .and_then(|ws| ws["id"].as_str());

    let mut out = Vec::new();
    for w in wins {
        let Some(id) = w["id"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        let minimized = w["minimized"].as_bool() == Some(true);
        let fullscreen = w["fullscreen"].as_bool() == Some(true);
        let maximized = w["maximized"].as_bool() == Some(true)
            || w["maximized_to_edges"].as_bool() == Some(true)
            || fullscreen;
        let floating = w["floating"].as_bool() == Some(true);
        let title_bar = w["title_bar"].as_bool() == Some(true);
        let x = w["x"].as_i64().unwrap_or(0) as i32;
        let y = w["y"].as_i64().unwrap_or(0) as i32;
        // Umbriel mengirim geometri sebagai `w`/`h`, bukan `width`/`height`.
        let width = w["width"].as_i64().or_else(|| w["w"].as_i64()).unwrap_or(0) as i32;
        let height = w["height"]
            .as_i64()
            .or_else(|| w["h"].as_i64())
            .unwrap_or(0) as i32;
        let visible = w["visible"].as_bool().unwrap_or(!minimized);
        let _ = any_active;
        let active = !minimized
            && visible
            && (w["active"].as_bool() == Some(true) || w["focused"].as_bool() == Some(true))
            && (here_ws.is_none() || w["workspace"].as_str() == here_ws);

        out.push(WindowInfo {
            id: id.to_string(),
            app_id: w["app_id"].as_str().unwrap_or("").trim().to_string(),
            title: w["title"].as_str().unwrap_or("").trim().to_string(),
            pid: w["pid"].as_u64().unwrap_or(0) as u32,
            active,
            minimized,
            maximized,
            fullscreen,
            floating,
            title_bar,
            x,
            y,
            width,
            height,
            visible,
            urgent: w["urgent"].as_bool() == Some(true),
            workspace: w["workspace"].as_str().map(str::to_string),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_workspaces_with_real_occupancy_and_sort() {
        let ws = json!([
            { "id": "ws-2", "index": 2, "name": "code", "named": true, "output": "DP-1", "active": false, "focused": false, "urgent": true, "layout": "stacking" },
            { "id": "ws-1", "index": 1, "name": "1", "named": false, "output": "DP-1", "active": true, "focused": true, "urgent": false, "layout": "dwindle" }
        ]);
        let wins = json!([
            { "id": "w-1", "workspace": "ws-1", "title": "Terminal", "active": true, "minimized": false },
            { "id": "w-2", "workspace": "ws-2", "title": "Hidden", "active": false, "minimized": true }
        ]);

        let list = parse_workspaces(&ws, &wins);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, 1);
        assert!(list[0].occupied);
        assert!(list[0].focused);
        assert_eq!(list[0].layout, WorkspaceLayout::Tiling);
        assert_eq!(list[1].id, 2);
        assert_eq!(list[1].name.as_deref(), Some("code"));
        assert!(!list[1].occupied);
        assert!(list[1].urgent);
        assert_eq!(list[1].layout, WorkspaceLayout::Floating);
    }

    #[test]
    fn parses_windows_including_minimized_and_popup_focus_fallback() {
        let ws = json!([
            { "id": "ws-1", "index": 1, "output": "DP-1", "active": true, "focused": true },
            { "id": "ws-2", "index": 1, "output": "DP-2", "active": true, "focused": false }
        ]);
        let wins = json!([
            { "id": "w-other", "app_id": "firefox", "workspace": "ws-2", "title": "Browser", "active": false, "focused": true, "minimized": false, "maximized": true, "visible": false },
            { "id": "w-here", "app_id": "dev.zed.Zed", "workspace": "ws-1", "title": "Editor", "active": false, "focused": true, "minimized": false, "maximized_to_edges": true, "visible": true },
            { "id": "w-min", "app_id": "kitty", "workspace": "ws-1", "title": "Term", "active": false, "focused": false, "minimized": true, "visible": false }
        ]);

        let list = parse_windows(&wins, &ws);
        assert_eq!(list.len(), 3);
        assert!(!list[0].active && list[0].maximized && !list[0].visible);
        assert!(list[1].active && list[1].maximized && list[1].visible);
        assert!(!list[2].active && list[2].minimized && !list[2].visible);
    }

    #[test]
    fn layout_cycles_cleanly() {
        assert_eq!(WorkspaceLayout::Drift.next(), WorkspaceLayout::Tiling);
        assert_eq!(WorkspaceLayout::Tiling.next(), WorkspaceLayout::Floating);
        assert_eq!(WorkspaceLayout::Floating.next(), WorkspaceLayout::Drift);
    }

    #[test]
    fn floating_guard_prevents_titlebar_crossing_bar() {
        let mut w = WindowInfo {
            id: "w-1".into(),
            app_id: "kitty".into(),
            title: "Term".into(),
            pid: 100,
            active: true,
            minimized: false,
            maximized: false,
            fullscreen: false,
            floating: true,
            title_bar: true,
            x: 0,
            y: 40, // frame_top = 40 - 32 = 8 < bar_height(37) -> needs +29px down
            width: 800,
            height: 600,
            visible: true,
            urgent: false,
            workspace: Some("ws-1".into()),
        };
        assert_eq!(floating_top_correction(&w, 37), 29);

        w.y = 72; // frame_top = 40 >= 37 -> ok
        assert_eq!(floating_top_correction(&w, 37), 0);

        w.y = 10;
        w.fullscreen = true; // fullscreen dibiarkan menutupi layar
        assert_eq!(floating_top_correction(&w, 37), 0);
    }
}

fn hyprctl_json(arg: &str) -> Option<Value> {
    let out = std::process::Command::new("hyprctl")
        .args(["-j", arg])
        .output()
        .ok()?;
    serde_json::from_slice(&out.stdout).ok()
}

fn hyprland_snapshot() -> Option<(Vec<Workspace>, Vec<WindowInfo>)> {
    let clients = hyprctl_json("clients")?;
    let workspaces = hyprctl_json("workspaces")?;
    let active = hyprctl_json("activewindow");
    let active_addr = active
        .as_ref()
        .and_then(|a| a["address"].as_str().map(str::to_string));
    let active_ws = active
        .as_ref()
        .and_then(|a| a["workspace"]["id"].as_i64())
        .unwrap_or(1) as i32;

    let mut ws: Vec<Workspace> = workspaces
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|w| {
                    let id = w["id"].as_i64()? as i32;
                    if id < 1 {
                        return None;
                    }
                    Some(Workspace {
                        id,
                        output: w["monitor"].as_str().map(str::to_string),
                        name: w["name"].as_str().map(str::to_string),
                        focused: id == active_ws,
                        occupied: w["windows"].as_i64().unwrap_or(0) > 0,
                        urgent: false,
                        layout: hypr_current_layout(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    if ws.is_empty() {
        ws.push(Workspace {
            id: 1,
            output: None,
            name: Some("1".into()),
            focused: true,
            occupied: false,
            urgent: false,
            layout: WorkspaceLayout::Tiling,
        });
    }
    ws.sort_by_key(|w| w.id);

    let wins: Vec<WindowInfo> = clients
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|c| {
                    let addr = c["address"].as_str().unwrap_or_default().to_string();
                    WindowInfo {
                        active: active_addr.as_deref() == Some(addr.as_str()),
                        id: addr,
                        app_id: c["class"].as_str().unwrap_or_default().to_string(),
                        title: c["title"].as_str().unwrap_or_default().to_string(),
                        pid: c["pid"].as_u64().unwrap_or(0) as u32,
                        minimized: c["hidden"].as_bool().unwrap_or(false),
                        maximized: c["fullscreen"].as_i64().unwrap_or(0) == 1,
                        fullscreen: c["fullscreen"].as_i64().unwrap_or(0) >= 2,
                        floating: c["floating"].as_bool().unwrap_or(false),
                        title_bar: false,
                        x: c["at"][0].as_i64().unwrap_or(0) as i32,
                        y: c["at"][1].as_i64().unwrap_or(0) as i32,
                        width: c["size"][0].as_i64().unwrap_or(0) as i32,
                        height: c["size"][1].as_i64().unwrap_or(0) as i32,
                        visible: c["mapped"].as_bool().unwrap_or(true)
                            && !c["hidden"].as_bool().unwrap_or(false),
                        urgent: false,
                        workspace: c["workspace"]["id"].as_i64().map(|id| id.to_string()),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    Some((ws, wins))
}

fn hypr_current_layout() -> WorkspaceLayout {
    // Semua window workspace aktif floating -> Float
    if let Some(clients) = hyprctl_json("clients") {
        let active_ws = hyprctl_json("activeworkspace").and_then(|w| w["id"].as_i64());
        if let Some(arr) = clients.as_array() {
            let here: Vec<_> = arr
                .iter()
                .filter(|c| c["workspace"]["id"].as_i64() == active_ws)
                .collect();
            if !here.is_empty() && here.iter().all(|c| c["floating"].as_bool() == Some(true)) {
                return WorkspaceLayout::Floating;
            }
        }
    }
    let out = std::process::Command::new("hyprctl")
        .args(["getoption", "general:layout"])
        .output();
    if let Ok(out) = out {
        let text = String::from_utf8_lossy(&out.stdout);
        if text.contains("master") {
            return WorkspaceLayout::Drift;
        }
    }
    WorkspaceLayout::Tiling
}

/// Backend Niri: polling `niri msg --json` bila sesi Niri terdeteksi.
/// Umbriel tidak disentuh; backend dipilih dari env sesi.
fn niri_snapshot() -> Option<(Vec<Workspace>, Vec<WindowInfo>)> {
    let run = |args: &[&str]| -> Option<Value> {
        let out = std::process::Command::new("niri")
            .args(args)
            .output()
            .ok()?;
        serde_json::from_slice(&out.stdout).ok()
    };
    let ws_v = run(&["msg", "--json", "workspaces"])?;
    let win_v = run(&["msg", "--json", "windows"])?;
    let mut occupied = HashSet::new();
    let mut wins = Vec::new();
    for w in win_v.as_array().cloned().unwrap_or_default() {
        let ws_id = w["workspace_id"].as_i64().unwrap_or(0);
        occupied.insert(ws_id);
        wins.push(WindowInfo {
            id: w["id"].as_u64().unwrap_or(0).to_string(),
            app_id: w["app_id"].as_str().unwrap_or_default().to_string(),
            title: w["title"].as_str().unwrap_or_default().to_string(),
            pid: w["pid"].as_u64().unwrap_or(0) as u32,
            active: w["is_focused"].as_bool().unwrap_or(false),
            minimized: false,
            maximized: false,
            fullscreen: false,
            floating: w["is_floating"].as_bool().unwrap_or(false),
            title_bar: false,
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            visible: true,
            urgent: w["is_urgent"].as_bool().unwrap_or(false),
            workspace: Some(ws_id.to_string()),
        });
    }
    let mut ws = Vec::new();
    for w in ws_v.as_array().cloned().unwrap_or_default() {
        let id = w["id"].as_i64().unwrap_or(0);
        ws.push(Workspace {
            id: w["idx"].as_i64().unwrap_or(id) as i32,
            output: w["output"].as_str().map(|s| s.to_string()),
            name: w["name"].as_str().map(|s| s.to_string()),
            focused: w["is_focused"].as_bool().unwrap_or(false),
            occupied: occupied.contains(&id),
            urgent: w["is_urgent"].as_bool().unwrap_or(false),
            layout: WorkspaceLayout::Drift,
        });
    }
    Some((ws, wins))
}
