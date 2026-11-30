//! Magic attack (scales on special damage / special defense).

use serde_json::json;
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use tokio::sync::broadcast::Sender;

use domain::RoomId;

use crate::errors;
use crate::events::GlobalEvent;
use crate::handlers::combat::{
    check_attack_target, damage_after_defense, handle_stunned_turn, heavy_bonus_damage,
    set_in_combat,
};
use crate::handlers::outcome::{
    announce_victory, combat_reply, kill_player, remove_dead_monster, reward_kill, CombatScene,
};
use crate::handlers::player_events::{player_special_attack_total, player_stats_event};
use crate::handlers::util::ci_eq;
use crate::handlers::wire::forced_move_snapshot;
use crate::state::{ServerState, START_ROOM};
use crate::world::WorldData;

pub(crate) fn handle_attack_magic(
    addr: SocketAddr,
    cible: String,
    state: &mut ServerState,
    world: &WorldData,
    tx: &Sender<GlobalEvent>,
) -> String {
    if let Some(stunned_response) = handle_stunned_turn(addr, state, world, tx) {
        return stunned_response;
    }
    resolve_magic_attack(addr, cible, false, state, world, tx)
}

/// Same as `resolve_attack` but scales on special_damage / hits special_defense.
pub(crate) fn resolve_magic_attack(
    addr: SocketAddr,
    cible: String,
    heavy: bool,
    state: &mut ServerState,
    world: &WorldData,
    tx: &Sender<GlobalEvent>,
) -> String {
    let current_room_id;
    let attack_total;
    let mut player_spe_dmg = 5;
    let mut player_armor = 0;
    let mut monster_id_found = None;
    let mut monster_name = String::new();
    let player_name;
    let mut monster_damage = 5;
    let mut monster_spe_def = 0;
    let mut exp_gained = 0;
    let mut monster_drops = Vec::new();
    let mut max_hp_monster = 1;
    let mut on_cooldown = false;

    if let Err(error) = check_attack_target(addr, &cible, state, world) {
        return error.to_string();
    }

    if let Some(player) = state.players.get(&addr) {
        if player
            .last_attack
            .is_some_and(|last| last.elapsed() < Duration::from_millis(1000))
        {
            on_cooldown = true;
        }
    }
    if on_cooldown {
        return errors::ATTACK_COOLDOWN.to_string();
    }

    if let Some(player) = state.players.get_mut(&addr) {
        current_room_id = player.current_room.clone();
        player_name = player.username.clone();
        player.last_attack = Some(Instant::now());
        attack_total = player_special_attack_total(player, world);
        player_spe_dmg += attack_total;
        player_armor += player.stats.special_defense + player.equipement.total_defense();
    } else {
        return errors::NOT_CONNECTED.to_string();
    }

    if let Some(npcs_in_room) = state.room_npcs.get(&current_room_id) {
        for npc_id in npcs_in_room {
            if let Some(npc) = world.npc_by_id(npc_id) {
                if npc.role == "enemy"
                    && (ci_eq(npc.id.as_str(), &cible) || ci_eq(&npc.name, &cible))
                {
                    monster_id_found = Some(npc.id.clone());
                    monster_name = npc.name.clone();
                    monster_damage = npc.damage.unwrap_or(5);
                    monster_spe_def = npc.special_defense.unwrap_or(0);
                    exp_gained = npc.exp_reward.unwrap_or(0);
                    monster_drops = npc.drops.clone();
                    max_hp_monster = npc.hp;
                    break;
                }
            }
        }
    }

    if let Some(m_id) = monster_id_found {
        let mut final_damage = (player_spe_dmg - monster_spe_def).max(1);
        if heavy {
            final_damage += heavy_bonus_damage(attack_total, monster_spe_def);
        }
        let mut monster_dead = false;
        let mut monster_hp_left = 0;
        if let Some(hp) = state.npc_hps.get_mut(&m_id) {
            *hp -= final_damage;
            monster_hp_left = *hp;
            if *hp <= 0 {
                monster_dead = true;
            }
        }
        if monster_dead {
            remove_dead_monster(addr, &m_id, &current_room_id, state, world, tx);
            let reward = reward_kill(addr, &m_id, exp_gained, monster_drops, state, world, tx);
            announce_victory(
                addr,
                &player_name,
                &m_id,
                &current_room_id,
                final_damage,
                exp_gained,
                reward,
                state,
                world,
                tx,
            )
        } else {
            let mut stat_str = String::new();
            let mut player_dead = false;
            let mut player_hp = 0;
            let final_monster_damage = damage_after_defense(monster_damage, player_armor);
            if let Some(player) = state.players.get_mut(&addr) {
                player.hp -= final_monster_damage;
                player_hp = player.hp;
                if player.hp <= 0 {
                    player_dead = true;
                }
                stat_str = player_stats_event(player);
            }
            let scene = CombatScene {
                addr,
                player: &player_name,
                room: &current_room_id,
                tx,
            };
            if player_dead {
                let final_stats = kill_player(addr, &player_name, &monster_name, state, tx);
                format!(
                    "{}EVT COMBAT END defeat\n{}{}",
                    combat_reply(
                        &scene,
                        0,
                        monster_hp_left,
                        final_damage,
                        "defeat",
                        json!({"target": m_id.as_str(), "damage_taken": final_monster_damage})
                    ),
                    forced_move_snapshot(addr, &RoomId::from(START_ROOM), state, world),
                    final_stats
                )
            } else {
                set_in_combat(addr, &m_id, state);
                format!(
                    "{}EVT COMBAT HIT {} {} {} {}\n{}",
                    combat_reply(
                        &scene,
                        player_hp,
                        monster_hp_left,
                        final_damage,
                        "combat",
                        json!({"target": m_id.as_str(), "damage_taken": final_monster_damage})
                    ),
                    monster_hp_left,
                    max_hp_monster,
                    final_damage,
                    final_monster_damage,
                    stat_str
                )
            }
        }
    } else {
        errors::NPC_NOT_FOUND.to_string()
    }
}
