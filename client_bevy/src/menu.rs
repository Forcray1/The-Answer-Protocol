use crate::AppState;
use crate::net::{MSG_UNREACHABLE, NetworkSender, NetworkStatus, ServerMessageEvent};
use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};

#[derive(Resource, Default)]
pub struct LoginData {
    pub username: String,
    pub password: String,
    pub error_msg: Option<String>,
}

pub struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LoginData>().add_systems(
            Update,
            (login_ui_system, handle_login_responses).run_if(in_state(AppState::MainMenu)),
        );
    }
}

fn login_ui_system(
    mut contexts: EguiContexts,
    mut login_data: ResMut<LoginData>,
    sender: Res<NetworkSender>,
    status: Res<NetworkStatus>,
) {
    let ctx = contexts.ctx_mut();

    egui::CentralPanel::default()
        .frame(egui::Frame::none().fill(egui::Color32::from_black_alpha(200)))
        .show(ctx, |_| {});

    egui::Window::new("Login")
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .collapsible(false)
        .resizable(false)
        .title_bar(false)
        .show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(10.0);
                ui.heading("The Answer Protocol");
                ui.add_space(20.0);

                if !status.connected {
                    ui.colored_label(egui::Color32::YELLOW, "Waiting for the server...");
                    ui.add_space(10.0);
                }

                if let Some(error) = &login_data.error_msg {
                    ui.colored_label(egui::Color32::RED, error);
                    ui.add_space(10.0);
                }

                egui::Grid::new("login_grid")
                    .num_columns(2)
                    .spacing([10.0, 10.0])
                    .show(ui, |ui| {
                        ui.label("Username:");
                        let response = ui.text_edit_singleline(&mut login_data.username);
                        if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            send_login(&login_data, &sender);
                        }
                        ui.end_row();

                        ui.label("Password:");
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut login_data.password).password(true),
                        );
                        if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            send_login(&login_data, &sender);
                        }
                        ui.end_row();
                    });

                ui.add_space(6.0);
                ui.small("Without a password you play as a guest.");
                ui.add_space(14.0);
                if ui.button("Connect").clicked() {
                    send_login(&login_data, &sender);
                }
                ui.add_space(10.0);
            });
        });
}

fn send_login(login_data: &LoginData, sender: &NetworkSender) {
    if let Some(command) = connect_command(&login_data.username, &login_data.password) {
        let _ = sender.0.send(command);
    }
}

/// `CONNECT <name>` (RFC syntax, guest session on our server), or with the password that our
/// server accepts after the name.
fn connect_command(username: &str, password: &str) -> Option<String> {
    let name = username.trim();
    if name.is_empty() || name.contains(char::is_whitespace) {
        return None;
    }
    Some(match password.trim() {
        "" => format!("CONNECT {name}\n"),
        password => format!("CONNECT {name} {password}\n"),
    })
}

/// Readable text for the errors a login can answer.
fn login_error_text(line: &str) -> String {
    match line {
        "ERR 201 NAME_IN_USE" => "This player is already connected.".to_string(),
        "ERR 204 BAD_CREDENTIALS" => "Wrong password.".to_string(),
        "ERR 205 INVALID_NAME" => "This name is not allowed (32 characters max).".to_string(),
        MSG_UNREACHABLE => "Unable to reach the server.".to_string(),
        other => other.to_string(),
    }
}

fn handle_login_responses(
    mut events: EventReader<ServerMessageEvent>,
    mut next_state: ResMut<NextState<AppState>>,
    mut login_data: ResMut<LoginData>,
) {
    for ev in events.read() {
        let msg = &ev.0;
        if msg == "OK connected" {
            next_state.set(AppState::InGame);
        } else if msg.starts_with("ERR ") {
            login_data.error_msg = Some(login_error_text(msg));
        } else if msg == "Network system initialized." {
            // Connected (again): drop a stale "unreachable" error.
            if login_data.error_msg == Some(login_error_text(MSG_UNREACHABLE)) {
                login_data.error_msg = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::connect_command;

    #[test]
    fn builds_the_connect_command() {
        let command = |name, password| connect_command(name, password);
        assert_eq!(command("alice", "").as_deref(), Some("CONNECT alice\n"));
        assert_eq!(command(" alice ", " ").as_deref(), Some("CONNECT alice\n"));
        assert_eq!(
            command("alice", "pw").as_deref(),
            Some("CONNECT alice pw\n")
        );
        assert_eq!(command("", "pw"), None);
        assert_eq!(command("two words", "pw"), None);
    }
}
