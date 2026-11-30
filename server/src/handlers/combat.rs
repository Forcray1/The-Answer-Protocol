//! Combat core: start, flee, stunned turns and the physical `ATTACK`.

use rand::Rng;
use serde_json::json;
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use tokio::sync::broadcast::Sender;

use domain::{CombatState, NpcId, RoomId};

use crate::errors;
use crate::events::GlobalEvent;
use crate::handlers::outcome::{
    announce_victory, combat_reply, kill_player, remove_dead_monster, reward_kill, CombatScene,
};
use crate::handlers::player_events::{player_physical_attack_total, player_stats_event};
use crate::handlers::util::ci_eq;
use crate::handlers::wire::forced_move_snapshot;
use crate::logging::log_event;
use crate::state::{CombatInstance, CombatPhase, ServerState, START_ROOM};
use crate::world::{Npc, WorldData};

pub(crate) fn get_combat_bg_for_room(room: &RoomId) -> u32 {
    let r = room.as_str().to_lowercase();
    if r.contains("cave") {
        3
    } else if r.contains("temple") {
        4
    } else if r.contains("castle") || r.contains("city") {
        5
    } else if r.contains("oasis") {
        2
    } else {
        1
    }
}

/// `FLEE`: 75% chance to end the fight.
pub fn handle_flee(addr: SocketAddr, state: &mut ServerState, tx: &Sender<GlobalEvent>) -> String {
    let Some(player) = state.players.get_mut(&addr) else {
        return errors::NOT_CONNECTED.to_string();
    };
    let CombatState::InCombat { target } = player.combat.clone() else {
        return errors::NOT_IN_COMBAT.to_string();
    };

    let success = rand::thread_rng().gen_range(0..100) < 75;
    log_event(
        "FLEE",
        &player.username,
        json!({
            "target": target.as_str(),
            "room": player.current_room.as_str(),
            "success": success,
        }),
    );
    if !success {
        return "OK Your escape attempt failed. You remain in combat.\nEVT COMBAT FLEE_FAILED\n"
            .to_string();
    }

    player.combat = CombatState::Idle;
    player.stunned_turns = 0;
    state.active_combats.remove(&addr);
    let scene = CombatScene {
        addr,
        player: &player.username,
        room: &player.current_room,
        tx,
    };
    scene.tell_room(json!({"target": target.as_str(), "status": "fled"}));
    "OK You fled from combat.\nEVT COMBAT END flee\n".to_string()
}

pub(crate) fn start_combat(addr: SocketAddr, npc: &Npc, state: &mut ServerState) -> String {
    let Some(player) = state.players.get_mut(&addr) else {
        return errors::NOT_CONNECTED.to_string();
    };

    let room = player.current_room.clone();
    player.combat = CombatState::InCombat {
        target: npc.id.clone(),
    };
    log_event(
        "COMBAT_START",
        &player.username,
        json!({"npc": npc.id.as_str(), "room": room.as_str()}),
    );
    state.active_combats.insert(
        addr,
        CombatInstance {
            npc_id: npc.id.clone(),
            phase: CombatPhase::WaitingForPlayerAction,
            turn_number: 1,
        },
    );

    format!(
        "OK combat={}\n{}",
        npc.id,
        combat_start_event(npc, &room, state)
    )
}

/// `EVT COMBAT START`: what the GUI needs to open its combat screen.
fn combat_start_event(npc: &Npc, room: &RoomId, state: &ServerState) -> String {
    format!(
        "EVT COMBAT START {} {} {} {} {} {}\n",
        npc.id,
        npc.combat_sprite(),
        state.npc_hps.get(&npc.id).copied().unwrap_or(npc.hp),
        npc.hp,
        get_combat_bg_for_room(room),
        npc.name.replace(" ", "_")
    )
}

/// Can `addr` attack `target`? Returns the error line of the RFC when it cannot.
pub(crate) fn check_attack_target(
    addr: SocketAddr,
    target: &str,
    state: &ServerState,
    world: &WorldData,
) -> Result<(), &'static str> {
    let Some(player) = state.players.get(&addr) else {
        return Err(errors::NOT_CONNECTED);
    };
    let mut npc_found = false;
    for npc_id in state
        .room_npcs
        .get(&player.current_room)
        .into_iter()
        .flatten()
    {
        let Some(npc) = world.npc_by_id(npc_id) else {
            continue;
        };
        if ci_eq(npc.id.as_str(), target) || ci_eq(&npc.name, target) {
            if npc.role == "enemy" {
                return Ok(());
            }
            npc_found = true;
        }
    }
    Err(if npc_found {
        errors::NPC_NOT_HOSTILE
    } else {
        errors::NPC_NOT_FOUND
    })
}

fn is_fighting(addr: SocketAddr, npc: &NpcId, state: &ServerState) -> bool {
    state.players.get(&addr).is_some_and(
        |player| matches!(&player.combat, CombatState::InCombat { target } if target == npc),
    )
}

/// Marks the player as fighting `npc` (the fight goes on after this turn).
pub(crate) fn set_in_combat(addr: SocketAddr, npc: &NpcId, state: &mut ServerState) {
    if let Some(player) = state.players.get_mut(&addr) {
        player.combat = CombatState::InCombat {
            target: npc.clone(),
        };
    }
}

pub(crate) fn damage_after_defense(base_damage: i32, defense_points: i32) -> i32 {
    (base_damage - defense_points).max(1)
}

pub(crate) fn handle_stunned_turn(
    addr: SocketAddr,
    state: &mut ServerState,
    world: &WorldData,
    tx: &Sender<GlobalEvent>,
) -> Option<String> {
    let (player_name, room, target_npc_id, player_armor) = {
        let player = state.players.get(&addr)?;
        if player.stunned_turns == 0 {
            return None;
        }
        let target = match &player.combat {
            CombatState::InCombat { target } => target.clone(),
            _ => return None,
        };
        (
            player.username.clone(),
            player.current_room.clone(),
            target,
            player.stats.defense + player.equipement.total_defense(),
        )
    };

    let npc = world.npc_by_id(&target_npc_id)?;
    let monster_name = npc.name.clone();
    let max_hp_monster = npc.hp;
    let monster_hp_left = state
        .npc_hps
        .get(&target_npc_id)
        .copied()
        .unwrap_or(max_hp_monster);
    let monster_damage = npc.damage.unwrap_or(5);
    let final_monster_damage = damage_after_defense(monster_damage, player_armor);

    let player = state.players.get_mut(&addr)?;
    player.stunned_turns = player.stunned_turns.saturating_sub(1);
    player.hp -= final_monster_damage;
    let player_hp = player.hp;
    let player_dead = player_hp <= 0;
    let stat_str = player_stats_event(player);

    let scene = CombatScene {
        addr,
        player: &player_name,
        room: &room,
        tx,
    };
    if player_dead {
        let final_stats = kill_player(addr, &player_name, &monster_name, state, tx);
        Some(format!(
            "{}EVT COMBAT STUN {}\nEVT COMBAT END defeat\n{}{}",
            combat_reply(
                &scene,
                0,
                monster_hp_left,
                0,
                "defeat",
                json!({
                    "target": target_npc_id.as_str(),
                    "stunned": true,
                    "damage_taken": final_monster_damage,
                })
            ),
            player_name.replace(' ', "_"),
            forced_move_snapshot(addr, &RoomId::from(START_ROOM), state, world),
            final_stats
        ))
    } else {
        Some(format!(
            "{}EVT COMBAT STUN {}\nEVT COMBAT STUN_HIT {} {} {}\n{}",
            combat_reply(
                &scene,
                player_hp,
                monster_hp_left,
                0,
                "combat",
                json!({
                    "target": target_npc_id.as_str(),
                    "stunned": true,
                    "damage_taken": final_monster_damage,
                })
            ),
            player_name.replace(' ', "_"),
            monster_hp_left,
            max_hp_monster,
            final_monster_damage,
            stat_str
        ))
    }
}

/// Extra damage of a heavy attack: 75% of the attack stat after defense.
pub(crate) fn heavy_bonus_damage(attack_total: i32, defense: i32) -> i32 {
    (((attack_total - defense).max(1) as f32 * 0.75).round() as i32).max(1)
}

pub(crate) fn handle_attack(
    addr: SocketAddr,
    cible: String,
    state: &mut ServerState,
    world: &WorldData,
    tx: &Sender<GlobalEvent>,
) -> String {
    if let Some(stunned_response) = handle_stunned_turn(addr, state, world, tx) {
        return stunned_response;
    }
    resolve_attack(addr, cible, false, state, world, tx)
}

/// Resolves one physical hit. A heavy hit includes its bonus before the death check,
/// so a lethal blow ends the fight without any retaliation.
pub(crate) fn resolve_attack(
    addr: SocketAddr,
    cible: String,
    heavy: bool,
    state: &mut ServerState,
    world: &WorldData,
    tx: &Sender<GlobalEvent>,
) -> String {
    let current_room_id;
    let attack_total;
    let mut player_damage = 10;
    let mut player_armor = 0;
    let mut monster_id_found = None;
    let mut monster_name = String::new();
    let player_name;
    let mut degats_monstre = 5;
    let mut monster_defense = 0;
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
        attack_total = player_physical_attack_total(player, world);
        player_damage += attack_total;
        player_armor += player.stats.defense + player.equipement.total_defense();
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
                    degats_monstre = npc.damage.unwrap_or(5);
                    monster_defense = npc.defense.unwrap_or(0);
                    exp_gained = npc.exp_reward.unwrap_or(0);
                    monster_drops = npc.drops.clone();
                    max_hp_monster = npc.hp;
                    break;
                }
            }
        }
    }

    if let Some(m_id) = monster_id_found {
        let mut monster_dead = false;
        let mut monster_hp_left = 0;
        let mut final_damage = damage_after_defense(player_damage, monster_defense);
        if heavy {
            final_damage += heavy_bonus_damage(attack_total, monster_defense);
        }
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
            let final_monster_damage = damage_after_defense(degats_monstre, player_armor);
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
                // A plain ATTACK also opens the fight: RFC clients have no INTERACT.
                let opens_fight = !heavy && !is_fighting(addr, &m_id, state);
                set_in_combat(addr, &m_id, state);
                let reply = combat_reply(
                    &scene,
                    player_hp,
                    monster_hp_left,
                    final_damage,
                    "combat",
                    json!({"target": m_id.as_str(), "damage_taken": final_monster_damage}),
                );
                let event = match world.npc_by_id(&m_id) {
                    Some(npc) if opens_fight => combat_start_event(npc, &current_room_id, state),
                    _ => format!(
                        "EVT COMBAT HIT {} {} {} {}\n",
                        monster_hp_left, max_hp_monster, final_damage, final_monster_damage
                    ),
                };
                format!("{}{}{}", reply, event, stat_str)
            }
        }
    } else {
        errors::NPC_NOT_FOUND.to_string()
    }
}
