use crate::combat::CombatResource;
use crate::ui::chat::ChatHistory;
use crate::ui::hud::components::{HpBarFill, HpText, HudUiRoot, PlayerStats, XpBarFill, XpText};
use crate::ui::inventory::{InventoryState, SelectedItem};
use crate::ui::quest::{QuestState, SelectedQuest};
use bevy::prelude::*;

/// Back to the login screen: forget the previous session's inventory, quests, stats and chat.
pub(crate) fn reset_ui_data_on_logout(
    mut inventory: ResMut<InventoryState>,
    mut selected_item: ResMut<SelectedItem>,
    mut quests: ResMut<QuestState>,
    mut selected_quest: ResMut<SelectedQuest>,
    mut stats: ResMut<PlayerStats>,
    mut history: ResMut<ChatHistory>,
) {
    *inventory = InventoryState::default();
    *selected_item = SelectedItem::default();
    *quests = QuestState::default();
    *selected_quest = SelectedQuest::default();
    *stats = PlayerStats::default();
    *history = ChatHistory::default();
}

pub(crate) fn show_hud(
    mut q: Query<&mut Visibility, With<HudUiRoot>>,
    combat: Option<Res<CombatResource>>,
) {
    let in_combat = combat.as_ref().is_some_and(|c| c.in_combat);
    for mut vis in q.iter_mut() {
        *vis = if in_combat {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
    }
}

pub(crate) fn hide_hud(mut q: Query<&mut Visibility, With<HudUiRoot>>) {
    for mut vis in q.iter_mut() {
        *vis = Visibility::Hidden;
    }
}

pub(crate) fn update_hud_combat_visibility(
    combat: Option<Res<CombatResource>>,
    mut q: Query<&mut Visibility, With<HudUiRoot>>,
) {
    let Some(combat) = combat else { return };
    if combat.is_changed() {
        for mut vis in q.iter_mut() {
            *vis = if combat.in_combat {
                Visibility::Hidden
            } else {
                Visibility::Inherited
            };
        }
    }
}

pub(crate) fn handle_player_stats(
    mut events: EventReader<crate::net::ServerMessageEvent>,
    mut stats: ResMut<PlayerStats>,
    mut hp_fill_q: Query<&mut Style, (With<HpBarFill>, Without<XpBarFill>)>,
    mut hp_text_q: Query<&mut Text, (With<HpText>, Without<XpText>)>,
    mut xp_fill_q: Query<&mut Style, (With<XpBarFill>, Without<HpBarFill>)>,
    mut xp_text_q: Query<&mut Text, (With<XpText>, Without<HpText>)>,
) {
    for ev in events.read() {
        let Some(update) = read_stats(&ev.0) else {
            continue;
        };
        stats.hp = update.hp;
        stats.max_hp = update.max_hp;

        // Update HP UI
        let hp_pct = percent(update.hp, update.max_hp);
        if let Ok(mut style) = hp_fill_q.get_single_mut() {
            style.width = Val::Percent(hp_pct);
        }
        if let Ok(mut text) = hp_text_q.get_single_mut() {
            text.sections[0].value = format!("{}/{}", update.hp, update.max_hp);
        }

        // Update XP UI
        let Some((xp, max_xp, level)) = update.experience else {
            continue;
        };
        stats.level = level;
        if let Ok(mut style) = xp_fill_q.get_single_mut() {
            style.width = Val::Percent(percent(xp, max_xp));
        }
        if let Ok(mut text) = xp_text_q.get_single_mut() {
            text.sections[0].value = format!("Lvl {}  {}/{}", level, xp, max_xp);
        }
    }
}

struct StatsUpdate {
    hp: i32,
    max_hp: i32,
    /// XP, XP needed, level: only in our own event.
    experience: Option<(i32, i32, i32)>,
}

/// Reads `EVT PLAYER_STATS <hp> <max_hp> <xp> <max_xp> <level>`, or the standard reply to
/// STATUS (`OK {"hp":80,"max_hp":100,...}`).
fn read_stats(line: &str) -> Option<StatsUpdate> {
    if let Some(data) = line.strip_prefix("EVT PLAYER_STATS ") {
        let numbers: Vec<i32> = data
            .split_whitespace()
            .map_while(|n| n.parse().ok())
            .collect();
        let [hp, max_hp, xp, max_xp, level, ..] = numbers.as_slice() else {
            return None;
        };
        return Some(StatsUpdate {
            hp: *hp,
            max_hp: *max_hp,
            experience: Some((*xp, *max_xp, *level)),
        });
    }
    let reply: serde_json::Value = serde_json::from_str(line.strip_prefix("OK ")?).ok()?;
    let int = |key: &str| i32::try_from(reply.get(key)?.as_i64()?).ok();
    Some(StatsUpdate {
        hp: int("hp")?,
        max_hp: int("max_hp")?,
        experience: None,
    })
}

fn percent(value: i32, max: i32) -> f32 {
    if max <= 0 {
        return 0.0;
    }
    (value as f32 / max as f32).clamp(0.0, 1.0) * 100.0
}
