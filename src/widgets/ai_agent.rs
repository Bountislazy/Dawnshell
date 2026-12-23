use crate::icons;
use gtk::prelude::*;
use gtk::{glib, Align, Box, Button, Entry, Label, Orientation, ScrolledWindow};
use std::cell::{Cell, RefCell};
use std::io::Write;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

/// Widget AI agent di bar + card chat.
/// Backend (urutan prioritas):
///   1. Anthropic API bila `ANTHROPIC_API_KEY` ter-set (model: `DAWNSHELL_AI_MODEL`).
///   2. Ollama lokal di 127.0.0.1:11434 (model: `DAWNSHELL_AI_MODEL`, default qwen3:8b).
///
/// Tanpa keduanya, card menampilkan petunjuk setup — tidak ada kunci yang disimpan shell.
pub struct AiWidget {
    pub button: Button,
}

impl AiWidget {
    pub fn new<F>(on_click: F) -> Self
    where
        F: Fn(&Button) + 'static,
    {
        let button = Button::builder()
            .child(&icons::image(
                &["ai", "sparkles", "assistant"],
                "starred-symbolic",
                16,
            ))
            .tooltip_text("AI Agent")
            .css_classes(["vpn-btn"])
            .build();
        button.connect_clicked(move |btn| on_click(btn));
        Self { button }
    }
}

pub struct AiPopup {
    pub content: Box,
    history: Label,
    entry: Entry,
    status: Label,
    transcript: Rc<RefCell<Vec<(String, String)>>>,
    gen: Rc<Cell<u64>>,
}

impl AiPopup {
    pub fn new() -> Self {
        let content = Box::builder()
            .orientation(Orientation::Vertical)
            .spacing(8)
            .css_classes(["battery-popup"])
            .build();

        let header = Box::builder()
            .orientation(Orientation::Horizontal)
            .css_classes(["popup-header"])
            .build();
        header.append(
            &Label::builder()
                .label("AI Agent")
                .hexpand(true)
                .halign(Align::Start)
                .css_classes(["popup-title"])
                .build(),
        );
        let clear_btn = Button::builder()
            .label("Bersihkan")
            .css_classes(["popup-icon-btn"])
            .build();
        header.append(&clear_btn);
        content.append(&header);

        let status = Label::builder()
            .label(backend_status())
            .wrap(true)
            .halign(Align::Start)
            .css_classes(["popup-status"])
            .build();
        content.append(&status);

        let history = Label::builder()
            .label("Halo! Tanya apa saja, atau minta bantuan soal DawnShell.")
            .wrap(true)
            .selectable(true)
            .halign(Align::Start)
            .valign(Align::Start)
            .css_classes(["popup-status"])
            .build();
        let scroller = ScrolledWindow::builder()
            .child(&history)
            .min_content_height(240)
            .max_content_height(340)
            .propagate_natural_height(true)
            .build();
        content.append(&scroller);

        let input_row = Box::new(Orientation::Horizontal, 6);
        let entry = Entry::builder()
            .placeholder_text("Tulis pesan...")
            .hexpand(true)
            .build();
        let send_btn = Button::builder()
            .label("Kirim")
            .css_classes(["wifi-connect-btn"])
            .build();
        input_row.append(&entry);
        input_row.append(&send_btn);
        content.append(&input_row);

        let this = Self {
            content,
            history,
            entry,
            status,
            transcript: Rc::new(RefCell::new(Vec::new())),
            gen: Rc::new(Cell::new(0)),
        };

        {
            let ctx = this.ctx();
            send_btn.connect_clicked(move |_| send_message(&ctx));
        }
        {
            let ctx = this.ctx();
            this.entry.connect_activate(move |_| send_message(&ctx));
        }
        {
            let ctx = this.ctx();
            clear_btn.connect_clicked(move |_| {
                ctx.transcript.borrow_mut().clear();
                ctx.history.set_label("Percakapan dibersihkan.");
            });
        }

        this
    }

    fn ctx(&self) -> Ctx {
        Ctx {
            history: self.history.clone(),
            entry: self.entry.clone(),
            transcript: self.transcript.clone(),
            gen: self.gen.clone(),
        }
    }

    pub fn refresh(&self) {
        self.status.set_label(&backend_status());
    }
}

#[derive(Clone)]
struct Ctx {
    history: Label,
    entry: Entry,
    transcript: Rc<RefCell<Vec<(String, String)>>>,
    gen: Rc<Cell<u64>>,
}

fn backend_status() -> String {
    if std::env::var("ANTHROPIC_API_KEY").is_ok() {
        format!(
            "Backend: Anthropic API ({})",
            std::env::var("DAWNSHELL_AI_MODEL")
                .unwrap_or_else(|_| "claude-sonnet-4-5".to_string())
        )
    } else {
        "Backend: Ollama lokal (127.0.0.1:11434). Atau set ANTHROPIC_API_KEY untuk memakai Claude."
            .to_string()
    }
}

fn render(ctx: &Ctx, pending: Option<&str>) {
    let mut out = String::new();
    for (role, text) in ctx.transcript.borrow().iter() {
        out.push_str(&format!("{role}: {text}\n\n"));
    }
    if let Some(p) = pending {
        out.push_str(p);
    }
    ctx.history.set_label(out.trim_end());
}

fn send_message(ctx: &Ctx) {
    let prompt = ctx.entry.text().trim().to_string();
    if prompt.is_empty() {
        return;
    }
    ctx.entry.set_text("");
    ctx.transcript
        .borrow_mut()
        .push(("Kamu".to_string(), prompt.clone()));
    render(ctx, Some("AI: berpikir..."));

    let my_gen = ctx.gen.get().wrapping_add(1);
    ctx.gen.set(my_gen);
    let history_snapshot = ctx.transcript.borrow().clone();
    let (tx, rx) = mpsc::channel::<Result<String, String>>();
    thread::spawn(move || {
        let _ = tx.send(ask_ai(&history_snapshot));
    });

    let ctx = ctx.clone();
    glib::timeout_add_local(Duration::from_millis(200), move || {
        if ctx.gen.get() != my_gen {
            return glib::ControlFlow::Break;
        }
        match rx.try_recv() {
            Ok(Ok(reply)) => {
                ctx.transcript.borrow_mut().push(("AI".to_string(), reply));
                render(&ctx, None);
                glib::ControlFlow::Break
            }
            Ok(Err(e)) => {
                ctx.transcript
                    .borrow_mut()
                    .push(("AI".to_string(), format!("Gagal: {e}")));
                render(&ctx, None);
                glib::ControlFlow::Break
            }
            Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
        }
    });
}

fn ask_ai(history: &[(String, String)]) -> Result<String, String> {
    if let Ok(key) = std::env::var("ANTHROPIC_API_KEY") {
        ask_anthropic(&key, history)
    } else {
        ask_ollama(history)
    }
}

fn curl_json(url: &str, headers: &[String], payload: &serde_json::Value) -> Result<String, String> {
    // Header (termasuk API key) lewat stdin config curl, bukan argumen proses.
    let mut config = String::new();
    config.push_str(&format!("url = \"{url}\"\n"));
    config.push_str("request = \"POST\"\n");
    config.push_str("header = \"content-type: application/json\"\n");
    for h in headers {
        config.push_str(&format!("header = \"{h}\"\n"));
    }
    config.push_str(&format!(
        "data = {}\n",
        serde_json::to_string(&payload.to_string()).map_err(|e| e.to_string())?
    ));
    config.push_str("max-time = 120\nsilent\nshow-error\n");

    let mut child = Command::new("curl")
        .args(["-K", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("curl tidak bisa dijalankan: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(config.as_bytes());
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("curl gagal: {e}"))?;
    let body = String::from_utf8_lossy(&out.stdout).to_string();
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{} {}", err.trim(), body.trim()).trim().to_string());
    }
    Ok(body)
}

fn ask_anthropic(key: &str, history: &[(String, String)]) -> Result<String, String> {
    let model = std::env::var("DAWNSHELL_AI_MODEL")
        .unwrap_or_else(|_| "claude-sonnet-4-5".to_string());
    let messages: Vec<serde_json::Value> = history
        .iter()
        .map(|(role, text)| {
            serde_json::json!({
                "role": if role == "Kamu" { "user" } else { "assistant" },
                "content": text,
            })
        })
        .collect();
    let payload = serde_json::json!({
        "model": model,
        "max_tokens": 1024,
        "system": "Kamu adalah asisten AI di DawnShell, desktop shell Wayland milik Bagus. Jawab ringkas dan membantu dalam bahasa pengguna.",
        "messages": messages,
    });
    let body = curl_json(
        "https://api.anthropic.com/v1/messages",
        &[
            format!("x-api-key: {key}"),
            "anthropic-version: 2023-06-01".to_string(),
        ],
        &payload,
    )?;
    let v: serde_json::Value =
        serde_json::from_str(&body).map_err(|e| format!("respons tidak valid: {e}"))?;
    if let Some(err) = v.get("error") {
        return Err(err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("error API")
            .to_string());
    }
    let text = v
        .get("content")
        .and_then(|c| c.as_array())
        .map(|blocks| {
            blocks
                .iter()
                .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default();
    if text.is_empty() {
        Err("respons kosong".to_string())
    } else {
        Ok(text)
    }
}

fn ask_ollama(history: &[(String, String)]) -> Result<String, String> {
    let model =
        std::env::var("DAWNSHELL_AI_MODEL").unwrap_or_else(|_| "qwen3:8b".to_string());
    let messages: Vec<serde_json::Value> = history
        .iter()
        .map(|(role, text)| {
            serde_json::json!({
                "role": if role == "Kamu" { "user" } else { "assistant" },
                "content": text,
            })
        })
        .collect();
    let payload = serde_json::json!({
        "model": model,
        "stream": false,
        "messages": messages,
    });
    let body = curl_json("http://127.0.0.1:11434/api/chat", &[], &payload).map_err(|e| {
        format!(
            "Ollama tidak terjangkau ({e}). Install Ollama lalu `ollama pull {model}`, atau set ANTHROPIC_API_KEY."
        )
    })?;
    let v: serde_json::Value =
        serde_json::from_str(&body).map_err(|e| format!("respons tidak valid: {e}"))?;
    v.get("message")
        .and_then(|m| m.get("content"))
        .and_then(|c| c.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| "respons kosong".to_string())
}
