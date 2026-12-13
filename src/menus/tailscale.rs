//! The Tailscale menu: connect, the exit node, this machine's address and
//! the peers with when they were last seen.
//!
//! Read from the same status the module samples (tailscaled's LocalAPI, or
//! `tailscale status --json`), only while the panel is open. Commands that
//! need operator rights fail with the bar's usual notice.

use super::{label, own, pick, stay, OnDemand};
use crate::module::Action;
use crate::nf;
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub host: String,
    pub address: String,
    pub online: bool,
    /// `LastSeen` as Tailscale gives it (RFC 3339), empty when unknown.
    pub last_seen: String,
    pub offers_exit: bool,
    pub is_exit: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub backend: String,
    pub self_address: String,
    pub peers: Vec<Peer>,
}

impl Status {
    pub fn running(&self) -> bool {
        self.backend == "Running"
    }
}

fn first_ip(value: &Value) -> String {
    value
        .get("TailscaleIPs")
        .and_then(Value::as_array)
        .and_then(|ips| {
            ips.iter()
                .filter_map(Value::as_str)
                .find(|ip| !ip.contains(':'))
                .or_else(|| ips.first().and_then(Value::as_str))
        })
        .unwrap_or("")
        .to_string()
}

fn short_host(value: &Value) -> String {
    let dns = value
        .get("DNSName")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim_end_matches('.');
    let first = dns.split('.').next().unwrap_or("");
    if !first.is_empty() {
        return first.to_string();
    }
    value
        .get("HostName")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string()
}

/// The status JSON (`tailscale status --json` or the LocalAPI's).
pub fn parse(bytes: &[u8]) -> Option<Status> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    let backend = value
        .get("BackendState")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let self_address = value.get("Self").map(first_ip).unwrap_or_default();
    let mut peers: Vec<Peer> = value
        .get("Peer")
        .and_then(Value::as_object)
        .map(|peers| {
            peers
                .values()
                .map(|p| Peer {
                    host: short_host(p),
                    address: first_ip(p),
                    online: p.get("Online").and_then(Value::as_bool).unwrap_or(false),
                    last_seen: p
                        .get("LastSeen")
                        .and_then(Value::as_str)
                        .filter(|s| !s.starts_with("0001-"))
                        .unwrap_or("")
                        .to_string(),
                    offers_exit: p
                        .get("ExitNodeOption")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    is_exit: p.get("ExitNode").and_then(Value::as_bool).unwrap_or(false),
                })
                .collect()
        })
        .unwrap_or_default();
    peers.sort_by(|a, b| b.online.cmp(&a.online).then(a.host.cmp(&b.host)));
    Some(Status {
        backend,
        self_address,
        peers,
    })
}

/// "online", "seen 5 min ago", "seen 3 h ago", "seen 2 days ago".
pub fn seen(peer: &Peer, now: chrono::DateTime<chrono::Utc>) -> String {
    if peer.online {
        return "online".into();
    }
    let Ok(at) = chrono::DateTime::parse_from_rfc3339(&peer.last_seen) else {
        return "offline".into();
    };
    let minutes = (now - at.with_timezone(&chrono::Utc)).num_minutes().max(0);
    match minutes {
        0..=1 => "seen just now".into(),
        2..=59 => format!("seen {minutes} min ago"),
        60..=2879 => format!("seen {} h ago", minutes / 60),
        _ => format!("seen {} days ago", minutes / 1440),
    }
}

/// The panel's information: state, this machine, then the peers.
pub fn lines(status: &Status, now: chrono::DateTime<chrono::Utc>) -> Vec<String> {
    let online = status.peers.iter().filter(|p| p.online).count();
    let mut lines = vec![format!(
        "{} · {online} of {} peers online",
        if status.running() {
            "connected"
        } else {
            "not connected"
        },
        status.peers.len()
    )];
    if !status.self_address.is_empty() {
        lines.push(format!("this machine: {}", status.self_address));
    }
    if let Some(exit) = status.peers.iter().find(|p| p.is_exit) {
        lines.push(format!("exit node: {}", exit.host));
    }
    if !status.peers.is_empty() {
        lines.push(String::new());
        for p in status.peers.iter().take(12) {
            lines.push(format!("{:<14} {:<15} {}", p.host, p.address, seen(p, now)));
        }
        if status.peers.len() > 12 {
            lines.push(format!("and {} more", status.peers.len() - 12));
        }
    }
    lines
}

fn read() -> Option<Status> {
    crate::tailscale::status_bytes().and_then(|b| parse(&b))
}

pub fn reader() -> OnDemand<Status> {
    OnDemand::new(Duration::from_secs(5), Duration::from_millis(500), read)
}

/// Connect or disconnect, the exit node choice, copy this machine's IP.
pub fn rows(status: Option<&Status>, cli: bool) -> Vec<Action> {
    let Some(status) = status else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    if cli {
        rows.push(if status.running() {
            stay(
                label(nf::TAILSCALE_OFF, "Disconnect"),
                "tailscale-updown",
                "tailscale",
                &["down"],
            )
        } else {
            stay(
                label(nf::TAILSCALE, "Connect"),
                "tailscale-updown",
                "tailscale",
                &["up"],
            )
        });
    }
    let exits: Vec<&Peer> = status.peers.iter().filter(|p| p.offers_exit).collect();
    let mut exit_rows = Vec::new();
    if cli && status.running() && !exits.is_empty() {
        let none = !exits.iter().any(|p| p.is_exit);
        exit_rows.push(stay(
            pick(nf::VPN_OFF, none, "No exit node"),
            "tailscale-exit",
            "tailscale",
            &["set", "--exit-node="],
        ));
        for p in exits.iter().take(6) {
            let flag = format!("--exit-node={}", p.address);
            let text = format!(
                "Exit through {}{}",
                p.host,
                if p.online { "" } else { " (offline)" }
            );
            exit_rows.push(stay(
                pick(nf::VPN, p.is_exit, &text),
                "tailscale-exit",
                "tailscale",
                &["set", &flag],
            ));
        }
    }
    super::section(&mut rows, "Exit node", exit_rows);
    if !status.self_address.is_empty() {
        if let Some(row) = own(
            label(
                nf::COPY,
                &format!("Copy this machine's IP ({})", status.self_address),
            ),
            "copy",
            &["--menu", "copy", &status.self_address],
            false,
        ) {
            rows.push(row);
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::super::testing::{command_of, labels};
    use super::*;

    const FIXTURE: &str = r#"{
      "BackendState": "Running",
      "Self": {"HostName": "yggdrasil", "DNSName": "yggdrasil.tail1.ts.net.", "TailscaleIPs": ["fd7a::1", "100.117.102.84"]},
      "Peer": {
        "k1": {"HostName": "othala", "DNSName": "othala.tail1.ts.net.", "Online": true, "TailscaleIPs": ["100.64.0.2"], "ExitNodeOption": true, "ExitNode": true, "LastSeen": "0001-01-01T00:00:00Z"},
        "k2": {"HostName": "void", "DNSName": "void.tail1.ts.net.", "Online": false, "TailscaleIPs": ["100.64.0.3"], "LastSeen": "2026-12-13T10:00:00Z"},
        "k3": {"HostName": "bifrost", "DNSName": "", "Online": true, "TailscaleIPs": ["100.64.0.4"], "ExitNodeOption": true}
      }
    }"#;

    fn now() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339("2026-12-13T12:30:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc)
    }

    #[test]
    fn status_json_gives_peers_exit_nodes_and_this_ip() {
        let s = parse(FIXTURE.as_bytes()).unwrap();
        assert!(s.running());
        assert_eq!(s.self_address, "100.117.102.84");
        let hosts: Vec<&str> = s.peers.iter().map(|p| p.host.as_str()).collect();
        assert_eq!(hosts, ["bifrost", "othala", "void"]);
        assert!(s.peers[1].is_exit && s.peers[1].offers_exit);
        assert_eq!(s.peers[1].last_seen, "");
        assert_eq!(seen(&s.peers[2], now()), "seen 2 h ago");
        assert_eq!(seen(&s.peers[0], now()), "online");
        let l = lines(&s, now());
        assert_eq!(l[0], "connected · 2 of 3 peers online");
        assert_eq!(l[1], "this machine: 100.117.102.84");
        assert_eq!(l[2], "exit node: othala");
        assert!(l
            .iter()
            .any(|x| x.contains("void") && x.contains("seen 2 h ago")));
        assert!(parse(b"not json").is_none());
    }

    #[test]
    fn rows_follow_state_and_the_cli() {
        std::env::set_var("NIRUBAR_SELF", "/usr/bin/nirubar");
        let s = parse(FIXTURE.as_bytes()).unwrap();
        let rows = rows(Some(&s), true);
        assert_eq!(
            labels(&rows),
            [
                "Disconnect",
                "○ No exit node",
                "○ Exit through bifrost",
                "● Exit through othala",
                "Copy this machine's IP (100.117.102.84)"
            ]
        );
        assert_eq!(
            command_of(&rows, "No exit").unwrap(),
            "tailscale set --exit-node="
        );
        assert_eq!(
            command_of(&rows, "bifrost").unwrap(),
            "tailscale set --exit-node=100.64.0.4"
        );
        assert_eq!(
            command_of(&rows, "Copy").unwrap(),
            "nirubar --menu copy 100.117.102.84"
        );
        // Without the CLI only the copy row; stopped: Connect, no exits.
        assert_eq!(labels(&super::rows(Some(&s), false)).len(), 1);
        let mut stopped = s.clone();
        stopped.backend = "Stopped".into();
        let l = labels(&super::rows(Some(&stopped), true));
        assert_eq!(l[0], "Connect");
        assert!(!l.iter().any(|x| x.contains("exit")));
        assert!(super::rows(None, true).is_empty());
    }
}
