use std::net::Ipv4Addr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteRecord {
    pub interface_luid: u64,
    pub interface_index: u32,
    pub prefix_length: u8,
    pub next_hop: Ipv4Addr,
    pub metric: u32,
    pub interface_metric: u32,
    pub loopback: bool,
}

pub fn select_physical_default(
    routes: &[RouteRecord],
    tun_luid: Option<u64>,
) -> Option<RouteRecord> {
    routes
        .iter()
        .filter(|route| route.prefix_length == 0)
        .filter(|route| !route.loopback)
        .filter(|route| tun_luid != Some(route.interface_luid))
        .filter(|route| !route.next_hop.is_unspecified() && !route.next_hop.is_loopback())
        .min_by_key(|route| {
            (
                route.metric.saturating_add(route.interface_metric),
                route.interface_index,
            )
        })
        .copied()
}

pub fn woke_after_gap(elapsed: std::time::Duration, interval: std::time::Duration) -> bool {
    elapsed > interval * 2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(luid: u64, index: u32, prefix: u8, hop: [u8; 4], metric: u32) -> RouteRecord {
        RouteRecord {
            interface_luid: luid,
            interface_index: index,
            prefix_length: prefix,
            next_hop: Ipv4Addr::from(hop),
            metric,
            interface_metric: 0,
            loopback: false,
        }
    }

    fn record_with_interface_metric(
        luid: u64,
        index: u32,
        metric: u32,
        interface_metric: u32,
    ) -> RouteRecord {
        let mut route = record(luid, index, 0, [10, 0, 0, 1], metric);
        route.interface_metric = interface_metric;
        route
    }

    #[test]
    fn picks_lowest_metric_physical_default() {
        let routes = [
            record(1, 10, 0, [192, 168, 1, 1], 50),
            record(2, 20, 0, [10, 0, 0, 1], 25),
        ];
        let picked = select_physical_default(&routes, None).unwrap();
        assert_eq!(picked.interface_index, 20);
        assert_eq!(picked.next_hop, Ipv4Addr::new(10, 0, 0, 1));
    }

    #[test]
    fn includes_the_interface_metric_when_choosing_the_default_route() {
        let routes = [
            record_with_interface_metric(1, 10, 5, 75),
            record_with_interface_metric(2, 20, 50, 25),
        ];
        let picked = select_physical_default(&routes, None).unwrap();
        assert_eq!(picked.interface_index, 20);
    }

    #[test]
    fn ignores_the_tun_default_route() {
        let routes = [
            record(99, 7, 0, [198, 18, 0, 1], 0),
            record(2, 20, 0, [10, 0, 0, 1], 25),
        ];
        let picked = select_physical_default(&routes, Some(99)).unwrap();
        assert_eq!(picked.interface_index, 20);
    }

    #[test]
    fn ignores_other_prefixes_loopback_and_invalid_next_hops() {
        let mut loopback = record(1, 10, 0, [192, 168, 1, 1], 1);
        loopback.loopback = true;
        let routes = [
            loopback,
            record(2, 20, 24, [192, 168, 1, 1], 1),
            record(3, 30, 0, [0, 0, 0, 0], 1),
            record(4, 40, 0, [127, 0, 0, 1], 1),
            record(5, 50, 0, [192, 168, 5, 1], 30),
        ];
        let picked = select_physical_default(&routes, None).unwrap();
        assert_eq!(picked.interface_index, 50);
    }

    #[test]
    fn reports_no_uplink_when_only_the_tun_default_remains() {
        let routes = [record(99, 7, 0, [198, 18, 0, 1], 0)];
        assert_eq!(select_physical_default(&routes, Some(99)), None);
    }

    #[test]
    fn a_default_route_switch_changes_the_fingerprint() {
        let wifi = [record(2, 20, 0, [192, 168, 1, 1], 25)];
        let ethernet = [record(3, 30, 0, [10, 0, 0, 1], 25)];
        let wifi_pick = select_physical_default(&wifi, Some(99));
        let ethernet_pick = select_physical_default(&ethernet, Some(99));
        assert_ne!(wifi_pick, ethernet_pick);
    }

    #[test]
    fn detects_a_suspended_loop_but_not_a_normal_tick() {
        let interval = std::time::Duration::from_secs(5);
        assert!(!woke_after_gap(std::time::Duration::from_secs(5), interval));
        assert!(woke_after_gap(std::time::Duration::from_secs(60), interval));
    }
}
