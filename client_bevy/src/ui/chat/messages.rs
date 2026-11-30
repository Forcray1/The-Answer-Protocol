use crate::game::entered_room;
use crate::net::ServerMessageEvent;
use crate::player::LocalPlayerName;
use crate::ui::chat::state::{ChatChannel, ChatConsole, ChatHistory};
use bevy::prelude::*;

pub(crate) fn process_chat_events(
    mut events: EventReader<ServerMessageEvent>,
    mut console: ResMut<ChatConsole>,
    mut history: ResMut<ChatHistory>,
    local_name: Res<LocalPlayerName>,
) {
    for ev in events.read() {
        let line = ev.0.trim();

        // GLOBAL CHAT: EVT GLOBAL CHAT <sender> <message>
        if let Some(rest) = line.strip_prefix("EVT GLOBAL CHAT ") {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() >= 2 {
                let sender = parts[0];
                let message = parts[1..].join(" ");
                let is_recent_self = local_name.0.as_deref() == Some(sender)
                    && console.last_sent.as_ref().is_some_and(|(c, m, t)| {
                        *c == ChatChannel::Global && m == &message && t.elapsed().as_secs() < 3
                    });

                if !is_recent_self {
                    if sender == "Server" {
                        history.add(
                            ChatChannel::Global,
                            format!("[Server] {}", message),
                            Color::rgb(1.0, 0.85, 0.3),
                        );
                    } else {
                        history.add(
                            ChatChannel::Global,
                            format!("[Global] {}: {}", sender, message),
                            Color::rgb(0.95, 0.90, 0.80),
                        );
                    }
                    if console.active_channel != ChatChannel::Global {
                        console.unread_global += 1;
                    }
                }
            }
            continue;
        }

        // ROOM LOCATION CHANGE: OK room=<id> / EVT ROOM MOVED <id>
        if let Some(room) = entered_room(line) {
            console.room_change_time = Some(std::time::Instant::now());
            history.add(
                ChatChannel::Room,
                format!("[Room] Arrived in: {}", room),
                Color::rgb(0.40, 0.80, 0.90),
            );
            continue;
        }

        // ROOM EVENTS: EVT ROOM <verb> ...
        if line.starts_with("EVT ROOM ") {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 3 {
                match parts[2] {
                    "CHAT" if parts.len() >= 5 => {
                        let sender = parts[3].replace('_', " ");
                        let message = parts[4..].join(" ");
                        let is_recent_self = local_name.0.as_deref() == Some(sender.as_str())
                            && console.last_sent.as_ref().is_some_and(|(c, m, t)| {
                                *c == ChatChannel::Room
                                    && m == &message
                                    && t.elapsed().as_secs() < 3
                            });

                        if !is_recent_self {
                            let display =
                                if message.starts_with('[') && message.contains(" has dropped ") {
                                    format!("[Room] {}", message)
                                } else {
                                    format!("[Room] {}: {}", sender, message)
                                };
                            history.add(ChatChannel::Room, display, Color::rgb(0.85, 1.0, 0.88));
                            if console.active_channel != ChatChannel::Room {
                                console.unread_room += 1;
                            }
                        }
                    }
                    "COMBAT" => {
                        // Single hits are only in the log view (terminal).
                        if let Some(news) = combat_news(line) {
                            history.add(
                                ChatChannel::Room,
                                format!("[Room] {}", news),
                                Color::rgb(1.0, 0.75, 0.55),
                            );
                        }
                    }
                    "PRESENCE" if parts.len() >= 5 => {
                        let action = parts[3];
                        let user = parts[4];
                        let is_me = local_name.0.as_deref() == Some(user);
                        if !is_me {
                            if action == "LEAVE" {
                                history.add(
                                    ChatChannel::Room,
                                    format!("[Room] {} left the room", user),
                                    Color::rgb(0.70, 0.70, 0.75),
                                );
                                if console.active_channel != ChatChannel::Room {
                                    console.unread_room += 1;
                                }
                            } else if action == "ENTER" {
                                let is_room_loading = console
                                    .room_change_time
                                    .as_ref()
                                    .is_some_and(|t| t.elapsed().as_millis() < 800);
                                if !is_room_loading {
                                    history.add(
                                        ChatChannel::Room,
                                        format!("[Room] {} entered the room", user),
                                        Color::rgb(0.70, 0.70, 0.75),
                                    );
                                    if console.active_channel != ChatChannel::Room {
                                        console.unread_room += 1;
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            continue;
        }

        if line == "OK connected" {
            console.room_change_time = Some(std::time::Instant::now());
        }

        // GROUP EVENTS: EVT GROUP ...
        if line.starts_with("EVT GROUP ") {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 3 {
                match parts[2] {
                    "CHAT" if parts.len() >= 5 => {
                        let sender = parts[3];
                        let message = parts[4..].join(" ");
                        let is_recent_self = local_name.0.as_deref() == Some(sender)
                            && console.last_sent.as_ref().is_some_and(|(c, m, t)| {
                                *c == ChatChannel::Group
                                    && m == &message
                                    && t.elapsed().as_secs() < 3
                            });

                        if !is_recent_self {
                            history.add(
                                ChatChannel::Group,
                                format!("[Group] {}: {}", sender, message),
                                Color::rgb(0.80, 0.90, 1.0),
                            );
                            if console.active_channel != ChatChannel::Group {
                                console.unread_group += 1;
                            }
                        }
                    }
                    "JOIN" if parts.len() >= 4 => {
                        let user = parts[3];
                        history.add(
                            ChatChannel::Group,
                            format!("[Group] {} joined the group", user),
                            Color::rgb(0.50, 0.85, 1.0),
                        );
                        if local_name.0.as_deref() == Some(user) {
                            console.in_group = true;
                        }
                    }
                    "LEAVE" if parts.len() >= 4 => {
                        let user = parts[3];
                        history.add(
                            ChatChannel::Group,
                            format!("[Group] {} left the group", user),
                            Color::rgb(0.70, 0.75, 0.90),
                        );
                        if local_name.0.as_deref() == Some(user) {
                            console.in_group = false;
                            if console.active_channel == ChatChannel::Group {
                                console.active_channel = ChatChannel::Room;
                            }
                        }
                    }
                    "DISBAND" => {
                        let text = parts[3..].join(" ");
                        history.add(
                            ChatChannel::Group,
                            format!("[Group] {}", text),
                            Color::rgb(1.0, 0.6, 0.4),
                        );
                        history.add(
                            ChatChannel::Room,
                            format!("[Group] {}", text),
                            Color::rgb(1.0, 0.6, 0.4),
                        );
                        console.in_group = false;
                        if console.active_channel == ChatChannel::Group {
                            console.active_channel = ChatChannel::Room;
                        }
                    }
                    "INVITE" if parts.len() >= 4 => {
                        let leader = parts[3].to_string();
                        let msg = format!("[Group] {} invited you (type /accept to join)", leader);
                        console.last_inviter = Some(leader);
                        history.add(ChatChannel::Room, msg.clone(), Color::rgb(1.0, 0.85, 0.4));
                        history.add(ChatChannel::Global, msg, Color::rgb(1.0, 0.85, 0.4));
                    }
                    "INVITE_SENT" if parts.len() >= 4 => {
                        history.add(
                            console.active_channel,
                            format!("[Group] Invitation sent to {}", parts[3]),
                            Color::rgb(1.0, 0.85, 0.4),
                        );
                    }
                    _ => {}
                }
            }
            continue;
        }

        // SERVER RESPONSES
        if line.starts_with("OK group=") {
            console.in_group = true;
            console.last_inviter = None;
            for channel in [ChatChannel::Room, ChatChannel::Group] {
                history.add(
                    channel,
                    "[Group] You are now in a group! (/invite <name>)".to_string(),
                    Color::rgb(0.5, 0.85, 1.0),
                );
            }
        } else if let Some(members) = group_members(line) {
            console.in_group = !members.is_empty();
            if console.in_group {
                history.add(
                    ChatChannel::Group,
                    format!("[Group] Members: {}", members.join(", ")),
                    Color::rgb(0.5, 0.85, 1.0),
                );
            } else if console.active_channel == ChatChannel::Group {
                console.active_channel = ChatChannel::Room;
            }
        } else if let Some(text) = chat_error_text(line) {
            if line.ends_with(" NOT_IN_GROUP") {
                console.in_group = false;
                if console.active_channel == ChatChannel::Group {
                    console.active_channel = ChatChannel::Room;
                }
            }
            history.add(
                console.active_channel,
                format!("[System] {}", text),
                Color::rgb(1.0, 0.4, 0.4),
            );
        }
    }
}

/// How somebody else's fight ended: `EVT ROOM COMBAT {"player":..,"target":..,"status":..}`.
fn combat_news(line: &str) -> Option<String> {
    let news: serde_json::Value =
        serde_json::from_str(line.strip_prefix("EVT ROOM COMBAT ")?).ok()?;
    let player = news.get("player")?.as_str()?;
    let target = news.get("target")?.as_str()?;
    match news.get("status")?.as_str()? {
        "victory" => Some(format!("{} defeated {}", player, target)),
        "defeat" => Some(format!("{} was killed by {}", player, target)),
        "fled" => Some(format!("{} fled from {}", player, target)),
        _ => None,
    }
}

/// Members in the reply to `GROUP`: `OK {"group":"group_1","members":["alice"]}`.
fn group_members(line: &str) -> Option<Vec<String>> {
    let reply: serde_json::Value = serde_json::from_str(line.strip_prefix("OK ")?).ok()?;
    reply.get("group")?;
    let members = reply.get("members")?.as_array()?;
    Some(
        members
            .iter()
            .filter_map(|member| member.as_str().map(str::to_string))
            .collect(),
    )
}

/// Text shown for the chat and group errors (`ERR <code> <MESSAGE>`).
fn chat_error_text(line: &str) -> Option<&'static str> {
    let message = line.strip_prefix("ERR ")?.split_whitespace().nth(1)?;
    Some(match message {
        "CHAT_COOLDOWN" => "Slow down! Anti-spam is active (2s).",
        "LINE_TOO_LONG" => "Your message is too long.",
        "CONTROL_CHARACTER" => "Your message contains a forbidden character.",
        "NOT_IN_GROUP" => "You are not in a group.",
        "PLAYER_NOT_FOUND" => "Player not found.",
        "PLAYER_ALREADY_IN_GROUP" => "That player is already in a group.",
        "CANNOT_INVITE_SELF" => "You cannot invite yourself.",
        "ALREADY_IN_GROUP" => "You already have a group.",
        "NOT_INVITED" => "No pending invitation.",
        "GROUP_NOT_FOUND" => "The group no longer exists.",
        _ => return None,
    })
}
