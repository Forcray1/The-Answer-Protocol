//! `QUEST` / `QUESTS`: the quest log texts.

use serde_json::json;
use std::net::SocketAddr;
use tokio::sync::broadcast::Sender;

use domain::quest::QuestProgress;

use crate::errors;
use crate::events::GlobalEvent;
use crate::handlers::quest_core::{group_item_ids, quest_progress_for, start_quest};
use crate::handlers::util::ci_eq;
use crate::logging::log_event;
use crate::state::ServerState;
use crate::world::WorldData;

/// Human-readable objective of a quest (English). `prog` is the player's progress,
/// or `None` to describe the first stage of a quest the player has not started.
/// The text must not contain ':' or '|' (field separators of EVT QUEST_DATA).
pub(crate) fn quest_objective_text(
    q: &crate::world::Quest,
    prog: Option<&QuestProgress>,
    world: &WorldData,
) -> String {
    use crate::world::QuestObjective as Legacy;
    use domain::quest::StageObjective as Obj;

    let label = |id: &domain::ItemId| -> String {
        world
            .item_by_id(id)
            .map(|i| i.name.clone())
            .unwrap_or_else(|| id.to_string())
    };

    if q.stages.is_empty() {
        // Legacy single-objective quest.
        return match &q.objective {
            Legacy::FetchItem { item } => format!("Fetch {}", label(item)),
            Legacy::DefeatNpc { npc } => format!("Defeat {}", npc),
            Legacy::DeliverItem { item, to } => format!("Bring {} to {}", label(item), to),
            Legacy::DeliverItems { items, to } => {
                // Group repeated ids: [bone, bone, diamond] -> "2x Bone, 1x Diamond"
                let list = group_item_ids(items)
                    .iter()
                    .map(|(id, n)| format!("{}x {}", n, label(id)))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("Bring {} to {}", list, to)
            }
            Legacy::TalkToNpc { npc } => format!("Talk to {}", npc),
        };
    }

    // Multi-stage quest.
    let (stage_num, counter) = match prog {
        Some(p) => match p.stage.stage_num() {
            Some(n) => (n, p.counter),
            None => return p.stage.to_wire(),
        },
        None => (1, 0),
    };
    match q
        .stages
        .iter()
        .find(|s| s.stage == stage_num)
        .and_then(|s| s.objective.as_ref())
    {
        Some(Obj::TalkToNpc { npc }) => format!("Talk to {} (stage {})", npc, stage_num),
        Some(Obj::FetchItem { item }) => format!(
            "Bring {} to the quest giver (stage {})",
            label(item),
            stage_num
        ),
        Some(Obj::KillMob { npc, count }) => format!(
            "Defeat {} x{} ({}/{}) (stage {})",
            npc, count, counter, count, stage_num
        ),
        Some(Obj::AnswerDialogue { npc, .. }) => format!("Answer {} (stage {})", npc, stage_num),
        None => format!("Stage {}", stage_num),
    }
}

/// For delivery quests: what the player holds vs what is needed, e.g. "Bone 4/10".
/// Empty for every other kind of quest. Must not contain ':' or '|'.
pub(crate) fn delivery_progress(
    q: &crate::world::Quest,
    player: &crate::state::Player,
    world: &WorldData,
) -> String {
    use crate::world::QuestObjective as Legacy;
    if !q.stages.is_empty() {
        return String::new();
    }
    let mut needed: Vec<(domain::ItemId, u32)> = Vec::new();
    match &q.objective {
        Legacy::DeliverItem { item, .. } => needed.push((item.clone(), 1)),
        Legacy::DeliverItems { items, .. } => {
            for i in items {
                let mut found = false;
                for entry in needed.iter_mut() {
                    if &entry.0 == i {
                        entry.1 += 1;
                        found = true;
                        break;
                    }
                }
                if !found {
                    needed.push((i.clone(), 1));
                }
            }
        }
        _ => return String::new(),
    }
    needed
        .iter()
        .map(|(id, need)| {
            let name = world
                .item_by_id(id)
                .map(|i| i.name.clone())
                .unwrap_or_else(|| id.to_string());
            let have = player.inventory.count(id).min(*need);
            format!("{} {}/{}", name, have, need)
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Short counter shown in the journal: kills (`7/9`) or items to bring (`4/10`).
/// Empty for quests without anything to count.
fn quest_progress_label(
    q: &crate::world::Quest,
    prog: &QuestProgress,
    player: &crate::state::Player,
) -> String {
    use crate::world::QuestObjective as Legacy;
    use domain::quest::StageObjective as Obj;

    if q.stages.is_empty() {
        let needed = match &q.objective {
            Legacy::DeliverItem { item, .. } => vec![(item.clone(), 1)],
            Legacy::DeliverItems { items, .. } => group_item_ids(items),
            _ => return String::new(),
        };
        let total: u32 = needed.iter().map(|(_, need)| *need).sum();
        let have: u32 = needed
            .iter()
            .map(|(id, need)| player.inventory.count(id).min(*need))
            .sum();
        return format!("{}/{}", have, total);
    }
    let Some(stage_num) = prog.stage.stage_num() else {
        return String::new();
    };
    match q
        .stages
        .iter()
        .find(|s| s.stage == stage_num)
        .and_then(|s| s.objective.as_ref())
    {
        Some(Obj::KillMob { count, .. }) => format!("{}/{}", prog.counter, count),
        _ => String::new(),
    }
}

/// One `EVT QUEST_DATA` entry per active quest, board quest included:
/// `<id>:<name>:<description>:<objective>:<stage>:<counter>`.
fn quest_log_entries(
    player: &crate::state::Player,
    state: &ServerState,
    world: &WorldData,
) -> Vec<String> {
    let mut parts = Vec::new();
    for prog in &player.quest_progress {
        if let Some(q) = world.world.quests.iter().find(|q| q.id == prog.quest_id) {
            let mut objective_str = quest_objective_text(q, Some(prog), world);
            let progress = delivery_progress(q, player, world);
            if !progress.is_empty() {
                objective_str.push_str(&format!(" - you have {}", progress));
            }
            parts.push(format!(
                "{}:{}:{}:{}:{}:{}",
                q.id,
                q.name,
                q.description,
                objective_str,
                prog.stage.to_wire(),
                quest_progress_label(q, prog, player)
            ));
        }
    }

    // Append active board quest if the player holds one.
    if let Some(slot) = state.board_quests.player_slot(&player.username) {
        let desc = format!(
            "Kill {} {} {}. Reward: {} gold.",
            slot.kill_count, slot.mob_name, slot.location_hint, slot.gold_reward
        );
        let objective = format!(
            "Kill {} {} ({}/{})",
            slot.kill_count, slot.mob_name, slot.kills_done, slot.kill_count
        );
        parts.push(format!(
            "board_quest_{}:Board Quest:{}:{}:1:{}/{}",
            slot.slot_id + 1,
            desc,
            objective,
            slot.kills_done,
            slot.kill_count
        ));
    }
    parts
}

fn format_quest_data(entries: &[String]) -> String {
    if entries.is_empty() {
        "EVT QUEST_DATA empty\n".to_string()
    } else {
        format!("EVT QUEST_DATA {}\n", entries.join("|"))
    }
}

/// The player's full quest journal, ready to send.
pub(crate) fn quest_data_event(
    player: &crate::state::Player,
    state: &ServerState,
    world: &WorldData,
) -> String {
    format_quest_data(&quest_log_entries(player, state, world))
}

/// Reward of a quest as one short text ("bone_armor, 200 gold, 50 EXP").
fn reward_text(q: &crate::world::Quest) -> String {
    let mut rewards: Vec<String> = Vec::new();
    if let Some(item) = &q.reward_item {
        rewards.push(item.to_string());
    }
    for (id, n) in group_item_ids(&q.reward_items) {
        rewards.push(if n > 1 {
            format!("{}x {}", n, id)
        } else {
            id.to_string()
        });
    }
    if let Some(gold) = q.reward_gold {
        rewards.push(format!("{} gold", gold));
    }
    if let Some(exp) = q.reward_exp {
        rewards.push(format!("{} EXP", exp));
    }
    rewards.join(", ")
}

/// `QUEST <npc>`: asks a quest-giver of the room for a quest and accepts it.
/// The first quest not started yet is offered (`available`); otherwise the one in progress
/// is described again (`active`).
pub(crate) fn handle_quest(
    addr: SocketAddr,
    npc_name: String,
    state: &mut ServerState,
    world: &WorldData,
    tx: &Sender<GlobalEvent>,
) -> String {
    let Some(player) = state.players.get_mut(&addr) else {
        return errors::NOT_CONNECTED.to_string();
    };
    let npc = state
        .room_npcs
        .get(&player.current_room)
        .into_iter()
        .flatten()
        .filter_map(|id| world.npc_by_id(id))
        .find(|npc| ci_eq(npc.id.as_str(), &npc_name) || ci_eq(&npc.name, &npc_name));
    let Some(npc) = npc else {
        return errors::NPC_NOT_FOUND.to_string();
    };

    let open_quests: Vec<&crate::world::Quest> = world
        .world
        .quests
        .iter()
        .filter(|q| {
            q.giver_id.as_ref() == Some(&npc.id) && !player.completed_quests.contains(&q.id)
        })
        .collect();
    let new_quest = open_quests
        .iter()
        .find(|q| quest_progress_for(player, &q.id).is_none());
    let (quest, status) = match (new_quest, open_quests.first()) {
        (Some(quest), _) => (*quest, "available"),
        (None, Some(quest)) => (*quest, "active"),
        (None, None) => return errors::NO_QUEST_AVAILABLE.to_string(),
    };
    log_event(
        "QUEST_REQUEST",
        &player.username,
        json!({"npc": npc.id.as_str(), "quest": quest.id.as_str(), "status": status}),
    );
    if status == "available" {
        start_quest(addr, quest, player, tx);
    }

    let prog = quest_progress_for(player, &quest.id);
    let reply = json!({
        "quest_id": quest.id.as_str(),
        "name": quest.name,
        "description": quest.description,
        "objective": quest_objective_text(quest, prog, world),
        "reward": reward_text(quest),
        "status": status,
    });
    format!("OK {}\n", reply)
}

/// `QUESTS`: every active, then completed, quest of the player.
pub(crate) fn handle_quests(addr: SocketAddr, state: &ServerState, world: &WorldData) -> String {
    let Some(player) = state.players.get(&addr) else {
        return errors::NOT_CONNECTED.to_string();
    };
    let quest_by_id = |id: &domain::QuestId| world.world.quests.iter().find(|q| &q.id == id);

    let mut quests: Vec<serde_json::Value> = Vec::new();
    for prog in &player.quest_progress {
        let Some(q) = quest_by_id(&prog.quest_id) else {
            continue;
        };
        let mut progress = quest_progress_label(q, prog, player);
        if progress.is_empty() {
            // Nothing to count: show the current stage.
            let current = prog.stage.stage_num().unwrap_or(1);
            progress = format!("{}/{}", current.saturating_sub(1), q.stages.len().max(1));
        }
        quests.push(json!({
            "quest_id": q.id.as_str(),
            "name": q.name,
            "objective": quest_objective_text(q, Some(prog), world),
            "status": "active",
            "progress": progress,
        }));
    }
    if let Some(slot) = state.board_quests.player_slot(&player.username) {
        quests.push(json!({
            "quest_id": format!("board_quest_{}", slot.slot_id + 1),
            "name": "Board Quest",
            "objective": format!("Defeat {} {}", slot.kill_count, slot.mob_name),
            "status": "active",
            "progress": format!("{}/{}", slot.kills_done, slot.kill_count),
        }));
    }
    for id in &player.completed_quests {
        quests.push(json!({
            "quest_id": id.as_str(),
            "name": quest_by_id(id).map(|q| q.name.as_str()),
            "status": "completed",
        }));
    }

    format!(
        "OK {}\n{}",
        json!(quests),
        quest_data_event(player, state, world)
    )
}
