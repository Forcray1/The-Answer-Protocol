//! Shared results of a fight: monster death, loot, victory reply, player death and respawn.

use rand::Rng;
use serde_json::json;
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use tokio::sync::broadcast::Sender;

use domain::{CombatState, ItemBucket, RoomId};

use crate::events::{to_all, to_player, to_room, GlobalEvent};
use crate::handlers::board::process_board_quest_kill;
use crate::handlers::player_events::player_stats_event;
use crate::handlers::quest_core::record_kill_for_quests;
use crate::handlers::quest_log::quest_data_event;
use crate::handlers::wire::presence_roster_line;
use crate::logging::log_event;
use crate::state::{Player, ServerState, START_ROOM};
use crate::world::WorldData;

pub(crate) fn respawn_player_at_start(player: &mut crate::state::Player) {
    let respawn_hp = (player.max_hp * 30 / 100).max(1);
    player.hp = respawn_hp;
    player.current_room = RoomId::from(START_ROOM);
    player.pos_x = crate::state::DEATH_RESPAWN_X;
    player.pos_y = crate::state::DEATH_RESPAWN_Y;
    player.stunned_turns = 0;
    player.combat = CombatState::Idle;
}

pub(crate) fn notify_player_respawn(
    tx: &Sender<GlobalEvent>,
    addr: SocketAddr,
    old_room: RoomId,
    username: &str,
    skin: &str,
) {
    to_room(
        tx,
        Some(addr),
        format!("EVT ROOM PRESENCE LEAVE {}\n", username),
        old_room,
    );
    to_room(
        tx,
        Some(addr),
        format!("EVT ROOM PRESENCE ENTER {}\n", username),
        RoomId::from(START_ROOM),
    );
    to_room(
        tx,
        Some(addr),
        presence_roster_line(
            username,
            skin,
            crate::state::DEATH_RESPAWN_X as i64,
            crate::state::DEATH_RESPAWN_Y as i64,
        ),
        RoomId::from(START_ROOM),
    );
    to_room(
        tx,
        Some(addr),
        format!(
            "EVT ROOM POS {} {} {}\n",
            username,
            crate::state::DEATH_RESPAWN_X as i64,
            crate::state::DEATH_RESPAWN_Y as i64
        ),
        RoomId::from(START_ROOM),
    );
}

/// Respawns a player killed by `monster_name` at the start room and notifies everybody.
/// Returns the player's refreshed `EVT PLAYER_STATS`.
pub(crate) fn kill_player(
    addr: SocketAddr,
    player_name: &str,
    monster_name: &str,
    state: &mut ServerState,
    tx: &Sender<GlobalEvent>,
) -> String {
    state.leave_combat(addr);
    let (username, skin, old_room, final_stats) = if let Some(player) = state.players.get_mut(&addr)
    {
        let username = player.username.clone();
        let skin = player.skin.clone();
        let old_room = player.current_room.clone();
        respawn_player_at_start(player);
        let final_stats = if let Some(player) = state.players.get(&addr) {
            player_stats_event(player)
        } else {
            String::new()
        };
        (username, skin, old_room, final_stats)
    } else {
        (
            String::new(),
            String::new(),
            RoomId::from(START_ROOM),
            String::new(),
        )
    };
    if !username.is_empty() {
        notify_player_respawn(tx, addr, old_room, &username, &skin);
    }
    to_all(
        tx,
        Some(addr),
        format!(
            "EVT GLOBAL CHAT Server A player was killed by {}!\n",
            monster_name
        ),
    );
    log_event("DEATH", player_name, json!({"killer": monster_name}));
    final_stats
}

/// XP each participant gets when `participants` players share `exp`.
/// Rounded up, so nobody who helped gets 0.
pub(crate) fn xp_share(exp: i32, participants: usize) -> i32 {
    let participants = participants.max(1) as i32;
    (exp + participants - 1) / participants
}

/// Ends the fight against a monster that just died and schedules its respawn.
/// The XP is split evenly between the killer and everybody still fighting it:
/// the helpers get their share here, the killer's share is returned.
pub(crate) fn remove_dead_monster(
    addr: SocketAddr,
    m_id: &domain::NpcId,
    exp: i32,
    room: &RoomId,
    state: &mut ServerState,
    world: &WorldData,
    tx: &Sender<GlobalEvent>,
) -> i32 {
    // Everybody who was fighting this monster is out of combat.
    let mut helpers = Vec::new();
    for (&fighter, player) in state.players.iter_mut() {
        if matches!(&player.combat, CombatState::InCombat { target } if target == m_id) {
            player.combat = CombatState::Idle;
            player.stunned_turns = 0;
            state.active_combats.remove(&fighter);
            if fighter != addr {
                helpers.push(fighter);
            }
        }
    }
    let share = xp_share(exp, helpers.len() + 1);
    for helper in helpers {
        let Some(player) = state.players.get_mut(&helper) else {
            continue;
        };
        player.add_xp_with_world(share, world);
        log_event(
            "XP_SHARE",
            &player.username,
            json!({"target": m_id.as_str(), "exp": share}),
        );
        to_player(
            tx,
            format!(
                "EVT COMBAT XP_SHARE {}\nEVT COMBAT END target_gone\n{}",
                share,
                player_stats_event(player)
            ),
            helper,
        );
    }
    if let Some(npcs_in_room) = state.room_npcs.get_mut(room) {
        npcs_in_room.retain(|id| id != m_id);
    }
    if let Some(npc_static) = world.npc_by_id(m_id) {
        let delay = npc_static.respawn_time.unwrap_or(30);
        state.dead_npcs.push(crate::state::DeadNpc {
            npc_id: m_id.clone(),
            room_id: room.clone(),
            respawn_at: Instant::now() + Duration::from_secs(delay),
        });
    }
    share
}

/// Rolls the loot table of a dead monster into the player's inventory.
/// Returns the display names of what dropped.
pub(crate) fn roll_drops(
    player: &mut Player,
    drops: Vec<crate::world::DropChance>,
    world: &WorldData,
) -> Vec<String> {
    let mut drop_names = Vec::new();
    for drop in drops {
        if rand::thread_rng().gen_range(1..=100) <= drop.chance {
            let bucket = world
                .item_by_id(&drop.item_id)
                .map(|i| i.bucket())
                .unwrap_or(ItemBucket::Item);
            player.inventory.add(drop.item_id.clone(), bucket);
            log_event("LOOT", &player.username, json!({"item_id": drop.item_id}));
            let nom = world
                .item_by_id(&drop.item_id)
                .map(|i| i.name.clone())
                .unwrap_or_else(|| drop.item_id.to_string());
            drop_names.push(nom);
        }
    }
    drop_names
}

/// Gold given for killing this mob (`gold_reward` in world.yaml).
fn kill_gold(m_id: &domain::NpcId, world: &WorldData) -> i32 {
    world
        .npc_by_id(m_id)
        .and_then(|npc| npc.gold_reward)
        .unwrap_or(0)
        .max(0)
}

/// What a kill gave, ready to be reported to the player.
#[derive(Default)]
pub(crate) struct KillReward {
    /// Display names of the looted items.
    pub drops: Vec<String>,
    /// Quest messages shown to the player ("[QUEST] Temple Threat 1/1").
    pub notices: Vec<String>,
    /// `EVT` lines refreshing the client.
    pub events: String,
}

/// Who is fighting, and where.
pub(crate) struct CombatScene<'a> {
    pub addr: SocketAddr,
    pub player: &'a str,
    /// Room of the fight (a dead player is already somewhere else).
    pub room: &'a RoomId,
    pub tx: &'a Sender<GlobalEvent>,
}

impl CombatScene<'_> {
    /// `EVT ROOM COMBAT {"player", ...}`: what the other players of the room see.
    pub fn tell_room(&self, mut news: serde_json::Value) {
        news["player"] = json!(self.player);
        to_room(
            self.tx,
            Some(self.addr),
            format!("EVT ROOM COMBAT {}\n", news),
            self.room.clone(),
        );
    }
}

/// `OK {...}` reply of every attack. RFC 42TAP requires attacker_hp, target_hp, damage and
/// status (`combat`, `victory` or `defeat`); `extra` adds our own fields.
/// Every attack ends here, so this is also where combat results are logged and broadcast.
pub(crate) fn combat_reply(
    scene: &CombatScene,
    attacker_hp: i32,
    target_hp: i32,
    damage: i32,
    status: &str,
    extra: serde_json::Value,
) -> String {
    let mut reply = json!({
        "attacker_hp": attacker_hp.max(0),
        "target_hp": target_hp.max(0),
        "damage": damage,
        "status": status,
    });
    if let (Some(reply), Some(extra)) = (reply.as_object_mut(), extra.as_object()) {
        reply.extend(extra.clone());
    }
    log_event("COMBAT", scene.player, reply.clone());
    let mut news = reply.clone();
    if let Some(news) = news.as_object_mut() {
        // Rewards only concern the fighter.
        for private in ["drops", "notices", "exp", "gold"] {
            news.remove(private);
        }
    }
    scene.tell_room(news);
    format!("OK {}\n", reply)
}

/// Gives the rewards of a kill (XP, gold, loot, quest progress), whatever the attack type.
pub(crate) fn reward_kill(
    addr: SocketAddr,
    m_id: &domain::NpcId,
    exp_gained: i32,
    drops: Vec<crate::world::DropChance>,
    state: &mut ServerState,
    world: &WorldData,
    tx: &Sender<GlobalEvent>,
) -> KillReward {
    let Some(player) = state.players.get_mut(&addr) else {
        return KillReward::default();
    };
    player.add_xp_with_world(exp_gained, world);
    player.add_money(kill_gold(m_id, world));
    let drop_names = roll_drops(player, drops, world);
    let (quest_events, notices) = record_kill_for_quests(addr, m_id, player, world, tx);
    KillReward {
        drops: drop_names,
        notices,
        events: format!("{}{}", player_stats_event(player), quest_events),
    }
}

/// Final step of a won fight: despawns the mob for the room, settles the board quest
/// and builds the reply.
#[allow(clippy::too_many_arguments)]
pub(crate) fn announce_victory(
    addr: SocketAddr,
    player_name: &str,
    m_id: &domain::NpcId,
    room: &RoomId,
    damage: i32,
    exp_gained: i32,
    reward: KillReward,
    state: &mut ServerState,
    world: &WorldData,
    tx: &Sender<GlobalEvent>,
) -> String {
    let KillReward {
        drops,
        mut notices,
        mut events,
    } = reward;
    to_room(
        tx,
        None,
        format!("EVT ROOM MOB_DESPAWN {}\n", m_id),
        room.clone(),
    );
    let board_notice = process_board_quest_kill(player_name, m_id.as_str(), state);
    if !board_notice.is_empty() {
        notices.push(board_notice.trim().to_string());
    }
    // Keep the HUD gold and the quest journal counters up to date after every kill.
    let mut attacker_hp = 0;
    if let Some(p) = state.players.get(&addr) {
        attacker_hp = p.hp;
        events.push_str(&format!("EVT GOLD {}\n", p.money));
        events.push_str(&quest_data_event(p, state, world));
    }
    let scene = CombatScene {
        addr,
        player: player_name,
        room,
        tx,
    };
    let reply = combat_reply(
        &scene,
        attacker_hp,
        0,
        damage,
        "victory",
        json!({
            "target": m_id.as_str(),
            "exp": exp_gained,
            "gold": kill_gold(m_id, world),
            "drops": drops,
            "notices": notices,
        }),
    );
    format!("{}EVT COMBAT END victory\n{}", reply, events)
}

#[cfg(test)]
mod tests {
    use super::xp_share;

    #[test]
    fn splits_xp_evenly_rounding_up() {
        assert_eq!(xp_share(30, 1), 30);
        assert_eq!(xp_share(30, 2), 15);
        assert_eq!(xp_share(10, 3), 4);
        assert_eq!(xp_share(1, 4), 1);
        assert_eq!(xp_share(0, 2), 0);
    }
}
