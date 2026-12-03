*This project has been created as part of the 42 curriculum by avauclai, mlorenzo.*

# TAP — The Answer Protocol

A shared-world retro text adventure: a Rust TCP server, a command-line client and a graphical (Bevy) client that all speak the line-based **TAP** protocol (RFC 42TAP).

## Table of contents

- [Description](#description)
- [Instructions](#instructions)
- [Building and Running](#building-and-running)
- [Architecture](#architecture)
- [Protocol Implementation](#protocol-implementation)
- [Combat System](#combat-system)
- [Quest System](#quest-system)
- [World Design](#world-design)
- [Server Logging](#server-logging)
- [Testing](#testing)
- [Group Contributions](#group-contributions)
- [Resources](#resources)
- [Known limitations](#known-limitations)
- [Timeline](#timeline) (development history)

## Description

TAP is a small multiplayer text adventure in the spirit of the old MUDs. Several players connect to one server, explore a shared map, chat on three channels (global, room, group), pick up and drop items, talk to NPCs, complete quests, buy equipment and fight monsters.

The project delivers:

| Component  | Crate         | Description                                                                                                           |
| ---------- | ------------- | --------------------------------------------------------------------------------------------------------------------- |
| Server     | `server`      | Async TCP server (Tokio). Holds the live world state in memory and speaks the TAP protocol.                           |
| CLI client | `client`      | Minimal terminal client. Shows server messages in real time while you type raw protocol commands.                     |
| GUI client | `client_bevy` | Graphical client built with Bevy and egui: 2D rooms, sprites, inventory, quest log, chat box, combat screen, minimap. |
| Domain     | `domain`      | Types shared by the whole workspace (ids, items, equipment, stats, quest stages, groups).                             |
| Database   | `database`    | SQLite persistence (accounts with Argon2 password hashes, quests, inventory, position).                               |
| World data | `world.yaml`  | Static world: rooms, exits, NPCs, items and quests.                                                                   |

All code is Rust, as required (C, C++, Rust, Go or Zig only). No Python is used.

## Instructions

Prerequisites:

- Rust **1.85 or newer** (`client_bevy` uses edition 2024), installed with [rustup](https://rustup.rs).
- GNU Make.
- On Linux, system libraries for Bevy (audio, udev, windowing). On Debian/Ubuntu run `make install-deps-linux`.

Quick start (three terminals, all from the repository root):

```
make install        # fetch dependencies
make run-server     # terminal 1
make run-client     # terminal 2 (CLI)
make run-client-gui # terminal 3 (GUI)
```

The server must be started **from the repository root** because it reads `./world.yaml` and creates `./game.db` and `./logs.json` in the current directory.

## Building and Running

The build tool is **Cargo** (workspace), wrapped by a **Makefile** that provides the standard targets required by the subject (install dependencies, run-server, run-client, run-client-gui, lint, clean).

| Target                                             | What it does                                                                                 |
| -------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| `make install`                                     | Check the toolchain and fetch all crates (`cargo fetch`).                                    |
| `make install-deps-linux`                          | Debian/Ubuntu only: install the system libraries Bevy needs.                                 |
| `make build` (or `make all`)                       | Build the whole workspace (server, CLI, GUI).                                                |
| `make build-server` / `build-client` / `build-gui` | Build one component.                                                                         |
| `make run-server`                                  | Start the server on `0.0.0.0:4243`, reachable from the local network.                        |
| `make run-client`                                  | Start the CLI client (`SERVER_ADDR=ip:4243` to join another machine).                        |
| `make run-client-gui`                              | Start the Bevy GUI client (`SERVER_ADDR=ip:4243` to join another machine).                   |
| `make lint`                                        | `cargo fmt --check` + `cargo clippy -D warnings`. Run `make fmt` first if formatting fails.  |
| `make fmt`                                         | Format the code with rustfmt.                                                                |
| `make test`                                        | Run the unit tests.                                                                          |
| `make clean`                                       | Remove `target/`.                                                                            |
| `make fclean`                                      | `clean` + delete `game.db` and `logs.json` (**all accounts are lost**).                      |
| `make re`                                          | `fclean` then `all`.                                                                         |
| `make help`                                        | List all targets.                                                                            |

Variables:

- `PROFILE=debug` builds without `--release` (faster to compile, but the GUI runs slowly). Default: `release`.
- `LOGS=0` starts the server without the `--logs` flag. Default: `1`. (The server writes its logs in both cases, see [Server Logging](#server-logging).)

Examples:

```
make run-server LOGS=0
make run-client-gui PROFILE=debug
SERVER_ADDR=10.13.3.9:4243 make run-client
```

Both clients connect to `127.0.0.1:4243` unless the environment variable `SERVER_ADDR` gives another address. The server always listens on port 4243.

The code is linted without crate-level `#![allow(...)]` attributes: warnings must be fixed, not silenced.

### Connecting

On connection the server sends a greeting, then you identify yourself:

```
S: OK hello proto=1
C: CONNECT <username> <password>
S: OK connected
S: EVT SESSION skin=default name=<username> room=Start_oasis pos=-1000,215
```

If the username does not exist the account is created with the given password; otherwise the password is verified (`ERR 204 BAD_CREDENTIALS` on failure). `CONNECT <username>` **without a password** opens a temporary *guest* session that is never saved. Until `CONNECT` succeeds, game commands answer `ERR 202 NOT_CONNECTED`.

### CLI client

The CLI client implements the first approach allowed by the subject: **what you type is sent unchanged to the server** (RFC syntax), and everything the server sends is printed immediately, including asynchronous events, because reading the socket and reading stdin run concurrently (`tokio::select!`). `QUIT` ends the program cleanly. We chose this approach because it keeps the CLI a faithful, easy-to-debug view of the protocol; the friendly interface is the job of the GUI.

### GUI client

The GUI client logs in through a login menu (the password is optional), shows the current room as a 2D scene (map layers, collisions, other players, NPCs, mobs and items on the ground), and sends protocol commands on your behalf.

| Key                  | Action                                                                                       |
| -------------------- | -------------------------------------------------------------------------------------------- |
| WASD or ZQSD         | Move; walking off the edge of a room sends `MOVE`                                            |
| E                    | Interact with the closest NPC, enemy or board, or take the closest item                      |
| R                    | Room panel (open by default): name, description, items, NPCs, exits, players and counters, inventory, with a button per action |
| N                    | Command panel: one button per command of the subject, and the server's answer                |
| I                    | Inventory and equipment (equip, use, drop, stat points)                                      |
| U                    | Quest journal (`QUESTS`)                                                                     |
| M                    | Minimap, with the number of players in the room and on the server                            |
| T or Enter           | Chat (Tab changes the channel: Global / Room / Group; `/help` lists the chat commands)       |
| F1                   | Log view: the raw lines sent by the server, and a prompt for raw commands                    |

The chat view is separate from the log view. Fights have their own screen (attack / heavy / magic / item / flee).

**Room panel and other servers.** The room panel (`client_bevy/src/room_panel.rs`) only uses standard replies: `LOOK`, `WHO`, `STATUS` and `INVENTORY`. It refreshes when something changes in the room (presence, items, NPCs, `TAKE`, `DROP`, fights). The GUI recognizes our own server by `EVT SESSION`; with any other RFC 42TAP server it sends no extension by itself (`POS`...), refreshes the panel every 3 seconds, and every action stays available from the panel buttons. Items and NPCs are shown with their display name when it is known, and the id appears on hover; the chat accepts both (`/take PM Sword` or `/take PMsword`).

## Architecture

**Concurrency model.** One Tokio task per TCP connection, all sharing:

- `Arc<WorldData>`: immutable world loaded from `world.yaml` at startup (the loader checks that every exit and reference points to something that exists).
- `Arc<Mutex<ServerState>>`: all live state (players by socket address, items on the ground, NPC hit points, dead NPCs waiting for respawn, active combats, groups).
- `Arc<SqlitePool>`: persistence.
- A `tokio::sync::broadcast` channel of `GlobalEvent`s.

A separate task ticks once per second to respawn dead NPCs and quest items, and another one saves everything on Ctrl-C. Logs are written by a dedicated thread (see [Server Logging](#server-logging)).

**Request path (dispatcher/router).** Each connection task `select!`s between (a) a line arriving from its socket and (b) an event arriving on the broadcast channel.

1. A line is parsed by `GameCommand::parse` (`server/src/commands.rs`) into a typed enum.
2. `handlers::process_command` (`server/src/handlers/mod.rs`) is a **dispatcher/router**: a single `match` on the enum calls one `handle_*` function per command. Handlers mutate the state and return the reply text; the connection task writes it to the socket. We chose a dispatcher over inline handling so that each command lives in its own small function that can be read and tested on its own.
3. Handlers that must notify other players push a `GlobalEvent` with one of the helpers of `events.rs` (`to_player`, `to_room`, `to_group`, `to_all`).

**Event routing.** A `GlobalEvent` carries a message plus an optional target: one player (`target_player`), a room (`target_room`), a group (`target_group`) or everybody. Every connection task receives every event and decides whether to write it, by checking its own player's room/group. An event is never echoed to the player in `sender_addr`.

**Disconnects.** A session has a single exit point: whatever ends it (`QUIT`, EOF, socket error, failed or blocked send), the player is first saved and removed from the world and from its group, and only then are the `PRESENCE LEAVE`, `STATS` and global chat events broadcast, so nobody can interact with a player who is already gone (the members of its group get `GROUP LEAVE`). It is saved before its name is free again, so a client that reconnects at once finds its latest progress. A client that stops reading is dropped after 10 seconds, and a machine that vanished without closing its connection after about 30 seconds (TCP keepalive). A failed or slow send to one client never stops delivery to the others. The `DISCONNECT` log gives the cause: `QUIT`, `connection_lost`, `send_failed` or `server_closed`.

**Persistence.** The subject does not require it, but accounts are saved in `game.db` (SQLite) when the player disconnects and when the server stops: HP, level, XP, gold, room and position, inventory, equipment, stat points, completed quests and quests in progress. The schema is versioned with migrations (`database/migrations/`), applied when the server starts. Guest sessions are never saved.

**Anti-spam.** Per-player cooldowns: 500 ms between `MOVE`, 1 s between attacks, 2 s between `CHAT`. The server also logs flooding patterns (see [Server Logging](#server-logging)).

**Crate layout.**

```
Cargo.toml                   workspace
server/src/main.rs           startup: database, world, listener, tasks
server/src/connection.rs     one client: read lines, run commands, forward events
server/src/tasks.rs          background tasks: NPC respawn, shutdown save
server/src/input.rs          line reading and input validation
server/src/errors.rs         every error line
server/src/events.rs         GlobalEvent and the to_player/to_room/to_group/to_all helpers
server/src/logging.rs        structured JSON logging
server/src/persistence.rs    ground items written back to world.yaml on shutdown
server/src/commands.rs       command parser
server/src/state.rs          live game state
server/src/world.rs          world.yaml data model and lookups
server/src/board_quests.rs   quest-board generator
server/src/handlers/         command handlers (mod.rs = dispatcher), one file per topic:
                             connect, movement, inventory, equip, shop, npc, quest_*,
                             board, combat, magic, heavy, outcome, chat, group, wire, util
domain/                      shared types (ids, items, equipment, quests, groups)
database/                    SQLite access (init, auth, player, model) + migrations
client/                      CLI client
client_bevy/src/             GUI client: main, net, menu, game, map, minimap, shop,
                             interaction, board_quest_ui, and the folders
                             ui/ (inventory, chat, quest, hud), combat/, player/, mob/
world.yaml                   world data
```

## Protocol Implementation

Framing: TCP, UTF-8, one message per line terminated by `\n`. In this README `S:` and `C:` only show who is speaking; they are never sent.

Every command gets **exactly one reply line**, `OK [data]` or `ERR <code> <MESSAGE>`. The server may add `EVT` lines after it. The events our GUI needs beyond the RFC are always separate `EVT` lines, so a client that only knows the RFC can ignore them. (The one exception is `POS`, an extension sent several times per second, which has no reply.)

### Commands implemented

| Command                             | Reply                                                                                                                                  |
| ----------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| `CONNECT <name> [password]`         | `OK connected`                                                                                                                         |
| `LOOK`                              | `OK {"room":{"id","name","description","exits":{"north":"loc.X"}},"players":[],"items":[],"npcs":[]}`                                  |
| `MOVE <direction>`                  | `OK room=loc.<room>`                                                                                                                   |
| `TAKE <id or name>`                 | `OK taken=<item-id>` (case-insensitive, multi-word names work)                                                                         |
| `DROP <id or name>`                 | `OK dropped=<item-id>`                                                                                                                 |
| `INVENTORY`                         | `OK ["bone","dagger"]`, one entry per unit held                                                                                        |
| `TALK <npc>`                        | `OK {"npc","dialogue"}`; also advances quests                                                                                          |
| `ATTACK <enemy>`                    | `OK {"attacker_hp","target_hp","damage","status", ...}`, status is `combat`, `victory` or `defeat`; see [Combat System](#combat-system) |
| `STATUS`                            | `OK {"hp","max_hp","status", ...}`, status is `healthy`, `injured` (half HP or less) or `combat`                                       |
| `QUEST <npc>`                       | `OK {"quest_id","description","reward","status", ...}`: accepts the NPC's next quest (`available`), or describes the one in progress (`active`) |
| `QUESTS`                            | `OK [{"quest_id","status","progress", ...}]`, active quests then completed ones                                                        |
| `WHO`                               | `OK {"room":[...],"server":N}`                                                                                                         |
| `CHAT <GLOBAL\|ROOM\|GROUP> <text>` | `OK`                                                                                                                                   |
| `GROUP CREATE`                      | `OK group=<id>`                                                                                                                        |
| `GROUP INVITE <player>`             | `OK`                                                                                                                                   |
| `GROUP JOIN <leader>`               | `OK group=<id>`                                                                                                                        |
| `GROUP LEAVE`                       | `OK`                                                                                                                                   |
| `QUIT`                              | `OK bye`, then the connection is closed                                                                                                |

### Events

Standard: `EVT ROOM PRESENCE ENTER|LEAVE <name>`, `EVT ROOM CHAT`, `EVT GLOBAL CHAT`, `EVT GROUP INVITE|JOIN|LEAVE|CHAT`, `EVT STATS players=<count>`.

Extensions: `EVT SESSION`, `EVT ROOM MOVED|COMBAT|POS|PRESENCE ROSTER|MOB_SPAWN|MOB_DESPAWN|BOARD_SPAWN|ITEM_SPAWN|ITEM_DESPAWN`, `EVT GROUP INVITE_SENT|DISBAND`, `EVT COMBAT START|HIT|STUN|STUN_APPLIED|STUN_HIT|FLEE_FAILED|END`, `EVT PLAYER_STATS`, `EVT CHAR_STATS`, `EVT INV_DATA`, `EVT EQUIP_DATA`, `EVT GOLD`, `EVT STAT_POINTS`, `EVT SHOP`, `EVT BOARD_QUESTS`, `EVT QUEST_DATA`, `EVT QUEST_UPDATE`, `EVT QUEST_RESET`, `EVT DIALOGUE`, `EVT DIALOGUE_CHOICE`.

### Errors

Every error line is defined in `server/src/errors.rs`. The RFC codes are used as specified: `201 NAME_IN_USE`, `301 NO_EXIT`, `401 NOT_IN_GROUP`, `402 ALREADY_IN_GROUP`, `404 ITEM_NOT_FOUND` / `ITEM_NOT_IN_INVENTORY` / `NPC_NOT_FOUND`, `405 NPC_NOT_HOSTILE`, `406 NO_QUEST_AVAILABLE`. `900 CONNECTION_FAILED` and `901 SEND_FAILED` are reported by the clients, when there is no server to answer.

The RFC defines no code for the other situations, so we added: `202 NOT_CONNECTED`, `203 ALREADY_CONNECTED`, `204 BAD_CREDENTIALS`, `205 INVALID_NAME`, `302 EXIT_LOCKED`, `400 MALFORMED_COMMAND` / `LINE_TOO_LONG` / `INVALID_ENCODING` / `CONTROL_CHARACTER` / `UNKNOWN_SCOPE` / `UNKNOWN_STAT`, `404 PLAYER_NOT_FOUND` / `GROUP_NOT_FOUND` / `BOARD_SLOT_NOT_FOUND`, `411`-`413` (group invitations), `421`-`425` (items and equipment), `429 MOVE_COOLDOWN` / `ATTACK_COOLDOWN` / `CHAT_COOLDOWN`, `431`-`433` (shop), `441`-`443` (stat points), `444 NOT_IN_COMBAT`, `451`-`453` (quest board), `461 NO_PENDING_ANSWER`, `500 INTERNAL_ERROR`.

### Input validation

Implemented in `server/src/input.rs`. A bad line is answered with an error and never closes the connection.

- **Framing:** lines are rebuilt from the TCP stream, whether they are split over several packets or several arrive in one. A line that is not ended by `\n` when the connection closes is not executed.
- **Length:** 1024 bytes per line at most, the value recommended by the RFC (`ERR 400 LINE_TOO_LONG`). Longer lines are discarded as they arrive, so they use no memory.
- **Encoding:** lines that are not valid UTF-8 are refused (`ERR 400 INVALID_ENCODING`).
- **Control characters:** refused (`ERR 400 CONTROL_CHARACTER`), except the tab, so a player cannot send escape sequences to the other terminals.
- **Names:** 1 to 32 Unicode characters. `Server` (used by the server's own messages), `:` and `|` (separators in our events) and invisible characters are refused (`ERR 205 INVALID_NAME`).
- **Positions:** `POS` refuses `NaN`, infinite and out-of-range values.

### Deviations and extensions

| Area            | Behaviour here                                                                                       | Reason                                                                                          |
| --------------- | ---------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------- |
| `CONNECT`       | Takes an optional password. Without it (RFC syntax) the session is a guest that is never saved.      | Persistent accounts; the GUI has a login form.                                                  |
| `WHO`, `TALK`   | Reply in JSON, as in the examples of the subject. The RFC shows `OK players=<count>` and plain text. | The subject and the RFC disagree; the JSON form carries more information.                       |
| JSON replies    | `ATTACK`, `STATUS`, `QUEST` and `QUESTS` have extra fields next to the RFC ones.                     | Level, gold, loot, objectives. Unknown fields can be ignored.                                   |
| `QUEST`         | Also starts the quest. `available` means it was just offered and accepted.                           | The RFC has no separate command to accept a quest.                                              |
| `GROUP JOIN`    | Needs an invitation to that group (`ERR 413 NOT_INVITED`).                                           | Group chat is private.                                                                          |
| `MOVE` in fight | Leaving the room ends the fight.                                                                     | A client that only knows the RFC has no `FLEE` command and must not be stuck.                   |
| Extra commands  | `GROUP`, `GROUP ACCEPT`, `POS`, `INTERACT`, `ANSWER`, `EQUIP`, `UNEQUIP`, `EQUIPMENT`, `INFO`, `USE`, `STATUP`, `STATRESET`, `BUY`, `BOARD_QUESTS`, `BOARD_TAKE`, `BOARD_ABANDON`, `FLEE` (aliases `ESCAPE`, `FUIR`), `ATTACK_MAGIC`, `ATTACK_HEAVY`, `ATTACK_MAGIC_HEAVY`. | Needed by the GUI (position sync, NPC interaction, equipment, shop, board) and by combat. |
| Extra events    | The extension events listed above.                                                                   | Same reason.                                                                                    |

## Combat System

Combat is **turn-based and resolved server-side**. A player starts or continues a fight by sending `ATTACK <enemy>`. (In the GUI, the E key sends `INTERACT`, which opens the fight screen without striking; the ATTACK buttons send `ATTACK`, whose first hit opens it.) Only NPCs with `role: enemy` can be attacked, and only in the player's current room.

**Initiative order.** There is no initiative roll: the player always acts first. Each attack command is one round: the player strikes, and if the enemy survives it counter-attacks immediately. We chose this because the server is request/response: the player's command is what advances the turn, and a fixed order keeps fights predictable for the GUI turn animation.

**Damage formulas.**

```
physical power   = stats.damage + weapon damage        (+20% with the strength medaillon)
magic power      = stats.special_damage                (+12 with the magic staff, +20% of special_damage with the magical strength medaillon)

physical damage  = max(1, 10 + physical power - enemy.defense)
magic damage     = max(1, 5 + magic power - enemy.special_defense)
heavy bonus      = max(1, 75% of max(1, power - enemy defense))        (added to the damage above)

damage_to_player = max(1, enemy.damage - (defense + armor defense))    (special_defense instead of defense after a magic attack)
```

- Players start with **100 HP** (`max_hp`, raised by level-ups through stat points); enemies have their own `hp`, `damage`, `defense`, `special_defense` and `exp_reward` in `world.yaml`.
- `STATUS` returns the current HP, the combat status, level, XP, gold and location as JSON.
- Every attack is rate-limited to one per second (`ERR 429 ATTACK_COOLDOWN`).
- Combat results are broadcast: the other players of the room receive `EVT ROOM COMBAT {"player","target","damage","target_hp","damage_taken","status", ...}` for every attack (status `combat`, `victory` or `defeat`) and when somebody flees (`fled`). `EVT ROOM MOB_DESPAWN` tells them that a monster died, and everybody who was fighting it gets `EVT COMBAT XP_SHARE <xp>` then `EVT COMBAT END target_gone`. The monster's XP is split evenly (rounded up) between the killer and the players still fighting it; gold, loot and quest progress go to the killer. Deaths are also announced in the global chat.

**Combat commands (our additions to the base `ATTACK`).**

| Command                                  | Effect                                                                                                                               |
| ---------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| `ATTACK_MAGIC <enemy>`                   | Same exchange, scaling on `special_damage` against `special_defense`.                                                                |
| `ATTACK_HEAVY <enemy>`                   | Physical hit plus the heavy bonus. The player is then **stunned for one turn**: the enemy gets a free counter-attack (`EVT COMBAT STUN_*`). |
| `ATTACK_MAGIC_HEAVY <enemy>`             | Same heavy mechanic with the magic formula.                                                                                          |
| `FLEE` (aliases `ESCAPE`, `FUIR`)        | **75% chance** to escape: the fight ends (`EVT COMBAT END flee`). On failure the player stays in combat (`EVT COMBAT FLEE_FAILED`). Outside a fight: `ERR 444 NOT_IN_COMBAT`. |
| `USE <potion>`                           | Out of the attack menu: consumes a potion and heals a percentage of `max_hp`.                                                        |

There is no separate `DEFEND` command: defence is handled by the `defense` / `special_defense` stats, armor and potions, and by choosing `FLEE` when a fight goes badly. This is a conscious design choice (the combat stays centred on the stats the player invests in with `STATUP`).

**Rewards.** When the enemy reaches 0 HP the player gains `exp_reward` XP (plus the experience medaillon bonus), the loot table is rolled by percentage, kill-quest counters advance, and the mob respawns after its `respawn_time` (default 30 s). A level-up restores all HP. Each level costs `4*level^2 + 56` XP and gives **3 stat points**, spent with `STATUP <damage|special_damage|defense|special_defense|max_hp>` (`max_hp` gives +5 per point, the others +1). `STATRESET` (the "Reset points" button in the inventory) refunds every spent point; it is refused during a fight.

**Death.** When the player reaches 0 HP the death is announced on the global chat and logged (`DEATH`), the player respawns in the safe start room `Start_oasis` with **30% of their maximum HP** (minimum 1), and the fight ends.

## Quest System

Quests are declared in `world.yaml` and driven by the server (`server/src/handlers/quest_*.rs` and `npc.rs`).

**Structure.** A quest has an id, a name, a description, a giver NPC and rewards (experience, gold and/or items). It is either a single objective (`deliver_item`, `deliver_items` or `talk_to_npc`: bring the items to an NPC, or talk to it) or a list of **stages**, each with one objective:

| Objective            | Completed when                                                                                                                            |
| -------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| `talk_to_npc`        | The player talks to the target NPC.                                                                                                       |
| `fetch_item`         | The player talks to the quest giver while carrying the item; the item is **consumed** from the inventory.                                 |
| `kill_mob` (`count`) | The player kills the target NPC `count` times (a per-player counter is kept).                                                             |
| `answer_dialogue`    | The player answers the NPC with the expected answer (`ANSWER <npc> <answer>`). A wrong answer can show a custom line and reset the quest. |

**Progression and validation.** Talking to the giver starts the quest; every stage is validated server-side (the client never says "I did it"), and the NPC dialogue changes with the stage. When the last stage is validated the quest is completed, moved to `completed_quests`, and the reward is granted, then `EVT QUEST_UPDATE` is sent. `QUEST <npc>` accepts a quest without the dialogue, and `QUESTS` returns the active and completed quests as a JSON array.

**Saving.** Completed quests and quests in progress (stage and kill counter) are saved with the account and restored on login. Saved progress that no longer matches `world.yaml` (unknown quest or stage) is ignored. Board quests are kept in memory by the server: they survive a reconnection but not a server restart.

**Rewards.** Experience (which can level the player up), gold, and items. Rewards listing the same item several times give several units.

**Quests shipped.**

| Quest                                 | Giver    | Objective                                                        | Reward                                            |
| ------------------------------------- | -------- | ---------------------------------------------------------------- | ------------------------------------------------- |
| The Answer Protocol (`main_quest`)    | Queen    | Bring back the `graal`, dropped by the Basilic in `Cave4`        | `urbosas_cimeter`, `temple_pass`, 1000 EXP        |
| Temple Threat (`quest_dragon_eye`)    | Queen    | Kill the dragon (`Drake`) in `Temple4`                           | 500 EXP                                           |
| Dory's Gift (`quest_dory`)            | Dory     | Answer the question correctly (`yes`)                            | `magical_strength_medaillon`, 50 EXP              |
| Sir Gragas' Errand (`quest_gragas`)   | Gragas   | Talk to the Queen, then report to Gragas                         | 200 gold                                          |
| Soufiane's Merch (`quest_soufiane`)   | Soufiane | Bring the `PMsword` (on the ground in `Oasis2`, or from Forgeon) | `strength_medaillon`                              |
| Jamato's Armor (`quest_jamato`)       | Jamato   | Bring 10 `bone` (skeletons)                                      | `bone_armor`                                      |
| Remy's Diamonds (`quest_remy`)        | Remy     | Bring 4 `diamond` (golems)                                       | `xp_medaillon`, 250 EXP                           |
| Zek's Potions (`quest_zek`)           | Zek      | Talk to Zek                                                      | 3 `healing_potion`                                |

The temple is locked: going from `Castle` to `Temple1` needs the `temple_pass` of the main quest (`ERR 302 EXIT_LOCKED` otherwise).

**Board quests** (replayable): the notice boards in `Start_oasis` and `Oasis2` share a pool of 6 kill quests generated by the server (kill 2-10 skeletons, golems or bandits, 10-20 gold per required kill). `BOARD_QUESTS` lists them, `BOARD_TAKE <slot>` locks one to a player, `BOARD_ABANDON` gives it back, and a completed slot is regenerated.

Quest items are flagged `type: quest`: they cannot be dropped. Like any item, taking one removes it from the room for everybody. It comes back 60 seconds later as a new instance, so every player can do the quest, but a player who holds it, or who completed its quest, does not see it and cannot take a second one.

## World Design

19 rooms in a hub-and-spoke layout around the spawn room `Start_oasis`, with exits `north/south/east/west`. Every exit is reciprocal.

| Room                  | Exits                                                                                      |
| --------------------- | ------------------------------------------------------------------------------------------ |
| `Start_oasis` (spawn) | north `Wild2`, east `Wild4`, south `Wild6`, west `Wild3`                                   |
| `Wild1`               | south `Wild3`, east `Wild2`                                                                |
| `Wild2`               | west `Wild1`, south `Start_oasis`                                                          |
| `Wild3`               | north `Wild1`, east `Start_oasis`                                                          |
| `Wild4`               | north `City`, east `Wild5`, south `Oasis2`, west `Start_oasis`                             |
| `Wild5`               | west `Wild4`                                                                               |
| `Wild6`               | north `Start_oasis`, west `Cave1`                                                          |
| `Oasis2`              | north `Wild4`, east `Wild7`                                                                |
| `Wild7`               | west `Oasis2`                                                                              |
| `City`                | south `Wild4`, east `Castle`                                                               |
| `Castle`              | west `City`, east `Temple1`                                                                |
| `Cave1`               | east `Wild6`, west `Cave2`                                                                 |
| `Cave2`               | east `Cave1`, south `Cave3`                                                                |
| `Cave3`               | north `Cave2`, south `Cave4`                                                               |
| `Cave4`               | north `Cave3`                                                                              |
| `Temple1` – `Temple4` | a corridor: west back towards `Castle`, east towards `Temple4` (`Temple4` is the dead end) |

- **Loop:** `Start_oasis → Wild2 → Wild1 → Wild3 → Start_oasis` (full circuit).
- **Optional branches:** `Wild5` (dead end), `Oasis2 → Wild7` (dead end), `Wild6 → Cave1..4` (caves, quest item), `Wild4 → City → Castle → Temple1..4` (final boss).

| Zone   | Rooms               | Content                                                                                                                                       |
| ------ | ------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| Spawn  | `Start_oasis`       | Gragas, Jamato, Fatih; quest board; a `bone` on the ground; `xp`, a 1 HP target that gives XP and gold, meant for tests and evaluations.        |
| Wilds  | `Wild1`–`Wild7`     | Skeletons in `Wild1`, `Wild2` and `Wild3`; two guards in `Wild4`; Zek and two bandits in `Wild5`; Mage and a rat in `Wild6`; Remy and two golems in `Wild7`. |
| Oasis  | `Oasis2`            | Anwar, Forgeon (merchant), Axel, Elyesa; quest board; `PMsword` on the ground.                                                                  |
| City   | `City`, `Castle`    | The Queen, Dory, Oguzhan, Soufiane and two guards in `City`; the temple guard in `Castle`.                                                      |
| Caves  | `Cave1`–`Cave4`     | Rats in `Cave1` and `Cave2`, the skeleton leader in `Cave3`, the Basilic in `Cave4`.                                                            |
| Temple | `Temple1`–`Temple4` | A sand monster in each of `Temple1` to `Temple3`, the dragon in `Temple4`.                                                                      |

**NPC roles:** enemies (17), quest givers (Queen, Dory, Gragas, Soufiane, Jamato, Remy, Zek), a merchant (Forgeon, `BUY`), notice boards (2) and dialogue-only NPCs (guards, villagers).

| Enemy                                  | HP  | Damage | Defense / special | EXP  | Gold | Drops                                  | Respawn |
| -------------------------------------- | --- | ------ | ----------------- | ---- | ---- | -------------------------------------- | ------- |
| Squeletton (`Squeletton`, `1`, `2`)    | 50  | 1      | 2 / 1             | 65   | 5    | `bone` 80%                             | 10 s    |
| Rat (`Rat`, `Rat1`, `Rat2`)            | 100 | 10     | 5 / 4             | 115  | 8    | `healing_herb` 30%, `bone` 20%         | 20 s    |
| Golem (`Golem1`, `Golem2`)             | 100 | 10     | 15 / 5            | 100  | 8    | `diamond` 70%                          | 10 s    |
| Bandit (`bandit1`, `bandit2`)          | 120 | 20     | 15 / 5            | 150  | 12   | `healing_herb` 50%                     | 15 s    |
| Squeletton leader (`leader_Squeletton`) | 200 | 20    | 10 / 10           | 265  | 20   | `bone` 80%, `dagger` 5%                | 20 s    |
| Sand Monster (`sandmonster1` to `3`)   | 200 | 30     | 15 / 20           | 400  | 25   | -                                      | 30 s    |
| Basilic (`Basilic`, boss)              | 300 | 30     | 20 / 10           | 500  | 100  | `graal` 100%                           | 4 min   |
| Dragon (`Drake`, boss)                 | 600 | 50     | 30 / 30           | 1000 | 250  | `dragon_eye` 100%                      | 40 min  |

**Items** (19 in `world.yaml`):

| Kind        | Items                                                                                                              | Where                                                            |
| ----------- | ------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------- |
| Weapons     | `dagger` (5), `PMsword` (5), `steel_sword` (12), `urbosas_cimeter` (25), `magic_staff` (12 magic), `Excalibur` (999) | Drop, ground, shop, main quest; the last two are not placed in the world |
| Armor       | `leather_armor` (3), `bone_armor` (5), `steel_armor` (7)                                                           | Shop, quest                                                      |
| Medaillons  | `strength_medaillon` (+20%), `magical_strength_medaillon` (+20%), `xp_medaillon` (+50% EXP)                        | Quests                                                           |
| Consumables | `healing_potion` (50% HP), `healing_herb` (25% HP)                                                                 | Shop, quest, drops                                               |
| Key items   | `graal`, `dragon_eye`, `temple_pass`                                                                               | Bosses, main quest                                               |
| Materials   | `bone`, `diamond`                                                                                                  | Ground, drops                                                    |

Forgeon sells `healing_potion` (20 gold), `PMsword` (50), `steel_sword` (100), `leather_armor` (100) and `steel_armor` (200).

**Loading.** `world.yaml` is validated when the server starts: ids must be unique, and every exit, NPC, item, drop, shop item, quest reference and quest dialogue (quest and stage) must exist, otherwise the server refuses to start.

## Server Logging

The server logs every event as **one JSON object per line**, always with the same five fields: `timestamp` (local time with microseconds and time zone, RFC 3339), `level`, `event`, `player` (`anonymous` before login, `server` for the server itself) and `details`.

```
{"details":{"ip":"127.0.0.1","port":51234,"type":"new"},"event":"CONNECT","level":"INFO","player":"alice","timestamp":"2026-11-30T14:02:11.482913+01:00"}
{"details":{"addr":"127.0.0.1:51234","raw":"ATTACK Squeletton"},"event":"COMMAND","level":"INFO","player":"alice","timestamp":"2026-11-30T14:02:15.103377+01:00"}
{"details":{"attacker_hp":99,"damage":8,"damage_taken":1,"status":"combat","target":"Squeletton","target_hp":42},"event":"COMBAT","level":"INFO","player":"alice","timestamp":"2026-11-30T14:02:15.103402+01:00"}
```

**Outputs.** Every line is appended to `logs.json`, in the directory the server is started from (generated at runtime, not versioned). `INFO` and `WARN` lines also go to stdout, and `ERROR` lines to stderr.

**Performance.** The code that logs only puts the line in a queue, because it often holds the lock on the game state. A dedicated thread writes to the disk and to the console, in batches. If nobody reads the console and the queue (16384 lines) fills up, new lines are dropped and counted in a `LOGS_DROPPED` entry: the game is never slowed down. The queue is flushed when the server stops.

**Levels.** `INFO` for normal events; `WARN` for refused commands (`RESPONSE` with an error code), `AUTH_FAIL`, `INVALID_INPUT`, `ABUSE_PATTERN`, `EVENTS_LOST`, `UNKNOWN_ROOM`, `NETWORK` and `LOGS_DROPPED`; `ERROR` for our own failures: `DB_ERROR`, `SAVE_ERROR`, `ACCEPT_ERROR`, `SERVER_ERROR`, `INTERNAL_ERROR` (a panic) and `RESPONSE` with a `5xx` code.

**Events.**

| Topic       | Events                                                                                                                                                                        |
| ----------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Connections | `CONNECTION_OPENED` / `CONNECTION_CLOSED` for every TCP connection, even without login; `CONNECT` (account type `new`, `returning` or `guest`), `DISCONNECT` and `AUTH_FAIL`. All have the IP address and port. Closing events have the reason: `QUIT`, `connection_lost`, `send_failed` or `server_closed`. |
| Commands    | `COMMAND` for every command, with its parameters; `RESPONSE` for every reply, with `code` when it is an error.                                                                  |
| Items       | `TAKE`, `DROP` (with the room and the unique id of the item), `LOOT`, `BUY`, `ITEM_USED`, `ITEM_DELIVERED`, `ITEM_RESPAWN`, `EQUIP`, `UNEQUIP`.                                                 |
| NPCs        | `TALK`, `ANSWER`, `QUEST_REQUEST`, `NPC_RESPAWN`.                                                                                                                               |
| Combat      | `COMBAT_START` (opened with `INTERACT`; with `ATTACK`, the first `COMBAT` entry), `COMBAT` (result of every attack, including victory and defeat), `FLEE`, `DEATH`.                                                      |
| Quests      | `QUEST_START`, `QUEST_PROGRESS`, `QUEST_COMPLETE` (with the rewards), `QUEST_RESET`; `BOARD_TAKE`, `BOARD_PROGRESS`, `BOARD_COMPLETE`, `BOARD_ABANDON`.                         |
| Movement    | `MOVE` (from, to).                                                                                                                                                              |
| Abuse       | `ABUSE_PATTERN`, `INVALID_INPUT`.                                                                                                                                               |
| Server      | `SERVER_START`, `SERVER_STOP`, `PLAYER_SAVED`, `WORLD_SAVED`, and the warnings and errors above.                                                                                |

`POS` is the one command that is not logged: it is an extension sent several times per second by the GUI. `CONNECTION_CLOSED` gives the total number of lines received. A refused `POS` is logged like any other command.

Passwords are never logged: `CONNECT alice secret` is written as `CONNECT alice ***`. For a line refused with `INVALID_INPUT` only the reason and the size are logged, never the content.

**Abuse detection.** `ABUSE_PATTERN` is logged in two cases: `rapid_connections` when one IP opens 5 or more connections within 10 seconds, and `command_flooding` when a connection sends 25 or more commands within 2 seconds (logged at most every 5 seconds). Spam is also limited by cooldowns (`ERR 429 MOVE_COOLDOWN`, `ATTACK_COOLDOWN`, `CHAT_COOLDOWN`).

**Monitoring.** Follow the log live with `tail -f logs.json`, or filter it with `jq`:

```
jq -c 'select(.level != "INFO")' logs.json                          # every problem
jq -c 'select(.event == "COMBAT" and .player == "alice")' logs.json # alice's fights
jq -r 'select(.event == "ABUSE_PATTERN" or .event == "AUTH_FAIL")
       | [.timestamp, .event, .player, (.details.ip // .details.addr)] | @tsv' logs.json
```

Repeated `AUTH_FAIL`, `INVALID_INPUT` or `ABUSE_PATTERN` entries from one IP indicate guessing or flooding.

## Testing

`make test` runs the unit tests (input validation, world validation, logging, protocol parsing and room panel of the GUI, quest board) and `make lint` checks the code. The rest is tested by hand: start the server (`make run-server`) and open clients with `make run-client` (or `nc 127.0.0.1 4243`). `MOVE` has a 500 ms cooldown, so wait between moves when pasting scripts.

**Multiplayer.** Open two CLI clients.

```
(client 1) CONNECT alice pw1
(client 2) CONNECT bob pw2
(client 1)  <- EVT ROOM PRESENCE ENTER bob
(client 1) WHO                    -> OK { "room": ["alice", "bob"], "server": 2 }
(client 1) CHAT GLOBAL hello      -> OK, then both clients get EVT GLOBAL CHAT alice hello
(client 1) MOVE north             -> bob sees PRESENCE LEAVE alice
(client 2) CHAT ROOM hi           -> alice does NOT receive it (different rooms)
```

Test items in `Start_oasis` by having alice `TAKE bone` and then `LOOK` from bob's client: the item is gone for bob, and `TAKE bone` answers `ERR 404 ITEM_NOT_FOUND`. After `DROP bone` it is visible and takeable again. Names with spaces work too: `TAKE PM Sword` in `Oasis2`. Test disconnects by killing one client with Ctrl-C: the other must see `PRESENCE LEAVE` and keep working.

**Groups.** `GROUP CREATE` (alice), `GROUP INVITE bob`, `GROUP JOIN alice` (bob), `CHAT GROUP hi`, `GROUP`, `GROUP LEAVE`.

**Combat.** From `Start_oasis`, `MOVE west` reaches `Wild3`, where `LOOK` shows `Squeletton`. Send `ATTACK Squeletton` repeatedly (at least 1 s apart; faster answers `ERR 429 ATTACK_COOLDOWN`). Check the JSON of each reply, `STATUS`, the XP gain and the `MOB_DESPAWN` event on kill; it respawns after 10 s. A second client in the room sees every hit as `EVT ROOM COMBAT`. Also try `ATTACK_MAGIC`, `ATTACK_HEAVY` (the next turn the enemy hits for free), `FLEE` (it succeeds about 3 times out of 4; outside a fight it answers `ERR 444 NOT_IN_COMBAT`), `ATTACK Gragas` (`ERR 405 NPC_NOT_HOSTILE`) and `ATTACK nobody` (`ERR 404 NPC_NOT_FOUND`).

For the death path, fight the Basilic with a new player: from `Start_oasis` go `south, west, west, south, south` to `Cave4` and `ATTACK Basilic`. You must reappear in `Start_oasis` with 30% HP.

To test the bosses quickly, `ATTACK xp` in `Start_oasis` gives many levels, then spend the points with `STATUP damage`, `STATUP defense` and `STATUP max_hp`.

**Quests.**

- *Dory's Gift:* `Start_oasis → east (Wild4) → north (City)`, `TALK Dory`, then `ANSWER Dory yes`. Expect the quest completion message, +50 XP and the medaillon in `INVENTORY`. With another player, answer `no` first to check that the quest is reset.
- *Sir Gragas' Errand:* `QUEST Gragas` in `Start_oasis`, `TALK Queen` in `City`, then `TALK Gragas` again: +200 gold. Check `QUESTS` after each step (`0/2`, `1/2`, completed).
- *Soufiane's Merch:* `TAKE PM Sword` in `Oasis2`, then `TALK Soufiane` in `City`. The sword disappears for everybody and is back after 60 seconds, but not for the player who already has it.
- *The Answer Protocol and Temple Threat:* `TALK Queen` in `City` starts both. Kill the Basilic in `Cave4` (it drops the `graal`) and `TALK Queen` again: the graal is handed over and you receive the temple pass. Then go `City → east (Castle) → east (Temple1)` ... `Temple4` and defeat `Drake`.
- *Board:* in `Start_oasis`, `BOARD_QUESTS`, `BOARD_TAKE 1`, kill the requested mobs, then check the reward and the regenerated slot; `BOARD_ABANDON` releases a taken quest.

**Persistence.** Quit, restart the server and `CONNECT` again with the same name and password: level, XP, inventory, room, position and quests (completed and in progress) are restored; a wrong password answers `ERR 204 BAD_CREDENTIALS`. A guest session (`CONNECT bob` without password) is not saved.

**Logging and abuse.** `tail -f logs.json` while playing: every command and response must appear. Open 5 connections within 10 seconds, or paste 25 commands at once, and look for `ABUSE_PATTERN`.

## Group Contributions

Based on the development history (see [Timeline](#timeline)):

| Member       | Responsibilities                                                                                                                                                                                                                                                                                                                                                                                               |
| ------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **avauclai** | Core architecture (async TCP server, command parser), world loading from YAML, navigation and chat, GUI work: login menu, inventory UI, quest UI, health/XP bars, chat box, room transitions, mob placement, `E` interaction, combat system and its QTE design.                                                                                                                                                |
| **mlorenzo** | Domain crate and shared types, inventory and quest delivery, SQLite persistence, sprites/maps/layers/collisions/minimap for the Bevy client, player movement and animation, world design (`world.yaml`), NPC dialogues and characters, multi-stage quest system, inventory UI redesign (silhouette/tabs/medaillon), shop system, stat points, item stat bonuses, combat turn-sequencing and sub-menu overhaul, quest board, logging, README, Makefile. |

By component: **server** and **CLI client** (both members), **GUI client** (both; avauclai for login/inventory/quests/chat/combat basics, mlorenzo for maps/minimap/player/shop/combat sequencing), **world design** (mlorenzo), **database** (mlorenzo).

## Resources

References:

- The Rust Programming Language: [https://doc.rust-lang.org/book/](https://doc.rust-lang.org/book/)
- Tokio tutorial and API (TCP, `select!`, `broadcast`): [https://tokio.rs/tokio/tutorial](https://tokio.rs/tokio/tutorial)
- Bevy engine and book: [https://bevyengine.org/learn/](https://bevyengine.org/learn/) and `bevy_egui`
- `serde`, `serde_yaml`, `serde_json`, `sqlx` (SQLite), `argon2` crate documentation
- RFC 9293 (TCP) and the attached RFC 42TAP
- Background on MUDs (Multi-User Dungeons)

**How AI was used.** During the development, AI was used for research and to write repetitive code faster, such as basic functions and structs.

In November 2026 we also used an AI coding assistant (Claude Code) to compare the project with the subject and the RFC, and to write the resulting changes:

- protocol: RFC reply formats and error codes, in the server and in the message parsing of both clients;
- server robustness: disconnections, input validation, password masking;
- logging: the writer thread and most of the events;
- gameplay: combat events for the room, `FLEE`, unique quest items, saving of quest progress;
- lint fixes, formatting, the unit tests of these parts, and the matching sections of this README.

It also ran end-to-end tests against the server, with scripts that are not part of the repository.

## Known limitations

- `POS` commands are not logged one by one (see [Server Logging](#server-logging)).
- Accounts are saved on disconnection and on Ctrl-C only: a killed server loses the progress of the connected players.
- A database used by this version cannot be opened by an older version of the server (migration 9).
- On Ctrl-C the items on the ground are written back to `world.yaml`.
- A guest who disconnects keeps its board quest, so its slot stays taken until the server restarts.
- Player names are case-sensitive (`Alice` and `alice` are two players), and the number of connections is not limited.
- With another group's server, the GUI plays from the room panel: the scene has no map, NPC or item sprites, because they come from our own events, and the E key, the fight screen and the inventory window (I) need our server.
- There is no `HELP` command.

## Timeline
````
09/06/2026:
    avauclai:
        - Core Architecture: Set up an async TCP server using tokio and a custom text-command parser.
        - World Generation: Implemented dynamic loading for rooms, items, and NPCs from a world.yaml file.
10/06/2026
	avauclai
    	- Navigation & Chat: Added room-to-room movement, area scanning (look), and proximity-filtered chat.
		- Set up the Cargo workspace and port 4243, prevented item duplication and separated quest items from droppable items
11/06/2026:
	mlorenzo:
		- Created the classes for all instances
        - Inventory & Quests: Created item management (take, drop) and an NPC quest delivery system (talk) with EXP/item rewards.
	avauclai:
		- Added monster stats and loot drops, NPC respawn, the INFO command, equipment and armor
12/06/2026:
	mlorenzo:
		- Added a database in sql persistant throughought the restart and logs of the game/players
		- Adapted the serveur/main.rs and serveur/handlers.rs to match the database
	avauclai:
		- Large refactor of the server: command handlers moved out of main.rs
16/06/2026:
	mlorenzo:
		- Organized all the sprites, items, pnj and zones requiered for the game
		- Adapted the classes for the missing variables
27/06/2026:
	mlorenzo:
		- Added a domain crate to hold all of the common classes and identification to specify them throughout the all project
		- Adapted the classes from classes.rs in the real program
		- Changed all of the returns from the program from french to english
06/07/2026:
	mlorenzo:
		- Added a first map of the oasis in the map.rs for the bevy client
07/07/2026:
	mlorenzo:
		- Added the sprite of the skin to the DB
		- Implemented a first version of the player for bevy client
10/07/2026:
	mlorenzo:
		- Added a toggle chat for textual commands on the bevy client
		- Added the ZQSD movement
		- Added animation based on the direction with basic sprites (to be modified)
		- Added dynamic map building from the actual room of the player
	avauclai:
		- Added the GROUP commands, a new XP and level formula, and the first mob sprites, chest and font
11/07/2026:
	mlorenzo:
		- Added the possibility to see other player connected in your room
		- Reorganisation of the files in bevy client
19/07/2026:
	mlorenzo:
		- Improved the world.yaml to make the move between zone possible
04/08/2026:
	mlorenzo:
		- Improved world.yaml
		- Checked up on the sprites and there composition to adapt to the code
05/08/2026:
	avauclai:
		- Added a first version of the inventory UI
		- Added first version of Login Menu
		- Fixed the display of the player position in the Bevy client
06/08/2026:
	avauclai:
		- Fixed the teleportation bug
		- Working draft of the inventory UI
07/08/2026:
	avauclai:
		- Updated the README
12/08/2026:
	mlorenzo:
		- Added the move between zones through the bevy client
18/08/2026:
	mlorenzo:
		- Added collision in the maps
		- Position of player showed
	avauclai:
		- Room Transition
		- Mob function placing
		- "E" Interaction Button
19/08/2026:
	avauclai
		- Quest UI
		- Health and XP Bar UI
		- Added the loading screen between rooms
20/08/2026:
	avauclai:
		- Implemented the health and XP bars in the GUI and the server events behind them
21/08/2026:
	avauclai
		- Inventory UI V2
		- Close button
		- Weapon icon on inventory
25/08/2026:
	mlorenzo:
		- Edited the world.yaml for the last map zone to implement
		- linked the lasts map except for the cave3 and cave4
26/08/2026:
	mlorenzo:
		- Edited exit from maps to link, and corrected the issues with the temple link 
		- Dealt with the perspective issue
		- Did some layer files
10/09/2026:
	avauclai:
		- First reflection about the combat system and QTE, highlighting the problems encountered and solutions.
18/09/2026:
	mlorenzo:
		- Implemented the minimap system
		- Added x cords to layer files parser
04/10/2026:
	mlorenzo:
		- Added the collisions for all the maps
06/10/2026:
	avauclai:
		- Updated the README
07/10/2026:
	mlorenzo:
		- Corrected the issue with the parser for the layers
		- Did some layers files
08/10/2026:
	avauclai:
		- Added the combat background maps
09/10/2026:
	mlorenzo:
		- Change the debug format for a more explicit display
		- Did layers files for all the maps except dungeons
	avauclai:
		- Added the UI chatbox
10/10/2026:
	mlorenzo:
		- Finished the mandatory exit point to not be stuck
		- Finished all of the perspectives
	avauclai:
		- Added the combat system
11/10/2026:
	mlorenzo:
		- write the characters
		- Made some sprites
		- Improved the interactions and talk with pnj
12/10/2026:
	avauclai:
		- Adjusted the position of NPCs in the combat system page
13/10/2026:
	mlorenzo:
		- Finished the implementation of the map with the shadows
		- edited the PNJ a bit
14/10/2026:
	avauclai:
		- Added the chat box fade-out
15/10/2026:
	avauclai:
		- Added the combat button images
19/10/2026:
	avauclai:
		- Improved the combat screen: action menu, animated cursor and transitions
26/10/2026:
	mlorenzo:
		- Implemented the quest system
		- Added the dialogue of pnj depending on the stage of the quest
		- Edited the inventory setup for it to match the items
		- Added the main quest of the queen and the quest of dory to the world.yaml and in game
31/10/2026:
	mlorenzo:
		- Update README
		- Added Makefile
		- Listing items and mobs
		- Made the QUIT command get back to the login screen
01/11/2026:
	mlorenzo:
		- Done the positioning of all PNJ
		- First version of the shop
		- Quests fully done
		- Corrected some bugs in the UI
02/11/2026:
	mlorenzo:
		- Shop improved
03/11/2026:
	mlorenzo:
		- Inventory UI fully redesigned: silhouette panel, category tabs (All/Weapons/Armor/Medaillon/Consumables/Key Items), medaillon slot
		- Medaillon equip/unequip system with persistence in DB
		- Gold display and stat-points counter in inventory stats panel
		- Consumable tab with "Use" action button; healing potion restores % of max HP
		- Stat point allocation system: +3 points per level-up, spendable per stat via "+" buttons
		- Item stat bonuses applied in combat (damage/special_damage from equipped medaillon)
		- Combat charge animation: player and enemy lunge sprites with AtPeak pause and snap-back
		- Magic attack command (`ATTACK_MAGIC`) scaling on special_damage vs special_defense
		- Heavy attack (`ATTACK_HEAVY`, `ATTACK_MAGIC_HEAVY`): 1.75× damage, 1-turn cooldown
		- Shop system: Forgeon NPC, `BUY <npc> <item>` server command, shop window UI with item list and gold cost
04/11/2026:
	mlorenzo:
		- Combat overhauled to Pokemon-style turn sequencing: player lunge → 2 s damage display → enemy lunge → 2 s damage display → input
		- Main menu reduced to 3 options (Attack / Item / Flee); attack sub-menu has 4 types (Physical / Heavy Phys / Magical / Class1 Magic)
		- Button images swap dynamically between menus; no white text overlay on main menu (images carry baked-in labels)
		- Combat end (victory/defeat) now correctly triggers exit transition from within the turn sequence
06/11/2026:
	avauclai:
		- Reworked the attack modes in the combat screen and fixed bugs
09/11/2026:
	mlorenzo:
		- Done the items on the ground, and the drop/take both on terminal and bevy
		- Did the quest board entierly 
13/11/2026:
	mlorenzo:
		- Corrected the heavy attacks
		- Finished all of the bugs and robustness section
		- implemented sprite for all PNJ and Player
		- Respawn done
14/11/2026:
	mlorenzo:
		- Sprites for some items linked
		- XP medaillon implemented
		- world.yaml cleared
		- zone descriptions finished
		- rework medaillon strength and magic
15/11/2026:
	mlorenzo:
		- Locked the temple
		- improved world.yaml to add mobs and items
		- Corrected bugs
		- descriptions in the world.yaml
		- reworked the board quest and queen quest
		- requierments added
17/11/2026:
	mlorenzo:
		- added xp for eval/tests
		- corrected a lot of bugs who appeared last commit
		- cleaned the exit of a dialogue with E 
18/11/2026:
	mlorenzo:
		- quest implemented
		- Adjustment size sandmonster
		- Translated all french to english
		- added connect in temporary account without password
		- Cleaned the enter broadcast
		- Synced view of player between client_bevy and client
	avauclai:
		- Added character animation sprites
19/11/2026:
	mlorenzo:
		- Big rework and clean of the server and domain
20/11/2026:
	mlorenzo:
		- Rework database
		- Rework client_bevy
22/11/2026:
	mlorenzo:
		- corrections bevy_client and server
23/11/2026:
	mlorenzo:
		- Update README
		- Button pannel for each mandatory commands (press 'n')
	avauclai:
		- Placed the sprites and made a large bug-fix patch (quests, combat, inventory, ground items, collisions)
24/11/2026:
	avauclai:
		- Opened the server to the local network, made the server address configurable and added the stat points reset
30/11/2026:
	avauclai:
		- RFC 42TAP compliance, disconnections, input validation, logging, lint, combat events for the room, unique quest items, quest saving and README (with an AI assistant, see Resources)
````
