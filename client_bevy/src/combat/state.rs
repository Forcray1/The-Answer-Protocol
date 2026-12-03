use bevy::prelude::*;

pub(crate) const COMBAT_Z_BG: f32 = 2000.0;

pub(crate) const COMBAT_Z_ENTITIES: f32 = 2010.0;

/// Scale (world.yaml) and size in combat of an ordinary enemy.
pub(crate) const NORMAL_ENEMY_SCALE: f32 = 0.8;
const NORMAL_ENEMY_SIZE: f32 = 320.0;
/// Largest enemy that fits in the arena, under its HP bar.
const MAX_ENEMY_SIZE: f32 = 800.0;

/// Size of the enemy sprite in combat, in proportion to its scale on the map.
pub(crate) fn enemy_combat_size(scale: f32) -> f32 {
    (NORMAL_ENEMY_SIZE * scale / NORMAL_ENEMY_SCALE).clamp(NORMAL_ENEMY_SIZE, MAX_ENEMY_SIZE)
}

pub(crate) const FADE_SPEED: f32 = 1.0;

#[derive(Resource, Default)]
pub struct CombatResource {
    pub in_combat: bool,
    pub enemy_id: String,
    pub enemy_name: String,
    pub combat_sprite: String,
    /// Scale of the enemy on the map: bosses are as impressive in combat.
    pub enemy_scale: f32,
    pub enemy_hp: i32,
    pub enemy_max_hp: i32,
    pub bg_index: u32,
    pub phase: CombatTransitionPhase,
    pub fade_alpha: f32,
    pub combat_message: String,
    pub message_timer: f32,
    pub bg_textures: Vec<Handle<Image>>,
    /// Which menu level is shown
    pub menu_level: MenuLevel,
    /// Cursor index within the current menu
    pub selected_action: usize,
    /// Full turn sequence state (replaces raw charge_phase)
    pub seq: TurnSequence,
    pub seq_timer: f32,
    /// Damage numbers received from server (stored until displayed)
    pub pending_dealt: i32,
    pub pending_taken: i32,
    pub pending_end: Option<String>,
    /// Player charge animation
    pub charge_phase: ChargePhase,
    /// Enemy charge animation
    pub enemy_charge_phase: ChargePhase,
    /// Heavy attack blocked turns remaining
    pub heavy_blocked_turns: u32,
    /// If true, the next player turn is an automatic stun/recharge turn.
    pub skip_next_player_turn: bool,
    /// HP shown on the bars while a turn plays out. The server answers before the
    /// animations, so the real values are held back until each hit lands.
    pub shown_enemy_hp: Option<i32>,
    pub shown_player_hp: Option<i32>,
    /// XP received for helping when somebody else landed the killing blow.
    pub shared_xp: Option<i32>,
}

impl CombatResource {
    /// Freezes both HP bars at their current values until the hits land.
    pub fn freeze_hp(&mut self, player_hp: i32) {
        self.shown_enemy_hp = Some(self.enemy_hp);
        self.shown_player_hp = Some(player_hp);
    }

    /// Starts the player's lunge after an attack was sent.
    pub fn begin_player_attack(&mut self, player_hp: i32) {
        self.freeze_hp(player_hp);
        self.charge_phase = ChargePhase::ChargingForward;
        self.seq = TurnSequence::PlayerCharging;
    }

    /// Shows the real HP on both bars again.
    pub fn release_hp(&mut self) {
        self.shown_enemy_hp = None;
        self.shown_player_hp = None;
    }
}

/// Sequencer for player-attack -> pause -> enemy-attack -> pause -> input.
#[derive(Default, PartialEq, Clone, Copy)]
pub enum TurnSequence {
    #[default]
    Idle, // waiting for player input
    PlayerCharging,   // player lunge animation playing
    PauseAfterPlayer, // 2 s pause showing "dealt X dmg"
    EnemyCharging,    // enemy lunge animation playing
    PauseAfterEnemy,  // 2 s pause showing "took Y dmg"
    Recovery,         // heavy-attack recovery (no anim, just text + timer)
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub enum CombatTransitionPhase {
    #[default]
    None,
    FadingToBlack,
    FadingFromBlack,
    ExitingToBlack,
    ExitingFromBlack,
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub enum ChargePhase {
    #[default]
    Idle,
    ChargingForward,
    AtPeak,
    SnapBack,
}

/// Main menu has one "Attack" entry; sub-menu has the four attack types.
#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub enum MenuLevel {
    #[default]
    Main, // Attack | Item | Flee
    AttackSub, // Physical | Heavy Phys | Magical | Class1 Magic
}

#[cfg(test)]
mod tests {
    use super::enemy_combat_size;

    #[test]
    fn scales_enemies_like_the_map() {
        assert_eq!(enemy_combat_size(0.8), 320.0);
        assert_eq!(enemy_combat_size(1.3), 520.0);
        // Bosses (3.0) are limited by the arena, unknown scales by the normal size.
        assert_eq!(enemy_combat_size(3.0), 800.0);
        assert_eq!(enemy_combat_size(0.0), 320.0);
    }
}
