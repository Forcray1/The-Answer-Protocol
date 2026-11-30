use std::collections::{HashMap, VecDeque};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use tokio::net::TcpListener;
use tokio::sync::{broadcast, Mutex};

pub mod board_quests;
mod commands;
mod connection;
mod errors;
mod events;
pub mod handlers;
mod input;
mod logging;
mod persistence;
mod state;
mod tasks;
mod world;

use events::GlobalEvent;
use logging::{log_error, log_event};
use state::ServerState;
use world::WorldData;

// The SQLite pool is shared across handlers through Arc.
// SqlitePool is already thread-safe, so no Mutex is needed around it.
pub type DbPool = Arc<sqlx::SqlitePool>;

/// Events kept for connections that are momentarily behind (positions, chat, spawns...).
const BROADCAST_CAPACITY: usize = 4096;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    logging::start();
    let result = run().await;
    if let Err(e) = &result {
        log_error("SERVER_ERROR", "server", json!({"error": e.to_string()}));
    }
    logging::flush();
    result
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().any(|arg| arg == "--logs") {
        logging::LOG_MODE.store(true, Ordering::SeqCst);
        println!("[SERVER] JSON log mode enabled.");
    }

    // 1. Initialize the database — creates game.db + tables when needed.
    println!("[SERVER] Initializing database...");
    let pool = database::init_db("sqlite://game.db").await?;
    let shared_pool: DbPool = Arc::new(pool);
    println!("[SERVER] Database ready.");

    // 2. Load the world from YAML.
    println!("[SERVER] Loading map...");
    let world_data = match WorldData::load_from_file("world.yaml") {
        Ok(data) => data,
        Err(e) => {
            eprintln!("[SERVER] Failed to load world.yaml: {}", e);
            return Err(e);
        }
    };
    let shared_world = Arc::new(world_data);

    // 3. Initialize in-memory game state.
    let mut initial_state = ServerState::new();
    initial_state.initialize_from_world(&shared_world);
    let shared_state = Arc::new(Mutex::new(initial_state));

    let (tx, _rx) = broadcast::channel::<GlobalEvent>(BROADCAST_CAPACITY);
    let shared_tx = Arc::new(tx);

    tasks::spawn_respawn_loop(
        Arc::clone(&shared_world),
        Arc::clone(&shared_state),
        Arc::clone(&shared_tx),
    );

    // 0.0.0.0 = listen on every network interface, so other machines on the
    // local network can connect (127.0.0.1 would only accept this machine).
    let listener = TcpListener::bind("0.0.0.0:4243").await?;
    println!("[SERVER] Listening on 0.0.0.0:4243 (reachable from the local network)...");
    log_event(
        "SERVER_START",
        "server",
        json!({
            "address": "0.0.0.0:4243",
            "rooms": shared_world.world.locations.len(),
            "npcs": shared_world.world.npcs.len(),
            "quests": shared_world.world.quests.len(),
        }),
    );

    tasks::spawn_shutdown_handler(Arc::clone(&shared_state), Arc::clone(&shared_pool));

    let mut recent_connections: HashMap<String, VecDeque<Instant>> = HashMap::new();
    loop {
        let (socket, addr) = match listener.accept().await {
            Ok(connection) => connection,
            Err(e) => {
                // For example too many open files: wait instead of stopping the server.
                log_error("ACCEPT_ERROR", "server", json!({"error": e.to_string()}));
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        connection::note_connection(
            &mut recent_connections,
            &addr.ip().to_string(),
            Instant::now(),
        );

        tokio::spawn(connection::handle_client(
            socket,
            addr,
            Arc::clone(&shared_state),
            Arc::clone(&shared_world),
            Arc::clone(&shared_tx),
            Arc::clone(&shared_pool), // clone of the Arc, not the pool itself
            shared_tx.subscribe(),
        ));
    }
}
