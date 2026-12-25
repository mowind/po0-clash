use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde::de::{self, Visitor};
use serde_json::Value;

use super::controller::parse_json_bytes;
use super::{Controller, lock};
use crate::error::Result;
use crate::model::{
    Connection, Connections, LogEntry, TelemetrySnapshot, Traffic, TrafficOverview,
};
use crate::options::LogLevel;
use crate::util;

const TRAFFIC_HISTORY: usize = 60;
const KEPT: usize = 500;

/// What the engine reports while it runs. Logs and requests outlive a session so a failed start can still be read.
/// Requests are new connections seen by polling `/connections`, so very short ones can be missed, more often while
/// no window is open.
#[derive(Default)]
pub struct Monitor {
    inactive: AtomicBool,
    suspended: AtomicBool,
    traffic_wanted: AtomicBool,
    only_proxy: AtomicBool,
    wake_mu: Mutex<u64>,
    wake_cv: Condvar,
    log_level: Mutex<LogLevel>,
    traffic: Mutex<VecDeque<Traffic>>,
    memory: AtomicU64,
    connections: Mutex<Connections>,
    proxied: Mutex<Proxied>,
    logs: Mutex<VecDeque<LogEntry>>,
    requests: Mutex<Requests>,
}

impl Monitor {
    pub fn watch(self: &Arc<Self>, controller: &Controller, stop: &Arc<AtomicBool>) {
        self.follow(controller, stop, Self::traffic_stream, |monitor, line| {
            if !monitor.only_proxy.load(Ordering::Relaxed)
                && let Ok(value) = serde_json::from_str::<Value>(line)
            {
                monitor.record(Traffic {
                    up: number(&value, "up"),
                    down: number(&value, "down"),
                });
            }
        });
        self.follow(controller, stop, Self::active_stream, |monitor, line| {
            if let Ok(value) = serde_json::from_str::<Value>(line) {
                monitor
                    .memory
                    .store(number(&value, "inuse"), Ordering::Relaxed);
            }
        });
        self.follow(controller, stop, Self::logs_stream, |monitor, line| {
            if let Some(entry) = parse_log(line) {
                push_capped(&mut lock(&monitor.logs), entry);
            }
        });
        let (monitor, controller, stop) = (self.clone(), controller.clone(), stop.clone());
        thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                if !monitor.should_poll_connections() {
                    monitor.wait_until_change(stop.as_ref(), |m| m.should_poll_connections());
                    continue;
                }
                let _ = monitor.poll(&controller, &stop);
                monitor.wait_timeout(Duration::from_secs(1), stop.as_ref());
            }
        });
    }

    pub fn notify_wake(&self) {
        let mut seq = lock(&self.wake_mu);
        *seq = seq.wrapping_add(1);
        self.wake_cv.notify_all();
    }

    fn wait_until_change(&self, stop: &AtomicBool, ready: impl Fn(&Self) -> bool) {
        let mut guard = lock(&self.wake_mu);
        while !stop.load(Ordering::SeqCst) && !ready(self) {
            guard = self
                .wake_cv
                .wait(guard)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn wait_timeout(&self, duration: Duration, stop: &AtomicBool) {
        let guard = lock(&self.wake_mu);
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let seq = *guard;
        let _ = self
            .wake_cv
            .wait_timeout_while(guard, duration, |cur| {
                *cur == seq && !stop.load(Ordering::SeqCst)
            })
            .unwrap_or_else(PoisonError::into_inner);
    }

    fn should_poll_connections(&self) -> bool {
        if self.suspended.load(Ordering::Relaxed) {
            return false;
        }
        !self.inactive.load(Ordering::Relaxed)
            || (self.traffic_wanted.load(Ordering::Relaxed)
                && self.only_proxy.load(Ordering::Relaxed))
    }

    fn active_stream(&self) -> Option<Stream> {
        (!self.suspended.load(Ordering::Relaxed) && !self.inactive.load(Ordering::Relaxed))
            .then_some(Stream::Memory)
    }

    fn traffic_stream(&self) -> Option<Stream> {
        (!self.suspended.load(Ordering::Relaxed)
            && (!self.inactive.load(Ordering::Relaxed)
                || self.traffic_wanted.load(Ordering::Relaxed)))
        .then_some(Stream::Traffic)
    }

    fn logs_stream(&self) -> Option<Stream> {
        if self.suspended.load(Ordering::Relaxed) {
            return None;
        }
        let level = *lock(&self.log_level);
        (level != LogLevel::Silent).then_some(Stream::Logs(level))
    }

    /// Streams `path` until the session stops, subscribing again whenever the path it gives changes.
    fn follow(
        self: &Arc<Self>,
        controller: &Controller,
        stop: &Arc<AtomicBool>,
        stream: impl Fn(&Self) -> Option<Stream> + Send + 'static,
        on_line: impl Fn(&Self, &str) + Send + 'static,
    ) {
        let (monitor, controller, stop) = (self.clone(), controller.clone(), stop.clone());
        thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                let Some(current) = stream(&monitor) else {
                    monitor.wait_until_change(stop.as_ref(), |m| stream(m).is_some());
                    continue;
                };
                let done = AtomicBool::new(false);
                let _ = controller.stream(&current.path(), &done, |line| {
                    if stop.load(Ordering::SeqCst) || stream(&monitor) != Some(current) {
                        done.store(true, Ordering::SeqCst);
                    } else {
                        on_line(&monitor, line);
                    }
                });
                if !stop.load(Ordering::SeqCst) && stream(&monitor).is_some() {
                    monitor.wait_timeout(Duration::from_secs(1), stop.as_ref());
                }
            }
        });
    }

    pub fn poll(&self, controller: &Controller, stop: &AtomicBool) -> Result<()> {
        let bytes = controller.bytes("GET", "/connections", None)?;
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        let (items, upload_total, download_total) = parse_connections(&bytes);
        {
            let mut requests = lock(&self.requests);
            for item in &items {
                requests.record(item);
            }
        }
        let (rate, proxied_totals) = {
            let mut proxied = lock(&self.proxied);
            (proxied.add(&items), (proxied.upload, proxied.download))
        };
        let (upload_total, download_total) = if self.only_proxy.load(Ordering::Relaxed) {
            if let Some(rate) = rate {
                self.record(rate);
            }
            proxied_totals
        } else {
            (upload_total, download_total)
        };
        self.replace_connections(upload_total, download_total, items);
        Ok(())
    }

    /// A falling cumulative counter means the upstream reset; the old chart window no longer belongs to this run.
    fn replace_connections(&self, upload_total: u64, download_total: u64, items: Vec<Connection>) {
        let mut connections = lock(&self.connections);
        if upload_total < connections.upload_total || download_total < connections.download_total {
            lock(&self.traffic).clear();
        }
        *connections = Connections {
            upload_total,
            download_total,
            items,
        };
    }

    fn record(&self, traffic: Traffic) {
        let mut history = lock(&self.traffic);
        if history.len() == TRAFFIC_HISTORY {
            history.pop_front();
        }
        history.push_back(traffic);
    }

    /// The history restarts on a switch, so the chart never mixes all traffic with proxied traffic.
    pub fn set_only_proxy(&self, only_proxy: bool) {
        if self.only_proxy.swap(only_proxy, Ordering::Relaxed) != only_proxy {
            lock(&self.traffic).clear();
            self.notify_wake();
        }
    }

    pub fn set_log_level(&self, level: LogLevel) {
        let mut current = lock(&self.log_level);
        if *current != level {
            *current = level;
            drop(current);
            self.notify_wake();
        }
    }

    #[cfg(test)]
    pub fn log_level(&self) -> LogLevel {
        *lock(&self.log_level)
    }

    #[cfg(test)]
    pub fn only_proxy(&self) -> bool {
        self.only_proxy.load(Ordering::Relaxed)
    }

    pub fn set_active(&self, active: bool) {
        if self.inactive.swap(!active, Ordering::Relaxed) == active {
            self.notify_wake();
        }
    }

    pub fn set_suspended(&self, suspended: bool) {
        if self.suspended.swap(suspended, Ordering::Relaxed) != suspended {
            self.notify_wake();
        }
    }

    pub fn set_traffic_active(&self, active: bool) {
        if self.traffic_wanted.swap(active, Ordering::Relaxed) != active {
            self.notify_wake();
        }
    }

    pub fn traffic(&self) -> Traffic {
        lock(&self.traffic).back().copied().unwrap_or_default()
    }

    pub fn traffic_history(&self) -> Vec<Traffic> {
        lock(&self.traffic).iter().copied().collect()
    }

    pub fn memory(&self) -> u64 {
        self.memory.load(Ordering::Relaxed)
    }

    pub fn traffic_overview(&self) -> TrafficOverview {
        let history = self.traffic_history();
        let memory = self.memory();
        let request_count = lock(&self.requests).len() as u32;
        let connections = lock(&self.connections);
        let tcp_count = connections
            .items
            .iter()
            .filter(|item| item.network.eq_ignore_ascii_case("tcp"))
            .count() as u32;
        let udp_count = connections
            .items
            .iter()
            .filter(|item| item.network.eq_ignore_ascii_case("udp"))
            .count() as u32;
        TrafficOverview {
            history,
            memory,
            upload_total: connections.upload_total,
            download_total: connections.download_total,
            active_count: connections.items.len() as u32,
            tcp_count,
            udp_count,
            request_count,
        }
    }

    pub fn telemetry_snapshot(&self) -> TelemetrySnapshot {
        let (upload_total, download_total, active_count, tcp_count, udp_count) = {
            let connections = lock(&self.connections);
            let count = |network: &str| {
                connections
                    .items
                    .iter()
                    .filter(|item| item.network.eq_ignore_ascii_case(network))
                    .count() as u32
            };
            (
                connections.upload_total,
                connections.download_total,
                connections.items.len() as u32,
                count("tcp"),
                count("udp"),
            )
        };
        TelemetrySnapshot {
            at: util::now(),
            active: !self.inactive.load(Ordering::Relaxed),
            suspended: self.suspended.load(Ordering::Relaxed),
            memory: self.memory(),
            traffic: self.traffic(),
            upload_total,
            download_total,
            active_count,
            tcp_count,
            udp_count,
            request_count: lock(&self.requests).len() as u32,
            log_count: lock(&self.logs).len() as u32,
            log_cap: KEPT as u32,
        }
    }

    pub fn connections(&self) -> Connections {
        lock(&self.connections).clone()
    }

    pub fn logs(&self) -> Vec<LogEntry> {
        lock(&self.logs).iter().cloned().collect()
    }

    pub fn requests(&self) -> Vec<Connection> {
        lock(&self.requests).snapshot()
    }

    /// Developer mode's log test fills the log list with lines of varied length.
    pub fn add_test_logs(&self) {
        let mut logs = lock(&self.logs);
        for index in 0..1000 {
            push_capped(
                &mut logs,
                LogEntry {
                    level: LogLevel::Info,
                    message: format!("[{index}] {}", util::random_secret(20 + index * 37 % 180)),
                    at: util::now(),
                },
            );
        }
    }

    pub fn clear_logs(&self) {
        lock(&self.logs).clear();
    }

    pub fn clear_requests(&self) {
        lock(&self.requests).clear();
    }

    /// Live figures end with the session; logs and requests stay.
    pub fn reset(&self) {
        lock(&self.traffic).clear();
        self.memory.store(0, Ordering::Relaxed);
        *lock(&self.connections) = Connections::default();
        *lock(&self.proxied) = Proxied::default();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stream {
    Traffic,
    Memory,
    Logs(LogLevel),
}

impl Stream {
    fn path(self) -> String {
        match self {
            Self::Traffic => "/traffic".to_owned(),
            Self::Memory => "/memory".to_owned(),
            Self::Logs(level) => format!("/logs?level={}", level.as_str()),
        }
    }
}

#[derive(Default)]
struct Requests {
    entries: VecDeque<Connection>,
    index: HashMap<String, u64>,
    first: u64,
    next: u64,
}

impl Requests {
    fn record(&mut self, item: &Connection) {
        if let Some(seq) = self.index.get(item.id.as_str()).copied() {
            let position = (seq - self.first) as usize;
            self.entries[position].clone_from(item);
            return;
        }
        if self.entries.len() == KEPT {
            if let Some(evicted) = self.entries.pop_front() {
                self.index.remove(evicted.id.as_str());
            }
            self.first += 1;
        }
        self.index.insert(item.id.clone(), self.next);
        self.entries.push_back(item.clone());
        self.next += 1;
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.index.clear();
        self.first = 0;
        self.next = 0;
    }

    fn len(&self) -> usize {
        self.entries.len()
    }

    fn snapshot(&self) -> Vec<Connection> {
        self.entries.iter().cloned().collect()
    }
}

/// mihomo's `/traffic` and totals include direct traffic, so proxy-only figures add up how much each proxied
/// connection grew between polls. What a connection moves after the last poll before it closes is missed.
#[derive(Default)]
struct Proxied {
    seen: HashMap<String, Seen>,
    polled_at: Option<Instant>,
    upload: u64,
    download: u64,
    polls: u64,
}

struct Seen {
    upload: u64,
    download: u64,
    poll: u64,
}

impl Proxied {
    /// Adds what proxied connections moved since the last poll and returns it as a rate.
    fn add(&mut self, items: &[Connection]) -> Option<Traffic> {
        let (mut up, mut down) = (0, 0);
        self.polls = self.polls.wrapping_add(1);
        let poll = self.polls;
        for item in items {
            let (last_up, last_down) = match self.seen.get_mut(item.id.as_str()) {
                Some(seen) => {
                    let last = (seen.upload, seen.download);
                    seen.upload = item.upload;
                    seen.download = item.download;
                    seen.poll = poll;
                    last
                }
                None => {
                    self.seen.insert(
                        item.id.clone(),
                        Seen {
                            upload: item.upload,
                            download: item.download,
                            poll,
                        },
                    );
                    (0, 0)
                }
            };
            if item.chains.first().is_some_and(|node| node != "DIRECT") {
                up += item.upload.saturating_sub(last_up);
                down += item.download.saturating_sub(last_down);
            }
        }
        self.seen.retain(|_, seen| seen.poll == poll);
        if self.seen.capacity() > 4 * self.seen.len() + 64 {
            self.seen.shrink_to_fit();
        }
        self.upload += up;
        self.download += down;
        let now = Instant::now();
        let seconds = now
            .duration_since(self.polled_at.replace(now)?)
            .as_secs_f64();
        (seconds > 0.0).then(|| Traffic {
            up: (up as f64 / seconds) as u64,
            down: (down as f64 / seconds) as u64,
        })
    }
}

fn push_capped<T>(queue: &mut VecDeque<T>, item: T) {
    if queue.len() == KEPT {
        queue.pop_front();
    }
    queue.push_back(item);
}

fn number(value: &Value, name: &str) -> u64 {
    value.get(name).and_then(Value::as_u64).unwrap_or(0)
}

fn text<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name).and_then(Value::as_str)
}

#[derive(serde::Deserialize)]
struct LogLine<'a> {
    #[serde(rename = "type", borrow)]
    level: Option<&'a str>,
    #[serde(borrow)]
    payload: Option<&'a str>,
}

fn parse_log(line: &str) -> Option<LogEntry> {
    let (level, message) = match serde_json::from_str::<LogLine>(line) {
        Ok(parsed) => (
            parsed
                .level
                .and_then(LogLevel::parse)
                .unwrap_or(LogLevel::Info),
            parsed.payload.unwrap_or_default().to_owned(),
        ),
        Err(_) => {
            let value: Value = serde_json::from_str(line).ok()?;
            (
                text(&value, "type")
                    .and_then(LogLevel::parse)
                    .unwrap_or(LogLevel::Info),
                text(&value, "payload").unwrap_or_default().to_owned(),
            )
        }
    };
    Some(LogEntry {
        level,
        message,
        at: util::now(),
    })
}

fn parse_connection(value: &Value) -> Option<Connection> {
    let meta = value.get("metadata")?;
    let field = |name: &str| text(meta, name).unwrap_or_default();
    let host = [field("host"), field("sniffHost"), field("destinationIP")]
        .into_iter()
        .find(|host| !host.is_empty())
        .unwrap_or_default();
    let optional = |name: &str| {
        Some(field(name))
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    Some(Connection {
        id: text(value, "id")?.to_owned(),
        network: field("network").to_owned(),
        inbound: field("type").to_owned(),
        host: address(host, field("destinationPort")),
        destination: address(field("destinationIP"), field("destinationPort")),
        source: address(field("sourceIP"), field("sourcePort")),
        process: optional("process"),
        process_path: optional("processPath"),
        rule: text(value, "rule").unwrap_or_default().to_owned(),
        rule_payload: text(value, "rulePayload").unwrap_or_default().to_owned(),
        chains: value
            .get("chains")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        upload: number(value, "upload"),
        download: number(value, "download"),
        start: text(value, "start")
            .and_then(util::parse_time)
            .unwrap_or_else(util::now),
    })
}

fn address(host: &str, port: &str) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

enum JsonStr<'a> {
    Borrowed(&'a str),
    Owned(String),
}

impl<'a> JsonStr<'a> {
    fn as_str(&self) -> &str {
        match self {
            Self::Borrowed(text) => text,
            Self::Owned(text) => text,
        }
    }

    fn into_string(self) -> String {
        match self {
            Self::Borrowed(text) => text.to_owned(),
            Self::Owned(text) => text,
        }
    }
}

impl<'de: 'a, 'a> serde::Deserialize<'de> for JsonStr<'a> {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        struct StrVisitor;

        impl<'de> Visitor<'de> for StrVisitor {
            type Value = JsonStr<'de>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a string")
            }

            fn visit_borrowed_str<E: de::Error>(
                self,
                value: &'de str,
            ) -> std::result::Result<Self::Value, E> {
                Ok(JsonStr::Borrowed(value))
            }

            fn visit_str<E: de::Error>(self, value: &str) -> std::result::Result<Self::Value, E> {
                Ok(JsonStr::Owned(value.to_owned()))
            }

            fn visit_string<E: de::Error>(
                self,
                value: String,
            ) -> std::result::Result<Self::Value, E> {
                Ok(JsonStr::Owned(value))
            }
        }

        deserializer.deserialize_str(StrVisitor)
    }
}

#[derive(serde::Deserialize)]
struct ConnectionsBody<'a> {
    #[serde(default, borrow)]
    connections: Option<Vec<RawConnection<'a>>>,
    #[serde(default, rename = "uploadTotal")]
    upload_total: Option<u64>,
    #[serde(default, rename = "downloadTotal")]
    download_total: Option<u64>,
}

#[derive(serde::Deserialize)]
struct RawConnection<'a> {
    #[serde(borrow)]
    id: JsonStr<'a>,
    #[serde(default, borrow)]
    metadata: MetadataField<'a>,
    #[serde(default, borrow)]
    rule: Option<JsonStr<'a>>,
    #[serde(default, borrow, rename = "rulePayload")]
    rule_payload: Option<JsonStr<'a>>,
    #[serde(default, borrow)]
    chains: Option<Vec<JsonStr<'a>>>,
    #[serde(default)]
    upload: Option<u64>,
    #[serde(default)]
    download: Option<u64>,
    #[serde(default, borrow)]
    start: Option<JsonStr<'a>>,
}

#[derive(serde::Deserialize)]
struct RawMetadata<'a> {
    #[serde(default, borrow)]
    host: Option<JsonStr<'a>>,
    #[serde(default, borrow, rename = "sniffHost")]
    sniff_host: Option<JsonStr<'a>>,
    #[serde(default, borrow, rename = "destinationIP")]
    destination_ip: Option<JsonStr<'a>>,
    #[serde(default, borrow, rename = "destinationPort")]
    destination_port: Option<JsonStr<'a>>,
    #[serde(default, borrow, rename = "sourceIP")]
    source_ip: Option<JsonStr<'a>>,
    #[serde(default, borrow, rename = "sourcePort")]
    source_port: Option<JsonStr<'a>>,
    #[serde(default, borrow)]
    network: Option<JsonStr<'a>>,
    #[serde(default, borrow, rename = "type")]
    kind: Option<JsonStr<'a>>,
    #[serde(default, borrow)]
    process: Option<JsonStr<'a>>,
    #[serde(default, borrow, rename = "processPath")]
    process_path: Option<JsonStr<'a>>,
}

#[derive(Default)]
struct MetadataField<'a> {
    present: bool,
    value: Option<RawMetadata<'a>>,
}

impl<'de: 'a, 'a> serde::Deserialize<'de> for MetadataField<'a> {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        struct MetaVisitor;

        impl<'de> Visitor<'de> for MetaVisitor {
            type Value = MetadataField<'de>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("metadata")
            }

            fn visit_none<E: de::Error>(self) -> std::result::Result<Self::Value, E> {
                Ok(MetadataField {
                    present: true,
                    value: None,
                })
            }

            fn visit_unit<E: de::Error>(self) -> std::result::Result<Self::Value, E> {
                Ok(MetadataField {
                    present: true,
                    value: None,
                })
            }

            fn visit_some<D: serde::Deserializer<'de>>(
                self,
                deserializer: D,
            ) -> std::result::Result<Self::Value, D::Error> {
                RawMetadata::deserialize(deserializer).map(|meta| MetadataField {
                    present: true,
                    value: Some(meta),
                })
            }
        }

        deserializer.deserialize_option(MetaVisitor)
    }
}

// Borrows unescaped fields; anything unusual falls back to the Value path below.
fn parse_connections(bytes: &[u8]) -> (Vec<Connection>, u64, u64) {
    match serde_json::from_slice::<ConnectionsBody>(bytes) {
        Ok(body) => (
            body.connections
                .unwrap_or_default()
                .into_iter()
                .filter_map(fast_connection)
                .collect(),
            body.upload_total.unwrap_or(0),
            body.download_total.unwrap_or(0),
        ),
        Err(_) => {
            let value = parse_json_bytes(bytes);
            (
                value
                    .get("connections")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(parse_connection)
                    .collect(),
                number(&value, "uploadTotal"),
                number(&value, "downloadTotal"),
            )
        }
    }
}

fn fast_connection(raw: RawConnection<'_>) -> Option<Connection> {
    if !raw.metadata.present {
        return None;
    }
    let meta = raw.metadata.value;
    let (
        host_field,
        sniff_host,
        destination_ip,
        destination_port,
        source_ip,
        source_port,
        network,
        inbound,
        process,
        process_path,
    ) = match meta {
        Some(meta) => (
            text_of(meta.host),
            text_of(meta.sniff_host),
            text_of(meta.destination_ip),
            text_of(meta.destination_port),
            text_of(meta.source_ip),
            text_of(meta.source_port),
            text_of(meta.network),
            text_of(meta.kind),
            text_of(meta.process),
            text_of(meta.process_path),
        ),
        None => Default::default(),
    };
    let host = if !host_field.is_empty() {
        host_field.as_str()
    } else if !sniff_host.is_empty() {
        sniff_host.as_str()
    } else {
        destination_ip.as_str()
    };
    let optional = |value: String| Some(value).filter(|value| !value.is_empty());
    Some(Connection {
        id: raw.id.into_string(),
        network,
        inbound,
        host: address(host, &destination_port),
        destination: address(&destination_ip, &destination_port),
        source: address(&source_ip, &source_port),
        process: optional(process),
        process_path: optional(process_path),
        rule: raw.rule.map(JsonStr::into_string).unwrap_or_default(),
        rule_payload: raw
            .rule_payload
            .map(JsonStr::into_string)
            .unwrap_or_default(),
        chains: raw
            .chains
            .unwrap_or_default()
            .into_iter()
            .map(JsonStr::into_string)
            .collect(),
        upload: raw.upload.unwrap_or(0),
        download: raw.download.unwrap_or(0),
        start: raw
            .start
            .as_ref()
            .and_then(|value| util::parse_time(value.as_str()))
            .unwrap_or_else(util::now),
    })
}

fn text_of(value: Option<JsonStr<'_>>) -> String {
    value.map(JsonStr::into_string).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_mihomo_connections() {
        let connection = parse_connection(&json!({
            "id": "c1",
            "metadata": {
                "network": "tcp", "type": "HTTP Connect", "sourceIP": "127.0.0.1", "sourcePort": "50000",
                "destinationIP": "2001:db8::1", "destinationPort": "443", "host": "", "sniffHost": "example.com",
                "process": "curl", "processPath": ""
            },
            "upload": 10, "download": 20, "start": "2024-03-01T08:00:00+08:00",
            "chains": ["Tokyo 01", "Proxy"], "rule": "Match", "rulePayload": ""
        }))
        .unwrap();
        assert_eq!(connection.host, "example.com:443");
        assert_eq!(connection.destination, "[2001:db8::1]:443");
        assert_eq!(connection.source, "127.0.0.1:50000");
        assert_eq!(connection.process.as_deref(), Some("curl"));
        assert_eq!(connection.process_path, None);
        assert_eq!(connection.chains, ["Tokyo 01", "Proxy"]);
        assert_eq!(connection.start, 1_709_251_200);
    }

    fn parse_connections_via_value(bytes: &[u8]) -> (Vec<Connection>, u64, u64) {
        let value = parse_json_bytes(bytes);
        (
            value
                .get("connections")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(parse_connection)
                .collect(),
            number(&value, "uploadTotal"),
            number(&value, "downloadTotal"),
        )
    }

    fn assert_same_connections(bytes: &[u8]) {
        let (fast_items, fast_up, fast_down) = parse_connections(bytes);
        let (slow_items, slow_up, slow_down) = parse_connections_via_value(bytes);
        let now = util::now();
        let normalize = |items: Vec<Connection>| -> Vec<Connection> {
            items
                .into_iter()
                .map(|mut item| {
                    if (item.start - now).abs() <= 5 {
                        item.start = 0;
                    }
                    item
                })
                .collect()
        };
        assert_eq!(
            (normalize(fast_items), fast_up, fast_down),
            (normalize(slow_items), slow_up, slow_down),
            "body: {}",
            String::from_utf8_lossy(bytes)
        );
    }

    #[test]
    fn parses_connections_like_the_value_path() {
        let cases: &[&[u8]] = &[
            br#"{"connections":[{"id":"c1","metadata":{"network":"tcp","type":"HTTP Connect","sourceIP":"127.0.0.1","sourcePort":"50000","destinationIP":"2001:db8::1","destinationPort":"443","host":"","sniffHost":"example.com","process":"curl","processPath":"","dnsMode":"normal","uid":1000},"upload":10,"download":20,"start":"2024-03-01T08:00:00+08:00","chains":["Tokyo 01","Proxy"],"rule":"Match","rulePayload":""}],"uploadTotal":123,"downloadTotal":456}"#,
            br#"{"connections":[{"id":"esc\aped","metadata":{"host":"h\u00e9","processPath":"C:\\Program Files\\curl.exe","destinationPort":"443"},"rule":"rule\"quote","chains":["a\nb"]}],"uploadTotal":1}"#,
            br#"{"connections":[{"id":"missing-meta"}]}"#,
            br#"{"connections":[{"id":"missing-meta-rule","rule":"x"}]}"#,
            br#"{"connections":[{"id":"null-meta","metadata":null}]}"#,
            br#"{"connections":[{"id":"array-meta","metadata":["x"]},{"id":"string-meta","metadata":"x"},{"id":"number-meta","metadata":7}]}"#,
            br#"{"connections":[{"id":"odd-meta","metadata":{"host":5,"sniffHost":null,"destinationIP":true,"network":[],"process":{},"processPath":"x"}}]}"#,
            br#"{"connections":[{"id":7,"metadata":{}},{"metadata":{}},{"id":"ok","metadata":{}}]}"#,
            br#"{"connections":[{"id":"dup","id":"last","metadata":{"host":"a","host":"b"}}]}"#,
            br#"{"connections":[{"id":"nums","metadata":{},"upload":1.5,"download":-3,"start":"bad"}]}"#,
            br#"{"connections":[{"id":"big","metadata":{},"upload":18446744073709551616,"download":18446744073709551615}]}"#,
            br#"{"connections":[{"id":"chains","metadata":{},"chains":"x"},{"id":"chains2","metadata":{},"chains":["a",5,null,"b"]}]}"#,
            br#"{"connections":[{"id":"rules","metadata":{},"rule":5,"rulePayload":"x"},{"id":"rules2","metadata":{},"rule":"r","rulePayload":null}]}"#,
            br#"{"connections":"nope","uploadTotal":"5","downloadTotal":1.5}"#,
            br#"{"connections":null}"#,
            br#"[]"#,
            br#"null"#,
            br#""text""#,
            b"not json",
            b"",
            b"{\"connections\":[{\"id\":\"invalid-utf8-\xff\",\"metadata\":{}}]}",
            br#"{"connections":[{"id":"dup-top","metadata":{}}],"connections":[{"id":"second","metadata":{}}]}"#,
            br#"{"connections":[{"id":"top-extra","metadata":{}}],"unknown":{"a":1},"uploadTotal":2}"#,
            br#"{"connections":[{"id":"empty","metadata":{}}],"uploadTotal":null,"downloadTotal":7}"#,
            br#"{"connections":[{"id":"c","metadata":{},"start":"2024-03-01T08:00:00+08:00","upload":18446744073709551615}]}"#,
        ];
        for case in cases {
            assert_same_connections(case);
        }
    }

    #[test]
    fn connections_keep_entries_with_null_metadata() {
        let (items, _, _) =
            parse_connections(br#"{"connections":[{"id":"a","metadata":null},{"id":"b"}]}"#);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "a");
        assert_eq!(items[0].host, ":");
        assert_eq!(items[0].destination, ":");
    }

    #[test]
    fn reads_mihomo_log_lines() {
        let info =
            parse_log(r#"{"type":"info","payload":"[TCP] match Match using Proxy"}"#).unwrap();
        let warn = parse_log(r#"{"type":"warn","payload":"short form"}"#).unwrap();
        assert_eq!(info.level, LogLevel::Info);
        assert_eq!(info.message, "[TCP] match Match using Proxy");
        assert_eq!(warn.level, LogLevel::Warning);
        assert_eq!(warn.message, "short form");
        let entry = LogEntry { at: 0, ..info };
        assert_eq!(
            serde_json::to_value(entry).unwrap(),
            json!({ "type": "info", "payload": "[TCP] match Match using Proxy", "at": 0 })
        );
    }

    #[test]
    fn log_lines_fall_back_for_unusual_json() {
        assert_eq!(parse_log("not json"), None);
        let null = parse_log("null").unwrap();
        assert_eq!((null.level, null.message.as_str()), (LogLevel::Info, ""));
        let odd = parse_log(r#"{"type":5,"payload":"kept"}"#).unwrap();
        assert_eq!((odd.level, odd.message.as_str()), (LogLevel::Info, "kept"));
        let numeric = parse_log(r#"{"type":"error","payload":7}"#).unwrap();
        assert_eq!(
            (numeric.level, numeric.message.as_str()),
            (LogLevel::Error, "")
        );
        let duplicate = parse_log(r#"{"type":"info","type":"error","payload":"x"}"#).unwrap();
        assert_eq!(duplicate.level, LogLevel::Error);
    }

    #[test]
    fn inactive_monitor_stops_streaming() {
        let monitor = Monitor::default();
        assert_eq!(monitor.active_stream(), Some(Stream::Memory));
        monitor.set_log_level(LogLevel::Debug);
        assert_eq!(
            monitor.logs_stream().map(Stream::path).as_deref(),
            Some("/logs?level=debug")
        );
        monitor.set_active(false);
        assert_eq!(monitor.active_stream(), None);
        assert_eq!(monitor.logs_stream(), Some(Stream::Logs(LogLevel::Debug)));
        monitor.set_log_level(LogLevel::Silent);
        assert_eq!(monitor.logs_stream(), None);
        monitor.set_active(true);
        assert_eq!(monitor.active_stream(), Some(Stream::Memory));
    }

    #[test]
    fn traffic_demand_keeps_streaming_while_inactive() {
        let monitor = Monitor::default();
        assert_eq!(monitor.traffic_stream(), Some(Stream::Traffic));
        assert_eq!(Stream::Traffic.path(), "/traffic");
        monitor.set_active(false);
        assert_eq!(monitor.traffic_stream(), None);
        monitor.set_traffic_active(true);
        assert_eq!(monitor.traffic_stream(), Some(Stream::Traffic));
        assert_eq!(monitor.active_stream(), None);
        monitor.set_traffic_active(false);
        assert_eq!(monitor.traffic_stream(), None);
        assert!(!monitor.should_poll_connections());
        monitor.set_only_proxy(true);
        assert!(!monitor.should_poll_connections());
        monitor.set_traffic_active(true);
        assert!(monitor.should_poll_connections());
        monitor.set_suspended(true);
        assert!(!monitor.should_poll_connections());
        assert_eq!(monitor.traffic_stream(), None);
        assert_eq!(monitor.active_stream(), None);
    }

    #[test]
    fn counts_only_proxied_growth() {
        let connection = |id: &str, chain: &str, upload, download| Connection {
            id: id.into(),
            chains: vec![chain.into(), "Proxy".into()],
            upload,
            download,
            ..parse_connection(&json!({"id": id, "metadata": {}})).unwrap()
        };
        let mut proxied = Proxied::default();
        assert_eq!(
            proxied.add(&[
                connection("a", "Tokyo", 100, 1000),
                connection("b", "DIRECT", 7, 70)
            ]),
            None
        );
        proxied.add(&[
            connection("a", "Tokyo", 150, 1600),
            connection("b", "DIRECT", 9, 90),
            connection("c", "Osaka", 5, 50),
        ]);
        assert_eq!((proxied.upload, proxied.download), (155, 1650));
        proxied.add(&[connection("c", "Osaka", 5, 50)]);
        assert_eq!((proxied.upload, proxied.download), (155, 1650));
        assert_eq!(proxied.seen.len(), 1);
    }

    #[test]
    fn traffic_overview_reports_counts_and_totals() {
        let monitor = Monitor::default();
        let sample = Traffic { up: 12, down: 34 };
        monitor.record(sample);
        monitor.memory.store(42, Ordering::Relaxed);
        *lock(&monitor.connections) = Connections {
            upload_total: 123,
            download_total: 456,
            items: vec![Connection {
                network: "tcp".into(),
                ..Connection::default()
            }],
        };
        {
            let mut requests = lock(&monitor.requests);
            for index in 0..KEPT {
                requests.record(&Connection {
                    id: format!("c{index}"),
                    ..Connection::default()
                });
            }
        }

        assert_eq!(
            monitor.traffic_overview(),
            TrafficOverview {
                history: vec![sample],
                memory: 42,
                upload_total: 123,
                download_total: 456,
                active_count: 1,
                tcp_count: 1,
                udp_count: 0,
                request_count: KEPT as u32,
            }
        );
    }

    #[test]
    fn telemetry_snapshot_is_small_and_current() {
        let monitor = Monitor::default();
        monitor.record(Traffic { up: 12, down: 34 });
        monitor.memory.store(42, Ordering::Relaxed);
        *lock(&monitor.connections) = Connections {
            upload_total: 123,
            download_total: 456,
            items: vec![
                Connection {
                    network: "tcp".into(),
                    ..Connection::default()
                },
                Connection {
                    network: "udp".into(),
                    ..Connection::default()
                },
                Connection {
                    network: "udp".into(),
                    ..Connection::default()
                },
            ],
        };
        lock(&monitor.requests).record(&Connection::default());
        lock(&monitor.logs).push_back(LogEntry {
            level: LogLevel::Info,
            message: "not in snapshot".into(),
            at: 0,
        });
        monitor.set_active(false);
        monitor.set_suspended(true);

        let snapshot = monitor.telemetry_snapshot();
        assert!(snapshot.at > 0);
        assert!(!snapshot.active);
        assert!(snapshot.suspended);
        assert_eq!(snapshot.memory, 42);
        assert_eq!(snapshot.traffic, Traffic { up: 12, down: 34 });
        assert_eq!((snapshot.upload_total, snapshot.download_total), (123, 456));
        assert_eq!(snapshot.active_count, 3);
        assert_eq!((snapshot.tcp_count, snapshot.udp_count), (1, 2));
        assert_eq!(snapshot.request_count, 1);
        assert_eq!(snapshot.log_count, 1);
        assert_eq!(snapshot.log_cap, KEPT as u32);

        let value = serde_json::to_value(&snapshot).unwrap();
        assert!(value.get("logs").is_none());
        assert!(value.get("history").is_none());
        assert!(!monitor.should_poll_connections());
    }

    #[test]
    fn telemetry_window_clears_when_totals_fall() {
        let monitor = Monitor::default();
        monitor.record(Traffic { up: 1, down: 2 });
        monitor.replace_connections(100, 200, Vec::new());
        assert_eq!(monitor.traffic_history().len(), 1);

        monitor.replace_connections(101, 201, Vec::new());
        assert_eq!(monitor.traffic_history().len(), 1);

        monitor.replace_connections(100, 201, Vec::new());
        assert!(monitor.traffic_history().is_empty());
        monitor.record(Traffic { up: 3, down: 4 });
        monitor.replace_connections(100, 200, Vec::new());
        assert!(monitor.traffic_history().is_empty());
    }

    #[test]
    fn keeps_the_newest_entries() {
        let mut queue = VecDeque::new();
        for n in 0..KEPT + 3 {
            push_capped(&mut queue, n);
        }
        assert_eq!(queue.len(), KEPT);
        assert_eq!(queue.front(), Some(&3));
    }

    #[test]
    fn keeps_request_history_indexed() {
        let connection = |id: &str, upload: u64| Connection {
            id: id.to_owned(),
            upload,
            ..Connection::default()
        };
        let mut requests = Requests::default();
        for index in 0..KEPT + 3 {
            requests.record(&connection(&format!("c{index}"), index as u64));
        }
        let entries = requests.snapshot();
        assert_eq!(entries.len(), KEPT);
        assert_eq!(entries.first().unwrap().id, "c3");
        assert_eq!(entries.last().unwrap().id, format!("c{}", KEPT + 2));
        requests.record(&connection("c10", 9999));
        let entries = requests.snapshot();
        assert_eq!(entries.len(), KEPT);
        assert_eq!(entries[7].id, "c10");
        assert_eq!(entries[7].upload, 9999);
        requests.record(&connection("c503", 503));
        let entries = requests.snapshot();
        assert_eq!(entries.first().unwrap().id, "c4");
        assert_eq!(entries.last().unwrap().id, "c503");
        requests.record(&connection("c3", 3));
        assert_eq!(requests.snapshot().last().unwrap().id, "c3");
        requests.clear();
        assert_eq!(requests.len(), 0);
        requests.record(&connection("fresh", 1));
        assert_eq!(requests.snapshot()[0].id, "fresh");
    }
}
