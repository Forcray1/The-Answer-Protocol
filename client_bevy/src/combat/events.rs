use crate::combat::arena::spawn_combat_arena;
use crate::combat::components::{CombatEntity, CombatOverlay};
use crate::combat::state::NORMAL_ENEMY_SCALE;
use crate::combat::state::{
    ChargePhase, CombatResource, CombatTransitionPhase, FADE_SPEED, MenuLevel, TurnSequence,
};
use crate::mob::Mob;
use crate::net::ServerMessageEvent;
use crate::player::{LocalPlayerName, LocalPlayerSkin};
use crate::ui::PlayerStats;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

pub(crate) fn setup_combat_overlay(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut combat: ResMut<CombatResource>,
) {
    // Preload all 5 backgrounds immediately to eliminate loading time
    for i in 1..=5 {
        combat
            .bg_textures
            .push(asset_server.load(format!("maps/FightMap/FightBackground{}.webp", i)));
    }
    // Preload combat buttons and cursor
    let _ = asset_server.load::<Image>("CombatUI_Attaquer.png");
    let _ = asset_server.load::<Image>("CombatUI_Objet.png");
    let _ = asset_server.load::<Image>("CombatUI_Fuir.png");
    let _ = asset_server.load::<Image>("CombatUI_Physic.png");
    let _ = asset_server.load::<Image>("CombatUI_Heavy.png");
    let _ = asset_server.load::<Image>("CombatUI_Magic.png");
    let _ = asset_server.load::<Image>("CombatUI_HeavyMagic.png");
    let _ = asset_server.load::<Image>("curseur.png");

    // Fullscreen UI overlay at Z=9999: covers both the 2D world AND all UI
    commands.spawn((
        NodeBundle {
            style: Style {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                display: Display::None,
                ..default()
            },
            background_color: Color::rgba(0.0, 0.0, 0.0, 0.0).into(),
            z_index: ZIndex::Global(9999),
            focus_policy: bevy::ui::FocusPolicy::Pass,
            ..default()
        },
        CombatOverlay,
    ));
}

/// Damage of a winning attack: `OK {"attacker_hp":..,"damage":..,"status":"victory",..}`.
fn victory_damage(line: &str) -> Option<i32> {
    let reply: serde_json::Value = serde_json::from_str(line.strip_prefix("OK ")?).ok()?;
    if reply.get("status")?.as_str()? != "victory" {
        return None;
    }
    reply.get("damage")?.as_i64()?.try_into().ok()
}

pub(crate) fn listen_combat_events(
    mut events: EventReader<ServerMessageEvent>,
    asset_server: Res<AssetServer>,
    mut combat: ResMut<CombatResource>,
    mobs: Query<&Mob>,
) {
    for ev in events.read() {
        let line = &ev.0;

        // EVT COMBAT START <id> <sprite> <hp> <max_hp> <bg> <name>
        if let Some(rest) = line.strip_prefix("EVT COMBAT START ") {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() >= 6 {
                combat.selected_action = 0;
                combat.menu_level = MenuLevel::Main;
                combat.seq = TurnSequence::Idle;
                combat.seq_timer = 0.0;
                combat.heavy_blocked_turns = 0;
                combat.skip_next_player_turn = false;
                combat.pending_end = None;
                combat.shared_xp = None;
                combat.release_hp();
                combat.enemy_id = parts[0].to_string();
                combat.enemy_scale = mobs
                    .iter()
                    .find(|mob| mob.npc_id == parts[0])
                    .map_or(NORMAL_ENEMY_SCALE, |mob| mob.scale);
                combat.combat_sprite = parts[1]
                    .strip_suffix(".png")
                    .unwrap_or(parts[1])
                    .to_string();
                let _ = asset_server.load::<Image>(format!("mob/{}.png", combat.combat_sprite));
                combat.enemy_hp = parts[2].parse().unwrap_or(50);
                combat.enemy_max_hp = parts[3].parse().unwrap_or(50);
                combat.bg_index = parts[4].parse().unwrap_or(1);
                combat.enemy_name = parts[5..].join(" ").replace('_', " ");
                combat.combat_message = format!("A battle starts against {}!", combat.enemy_name);
                combat.message_timer = 2.5;
                combat.fade_alpha = 0.0;
                combat.phase = CombatTransitionPhase::FadingToBlack;
            }
        }

        // The other events only matter inside the combat screen.
        if !combat.in_combat && combat.phase == CombatTransitionPhase::None {
            continue;
        }

        // EVT COMBAT HIT <enemy_hp> <max_hp> <dmg_dealt> <dmg_taken>
        if let Some(rest) = line.strip_prefix("EVT COMBAT HIT ") {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() >= 4 {
                combat.enemy_hp = parts[0].parse().unwrap_or(combat.enemy_hp);
                combat.enemy_max_hp = parts[1].parse().unwrap_or(combat.enemy_max_hp);
                combat.pending_dealt = parts[2].parse().unwrap_or(0);
                combat.pending_taken = parts[3].parse().unwrap_or(0);
                // The sequence driver will pick these up when the player anim finishes
            }
        }

        if let Some(rest) = line.strip_prefix("EVT COMBAT STUN_APPLIED ") {
            let turns = rest.trim().parse::<u32>().unwrap_or(0);
            combat.skip_next_player_turn = turns > 0;
        }

        if let Some(rest) = line.strip_prefix("EVT COMBAT STUN ") {
            let player_name = rest.trim().replace('_', " ");
            combat.combat_message = format!(
                "{} is stunned by his previous attack and can't moove.",
                player_name
            );
            combat.message_timer = 1.8;
        }

        if let Some(rest) = line.strip_prefix("EVT COMBAT STUN_HIT ") {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() >= 3 {
                combat.enemy_hp = parts[0].parse().unwrap_or(combat.enemy_hp);
                combat.enemy_max_hp = parts[1].parse().unwrap_or(combat.enemy_max_hp);
                combat.pending_taken = parts[2].parse().unwrap_or(0);
            }
        }

        // Result of the "Item" button: only the server knows if a potion was available.
        if combat.in_combat {
            if line.starts_with("ERR 404 ITEM_NOT_IN_INVENTORY") {
                combat.combat_message = "You don't have any Healing Potion!".to_string();
                combat.message_timer = 1.5;
            } else if line.starts_with("ERR 424 HP_FULL") {
                combat.combat_message = "Your HP is already full!".to_string();
                combat.message_timer = 1.5;
            } else if let Some(rest) = line.strip_prefix("OK Used ") {
                let summary = rest.split(" (HP:").next().unwrap_or(rest);
                combat.combat_message = format!("Used {}", summary);
                combat.message_timer = 1.5;
            }
        }

        // The killing blow has no EVT COMBAT HIT: its damage is in the attack's reply.
        if let Some(damage) = victory_damage(line) {
            combat.pending_dealt = damage;
        }

        // EVT COMBAT XP_SHARE <xp>: somebody else killed our enemy, we get a share.
        if let Some(rest) = line.strip_prefix("EVT COMBAT XP_SHARE ") {
            combat.shared_xp = rest.trim().parse().ok();
        }

        // EVT COMBAT FLEE_FAILED: the fight goes on.
        if line == "EVT COMBAT FLEE_FAILED" {
            combat.combat_message = "You could not escape!".to_string();
            combat.message_timer = 1.5;
        }

        // EVT ROOM COMBAT {...}: somebody else hit the enemy we are fighting.
        if let Some((target, hp)) = other_hit(line)
            && combat.in_combat
            && combat.enemy_id == target
        {
            combat.enemy_hp = hp;
        }

        // EVT COMBAT END <reason>
        if let Some(rest) = line.strip_prefix("EVT COMBAT END ") {
            let reason = rest.trim();
            if reason == "victory" {
                combat.enemy_hp = 0;
            }
            request_combat_end(&mut combat, reason);
        }

        // The server says there is no fight any more: never stay stuck in the arena.
        if matches!(
            line.as_str(),
            "ERR 444 NOT_IN_COMBAT" | "ERR 404 NPC_NOT_FOUND"
        ) && combat.in_combat
            && combat.pending_end.is_none()
            && combat.phase == CombatTransitionPhase::None
        {
            request_combat_end(&mut combat, "target_gone");
        }
    }
}

/// Ends the fight, after the animation in progress if there is one.
fn request_combat_end(combat: &mut CombatResource, reason: &str) {
    if combat.seq != TurnSequence::Idle {
        // The turn sequence applies it.
        combat.pending_end = Some(reason.to_string());
        return;
    }
    combat.combat_message = combat_end_message(reason, combat.shared_xp);
    combat.message_timer = 1.5;
    combat.phase = CombatTransitionPhase::ExitingToBlack;
    combat.charge_phase = ChargePhase::Idle;
    combat.enemy_charge_phase = ChargePhase::Idle;
    combat.pending_end = None;
}

/// Text shown when a fight ends.
pub(crate) fn combat_end_message(reason: &str, shared_xp: Option<i32>) -> String {
    if let ("target_gone", Some(xp)) = (reason, shared_xp) {
        return format!("Victory! The enemy falls. Your share: {} XP.", xp);
    }
    match reason {
        "victory" => "Victory! The enemy collapses.",
        "defeat" => "Defeated... You wake up at the oasis.",
        "target_gone" => "The enemy was defeated by somebody else.",
        _ => "You fled.",
    }
    .to_string()
}

/// Target and remaining HP in `EVT ROOM COMBAT {"target":..,"target_hp":..}`.
fn other_hit(line: &str) -> Option<(String, i32)> {
    let news: serde_json::Value =
        serde_json::from_str(line.strip_prefix("EVT ROOM COMBAT ")?).ok()?;
    let hp = news.get("target_hp")?.as_i64()?.try_into().ok()?;
    Some((news.get("target")?.as_str()?.to_string(), hp))
}

/// What the combat arena needs to know about the local player, grouped to keep the
/// system's parameter list short (clippy::too_many_arguments).
#[derive(SystemParam)]
pub(crate) struct LocalPlayerInfo<'w> {
    local_name: Res<'w, LocalPlayerName>,
    local_skin: Res<'w, LocalPlayerSkin>,
    stats: Res<'w, PlayerStats>,
}

pub(crate) fn handle_combat_transition(
    mut commands: Commands,
    time: Res<Time>,
    asset_server: Res<AssetServer>,
    player_info: LocalPlayerInfo,
    mut combat: ResMut<CombatResource>,
    mut overlay_q: Query<(&mut BackgroundColor, &mut Style), With<CombatOverlay>>,
    combat_entities_q: Query<Entity, With<CombatEntity>>,
) {
    let LocalPlayerInfo {
        local_name,
        local_skin,
        stats,
    } = player_info;
    let dt = time.delta_seconds();

    match combat.phase {
        CombatTransitionPhase::None => {}
        CombatTransitionPhase::FadingToBlack => {
            combat.fade_alpha += FADE_SPEED * dt;
            if combat.fade_alpha >= 1.0 {
                combat.fade_alpha = 1.0;
                // Screen fully black: switch in_combat = true to hide map elements
                // and show the combat arena before the opening fade
                combat.in_combat = true;
                spawn_combat_arena(
                    &mut commands,
                    &asset_server,
                    &local_name,
                    &local_skin,
                    &stats,
                    &combat,
                );
                combat.phase = CombatTransitionPhase::FadingFromBlack;
            }
        }
        CombatTransitionPhase::FadingFromBlack => {
            combat.fade_alpha -= FADE_SPEED * dt;
            if combat.fade_alpha <= 0.0 {
                combat.fade_alpha = 0.0;
                combat.phase = CombatTransitionPhase::None;
            }
        }
        CombatTransitionPhase::ExitingToBlack => {
            combat.fade_alpha += FADE_SPEED * dt;
            if combat.fade_alpha >= 1.0 {
                combat.fade_alpha = 1.0;
                for entity in &combat_entities_q {
                    commands.entity(entity).despawn_recursive();
                }
                combat.in_combat = false;
                combat.phase = CombatTransitionPhase::ExitingFromBlack;
            }
        }
        CombatTransitionPhase::ExitingFromBlack => {
            combat.fade_alpha -= FADE_SPEED * dt;
            if combat.fade_alpha <= 0.0 {
                combat.fade_alpha = 0.0;
                combat.phase = CombatTransitionPhase::None;
            }
        }
    }

    if let Ok((mut bg, mut style)) = overlay_q.get_single_mut() {
        if combat.fade_alpha <= 0.0 && combat.phase == CombatTransitionPhase::None {
            style.display = Display::None;
        } else {
            style.display = Display::Flex;
            *bg = Color::rgba(0.0, 0.0, 0.0, combat.fade_alpha.clamp(0.0, 1.0)).into();
        }
    }
}
