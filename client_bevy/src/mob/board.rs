use bevy::prelude::*;
use crate::mob::components::BoardNode;

/// Spawn/despawn board nodes from `EVT ROOM BOARD_SPAWN <id> <x> <y>`.
pub(crate) fn handle_board_spawn_events(
    mut commands: Commands,
    mut events: EventReader<crate::net::ServerMessageEvent>,
    boards: Query<(Entity, &BoardNode)>,
) {
    for ev in events.read() {
        let parts: Vec<&str> = ev.0.split_whitespace().collect();

        // EVT ROOM BOARD_SPAWN <npc_id> <x> <y>
        if parts.len() >= 6
            && parts[0] == "EVT"
            && parts[1] == "ROOM"
            && parts[2] == "BOARD_SPAWN"
        {
            let npc_id = parts[3];
            if boards.iter().any(|(_, b)| b.npc_id == npc_id) {
                continue;
            }
            let x: f32 = parts[4].parse().unwrap_or(0.0);
            let y: f32 = parts[5].parse().unwrap_or(0.0);
            // No sprite — just an invisible transform node for interaction detection.
            commands.spawn((
                TransformBundle::from_transform(Transform::from_xyz(x, y, 0.0)),
                VisibilityBundle::default(),
                BoardNode {
                    npc_id: npc_id.to_string(),
                },
            ));
        }

        // Clean up boards on room change.
        if crate::game::entered_room(&ev.0).is_some() {
            for (entity, _) in &boards {
                commands.entity(entity).despawn_recursive();
            }
        }
    }
}
