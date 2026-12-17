//! Picking real LAN addresses on hosts with Docker, VM bridges, Tailscale, and similar virtual interfaces.

use std::net::Ipv4Addr;

/// A usable IPv4 address on this machine, with its interface name and preference score.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalV4 {
    pub ip: Ipv4Addr,
    pub ifname: String,
    pub netmask: Option<Ipv4Addr>,
    pub score: i32,
}

/// True for interfaces that are not the machine's usual home-LAN link (docker, libvirt, tunnels, …).
pub fn is_virtual_iface(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    if n == "lo" || n.is_empty() {
        return true;
    }
    const PREFIXES: &[&str] = &[
        "docker",
        "br-",
        "virbr",
        "veth",
        "vether",
        "tailscale",
        "wg",
        "tun",
        "tap",
        "utun",
        "cni",
        "flannel",
        "kube",
        "podman",
        "vmnet",
        "vboxnet",
        "ppp",
        "nordlynx",
        "zt",
        "ham",
        "nebula",
        "nflog",
        "ifb",
    ];
    PREFIXES.iter().any(|p| n.starts_with(p))
}

/// Higher is better. Pure function for tests.
pub fn score_ipv4(ip: Ipv4Addr, ifname: &str) -> i32 {
    if !ip.is_private() && !ip.is_link_local() {
        return -500;
    }
    let mut score = 0;
    if is_virtual_iface(ifname) {
        score -= 200;
    }
    let o = ip.octets();
    match o[0] {
        192 if o[1] == 168 => score += 100,
        10 => score += 90,
        172 if (16..=31).contains(&o[1]) => {
            // Docker's default bridge is almost never where a phone should dial.
            score += if o[1] == 17 { 15 } else { 70 };
        }
        _ => {}
    }
    if ip.is_link_local() {
        score -= 60;
    }
    let n = ifname.to_ascii_lowercase();
    if n.starts_with("eth")
        || n.starts_with("enp")
        || n.starts_with("eno")
        || n.starts_with("ens")
        || n.starts_with("wlan")
        || n.starts_with("wlp")
        || n.starts_with("wl")
    {
        score += 45;
    }
    score
}

/// Subnet broadcast for an IPv4 address and netmask.
pub fn broadcast_v4(ip: Ipv4Addr, netmask: Ipv4Addr) -> Ipv4Addr {
    let i = u32::from(ip);
    let m = u32::from(netmask);
    Ipv4Addr::from(i | !m)
}

/// Addresses to send a LAN discovery UDP probe to (global broadcast plus each local subnet).
pub fn discovery_broadcasts(addrs: &[(Ipv4Addr, Option<Ipv4Addr>)]) -> Vec<Ipv4Addr> {
    let mut out = vec![Ipv4Addr::BROADCAST];
    for (ip, mask) in addrs {
        let Some(mask) = mask.filter(|m| *m != Ipv4Addr::from([255, 255, 255, 255])) else {
            continue;
        };
        let b = broadcast_v4(*ip, mask);
        if !out.contains(&b) {
            out.push(b);
        }
    }
    out
}

#[cfg(unix)]
fn interface_ipv4(addr: libc::in_addr) -> Ipv4Addr {
    // s_addr already holds network-order octets in memory, including on little-endian hosts.
    Ipv4Addr::from(addr.s_addr.to_ne_bytes())
}

/// Local addresses suitable for pairing links and discovery, best first.
#[cfg(unix)]
pub fn local_ipv4_addrs() -> Vec<LocalV4> {
    use std::ptr;

    let mut list: *mut libc::ifaddrs = ptr::null_mut();
    // SAFETY: freed with `freeifaddrs` below.
    if unsafe { libc::getifaddrs(&mut list) } != 0 || list.is_null() {
        return Vec::new();
    }
    let mut found: Vec<LocalV4> = Vec::new();
    let mut cur = list;
    while !cur.is_null() {
        let ifa = unsafe { &*cur };
        cur = ifa.ifa_next;
        let flags = ifa.ifa_flags as u32;
        if flags & libc::IFF_UP as u32 == 0 || flags & libc::IFF_LOOPBACK as u32 != 0 {
            continue;
        }
        let addr = ifa.ifa_addr;
        if addr.is_null() {
            continue;
        }
        if unsafe { (*addr).sa_family as i32 } != libc::AF_INET {
            continue;
        }
        let sin = unsafe { &*(addr as *const libc::sockaddr_in) };
        let ip = interface_ipv4(sin.sin_addr);
        if ip.is_unspecified() || ip.is_loopback() {
            continue;
        }
        let ifname = unsafe {
            std::ffi::CStr::from_ptr(ifa.ifa_name)
                .to_string_lossy()
                .into_owned()
        };
        let netmask = if ifa.ifa_netmask.is_null() {
            None
        } else if unsafe { (*ifa.ifa_netmask).sa_family as i32 } == libc::AF_INET {
            let nm = unsafe { &*(ifa.ifa_netmask as *const libc::sockaddr_in) };
            Some(interface_ipv4(nm.sin_addr))
        } else {
            None
        };
        let score = score_ipv4(ip, &ifname);
        found.push(LocalV4 { ip, ifname, netmask, score });
    }
    // SAFETY: `list` came from `getifaddrs`.
    unsafe { libc::freeifaddrs(list) };
    found.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.ip.cmp(&b.ip)));
    found.dedup_by(|a, b| a.ip == b.ip);
    found
}

#[cfg(not(unix))]
pub fn local_ipv4_addrs() -> Vec<LocalV4> {
    Vec::new()
}

/// Prefer the default route when it uses a real LAN interface.
pub fn best_lan_ipv4(addrs: &[LocalV4], route: Option<Ipv4Addr>) -> Option<Ipv4Addr> {
    // Interface enumeration isn't available everywhere. Never advertise a public route.
    if addrs.is_empty() {
        return route.filter(|ip| ip.is_private() || ip.is_link_local());
    }
    addrs.iter()
        .filter(|a| a.score > 0)
        .max_by_key(|a| (Some(a.ip) == route, a.score))
        .map(|a| a.ip)
}

pub fn lan_ipv4_list_for_discovery() -> Vec<(Ipv4Addr, Option<Ipv4Addr>)> {
    local_ipv4_addrs()
        .into_iter()
        .filter(|a| a.score > 0)
        .map(|a| (a.ip, a.netmask))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn interface_address_and_mask_keep_their_network_octets() {
        let addr = |bytes| interface_ipv4(libc::in_addr { s_addr: u32::from_ne_bytes(bytes) });
        let ip = addr([192, 168, 42, 17]);
        let mask = addr([255, 255, 252, 0]);
        assert_eq!(ip, Ipv4Addr::new(192, 168, 42, 17));
        assert_eq!(broadcast_v4(ip, mask), Ipv4Addr::new(192, 168, 43, 255));
    }

    #[test]
    fn pairing_uses_a_private_route_and_skips_virtual_interfaces() {
        let interface = |ip, name: &str| LocalV4 {
            ip, ifname: name.into(), netmask: None, score: score_ipv4(ip, name),
        };
        let wifi = Ipv4Addr::new(10, 0, 0, 12);
        let ethernet = Ipv4Addr::new(192, 168, 1, 20);
        let vpn = Ipv4Addr::new(10, 8, 0, 1);
        let public = Ipv4Addr::new(203, 0, 113, 5);
        let addrs = [interface(ethernet, "eth0"), interface(wifi, "wlan0"), interface(vpn, "tun0"), interface(public, "eth1")];
        assert_eq!(best_lan_ipv4(&addrs, Some(wifi)), Some(wifi));
        assert_eq!(best_lan_ipv4(&addrs, Some(vpn)), Some(ethernet));
        assert_eq!(best_lan_ipv4(&addrs[2..], Some(public)), None);
        assert_eq!(best_lan_ipv4(&[], Some(public)), None);
        assert_eq!(best_lan_ipv4(&[], Some(wifi)), Some(wifi));
    }

    #[test]
    fn virtual_names_and_scoring() {
        assert!(is_virtual_iface("docker0"));
        assert!(is_virtual_iface("br-abc123"));
        assert!(is_virtual_iface("virbr0"));
        assert!(is_virtual_iface("veth1234"));
        assert!(is_virtual_iface("tailscale0"));
        assert!(!is_virtual_iface("enp3s0"));
        assert!(!is_virtual_iface("wlan0"));

        let eth = score_ipv4(Ipv4Addr::new(192, 168, 1, 20), "enp3s0");
        let docker = score_ipv4(Ipv4Addr::new(172, 17, 0, 1), "docker0");
        let virbr = score_ipv4(Ipv4Addr::new(192, 168, 122, 1), "virbr0");
        assert!(eth > docker, "eth lan should beat docker");
        assert!(eth > virbr, "eth lan should beat libvirt bridge");
        assert!(score_ipv4(Ipv4Addr::new(10, 0, 0, 5), "enp0s31f6") > docker);
    }

    #[test]
    fn discovery_broadcast_list() {
        let addrs = vec![
            (Ipv4Addr::new(192, 168, 1, 10), Some(Ipv4Addr::new(255, 255, 255, 0))),
            (Ipv4Addr::new(10, 0, 0, 5), Some(Ipv4Addr::new(255, 255, 0, 0))),
        ];
        let b = discovery_broadcasts(&addrs);
        assert!(b.contains(&Ipv4Addr::BROADCAST));
        assert!(b.contains(&Ipv4Addr::new(192, 168, 1, 255)));
        assert!(b.contains(&Ipv4Addr::new(10, 0, 255, 255)));
    }

    #[test]
    fn virtual_docker_address_is_not_preferred() {
        let docker = LocalV4 {
            ip: Ipv4Addr::new(172, 17, 0, 1),
            ifname: "docker0".into(),
            netmask: None,
            score: score_ipv4(Ipv4Addr::new(172, 17, 0, 1), "docker0"),
        };
        assert!(docker.score <= 0);
    }
}
