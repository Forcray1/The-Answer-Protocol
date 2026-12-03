// serveur/src/state.rs
//
// Live in-memory game state (placement: who is where, which items are on the ground,
// current HP). The runtime `Player` mirrors the `domain` model: level, gold, XP bar,
// stats, structured equipment, three-bag inventory, and combat state.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::time::Duration;
use std::time::Instant;

use crate::board_quests::BoardQuestPool;
use crate::world::WorldData;
use domain::{
    xp_required_for_level, CombatState, Equipement, Group, GroupId, Inventory, ItemId, Medaillon,
    NpcId, PlayerId, RoomId, Stats, XpBar,
};

pub const START_ROOM: &str = "Start_oasis";
pub const START_SPAWN_X: f32 = -1000.0;
pub const START_SPAWN_Y: f32 = 215.0;
pub const DEATH_RESPAWN_X: f32 = -1000.0;
pub const DEATH_RESPAWN_Y: f32 = 215.0;

#[derive(Debug, Clone, PartialEq)]
pub enum ItemSource {
    World,
    MobDrop,
    PlayerDrop,
}

#[derive(Debug, Clone)]
pub struct RuntimeItem {
    /// Unique id of this item on the ground (several can share the same `item_id`).
    pub uid: u64,
    pub item_id: ItemId,
    pub source: ItemSource,
    /// World-space position (used for ground-item rendering by the Bevy client).
    pub pos_x: f32,
    pub pos_y: f32,
}

#[allow(clippy::enum_variant_names)]
#[derive(Debug, Clone, PartialEq)]
pub enum CombatPhase {
    WaitingForPlayerAction,
    WaitingForPlayerQte {
        qte_type: String,
        started_at: Instant,
        duration: Duration,
    },
    WaitingForNpcRiposte {
        started_at: Instant,
        duration: Duration,
    },
}

#[derive(Debug, Clone)]
pub struct CombatInstance {
    pub npc_id: NpcId,
    pub phase: CombatPhase,
    pub turn_number: u32,
}

/// The player as it lives in memory during a session.
///
/// Persisted fields (hp, xp, level, money, room, inventory, equipment,
/// quests) are saved/loaded via the `database` crate. Purely runtime fields
/// (`combat`, `group`, anti-spam timestamps) are not persisted.
#[derive(Debug, Clone)]
pub struct Player {
    pub id: PlayerId,
    pub username: String,
    pub skin: String,
    pub pos_x: f32,
    pub pos_y: f32,
    pub hp: i32,
    pub max_hp: i32,
    pub level: i32,
    pub xp_bar: XpBar,
    pub money: i32,
    pub stats: Stats,
    pub medaillon: Option<Medaillon>,
    pub current_room: RoomId,
    pub inventory: Inventory,
    pub equipement: Equipement,
    pub completed_quests: Vec<domain::QuestId>,
    /// Active quests with their stage and progress counter.
    pub quest_progress: Vec<domain::QuestProgress>,
    /// Currently equipped medaillon (removed from the inventory while worn).
    pub equipped_medaillon_id: Option<domain::ItemId>,
    /// Unspent stat allocation points (+3 per level up).
    pub stat_points: i32,
    /// Base max_hp before STATUP increases (used to compute the STATUP delta for saves).
    pub base_max_hp: i32,
    pub group: Option<GroupId>,
    pub pending_group_invite: Option<GroupId>,
    pub combat: CombatState,
    pub last_move: Option<Instant>,
    pub last_attack: Option<Instant>,
    pub last_chat: Option<Instant>,
    /// Number of turns the player must skip in combat (heavy attack drawback).
    pub stunned_turns: u32,
    /// Guest session (CONNECT without password): not backed by an account, never saved.
    pub guest: bool,
}

impl Player {
    /// Creates a fresh player (new account) in the starting room.
    pub fn new(username: String, room: RoomId) -> Self {
        Player {
            id: PlayerId(username.clone()),
            username,
            skin: "default".to_string(),
            pos_x: START_SPAWN_X,
            pos_y: START_SPAWN_Y,
            hp: 100,
            max_hp: 100,
            level: 1,
            xp_bar: XpBar::new(),
            money: 0,
            stats: Stats::default(),
            medaillon: None,
            current_room: room,
            inventory: Inventory::default(),
            equipement: Equipement::default(),
            completed_quests: Vec::new(),
            quest_progress: Vec::new(),
            equipped_medaillon_id: None,
            stat_points: 0,
            base_max_hp: 100,
            group: None,
            pending_group_invite: None,
            combat: CombatState::Idle,
            last_move: None,
            last_attack: None,
            last_chat: None,
            stunned_turns: 0,
            guest: false,
        }
    }

    /// Adds XP and levels up as many times as needed. A level up restores all HP.
    /// Returns the number of levels gained.
    pub fn add_xp(&mut self, amount: i32) -> i32 {
        self.xp_bar.current += amount;
        let mut levels_gained = 0;
        while self.xp_bar.current >= self.xp_bar.requiered {
            self.xp_bar.current -= self.xp_bar.requiered;
            self.level += 1;
            levels_gained += 1;
            self.xp_bar.requiered = xp_required_for_level(self.level);
            self.stat_points += 3; // 3 stat points per level
        }
        if levels_gained > 0 {
            self.hp = self.max_hp;
        }
        levels_gained
    }

    /// Adds XP using the currently equipped medaillon's YAML-defined boost when present.
    pub fn add_xp_with_world(&mut self, amount: i32, world: &WorldData) -> i32 {
        let mut xp_gain = amount;
        if let Some(mid) = &self.equipped_medaillon_id {
            if let Some(item) = world.world.items.iter().find(|i| &i.id == mid) {
                if let Some(boost) = item.boostpercentage {
                    xp_gain += (amount * boost) / 100;
                }
            }
        }
        self.add_xp(xp_gain)
    }

    pub fn add_money(&mut self, amount: i32) {
        self.money += amount;
    }

    pub fn remove_money(&mut self, amount: i32) -> bool {
        if self.money >= amount {
            self.money -= amount;
            true
        } else {
            false
        }
    }
}

pub struct DeadNpc {
    pub npc_id: NpcId,
    pub room_id: RoomId,
    pub respawn_at: Instant,
}

/// A quest item that was taken and comes back later, so that every player can do the quest.
pub struct PendingItem {
    pub item: RuntimeItem,
    pub room_id: RoomId,
    pub respawn_at: Instant,
}

pub struct ServerState {
    pub players: HashMap<SocketAddr, Player>,
    pub room_items: HashMap<RoomId, Vec<RuntimeItem>>,
    pub room_npcs: HashMap<RoomId, Vec<NpcId>>,
    pub npc_hps: HashMap<NpcId, i32>,
    pub active_combats: HashMap<SocketAddr, CombatInstance>,
    pub dead_npcs: Vec<DeadNpc>,
    pub pending_items: Vec<PendingItem>,
    pub groups: HashMap<GroupId, Group>,
    pub group_counter: u64,
    /// Last uid given to an item on the ground.
    pub next_item_uid: u64,
    /// Shared board quest pool for all notice boards.
    pub board_quests: BoardQuestPool,
}

impl ServerState {
    pub fn new() -> Self {
        Self {
            players: HashMap::new(),
            room_items: HashMap::new(),
            room_npcs: HashMap::new(),
            npc_hps: HashMap::new(),
            active_combats: HashMap::new(),
            dead_npcs: Vec::new(),
            pending_items: Vec::new(),
            groups: HashMap::new(),
            group_counter: 0,
            next_item_uid: 0,
            board_quests: BoardQuestPool::new(),
        }
    }

    pub fn update_respawns(&mut self, world_data: &WorldData) -> Vec<(NpcId, RoomId)> {
        let now = Instant::now();
        let mut to_respawn = Vec::new();

        self.dead_npcs.retain(|dead| {
            if now >= dead.respawn_at {
                to_respawn.push((dead.npc_id.clone(), dead.room_id.clone()));
                false
            } else {
                true
            }
        });

        let mut respawned = Vec::new();
        for (npc_id, room_id) in to_respawn {
            if let Some(npc) = world_data.world.npcs.iter().find(|n| n.id == npc_id) {
                self.npc_hps.insert(npc_id.clone(), npc.hp);
                self.room_npcs
                    .entry(room_id.clone())
                    .or_default()
                    .push(npc_id.clone());
                respawned.push((npc_id, room_id));
            }
        }
        respawned
    }

    /// Puts back the quest items whose delay is over, as new instances.
    pub fn update_item_respawns(&mut self) -> Vec<(RuntimeItem, RoomId)> {
        let now = Instant::now();
        let (ready, waiting): (Vec<PendingItem>, Vec<PendingItem>) =
            std::mem::take(&mut self.pending_items)
                .into_iter()
                .partition(|pending| now >= pending.respawn_at);
        self.pending_items = waiting;

        let mut respawned = Vec::new();
        for mut pending in ready {
            self.next_item_uid += 1;
            pending.item.uid = self.next_item_uid;
            self.room_items
                .entry(pending.room_id.clone())
                .or_default()
                .push(pending.item.clone());
            respawned.push((pending.item, pending.room_id));
        }
        respawned
    }

    /// Items to write to world.yaml: those on the ground, and those about to come back.
    pub fn items_to_save(&self) -> HashMap<RoomId, Vec<RuntimeItem>> {
        let mut items = self.room_items.clone();
        for pending in &self.pending_items {
            items
                .entry(pending.room_id.clone())
                .or_default()
                .push(pending.item.clone());
        }
        items
    }

    pub fn initialize_from_world(&mut self, world_data: &WorldData) {
        self.board_quests.refresh();

        for (room_id, location) in &world_data.world.locations {
            let n = location.items.len();
            let runtime_items: Vec<RuntimeItem> = location
                .items
                .iter()
                .enumerate()
                .map(|(i, id)| {
                    // Distribute items in a circle around the room centre.
                    let angle = if n > 1 {
                        (i as f32 / n as f32) * std::f32::consts::TAU
                    } else {
                        0.0
                    };
                    let radius = 280.0_f32;
                    self.next_item_uid += 1;
                    RuntimeItem {
                        uid: self.next_item_uid,
                        item_id: id.clone(),
                        source: ItemSource::World,
                        pos_x: angle.cos() * radius,
                        pos_y: angle.sin() * radius,
                    }
                })
                .collect();

            self.room_items.insert(room_id.clone(), runtime_items);
            self.room_npcs
                .insert(room_id.clone(), location.npcs.clone());
        }

        for npc in &world_data.world.npcs {
            self.npc_hps.insert(npc.id.clone(), npc.hp);
        }

        println!("[STATE] Game state successfully initialized from YAML!");
    }

    pub fn add_player(&mut self, addr: SocketAddr, username: String) {
        let new_player = Player::new(username, RoomId::from(START_ROOM));
        self.players.insert(addr, new_player);
    }

    pub fn remove_player(&mut self, addr: SocketAddr) -> Option<Player> {
        self.leave_combat(addr);
        self.players.remove(&addr)
    }

    /// Takes `addr` out of its fight (flee, death, room change, disconnect).
    /// When nobody fights the monster any more, it heals back to full: a missing
    /// `npc_hps` entry means full HP.
    pub fn leave_combat(&mut self, addr: SocketAddr) {
        self.active_combats.remove(&addr);
        let Some(player) = self.players.get_mut(&addr) else {
            return;
        };
        player.stunned_turns = 0;
        let CombatState::InCombat { target } =
            std::mem::replace(&mut player.combat, CombatState::Idle)
        else {
            return;
        };
        let still_fought = self.players.values().any(
            |p| matches!(&p.combat, CombatState::InCombat { target: t } if *t == target),
        );
        if !still_fought {
            self.npc_hps.remove(&target);
        }
    }

    pub fn get_player_mut(&mut self, addr: SocketAddr) -> Option<&mut Player> {
        self.players.get_mut(&addr)
    }
}
