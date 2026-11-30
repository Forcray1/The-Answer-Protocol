//! Structured logging: one JSON object per line, on the console and in `logs.json`.
//!
//! Game code only builds the line and puts it in a queue, so it never waits for the disk or
//! the terminal (it often holds the lock on the game state). A dedicated thread writes.
//! `INFO` and `WARN` go to stdout, `ERROR` to stderr, and everything to the file.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use chrono::{Local, SecondsFormat};
use serde_json::{json, Value};

pub static LOG_MODE: AtomicBool = AtomicBool::new(false);

const LOG_FILE: &str = "logs.json";
/// Lines waiting to be written. When it is full, lines are dropped and counted: losing a
/// log line is better than slowing the game down.
const QUEUE_CAPACITY: usize = 16_384;
/// Lines written at once, at most.
const BATCH_SIZE: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    fn name(self) -> &'static str {
        match self {
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        }
    }
}

enum Message {
    Line(Level, String),
    /// Answered once everything queued before it is written.
    Flush(SyncSender<()>),
}

static QUEUE: OnceLock<SyncSender<Message>> = OnceLock::new();
static DROPPED: AtomicU64 = AtomicU64::new(0);

/// Starts the writer thread. Before this call (in unit tests), nothing is logged.
pub fn start() {
    let (sender, receiver) = sync_channel(QUEUE_CAPACITY);
    if QUEUE.set(sender).is_ok() {
        // Opened right away, while file descriptors are available.
        let file = LogFile(LogFile::open().ok());
        std::thread::spawn(move || write_lines(receiver, file));
    }
    // A panic is a bug: keep a trace of it in the log.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log_error(
            "INTERNAL_ERROR",
            "server",
            json!({"panic": info.to_string()}),
        );
        default_hook(info);
    }));
}

/// Waits until every queued line is written (2 seconds at most), before the server exits.
pub fn flush() {
    let Some(queue) = QUEUE.get() else {
        return;
    };
    let deadline = Instant::now() + Duration::from_secs(2);
    let (done, written) = sync_channel(1);
    while let Err(TrySendError::Full(_)) = queue.try_send(Message::Flush(done.clone())) {
        if Instant::now() >= deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = written.recv_timeout(deadline.saturating_duration_since(Instant::now()));
}

pub fn log_event(event: &str, player: &str, details: Value) {
    log(Level::Info, event, player, details);
}

pub fn log_warn(event: &str, player: &str, details: Value) {
    log(Level::Warn, event, player, details);
}

pub fn log_error(event: &str, player: &str, details: Value) {
    log(Level::Error, event, player, details);
}

pub fn log(level: Level, event: &str, player: &str, details: Value) {
    let Some(queue) = QUEUE.get() else {
        return;
    };
    let line = format_line(level, event, player, details);
    if queue.try_send(Message::Line(level, line)).is_err() {
        DROPPED.fetch_add(1, Ordering::Relaxed);
    }
}

fn format_line(level: Level, event: &str, player: &str, details: Value) -> String {
    json!({
        "timestamp": Local::now().to_rfc3339_opts(SecondsFormat::Micros, false),
        "level": level.name(),
        "event": event,
        "player": player,
        "details": details,
    })
    .to_string()
}

/// `logs.json`, kept open: opening it for each write would fail, and lose the line, when the
/// server runs out of file descriptors. It is opened again if it was moved or deleted.
struct LogFile(Option<File>);

impl LogFile {
    fn open() -> std::io::Result<File> {
        OpenOptions::new().create(true).append(true).open(LOG_FILE)
    }

    fn write(&mut self, text: &str) -> std::io::Result<()> {
        if self.0.is_none() || !Path::new(LOG_FILE).exists() {
            self.0 = Some(Self::open()?);
        }
        match &mut self.0 {
            Some(file) => file.write_all(text.as_bytes()),
            None => Ok(()),
        }
    }
}

/// Writer thread: takes what is queued and writes it in one go.
fn write_lines(receiver: Receiver<Message>, mut file: LogFile) {
    while let Ok(first) = receiver.recv() {
        let (mut all, mut out, mut err) = (String::new(), String::new(), String::new());
        let mut add = |level: Level, line: &str| {
            let console = if level == Level::Error {
                &mut err
            } else {
                &mut out
            };
            for text in [&mut all, console] {
                text.push_str(line);
                text.push('\n');
            }
        };
        let mut flush_requests = Vec::new();
        for message in std::iter::once(first).chain(receiver.try_iter().take(BATCH_SIZE)) {
            match message {
                Message::Line(level, line) => add(level, &line),
                Message::Flush(done) => flush_requests.push(done),
            }
        }
        let dropped = DROPPED.swap(0, Ordering::Relaxed);
        if dropped > 0 {
            let details = json!({"lines": dropped});
            add(
                Level::Warn,
                &format_line(Level::Warn, "LOGS_DROPPED", "server", details),
            );
        }

        if let Err(e) = file.write(&all) {
            err.push_str(&format!("[LOG] Cannot write {}: {}\n", LOG_FILE, e));
        }
        let _ = std::io::stdout().write_all(out.as_bytes());
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().write_all(err.as_bytes());
        for done in flush_requests {
            let _ = done.try_send(());
        }
    }
}

/// `RESPONSE` entry: every reply, with its error code. `ERR 5xx` is our fault (`ERROR`),
/// any other error is a refused command (`WARN`).
pub fn log_response(player: &str, command: &str, response: &str) {
    let code = error_code(response);
    let level = match code {
        None => Level::Info,
        Some(code) if code >= 500 => Level::Error,
        Some(_) => Level::Warn,
    };
    let mut details = json!({"raw": command, "response": response});
    if let Some(code) = code {
        details["code"] = json!(code);
    }
    log(level, "RESPONSE", player, details);
}

/// Code of an `ERR <code> <MESSAGE>` reply.
fn error_code(response: &str) -> Option<u32> {
    response
        .strip_prefix("ERR ")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

/// Copy of a command line that is safe to log: the password of `CONNECT <name> <password>`
/// (and anything typed after it) is replaced by `***`.
pub fn redact_command(line: &str) -> String {
    let mut words = line.split_whitespace();
    let is_connect = words
        .next()
        .is_some_and(|command| command.to_uppercase() == "CONNECT");
    match (is_connect, words.next(), words.next()) {
        (true, Some(name), Some(_password)) => format!("CONNECT {} ***", name),
        _ => line.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{error_code, format_line, redact_command, Level};

    #[test]
    fn hides_the_password_of_connect() {
        for line in [
            "CONNECT alice secret",
            "connect alice secret",
            "  CoNnEcT\talice   secret  ",
            "CONNECT alice secret with spaces",
            "CONNECT alice\u{a0}secret",
        ] {
            assert_eq!(redact_command(line), "CONNECT alice ***", "{line:?}");
        }
    }

    #[test]
    fn keeps_every_other_line_unchanged() {
        for line in [
            "CONNECT alice",
            "CONNECT",
            "",
            "CHAT GLOBAL connect alice secret",
            "TAKE Urbosa's  Cimeter",
        ] {
            assert_eq!(redact_command(line), line);
        }
    }

    #[test]
    fn reads_error_codes() {
        assert_eq!(error_code("ERR 404 NPC_NOT_FOUND\n"), Some(404));
        assert_eq!(error_code("OK\n"), None);
        assert_eq!(error_code(""), None);
    }

    #[test]
    fn writes_one_json_object_per_line() {
        let line = format_line(
            Level::Warn,
            "TEST",
            "ali\"ce",
            serde_json::json!({"text": "two\nlines"}),
        );
        assert!(!line.contains('\n'));
        let entry: serde_json::Value = serde_json::from_str(&line).expect("valid JSON");
        assert_eq!(entry["level"], "WARN");
        assert_eq!(entry["player"], "ali\"ce");
        let timestamp = entry["timestamp"].as_str().expect("timestamp");
        assert!(chrono::DateTime::parse_from_rfc3339(timestamp).is_ok());
    }
}
