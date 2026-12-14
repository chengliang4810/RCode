use std::{net::Ipv4Addr, ptr};
use windows_sys::Win32::{
    NetworkManagement::{
        IpHelper::{
            FreeMibTable, GetIfEntry2, GetUnicastIpAddressTable, IF_TYPE_ETHERNET_CSMACD,
            IF_TYPE_IEEE80211, MIB_IF_ROW2, MIB_UNICASTIPADDRESS_ROW, MIB_UNICASTIPADDRESS_TABLE,
        },
        Ndis::IfOperStatusUp,
    },
    Networking::WinSock::{AF_INET, IpDadStatePreferred},
};

struct Table(*mut MIB_UNICASTIPADDRESS_TABLE);

impl Drop for Table {
    fn drop(&mut self) {
        unsafe { FreeMibTable(self.0.cast()) }
    }
}

pub(super) fn interfaces() -> Vec<(Ipv4Addr, bool)> {
    let mut raw = ptr::null_mut();
    if unsafe { GetUnicastIpAddressTable(AF_INET, &mut raw) } != 0 || raw.is_null() {
        return Vec::new();
    }
    let table = Table(raw);
    // Windows owns the variable-length table until FreeMibTable.
    let rows: &[MIB_UNICASTIPADDRESS_ROW] = unsafe {
        std::slice::from_raw_parts(
            ptr::addr_of!((*table.0).Table).cast(),
            (*table.0).NumEntries as usize,
        )
    };
    let mut result = Vec::new();
    for row in rows {
        if row.SkipAsSource || row.DadState != IpDadStatePreferred {
            continue;
        }
        let mut adapter = MIB_IF_ROW2 {
            InterfaceLuid: row.InterfaceLuid,
            ..Default::default()
        };
        if unsafe { GetIfEntry2(&mut adapter) } != 0
            || adapter.OperStatus != IfOperStatusUp
            || !matches!(adapter.Type, IF_TYPE_ETHERNET_CSMACD | IF_TYPE_IEEE80211)
        {
            continue;
        }
        let ip = unsafe { row.Address.Ipv4.sin_addr.S_un.S_addr };
        let hardware = adapter.InterfaceAndOperStatusFlags._bitfield & 1 != 0;
        result.push((Ipv4Addr::from(ip.to_ne_bytes()), hardware));
    }
    result
}
