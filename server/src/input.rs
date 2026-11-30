//! Reading and validating what clients send (RFC 42TAP, section 9).
//!
//! A bad line never closes the connection: it is reported to the client and the next line
//! is read normally.

use tokio::io::{AsyncBufRead, AsyncBufReadExt};

use crate::errors;

/// Longest line accepted, without its terminator (value recommended by the RFC).
pub const MAX_LINE_BYTES: usize = 1024;
/// Longest player name, in characters.
const MAX_NAME_CHARS: usize = 32;
/// Furthest position a client can claim, on each axis.
const MAX_POSITION: f32 = 100_000.0;

/// Why a line was refused.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rejection {
    TooLong,
    NotUtf8,
    ControlCharacter,
}

impl Rejection {
    pub fn error(self) -> &'static str {
        match self {
            Rejection::TooLong => errors::LINE_TOO_LONG,
            Rejection::NotUtf8 => errors::INVALID_ENCODING,
            Rejection::ControlCharacter => errors::CONTROL_CHARACTER,
        }
    }

    /// `reason` written in the log.
    pub fn reason(self) -> &'static str {
        match self {
            Rejection::TooLong => "line_too_long",
            Rejection::NotUtf8 => "invalid_utf8",
            Rejection::ControlCharacter => "control_character",
        }
    }
}

/// One complete line received from a client.
#[derive(Debug, PartialEq)]
pub enum Input {
    Line(String),
    /// Refused, with the number of bytes received.
    Rejected(Rejection, usize),
}

/// Reads the next line, ended by LF (a CR before it is accepted). Returns `None` at the end
/// of the stream: an unfinished line is not a command, so it is dropped.
///
/// At most `MAX_LINE_BYTES` are kept in memory, however much the client sends.
pub async fn read_input<R: AsyncBufRead + Unpin>(reader: &mut R) -> std::io::Result<Option<Input>> {
    let mut line: Vec<u8> = Vec::new();
    let mut received = 0;
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return Ok(None);
        }
        let newline = available.iter().position(|&byte| byte == b'\n');
        let chunk = &available[..newline.unwrap_or(available.len())];
        received += chunk.len();
        // One byte over the limit is kept for the CR of a CRLF.
        let room_left = (MAX_LINE_BYTES + 1).saturating_sub(line.len());
        line.extend_from_slice(&chunk[..chunk.len().min(room_left)]);

        let consumed = chunk.len() + usize::from(newline.is_some());
        reader.consume(consumed);
        if newline.is_some() {
            return Ok(Some(check_line(line, received)));
        }
    }
}

fn check_line(mut line: Vec<u8>, received: usize) -> Input {
    let complete = received == line.len();
    if complete && line.last() == Some(&b'\r') {
        line.pop();
    }
    if !complete || line.len() > MAX_LINE_BYTES {
        return Input::Rejected(Rejection::TooLong, received);
    }
    match String::from_utf8(line) {
        Err(_) => Input::Rejected(Rejection::NotUtf8, received),
        // Escape sequences would let a player take over the other players' terminals.
        Ok(text) if text.chars().any(|c| c.is_control() && c != '\t') => {
            Input::Rejected(Rejection::ControlCharacter, received)
        }
        Ok(text) => Input::Line(text),
    }
}

/// Can this be a player name? Unicode names are welcome. Refused: the sender name of the
/// server's own messages, the separators used in our events, and invisible characters
/// (they would let a player imitate somebody else's name).
pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= MAX_NAME_CHARS
        && !name.eq_ignore_ascii_case("Server")
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, ':' | '|') || is_invisible(c))
}

/// Zero-width and text-direction characters.
fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}'
    )
}

/// Can this be a position? `f32` also parses `NaN` and `inf`.
pub fn is_valid_position(x: f32, y: f32) -> bool {
    [x, y]
        .iter()
        .all(|v| v.is_finite() && v.abs() <= MAX_POSITION)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn read_all(mut bytes: &[u8]) -> Vec<Input> {
        let mut inputs = Vec::new();
        while let Ok(Some(input)) = read_input(&mut bytes).await {
            inputs.push(input);
        }
        inputs
    }

    fn line(text: &str) -> Input {
        Input::Line(text.to_string())
    }

    #[tokio::test]
    async fn splits_lines_and_drops_an_unfinished_one() {
        assert_eq!(
            read_all(b"WHO\nLOOK\r\n\nMOVE nor").await,
            vec![line("WHO"), line("LOOK"), line("")]
        );
    }

    #[tokio::test]
    async fn keeps_unicode_and_tabs() {
        assert_eq!(
            read_all("CHAT GLOBAL h\u{e9}llo \u{1F3AE}\tok\n".as_bytes()).await,
            vec![line("CHAT GLOBAL h\u{e9}llo \u{1F3AE}\tok")]
        );
    }

    #[tokio::test]
    async fn rejects_bad_lines_and_reads_the_next_one() {
        assert_eq!(
            read_all(b"A \xff\n\x1b[2J\nA\rB\n\xc2\x9b\nWHO\n").await,
            vec![
                Input::Rejected(Rejection::NotUtf8, 3),
                Input::Rejected(Rejection::ControlCharacter, 4),
                Input::Rejected(Rejection::ControlCharacter, 3),
                Input::Rejected(Rejection::ControlCharacter, 2),
                line("WHO"),
            ]
        );
    }

    #[tokio::test]
    async fn limits_the_length_of_a_line() {
        let max = "x".repeat(MAX_LINE_BYTES);
        for end in ["\n", "\r\n"] {
            assert_eq!(
                read_all(format!("{max}{end}").as_bytes()).await,
                vec![line(&max)]
            );
        }
        for (extra, end) in [(1, "\n"), (1, "\r\n"), (5000, "\n")] {
            let long = "x".repeat(MAX_LINE_BYTES + extra);
            let inputs = read_all(format!("{long}{end}WHO\n").as_bytes()).await;
            assert!(matches!(inputs[0], Input::Rejected(Rejection::TooLong, _)));
            assert_eq!(inputs[1], line("WHO"));
        }
    }

    #[test]
    fn checks_names() {
        for name in [
            "alice",
            "\u{c9}lodie",
            "\u{592a}\u{90ce}",
            "gamer\u{1F3AE}",
            "a-b_c.1",
        ] {
            assert!(is_valid_name(name), "{name}");
        }
        let too_long = "x".repeat(33);
        for name in [
            "",
            "Server",
            "SERVER",
            "a:b",
            "a|b",
            "ali\u{200B}ce",
            "\u{202E}ecila",
            &too_long,
        ] {
            assert!(!is_valid_name(name), "{name:?}");
        }
    }

    #[test]
    fn checks_positions() {
        assert!(is_valid_position(-1000.0, 215.0));
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30] {
            assert!(!is_valid_position(bad, 0.0) && !is_valid_position(0.0, bad));
        }
    }
}
