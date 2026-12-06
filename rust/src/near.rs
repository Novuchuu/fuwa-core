//! Reaching a paired device on a phone hotspot or a USB cable.
//!
//! Every address is checked with [`crate::p2p::is_local`]. A public address is refused.
//! There is no relay and no server. The Noise handshake still has to match the paired key.

use crate::p2p;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

/// An address on this device's own network, optionally `host:port`.
pub fn accept_host(text: &str) -> Result<(String, Option<u16>), String> {
    let text = text.trim();
    if text.is_empty() || text.len() > 64 {
        return Err("Type the address, like 192.168.43.1.".into());
    }
    let (host, port) = match text.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && !h.contains(':') => {
            let port: u16 = p.parse().map_err(|_| "That port isn't right.".to_string())?;
            if port == 0 {
                return Err("That port isn't right.".into());
            }
            (h, Some(port))
        }
        _ => (text, None),
    };
    let ip: IpAddr = host.parse().map_err(|_| "Type the address, like 192.168.43.1.".to_string())?;
    if !p2p::is_local(ip) {
        return Err("That address isn't on your own network.".into());
    }
    Ok((ip.to_string(), port))
}

fn direct_path(dir: &Path) -> PathBuf {
    dir.join("direct.json")
}

pub fn direct_hosts(dir: &Path) -> Vec<String> {
    std::fs::read(direct_path(dir)).ok().and_then(|b| serde_json::from_slice::<Vec<String>>(&b).ok()).unwrap_or_default()
        .into_iter()
        .filter(|h| accept_host(h).is_ok())
        .take(8)
        .collect()
}

/// Remember an address the person typed. A public address is not stored.
pub fn remember_direct(dir: &Path, text: &str) -> Result<String, String> {
    let (host, _) = accept_host(text)?;
    let mut all = direct_hosts(dir);
    all.retain(|h| h != &host);
    all.insert(0, host.clone());
    all.truncate(8);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::write(direct_path(dir), serde_json::to_vec(&all).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(host)
}

/// Gateways a hotspot or a USB cable often uses. Tried only after the saved address and discovery miss,
/// and only if the paired key matches.
pub fn near_hosts() -> Vec<String> {
    let mut hosts = vec![
        "192.168.43.1".to_string(),   // Android hotspot
        "192.168.42.129".to_string(), // Android USB tethering
        "192.168.42.1".to_string(),
        "192.168.137.1".to_string(), // Windows mobile hotspot
    ];
    hosts.extend(default_gateways());
    hosts.retain(|h| h.parse::<IpAddr>().ok().is_some_and(p2p::is_local));
    hosts.sort();
    hosts.dedup();
    hosts
}

fn default_gateways() -> Vec<String> {
    let Ok(text) = std::fs::read_to_string("/proc/net/route") else { return Vec::new() };
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let c: Vec<&str> = line.split_whitespace().collect();
        if c.len() < 3 || c[1] != "00000000" {
            continue;
        }
        let Ok(g) = u32::from_str_radix(c[2], 16) else { continue };
        let ip = std::net::Ipv4Addr::from(g.to_le_bytes());
        if ip.is_unspecified() || ip.is_loopback() || !p2p::is_local(IpAddr::V4(ip)) {
            continue;
        }
        out.push(ip.to_string());
    }
    out
}

/// Remembered address, then addresses the person typed, then hotspot and USB gateways. Public ones are dropped.
pub fn dial_targets(remembered: &str, direct: &[String], near: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for h in std::iter::once(remembered.to_string()).chain(direct.iter().cloned()).chain(near.iter().cloned()) {
        if h.is_empty() || out.contains(&h) {
            continue;
        }
        if accept_host(&h).is_ok() {
            out.push(h);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_public_address_is_refused_and_a_hotspot_address_is_kept() {
        assert!(accept_host("8.8.8.8").is_err());
        assert!(accept_host("1.1.1.1").is_err());
        assert!(accept_host("example.com").is_err());
        assert!(accept_host("").is_err());
        assert_eq!(accept_host("192.168.43.1").unwrap(), ("192.168.43.1".into(), None));
        assert_eq!(accept_host("192.168.42.129:47323").unwrap(), ("192.168.42.129".into(), Some(47323)));
        assert!(accept_host("10.0.0.5").is_ok());
        assert!(accept_host("172.16.0.1").is_ok());
        assert!(accept_host("169.254.8.8").is_ok());
        let dir = std::env::temp_dir().join(format!("fuwa-near-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(remember_direct(&dir, "8.8.8.8").is_err());
        remember_direct(&dir, "192.168.43.1").unwrap();
        assert_eq!(direct_hosts(&dir), vec!["192.168.43.1".to_string()]);
        for h in near_hosts() {
            assert!(accept_host(&h).is_ok(), "{h}");
        }
        assert!(near_hosts().contains(&"192.168.43.1".to_string()));
        let targets = dial_targets("8.8.8.8", &["10.1.1.1".into(), "1.2.3.4".into()], &near_hosts());
        assert!(!targets.iter().any(|h| h == "8.8.8.8" || h == "1.2.3.4"));
        assert!(targets.contains(&"10.1.1.1".to_string()));
        assert!(targets.contains(&"192.168.43.1".to_string()));
    }
}
