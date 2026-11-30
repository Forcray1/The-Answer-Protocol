//! Every error line the server can send: `ERR <code> <MESSAGE>` (RFC 42TAP, section 8).
//!
//! The first block is the standard table of the RFC. The second one is our own extension
//! for the situations (and commands) the RFC does not cover.

// Standard RFC 42TAP codes.
pub const NAME_IN_USE: &str = "ERR 201 NAME_IN_USE\n";
pub const NO_EXIT: &str = "ERR 301 NO_EXIT\n";
pub const NOT_IN_GROUP: &str = "ERR 401 NOT_IN_GROUP\n";
pub const ALREADY_IN_GROUP: &str = "ERR 402 ALREADY_IN_GROUP\n";
pub const ITEM_NOT_FOUND: &str = "ERR 404 ITEM_NOT_FOUND\n";
pub const ITEM_NOT_IN_INVENTORY: &str = "ERR 404 ITEM_NOT_IN_INVENTORY\n";
pub const NPC_NOT_FOUND: &str = "ERR 404 NPC_NOT_FOUND\n";
pub const NPC_NOT_HOSTILE: &str = "ERR 405 NPC_NOT_HOSTILE\n";
pub const NO_QUEST_AVAILABLE: &str = "ERR 406 NO_QUEST_AVAILABLE\n";

// Extensions: session.
pub const NOT_CONNECTED: &str = "ERR 202 NOT_CONNECTED\n";
pub const ALREADY_CONNECTED: &str = "ERR 203 ALREADY_CONNECTED\n";
pub const BAD_CREDENTIALS: &str = "ERR 204 BAD_CREDENTIALS\n";
pub const INVALID_NAME: &str = "ERR 205 INVALID_NAME\n";
pub const INTERNAL_ERROR: &str = "ERR 500 INTERNAL_ERROR\n";

// Extensions: malformed input.
pub const MALFORMED_COMMAND: &str = "ERR 400 MALFORMED_COMMAND\n";
pub const LINE_TOO_LONG: &str = "ERR 400 LINE_TOO_LONG\n";
pub const INVALID_ENCODING: &str = "ERR 400 INVALID_ENCODING\n";
pub const CONTROL_CHARACTER: &str = "ERR 400 CONTROL_CHARACTER\n";
pub const UNKNOWN_SCOPE: &str = "ERR 400 UNKNOWN_SCOPE\n";
pub const UNKNOWN_STAT: &str = "ERR 400 UNKNOWN_STAT\n";

// Extensions: movement and anti-spam.
pub const EXIT_LOCKED: &str = "ERR 302 EXIT_LOCKED\n";
pub const MOVE_COOLDOWN: &str = "ERR 429 MOVE_COOLDOWN\n";
pub const ATTACK_COOLDOWN: &str = "ERR 429 ATTACK_COOLDOWN\n";
pub const CHAT_COOLDOWN: &str = "ERR 429 CHAT_COOLDOWN\n";

// Extensions: groups.
pub const PLAYER_NOT_FOUND: &str = "ERR 404 PLAYER_NOT_FOUND\n";
pub const GROUP_NOT_FOUND: &str = "ERR 404 GROUP_NOT_FOUND\n";
pub const PLAYER_ALREADY_IN_GROUP: &str = "ERR 411 PLAYER_ALREADY_IN_GROUP\n";
pub const CANNOT_INVITE_SELF: &str = "ERR 412 CANNOT_INVITE_SELF\n";
pub const NOT_INVITED: &str = "ERR 413 NOT_INVITED\n";

// Extensions: items and equipment.
pub const ITEM_NOT_EQUIPPABLE: &str = "ERR 421 ITEM_NOT_EQUIPPABLE\n";
pub const ITEM_NOT_EQUIPPED: &str = "ERR 422 ITEM_NOT_EQUIPPED\n";
pub const ITEM_NOT_CONSUMABLE: &str = "ERR 423 ITEM_NOT_CONSUMABLE\n";
pub const HP_FULL: &str = "ERR 424 HP_FULL\n";
pub const QUEST_ITEM_LOCKED: &str = "ERR 425 QUEST_ITEM_LOCKED\n";

// Extensions: shop.
pub const NPC_HAS_NO_SHOP: &str = "ERR 431 NPC_HAS_NO_SHOP\n";
pub const ALREADY_OWNED: &str = "ERR 432 ALREADY_OWNED\n";
pub const NOT_ENOUGH_GOLD: &str = "ERR 433 NOT_ENOUGH_GOLD\n";

// Extensions: stat points.
pub const NO_STAT_POINTS: &str = "ERR 441 NO_STAT_POINTS\n";
pub const IN_COMBAT: &str = "ERR 442 IN_COMBAT\n";
pub const NOTHING_TO_RESET: &str = "ERR 443 NOTHING_TO_RESET\n";

// Extensions: combat.
pub const NOT_IN_COMBAT: &str = "ERR 444 NOT_IN_COMBAT\n";

// Extensions: quest board and dialogues.
pub const BOARD_QUEST_ACTIVE: &str = "ERR 451 BOARD_QUEST_ACTIVE\n";
pub const BOARD_QUEST_TAKEN: &str = "ERR 452 BOARD_QUEST_TAKEN\n";
pub const NO_BOARD_QUEST: &str = "ERR 453 NO_BOARD_QUEST\n";
pub const BOARD_SLOT_NOT_FOUND: &str = "ERR 404 BOARD_SLOT_NOT_FOUND\n";
pub const NO_PENDING_ANSWER: &str = "ERR 461 NO_PENDING_ANSWER\n";
