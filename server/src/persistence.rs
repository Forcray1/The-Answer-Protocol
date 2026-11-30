//! World state persistence.
//!
//! On clean shutdown (SIGINT / Ctrl-C), all items currently on the ground
//! (whether originally from world.yaml or dropped by a player) are written
//! back into the `items:` arrays in world.yaml.  On the next startup they
//! will be loaded as regular World items and appear on the ground again.

use std::collections::HashMap;

use domain::RoomId;
use serde_json::json;

use crate::logging::{log_error, log_event};
use crate::state::RuntimeItem;

pub fn save_world_state(room_items: &HashMap<RoomId, Vec<RuntimeItem>>, world_path: &str) {
    let content = match std::fs::read_to_string(world_path) {
        Ok(c) => c,
        Err(e) => {
            log_error(
                "SAVE_ERROR",
                "server",
                json!({"operation": "read", "file": world_path, "error": e.to_string()}),
            );
            return;
        }
    };

    let mut value: serde_yaml::Value = match serde_yaml::from_str(&content) {
        Ok(v) => v,
        Err(e) => {
            log_error(
                "SAVE_ERROR",
                "server",
                json!({"operation": "parse", "file": world_path, "error": e.to_string()}),
            );
            return;
        }
    };

    if let Some(locations) = value
        .get_mut("world")
        .and_then(|w| w.get_mut("locations"))
        .and_then(|l| l.as_mapping_mut())
    {
        for (room_id, items) in room_items {
            let key = serde_yaml::Value::String(room_id.0.clone());
            if let Some(room_entry) = locations.get_mut(&key) {
                let item_ids: Vec<serde_yaml::Value> = items
                    .iter()
                    .map(|ri| serde_yaml::Value::String(ri.item_id.0.clone()))
                    .collect();
                room_entry["items"] = serde_yaml::Value::Sequence(item_ids);
            }
        }
    }

    match serde_yaml::to_string(&value) {
        Ok(output) => {
            if let Err(e) = std::fs::write(world_path, output) {
                log_error(
                    "SAVE_ERROR",
                    "server",
                    json!({"operation": "write", "file": world_path, "error": e.to_string()}),
                );
            } else {
                log_event("WORLD_SAVED", "server", json!({"file": world_path}));
            }
        }
        Err(e) => log_error(
            "SAVE_ERROR",
            "server",
            json!({"operation": "serialize", "file": world_path, "error": e.to_string()}),
        ),
    }
}
