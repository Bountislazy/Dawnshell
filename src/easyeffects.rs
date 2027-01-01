use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub const EQ_LABELS: [&str; 10] = [
    "31", "63", "125", "250", "500", "1k", "2k", "4k", "8k", "16k",
];
pub const EQ_FREQS: [f64; 10] = [
    31.25, 62.5, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

pub const EQ_PRESETS: [(&str, [f64; 10]); 10] = [
    // Daily: kurva loudness + gain ekstra, kompensasi speaker laptop yang pelan di Linux
    ("Daily", [4.0, 5.0, 3.0, 1.0, 0.0, 1.0, 2.0, 3.0, 3.0, 2.0]),
    // KZ Dawn: koreksi warm V-shape, mid-bass dikurangi agar tidak bleed, treble dijinakkan
    (
        "KZ Dawn",
        [1.0, -1.0, -3.0, -2.0, -1.0, 0.0, 0.0, -1.0, -2.0, -1.0],
    ),
    ("Flat", [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Bass", [5.0, 7.0, 5.0, 2.0, 1.0, 0.0, 0.0, 0.0, 1.0, 2.0]),
    (
        "Treble",
        [-2.0, -1.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 6.0],
    ),
    (
        "Vocal",
        [-2.0, -1.0, 1.0, 3.0, 5.0, 5.0, 4.0, 2.0, 1.0, 0.0],
    ),
    ("Pop", [2.0, 4.0, 2.0, 0.0, 1.0, 2.0, 4.0, 2.0, 1.0, 2.0]),
    (
        "Rock",
        [5.0, 4.0, 2.0, -1.0, -2.0, -1.0, 2.0, 4.0, 5.0, 6.0],
    ),
    ("Jazz", [3.0, 3.0, 1.0, 1.0, 1.0, 1.0, 2.0, 1.0, 2.0, 3.0]),
    (
        "Classic",
        [0.0, 1.0, 2.0, 2.0, 2.0, 2.0, 1.0, 2.0, 3.0, 4.0],
    ),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EqState {
    pub bands: [f64; 10],
    pub preset: String,
    #[serde(default)]
    pub bypass: bool,
}

impl Default for EqState {
    fn default() -> Self {
        Self {
            bands: [4.0, 5.0, 3.0, 1.0, 0.0, 1.0, 2.0, 3.0, 3.0, 2.0],
            preset: "Daily".to_string(),
            bypass: false,
        }
    }
}

fn state_path() -> Option<PathBuf> {
    let base = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|h| PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("dawnshell/eq_state.json"))
}

fn preset_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    // EasyEffects 8.x Qt path + legacy ~/.config/easyeffects/output fallback
    dirs.push(PathBuf::from(&home).join(".local/share/easyeffects/output"));
    dirs.push(PathBuf::from(&home).join(".config/easyeffects/output"));
    dirs
}

pub fn load_state() -> EqState {
    let Some(p) = state_path() else {
        return EqState::default();
    };
    let Ok(txt) = fs::read_to_string(p) else {
        return EqState::default();
    };
    serde_json::from_str(&txt).unwrap_or_default()
}

pub fn save_state(st: &EqState) {
    let Some(p) = state_path() else {
        return;
    };
    if let Some(parent) = p.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(st) {
        let _ = fs::write(p, json);
    }
}

/// Pastikan seluruh preset EasyEffects bawaan DawnShell (8 preset ala Serpantinum) sudah terpasang.
pub fn ensure_presets_installed() {
    for dir in preset_dirs() {
        let _ = fs::create_dir_all(&dir);
        for (name, bands) in EQ_PRESETS {
            let file = dir.join(format!("DawnShell-{name}.json"));
            if !file.exists() {
                let mut json = build_easyeffects_preset_json(&bands);
                if name == "KZ Dawn" {
                    json = json.replace("\"output-gain\": 0.0", "\"output-gain\": -2.0");
                } else if name == "Daily" {
                    json = json.replace("\"output-gain\": 0.0", "\"output-gain\": 4.5");
                }
                let _ = fs::write(file, json);
            }
        }
    }
}

/// Bangun JSON preset Equalizer 10-band standar EasyEffects 8.x.
pub fn build_easyeffects_preset_json(bands: &[f64; 10]) -> String {
    let mut band_entries = String::new();
    for (i, (&freq, &gain)) in EQ_FREQS.iter().zip(bands.iter()).enumerate() {
        let comma = if i + 1 < 10 { "," } else { "" };
        band_entries.push_str(&format!(
            r#"        "band{i}": {{
          "frequency": {freq:.2},
          "gain": {gain:.1},
          "mode": "RLC (BT)",
          "mute": false,
          "q": 1.2,
          "slope": "x1",
          "solo": false,
          "type": "Bell",
          "width": 4.0
        }}{comma}
"#
        ));
    }

    format!(
        r#"{{
  "output": {{
    "blocklist": [],
    "equalizer#0": {{
      "balance": 0.0,
      "bypass": false,
      "input-gain": 0.0,
      "left": {{
{band_entries}      }},
      "mode": "IIR",
      "num-bands": 10,
      "output-gain": 0.0,
      "pitch-left": 0.0,
      "pitch-right": 0.0,
      "right": {{
{band_entries}      }},
      "split-channels": false
    }},
    "plugins_order": [
      "equalizer#0"
    ]
  }}
}}
"#
    )
}

/// Tulis preset `DawnShell-Custom.json` dan muat ke EasyEffects secara instan.
pub fn apply_state(st: &EqState) {
    save_state(st);
    ensure_presets_installed();

    let json = build_easyeffects_preset_json(&st.bands);
    for dir in preset_dirs() {
        let _ = fs::create_dir_all(&dir);
        let _ = fs::write(dir.join("DawnShell-Custom.json"), &json);
    }

    if !has_easyeffects() {
        return;
    }

    // Bypass toggle
    let bypass_arg = if st.bypass { "1" } else { "2" };
    let _ = Command::new("easyeffects")
        .args(["-b", bypass_arg])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();

    if !st.bypass {
        let _ = Command::new("easyeffects")
            .args(["-l", "DawnShell-Custom"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

pub fn launch_easyeffects_ui() {
    if !has_easyeffects() {
        return;
    }
    let _ = Command::new("easyeffects")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

#[allow(dead_code)]
pub fn ensure_service_running() {
    if !has_easyeffects() {
        return;
    }
    ensure_presets_installed();
    let running = Command::new("pgrep")
        .args(["-x", "easyeffects"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !running {
        let _ = Command::new("easyeffects")
            .arg("--service-mode")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

fn has_easyeffects() -> bool {
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|dir| dir.join("easyeffects").is_file())
    })
}
