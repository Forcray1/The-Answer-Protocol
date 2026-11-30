use std::collections::HashMap;

use bevy::prelude::*;
use crate::mob::components::{GROUND_ITEM_SIZE, GROUND_ITEM_Z, GroundItem, GroundItemTarget, ITEM_INTERACT_DIST};

/// Applies ground item events in the order they arrived. Identical items are told apart
/// by their `uid`, and a room change clears everything before the new room's items spawn.
pub(crate) fn handle_ground_item_events(
    mut commands: Commands,
    mut events: EventReader<crate::net::ServerMessageEvent>,
    asset_server: Res<AssetServer>,
    existing: Query<(Entity, &GroundItem)>,
    mut ground_target: ResMut<GroundItemTarget>,
) {
    if events.is_empty() {
        return;
    }
    let mut on_ground: HashMap<u64, Entity> =
        existing.iter().map(|(entity, item)| (item.uid, entity)).collect();

    for ev in events.read() {
        if crate::game::entered_room(&ev.0).is_some() {
            for (_, entity) in on_ground.drain() {
                commands.entity(entity).despawn_recursive();
            }
            ground_target.0 = None;
            continue;
        }

        let parts: Vec<&str> = ev.0.split_whitespace().collect();

        // EVT ROOM ITEM_SPAWN <item_id> <name> <sprite> <x> <y> <uid>
        if parts.len() >= 9
            && parts[0] == "EVT"
            && parts[1] == "ROOM"
            && parts[2] == "ITEM_SPAWN"
        {
            let item_id = parts[3];
            let Ok(uid) = parts[8].parse::<u64>() else {
                continue;
            };
            // Skip if already in scene
            if on_ground.contains_key(&uid) {
                continue;
            }

            let sprite_path = parts[5];
            let x: f32 = parts[6].parse().unwrap_or(0.0);
            let y: f32 = parts[7].parse().unwrap_or(0.0);

            let texture: Handle<Image> = if sprite_path != "none" {
                let normalized = if sprite_path.starts_with("UI/") {
                    sprite_path.to_string()
                } else {
                    format!("UI/{}", sprite_path)
                };
                asset_server.load(format!("{}.png", normalized))
            } else {
                asset_server.load("UI/QuestUI.png")
            };

            let entity = commands
                .spawn((
                    SpriteBundle {
                        texture,
                        sprite: Sprite {
                            custom_size: Some(Vec2::splat(GROUND_ITEM_SIZE)),
                            ..default()
                        },
                        transform: Transform::from_xyz(x, y, GROUND_ITEM_Z),
                        ..default()
                    },
                    GroundItem {
                        uid,
                        item_id: item_id.to_string(),
                    },
                ))
                .id();
            on_ground.insert(uid, entity);
        }

        // EVT ROOM ITEM_DESPAWN <item_id> <uid>
        if parts.len() >= 5
            && parts[0] == "EVT"
            && parts[1] == "ROOM"
            && parts[2] == "ITEM_DESPAWN"
        {
            let Ok(uid) = parts[4].parse::<u64>() else {
                continue;
            };
            if let Some(entity) = on_ground.remove(&uid) {
                commands.entity(entity).despawn_recursive();
            }
            // The closest item is recomputed next frame.
            if ground_target.0.as_deref() == Some(parts[3]) {
                ground_target.0 = None;
            }
        }
    }
}

/// Separate system that runs after handle_ground_item_events to find the closest ground item.
pub(crate) fn update_ground_item_target_impl(
    player_q: Query<&Transform, With<crate::player::LocalPlayer>>,
    items_q: Query<(&Transform, &GroundItem)>,
    mut ground_target: ResMut<GroundItemTarget>,
    combat: Res<crate::combat::CombatResource>,
    dialogue: Res<crate::interaction::DialogueState>,
) {
    if combat.in_combat || dialogue.is_active() {
        ground_target.0 = None;
        return;
    }
    let Ok(player_tf) = player_q.get_single() else {
        return;
    };
    let player_xy = player_tf.translation.truncate(); // ignore z

    let mut closest_dist = ITEM_INTERACT_DIST;
    let mut closest_id: Option<String> = None;

    for (tf, gi) in &items_q {
        // Use 2-D distance so the item's render-layer z (400) does not inflate the gap.
        let dist = player_xy.distance(tf.translation.truncate());
        if dist < closest_dist {
            closest_dist = dist;
            closest_id = Some(gi.item_id.clone());
        }
    }
    if ground_target.0 != closest_id {
        ground_target.0 = closest_id;
    }
}
