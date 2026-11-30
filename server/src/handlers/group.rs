//! `GROUP` commands.

use std::net::SocketAddr;
use serde_json::json;
use tokio::sync::broadcast::Sender;

use domain::{Group, GroupId, PlayerId};

use crate::errors;
use crate::state::ServerState;
use crate::events::{to_group, to_player, to_player_from, GlobalEvent};
use crate::handlers::util::ci_eq;

/// The leader is the oldest member: the creator, then the next one when they leave.
fn is_leader(group: &Group, name: &str) -> bool {
    group.members.first().is_some_and(|id| ci_eq(&id.0, name))
}

pub(crate) fn handle_group_create(
    addr: SocketAddr,
    state: &mut ServerState,
) -> String {
    let Some(player) = state.players.get_mut(&addr) else {
        return errors::NOT_CONNECTED.to_string();
    };
    if player.group.is_some() {
        return errors::ALREADY_IN_GROUP.to_string();
    }
    state.group_counter += 1;
    let gid = GroupId(format!("group_{}", state.group_counter));
    player.group = Some(gid.clone());
    let group = Group {
        id: gid.clone(),
        members: vec![player.id.clone()],
    };
    state.groups.insert(gid.clone(), group);
    format!("OK group={}\n", gid.0)
}

pub(crate) fn handle_group_invite(
    addr: SocketAddr,
    target: String,
    state: &mut ServerState,
    tx: &Sender<GlobalEvent>,
) -> String {
    let Some(player) = state.players.get(&addr) else {
        return errors::NOT_CONNECTED.to_string();
    };
    let Some(gid) = player.group.clone() else {
        return errors::NOT_IN_GROUP.to_string();
    };
    // Invitations name the leader: it is what the guest sends back with GROUP JOIN.
    let leader = state
        .groups
        .get(&gid)
        .and_then(|group| group.members.first())
        .map(|id| id.0.clone())
        .unwrap_or_else(|| player.username.clone());

    let guest = state
        .players
        .iter_mut()
        .find(|(_, p)| ci_eq(&p.username, &target));
    let Some((&guest_addr, guest)) = guest else {
        return errors::PLAYER_NOT_FOUND.to_string();
    };
    if guest_addr == addr {
        return errors::CANNOT_INVITE_SELF.to_string();
    }
    if guest.group.is_some() {
        return errors::PLAYER_ALREADY_IN_GROUP.to_string();
    }
    guest.pending_group_invite = Some(gid);
    let guest_name = guest.username.clone();

    to_player_from(
        tx,
        addr,
        format!("EVT GROUP INVITE {}\n", leader),
        guest_addr,
    );
    format!("OK\nEVT GROUP INVITE_SENT {}\n", guest_name)
}

/// `GROUP JOIN <leader>`: accepts the invitation to this leader's group.
pub(crate) fn handle_group_join(
    addr: SocketAddr,
    leader: String,
    state: &mut ServerState,
    tx: &Sender<GlobalEvent>,
) -> String {
    let Some(player) = state.players.get(&addr) else {
        return errors::NOT_CONNECTED.to_string();
    };
    if player.group.is_some() {
        return errors::ALREADY_IN_GROUP.to_string();
    }
    let Some(gid) = state
        .groups
        .values()
        .find(|group| is_leader(group, &leader))
        .map(|group| group.id.clone())
    else {
        return errors::GROUP_NOT_FOUND.to_string();
    };
    if player.pending_group_invite.as_ref() != Some(&gid) {
        return errors::NOT_INVITED.to_string();
    }
    join_invited_group(addr, state, tx)
}

/// `GROUP ACCEPT` (extension): joins the group of the last invitation.
pub(crate) fn handle_group_accept(
    addr: SocketAddr,
    state: &mut ServerState,
    tx: &Sender<GlobalEvent>,
) -> String {
    let Some(player) = state.players.get(&addr) else {
        return errors::NOT_CONNECTED.to_string();
    };
    if player.group.is_some() {
        return errors::ALREADY_IN_GROUP.to_string();
    }
    join_invited_group(addr, state, tx)
}

/// Adds the player to the group they were invited to and tells its members.
fn join_invited_group(
    addr: SocketAddr,
    state: &mut ServerState,
    tx: &Sender<GlobalEvent>,
) -> String {
    let Some(player) = state.players.get_mut(&addr) else {
        return errors::NOT_CONNECTED.to_string();
    };
    let Some(gid) = player.pending_group_invite.take() else {
        return errors::NOT_INVITED.to_string();
    };
    let Some(group) = state.groups.get_mut(&gid) else {
        return errors::GROUP_NOT_FOUND.to_string();
    };
    group.members.push(player.id.clone());
    player.group = Some(gid.clone());

    to_group(
        tx,
        Some(addr),
        format!("EVT GROUP JOIN {}\n", player.username),
        gid.clone(),
    );
    format!("OK group={}\n", gid.0)
}

pub(crate) fn handle_group_leave(
    addr: SocketAddr,
    state: &mut ServerState,
    tx: &Sender<GlobalEvent>,
) -> String {
    let Some(player) = state.players.get_mut(&addr) else {
        return errors::NOT_CONNECTED.to_string();
    };
    let Some(gid) = player.group.take() else {
        return errors::NOT_IN_GROUP.to_string();
    };
    let username = player.username.clone();
    remove_group_member(&gid, &username, state, tx);
    format!("OK\nEVT GROUP LEAVE {}\n", username)
}

/// Removes `username` from a group and tells the members who stay. Used by `GROUP LEAVE`
/// and when a player disconnects.
pub(crate) fn remove_group_member(
    gid: &GroupId,
    username: &str,
    state: &mut ServerState,
    tx: &Sender<GlobalEvent>,
) {
    let remaining: Vec<PlayerId> = match state.groups.get_mut(gid) {
        Some(group) => {
            group.members.retain(|id| id.0 != username);
            group.members.clone()
        }
        None => Vec::new(),
    };
    // A group of one is disbanded: its last member leaves it too.
    let disband = remaining.len() <= 1;
    if disband {
        state.groups.remove(gid);
    }
    // Sent to each member directly: after a disband nobody is in the group any more.
    for (&member_addr, member) in state.players.iter_mut() {
        if !remaining.contains(&member.id) {
            continue;
        }
        to_player(tx, format!("EVT GROUP LEAVE {}\n", username), member_addr);
        if disband {
            member.group = None;
            to_player(
                tx,
                format!("EVT GROUP DISBAND {} left, group disbanded\n", username),
                member_addr,
            );
        }
    }
}

/// `GROUP` (extension): the player's group and its members.
pub(crate) fn handle_group_info(addr: SocketAddr, state: &ServerState) -> String {
    let Some(player) = state.players.get(&addr) else {
        return errors::NOT_CONNECTED.to_string();
    };
    let group = player.group.as_ref().and_then(|gid| state.groups.get(gid));
    let members: Vec<&str> = group
        .map(|group| group.members.iter().map(|id| id.0.as_str()).collect())
        .unwrap_or_default();
    let reply = json!({
        "group": group.map(|group| group.id.0.as_str()),
        "members": members,
    });
    format!("OK {}\n", reply)
}
