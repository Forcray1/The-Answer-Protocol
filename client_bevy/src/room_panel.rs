//! Room panel (R key): what LOOK says about the room, with a button per possible action.
//!
//! It only relies on standard RFC replies (LOOK, WHO, STATUS, INVENTORY...), so it works with
//! any server. Our own events, when the server sends them, only add display names and
//! refresh it sooner.

use std::collections::{HashMap, HashSet};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};
use serde_json::Value;

use crate::AppState;
use crate::board_quest_ui::BoardQuestState;
use crate::combat::{CombatResource, CombatTransitionPhase};
use crate::command_menu::CommandMenuState;
use crate::game::GameState;
use crate::interaction::DialogueState;
use crate::loading::{RoomTransition, RoomTransitionRequest, TransitionPhase};
use crate::net::{NetworkSender, ServerMessageEvent};
use crate::player::arrival_point;
use crate::shop::ShopState;
use crate::ui::{ChatConsole, InventoryState, QuestState};

const PANEL_KEY: KeyCode = KeyCode::KeyR;
/// Delay before LOOK is sent again after a change: several events often come together.
const REFRESH_DELAY: f32 = 0.25;
/// A server without our events does not announce every change: ask again regularly.
const POLL_INTERVAL: f32 = 3.0;
/// How long (seconds) after a click the answer of the server is shown in the panel.
const REPLY_WINDOW: f32 = 1.5;

pub struct RoomPanelPlugin;

impl Plugin for RoomPanelPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(RoomPanel {
            open: true,
            ..default()
        })
        .add_systems(Update, read_server_lines)
        .add_systems(
            Update,
            (toggle_panel, refresh_panel, draw_panel)
                .chain()
                .run_if(in_state(AppState::InGame)),
        );
    }
}

#[derive(Debug, Default, PartialEq)]
struct Room {
    id: String,
    name: String,
    description: String,
    /// Direction and id of the room it leads to.
    exits: Vec<(String, String)>,
    players: Vec<String>,
    items: Vec<String>,
    npcs: Vec<String>,
}

#[derive(Resource, Default)]
pub struct RoomPanel {
    open: bool,
    room: Room,
    inventory: Vec<String>,
    server_players: Option<u64>,
    /// "80/100 (healthy)"
    health: String,
    /// The server sends our extension events.
    native: bool,
    /// Display names and hostile NPCs, learnt from our extension events.
    names: HashMap<String, String>,
    enemies: HashSet<String>,
    friends: HashSet<String>,
    /// Commands to send as soon as possible.
    wanted: Vec<&'static str>,
    /// Seconds before the next LOOK, when something changed.
    look_in: Option<f32>,
    poll_in: f32,
    awaiting_inventory: bool,
    /// Last answer to a click, and until when an answer is expected.
    reply: String,
    reply_until: f32,
}

impl RoomPanel {
    /// Is this our own server, with its extensions?
    pub fn is_native(&self) -> bool {
        self.native
    }

    fn name_of(&self, id: &str) -> String {
        self.names
            .get(id)
            .cloned()
            .unwrap_or_else(|| id.to_string())
    }

    fn want(&mut self, command: &'static str) {
        if !self.wanted.contains(&command) {
            self.wanted.push(command);
        }
    }

    fn look_soon(&mut self) {
        self.look_in.get_or_insert(REFRESH_DELAY);
    }

    /// Updates the panel with one line of the server.
    fn apply(&mut self, line: &str) {
        if line == "OK connected" {
            *self = RoomPanel {
                open: self.open,
                poll_in: POLL_INTERVAL,
                ..default()
            };
            self.look_soon();
            for command in ["INVENTORY", "STATUS", "WHO"] {
                self.want(command);
            }
        } else if let Some(reply) = line.strip_prefix("OK ") {
            self.apply_reply(reply);
        } else if let Some(event) = line.strip_prefix("EVT ") {
            self.apply_event(event);
        }
    }

    fn apply_reply(&mut self, reply: &str) {
        if reply.starts_with("taken=") || reply.starts_with("dropped=") {
            self.look_soon();
            self.want("INVENTORY");
            return;
        }
        // RFC form of WHO: OK players=<count>
        if let Some(count) = reply.strip_prefix("players=") {
            self.server_players = count.trim().parse().ok();
            return;
        }
        let Ok(json) = serde_json::from_str::<Value>(reply) else {
            return;
        };
        if let Some(room) = read_room(&json) {
            self.room = room;
            self.look_in = None;
        } else if let Some(count) = json.get("server").and_then(Value::as_u64) {
            self.server_players = Some(count);
        } else if let (Some(hp), Some(max)) = (int(&json, "hp"), int(&json, "max_hp")) {
            let status = json.get("status").and_then(Value::as_str).unwrap_or("?");
            self.health = format!("{hp}/{max} ({status})");
        } else if json.get("attacker_hp").is_some() {
            self.want("STATUS");
            self.look_soon();
        } else if self.awaiting_inventory
            && let Some(items) = json.as_array()
            && items.iter().all(Value::is_string)
        {
            self.awaiting_inventory = false;
            self.inventory = strings(&json);
        }
    }

    fn apply_event(&mut self, event: &str) {
        let words: Vec<&str> = event.split_whitespace().collect();
        match words.as_slice() {
            ["SESSION", ..] => self.native = true,
            ["STATS", players] => {
                if let Some(count) = players.strip_prefix("players=") {
                    self.server_players = count.parse().ok();
                }
            }
            ["ROOM", "PRESENCE", "ENTER" | "LEAVE", ..]
            | ["ROOM", "ITEM_DESPAWN" | "MOB_DESPAWN" | "MOVED", ..] => {
                self.look_soon();
            }
            ["ROOM", "ITEM_SPAWN", id, name, ..] => {
                self.names.insert(id.to_string(), name.replace('_', " "));
                self.look_soon();
            }
            // MOB_SPAWN <id> <sprite> <x> <y> <hp> <max_hp> <scale> <name> <role>
            ["ROOM", "MOB_SPAWN", id, _, _, _, _, _, _, name, role] => {
                self.names.insert(id.to_string(), name.replace('_', " "));
                let kind = if *role == "enemy" {
                    &mut self.enemies
                } else {
                    &mut self.friends
                };
                kind.insert(id.to_string());
                self.look_soon();
            }
            ["ROOM", "BOARD_SPAWN", id, ..] => {
                self.friends.insert(id.to_string());
                self.look_soon();
            }
            ["INV_DATA", ..] => {
                // <id>:<count>:<slot>:<name>:...|... It replaces an INVENTORY request: our
                // server also sends it in the reply to INVENTORY.
                self.inventory.clear();
                for entry in event.trim_start_matches("INV_DATA ").split('|') {
                    let fields: Vec<&str> = entry.split(':').collect();
                    let [id, count, _, name, ..] = fields.as_slice() else {
                        continue;
                    };
                    self.names.insert(id.to_string(), name.to_string());
                    let count = count.parse().unwrap_or(1);
                    self.inventory
                        .extend(std::iter::repeat_n(id.to_string(), count));
                }
                self.inventory.sort();
            }
            ["PLAYER_STATS", hp, max, ..] => {
                let status = self.health.split_once(' ').map(|(_, s)| s.to_string());
                self.health = format!("{hp}/{max} {}", status.unwrap_or_default());
            }
            ["COMBAT", "END", ..] => self.want("STATUS"),
            _ => {}
        }
    }

    /// Text of the answer to a click: the dialogue of TALK, or the line itself.
    fn read_answer(line: &str) -> Option<String> {
        if line.starts_with("ERR ") {
            return Some(line.to_string());
        }
        let reply = line.strip_prefix("OK")?.trim();
        let Ok(json) = serde_json::from_str::<Value>(reply) else {
            let text = if reply.is_empty() { line } else { reply };
            return Some(text.to_string());
        };
        // Refreshes of the panel itself are not an answer to a click.
        if json.is_array() || read_room(&json).is_some() || json.get("max_hp").is_some() {
            return None;
        }
        let text = |key: &str| json.get(key).and_then(Value::as_str);
        if let Some(dialogue) = text("dialogue") {
            return Some(format!("{}: {}", text("npc").unwrap_or("?"), dialogue));
        }
        if let (Some(damage), Some(left)) = (int(&json, "damage"), int(&json, "target_hp")) {
            let status = text("status").unwrap_or("?");
            return Some(format!("{damage} damage, target {left} HP ({status})"));
        }
        if let Some(description) = text("description") {
            let status = text("status").unwrap_or("?");
            return Some(format!("Quest ({status}): {description}"));
        }
        Some(reply.to_string())
    }
}

fn int(json: &Value, key: &str) -> Option<i64> {
    json.get(key)?.as_i64()
}

fn strings(json: &Value) -> Vec<String> {
    json.as_array()
        .into_iter()
        .flatten()
        .filter_map(|value| value.as_str().map(str::to_string))
        .collect()
}

/// Reads the JSON of a LOOK reply.
fn read_room(json: &Value) -> Option<Room> {
    let room = json.get("room")?;
    let text = |key: &str| room.get(key).and_then(Value::as_str).unwrap_or_default();
    let list = |key: &str| json.get(key).map(strings).unwrap_or_default();
    let exits = room.get("exits")?.as_object()?;
    let mut players = list("players");
    players.sort();
    Some(Room {
        id: room.get("id")?.as_str()?.to_string(),
        name: text("name").to_string(),
        description: text("description").to_string(),
        exits: exits
            .iter()
            .map(|(direction, id)| (direction.clone(), id.as_str().unwrap_or("?").to_string()))
            .collect(),
        players,
        items: list("items"),
        npcs: list("npcs"),
    })
}

fn read_server_lines(
    mut events: EventReader<ServerMessageEvent>,
    mut panel: ResMut<RoomPanel>,
    time: Res<Time>,
) {
    for event in events.read() {
        panel.apply(&event.0);
        if time.elapsed_seconds() <= panel.reply_until
            && let Some(answer) = RoomPanel::read_answer(&event.0)
        {
            panel.reply = answer;
            panel.reply_until = 0.0;
        }
    }
}

fn toggle_panel(
    keys: Res<ButtonInput<KeyCode>>,
    console: Res<ChatConsole>,
    mut panel: ResMut<RoomPanel>,
) {
    if keys.just_pressed(PANEL_KEY) && !console.open && !console.terminal_open {
        panel.open = !panel.open;
    }
}

/// Sends the commands that keep the panel up to date.
fn refresh_panel(time: Res<Time>, sender: Res<NetworkSender>, mut panel: ResMut<RoomPanel>) {
    let dt = time.delta_seconds();
    if let Some(delay) = panel.look_in {
        panel.look_in = Some(delay - dt).filter(|left| *left > 0.0);
        if panel.look_in.is_none() {
            panel.want("LOOK");
        }
    }
    if !panel.native {
        panel.poll_in -= dt;
        if panel.poll_in <= 0.0 {
            panel.poll_in = POLL_INTERVAL;
            for command in ["LOOK", "STATUS", "WHO"] {
                panel.want(command);
            }
        }
    }
    for command in std::mem::take(&mut panel.wanted) {
        panel.awaiting_inventory |= command == "INVENTORY";
        let _ = sender.0.send(format!("{command}\n"));
    }
}

/// The screens and states that hide the panel or forbid to move.
#[derive(SystemParam)]
struct OtherScreens<'w> {
    console: Res<'w, ChatConsole>,
    combat: Res<'w, CombatResource>,
    inventory: Res<'w, InventoryState>,
    quests: Res<'w, QuestState>,
    menu: Res<'w, CommandMenuState>,
    shop: Res<'w, ShopState>,
    board: Res<'w, BoardQuestState>,
    dialogue: Res<'w, DialogueState>,
    transition: Res<'w, RoomTransition>,
}

impl OtherScreens<'_> {
    fn fighting(&self) -> bool {
        self.combat.in_combat || self.combat.phase != CombatTransitionPhase::None
    }

    fn hide_panel(&self) -> bool {
        self.fighting()
            || self.console.terminal_open
            || self.inventory.open
            || self.quests.open
            || self.menu.open
            || self.shop.open
            || self.board.open
    }

    fn can_move(&self) -> bool {
        !self.fighting()
            && !self.dialogue.is_active()
            && self.transition.phase == TransitionPhase::None
    }
}

enum Action {
    Send(String),
    Move(String),
}

fn draw_panel(
    mut contexts: EguiContexts,
    mut panel: ResMut<RoomPanel>,
    screens: OtherScreens,
    game_state: Res<GameState>,
    sender: Res<NetworkSender>,
    time: Res<Time>,
    mut moves: EventWriter<RoomTransitionRequest>,
) {
    let Some(ctx) = contexts.try_ctx_mut() else {
        return;
    };
    // The keyboard plays the game: never let a key press a button of the panel.
    ctx.memory_mut(|memory| {
        if let Some(id) = memory.focused() {
            memory.surrender_focus(id);
        }
    });
    if !panel.open || screens.hide_panel() {
        return;
    }

    let mut actions = Vec::new();
    egui::Window::new("Room (R)")
        .anchor(egui::Align2::RIGHT_TOP, [-12.0, 12.0])
        .default_width(270.0)
        .resizable(false)
        .show(ctx, |ui| draw_contents(ui, &panel, &mut actions));

    for action in actions {
        match action {
            Action::Send(command) => {
                let _ = sender.0.send(format!("{command}\n"));
                panel.reply.clear();
                panel.reply_until = time.elapsed_seconds() + REPLY_WINDOW;
            }
            Action::Move(direction) if screens.can_move() => {
                moves.send(RoomTransitionRequest {
                    arrival_point: arrival_point(&game_state.current_room, &direction),
                    direction,
                });
            }
            Action::Move(_) => panel.reply = "You cannot move right now.".to_string(),
        }
    }
}

fn draw_contents(ui: &mut egui::Ui, panel: &RoomPanel, actions: &mut Vec<Action>) {
    let room = &panel.room;
    ui.set_width(270.0);
    ui.heading(&room.name);
    ui.small(&room.id);
    ui.label(&room.description);
    let on_server = match panel.server_players {
        Some(count) => count.to_string(),
        None => "?".to_string(),
    };
    ui.label(format!(
        "Players: {} in the room, {} on the server",
        room.players.len(),
        on_server
    ));
    if !panel.health.is_empty() {
        ui.label(format!("HP: {}", panel.health));
    }
    ui.separator();

    egui::ScrollArea::vertical()
        .max_height(470.0)
        .show(ui, |ui| {
            let mut send = |command: String| actions.push(Action::Send(command));
            ui.strong("Items");
            none_if_empty(ui, room.items.is_empty());
            for item in &room.items {
                row(ui, &panel.name_of(item), item, &["TAKE"], &mut send);
            }
            ui.strong("NPCs");
            none_if_empty(ui, room.npcs.is_empty());
            for npc in &room.npcs {
                // Without our events the role is unknown: every action is offered.
                let commands: &[&str] = if panel.enemies.contains(npc) {
                    &["ATTACK"]
                } else if panel.friends.contains(npc) {
                    &["TALK", "QUEST"]
                } else {
                    &["TALK", "QUEST", "ATTACK"]
                };
                row(ui, &panel.name_of(npc), npc, commands, &mut send);
            }
            ui.strong("Exits");
            for (direction, target) in &room.exits {
                ui.horizontal(|ui| {
                    if ui.button(format!("MOVE {direction}")).clicked() {
                        actions.push(Action::Move(direction.clone()));
                    }
                    ui.label(target);
                });
            }
            ui.strong("Players");
            for player in &room.players {
                ui.label(player);
            }
            let mut send = |command: String| actions.push(Action::Send(command));
            ui.strong("Inventory");
            none_if_empty(ui, panel.inventory.is_empty());
            for item in &panel.inventory {
                row(ui, &panel.name_of(item), item, &["DROP"], &mut send);
            }
            ui.horizontal(|ui| {
                for command in ["LOOK", "INVENTORY", "STATUS", "WHO"] {
                    if ui.small_button(command).clicked() {
                        send(command.to_string());
                    }
                }
            });
        });
    // Last, so that the buttons do not move when an answer appears.
    if !panel.reply.is_empty() {
        ui.separator();
        ui.colored_label(egui::Color32::GOLD, &panel.reply);
    }
}

fn none_if_empty(ui: &mut egui::Ui, empty: bool) {
    if empty {
        ui.weak("none");
    }
}

/// One line: the display name (its id on hover) and the commands that apply to it.
fn row(ui: &mut egui::Ui, name: &str, id: &str, commands: &[&str], send: &mut impl FnMut(String)) {
    ui.horizontal(|ui| {
        for command in commands {
            if ui.small_button(*command).clicked() {
                send(format!("{command} {id}"));
            }
        }
        ui.label(name).on_hover_text(id);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// LOOK example of the RFC.
    const LOOK: &str = r#"OK { "room": { "id": "loc.bakery", "name": "Village Bakery", "description": "A warm bakery filled with the scent of fresh bread.", "exits": {"south": "loc.square"} }, "players": ["alice"], "items": ["item.herbs"], "npcs": ["npc.baker"] }"#;

    fn panel(lines: &[&str]) -> RoomPanel {
        let mut panel = RoomPanel::default();
        for line in lines {
            panel.apply(line);
        }
        panel
    }

    #[test]
    fn works_with_the_replies_of_the_rfc() {
        let mut panel = panel(&["OK connected"]);
        assert_eq!(panel.wanted, ["INVENTORY", "STATUS", "WHO"]);
        panel.awaiting_inventory = true;
        for line in [
            LOOK,
            r#"OK ["item.herbs", "item.loaf_bread"]"#,
            r#"OK {"hp": 80, "max_hp": 100, "status": "healthy"}"#,
            "OK players=5",
        ] {
            panel.apply(line);
        }
        assert_eq!(panel.room.name, "Village Bakery");
        assert_eq!(
            panel.room.exits,
            [("south".to_string(), "loc.square".to_string())]
        );
        assert_eq!(panel.room.items, ["item.herbs"]);
        assert_eq!(panel.room.npcs, ["npc.baker"]);
        assert_eq!(panel.inventory, ["item.herbs", "item.loaf_bread"]);
        assert_eq!(panel.health, "80/100 (healthy)");
        assert_eq!(panel.server_players, Some(5));
        assert!(!panel.native);
    }

    #[test]
    fn counts_players_with_both_forms_of_who_and_stats() {
        let panel_after = |line| panel(&[line]).server_players;
        assert_eq!(
            panel_after(r#"OK { "room": ["alice", "bob"], "server": 5 }"#),
            Some(5)
        );
        assert_eq!(panel_after("OK players=3"), Some(3));
        assert_eq!(panel_after("EVT STATS players=7"), Some(7));
    }

    #[test]
    fn refreshes_after_every_change() {
        for line in [
            "OK taken=item.herbs",
            "OK dropped=item.herbs",
            "EVT ROOM PRESENCE ENTER bob",
            "EVT ROOM PRESENCE LEAVE bob",
            "EVT ROOM ITEM_DESPAWN bone 2",
            r#"OK {"attacker_hp": 80, "target_hp": 15, "damage": 10, "status": "combat"}"#,
        ] {
            assert!(panel(&[line]).look_in.is_some(), "{line}");
        }
        assert!(panel(&["EVT GLOBAL CHAT bob hi"]).look_in.is_none());
        assert!(panel(&["OK taken=item.herbs", LOOK]).look_in.is_none());
    }

    #[test]
    fn quest_lists_are_not_an_inventory() {
        let mut panel = panel(&[
            r#"OK [{"quest_id": "fetch_herbs", "status": "active"}]"#,
            "OK []",
        ]);
        assert!(panel.inventory.is_empty());
        panel.awaiting_inventory = true;
        panel.apply(r#"OK [{"quest_id": "fetch_herbs", "status": "active"}]"#);
        assert!(panel.awaiting_inventory);
        panel.apply(r#"OK ["bone"]"#);
        assert_eq!(panel.inventory, ["bone"]);
    }

    #[test]
    fn learns_names_and_enemies_from_our_events() {
        let panel = panel(&[
            "EVT SESSION skin=default name=alice room=Wild3",
            "EVT ROOM MOB_SPAWN Squeletton squeletton 300 -200 50 50 0.8 Squeletton enemy",
            "EVT ROOM MOB_SPAWN Gragas ../skin/Chief1 -275 474 50 50 0.6 Sir_Gragas Quest_giver",
            "EVT INV_DATA PMsword:1:weapon:PM Sword:5:sprite:0:0|bone:2:none:Bone:0:s:0:0",
        ]);
        assert_eq!(panel.inventory, ["PMsword", "bone", "bone"]);
        // INV_DATA is part of our INVENTORY reply: asking for it again would never end.
        assert!(!panel.wanted.contains(&"INVENTORY"));
        assert!(panel.native);
        assert!(panel.enemies.contains("Squeletton") && panel.friends.contains("Gragas"));
        assert_eq!(panel.name_of("Gragas"), "Sir Gragas");
        assert_eq!(panel.name_of("PMsword"), "PM Sword");
        assert_eq!(panel.name_of("unknown"), "unknown");
    }

    #[test]
    fn shows_readable_answers() {
        let answer = |line| RoomPanel::read_answer(line);
        assert_eq!(
            answer(r#"OK { "npc": "guard", "dialogue": "Stay safe, traveler." }"#).as_deref(),
            Some("guard: Stay safe, traveler.")
        );
        assert_eq!(
            answer("OK Welcome to my bakery!").as_deref(),
            Some("Welcome to my bakery!")
        );
        assert_eq!(
            answer("ERR 405 NPC_NOT_HOSTILE").as_deref(),
            Some("ERR 405 NPC_NOT_HOSTILE")
        );
        assert_eq!(answer(LOOK), None);
        assert_eq!(answer("EVT GLOBAL CHAT bob hi"), None);
    }
}
