//! The network this computer is in, as NetworkManager knows it.

use crate::server::Address;
use hale_apps_common::bus::{Buses, Line, Peer, Trouble, Which};
use serde_json::Value;
use std::{net::Ipv4Addr, time::Duration};

const NAME: &str = "org.freedesktop.NetworkManager";
const ROOT: &str = "/org/freedesktop/NetworkManager";

/// A network that a phone could be in, too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    /// Tells it from every other.
    pub uuid: String,
    /// What it is called.
    pub name: String,
    /// It is wireless.
    pub wifi: bool,
    /// It is wireless and has no password: everybody nearby is in it.
    pub open: bool,
    /// The address of this computer in it.
    pub address: Address,
}

fn list(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

fn object(line: &Line, path: &str, what: &str) -> Result<std::collections::HashMap<String, Value>, Trouble> {
    line.properties(&Peer { name: NAME, path, interface: &format!("{NAME}.{what}") })
}

fn address(config: &std::collections::HashMap<String, Value>) -> Option<Address> {
    config.get("AddressData")?.as_array()?.iter().find_map(|a| {
        let ip: Ipv4Addr = a.get("address")?.as_str()?.parse().ok()?;
        let prefix = u8::try_from(a.get("prefix")?.as_u64()?).ok()?;
        Some(Address { ip, prefix }).filter(Address::is_private)
    })
}

/// The home network, the one over a cable first. `None` when there is none.
pub fn find(buses: &Buses) -> Result<Option<Network>, Trouble> {
    let line = buses.line(Which::System)?;
    let root = line.properties(&Peer { name: NAME, path: ROOT, interface: NAME })?;
    let mut found: Vec<Network> = Vec::new();
    for path in list(root.get("ActiveConnections")) {
        let Ok(c) = object(&line, &path, "Connection.Active") else { continue };
        let text = |n: &str| c.get(n).and_then(Value::as_str).unwrap_or_default().to_owned();
        let kind = text("Type");
        let wifi = kind == "802-11-wireless";
        // 2: the connection stands. Virtual and mobile ones do not lead to a phone.
        if c.get("State").and_then(Value::as_u64) != Some(2) || !(wifi || kind == "802-3-ethernet") {
            continue;
        }
        let Some(address) = object(&line, &text("Ip4Config"), "IP4Config").ok().as_ref().and_then(address) else {
            continue;
        };
        let open = wifi && {
            let point = object(&line, &text("SpecificObject"), "AccessPoint").unwrap_or_default();
            let none = |n: &str| point.get(n).and_then(Value::as_u64).unwrap_or(0) == 0;
            // When nothing can be learned about it, it counts as open.
            point.get("Flags").and_then(Value::as_u64).unwrap_or(0) & 1 == 0 && none("WpaFlags") && none("RsnFlags")
        };
        found.push(Network { uuid: text("Uuid"), name: hale_apps_common::shown(&text("Id")), wifi, open, address });
    }
    found.sort_by_key(|n| n.wifi);
    Ok(found.into_iter().next())
}

/// Calls `act` whenever something about the networks changes; it says whether it wants to hear more.
pub fn watch(buses: &Buses, act: impl FnMut() -> bool + Send + 'static) {
    let rule = |member: &str| format!("type='signal',sender='{NAME}',path='{ROOT}',member='{member}'");
    let rules = vec![rule("PropertiesChanged"), rule("StateChanged")];
    buses.changes(Which::System, rules, Duration::from_millis(700), act);
}

/// Whether one of these openings of the firewall lets a port through: `4253/tcp`, `1025-65535/tcp`.
pub fn lets_through(openings: &[String], port: u16) -> bool {
    openings.iter().any(|o| {
        let Some((numbers, "tcp")) = o.split_once('/') else { return false };
        let (from, to) = numbers.split_once('-').unwrap_or((numbers, numbers));
        matches!((from.parse::<u16>(), to.parse::<u16>()), (Ok(a), Ok(b)) if (a..=b).contains(&port))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openings_of_the_firewall() {
        let o = |all: &[&str]| all.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(lets_through(&o(&["22/tcp", "4253/tcp"]), 4253));
        assert!(lets_through(&o(&["1025-65535/tcp"]), 4253));
        assert!(!lets_through(&o(&["4253/udp", "1-4252/tcp", "x", "/tcp"]), 4253));
    }
}
