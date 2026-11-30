//! `LOOK`, `POS` and `MOVE`.

use serde_json::json;
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use tokio::sync::broadcast::Sender;

use domain::{CombatState, Direction, ItemId};

use crate::errors;
use crate::events::{to_room, GlobalEvent};
use crate::handlers::quest_core::quest_item_collected;
use crate::handlers::wire::{presence_roster_line, room_snapshot, wire_room_id};
use crate::logging::log_event;
use crate::state::ServerState;
use crate::world::WorldData;

pub(crate) fn handle_look(addr: SocketAddr, state: &ServerState, world: &WorldData) -> String {
    let Some(player) = state.players.get(&addr) else {
        return errors::NOT_CONNECTED.to_string();
    };
    let Some(loc) = world.world.locations.get(&player.current_room) else {
        return errors::INTERNAL_ERROR.to_string();
    };

    // Items on the ground (quest items already collected by this player are hidden).
    let items: Vec<String> = state
        .room_items
        .get(&player.current_room)
        .map(|ground| {
            ground
                .iter()
                .filter(|ri| {
                    world.item_by_id(&ri.item_id).is_some()
                        && !quest_item_collected(player, ri, world)
                })
                .map(|ri| ri.item_id.to_string())
                .collect()
        })
        .unwrap_or_default();

    let npcs: Vec<String> = state
        .room_npcs
        .get(&player.current_room)
        .map(|ids| ids.iter().map(|id| id.to_string()).collect())
        .unwrap_or_default();

    let players: Vec<&str> = state
        .players
        .values()
        .filter(|p| p.current_room == player.current_room)
        .map(|p| p.username.as_str())
        .collect();

    let exits: BTreeMap<&str, String> = loc
        .exits
        .iter()
        .map(|(direction, room)| (direction.as_str(), wire_room_id(room)))
        .collect();

    // RFC 42TAP: OK { "room": {...}, "players": [...], "items": [...], "npcs": [...] }
    let reply = json!({
        "room": {
            "id": wire_room_id(&player.current_room),
            "name": loc.name,
            "description": loc.description,
            "exits": exits,
        },
        "players": players,
        "items": items,
        "npcs": npcs,
    });
    format!("OK {}\n", reply)
}

pub(crate) fn handle_pos(
    addr: SocketAddr,
    x: f32,
    y: f32,
    state: &mut ServerState,
    tx: &Sender<GlobalEvent>,
) -> String {
    if let Some(player) = state.players.get_mut(&addr) {
        player.pos_x = x;
        player.pos_y = y;
        let room = player.current_room.clone();
        let name = player.username.clone();
        to_room(
            tx,
            Some(addr),
            format!("EVT ROOM POS {} {} {}\n", name, x as i64, y as i64),
            room,
        );
    }
    String::new()
}

pub(crate) fn handle_move(
    addr: SocketAddr,
    dir: String,
    state: &mut ServerState,
    world: &WorldData,
    tx: &Sender<GlobalEvent>,
) -> String {
    let (old_room, next_room, username, skin, px, py) = {
        let Some(player) = state.players.get_mut(&addr) else {
            return errors::NOT_CONNECTED.to_string();
        };
        if player
            .last_move
            .is_some_and(|last| last.elapsed() < Duration::from_millis(500))
        {
            return errors::MOVE_COOLDOWN.to_string();
        }
        let direction = match Direction::parse(&dir) {
            Some(d) => d,
            None => return errors::NO_EXIT.to_string(),
        };
        let next_room = match world.world.locations.get(&player.current_room) {
            Some(loc) => match loc.exits.get(&direction) {
                Some(n) => n.clone(),
                None => return errors::NO_EXIT.to_string(),
            },
            None => return errors::INTERNAL_ERROR.to_string(),
        };

        if player.current_room.as_str() == "Castle"
            && direction == Direction::East
            && next_room.as_str() == "Temple1"
            && !player.inventory.contains(&ItemId::from("temple_pass"))
        {
            return errors::EXIT_LOCKED.to_string();
        }

        let old_room = player.current_room.clone();
        let username = player.username.clone();
        let skin = player.skin.clone();
        let (px, py) = (player.pos_x, player.pos_y);
        player.current_room = next_room.clone();
        player.last_move = Some(Instant::now());
        // Leaving the room ends the fight.
        player.combat = CombatState::Idle;
        player.stunned_turns = 0;
        state.active_combats.remove(&addr);
        (old_room, next_room, username, skin, px, py)
    };

    log_event(
        "MOVE",
        &username,
        json!({"from": old_room.as_str(), "to": next_room.as_str()}),
    );
    to_room(
        tx,
        Some(addr),
        format!("EVT ROOM PRESENCE LEAVE {}\n", username),
        old_room.clone(),
    );
    to_room(
        tx,
        Some(addr),
        format!("EVT ROOM PRESENCE ENTER {}\n", username),
        next_room.clone(),
    );
    to_room(
        tx,
        Some(addr),
        presence_roster_line(&username, &skin, px as i64, py as i64),
        next_room.clone(),
    );
    format!(
        "OK room={}\n{}",
        wire_room_id(&next_room),
        room_snapshot(addr, &next_room, state, world)
    )
}
