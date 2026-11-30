use std::fs::OpenOptions;
use std::io::Write;
use std::sync::atomic::AtomicBool;

use chrono::Local;
use serde_json::json;

pub static LOG_MODE: AtomicBool = AtomicBool::new(false);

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

pub fn log_event(event_type: &str, player: &str, details: serde_json::Value) {
    let level = match event_type {
        "AUTH_FAIL" | "ABUSE_PATTERN" | "INVALID_INPUT" => "WARN",
        "INTERNAL_ERROR" | "DB_ERROR" => "ERROR",
        _ => "INFO",
    };
    let log_entry = json!({
        "timestamp": Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
        "level": level,
        "event": event_type,
        "player": player,
        "details": details
    });
    let log_string = log_entry.to_string();
    let suppress_pos_log = matches!(event_type, "COMMAND" | "RESPONSE")
        && log_entry["details"]["raw"]
            .as_str()
            .map(|raw| raw.trim_start().to_ascii_uppercase().starts_with("POS "))
            .unwrap_or(false);
    if suppress_pos_log {
        return;
    }
    println!("{}", log_string);
    if let Ok(mut file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open("logs.json")
    {
        let _ = writeln!(file, "{}", log_string);
    }
}

#[cfg(test)]
mod tests {
    use super::redact_command;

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
}
