use console::{measure_text_width, truncate_str, Key, Term};
use serde_json::Value;
use std::{
    io::{self, Read},
    os::unix::net::{UnixListener, UnixStream},
    time::{Duration, Instant},
};
use unicode_segmentation::UnicodeSegmentation;

// Strip terminal controls before layout. Never interpret escape sequences from a model.
fn safe(raw: &str) -> String {
    agentcarousel::SecretScrubber
        .scrub_string(raw)
        .0
        .chars()
        .map(|c| {
            if c != '\n'
                && (c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
            {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// One connection is one invocation. A disconnect without a terminal event
/// is a display interruption, never a verdict about the underlying call.
#[derive(Clone, Default)]
struct View {
    stage: String,
    model: String,
    trial: String,
    prompt: Vec<(String, String)>,
    answer: String,
    state: &'static str,
    offset: usize,
}
impl View {
    fn event(&mut self, line: &[u8]) -> Option<()> {
        let v: Value = serde_json::from_slice(line).ok()?;
        if let Some(stage) = v["stage"].as_str() {
            let t = &v["trial"];
            *self = Self {
                stage: match stage {
                    "generator" => "Generate",
                    "judge" => "Judge",
                    _ => return None,
                }
                .into(),
                model: safe(v["model"].as_str()?),
                trial: format!(
                    "Test {} · rep {} · attempt {}",
                    t[0].as_u64()?,
                    t[1].as_u64()?,
                    t[2].as_u64()?
                ),
                prompt: v["messages"]
                    .as_array()?
                    .iter()
                    .map(|m| Some((safe(m[0].as_str()?).to_uppercase(), safe(m[1].as_str()?))))
                    .collect::<Option<_>>()?,
                state: "Waiting",
                ..Self::default()
            };
        } else if self.stage.is_empty() {
            return None;
        } else if let Some(delta) = v["delta"].as_str() {
            if self.answer.len() + delta.len() > 128 * 1024 {
                return None;
            }
            self.answer.push_str(delta);
            self.state = "Streaming";
        } else if v["done"] == true {
            self.state = "Complete"
        } else {
            return None;
        }
        Some(())
    }
    fn paint(&self, height: usize, width: usize, paused: bool) -> String {
        let w = width.saturating_sub(1).max(1);
        let h = height.saturating_sub(3);
        let mut lines = Vec::new();
        let mut row = |color: &str, s: &str| {
            lines.push(format!("\x1b[{color}m{}\x1b[0m", truncate_str(s, w, "…")))
        };
        if self.stage.is_empty() {
            row(
                "1;36",
                if paused {
                    "AGC  /  Live inference  ·  Paused"
                } else {
                    "AGC  /  Live inference"
                },
            );
            row("2", "Waiting for an approved synthetic fixture call");
        } else {
            let state = if paused { "Paused" } else { self.state };
            row(
                if self.state == "Interrupted" {
                    "1;31"
                } else {
                    "1;36"
                },
                &format!("AGC  /  {}  ·  {state}", self.stage),
            );
            row("35", &format!("{}  ·  {}", self.model, self.trial));
            let mut body = Vec::new();
            for (role, text) in &self.prompt {
                body.push(("1;34", role.clone()));
                wrap(text, w, &mut body, "37");
            }
            let judge = self.stage == "Judge";
            body.push((
                if judge { "1;33" } else { "1;32" },
                if judge { "JUDGE" } else { "ASSISTANT" }.into(),
            ));
            let mut text = safe(&self.answer);
            if matches!(self.state, "Waiting" | "Streaming") {
                text.push('▌')
            }
            wrap(&text, w, &mut body, if judge { "33" } else { "32" });
            let start = body.len().saturating_sub(h + self.offset);
            for (color, text) in body.into_iter().skip(start).take(h) {
                row(color, &text)
            }
        }
        lines.resize(height.saturating_sub(1), String::new());
        lines.push(format!(
            "\x1b[2m{}\x1b[0m",
            truncate_str("↑↓ scroll   f follow   p pause   c clear   q quit", w, "…")
        ));
        format!("\x1b[H{}\x1b[K\x1b[J", lines.join("\x1b[K\r\n"))
    }
}
fn wrap(text: &str, w: usize, lines: &mut Vec<(&'static str, String)>, style: &'static str) {
    for part in text.lines() {
        let mut row = String::new();
        let mut used = 0;
        for g in part.graphemes(true) {
            let n = measure_text_width(g);
            if used + n > w && used > 0 {
                lines.push((style, std::mem::take(&mut row)));
                used = 0
            }
            row.push_str(g);
            used += n;
        }
        lines.push((style, row));
    }
}

struct Screen(Term);
impl Drop for Screen {
    fn drop(&mut self) {
        let _ = self.0.write_str("\x1b[0m\x1b[?25h\x1b[?1049l");
    }
}

pub(super) fn run() -> io::Result<()> {
    let term = Term::stdout();
    if !term.is_term() {
        return Err(io::ErrorKind::NotConnected.into());
    }
    let path = super::view_socket::path(true)?;
    let lock = std::fs::File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    lock.try_lock().map_err(io::Error::from)?;
    if path.symlink_metadata().is_ok() {
        use std::os::unix::fs::FileTypeExt;
        if !path.symlink_metadata()?.file_type().is_socket() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        std::fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path)?;
    listener.set_nonblocking(true)?;
    let screen = Screen(term);
    screen.0.write_str("\x1b[?1049h\x1b[?25l\x1b[2J")?;
    let (tx, rx) = std::sync::mpsc::sync_channel(16);
    std::thread::spawn(move || {
        let input = Term::stdout();
        while let Ok(k) = input.read_key() {
            let quit = matches!(k, Key::Char('q') | Key::CtrlC);
            if tx.send(k).is_err() || quit {
                break;
            }
        }
    });
    let mut view = View::default();
    let mut frozen: Option<View> = None;
    let mut active: Option<UnixStream> = None;
    let mut pending = Vec::new();
    let mut last = Instant::now();
    let mut size = (0, 0);
    let mut dirty = true;
    loop {
        if let Ok(key) = rx.try_recv() {
            let shown = frozen.as_mut().unwrap_or(&mut view);
            match key {
                Key::Char('q') | Key::CtrlC => break,
                Key::Char('c') => {
                    view = View::default();
                    frozen = None;
                    active = None;
                    pending.clear()
                }
                Key::Char('f') | Key::End => {
                    view.offset = 0;
                    frozen = None;
                }
                Key::Char('p') => frozen = frozen.is_none().then(|| view.clone()),
                Key::ArrowUp | Key::Char('k') => shown.offset = (shown.offset + 1).min(131072),
                Key::ArrowDown | Key::Char('j') => shown.offset = shown.offset.saturating_sub(1),
                _ => {}
            }
            dirty = true;
        }
        if let Ok((socket, _)) = listener.accept() {
            socket.set_nonblocking(true)?;
            active = Some(socket);
            pending.clear();
            view = View::default();
            dirty = true;
        }
        if let Some(socket) = active.as_mut() {
            let mut buf = [0; 8192];
            let closed = match socket.read(&mut buf) {
                Ok(0) => true,
                Ok(n) => {
                    last = Instant::now();
                    pending.extend_from_slice(&buf[..n]);
                    let mut invalid = false;
                    while let Some(i) = pending.iter().position(|b| *b == b'\n') {
                        if view.event(&pending[..i]).is_none() {
                            invalid = true;
                            break;
                        }
                        pending.drain(..=i);
                        dirty |= frozen.is_none();
                    }
                    invalid || pending.len() > 128 * 1024
                }
                Err(e) => e.kind() != io::ErrorKind::WouldBlock,
            };
            if closed {
                if view.state != "Complete" {
                    view.state = "Interrupted"
                }
                active = None;
                pending.clear();
                dirty = true;
            }
        } else if (!view.stage.is_empty() || frozen.is_some())
            && last.elapsed() > Duration::from_secs(60)
        {
            view = View::default();
            frozen = None;
            dirty = true;
        }
        let dims = screen.0.size();
        if dirty || size != dims {
            size = dims;
            screen.0.write_str(&frozen.as_ref().unwrap_or(&view).paint(
                size.0.into(),
                size.1.into(),
                frozen.is_some(),
            ))?;
            dirty = false;
        }
        std::thread::sleep(Duration::from_millis(25))
    }
    std::fs::remove_file(path)
}

#[test]
fn renders_safe_progress_and_completion() {
    let mut view = View::default();
    view.event(br#"{"stage":"generator","model":"demo","trial":[2,3,1],"messages":[["user","Hello\u001b[2J world"]]}"#).unwrap();
    let waiting = view.paint(12, 52, false);
    assert!(view.paint(12, 52, true).contains("Paused"));
    assert!(waiting.contains("Waiting") && !waiting.contains("\x1b[2J"));
    view.event(br#"{"delta":"first "}"#).unwrap();
    assert!(view.paint(12, 52, false).contains("first ▌"));
    view.event(br#"{"delta":"reply"}"#).unwrap();
    view.event(br#"{"done":true}"#).unwrap();
    let done = view.paint(12, 52, false);
    assert!(done.contains("first reply") && done.contains("Complete") && !done.contains('▌'));
    assert!(!safe("Bearer abcdefghijklmnop").contains("abcdef"));
    assert_eq!(view.paint(6, 22, false).lines().count(), 6);
}
