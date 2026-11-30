use crate::loading::{RoomTransition, RoomTransitionRequest};
use crate::net::NetworkSender;
use crate::player::animation::animate;
use crate::player::arrival::arrival_point;
use crate::player::components::{LocalPlayer, PlayerAnimation, PosSendTimer};
use crate::player::config::{
    COLLISION_STEP, FOOT_HALF_H, FOOT_HALF_W, FOOT_OFFSET_Y, MAP_HALF_H, MAP_HALF_W, PLAYER_SPEED,
};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dir {
    North,
    South,
    East,
    West,
}

impl Dir {
    pub(crate) fn vec(self) -> Vec2 {
        match self {
            Dir::North => Vec2::new(0.0, 1.0),
            Dir::South => Vec2::new(0.0, -1.0),
            Dir::East => Vec2::new(1.0, 0.0),
            Dir::West => Vec2::new(-1.0, 0.0),
        }
    }

    pub(crate) fn is_just_pressed(self, keys: &ButtonInput<KeyCode>) -> bool {
        let (primary, secondary) = match self {
            Dir::North => (KeyCode::KeyW, KeyCode::KeyZ),
            Dir::South => (KeyCode::KeyS, KeyCode::KeyS),
            Dir::West => (KeyCode::KeyA, KeyCode::KeyQ),
            Dir::East => (KeyCode::KeyD, KeyCode::KeyD),
        };
        keys.just_pressed(primary) || keys.just_pressed(secondary)
    }

    pub(crate) fn is_pressed(self, keys: &ButtonInput<KeyCode>) -> bool {
        let (primary, secondary) = match self {
            Dir::North => (KeyCode::KeyW, KeyCode::KeyZ),
            Dir::South => (KeyCode::KeyS, KeyCode::KeyS),
            Dir::West => (KeyCode::KeyA, KeyCode::KeyQ),
            Dir::East => (KeyCode::KeyD, KeyCode::KeyD),
        };
        keys.pressed(primary) || keys.pressed(secondary)
    }
}

pub(crate) const MOVE_KEYS: [Dir; 4] = [Dir::North, Dir::South, Dir::West, Dir::East];

#[derive(Resource, Default)]
pub(crate) struct HeldDirections(pub(crate) Vec<Dir>);

/// Read-only game state that decides whether (and where) the player can move, grouped
/// to keep the system's parameter list short (clippy::too_many_arguments).
#[derive(SystemParam)]
pub(crate) struct MovementContext<'w> {
    console: Res<'w, crate::ui::ChatConsole>,
    combat: Res<'w, crate::combat::CombatResource>,
    dialogue: Res<'w, crate::interaction::DialogueState>,
    game_state: Res<'w, crate::game::GameState>,
    transition: Res<'w, RoomTransition>,
    collision: Res<'w, crate::collision::CollisionMask>,
}

/// Moves from `start` by `motion` in small steps and stops right before the first obstacle.
/// From inside a wall (e.g. a room arrival point), only the destination is checked so the
/// player can still walk out.
fn walk(start: Vec2, motion: Vec2, is_blocked: impl Fn(Vec2) -> bool) -> Vec2 {
    if is_blocked(start) {
        let end = start + motion;
        return if is_blocked(end) { start } else { end };
    }
    let steps = (motion.length() / COLLISION_STEP).ceil().max(1.0) as u32;
    let step = motion / steps as f32;
    let mut position = start;
    for _ in 0..steps {
        let next = position + step;
        if is_blocked(next) {
            break;
        }
        position = next;
    }
    position
}

pub(crate) fn update_local_player(
    keys: Res<ButtonInput<KeyCode>>,
    time: Res<Time>,
    context: MovementContext,
    mut held: ResMut<HeldDirections>,
    mut last_tp: Local<f32>,
    mut transition_events: EventWriter<RoomTransitionRequest>,
    mut query: Query<(&mut Transform, &mut PlayerAnimation, &mut Handle<Image>), With<LocalPlayer>>,
) {
    let MovementContext {
        console,
        combat,
        dialogue,
        game_state,
        transition,
        collision,
    } = context;
    let Ok((mut transform, mut anim, mut texture)) = query.get_single_mut() else {
        return;
    };

    // Freeze player during transitions or combat.
    if transition.is_active()
        || combat.in_combat
        || combat.phase != crate::combat::CombatTransitionPhase::None
        || dialogue.is_active()
    {
        held.0.clear();
        animate(&mut anim, &mut texture, time.delta(), false, Vec2::ZERO);
        return;
    }

    if console.open || console.terminal_open {
        held.0.clear();
    } else {
        for d in MOVE_KEYS {
            if d.is_just_pressed(&keys) && !held.0.contains(&d) {
                held.0.push(d);
            }
        }
        held.0.retain(|d| d.is_pressed(&keys));
    }

    if let Some(&d) = held.0.first() {
        let motion = d.vec() * PLAYER_SPEED * time.delta_seconds();
        let half = Vec2::new(FOOT_HALF_W, FOOT_HALF_H);
        let foot_offset = Vec2::new(0.0, FOOT_OFFSET_Y);
        let moved = walk(transform.translation.truncate(), motion, |position| {
            collision.blocks_box(position + foot_offset, half)
        });

        let mut new_x = moved.x;
        let mut new_y = moved.y;

        let can_tp = time.elapsed_seconds() - *last_tp > 1.0;

        if new_y > MAP_HALF_H {
            if game_state.exits.contains(&"north".to_string()) && can_tp {
                let a = arrival_point(&game_state.current_room, "north");
                transition_events.send(RoomTransitionRequest {
                    direction: "north".to_string(),
                    arrival_point: a,
                });
                *last_tp = time.elapsed_seconds();
                new_y = MAP_HALF_H;
            } else {
                new_y = MAP_HALF_H;
            }
        } else if new_y < -MAP_HALF_H {
            if game_state.exits.contains(&"south".to_string()) && can_tp {
                let a = arrival_point(&game_state.current_room, "south");
                transition_events.send(RoomTransitionRequest {
                    direction: "south".to_string(),
                    arrival_point: a,
                });
                *last_tp = time.elapsed_seconds();
                new_y = -MAP_HALF_H;
            } else {
                new_y = -MAP_HALF_H;
            }
        }

        if new_x > MAP_HALF_W {
            if game_state.exits.contains(&"east".to_string()) && can_tp {
                let a = arrival_point(&game_state.current_room, "east");
                transition_events.send(RoomTransitionRequest {
                    direction: "east".to_string(),
                    arrival_point: a,
                });
                *last_tp = time.elapsed_seconds();
                new_x = MAP_HALF_W;
            } else {
                new_x = MAP_HALF_W;
            }
        } else if new_x < -MAP_HALF_W {
            if game_state.exits.contains(&"west".to_string()) && can_tp {
                let a = arrival_point(&game_state.current_room, "west");
                transition_events.send(RoomTransitionRequest {
                    direction: "west".to_string(),
                    arrival_point: a,
                });
                *last_tp = time.elapsed_seconds();
                new_x = -MAP_HALF_W;
            } else {
                new_x = -MAP_HALF_W;
            }
        }

        transform.translation.x = new_x;
        transform.translation.y = new_y;
        animate(&mut anim, &mut texture, time.delta(), true, d.vec());
    } else {
        animate(&mut anim, &mut texture, time.delta(), false, Vec2::ZERO);
    }
}

pub(crate) fn send_local_position(
    time: Res<Time>,
    mut timer: ResMut<PosSendTimer>,
    sender: Res<NetworkSender>,
    panel: Res<crate::room_panel::RoomPanel>,
    combat: Res<crate::combat::CombatResource>,
    query: Query<&Transform, With<LocalPlayer>>,
    mut last_sent: Local<Option<Vec2>>,
) {
    if combat.in_combat || combat.phase != crate::combat::CombatTransitionPhase::None {
        return;
    }
    // POS is our own extension: other servers would answer with errors.
    if !panel.is_native() {
        return;
    }
    timer.0.tick(time.delta());
    if !timer.0.just_finished() {
        return;
    }
    let Ok(transform) = query.get_single() else {
        return;
    };
    let pos = transform.translation.truncate();
    if last_sent.is_some_and(|p| p.distance(pos) < 1.0) {
        return; // Position unchanged: nothing to send.
    }
    *last_sent = Some(pos);
    let _ = sender.0.send(format!(
        "POS {} {}\n",
        pos.x.round() as i64,
        pos.y.round() as i64
    ));
}
