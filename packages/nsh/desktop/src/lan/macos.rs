use std::ffi::{CStr, c_char, c_int, c_uint};
use std::net::Ipv4Addr;

const AF_INET: u8 = 2;
const IFF_UP: c_uint = 0x01;
const IFF_LOOPBACK: c_uint = 0x08;
const IFF_POINTOPOINT: c_uint = 0x10;
const IFF_RUNNING: c_uint = 0x40;

// Only the common Darwin ifaddrs and sockaddr prefixes are needed.
#[repr(C)]
struct Interface {
    next: *const Interface,
    name: *const c_char,
    flags: c_uint,
    address: *const Address,
}

#[repr(C)]
struct Address {
    length: u8,
    family: u8,
}

#[repr(C)]
struct InetAddress {
    header: Address,
    port: [u8; 2],
    octets: [u8; 4],
    padding: [u8; 8],
}

unsafe extern "C" {
    fn getifaddrs(head: *mut *mut Interface) -> c_int;
    fn freeifaddrs(head: *mut Interface);
}

struct InterfaceList(*mut Interface);

impl Drop for InterfaceList {
    fn drop(&mut self) {
        // SAFETY: This owns the original non-null result of getifaddrs.
        unsafe { freeifaddrs(self.0) }
    }
}

pub(super) fn interfaces() -> Vec<(Ipv4Addr, bool)> {
    let mut head = std::ptr::null_mut();
    // SAFETY: head is writable and used only after a successful call.
    if unsafe { getifaddrs(&mut head) } != 0 || head.is_null() {
        return Vec::new();
    }
    let list = InterfaceList(head);
    let mut cursor = list.0.cast_const();
    let mut addresses = Vec::new();
    // SAFETY: The list owns all nodes, names and socket addresses throughout iteration.
    while let Some(entry) = unsafe { cursor.as_ref() } {
        cursor = entry.next;
        if entry.flags & (IFF_UP | IFF_RUNNING) != IFF_UP | IFF_RUNNING
            || entry.flags & (IFF_LOOPBACK | IFF_POINTOPOINT) != 0
            || entry.name.is_null()
        {
            continue;
        }
        let Some(address) = (unsafe { entry.address.as_ref() }) else {
            continue;
        };
        if address.family != AF_INET || usize::from(address.length) < size_of::<InetAddress>() {
            continue;
        }
        let name = unsafe { CStr::from_ptr(entry.name) }.to_bytes();
        if [
            "utun", "tun", "tap", "ppp", "ipsec", "gif", "stf", "awdl", "llw", "vmenet", "vmnet",
            "vboxnet", "anpi", "p2p", "feth", "bridge",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix.as_bytes()))
        {
            continue;
        }
        // SAFETY: AF_INET and sa_len identify the full Darwin sockaddr_in.
        let octets = unsafe { (*entry.address.cast::<InetAddress>()).octets };
        let ip = Ipv4Addr::from(octets);
        if !ip.is_loopback() {
            addresses.push((ip, name.starts_with(b"en")));
        }
    }
    addresses
}
