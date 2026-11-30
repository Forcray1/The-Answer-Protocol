use bevy::prelude::*;

use crate::net::{NetworkSender, ServerMessageEvent};

#[derive(Resource)]
pub struct GameState {
    pub current_room: String,
    pub exits: Vec<String>,
}

impl Default for GameState {
    fn default() -> Self {
        Self {
            current_room: "unknown".to_string(),
            exits: Vec::new(),
        }
    }
}

pub struct GamePlugin;

impl Plugin for GamePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GameState>()
            .add_systems(Update, track_current_room)
            .add_systems(
                OnEnter(crate::AppState::MainMenu),
                reset_game_state_on_logout,
            );
    }
}

/// Back to the login screen: forget the room of the previous session.
fn reset_game_state_on_logout(mut game_state: ResMut<GameState>) {
    *game_state = GameState::default();
}

/// Room entered according to a server line, without its `loc.` prefix: the reply to MOVE
/// (`OK room=<id>`) or a move decided by the server, such as a death (`EVT ROOM MOVED <id>`).
pub fn entered_room(line: &str) -> Option<&str> {
    let id = line
        .strip_prefix("OK room=")
        .or_else(|| line.strip_prefix("EVT ROOM MOVED "))?
        .split_whitespace()
        .next()?;
    Some(room_name(id)).filter(|room| is_safe_room_name(room))
}

fn room_name(id: &str) -> &str {
    id.strip_prefix("loc.").unwrap_or(id)
}

/// Room ids choose the folder of the map: an id from another server must not leave it.
fn is_safe_room_name(room: &str) -> bool {
    !room.contains(['/', '\\']) && !room.contains("..")
}

/// Value of `key` in an `EVT SESSION skin=... name=... room=... pos=...` line.
pub fn session_field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    line.strip_prefix("EVT SESSION ")?
        .split_whitespace()
        .find_map(|token| token.strip_prefix(key)?.strip_prefix('='))
        .filter(|value| !value.is_empty())
}

/// Reads the reply to LOOK (`OK { "room": {...}, ... }`): room name and exits.
pub fn parse_look(line: &str) -> Option<(String, Vec<String>)> {
    let reply: serde_json::Value = serde_json::from_str(line.strip_prefix("OK ")?).ok()?;
    let room = reply.get("room")?;
    let id = room.get("id")?.as_str()?;
    let exits = room.get("exits")?.as_object()?.keys().cloned().collect();
    let room = Some(room_name(id)).filter(|room| is_safe_room_name(room))?;
    Some((room.to_string(), exits))
}

/// Follows the current room. LOOK is sent on login and in every new room: its reply is the
/// standard way to learn the exits.
fn track_current_room(
    mut events: EventReader<ServerMessageEvent>,
    mut game_state: ResMut<GameState>,
    sender: Option<Res<NetworkSender>>,
) {
    for ev in events.read() {
        let msg = &ev.0;

        if let Some((room, exits)) = parse_look(msg) {
            game_state.current_room = room;
            game_state.exits = exits;
            continue;
        }
        if let Some(room) = entered_room(msg).or_else(|| session_field(msg, "room")) {
            if game_state.current_room != room {
                game_state.current_room = room.to_string();
                game_state.exits.clear();
                println!("[GAME] Current room: {}", game_state.current_room);
            }
        } else if msg != "OK connected" {
            continue;
        }
        if let Some(sender) = &sender {
            let _ = sender.0.send("LOOK\n".to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_rfc_look_reply() {
        let line = r#"OK { "room": { "id": "loc.bakery", "name": "Village Bakery", "description": "Warm.", "exits": {"south": "loc.square"} }, "players": ["alice"], "items": ["item.herbs"], "npcs": [] }"#;
        assert_eq!(
            parse_look(line),
            Some(("bakery".to_string(), vec!["south".to_string()]))
        );
        assert_eq!(parse_look(r#"OK {"room":["alice"],"server":2}"#), None);
        assert_eq!(parse_look("OK connected"), None);
    }

    #[test]
    fn reads_room_changes() {
        assert_eq!(entered_room("OK room=loc.City"), Some("City"));
        assert_eq!(
            entered_room("EVT ROOM MOVED loc.Start_oasis"),
            Some("Start_oasis")
        );
        assert_eq!(entered_room("OK"), None);
        assert_eq!(entered_room("OK room=loc.../../etc"), None);
    }

    #[test]
    fn reads_session_fields() {
        let line = "EVT SESSION skin=default name=alice room=City pos=1,2";
        assert_eq!(session_field(line, "name"), Some("alice"));
        assert_eq!(session_field(line, "pos"), Some("1,2"));
        assert_eq!(session_field(line, "nope"), None);
    }
}
