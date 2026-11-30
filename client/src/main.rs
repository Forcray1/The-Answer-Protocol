// client/src/main.rs

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Server address, overridable with SERVER_ADDR=<ip>:4243
    let addr = std::env::var("SERVER_ADDR").unwrap_or_else(|_| "127.0.0.1:4243".to_string());
    println!("[CLIENT] Connecting to the server {}...", addr);

    // Connexion au serveur
    let mut stream = match TcpStream::connect(&addr).await {
        Ok(stream) => stream,
        Err(e) => {
            eprintln!("ERR 900 CONNECTION_FAILED ({})", e);
            std::process::exit(1);
        }
    };
    let (reader, mut writer) = stream.split();

    let mut server_reader = BufReader::new(reader);
    let mut stdin = BufReader::new(tokio::io::stdin());

    let mut server_line = String::new();
    let mut user_input = String::new();

    loop {
        tokio::select! {
            result = server_reader.read_line(&mut server_line) => {
                match result {
                    Ok(0) => {
                        println!("\n[CLIENT] The server closed the connection.");
                        break;
                    }
                    Ok(_) => {
                        if should_print_server_line(server_line.trim()) {
                            print!("{}", server_line);
                        }
                        if server_line.trim() == "OK bye" {
                            println!("[CLIENT] Clean program shutdown. See you soon!");
                            std::process::exit(0); // Quitte le terminal sans erreur
                        }

                        server_line.clear();
                    }
                    Err(e) => {
                        eprintln!("[CLIENT] Read error: {}", e);
                        break;
                    }
                }
            }

            result = stdin.read_line(&mut user_input) => {
                match result {
                    Ok(0) => break,
                    Ok(_) => {
                        if writer.write_all(user_input.as_bytes()).await.is_err() {
                            break;
                        }
                        user_input.clear();
                    }
                    Err(_) => break,
                }
            }
        }
    }

    Ok(())
}

fn should_print_server_line(line: &str) -> bool {
    !(line.starts_with("EVT ROOM POS ")
        || line.starts_with("EVT ROOM PRESENCE ROSTER "))
}
