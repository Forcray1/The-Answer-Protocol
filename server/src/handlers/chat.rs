//! `CHAT`, `WHO` and `STATUS`.

use serde_json::json;
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use tokio::sync::broadcast::Sender;

use domain::{CombatState, RoomId};

use crate::errors;
use crate::events::{to_all, to_room, GlobalEvent};
use crate::handlers::wire::wire_room_id;
use crate::state::ServerState;

pub(crate) fn handle_chat(
    addr: SocketAddr,
    channel: String,
    message: String,
    state: &mut ServerState,
    tx: &Sender<GlobalEvent>,
) -> String {
    let mut on_cooldown = false;
    let mut current_room = String::new();
    if let Some(player) = state.players.get(&addr) {
        if player
            .last_chat
            .is_some_and(|last| last.elapsed() < Duration::from_millis(2000))
        {
            on_cooldown = true;
        } else {
            current_room = player.current_room.as_str().to_string();
        }
    }
    if on_cooldown {
        return errors::CHAT_COOLDOWN.to_string();
    }
    if let Some(player) = state.players.get_mut(&addr) {
        player.last_chat = Some(Instant::now());
        let username = player.username.clone();
        let mut group_id_opt = None;
        if channel.as_str() == "GROUP" {
            group_id_opt = player.group.clone();
            if group_id_opt.is_none() {
                return errors::NOT_IN_GROUP.to_string();
            }
        }

        match channel.as_str() {
            "GLOBAL" => {
                to_all(
                    tx,
                    None,
                    format!("EVT GLOBAL CHAT {} {}\n", username, message),
                );
                "OK\n".to_string()
            }
            "ROOM" => {
                to_room(
                    tx,
                    None,
                    format!("EVT ROOM CHAT {} {}\n", username, message),
                    RoomId::from(current_room.as_str()),
                );
                "OK\n".to_string()
            }
            "GROUP" => {
                let _ = tx.send(GlobalEvent {
                    sender_addr: None,
                    message: format!("EVT GROUP CHAT {} {}\n", username, message),
                    target_room: None,
                    target_group: group_id_opt,
                    target_player: None,
                });
                "OK\n".to_string()
            }
            _ => errors::UNKNOWN_SCOPE.to_string(),
        }
    } else {
        errors::NOT_CONNECTED.to_string()
    }
}

pub(crate) fn handle_who(addr: SocketAddr, state: &ServerState) -> String {
    let total_serveur = state.players.len();
    let Some(current_player) = state.players.get(&addr) else {
        return errors::NOT_CONNECTED.to_string();
    };
    let players_in_room: Vec<&str> = state
        .players
        .values()
        .filter(|p| p.current_room == current_player.current_room)
        .map(|p| p.username.as_str())
        .collect();
    // RFC 42TAP: OK { "room": ["alice", "bob"], "server": 5 }
    format!(
        "OK {}\n",
        json!({ "room": players_in_room, "server": total_serveur })
    )
}

pub(crate) fn handle_status(addr: SocketAddr, state: &ServerState) -> String {
    let Some(player) = state.players.get(&addr) else {
        return errors::NOT_CONNECTED.to_string();
    };
    let status = match player.combat {
        CombatState::InCombat { .. } => "combat",
        _ if player.hp * 2 <= player.max_hp => "injured",
        _ => "healthy",
    };
    let reply = json!({
        "hp": player.hp,
        "max_hp": player.max_hp,
        "status": status,
        "level": player.level,
        "xp": player.xp_bar.current,
        "xp_next": player.xp_bar.requiered,
        "gold": player.money,
        "room": wire_room_id(&player.current_room),
    });
    format!("OK {}\n", reply)
}
