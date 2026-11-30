//! One task per TCP client: reads command lines, answers them and forwards broadcast events.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use socket2::{SockRef, TcpKeepalive};
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::TcpStream;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::broadcast::{Receiver, Sender};
use tokio::sync::{mpsc, Mutex};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::commands::GameCommand;
use crate::events::{player_count_event, to_all, to_room, GlobalEvent};
use crate::handlers::{process_command, process_connect, remove_group_member, save_player_to_db};
use crate::input::{read_input, Input, Rejection};
use crate::logging::{log_event, log_response, log_warn, redact_command};
use crate::state::ServerState;
use crate::world::WorldData;
use crate::DbPool;

/// Lines received from one client and not handled yet.
const INPUT_QUEUE: usize = 64;

/// A client that does not read what we send for this long is considered gone.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// A machine that vanished (unplugged, asleep) is detected after about
/// `KEEPALIVE_IDLE + KEEPALIVE_INTERVAL * KEEPALIVE_RETRIES` = 30 seconds.
const KEEPALIVE_IDLE: Duration = Duration::from_secs(15);
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(5);
const KEEPALIVE_RETRIES: u32 = 3;

/// Why a connection ends: the `reason` logged with `DISCONNECT`.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Disconnect {
    /// The client sent `QUIT`.
    Quit,
    /// The client closed the connection or cannot be reached any more.
    ConnectionLost,
    /// Nothing can be written to the client.
    SendFailed,
    /// The server is stopping.
    ServerClosed,
}

impl Disconnect {
    fn reason(self) -> &'static str {
        match self {
            Disconnect::Quit => "QUIT",
            Disconnect::ConnectionLost => "connection_lost",
            Disconnect::SendFailed => "send_failed",
            Disconnect::ServerClosed => "server_closed",
        }
    }

    /// End of the global chat line ("alice left the world.").
    fn chat_suffix(self) -> &'static str {
        match self {
            Disconnect::Quit => "left the world.",
            _ => "lost connection.",
        }
    }
}

/// Asks the system to notice a peer that disappeared without closing its connection.
/// Best effort: the connection still works if an option is not supported.
fn detect_dead_peer(socket: &TcpStream) {
    let socket = SockRef::from(socket);
    let keepalive = TcpKeepalive::new()
        .with_time(KEEPALIVE_IDLE)
        .with_interval(KEEPALIVE_INTERVAL)
        .with_retries(KEEPALIVE_RETRIES);
    if let Err(e) = socket.set_tcp_keepalive(&keepalive) {
        log_warn(
            "NETWORK",
            "server",
            json!({"keepalive_not_set": e.to_string()}),
        );
    }
    // Keepalive does not run while data waits to be acknowledged: this covers that case.
    #[cfg(target_os = "linux")]
    if let Err(e) = socket.set_tcp_user_timeout(Some(
        KEEPALIVE_IDLE + KEEPALIVE_INTERVAL * KEEPALIVE_RETRIES,
    )) {
        log_warn(
            "NETWORK",
            "server",
            json!({"user_timeout_not_set": e.to_string()}),
        );
    }
}

/// Writes to the client, giving up if it stopped reading.
async fn send(writer: &mut OwnedWriteHalf, message: &str) -> Result<(), Disconnect> {
    match timeout(WRITE_TIMEOUT, writer.write_all(message.as_bytes())).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(_)) | Err(_) => Err(Disconnect::SendFailed),
    }
}

/// Logs `ABUSE_PATTERN` when one IP opens 5+ connections within 10 seconds.
pub fn note_connection(recent: &mut HashMap<String, VecDeque<Instant>>, ip: &str, now: Instant) {
    let entries = recent.entry(ip.to_string()).or_default();
    while entries
        .front()
        .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(10))
    {
        entries.pop_front();
    }
    entries.push_back(now);
    if entries.len() >= 5 {
        log_warn(
            "ABUSE_PATTERN",
            ip,
            json!({
                "type": "rapid_connections",
                "count": entries.len(),
                "window_seconds": 10
            }),
        );
    }
}

/// Reads lines in a background task so that `select!` below never cancels a half-read line.
/// The queue is bounded: a client that floods us waits instead of filling our memory.
fn spawn_line_reader(reader: OwnedReadHalf) -> (mpsc::Receiver<Input>, JoinHandle<()>) {
    let (input_tx, input_rx) = mpsc::channel::<Input>(INPUT_QUEUE);
    let mut reader = BufReader::new(reader);
    let task = tokio::spawn(async move {
        while let Ok(Some(input)) = read_input(&mut reader).await {
            if input_tx.send(input).await.is_err() {
                break;
            }
        }
    });
    (input_rx, task)
}

/// Logs `ABUSE_PATTERN` when a client sends 25+ commands within 2 seconds (at most every 5 s).
fn note_command(
    recent: &mut VecDeque<Instant>,
    last_flood_log: &mut Option<Instant>,
    player: Option<&str>,
    addr: SocketAddr,
) {
    let now = Instant::now();
    while recent
        .front()
        .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(2))
    {
        recent.pop_front();
    }
    recent.push_back(now);
    let should_log = recent.len() >= 25
        && last_flood_log.is_none_or(|t| now.duration_since(t) > Duration::from_secs(5));
    if should_log {
        log_warn(
            "ABUSE_PATTERN",
            player.unwrap_or("anonymous"),
            json!({
                "type": "command_flooding",
                "addr": addr.to_string(),
                "commands_in_2s": recent.len()
            }),
        );
        *last_flood_log = Some(now);
    }
}

/// Saves the player, removes it (from the world and from its group) and tells the others.
/// It is saved first: its name is free as soon as it is removed, and a client that comes back
/// at once must not load older data.
/// Does nothing if the connection never got past `CONNECT`.
async fn disconnect(
    addr: SocketAddr,
    cause: Disconnect,
    state: &Mutex<ServerState>,
    pool: &DbPool,
    tx: &Sender<GlobalEvent>,
) {
    let leaving = state.lock().await.players.get(&addr).cloned();
    if let Some(player) = &leaving {
        save_player_to_db(pool, player).await;
    }
    let (removed_player, player_count) = {
        let mut guard = state.lock().await;
        let removed = guard.remove_player(addr);
        if let Some(player) = &removed {
            if let Some(gid) = &player.group {
                remove_group_member(gid, &player.username, &mut guard, tx);
            }
        }
        (removed, guard.players.len())
    };
    let Some(player) = removed_player else {
        return;
    };
    log_event(
        "DISCONNECT",
        &player.username,
        json!({
            "ip": addr.ip().to_string(),
            "port": addr.port(),
            "reason": cause.reason(),
            "room": player.current_room.as_str(),
        }),
    );
    to_room(
        tx,
        Some(addr),
        format!("EVT ROOM PRESENCE LEAVE {}\n", player.username),
        player.current_room.clone(),
    );
    to_all(
        tx,
        Some(addr),
        format!(
            "EVT GLOBAL CHAT Server {} {}\n",
            player.username,
            cause.chat_suffix()
        ),
    );
    to_all(tx, Some(addr), player_count_event(player_count));
}

/// Does this connection have to receive a broadcast event?
/// `target_player` wins over `target_room`, which wins over `target_group`.
async fn wants_event(event: &GlobalEvent, addr: SocketAddr, state: &Mutex<ServerState>) -> bool {
    if event.sender_addr == Some(addr) {
        return false;
    }
    if let Some(target) = &event.target_player {
        return addr == *target;
    }
    if let Some(target) = &event.target_room {
        let guard = state.lock().await;
        return guard
            .players
            .get(&addr)
            .is_some_and(|p| &p.current_room == target);
    }
    if let Some(target) = &event.target_group {
        let guard = state.lock().await;
        return guard
            .players
            .get(&addr)
            .is_some_and(|p| p.group.as_ref() == Some(target));
    }
    true
}

/// Logs a refused line and returns the error to send. Its content is never logged: it may
/// hold a password, and escape sequences would reach whoever reads the log.
fn refuse_line(
    rejection: Rejection,
    bytes: usize,
    player_name: Option<&str>,
    addr: SocketAddr,
) -> String {
    let error = rejection.error().to_string();
    log_warn(
        "INVALID_INPUT",
        player_name.unwrap_or("anonymous"),
        json!({
            "addr": addr.to_string(),
            "reason": rejection.reason(),
            "bytes": bytes,
            "response": error,
        }),
    );
    error
}

/// Parses and runs one command line. Returns the reply and whether the client quits.
async fn run_line(
    line: &str,
    player_name: Option<&str>,
    addr: SocketAddr,
    state: &Arc<Mutex<ServerState>>,
    world: &WorldData,
    tx: &Sender<GlobalEvent>,
    pool: &DbPool,
) -> (String, bool) {
    let command = GameCommand::parse(line);
    // Never log the line itself: CONNECT carries a password.
    let logged_line = redact_command(line);
    let player = player_name.unwrap_or("anonymous");
    // Position updates come several times per second: they are only counted.
    let quiet = matches!(command, GameCommand::Pos { .. });
    if !quiet {
        log_event(
            "COMMAND",
            player,
            json!({"addr": addr.to_string(), "raw": logged_line}),
        );
    }
    let (response, should_quit) = match command {
        GameCommand::Connect { username, password } => {
            let response = process_connect(addr, username, password, state, world, tx, pool).await;
            (response, false)
        }
        other => {
            let mut guard = state.lock().await;
            process_command(addr, other, &mut guard, world, tx)
        }
    };
    if !quiet {
        log_response(player, &logged_line, &response);
    }
    (response, should_quit)
}

pub async fn handle_client(
    socket: TcpStream,
    addr: SocketAddr,
    state: Arc<Mutex<ServerState>>,
    world: Arc<WorldData>,
    tx: Arc<Sender<GlobalEvent>>,
    pool: DbPool,
    rx: Receiver<GlobalEvent>,
) {
    // Send small messages right away instead of letting TCP group them.
    let _ = socket.set_nodelay(true);
    detect_dead_peer(&socket);
    let opened_at = Instant::now();
    log_event(
        "CONNECTION_OPENED",
        "anonymous",
        json!({"ip": addr.ip().to_string(), "port": addr.port()}),
    );
    let (reader, writer) = socket.into_split();
    let (input_rx, reader_task) = spawn_line_reader(reader);

    // Whatever ends the session, the player is always removed: no ghost stays in the world.
    let mut lines = 0;
    let cause = run_session(
        addr, &state, &world, &tx, &pool, writer, input_rx, rx, &mut lines,
    )
    .await;
    disconnect(addr, cause, &state, &pool, &tx).await;
    reader_task.abort();
    log_event(
        "CONNECTION_CLOSED",
        "anonymous",
        json!({
            "ip": addr.ip().to_string(),
            "port": addr.port(),
            "reason": cause.reason(),
            "lines_received": lines,
            "duration_seconds": opened_at.elapsed().as_secs(),
        }),
    );
}

/// Serves one client until its connection ends, and returns why it ended.
/// `lines` counts the lines received.
#[allow(clippy::too_many_arguments)]
async fn run_session(
    addr: SocketAddr,
    state: &Arc<Mutex<ServerState>>,
    world: &WorldData,
    tx: &Sender<GlobalEvent>,
    pool: &DbPool,
    mut writer: OwnedWriteHalf,
    mut input_rx: mpsc::Receiver<Input>,
    mut rx: Receiver<GlobalEvent>,
    lines: &mut u64,
) -> Disconnect {
    let mut recent_commands: VecDeque<Instant> = VecDeque::new();
    let mut last_flood_log: Option<Instant> = None;

    if let Err(cause) = send(&mut writer, "OK hello proto=1\n").await {
        return cause;
    }

    loop {
        tokio::select! {
            maybe_input = input_rx.recv() => {
                let Some(input) = maybe_input else {
                    return Disconnect::ConnectionLost;
                };
                *lines += 1;

                let player_name = {
                    let guard = state.lock().await;
                    guard.players.get(&addr).map(|p| p.username.clone())
                };
                note_command(&mut recent_commands, &mut last_flood_log, player_name.as_deref(), addr);

                let (response, should_quit) = match input {
                    Input::Line(line) => {
                        run_line(&line, player_name.as_deref(), addr, state, world, tx, pool).await
                    }
                    Input::Rejected(rejection, bytes) => {
                        let error = refuse_line(rejection, bytes, player_name.as_deref(), addr);
                        (error, false)
                    }
                };

                let sent = send(&mut writer, &response).await;
                if should_quit {
                    return Disconnect::Quit;
                }
                if let Err(cause) = sent {
                    return cause;
                }
            }
            received = rx.recv() => {
                match received {
                    Ok(event) => {
                        if wants_event(&event, addr, state).await {
                            if let Err(cause) = send(&mut writer, &event.message).await {
                                return cause;
                            }
                        }
                    }
                    // Too far behind: skip what was lost and keep listening.
                    Err(RecvError::Lagged(missed)) => {
                        log_warn(
                            "EVENTS_LOST",
                            "server",
                            json!({"addr": addr.to_string(), "missed": missed}),
                        );
                    }
                    Err(RecvError::Closed) => return Disconnect::ServerClosed,
                }
            }
        }
    }
}
