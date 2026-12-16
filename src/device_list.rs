use super::Device;
use std::net::Ipv4Addr;

#[derive(Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SortBy {
    #[default]
    Ip,
    Model,
    Mac,
}

#[derive(Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum StatusFilter {
    #[default]
    All,
    Changed,
    Conflict,
    Cache,
    Pending,
}
#[derive(Default)]
pub struct DeviceList {
    pub status: StatusFilter,
    pub(super) favorites: super::favorites::Favorites,
    pub query: String,
    pub client: String,
    pub group: String,
    pub sort: SortBy,
    pub descending: bool,
}

fn compact_mac(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, ':' | '-' | '.'))
        .collect::<String>()
        .to_ascii_lowercase()
}

impl DeviceList {
    pub fn reset_status(&mut self) {
        self.status = StatusFilter::All;
    }
    pub(super) fn filtered(&self) -> bool {
        self.status != StatusFilter::All
            || self.favorites.only
            || !self.query.trim().is_empty()
            || !self.client.is_empty()
            || !self.group.is_empty()
    }
    pub fn rows(&self, devices: &[Device]) -> Vec<usize> {
        self.matching(devices, self.status)
    }
    pub fn pending_rows(&self, devices: &[Device]) -> Vec<usize> {
        self.matching(devices, StatusFilter::All)
    }
    fn matching(&self, devices: &[Device], status: StatusFilter) -> Vec<usize> {
        let query = self.query.trim().to_lowercase();
        let hex = compact_mac(&query);
        let match_mac = !hex.is_empty() && hex.bytes().all(|c| c.is_ascii_hexdigit());
        let mut rows: Vec<_> = devices
            .iter()
            .enumerate()
            .filter_map(|(i, d)| {
                if !match status {
                    StatusFilter::All => true,
                    StatusFilter::Changed => !d.detail("change").is_empty(),
                    StatusFilter::Conflict => d.blocked(),
                    StatusFilter::Cache => d.source == "Cache ARP",
                    StatusFilter::Pending => false,
                } {
                    return None;
                }
                if (!self.client.is_empty() && d.detail("client") != self.client)
                    || (!self.group.is_empty()
                        && !d
                            .detail("groups")
                            .split(',')
                            .any(|g| g.trim() == self.group))
                {
                    return None;
                }
                if self.favorites.only && !self.favorites.contains(d) {
                    return None;
                }
                let found = query.is_empty()
                    || d.ip.contains(&query)
                    || d.model.to_lowercase().contains(&query)
                    || ["alias", "client", "site", "groups", "serial"]
                        .iter()
                        .any(|k| d.detail(k).to_lowercase().contains(&query))
                    || (match_mac && compact_mac(&d.mac).contains(&hex));
                found.then_some(i)
            })
            .collect();
        let ip = |i: usize| devices[i].ip.parse::<Ipv4Addr>().ok();
        match self.sort {
            SortBy::Ip => rows.sort_by_cached_key(|&i| ip(i)),
            SortBy::Model => rows.sort_by_cached_key(|&i| (devices[i].model.to_lowercase(), ip(i))),
            SortBy::Mac => rows.sort_by_cached_key(|&i| (compact_mac(&devices[i].mac), ip(i))),
        }
        if self.descending {
            rows.reverse();
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn searches_and_orders_original_row_indices() {
        let devices: Vec<_> = [
            ("10.0.0.100", "VIP-Z", "AA-BB-CC-01-02-03"),
            ("10.0.0.9", "vip-A", "AA:BB:CC:10:20:30"),
            ("10.0.0.23", "NVR", ""),
        ]
        .into_iter()
        .map(|(ip, model, mac)| Device {
            ip: ip.into(),
            model: model.into(),
            mac: mac.into(),
            source: String::new(),
            web: String::new(),
            onvif: String::new(),
            outside: false,
            info: Default::default(),
        })
        .collect();
        let mut list = DeviceList::default();
        assert_eq!(list.rows(&devices), [1, 2, 0]);
        for query in [" VIP ", "aa:bb:cc", "AABBCC", "aa-bb-cc", "10.0.0."] {
            list.query = query.into();
            if query == "10.0.0." {
                assert_eq!(list.rows(&devices), [1, 2, 0]);
            } else {
                assert_eq!(list.rows(&devices), [1, 0]);
            }
        }
        list.query = "vip".into();
        list.sort = SortBy::Model;
        assert_eq!(list.rows(&devices), [1, 0]);
        list.descending = true;
        assert_eq!(list.rows(&devices), [0, 1]);
        list.sort = SortBy::Mac;
        assert_eq!(list.rows(&devices), [1, 0]);
        list.query = "ausente".into();
        assert!(list.rows(&devices).is_empty());
    }
}
