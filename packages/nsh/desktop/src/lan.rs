use std::net::{Ipv4Addr, SocketAddr, UdpSocket};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos::interfaces;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::interfaces;

fn default_route() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()? {
        SocketAddr::V4(addr) => Some(*addr.ip()),
        SocketAddr::V6(_) => None,
    }
}

pub(crate) fn origins(port: u16) -> Vec<String> {
    let mut urls = vec![format!("http://127.0.0.1:{port}")];
    let mut addresses = interfaces();
    let route = default_route();
    if addresses.is_empty()
        && let Some(ip) = route
    {
        addresses.push((ip, false));
    }
    addresses.retain(|(ip, _)| ip.is_private());
    if addresses.iter().any(|(_, physical)| *physical) {
        addresses.retain(|(_, physical)| *physical);
    }
    addresses.sort_by_key(|&(ip, _)| (Some(ip) != route, ip));
    for (ip, _) in addresses {
        let url = format!("http://{ip}:{port}");
        if !urls.contains(&url) {
            urls.push(url);
        }
    }
    urls
}
