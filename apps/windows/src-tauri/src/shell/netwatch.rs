use std::net::Ipv4Addr;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::NetworkManagement::IpHelper::{
    ConvertInterfaceAliasToLuid, FreeMibTable, GetBestRoute2, GetIpForwardTable2,
    GetIpInterfaceEntry, MIB_IPFORWARD_ROW2, MIB_IPFORWARD_TABLE2, MIB_IPINTERFACE_ROW,
};
use windows_sys::Win32::NetworkManagement::Ndis::NET_LUID_LH;
use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_INET};

use super::po0::Core;
use crate::netwatch_route::{RouteRecord, select_physical_default, woke_after_gap};

const INTERVAL: Duration = Duration::from_secs(5);
const PROBE: Ipv4Addr = Ipv4Addr::new(124, 221, 69, 228);
const TUN_ALIAS: &str = "po0-clash";

#[derive(PartialEq, Eq)]
struct Uplink {
    interface: u32,
    next_hop: u32,
    source: u32,
}

fn tun_luid() -> Option<u64> {
    let alias: Vec<u16> = TUN_ALIAS.encode_utf16().chain(std::iter::once(0)).collect();
    let mut luid = NET_LUID_LH::default();
    (unsafe { ConvertInterfaceAliasToLuid(alias.as_ptr(), &mut luid) } == 0)
        .then(|| unsafe { luid.Value })
}

fn interface_metric(interface_index: u32) -> Option<u32> {
    // SAFETY: MIB_IPINTERFACE_ROW is a plain-old-data out parameter initialized for an IPv4 interface.
    unsafe {
        let mut row: MIB_IPINTERFACE_ROW = std::mem::zeroed();
        row.Family = AF_INET;
        row.InterfaceIndex = interface_index;
        (GetIpInterfaceEntry(&mut row) == 0).then_some(row.Metric)
    }
}

fn default_routes() -> Vec<RouteRecord> {
    // SAFETY: GetIpForwardTable2 returns a pointer to an initialized variable-length MIB_IPFORWARD_TABLE2.
    unsafe {
        let mut table: *mut MIB_IPFORWARD_TABLE2 = std::ptr::null_mut();
        if GetIpForwardTable2(AF_INET, &mut table) != 0 || table.is_null() {
            return Vec::new();
        }
        let count = (*table).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), count);
        let routes = rows
            .iter()
            .filter(|row| row.NextHop.si_family == AF_INET)
            .filter_map(|row| {
                let metric = interface_metric(row.InterfaceIndex)?;
                Some(RouteRecord {
                    interface_luid: row.InterfaceLuid.Value,
                    interface_index: row.InterfaceIndex,
                    prefix_length: row.DestinationPrefix.PrefixLength,
                    next_hop: Ipv4Addr::from(u32::from_be(row.NextHop.Ipv4.sin_addr.S_un.S_addr)),
                    metric: row.Metric,
                    interface_metric: metric,
                    loopback: row.Loopback,
                })
            })
            .collect();
        FreeMibTable(table as *const _);
        routes
    }
}

fn source_address(route: &RouteRecord) -> Option<u32> {
    // SAFETY: plain-old-data out parameters are zero-initialised, so reading them is defined even when the call fails.
    unsafe {
        let mut destination: SOCKADDR_INET = std::mem::zeroed();
        destination.Ipv4.sin_family = AF_INET;
        destination.Ipv4.sin_addr.S_un.S_addr = u32::from_ne_bytes(PROBE.octets());
        let mut best_route: MIB_IPFORWARD_ROW2 = std::mem::zeroed();
        let mut source: SOCKADDR_INET = std::mem::zeroed();
        let luid = NET_LUID_LH {
            Value: route.interface_luid,
        };
        let status = GetBestRoute2(
            &luid,
            route.interface_index,
            std::ptr::null(),
            &destination,
            0,
            &mut best_route,
            &mut source,
        );
        (status == 0 && source.si_family == AF_INET).then_some(source.Ipv4.sin_addr.S_un.S_addr)
    }
}

fn uplink() -> Option<Uplink> {
    let route = select_physical_default(&default_routes(), tun_luid())?;
    let source = source_address(&route)?;
    Some(Uplink {
        interface: route.interface_index,
        next_hop: u32::from_ne_bytes(route.next_hop.octets()),
        source,
    })
}

pub fn spawn(core: Arc<Core>) {
    thread::Builder::new()
        .name("netwatch".into())
        .spawn(move || {
            let mut last = uplink();
            let mut last_tick = Instant::now();
            loop {
                thread::sleep(INTERVAL);
                let elapsed = last_tick.elapsed();
                last_tick = Instant::now();
                let now = uplink();
                if now != last || woke_after_gap(elapsed, INTERVAL) {
                    last = now;
                    core.network_changed();
                }
            }
        })
        .expect("spawn network watcher");
}
