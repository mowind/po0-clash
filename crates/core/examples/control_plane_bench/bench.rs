use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::controller::{self, Controller, Endpoint};
use crate::{config, lock, model, monitor, options, resources, util};

mod monitor_probe {
    include!("../../src/engine/monitor.rs");

    pub(super) fn parse_log_line(line: &str) -> Option<crate::model::LogEntry> {
        parse_log(line)
    }
}

struct Counting;
static ALLOC_CALLS: AtomicU64 = AtomicU64::new(0);
static ALLOC_BYTES: AtomicU64 = AtomicU64::new(0);
static DEALLOC_CALLS: AtomicU64 = AtomicU64::new(0);
static REALLOC_CALLS: AtomicU64 = AtomicU64::new(0);
thread_local! {
    static TRACK: Cell<bool> = const { Cell::new(false) };
}

fn tracking() -> bool {
    TRACK.try_with(Cell::get).unwrap_or(false)
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if tracking() {
            ALLOC_CALLS.fetch_add(1, Ordering::Relaxed);
            ALLOC_BYTES.fetch_add(layout.size() as u64, Ordering::Relaxed);
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if tracking() {
            DEALLOC_CALLS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if tracking() {
            ALLOC_CALLS.fetch_add(1, Ordering::Relaxed);
            ALLOC_BYTES.fetch_add(layout.size() as u64, Ordering::Relaxed);
        }
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if tracking() {
            REALLOC_CALLS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

struct TrackGuard;

impl TrackGuard {
    fn enter() -> Self {
        TRACK.with(|cell| cell.set(true));
        Self
    }
}

impl Drop for TrackGuard {
    fn drop(&mut self) {
        TRACK.with(|cell| cell.set(false));
    }
}

#[derive(Clone, Copy, Default)]
struct Stats {
    wall_ns: u64,
    cpu_ns: u64,
    alloc_calls: u64,
    alloc_bytes: u64,
    dealloc_calls: u64,
    realloc_calls: u64,
}

fn reset_alloc() {
    ALLOC_CALLS.store(0, Ordering::Relaxed);
    ALLOC_BYTES.store(0, Ordering::Relaxed);
    DEALLOC_CALLS.store(0, Ordering::Relaxed);
    REALLOC_CALLS.store(0, Ordering::Relaxed);
}

fn thread_cpu_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    (ts.tv_sec as u64) * 1_000_000_000 + (ts.tv_nsec as u64)
}

fn process_cpu_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut ts) };
    (ts.tv_sec as u64) * 1_000_000_000 + (ts.tv_nsec as u64)
}

fn measure<R>(f: impl FnOnce() -> R) -> (R, Stats) {
    reset_alloc();
    let guard = TrackGuard::enter();
    let cpu0 = thread_cpu_ns();
    let t0 = Instant::now();
    let result = f();
    let wall_ns = t0.elapsed().as_nanos() as u64;
    let cpu_ns = thread_cpu_ns().saturating_sub(cpu0);
    drop(guard);
    let stats = Stats {
        wall_ns,
        cpu_ns,
        alloc_calls: ALLOC_CALLS.load(Ordering::Relaxed),
        alloc_bytes: ALLOC_BYTES.load(Ordering::Relaxed),
        dealloc_calls: DEALLOC_CALLS.load(Ordering::Relaxed),
        realloc_calls: REALLOC_CALLS.load(Ordering::Relaxed),
    };
    (result, stats)
}

fn proc_status_kb(key: &str) -> u64 {
    let text = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(key) {
            return rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
        }
    }
    0
}

fn rss_kb() -> u64 {
    proc_status_kb("VmRSS:")
}

fn hwm_kb() -> u64 {
    proc_status_kb("VmHWM:")
}

fn threads_now() -> u64 {
    proc_status_kb("Threads:")
}

fn loadavg() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

#[derive(Default)]
struct Args(BTreeMap<String, String>);

impl Args {
    fn parse() -> Self {
        let mut map = BTreeMap::new();
        let mut it = std::env::args().skip(1);
        while let Some(arg) = it.next() {
            let Some(rest) = arg.strip_prefix("--") else {
                continue;
            };
            let (key, value) = match rest.split_once('=') {
                Some((k, v)) => (k.to_owned(), v.to_owned()),
                None => (rest.to_owned(), it.next().unwrap_or_default()),
            };
            map.insert(key, value);
        }
        Self(map)
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    fn number(&self, key: &str, default: usize) -> usize {
        self.get(key)
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    }
}

fn percentile(sorted: &[u64], pct: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = ((pct / 100.0) * (sorted.len() as f64 - 1.0)).round() as usize;
    sorted[rank.min(sorted.len() - 1)]
}

fn summarize(values: &[u64]) -> Value {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let sum: u64 = sorted.iter().sum();
    let mean = if sorted.is_empty() {
        0
    } else {
        sum / sorted.len() as u64
    };
    json!({
        "n": sorted.len(),
        "min_ns": sorted.first().copied().unwrap_or(0),
        "p50_ns": percentile(&sorted, 50.0),
        "p95_ns": percentile(&sorted, 95.0),
        "max_ns": sorted.last().copied().unwrap_or(0),
        "mean_ns": mean,
        "sum_ns": sum,
    })
}

fn stats_json(stats: &[Stats]) -> Value {
    let wall: Vec<u64> = stats.iter().map(|s| s.wall_ns).collect();
    let cpu: Vec<u64> = stats.iter().map(|s| s.cpu_ns).collect();
    let calls: Vec<u64> = stats.iter().map(|s| s.alloc_calls).collect();
    let bytes: Vec<u64> = stats.iter().map(|s| s.alloc_bytes).collect();
    json!({
        "wall": summarize(&wall),
        "cpu": summarize(&cpu),
        "alloc_calls": summarize(&calls),
        "alloc_bytes": summarize(&bytes),
        "raw_wall_ns": wall,
        "raw_cpu_ns": cpu,
        "raw_alloc_calls": calls,
        "raw_alloc_bytes": bytes,
    })
}

fn raw_reps(stats: &[Stats]) -> Value {
    json!({
        "wall_ns": stats.iter().map(|s| s.wall_ns).collect::<Vec<_>>(),
        "cpu_ns": stats.iter().map(|s| s.cpu_ns).collect::<Vec<_>>(),
        "alloc_calls": stats.iter().map(|s| s.alloc_calls).collect::<Vec<_>>(),
        "alloc_bytes": stats.iter().map(|s| s.alloc_bytes).collect::<Vec<_>>(),
    })
}

fn mean_u64(values: &[u64]) -> u64 {
    if values.is_empty() {
        0
    } else {
        values.iter().sum::<u64>() / values.len() as u64
    }
}

fn find_head_end(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|w| w == b"\r\n\r\n")
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(value) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(value);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn http_response(status: u16, reason: &str, content_type: &str, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 128);
    out.extend_from_slice(format!("HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
    out.extend_from_slice(body);
    out
}

fn json_response(value: &Value) -> Vec<u8> {
    http_response(
        200,
        "OK",
        "application/json",
        &serde_json::to_vec(value).unwrap_or_default(),
    )
}

fn no_content() -> Vec<u8> {
    b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
}

fn not_found() -> Vec<u8> {
    json_response(&json!({"message": "not found"}))
}

fn socket_path(run_dir: &Path) -> PathBuf {
    let local = run_dir.join("ctl.sock");
    if local.as_os_str().len() < 100 {
        local
    } else {
        PathBuf::from(format!("/tmp/po0clash-{}.sock", unsafe { libc::getuid() }))
    }
}

fn node_name(index: usize) -> String {
    format!("Node {index:04}")
}

fn build_profile_yaml(nodes: usize) -> String {
    let mut out = String::with_capacity(nodes * 96 + 256);
    out.push_str("mixed-port: 7890\nproxies:\n");
    for i in 0..nodes {
        out.push_str(&format!(
            "  - {{name: 'Node {i:04}', type: ss, server: 203.0.113.10, port: 8388, cipher: aes-128-gcm, password: bench}}\n"
        ));
    }
    out.push_str("proxy-groups:\n  - name: PROXY\n    type: select\n    proxies:\n");
    for i in 0..nodes {
        out.push_str(&format!("      - 'Node {i:04}'\n"));
    }
    out.push_str("rules:\n  - MATCH,PROXY\n");
    out
}

fn build_proxies_response(nodes: usize, style: &str, delay: u64) -> Value {
    let names: Vec<String> = (0..nodes).map(node_name).collect();
    let mut node_values = Vec::with_capacity(nodes);
    for name in &names {
        node_values.push(json!({
            "name": name,
            "type": "Shadowsocks",
            "server": "203.0.113.10",
            "port": 8388,
            "cipher": "aes-128-gcm",
            "udp": true,
            "alive": true,
            "history": [{"delay": delay, "time": "2024-03-01T08:00:00Z"}],
        }));
    }
    let mut proxies = serde_json::Map::new();
    proxies.insert(
        "DIRECT".into(),
        json!({"name": "DIRECT", "type": "Direct", "history": []}),
    );
    proxies.insert(
        "REJECT".into(),
        json!({"name": "REJECT", "type": "Reject", "history": []}),
    );
    proxies.insert(
        "GLOBAL".into(),
        json!({
            "name": "GLOBAL", "type": "Selector", "now": "PROXY",
            "all": ["PROXY", "DIRECT", "REJECT"], "history": []
        }),
    );
    proxies.insert(
        "PROXY".into(),
        json!({
            "name": "PROXY", "type": "Selector", "now": names.first().cloned().unwrap_or_default(),
            "all": names, "history": []
        }),
    );
    if style == "inline" {
        for node in node_values {
            if let Some(name) = node.get("name").and_then(Value::as_str) {
                proxies.insert(name.to_owned(), node);
            }
        }
    }
    proxies.insert(
        "Inline Node".into(),
        json!({
            "name": "Inline Node", "type": "Shadowsocks", "server": "203.0.113.20", "port": 8388,
            "cipher": "aes-128-gcm", "udp": true, "alive": true,
            "history": [{"delay": delay, "time": "2024-03-01T08:00:00Z"}]
        }),
    );
    json!({"proxies": proxies})
}

fn build_providers_response(nodes: usize, style: &str, delay: u64) -> Value {
    let proxies: Vec<Value> = (0..nodes)
        .map(|i| {
            json!({
                "name": node_name(i),
                "type": "Shadowsocks",
                "server": "203.0.113.10",
                "port": 8388,
                "cipher": "aes-128-gcm",
                "udp": true,
                "alive": true,
                "history": [{"delay": delay, "time": "2024-03-01T08:00:00Z"}],
            })
        })
        .collect();
    if style == "inline" {
        json!({"providers": {"default": {
            "name": "default", "vehicleType": "Compatible", "type": "Proxy", "behavior": "Classical",
            "proxies": proxies, "updatedAt": "2024-03-01T00:00:00Z"
        }}})
    } else {
        json!({"providers": {"bench": {
            "name": "bench", "vehicleType": "HTTP", "type": "Proxy", "behavior": "Classical",
            "proxies": proxies, "updatedAt": "2024-03-01T00:00:00Z"
        }}})
    }
}

fn build_rules_providers_response() -> Value {
    json!({"providers": {"bench-rules": {
        "name": "bench-rules", "vehicleType": "HTTP", "type": "Rule", "behavior": "Domain",
        "ruleCount": 2000, "updatedAt": "2024-03-01T00:00:00Z"
    }}})
}

fn build_groups_response(nodes: usize) -> Value {
    let names: Vec<String> = (0..nodes).map(node_name).collect();
    let now = names.first().cloned().unwrap_or_default();
    json!({"proxies": [
        {"name": "GLOBAL", "type": "Selector", "now": "PROXY",
         "all": ["PROXY", "DIRECT", "REJECT"], "history": []},
        {"name": "PROXY", "type": "Selector", "now": now, "all": names, "history": []}
    ]})
}

fn build_group_delay_response(nodes: usize, delay: u64) -> Value {
    let mut map = serde_json::Map::new();
    for i in 0..nodes {
        map.insert(node_name(i), Value::from(delay));
    }
    Value::Object(map)
}

fn build_connections_response(count: usize, prefix: &str) -> Value {
    let mut items = Vec::with_capacity(count);
    for i in 0..count {
        items.push(json!({
            "id": format!("{prefix}-{i:05}"),
            "metadata": {
                "network": if i % 2 == 0 { "tcp" } else { "udp" },
                "type": if i % 3 == 0 { "Tun" } else { "HTTP Connect" },
                "host": format!("host-{i}.example.com"),
                "sniffHost": "",
                "destinationIP": format!("198.51.100.{}", i % 254 + 1),
                "destinationPort": "443",
                "sourceIP": "127.0.0.1",
                "sourcePort": format!("{}", 40000 + i % 20000),
                "process": if i % 4 == 0 { "curl" } else { "" },
                "processPath": if i % 4 == 0 { "/usr/bin/curl" } else { "" }
            },
            "rule": "Match",
            "rulePayload": "",
            "chains": ["Node 0000", "PROXY"],
            "upload": 1024 + i as u64,
            "download": 4096 + i as u64,
            "start": "2024-03-01T08:00:00Z"
        }));
    }
    json!({"uploadTotal": 123456789, "downloadTotal": 987654321, "connections": items})
}

fn text<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name).and_then(Value::as_str)
}

fn push_capped<T>(queue: &mut VecDeque<T>, item: T) {
    if queue.len() == 500 {
        queue.pop_front();
    }
    queue.push_back(item);
}

fn monitor_log_line(line: &str, logs: &mut VecDeque<model::LogEntry>) {
    if let Ok(value) = serde_json::from_str::<Value>(line) {
        let entry = model::LogEntry {
            level: text(&value, "type")
                .and_then(options::LogLevel::parse)
                .unwrap_or(options::LogLevel::Info),
            message: text(&value, "payload").unwrap_or_default().to_owned(),
            at: util::now(),
        };
        push_capped(logs, entry);
    }
}

fn production_log_line(line: &str, logs: &mut VecDeque<model::LogEntry>) {
    if let Some(entry) = monitor_probe::parse_log_line(line) {
        push_capped(logs, entry);
    }
}

fn timing_stats(wall_ns: u64, cpu_ns: u64) -> Stats {
    Stats {
        wall_ns,
        cpu_ns,
        alloc_calls: 0,
        alloc_bytes: 0,
        dealloc_calls: 0,
        realloc_calls: 0,
    }
}

fn timing_json(stats: &[Stats]) -> Value {
    let wall: Vec<u64> = stats.iter().map(|s| s.wall_ns).collect();
    let cpu: Vec<u64> = stats.iter().map(|s| s.cpu_ns).collect();
    json!({
        "wall": summarize(&wall),
        "cpu": summarize(&cpu),
        "raw_wall_ns": wall,
        "raw_cpu_ns": cpu,
    })
}

fn build_log_lines(count: usize) -> Vec<String> {
    let levels = ["debug", "info", "warning", "error"];
    (0..count)
        .map(|i| {
            let payload = format!(
                "[TCP] 127.0.0.1:{} --> host-{}.example.com:443 match Match using PROXY",
                40000 + i % 20000,
                i
            );
            json!({"type": levels[i % levels.len()], "payload": payload, "time": "2024-03-01T08:00:00.000Z"}).to_string()
        })
        .collect()
}

fn chunked_log_response(lines: &[String], chunk_bytes: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(lines.len() * 120 + 128);
    out.extend_from_slice(
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n",
    );
    let mut chunk = Vec::new();
    let flush = |chunk: &mut Vec<u8>, out: &mut Vec<u8>| {
        if chunk.is_empty() {
            return;
        }
        out.extend_from_slice(format!("{:x}\r\n", chunk.len()).as_bytes());
        out.extend_from_slice(chunk);
        out.extend_from_slice(b"\r\n");
        chunk.clear();
    };
    for line in lines {
        if chunk_bytes == 0 {
            let mut single = line.as_bytes().to_vec();
            single.push(b'\n');
            flush(&mut single, &mut out);
        } else {
            chunk.extend_from_slice(line.as_bytes());
            chunk.push(b'\n');
            if chunk.len() >= chunk_bytes {
                flush(&mut chunk, &mut out);
            }
        }
    }
    flush(&mut chunk, &mut out);
    out.extend_from_slice(b"0\r\n\r\n");
    out
}

fn connection_estimate_bytes(connection: &model::Connection) -> u64 {
    let base = std::mem::size_of::<model::Connection>() as u64;
    let strings: u64 = [
        connection.id.len(),
        connection.network.len(),
        connection.inbound.len(),
        connection.host.len(),
        connection.destination.len(),
        connection.source.len(),
        connection.process.as_ref().map_or(0, String::len),
        connection.process_path.as_ref().map_or(0, String::len),
        connection.rule.len(),
        connection.rule_payload.len(),
    ]
    .iter()
    .sum::<usize>() as u64;
    let chains: u64 = connection.chains.iter().map(|c| c.len() as u64).sum();
    base + strings + chains
}

#[derive(Clone)]
struct Request {
    method: String,
    target: String,
    body: Vec<u8>,
}

#[derive(Clone, Copy)]
enum CloseEvent {
    Clean(Instant),
    Invalid,
}

struct CloseSignal {
    event: Mutex<Option<CloseEvent>>,
    cv: Condvar,
}

impl CloseSignal {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            event: Mutex::new(None),
            cv: Condvar::new(),
        })
    }

    fn mark(&self) {
        *lock(&self.event) = Some(CloseEvent::Clean(Instant::now()));
        self.cv.notify_all();
    }

    fn mark_invalid(&self) {
        *lock(&self.event) = Some(CloseEvent::Invalid);
        self.cv.notify_all();
    }

    fn wait(&self, timeout: Duration) -> Option<CloseEvent> {
        let guard = lock(&self.event);
        let (guard, _) = self
            .cv
            .wait_timeout_while(guard, timeout, |slot| slot.is_none())
            .unwrap_or_else(|error| error.into_inner());
        *guard
    }
}

enum Reply {
    Full(Arc<Vec<u8>>),
    FullTracked(Arc<Vec<u8>>, Arc<CloseSignal>),
    Hold(Arc<Vec<u8>>),
}

fn full(bytes: Vec<u8>) -> Reply {
    Reply::Full(Arc::new(bytes))
}

fn full_tracked(bytes: Arc<Vec<u8>>, signal: Arc<CloseSignal>) -> Reply {
    Reply::FullTracked(bytes, signal)
}

fn hold(bytes: Vec<u8>) -> Reply {
    Reply::Hold(Arc::new(bytes))
}

fn read_request(stream: &mut UnixStream) -> Option<Request> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(pos) = find_head_end(&buffer) {
            break pos;
        }
        match stream.read(&mut chunk) {
            Ok(0) => return None,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            Err(_) => return None,
        }
    };
    let head = String::from_utf8_lossy(&buffer[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut parts = lines.next().unwrap_or("").split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let target = parts.next().unwrap_or("").to_owned();
    let mut length = 0usize;
    for line in lines {
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = buffer[head_end + 4..].to_vec();
    while body.len() < length {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => body.extend_from_slice(&chunk[..n]),
            Err(_) => break,
        }
    }
    body.truncate(length);
    Some(Request {
        method,
        target,
        body,
    })
}

fn wait_for_peer_close(stream: &mut UnixStream, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
    let mut sink = [0u8; 512];
    loop {
        if Instant::now() >= deadline {
            return false;
        }
        match stream.read(&mut sink) {
            Ok(0) => return true,
            Ok(_) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::Interrupted
                        | std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return false,
        }
    }
}

fn serve_connection(
    mut stream: UnixStream,
    handler: &(dyn Fn(&Request) -> Reply + Send + Sync),
    stop: &AtomicBool,
) {
    let Some(request) = read_request(&mut stream) else {
        return;
    };
    match handler(&request) {
        Reply::Full(bytes) => {
            if stream.write_all(&bytes).is_err() {
                return;
            }
            let _ = stream.flush();
            let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
            let mut sink = [0u8; 512];
            while stream.read(&mut sink).map(|n| n > 0).unwrap_or(false) {}
            let _ = stream.shutdown(Shutdown::Both);
        }
        Reply::FullTracked(bytes, signal) => {
            if stream.write_all(&bytes).is_err() {
                signal.mark_invalid();
                return;
            }
            if stream.flush().is_err() {
                signal.mark_invalid();
                return;
            }
            if wait_for_peer_close(&mut stream, Duration::from_secs(10)) {
                signal.mark();
            } else {
                signal.mark_invalid();
            }
            let _ = stream.shutdown(Shutdown::Both);
        }
        Reply::Hold(head) => {
            if stream.write_all(&head).is_err() {
                return;
            }
            let _ = stream.flush();
            while !stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(5));
            }
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

struct Server {
    socket: PathBuf,
    dir: PathBuf,
    stop: Arc<AtomicBool>,
    accept: Option<thread::JoinHandle<()>>,
    clients: Arc<Mutex<Vec<thread::JoinHandle<()>>>>,
}

impl Server {
    fn start(handler: impl Fn(&Request) -> Reply + Send + Sync + 'static) -> Self {
        let dir = std::env::temp_dir().join(format!("po0-bench-srv-{}", util::random_id()));
        std::fs::create_dir_all(&dir).expect("server dir");
        let socket = dir.join("ctl.sock");
        let listener = UnixListener::bind(&socket).expect("bind unix socket");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_accept = stop.clone();
        let clients: Arc<Mutex<Vec<thread::JoinHandle<()>>>> = Arc::new(Mutex::new(Vec::new()));
        let clients_accept = clients.clone();
        let handler = Arc::new(handler);
        let accept = thread::spawn(move || {
            while !stop_accept.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if stop_accept.load(Ordering::Relaxed) {
                            break;
                        }
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                        let handler = handler.clone();
                        let stop = stop_accept.clone();
                        let handle =
                            thread::spawn(move || serve_connection(stream, &*handler, &stop));
                        let mut clients = clients_accept.lock().unwrap();
                        clients.retain(|h| !h.is_finished());
                        clients.push(handle);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        });
        Self {
            socket,
            dir,
            stop,
            accept: Some(accept),
            clients,
        }
    }

    fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = UnixStream::connect(&self.socket);
        if let Some(accept) = self.accept.take() {
            let _ = accept.join();
        }
        let handles: Vec<_> = self.clients.lock().unwrap().drain(..).collect();
        for handle in handles {
            let _ = handle.join();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[derive(Default)]
struct KeyStat {
    count: u64,
    resp_bytes: u64,
    req_body_bytes: u64,
}

#[derive(Default)]
struct MockStats {
    total: u64,
    keys: BTreeMap<String, KeyStat>,
    in_flight: u64,
    max_in_flight: u64,
}

struct MockState {
    nodes: usize,
    style: String,
    delay: u64,
    healthcheck_delay_ms: u64,
    proxies_resp: Arc<Vec<u8>>,
    providers_resp: Arc<Vec<u8>>,
    groups_resp: Arc<Vec<u8>>,
    rules_resp: Arc<Vec<u8>>,
    group_delay_resp: Arc<Vec<u8>>,
    connections_resp: Arc<Vec<u8>>,
    version_resp: Arc<Vec<u8>>,
    node_resp: Arc<Vec<u8>>,
    stats: Mutex<MockStats>,
}

fn mock_stats_key(method: &str, path: &str) -> String {
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let suffix = match segments.as_slice() {
        ["version"] => "version".to_owned(),
        ["configs"] => "configs".to_owned(),
        ["connections"] => "connections".to_owned(),
        ["proxies"] => "proxies".to_owned(),
        ["proxies", _] => "proxies/:name".to_owned(),
        ["proxies", _, "delay"] => "proxies/:name/delay".to_owned(),
        ["providers", "proxies"] => "providers/proxies".to_owned(),
        ["providers", "proxies", _, _, "healthcheck"] => {
            "providers/proxies/:provider/:node/healthcheck".to_owned()
        }
        ["providers", "proxies", _] => "providers/proxies/:provider".to_owned(),
        ["providers", "rules"] => "providers/rules".to_owned(),
        ["providers", "rules", _] => "providers/rules/:provider".to_owned(),
        ["group", _, "delay"] => "group/:group/delay".to_owned(),
        ["group"] => "group".to_owned(),
        ["group", _] => "group/:name".to_owned(),
        ["traffic"] => "traffic".to_owned(),
        ["memory"] => "memory".to_owned(),
        ["logs"] => "logs".to_owned(),
        _ => format!("other/{}", segments.join("/")),
    };
    format!("{method} /{suffix}")
}

fn healthcheck_gate(state: &MockState) {
    let mut stats = state.stats.lock().unwrap();
    stats.in_flight += 1;
    stats.max_in_flight = stats.max_in_flight.max(stats.in_flight);
    drop(stats);
    if state.healthcheck_delay_ms > 0 {
        thread::sleep(Duration::from_millis(state.healthcheck_delay_ms));
    }
    let mut stats = state.stats.lock().unwrap();
    stats.in_flight -= 1;
}

fn mock_reply(state: &MockState, request: &Request) -> Reply {
    let path = request.target.split('?').next().unwrap_or(&request.target);
    let method = request.method.as_str();
    if method == "GET" && path == "/__bench/stats" {
        let stats = state.stats.lock().unwrap();
        let keys: serde_json::Map<String, Value> = stats
            .keys
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    json!({"count": v.count, "resp_bytes": v.resp_bytes, "req_body_bytes": v.req_body_bytes}),
                )
            })
            .collect();
        return full(json_response(&json!({
            "total_requests": stats.total,
            "in_flight": stats.in_flight,
            "max_in_flight": stats.max_in_flight,
            "keys": keys,
        })));
    }
    if method == "GET" && path == "/__bench/reset" {
        let mut stats = state.stats.lock().unwrap();
        *stats = MockStats::default();
        return full(json_response(&json!({"ok": true})));
    }
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let response = match (method, segments.as_slice()) {
        ("GET", ["version"]) => Reply::Full(state.version_resp.clone()),
        ("PUT" | "PATCH", ["configs"]) => full(no_content()),
        ("GET", ["proxies"]) => Reply::Full(state.proxies_resp.clone()),
        ("GET", ["proxies", name]) => {
            let name = percent_decode(name);
            let known = matches!(name.as_str(), "GLOBAL" | "PROXY" | "DIRECT" | "REJECT" | "Inline Node")
                || (state.style == "inline" && name.starts_with("Node "));
            if known { Reply::Full(state.node_resp.clone()) } else { full(not_found()) }
        }
        ("GET", ["proxies", _, "delay"]) => {
            healthcheck_gate(state);
            full(json_response(&json!({"delay": state.delay})))
        }
        ("PUT" | "DELETE", ["proxies", _]) => full(no_content()),
        ("DELETE", ["connections"]) => full(no_content()),
        ("GET", ["connections"]) => Reply::Full(state.connections_resp.clone()),
        ("GET", ["providers", "proxies"]) => Reply::Full(state.providers_resp.clone()),
        ("GET", ["providers", "proxies", _, _, "healthcheck"]) => {
            healthcheck_gate(state);
            full(json_response(&json!({"delay": state.delay})))
        }
        ("PUT", ["providers", "proxies", _]) => full(no_content()),
        ("GET", ["providers", "rules"]) => Reply::Full(state.rules_resp.clone()),
        ("PUT", ["providers", "rules", _]) => full(no_content()),
        ("GET", ["group", _, "delay"]) => Reply::Full(state.group_delay_resp.clone()),
        ("GET", ["group"]) => Reply::Full(state.groups_resp.clone()),
        ("GET", ["traffic" | "memory" | "logs"]) => hold(
            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec(),
        ),
        _ => full(not_found()),
    };
    let (bytes, response_len) = match &response {
        Reply::Full(bytes) | Reply::FullTracked(bytes, _) => (bytes, bytes.len() as u64),
        Reply::Hold(head) => (head, head.len() as u64),
    };
    let _ = bytes;
    {
        let mut stats = state.stats.lock().unwrap();
        stats.total += 1;
        let key = mock_stats_key(method, path);
        let entry = stats.keys.entry(key).or_default();
        entry.count += 1;
        entry.resp_bytes += response_len;
        entry.req_body_bytes += request.body.len() as u64;
    }
    response
}

fn serve_mock(mut stream: UnixStream, state: &MockState) {
    let Some(request) = read_request(&mut stream) else {
        return;
    };
    match mock_reply(state, &request) {
        Reply::Full(bytes) | Reply::FullTracked(bytes, _) => {
            let _ = stream.write_all(&bytes);
            let _ = stream.flush();
            let _ = stream.shutdown(Shutdown::Write);
            let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
            let mut sink = [0u8; 256];
            while stream.read(&mut sink).map(|n| n > 0).unwrap_or(false) {}
            let _ = stream.shutdown(Shutdown::Both);
        }
        Reply::Hold(head) => {
            let _ = stream.write_all(&head);
            let _ = stream.flush();
            let _ = wait_for_peer_close(&mut stream, Duration::from_secs(10));
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

fn run_mock(raw: &[String]) -> ! {
    let mut home = PathBuf::new();
    let mut config = PathBuf::new();
    let mut it = raw.iter().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-d" => home = it.next().map(PathBuf::from).unwrap_or_default(),
            "-f" => config = it.next().map(PathBuf::from).unwrap_or_default(),
            _ => {}
        }
    }
    let base = home.parent().unwrap_or(Path::new("."));
    let scenario: Value = std::fs::read_to_string(base.join("bench-scenario.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    let nodes = scenario.get("nodes").and_then(Value::as_u64).unwrap_or(100) as usize;
    let style = scenario
        .get("style")
        .and_then(Value::as_str)
        .unwrap_or("provider")
        .to_owned();
    let connections = scenario
        .get("connections")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let delay = scenario.get("delay").and_then(Value::as_u64).unwrap_or(42);
    let healthcheck_delay_ms = scenario
        .get("healthcheck_delay_ms")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let config_text = std::fs::read_to_string(&config).unwrap_or_default();
    let config_yaml: serde_yaml::Value =
        serde_yaml::from_str(&config_text).unwrap_or(serde_yaml::Value::Null);
    let socket = config_yaml
        .get("external-controller-unix")
        .and_then(serde_yaml::Value::as_str)
        .map(PathBuf::from)
        .unwrap_or_else(|| base.join("ctl.sock"));
    if socket.exists() {
        let _ = std::fs::remove_file(&socket);
    }
    let listener = match UnixListener::bind(&socket) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("mock bind failed: {error}");
            std::process::exit(2);
        }
    };
    let state = Arc::new(MockState {
        nodes,
        style: style.clone(),
        delay,
        healthcheck_delay_ms,
        proxies_resp: Arc::new(json_response(&build_proxies_response(nodes, &style, delay))),
        providers_resp: Arc::new(json_response(&build_providers_response(
            nodes, &style, delay,
        ))),
        groups_resp: Arc::new(json_response(&build_groups_response(nodes))),
        rules_resp: Arc::new(json_response(&build_rules_providers_response())),
        group_delay_resp: Arc::new(json_response(&build_group_delay_response(nodes, delay))),
        connections_resp: Arc::new(json_response(&build_connections_response(connections, "a"))),
        version_resp: Arc::new(json_response(&json!({"version": "bench-mock"}))),
        node_resp: Arc::new(json_response(&json!({
            "name": "Node 0000", "type": "Shadowsocks", "server": "203.0.113.10",
            "port": 8388, "cipher": "aes-128-gcm", "udp": true, "alive": true,
            "history": [{"delay": delay, "time": "2024-03-01T08:00:00Z"}]
        }))),
        stats: Mutex::new(MockStats::default()),
    });
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                let state = state.clone();
                thread::spawn(move || serve_mock(stream, &state));
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => thread::sleep(Duration::from_millis(5)),
        }
    }
}

fn stat_get(stats: &Value, key: &str, field: &str) -> u64 {
    stats
        .get("keys")
        .and_then(|keys| keys.get(key))
        .and_then(|entry| entry.get(field))
        .and_then(Value::as_u64)
        .unwrap_or(0)
}

fn stats_delta(after: &Value, before: &Value, key: &str, field: &str) -> u64 {
    stat_get(after, key, field).saturating_sub(stat_get(before, key, field))
}

fn total_delta(after: &Value, before: &Value) -> u64 {
    let get = |v: &Value| v.get("total_requests").and_then(Value::as_u64).unwrap_or(0);
    get(after).saturating_sub(get(before))
}

fn log_stats_entry(
    lines: usize,
    mode: &str,
    chunk_bytes: usize,
    payload_bytes: u64,
    processed: &[usize],
    retained: &[usize],
    stats: &[Stats],
) -> Value {
    let wall = stats.iter().map(|s| s.wall_ns).collect::<Vec<_>>();
    let cpu = stats.iter().map(|s| s.cpu_ns).collect::<Vec<_>>();
    let calls = stats.iter().map(|s| s.alloc_calls).collect::<Vec<_>>();
    let bytes = stats.iter().map(|s| s.alloc_bytes).collect::<Vec<_>>();
    json!({
        "lines": lines,
        "chunk_mode": mode,
        "chunk_bytes": chunk_bytes,
        "reps": stats.len(),
        "payload_bytes": payload_bytes,
        "lines_processed": processed,
        "logs_retained": retained,
        "wall_per_line_ns_mean": mean_u64(&wall) / lines as u64,
        "cpu_per_line_ns_mean": mean_u64(&cpu) / lines as u64,
        "alloc_calls_per_line_mean": mean_u64(&calls) as f64 / lines as f64,
        "alloc_bytes_per_line_mean": mean_u64(&bytes) as f64 / lines as f64,
        "summary": stats_json(stats),
    })
}

#[allow(clippy::too_many_arguments)]
fn log_watch_entry(
    lines: usize,
    mode: &str,
    chunk_bytes: usize,
    payload_bytes: u64,
    retained: &[usize],
    content_ok: bool,
    invalid: usize,
    stats: &[Stats],
) -> Value {
    let wall: Vec<u64> = stats.iter().map(|s| s.wall_ns).collect();
    let cpu: Vec<u64> = stats.iter().map(|s| s.cpu_ns).collect();
    json!({
        "lines": lines,
        "chunk_mode": mode,
        "chunk_bytes": chunk_bytes,
        "reps": stats.len(),
        "payload_bytes": payload_bytes,
        "logs_retained": retained,
        "content_ok": content_ok,
        "invalid": invalid,
        "wall_per_line_ns_mean": mean_u64(&wall) / lines as u64,
        "process_cpu_per_line_ns_mean": mean_u64(&cpu) / lines as u64,
        "summary": timing_json(stats),
    })
}

#[allow(clippy::too_many_arguments)]
fn log_parse_entry(
    lines: usize,
    payload_bytes: u64,
    production: &[Stats],
    production_retained: &[usize],
    production_ok: bool,
    legacy: &[Stats],
    legacy_retained: &[usize],
    legacy_ok: bool,
) -> Value {
    let mean_per_line = |stats: &[Stats], pick: fn(&Stats) -> u64| {
        mean_u64(&stats.iter().map(pick).collect::<Vec<_>>()) / lines as u64
    };
    let mean_alloc = |stats: &[Stats], pick: fn(&Stats) -> u64| {
        mean_u64(&stats.iter().map(pick).collect::<Vec<_>>()) as f64 / lines as f64
    };
    json!({
        "lines": lines,
        "reps": production.len(),
        "payload_bytes": payload_bytes,
        "production_parse_log": {
            "retained": production_retained,
            "content_ok": production_ok,
            "wall_per_line_ns_mean": mean_per_line(production, |s| s.wall_ns),
            "cpu_per_line_ns_mean": mean_per_line(production, |s| s.cpu_ns),
            "alloc_calls_per_line_mean": mean_alloc(production, |s| s.alloc_calls),
            "alloc_bytes_per_line_mean": mean_alloc(production, |s| s.alloc_bytes),
            "summary": stats_json(production),
        },
        "legacy_value_parse": {
            "retained": legacy_retained,
            "content_ok": legacy_ok,
            "wall_per_line_ns_mean": mean_per_line(legacy, |s| s.wall_ns),
            "cpu_per_line_ns_mean": mean_per_line(legacy, |s| s.cpu_ns),
            "alloc_calls_per_line_mean": mean_alloc(legacy, |s| s.alloc_calls),
            "alloc_bytes_per_line_mean": mean_alloc(legacy, |s| s.alloc_bytes),
            "summary": stats_json(legacy),
        },
    })
}

fn deque_content_ok(
    logs: &VecDeque<model::LogEntry>,
    expected_first: &str,
    expected_last: &str,
    retained: usize,
) -> bool {
    logs.len() == retained
        && logs
            .front()
            .is_some_and(|entry| entry.message == expected_first)
        && logs
            .back()
            .is_some_and(|entry| entry.message == expected_last)
}

fn vec_content_ok(
    logs: &[model::LogEntry],
    expected_first: &str,
    expected_last: &str,
    retained: usize,
) -> bool {
    logs.len() == retained
        && logs
            .first()
            .is_some_and(|entry| entry.message == expected_first)
        && logs
            .last()
            .is_some_and(|entry| entry.message == expected_last)
}

fn case_logs(_args: &Args) -> Result<Value, Box<dyn std::error::Error>> {
    let mut watch_results = Vec::new();
    let mut parse_results = Vec::new();
    let mut legacy_results = Vec::new();
    let mut raw_results = Vec::new();
    for &lines in &[500usize, 5000, 50000] {
        let base_reps = if lines >= 50000 { 5 } else { 9 };
        let lines_vec = build_log_lines(lines);
        let line_bytes: u64 = lines_vec.iter().map(|line| line.len() as u64 + 1).sum();
        let expected_last = text(
            &serde_json::from_str::<Value>(lines_vec.last().expect("lines")).expect("json"),
            "payload",
        )
        .expect("payload")
        .to_owned();
        let expected_first = text(
            &serde_json::from_str::<Value>(&lines_vec[lines.saturating_sub(500)]).expect("json"),
            "payload",
        )
        .expect("payload")
        .to_owned();
        let retained_expected = lines.min(500);
        let mut production = Vec::with_capacity(base_reps);
        let mut production_retained = Vec::with_capacity(base_reps);
        let mut production_ok = true;
        for _ in 0..base_reps {
            let mut logs: VecDeque<model::LogEntry> = VecDeque::new();
            let ((), stat) = measure(|| {
                for line in &lines_vec {
                    production_log_line(line, &mut logs);
                }
            });
            production_ok &=
                deque_content_ok(&logs, &expected_first, &expected_last, retained_expected);
            production_retained.push(logs.len());
            production.push(stat);
        }
        let mut legacy = Vec::with_capacity(base_reps);
        let mut legacy_retained = Vec::with_capacity(base_reps);
        let mut legacy_ok = true;
        for _ in 0..base_reps {
            let mut logs: VecDeque<model::LogEntry> = VecDeque::new();
            let ((), stat) = measure(|| {
                for line in &lines_vec {
                    monitor_log_line(line, &mut logs);
                }
            });
            legacy_ok &=
                deque_content_ok(&logs, &expected_first, &expected_last, retained_expected);
            legacy_retained.push(logs.len());
            legacy.push(stat);
        }
        parse_results.push(log_parse_entry(
            lines,
            line_bytes,
            &production,
            &production_retained,
            production_ok,
            &legacy,
            &legacy_retained,
            legacy_ok,
        ));
        for &(mode, chunk_bytes) in &[
            ("line", 0usize),
            ("chunk4k", 4096usize),
            ("chunk64k", 65536usize),
            ("chunk_all", 1usize << 30),
        ] {
            let reps = if mode == "chunk_all" {
                if lines >= 50000 {
                    2
                } else if lines >= 5000 {
                    3
                } else {
                    5
                }
            } else {
                base_reps
            };
            let response = Arc::new(chunked_log_response(&lines_vec, chunk_bytes));
            let response_bytes = response.len() as u64;
            let pending: Arc<Mutex<Option<Arc<CloseSignal>>>> = Arc::new(Mutex::new(None));
            let served = response.clone();
            let pending_handler = pending.clone();
            let server = Server::start(move |request| {
                if request.method == "GET" && request.target.starts_with("/logs") {
                    match pending_handler.lock().unwrap().take() {
                        Some(signal) => full_tracked(served.clone(), signal),
                        None => Reply::Full(served.clone()),
                    }
                } else {
                    full(not_found())
                }
            });
            let controller = Controller::new(Endpoint::Unix(server.socket.clone()), String::new());
            let mut watch_stats = Vec::with_capacity(reps);
            let mut watch_retained = Vec::with_capacity(reps);
            let mut watch_ok = true;
            let mut watch_invalid = 0usize;
            for _ in 0..reps {
                let monitor = Arc::new(monitor::Monitor::default());
                monitor.set_active(false);
                monitor.set_log_level(options::LogLevel::Info);
                monitor.set_suspended(false);
                let signal = CloseSignal::new();
                *pending.lock().unwrap() = Some(signal.clone());
                let stop = Arc::new(AtomicBool::new(false));
                let cpu0 = process_cpu_ns();
                let t0 = Instant::now();
                monitor.watch(&controller, &stop);
                let close = signal.wait(Duration::from_secs(10));
                let cpu_ns = process_cpu_ns().saturating_sub(cpu0);
                stop.store(true, Ordering::SeqCst);
                monitor.notify_wake();
                let logs = monitor.logs();
                let content_ok =
                    vec_content_ok(&logs, &expected_first, &expected_last, retained_expected);
                let Some(CloseEvent::Clean(closed)) = close else {
                    watch_invalid += 1;
                    watch_ok = false;
                    continue;
                };
                if !content_ok {
                    watch_invalid += 1;
                    watch_ok = false;
                    continue;
                }
                let wall_ns = closed.duration_since(t0).as_nanos() as u64;
                watch_retained.push(logs.len());
                watch_stats.push(timing_stats(wall_ns, cpu_ns));
            }
            watch_results.push(log_watch_entry(
                lines,
                mode,
                chunk_bytes,
                response_bytes,
                &watch_retained,
                watch_ok,
                watch_invalid,
                &watch_stats,
            ));
            let mut stats = Vec::with_capacity(reps);
            let mut processed = Vec::with_capacity(reps);
            let mut retained = Vec::with_capacity(reps);
            for _ in 0..reps {
                let mut logs: VecDeque<model::LogEntry> = VecDeque::new();
                let mut seen = 0usize;
                let stop = AtomicBool::new(false);
                let ((), stat) = measure(|| {
                    let result = controller.stream("/logs?level=info", &stop, |line| {
                        seen += 1;
                        monitor_log_line(line, &mut logs);
                    });
                    assert!(result.is_ok(), "stream failed: {result:?}");
                });
                processed.push(seen);
                retained.push(logs.len());
                stats.push(stat);
            }
            legacy_results.push(log_stats_entry(
                lines,
                mode,
                chunk_bytes,
                response_bytes,
                &processed,
                &retained,
                &stats,
            ));
            let mut raw_stats = Vec::with_capacity(reps);
            let mut raw_processed = Vec::with_capacity(reps);
            for _ in 0..reps {
                let mut seen = 0usize;
                let stop = AtomicBool::new(false);
                let ((), stat) = measure(|| {
                    let result = controller.stream("/logs?level=info", &stop, |_line| {
                        seen += 1;
                    });
                    assert!(result.is_ok(), "stream failed: {result:?}");
                });
                raw_processed.push(seen);
                raw_stats.push(stat);
            }
            raw_results.push(log_stats_entry(
                lines,
                mode,
                chunk_bytes,
                response_bytes,
                &raw_processed,
                &[],
                &raw_stats,
            ));
            server.stop();
        }
    }
    Ok(json!({
        "case": "logs",
        "evidence": "watch_results = production path: Monitor::watch background follow threads via Controller::stream + parse_log borrowed LogLine + push_capped mutex, traffic/memory/connections disabled via set_active(false), chunked /logs from in-process Unix-socket mock; wall = request start to server seeing client close after all callbacks, cpu = CLOCK_PROCESS_CPUTIME_ID delta including the in-process mock server thread; parse_results = production monitor::parse_log vs legacy serde_json::Value parse on main thread (thread CPU/alloc counters); legacy_results = old bench closure (Controller::stream on main thread + serde_json::Value parse + cap-500 VecDeque, same conditions as baseline); raw_results = Controller::stream with count-only callback on main thread; content_ok checks retained count and first/last retained payload; invalid counts samples with a timeout/error close or failed content check and excludes them from stats and retained arrays",
        "watch_results": watch_results,
        "parse_results": parse_results,
        "legacy_results": legacy_results,
        "raw_results": raw_results,
        "rss_kb": rss_kb(),
        "hwm_kb": hwm_kb(),
        "threads": threads_now(),
        "loadavg": loadavg(),
    }))
}

fn case_connections(_args: &Args) -> Result<Value, Box<dyn std::error::Error>> {
    let mut results = Vec::new();
    for &count in &[100usize, 500, 1000, 2000, 5000] {
        let reps = if count >= 2000 { 5 } else { 9 };
        let rss_before = rss_kb();
        let json_a = serde_json::to_vec(&build_connections_response(count, "a"))?;
        let json_b = serde_json::to_vec(&build_connections_response(count, "b"))?;
        let payload_bytes = json_a.len() as u64;
        let body_a = Arc::new(http_response(200, "OK", "application/json", &json_a));
        let body_b = Arc::new(http_response(200, "OK", "application/json", &json_b));
        let churn = Arc::new(AtomicBool::new(false));
        let counter = Arc::new(AtomicUsize::new(0));
        let (a, b, churn_handler, counter_handler) = (
            body_a.clone(),
            body_b.clone(),
            churn.clone(),
            counter.clone(),
        );
        let server = Server::start(move |request| {
            if request.method == "GET" && request.target.starts_with("/connections") {
                if !churn_handler.load(Ordering::Relaxed) {
                    Reply::Full(a.clone())
                } else if counter_handler.fetch_add(1, Ordering::Relaxed) % 2 == 0 {
                    Reply::Full(b.clone())
                } else {
                    Reply::Full(a.clone())
                }
            } else {
                full(not_found())
            }
        });
        let controller = Controller::new(Endpoint::Unix(server.socket.clone()), String::new());
        let mon = monitor::Monitor::default();
        let stop = AtomicBool::new(false);
        mon.poll(&controller, &stop)?;
        let rss_after_warm = rss_kb();
        let mut update_stats = Vec::with_capacity(reps);
        for _ in 0..reps {
            let (result, stat) = measure(|| mon.poll(&controller, &stop));
            result?;
            update_stats.push(stat);
        }
        let connections = mon.connections();
        let requests = mon.requests();
        let rss_after_update = rss_kb();
        let hwm_after_update = hwm_kb();
        let update_retained_conn_bytes: u64 = connections
            .items
            .iter()
            .map(connection_estimate_bytes)
            .sum();
        let update_retained_req_bytes: u64 = requests.iter().map(connection_estimate_bytes).sum();
        churn.store(true, Ordering::Relaxed);
        counter.store(0, Ordering::Relaxed);
        let mut churn_stats = Vec::with_capacity(reps);
        for _ in 0..reps {
            let (result, stat) = measure(|| mon.poll(&controller, &stop));
            result?;
            churn_stats.push(stat);
        }
        let churn_connections = mon.connections();
        let churn_requests = mon.requests();
        let rss_after_churn = rss_kb();
        let hwm_after_churn = hwm_kb();
        let churn_retained_conn_bytes: u64 = churn_connections
            .items
            .iter()
            .map(connection_estimate_bytes)
            .sum();
        let churn_retained_req_bytes: u64 =
            churn_requests.iter().map(connection_estimate_bytes).sum();
        server.stop();
        results.push(json!({
            "connections": count,
            "reps": reps,
            "payload_bytes": payload_bytes,
            "connections_items_after_update": connections.items.len(),
            "requests_items_after_update": requests.len(),
            "connections_items_after_churn": churn_connections.items.len(),
            "requests_items_after_churn": churn_requests.len(),
            "retained_bytes_update": {"connections": update_retained_conn_bytes, "requests_history": update_retained_req_bytes},
            "retained_bytes_churn": {"connections": churn_retained_conn_bytes, "requests_history": churn_retained_req_bytes},
            "rss_kb": {
                "before": rss_before,
                "after_warm": rss_after_warm,
                "after_update": rss_after_update,
                "after_churn": rss_after_churn,
                "hwm_after_update": hwm_after_update,
                "hwm_after_churn": hwm_after_churn,
            },
            "update": stats_json(&update_stats),
            "churn": stats_json(&churn_stats),
        }));
    }
    Ok(json!({
        "case": "connections",
        "evidence": "local microbenchmark: production engine::monitor::Monitor::poll against in-process Unix-socket mock serving /connections JSON; update = same connection ids each poll; churn = every id replaced each poll (worst case for request history); main-thread wall/CPU/alloc counters; retained_bytes = estimated live heap from size_of + string lengths, not allocator-exact",
        "results": results,
        "rss_kb_end": rss_kb(),
        "hwm_kb_end": hwm_kb(),
        "threads": threads_now(),
        "loadavg": loadavg(),
    }))
}

#[derive(Default)]
struct BenchEvents {
    events: Mutex<Vec<(po0_core::Change, Instant)>>,
    cv: Condvar,
}

impl BenchEvents {
    fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn clear(&self) {
        lock(&self.events).clear();
    }

    fn delay_count(&self) -> usize {
        lock(&self.events)
            .iter()
            .filter(|(change, _)| matches!(change, po0_core::Change::DelayTest))
            .count()
    }

    fn non_delay_count(&self) -> usize {
        lock(&self.events)
            .iter()
            .filter(|(change, _)| !matches!(change, po0_core::Change::DelayTest))
            .count()
    }

    fn first_delay(&self) -> Option<Instant> {
        lock(&self.events)
            .iter()
            .find(|(change, _)| matches!(change, po0_core::Change::DelayTest))
            .map(|(_, at)| *at)
    }

    fn wait_delay(&self, after: usize, timeout: Duration) -> Option<Instant> {
        let guard = lock(&self.events);
        let count = |events: &[(po0_core::Change, Instant)]| {
            events
                .iter()
                .filter(|(change, _)| matches!(change, po0_core::Change::DelayTest))
                .count()
        };
        let (guard, _) = self
            .cv
            .wait_timeout_while(guard, timeout, |events| count(events) <= after)
            .unwrap_or_else(|error| error.into_inner());
        guard
            .iter()
            .filter(|(change, _)| matches!(change, po0_core::Change::DelayTest))
            .nth(after)
            .map(|(_, at)| *at)
    }
}

impl po0_core::Listener for BenchEvents {
    fn on_change(&self, change: po0_core::Change) {
        lock(&self.events).push((change, Instant::now()));
        self.cv.notify_all();
    }
}

struct Harness {
    core: Arc<po0_core::Core>,
    root: PathBuf,
    stats: Controller,
}

const NON_LINUX_CORE_SKIP: &str =
    "real Core benchmarks are Linux-only: on macOS Core::start would change the real system proxy";

fn non_linux_core_skip(case: &str) -> Option<Value> {
    if cfg!(target_os = "linux") {
        return None;
    }
    println!("SKIP {case}: {NON_LINUX_CORE_SKIP}");
    Some(json!({"case": case, "skipped": true, "reason": NON_LINUX_CORE_SKIP}))
}

impl Harness {
    fn start(nodes: usize, style: &str) -> Result<Self, Box<dyn std::error::Error>> {
        Self::start_with(nodes, style, 0)
    }

    fn start_with(
        nodes: usize,
        style: &str,
        healthcheck_delay_ms: u64,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        if !cfg!(target_os = "linux") {
            return Err(NON_LINUX_CORE_SKIP.into());
        }
        let root = std::env::temp_dir().join(format!("po0-bench-{}", util::random_id()));
        let data_dir = root.join("core");
        std::fs::create_dir_all(&data_dir)?;
        let scenario = json!({
            "nodes": nodes,
            "style": style,
            "connections": 0,
            "delay": 42,
            "healthcheck_delay_ms": healthcheck_delay_ms,
            "group": "PROXY",
        });
        std::fs::write(
            data_dir.join("bench-scenario.json"),
            serde_json::to_vec(&scenario)?,
        )?;
        let exe = std::env::current_exe()?;
        let options = po0_core::CoreOptions {
            data_dir: data_dir.clone(),
            platform: po0_core::Platform::MacOs,
            mihomo_path: Some(exe),
            legacy_prefs: None,
            legacy_database: None,
            app_version: "bench".to_owned(),
        };
        let core = po0_core::Core::new(options)?;
        core.import_file("bench.yaml".to_owned(), build_profile_yaml(nodes))?;
        core.start(None)?;
        let socket = socket_path(&data_dir.join("run"));
        let stats = Controller::new(Endpoint::Unix(socket), String::new());
        Ok(Self { core, root, stats })
    }

    fn attach_events(&self) -> Arc<BenchEvents> {
        let events = BenchEvents::new();
        self.core.set_listener(events.clone());
        events
    }

    fn reset_stats(&self) -> Result<(), Box<dyn std::error::Error>> {
        self.stats.json("GET", "/__bench/reset", None)?;
        Ok(())
    }

    fn stats_value(&self) -> Result<Value, Box<dyn std::error::Error>> {
        Ok(self.stats.json("GET", "/__bench/stats", None)?)
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        self.core.shutdown();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn case_groups(args: &Args) -> Result<Value, Box<dyn std::error::Error>> {
    if let Some(skipped) = non_linux_core_skip("groups") {
        return Ok(skipped);
    }
    let nodes = args.number("nodes", 100);
    let style = args.get("style").unwrap_or("provider").to_owned();
    let reps = args.number("reps", if nodes >= 2000 { 3 } else { 5 });
    let rss_before = rss_kb();
    let threads_before = threads_now();
    let started = Instant::now();
    let harness = Harness::start(nodes, &style)?;
    let start_ms = started.elapsed().as_secs_f64() * 1000.0;
    let rss_after_start = rss_kb();
    let hwm_after_start = hwm_kb();
    let threads_after_start = threads_now();
    let warm = harness.core.groups()?;
    let warm_nodes: usize = warm.iter().map(|group| group.nodes.len()).sum();
    drop(warm);
    harness.reset_stats()?;
    let before = harness.stats_value()?;
    let mut stats = Vec::with_capacity(reps);
    let mut returned_nodes = Vec::with_capacity(reps);
    let mut returned_groups = Vec::with_capacity(reps);
    for _ in 0..reps {
        let (groups, stat) = measure(|| harness.core.groups().expect("groups"));
        returned_nodes.push(groups.iter().map(|group| group.nodes.len()).sum::<usize>());
        returned_groups.push(groups.len());
        stats.push(stat);
    }
    let after = harness.stats_value()?;
    let rss_after_groups = rss_kb();
    let hwm_after_groups = hwm_kb();
    let group_requests = json!({
        "GET /proxies": stats_delta(&after, &before, "GET /proxies", "count"),
        "GET /providers/proxies": stats_delta(&after, &before, "GET /providers/proxies", "count"),
        "resp_bytes_proxies": stats_delta(&after, &before, "GET /proxies", "resp_bytes"),
        "resp_bytes_providers": stats_delta(&after, &before, "GET /providers/proxies", "resp_bytes"),
        "total_requests_delta": total_delta(&after, &before),
    });
    let group_calls = stats_delta(&after, &before, "GET /proxies", "count") as f64 / reps as f64
        + stats_delta(&after, &before, "GET /providers/proxies", "count") as f64 / reps as f64;

    harness.reset_stats()?;
    let before = harness.stats_value()?;
    let provider_reps = reps.min(5);
    let mut provider_stats = Vec::with_capacity(provider_reps);
    let mut provider_counts = Vec::with_capacity(provider_reps);
    for _ in 0..provider_reps {
        let (providers, stat) = measure(|| harness.core.providers().expect("providers"));
        provider_counts.push(providers.len());
        provider_stats.push(stat);
    }
    let after = harness.stats_value()?;
    let rss_after_providers = rss_kb();
    let hwm_after_providers = hwm_kb();
    let provider_requests = json!({
        "GET /providers/proxies": stats_delta(&after, &before, "GET /providers/proxies", "count"),
        "GET /providers/rules": stats_delta(&after, &before, "GET /providers/rules", "count"),
        "resp_bytes_proxy_providers": stats_delta(&after, &before, "GET /providers/proxies", "resp_bytes"),
        "resp_bytes_rule_providers": stats_delta(&after, &before, "GET /providers/rules", "resp_bytes"),
        "total_requests_delta": total_delta(&after, &before),
    });
    let provider_calls = stats_delta(&after, &before, "GET /providers/proxies", "count") as f64
        / provider_reps as f64
        + stats_delta(&after, &before, "GET /providers/rules", "count") as f64
            / provider_reps as f64;
    let threads_after = threads_now();
    let result = json!({
        "case": "groups",
        "nodes": nodes,
        "style": style,
        "reps": reps,
        "evidence": "end-to-end through Core::groups()/Core::providers() against the mock mihomo child process (same binary, Unix controller socket); main-thread wall/CPU/alloc counters",
        "start_ms": start_ms,
        "groups_call": {
            "returned_groups": returned_groups,
            "returned_nodes": returned_nodes,
            "warm_nodes": warm_nodes,
            "requests_per_call": group_calls,
            "requests": group_requests,
            "summary": stats_json(&stats),
        },
        "providers_call": {
            "reps": provider_reps,
            "returned_providers": provider_counts,
            "requests_per_call": provider_calls,
            "requests": provider_requests,
            "summary": stats_json(&provider_stats),
        },
        "memory": {
            "rss_kb_before": rss_before,
            "rss_kb_after_start": rss_after_start,
            "rss_kb_after_groups": rss_after_groups,
            "rss_kb_after_providers": rss_after_providers,
            "hwm_kb_after_start": hwm_after_start,
            "hwm_kb_after_groups": hwm_after_groups,
            "hwm_kb_after_providers": hwm_after_providers,
            "threads_before": threads_before,
            "threads_after_start": threads_after_start,
            "threads_after": threads_after,
        },
        "loadavg": loadavg(),
    });
    drop(harness);
    Ok(result)
}

fn case_config(_args: &Args) -> Result<Value, Box<dyn std::error::Error>> {
    if let Some(skipped) = non_linux_core_skip("config") {
        return Ok(skipped);
    }
    let root = std::env::temp_dir().join(format!("po0-bench-cfg-{}", util::random_id()));
    let data_dir = root.join("core");
    std::fs::create_dir_all(&data_dir)?;
    let options = po0_core::CoreOptions {
        data_dir: data_dir.clone(),
        platform: po0_core::Platform::MacOs,
        mihomo_path: None,
        legacy_prefs: None,
        legacy_database: None,
        app_version: "bench".to_owned(),
    };
    let core = po0_core::Core::new(options)?;
    let direct = config::DirectListener {
        port: 10808,
        username: "bench".to_owned(),
        password: "bench".to_owned(),
    };
    let engine_options = options::EngineOptions::default();
    let overrides = model::ProfileOverride::default();
    let controller_entry = (
        "external-controller-unix",
        "/tmp/po0-bench-controller.sock".to_owned(),
    );
    let mut results = Vec::new();
    for &nodes in &[100usize, 500, 1000, 2000, 4000] {
        let base = build_profile_yaml(nodes);
        let profile = core.import_file(format!("bench-{nodes}.yaml"), base.clone())?;
        let rss_before = rss_kb();
        let reps = 3;
        let mut preview_stats = Vec::with_capacity(reps);
        let mut preview_bytes = Vec::new();
        for _ in 0..reps {
            let (rendered, stat) =
                measure(|| core.preview_config(profile.id.clone()).expect("preview"));
            preview_bytes.push(rendered.len());
            preview_stats.push(stat);
        }
        let rss_after_preview = rss_kb();
        let params = config::Params {
            profile_id: &profile.id,
            platform: model::Platform::MacOs,
            mode: model::Mode::Rule,
            route_mode: model::RouteMode::SystemProxy,
            tun_fd: None,
            android_vpn_ipv6: false,
            mixed_port: 7894,
            controller: controller_entry.clone(),
            secret: "bench-secret",
            direct: &direct,
            options: &engine_options,
            overrides: &overrides,
        };
        let mut render_stats = Vec::with_capacity(reps);
        let mut render_bytes = Vec::new();
        for _ in 0..reps {
            let (rendered, stat) = measure(|| config::render(&base, &params).expect("render"));
            render_bytes.push(rendered.len());
            render_stats.push(stat);
        }
        let rss_after_render = rss_kb();
        let hwm_after = hwm_kb();
        results.push(json!({
            "nodes": nodes,
            "base_bytes": base.len(),
            "reps": reps,
            "preview_config": {"rendered_bytes": preview_bytes, "summary": stats_json(&preview_stats)},
            "direct_render": {"rendered_bytes": render_bytes, "summary": stats_json(&render_stats)},
            "rss_kb": {
                "before": rss_before,
                "after_preview": rss_after_preview,
                "after_render": rss_after_render,
                "hwm": hwm_after,
            },
        }));
    }
    core.shutdown();
    drop(core);
    let _ = std::fs::remove_dir_all(&root);
    Ok(json!({
        "case": "config",
        "evidence": "local microbenchmark: Core::preview_config (profile read + overrides + config::render) and direct config::render(base YAML, Params) on N-node inline profile; main-thread wall/CPU/alloc counters",
        "results": results,
        "threads": threads_now(),
        "loadavg": loadavg(),
    }))
}

fn case_reload(args: &Args) -> Result<Value, Box<dyn std::error::Error>> {
    if let Some(skipped) = non_linux_core_skip("reload") {
        return Ok(skipped);
    }
    let nodes = args.number("nodes", 4000);
    let reps = args.number("reps", 5);
    let harness = Harness::start(nodes, "provider")?;
    let profile_id = harness
        .core
        .profiles()
        .first()
        .map(|profile| profile.id.clone())
        .unwrap_or_default();
    let base_options = harness.core.engine_options();
    let mut warm = base_options.clone();
    warm.ipv6 = !warm.ipv6;
    harness.core.set_engine_options(warm)?;
    let rendered = harness.core.preview_config(profile_id)?;
    let rendered_bytes = rendered.len();
    drop(rendered);
    harness.reset_stats()?;
    let before = harness.stats_value()?;
    let mut stats = Vec::with_capacity(reps);
    let mut current = !base_options.ipv6;
    for _ in 0..reps {
        current = !current;
        let mut options = base_options.clone();
        options.ipv6 = current;
        let (result, stat) = measure(|| harness.core.set_engine_options(options));
        result?;
        stats.push(stat);
    }
    let after = harness.stats_value()?;
    let mut per_reload = serde_json::Map::new();
    for key in [
        "PUT /configs",
        "GET /proxies",
        "GET /providers/proxies",
        "GET /group",
        "PUT /proxies/:name",
        "GET /providers/rules",
    ] {
        per_reload.insert(
            key.to_owned(),
            json!(stats_delta(&after, &before, key, "count") as f64 / reps as f64),
        );
    }
    per_reload.insert(
        "total".to_owned(),
        json!(total_delta(&after, &before) as f64 / reps as f64),
    );
    let result = json!({
        "case": "reload",
        "nodes": nodes,
        "style": "provider",
        "reps": reps,
        "rendered_config_bytes": rendered_bytes,
        "evidence": "end-to-end Core::set_engine_options(ipv6 toggled) against mock mihomo child: render_config (YAML parse/render + atomic write) + engine::load (PUT /configs) + apply_selections + refresh_current_node; one warm-up reload unmeasured",
        "requests_per_reload": per_reload,
        "summary": stats_json(&stats),
        "rss_kb": rss_kb(),
        "hwm_kb": hwm_kb(),
        "loadavg": loadavg(),
    });
    drop(harness);
    Ok(result)
}

struct BatchRun {
    wall_ns: u64,
    process_cpu_ns: u64,
    start_call_ns: u64,
    first_event_ns: u64,
    first_status_ns: u64,
    first_snapshot_bytes: u64,
    snapshot_bytes: u64,
    incremental_bytes: u64,
    events: usize,
    non_delay_events: usize,
    merged: usize,
    merged_ok: bool,
    requests_ok: bool,
    max_in_flight: u64,
    state: String,
    requests: Value,
    full: po0_core::DelayTestSnapshot,
}

fn request_deltas(before: &Value, after: &Value, keys: &[&str], divisor: f64) -> Value {
    let mut map = serde_json::Map::new();
    let mut path_total = 0u64;
    for key in keys {
        let count = stats_delta(after, before, key, "count");
        path_total += count;
        map.insert((*key).to_owned(), json!(count as f64 / divisor));
    }
    map.insert("path_total".to_owned(), json!(path_total as f64 / divisor));
    map.insert(
        "all_requests_delta".to_owned(),
        json!(total_delta(after, before) as f64 / divisor),
    );
    Value::Object(map)
}

fn mean_requests_per_batch(runs: &[BatchRun]) -> Value {
    if runs.is_empty() {
        return Value::Null;
    }
    let mut sums: BTreeMap<String, f64> = BTreeMap::new();
    for run in runs {
        if let Value::Object(map) = &run.requests {
            for (key, value) in map {
                *sums.entry(key.clone()).or_default() += value.as_f64().unwrap_or(0.0);
            }
        }
    }
    Value::Object(
        sums.into_iter()
            .map(|(key, sum)| (key, json!(sum / runs.len() as f64)))
            .collect(),
    )
}

fn batch_runs_json(runs: &[BatchRun], nodes: usize) -> Value {
    let wall: Vec<u64> = runs.iter().map(|run| run.wall_ns).collect();
    let cpu: Vec<u64> = runs.iter().map(|run| run.process_cpu_ns).collect();
    let start_call: Vec<u64> = runs.iter().map(|run| run.start_call_ns).collect();
    let first_event: Vec<u64> = runs.iter().map(|run| run.first_event_ns).collect();
    let first_status: Vec<u64> = runs.iter().map(|run| run.first_status_ns).collect();
    let snapshot_bytes: Vec<u64> = runs.iter().map(|run| run.snapshot_bytes).collect();
    let incremental: Vec<u64> = runs.iter().map(|run| run.incremental_bytes).collect();
    let first_snapshot: Vec<u64> = runs.iter().map(|run| run.first_snapshot_bytes).collect();
    let events: Vec<usize> = runs.iter().map(|run| run.events).collect();
    let non_delay_events: Vec<usize> = runs.iter().map(|run| run.non_delay_events).collect();
    let merged: Vec<usize> = runs.iter().map(|run| run.merged).collect();
    let requests = mean_requests_per_batch(runs);
    let max_in_flight = runs.iter().map(|run| run.max_in_flight).max().unwrap_or(0);
    json!({
        "nodes": nodes,
        "reps": runs.len(),
        "wall": summarize(&wall),
        "process_cpu": summarize(&cpu),
        "start_call_ns": summarize(&start_call),
        "first_result_event_ns": summarize(&first_event),
        "first_status_visible_ns": summarize(&first_status),
        "snapshot_bytes": summarize(&snapshot_bytes),
        "incremental_snapshot_bytes": summarize(&incremental),
        "first_snapshot_bytes": summarize(&first_snapshot),
        "events": {"delay_test": events, "other": non_delay_events},
        "merged_results": merged,
        "merged_ok": runs.iter().all(|run| run.merged_ok),
        "requests_per_batch": requests,
        "requests_ok": runs.iter().all(|run| run.requests_ok),
        "max_in_flight": max_in_flight,
        "state": runs.first().map(|run| run.state.clone()).unwrap_or_default(),
    })
}

fn run_batch(
    harness: &Harness,
    events: &BenchEvents,
    names: &[String],
    expected_provider_jobs: usize,
) -> Result<BatchRun, Box<dyn std::error::Error>> {
    events.clear();
    harness.reset_stats()?;
    let before = harness.stats_value()?;
    let cpu0 = process_cpu_ns();
    let t0 = Instant::now();
    let batch = harness.core.start_delay_test(names.to_vec())?;
    let start_call_ns = t0.elapsed().as_nanos() as u64;
    let first_event = events
        .wait_delay(0, Duration::from_secs(30))
        .ok_or("timed out waiting for first delay event")?;
    let first_event_ns = first_event.saturating_duration_since(t0).as_nanos() as u64;
    let mut snapshot = harness.core.delay_test_status(batch.id, 0);
    let first_status_ns = t0.elapsed().as_nanos() as u64;
    let first_snapshot_bytes = serde_json::to_vec(&snapshot)?.len() as u64;
    let mut seen_events = 1usize;
    let mut cursor: u32;
    let mut incremental_bytes = 0u64;
    let mut merged: HashMap<String, u32> = HashMap::new();
    loop {
        incremental_bytes += serde_json::to_vec(&snapshot)?.len() as u64;
        for result in &snapshot.results {
            merged.insert(result.name.clone(), result.delay);
        }
        cursor = snapshot.next_cursor;
        if snapshot.state != po0_core::DelayTestState::Running {
            break;
        }
        events
            .wait_delay(seen_events, Duration::from_secs(30))
            .ok_or("timed out waiting for next delay event")?;
        seen_events += 1;
        snapshot = harness.core.delay_test_status(batch.id, cursor);
    }
    let wall_ns = t0.elapsed().as_nanos() as u64;
    let process_cpu_ns = process_cpu_ns().saturating_sub(cpu0);
    let full = harness.core.delay_test_status(batch.id, 0);
    let snapshot_bytes = serde_json::to_vec(&full)?.len() as u64;
    let after = harness.stats_value()?;
    let requests = request_deltas(
        &before,
        &after,
        &[
            "GET /providers/proxies",
            "GET /proxies",
            "GET /providers/proxies/:provider/:node/healthcheck",
            "GET /proxies/:name/delay",
        ],
        1.0,
    );
    let provider_style = expected_provider_jobs == names.len();
    let expected_proxies = if provider_style { 0.0 } else { 1.0 };
    let expected_healthcheck = if provider_style {
        names.len() as f64
    } else {
        0.0
    };
    let expected_proxies_delay = if provider_style {
        0.0
    } else {
        names.len() as f64
    };
    let expected_total = 1.0 + expected_proxies + expected_healthcheck + expected_proxies_delay;
    let requests_ok = requests["GET /providers/proxies"].as_f64() == Some(1.0)
        && requests["GET /proxies"].as_f64() == Some(expected_proxies)
        && requests["GET /providers/proxies/:provider/:node/healthcheck"].as_f64()
            == Some(expected_healthcheck)
        && requests["GET /proxies/:name/delay"].as_f64() == Some(expected_proxies_delay)
        && requests["path_total"].as_f64() == Some(expected_total);
    let merged_ok = merged.len() == names.len()
        && full.results.len() == names.len()
        && full.state == po0_core::DelayTestState::Completed
        && full.results.iter().all(|result| {
            result.delay == 42
                && result.error.is_none()
                && merged.get(&result.name) == Some(&result.delay)
        });
    Ok(BatchRun {
        wall_ns,
        process_cpu_ns,
        start_call_ns,
        first_event_ns,
        first_status_ns,
        first_snapshot_bytes,
        snapshot_bytes,
        incremental_bytes,
        events: events.delay_count(),
        non_delay_events: events.non_delay_count(),
        merged: merged.len(),
        merged_ok,
        requests_ok,
        max_in_flight: after["max_in_flight"].as_u64().unwrap_or(0),
        state: format!("{:?}", full.state),
        requests,
        full,
    })
}

fn measure_per_node(
    harness: &Harness,
    events: &BenchEvents,
    names: &[String],
) -> Result<Value, Box<dyn std::error::Error>> {
    events.clear();
    harness.reset_stats()?;
    let before = harness.stats_value()?;
    let mut per_call_ns = Vec::with_capacity(names.len());
    let mut delays = Vec::with_capacity(names.len());
    let mut errors = 0usize;
    let cpu0 = process_cpu_ns();
    let t0 = Instant::now();
    let ((), loop_stat) = measure(|| {
        for name in names {
            let call = Instant::now();
            match harness.core.test_node_delay(name.clone()) {
                Ok(delay) => delays.push(delay),
                Err(_) => errors += 1,
            }
            per_call_ns.push(call.elapsed().as_nanos() as u64);
        }
    });
    let wall_ns = t0.elapsed().as_nanos() as u64;
    let process_cpu_ns = process_cpu_ns().saturating_sub(cpu0);
    let after = harness.stats_value()?;
    let requests = request_deltas(
        &before,
        &after,
        &[
            "GET /providers/proxies",
            "GET /providers/proxies/:provider/:node/healthcheck",
            "GET /proxies/:name",
            "GET /proxies/:name/delay",
        ],
        names.len() as f64,
    );
    Ok(json!({
        "api": "Core::test_node_delay per node (old path)",
        "n": names.len(),
        "errors": errors,
        "delay_values_ok": delays.iter().filter(|value| **value == 42).count(),
        "per_call_ns": summarize(&per_call_ns),
        "wall_ns": wall_ns,
        "process_cpu_ns": process_cpu_ns,
        "loop": stats_json(&[loop_stat]),
        "requests_per_node": requests,
        "events": {"status": events.non_delay_count(), "delay_test": events.delay_count()},
        "max_in_flight": after["max_in_flight"].as_u64().unwrap_or(0),
    }))
}

const DELAY_CLIENT_CONCURRENCY: usize = 6;

fn measure_per_node_concurrent(
    harness: &Harness,
    events: &BenchEvents,
    names: &[String],
) -> Result<Value, Box<dyn std::error::Error>> {
    events.clear();
    harness.reset_stats()?;
    let before = harness.stats_value()?;
    let workers = DELAY_CLIENT_CONCURRENCY.min(names.len()).max(1);
    let next = AtomicUsize::new(0);
    let samples: Mutex<Vec<(u32, u64)>> = Mutex::new(Vec::with_capacity(names.len()));
    let errors = AtomicUsize::new(0);
    let core = harness.core.as_ref();
    let cpu0 = process_cpu_ns();
    let t0 = Instant::now();
    let ((), loop_stat) = measure(|| {
        thread::scope(|scope| {
            for _ in 0..workers {
                let next = &next;
                let samples = &samples;
                let errors = &errors;
                scope.spawn(move || {
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(name) = names.get(index) else {
                            break;
                        };
                        let call = Instant::now();
                        match core.test_node_delay(name.clone()) {
                            Ok(delay) => {
                                lock(samples).push((delay, call.elapsed().as_nanos() as u64));
                            }
                            Err(_) => {
                                errors.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                });
            }
        });
    });
    let wall_ns = t0.elapsed().as_nanos() as u64;
    let process_cpu_ns = process_cpu_ns().saturating_sub(cpu0);
    let after = harness.stats_value()?;
    let requests = request_deltas(
        &before,
        &after,
        &[
            "GET /providers/proxies",
            "GET /providers/proxies/:provider/:node/healthcheck",
            "GET /proxies/:name",
            "GET /proxies/:name/delay",
        ],
        names.len() as f64,
    );
    let samples = samples
        .into_inner()
        .unwrap_or_else(|error| error.into_inner());
    let per_call_ns: Vec<u64> = samples.iter().map(|(_, ns)| *ns).collect();
    let delay_values_ok = samples.iter().filter(|(delay, _)| *delay == 42).count();
    Ok(json!({
        "api": "Core::test_node_delay per node, equal concurrency (old client path)",
        "concurrency": workers,
        "n": names.len(),
        "errors": errors.load(Ordering::Relaxed),
        "delay_values_ok": delay_values_ok,
        "per_call_ns": summarize(&per_call_ns),
        "wall_ns": wall_ns,
        "process_cpu_ns": process_cpu_ns,
        "loop": stats_json(&[loop_stat]),
        "requests_per_node": requests,
        "events": {"status": events.non_delay_count(), "delay_test": events.delay_count()},
        "max_in_flight": after["max_in_flight"].as_u64().unwrap_or(0),
    }))
}

fn measure_group(
    harness: &Harness,
    events: &BenchEvents,
    reps: usize,
) -> Result<Value, Box<dyn std::error::Error>> {
    events.clear();
    harness.reset_stats()?;
    let before = harness.stats_value()?;
    let mut stats = Vec::with_capacity(reps);
    let mut cpu_ns = Vec::with_capacity(reps);
    let mut returned_nodes = Vec::with_capacity(reps);
    let mut delay_ok = Vec::with_capacity(reps);
    let mut json_bytes = Vec::with_capacity(reps);
    for _ in 0..reps {
        let cpu0 = process_cpu_ns();
        let (group, stat) = measure(|| {
            harness
                .core
                .test_delay("PROXY".to_owned())
                .expect("test_delay")
        });
        cpu_ns.push(process_cpu_ns().saturating_sub(cpu0));
        returned_nodes.push(group.nodes.len());
        delay_ok.push(
            group
                .nodes
                .iter()
                .filter(|node| node.delay == Some(42))
                .count(),
        );
        json_bytes.push(serde_json::to_vec(&group)?.len());
        stats.push(stat);
    }
    let after = harness.stats_value()?;
    let requests = request_deltas(
        &before,
        &after,
        &[
            "GET /group/:group/delay",
            "GET /proxies",
            "GET /providers/proxies",
            "PUT /proxies/:name",
        ],
        reps as f64,
    );
    let delay_resp_bytes =
        stats_delta(&after, &before, "GET /group/:group/delay", "resp_bytes") as f64 / reps as f64;
    Ok(json!({
        "api": "Core::test_delay(PROXY) old group path",
        "group": "PROXY",
        "reps": reps,
        "returned_nodes": returned_nodes,
        "delay_values_ok": delay_ok,
        "group_json_bytes": json_bytes,
        "process_cpu": summarize(&cpu_ns),
        "requests_per_batch": requests,
        "group_delay_resp_bytes_per_call": delay_resp_bytes,
        "events": {"status": events.non_delay_count(), "delay_test": events.delay_count()},
        "summary": stats_json(&stats),
    }))
}

fn case_delay(args: &Args) -> Result<Value, Box<dyn std::error::Error>> {
    if let Some(skipped) = non_linux_core_skip("delay") {
        return Ok(skipped);
    }
    let nodes = args.number("nodes", 2000);
    let batch_reps = args.number("batch_reps", if nodes >= 2000 { 3 } else { 5 });
    let group_reps = args.number("group_reps", 3);
    let harness = Harness::start(nodes, "provider")?;
    let events = harness.attach_events();
    let names: Vec<String> = (0..nodes).map(node_name).collect();
    let _ = run_batch(&harness, &events, &names[..1], 1)?;
    let warm = harness.core.test_delay("PROXY".to_owned())?;
    let warm_nodes = warm.nodes.len();
    drop(warm);
    let _ = harness.core.test_node_delay(node_name(0))?;
    let mut batch_runs = Vec::with_capacity(batch_reps);
    for _ in 0..batch_reps {
        batch_runs.push(run_batch(&harness, &events, &names, nodes)?);
    }
    let batch = batch_runs_json(&batch_runs, nodes);
    let last_full = batch_runs.last().map(|run| run.full.clone());
    let per_node = measure_per_node(&harness, &events, &names)?;
    let per_node_concurrent = measure_per_node_concurrent(&harness, &events, &names)?;
    let group = measure_group(&harness, &events, group_reps)?;
    let inline_names = vec!["Inline Node".to_owned()];
    let inline_node = measure_per_node(&harness, &events, &inline_names)?;
    let mut inline_batch_runs = Vec::with_capacity(3);
    for _ in 0..3 {
        inline_batch_runs.push(run_batch(&harness, &events, &inline_names, 0)?);
    }
    let inline_batch = batch_runs_json(&inline_batch_runs, 1);
    drop(harness);
    let providers_value = build_providers_response(nodes, "provider", 42);
    let providers_bytes = serde_json::to_vec(&providers_value)?;
    let proxies_bytes = serde_json::to_vec(&build_proxies_response(nodes, "inline", 42))?;
    let group_delay_bytes = serde_json::to_vec(&build_group_delay_response(nodes, 42))?;
    let (parsed, parse_providers_json) = measure(|| {
        serde_json::from_slice::<Value>(&providers_bytes).expect("parse providers json")
    });
    let (found, provider_of_nodes) = measure(|| {
        let mut found = 0usize;
        for i in 0..nodes {
            if resources::provider_of(&parsed, &node_name(i)).is_some() {
                found += 1;
            }
        }
        found
    });
    let (parsed_providers, parse_providers_stat) =
        measure(|| resources::parse_providers(model::ProviderKind::Proxy, &parsed));
    let (_, parse_proxies_json) =
        measure(|| serde_json::from_slice::<Value>(&proxies_bytes).expect("parse proxies json"));
    let (parsed_group_delay, parse_group_delay_json) = measure(|| {
        serde_json::from_slice::<HashMap<String, u32>>(&group_delay_bytes)
            .expect("parse group delay")
    });
    let merge = last_full.as_ref().map(|full| {
        let (merged, stat) = measure(|| {
            let mut map: HashMap<String, u32> = HashMap::with_capacity(full.results.len());
            for result in &full.results {
                map.insert(result.name.clone(), result.delay);
            }
            map
        });
        (merged.len() == full.results.len(), stat)
    });
    let (merge_ok, merge_stat) = merge.unwrap_or((false, timing_stats(0, 0)));
    let serial_wall_ns = per_node["loop"]["wall"]["mean_ns"].as_f64().unwrap_or(0.0);
    let concurrent_wall_ns = per_node_concurrent["loop"]["wall"]["mean_ns"]
        .as_f64()
        .unwrap_or(0.0);
    let batch_wall_ns = batch["wall"]["mean_ns"].as_f64().unwrap_or(0.0);
    let attribution = json!({
        "old_client_concurrency": DELAY_CLIENT_CONCURRENCY,
        "serial_baseline_wall_ns": serial_wall_ns,
        "concurrent_baseline_wall_ns": concurrent_wall_ns,
        "batch_wall_ns": batch_wall_ns,
        "concurrency_gain_x": if concurrent_wall_ns > 0.0 { serial_wall_ns / concurrent_wall_ns } else { 0.0 },
        "algorithm_gain_x": if batch_wall_ns > 0.0 { concurrent_wall_ns / batch_wall_ns } else { 0.0 },
        "total_gain_vs_serial_x": if batch_wall_ns > 0.0 { serial_wall_ns / batch_wall_ns } else { 0.0 },
    });
    Ok(json!({
        "case": "delay",
        "nodes": nodes,
        "evidence": format!("end-to-end through po0_core public Core API against mock mihomo child process (Unix socket; request counts from /__bench/stats): batch = Core::start_delay_test + Core::delay_test_status(cursor) polling driven by Listener Change::DelayTest events; per_node = old Core::test_node_delay serial loop; per_node_concurrent = old Core::test_node_delay with {DELAY_CLIENT_CONCURRENCY} worker threads (old client equal concurrency); group = old Core::test_delay(PROXY) group path; inline_node = old test_node_delay(Inline Node); inline_batch = new batch path for one config-only node; local microbenchmarks on {nodes}-node fixtures in-process (parse_providers_json/provider_of_nodes/parse_providers/parse_proxies_json/parse_group_delay_json/merge_snapshot_results); process CPU via CLOCK_PROCESS_CPUTIME_ID"),
        "batch": batch,
        "per_node": per_node,
        "per_node_concurrent": per_node_concurrent,
        "attribution": attribution,
        "group": group,
        "inline_node": inline_node,
        "inline_batch": inline_batch,
        "warm_nodes": warm_nodes,
        "local": {
            "providers_json_bytes": providers_bytes.len(),
            "proxies_json_bytes": proxies_bytes.len(),
            "group_delay_json_bytes": group_delay_bytes.len(),
            "parse_providers_json": stats_json(&[parse_providers_json]),
            "provider_of_nodes": stats_json(&[provider_of_nodes]),
            "provider_of_found": found,
            "parse_providers": stats_json(&[parse_providers_stat]),
            "parse_providers_count": parsed_providers.len(),
            "parse_proxies_json": stats_json(&[parse_proxies_json]),
            "parse_group_delay_json": stats_json(&[parse_group_delay_json]),
            "parse_group_delay_count": parsed_group_delay.len(),
            "merge_snapshot_results": stats_json(&[merge_stat]),
            "merge_snapshot_ok": merge_ok,
        },
        "loadavg": loadavg(),
    }))
}

fn case_delay_slow(args: &Args) -> Result<Value, Box<dyn std::error::Error>> {
    if let Some(skipped) = non_linux_core_skip("delay_slow") {
        return Ok(skipped);
    }
    let nodes = args.number("nodes", 36);
    let delay_ms = args.number("delay_ms", 30);
    let reps = args.number("reps", 3);
    let harness = Harness::start_with(nodes, "provider", delay_ms as u64)?;
    let events = harness.attach_events();
    let names: Vec<String> = (0..nodes).map(node_name).collect();
    let _ = run_batch(&harness, &events, &names[..1], 1)?;
    let mut batch_runs = Vec::with_capacity(reps);
    for _ in 0..reps {
        batch_runs.push(run_batch(&harness, &events, &names, nodes)?);
    }
    let batch = batch_runs_json(&batch_runs, nodes);
    let max_in_flight = batch["max_in_flight"].as_u64().unwrap_or(0);
    let per_node = measure_per_node(&harness, &events, &names)?;
    events.clear();
    harness.reset_stats()?;
    let batch_cancel = harness.core.start_delay_test(names.clone())?;
    events
        .wait_delay(0, Duration::from_secs(5))
        .ok_or("timed out waiting for cancel first event")?;
    let t0 = Instant::now();
    harness.core.cancel_delay_test(batch_cancel.id);
    let cancel_call_ns = t0.elapsed().as_nanos() as u64;
    let snapshot = harness.core.delay_test_status(batch_cancel.id, 0);
    let events_after_cancel = events.delay_count();
    std::thread::sleep(Duration::from_millis(200));
    let later = harness.core.delay_test_status(batch_cancel.id, 0);
    let events_later = events.delay_count();
    let cancel = json!({
        "id": batch_cancel.id,
        "cancel_call_ns": cancel_call_ns,
        "state_after_cancel": format!("{:?}", snapshot.state),
        "state_later": format!("{:?}", later.state),
        "done_after_cancel": snapshot.done,
        "done_later": later.done,
        "events_after_cancel": events_after_cancel,
        "events_later": events_later,
        "cancelled_ok": snapshot.state == po0_core::DelayTestState::Cancelled
            && later.state == po0_core::DelayTestState::Cancelled
            && events_later == events_after_cancel,
    });
    Ok(json!({
        "case": "delay_slow",
        "nodes": nodes,
        "healthcheck_delay_ms": delay_ms,
        "evidence": "end-to-end Core::start_delay_test + delay_test_status against mock mihomo child process with healthcheck_delay_ms mock latency (in_flight/max_in_flight from /__bench/stats); per_node = old Core::test_node_delay loop; cancel = start_delay_test then cancel_delay_test after first Change::DelayTest event, then 200ms observation; process CPU via CLOCK_PROCESS_CPUTIME_ID",
        "batch": batch,
        "concurrency_cap_ok": max_in_flight <= 6,
        "concurrency_cap_reached": max_in_flight == 6,
        "per_node": per_node,
        "cancel": cancel,
        "loadavg": loadavg(),
    }))
}

fn spawn_case(name: &str, extra: &[&str], out_dir: &Path) -> Value {
    let exe = std::env::current_exe().expect("current exe");
    let out = out_dir.join(format!("{name}.json"));
    let _ = std::fs::remove_file(&out);
    let mut command = Command::new(&exe);
    command.arg("--case").arg(name).arg("--out").arg(&out);
    for arg in extra {
        command.arg(arg);
    }
    match command.output() {
        Ok(output) if output.status.success() => std::fs::read_to_string(&out)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .unwrap_or_else(|| json!({"case": name, "error": "result file missing"})),
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let tail = stderr
                .lines()
                .rev()
                .take(12)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join("\n");
            json!({"case": name, "error": format!("exit {:?}: {tail}", output.status.code())})
        }
        Err(error) => json!({"case": name, "error": format!("spawn failed: {error}")}),
    }
}

fn git_output(args: &[&str]) -> String {
    Command::new("git")
        .args(args)
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default()
}

fn run_all(args: &Args) -> Result<(), Box<dyn std::error::Error>> {
    if non_linux_core_skip("all").is_some() {
        return Ok(());
    }
    let out_dir = std::env::temp_dir().join(format!("po0-bench-out-{}", util::random_id()));
    std::fs::create_dir_all(&out_dir)?;
    let load_start = loadavg();
    let cpus = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(0);
    let command_line: Vec<String> = std::env::args().collect();
    let git_head = git_output(&["rev-parse", "--short", "HEAD"]);
    let git_branch = git_output(&["rev-parse", "--abbrev-ref", "HEAD"]);
    let rustc = Command::new("rustc")
        .arg("--version")
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default();
    let started = util::now();
    let logs = spawn_case("logs", &[], &out_dir);
    let connections = spawn_case("connections", &[], &out_dir);
    let mut groups = Vec::new();
    for &nodes in &[100usize, 500, 1000, 2000, 4000] {
        for style in ["provider", "inline"] {
            let n = nodes.to_string();
            groups.push(spawn_case(
                "groups",
                &["--nodes", &n, "--style", style],
                &out_dir,
            ));
        }
    }
    let config_case = spawn_case("config", &[], &out_dir);
    let reload = spawn_case("reload", &[], &out_dir);
    let mut delays = Vec::new();
    for &nodes in &[100usize, 500, 1000, 2000, 4000] {
        let n = nodes.to_string();
        delays.push(spawn_case("delay", &["--nodes", &n], &out_dir));
    }
    let delay_slow = spawn_case("delay_slow", &[], &out_dir);
    let load_end = loadavg();
    let report = json!({
        "meta": {
            "started_at": started,
            "command": command_line,
            "cpus": cpus,
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "rustc": rustc,
            "git_head": git_head,
            "git_branch": git_branch,
            "loadavg_start": load_start,
            "loadavg_end": load_end,
            "note": "release profile; each case runs in a fresh subprocess; alloc counters count main-thread allocations only (global allocator with thread-local tracking); multi-threaded paths (delay batch, logs Monitor::watch) report CLOCK_PROCESS_CPUTIME_ID; mock mihomo is this binary acting as a controller child process; timing uses std::time::Instant",
        },
        "logs": logs,
        "connections": connections,
        "groups": groups,
        "config": config_case,
        "reload": reload,
        "delay": delays,
        "delay_slow": delay_slow,
    });
    let out_path = args
        .get("out")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/control_plane_bench_results.json"));
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&out_path, serde_json::to_vec_pretty(&report)?)?;
    let _ = std::fs::remove_dir_all(&out_dir);
    print_summary(&report);
    println!("results written to {}", out_path.display());
    Ok(())
}

fn num(v: &Value, path: &[&str]) -> f64 {
    let mut current = v;
    for (depth, key) in path.iter().enumerate() {
        match current.get(*key) {
            Some(next) => current = next,
            None => panic!("missing required field: {}", path[..=depth].join(".")),
        }
    }
    current.as_f64().unwrap_or_else(|| {
        panic!(
            "required field is not a number: {} = {current}",
            path.join(".")
        )
    })
}

fn ms(v: &Value, path: &[&str]) -> f64 {
    num(v, path) / 1_000_000.0
}

fn print_summary(report: &Value) {
    let meta = &report["meta"];
    println!("== control_plane_bench ==");
    println!(
        "cpus={} os={} arch={} rustc={} git={} branch={} load_start={} load_end={}",
        meta["cpus"],
        meta["os"],
        meta["arch"],
        meta["rustc"],
        meta["git_head"],
        meta["git_branch"],
        meta["loadavg_start"],
        meta["loadavg_end"],
    );
    let logs = &report["logs"];
    if logs.get("error").is_some() {
        println!("logs: ERROR {}", logs["error"]);
    } else {
        println!(
            "-- logs production watch (Monitor::watch: Controller::stream + parse_log + cap-500 VecDeque, background threads) --"
        );
        if let Some(results) = logs["watch_results"].as_array() {
            for r in results {
                println!(
                    "lines={:>5} mode={:<9} wall_ms p50={:7.2} p95={:7.2} mean={:7.2} proc_cpu_ms p50={:7.2} ns/line={:6.1} retained={} content_ok={} invalid={}",
                    r["lines"],
                    r["chunk_mode"],
                    ms(r, &["summary", "wall", "p50_ns"]),
                    ms(r, &["summary", "wall", "p95_ns"]),
                    ms(r, &["summary", "wall", "mean_ns"]),
                    ms(r, &["summary", "cpu", "p50_ns"]),
                    num(r, &["wall_per_line_ns_mean"]),
                    r["logs_retained"],
                    r["content_ok"],
                    r["invalid"],
                );
            }
        }
        println!(
            "-- logs legacy closure (old baseline: Controller::stream + serde_json::Value parse, main thread) --"
        );
        if let Some(results) = logs["legacy_results"].as_array() {
            for r in results {
                println!(
                    "lines={:>5} mode={:<9} wall_ms p50={:7.2} p95={:7.2} mean={:7.2} cpu_ms p50={:7.2} ns/line={:6.1} alloc/line={:6.1} bytes/line={:7.1}",
                    r["lines"],
                    r["chunk_mode"],
                    ms(r, &["summary", "wall", "p50_ns"]),
                    ms(r, &["summary", "wall", "p95_ns"]),
                    ms(r, &["summary", "wall", "mean_ns"]),
                    ms(r, &["summary", "cpu", "p50_ns"]),
                    num(r, &["wall_per_line_ns_mean"]),
                    num(r, &["alloc_calls_per_line_mean"]),
                    num(r, &["alloc_bytes_per_line_mean"]),
                );
            }
        }
        println!("-- logs parse only (production parse_log vs legacy Value parse, main thread) --");
        if let Some(results) = logs["parse_results"].as_array() {
            for r in results {
                println!(
                    "lines={:>5} production_parse_log ns/line={:6.1} alloc/line={:6.1} ok={} | legacy_value_parse ns/line={:6.1} alloc/line={:6.1} ok={}",
                    r["lines"],
                    num(r, &["production_parse_log", "wall_per_line_ns_mean"]),
                    num(r, &["production_parse_log", "alloc_calls_per_line_mean"]),
                    r["production_parse_log"]["content_ok"],
                    num(r, &["legacy_value_parse", "wall_per_line_ns_mean"]),
                    num(r, &["legacy_value_parse", "alloc_calls_per_line_mean"]),
                    r["legacy_value_parse"]["content_ok"],
                );
            }
        }
        println!("-- logs raw stream counts (Controller::stream only, main thread) --");
        if let Some(results) = logs["raw_results"].as_array() {
            for r in results {
                println!(
                    "lines={:>5} mode={:<9} wall_ms p50={:7.2} ns/line={:6.1} processed={}",
                    r["lines"],
                    r["chunk_mode"],
                    ms(r, &["summary", "wall", "p50_ns"]),
                    num(r, &["wall_per_line_ns_mean"]),
                    r["lines_processed"],
                );
            }
        }
    }

    let conns = &report["connections"];
    if conns.get("error").is_some() {
        println!("connections: ERROR {}", conns["error"]);
    } else {
        println!("-- connections (Monitor::poll, update vs churn) --");
        if let Some(results) = conns["results"].as_array() {
            for r in results {
                println!(
                    "active={:>5} update_ms p50={:7.3} p95={:7.3} cpu_ms={:7.3} alloc={:7.0} | churn_ms p50={:7.3} p95={:7.3} cpu_ms={:7.3} alloc={:7.0} | history={:>4} retained_conn={:>8} retained_hist={:>8}",
                    r["connections"],
                    ms(r, &["update", "wall", "p50_ns"]),
                    ms(r, &["update", "wall", "p95_ns"]),
                    ms(r, &["update", "cpu", "p50_ns"]),
                    num(r, &["update", "alloc_calls", "mean_ns"]),
                    ms(r, &["churn", "wall", "p50_ns"]),
                    ms(r, &["churn", "wall", "p95_ns"]),
                    ms(r, &["churn", "cpu", "p50_ns"]),
                    num(r, &["churn", "alloc_calls", "mean_ns"]),
                    r["requests_items_after_churn"],
                    num(r, &["retained_bytes_churn", "connections"]),
                    num(r, &["retained_bytes_churn", "requests_history"]),
                );
            }
        }
    }
    println!("-- groups / providers (Core::groups, Core::providers vs mock child) --");
    if let Some(results) = report["groups"].as_array() {
        for r in results {
            if r.get("error").is_some() {
                println!(
                    "nodes={} style={} ERROR {}",
                    r["nodes"], r["style"], r["error"]
                );
                continue;
            }
            println!(
                "nodes={:>5} style={:<8} start_ms={:7.1} groups_ms p50={:7.3} mean={:7.3} alloc={:7.0} req/call={:3.1} | providers_ms p50={:7.3} alloc={:6.0} req/call={:3.1} | rss_kb start={} groups={} providers={} hwm={} threads={}",
                r["nodes"],
                r["style"],
                num(r, &["start_ms"]),
                ms(r, &["groups_call", "summary", "wall", "p50_ns"]),
                ms(r, &["groups_call", "summary", "wall", "mean_ns"]),
                num(r, &["groups_call", "summary", "alloc_calls", "mean_ns"]),
                num(r, &["groups_call", "requests_per_call"]),
                ms(r, &["providers_call", "summary", "wall", "p50_ns"]),
                num(r, &["providers_call", "summary", "alloc_calls", "mean_ns"]),
                num(r, &["providers_call", "requests_per_call"]),
                r["memory"]["rss_kb_after_start"],
                r["memory"]["rss_kb_after_groups"],
                r["memory"]["rss_kb_after_providers"],
                r["memory"]["hwm_kb_after_providers"],
                r["memory"]["threads_after"],
            );
        }
    }
    let config_case = &report["config"];
    if config_case.get("error").is_some() {
        println!("config: ERROR {}", config_case["error"]);
    } else {
        println!("-- config render (Core::preview_config / config::render) --");
        if let Some(results) = config_case["results"].as_array() {
            for r in results {
                println!(
                    "nodes={:>5} base_bytes={:>8} preview_ms p50={:7.2} bytes={:>8} alloc={:7.0} | render_ms p50={:7.2} bytes={:>8} alloc={:7.0} | rss_after={} hwm={}",
                    r["nodes"],
                    r["base_bytes"],
                    ms(r, &["preview_config", "summary", "wall", "p50_ns"]),
                    r["preview_config"]["rendered_bytes"][0],
                    num(r, &["preview_config", "summary", "alloc_calls", "mean_ns"]),
                    ms(r, &["direct_render", "summary", "wall", "p50_ns"]),
                    r["direct_render"]["rendered_bytes"][0],
                    num(r, &["direct_render", "summary", "alloc_calls", "mean_ns"]),
                    r["rss_kb"]["after_render"],
                    r["rss_kb"]["hwm"],
                );
            }
        }
    }
    let reload = &report["reload"];
    if reload.get("error").is_some() {
        println!("reload: ERROR {}", reload["error"]);
    } else {
        println!("-- reload (Core::set_engine_options ipv6 toggle, 4000 nodes) --");
        println!(
            "nodes={} rendered_bytes={} wall_ms p50={:7.2} p95={:7.2} mean={:7.2} cpu_ms p50={:7.2} alloc={:7.0} req/reload={:3.1}",
            reload["nodes"],
            reload["rendered_config_bytes"],
            ms(reload, &["summary", "wall", "p50_ns"]),
            ms(reload, &["summary", "wall", "p95_ns"]),
            ms(reload, &["summary", "wall", "mean_ns"]),
            ms(reload, &["summary", "cpu", "p50_ns"]),
            num(reload, &["summary", "alloc_calls", "mean_ns"]),
            num(reload, &["requests_per_reload", "total"]),
        );
    }
    if let Some(delays) = report["delay"].as_array() {
        println!("-- delay test path (po0_core public API vs mock child) --");
        for d in delays {
            if d.get("error").is_some() {
                println!("delay: ERROR {}", d["error"]);
                continue;
            }
            println!(
                "nodes={:>5} batch: wall_ms p50={:7.2} p95={:7.2} mean={:7.2} proc_cpu_ms p50={:7.2} first_event_ms p50={:7.2} events={} snapshot_bytes p50={:.0} inc_bytes p50={:.0} req/batch={:.1} max_inflight={} ok={}",
                d["nodes"],
                ms(d, &["batch", "wall", "p50_ns"]),
                ms(d, &["batch", "wall", "p95_ns"]),
                ms(d, &["batch", "wall", "mean_ns"]),
                ms(d, &["batch", "process_cpu", "p50_ns"]),
                ms(d, &["batch", "first_result_event_ns", "p50_ns"]),
                d["batch"]["events"]["delay_test"],
                num(d, &["batch", "snapshot_bytes", "p50_ns"]),
                num(d, &["batch", "incremental_snapshot_bytes", "p50_ns"]),
                num(d, &["batch", "requests_per_batch", "path_total"]),
                d["batch"]["max_in_flight"],
                d["batch"]["requests_ok"].as_bool().unwrap_or(false)
                    && d["batch"]["merged_ok"].as_bool().unwrap_or(false),
            );
            println!(
                "          per-node serial: total_ms={:8.1} p50_us={:6.1} p95_us={:6.1} req/node={:4.1} | group: p50_ms={:7.2} req/batch={:3.1} | inline: batch p50_ms={:7.2} per-node p50_ms={:7.2}",
                ms(d, &["per_node", "loop", "wall", "mean_ns"]),
                num(d, &["per_node", "per_call_ns", "p50_ns"]) / 1000.0,
                num(d, &["per_node", "per_call_ns", "p95_ns"]) / 1000.0,
                num(d, &["per_node", "requests_per_node", "path_total"]),
                ms(d, &["group", "summary", "wall", "p50_ns"]),
                num(d, &["group", "requests_per_batch", "path_total"]),
                ms(d, &["inline_batch", "wall", "p50_ns"]),
                ms(d, &["inline_node", "loop", "wall", "mean_ns"]),
            );
            println!(
                "          per-node concurrent ({} workers): total_ms={:8.1} p50_us={:6.1} p95_us={:6.1} req/node={:4.1} | gains: concurrency={:.2}x algorithm={:.2}x total={:.2}x",
                num(d, &["attribution", "old_client_concurrency"]) as usize,
                ms(d, &["per_node_concurrent", "loop", "wall", "mean_ns"]),
                num(d, &["per_node_concurrent", "per_call_ns", "p50_ns"]) / 1000.0,
                num(d, &["per_node_concurrent", "per_call_ns", "p95_ns"]) / 1000.0,
                num(
                    d,
                    &["per_node_concurrent", "requests_per_node", "path_total"]
                ),
                num(d, &["attribution", "concurrency_gain_x"]),
                num(d, &["attribution", "algorithm_gain_x"]),
                num(d, &["attribution", "total_gain_vs_serial_x"]),
            );
            println!(
                "          local {} nodes: parse_providers_json_ms={:7.2} provider_of_nodes_ms={:7.2} parse_providers_ms={:7.2} parse_proxies_json_ms={:7.2} parse_group_delay_json_ms={:7.2} merge_snapshot_ms={:7.2}",
                d["nodes"],
                ms(d, &["local", "parse_providers_json", "wall", "mean_ns"]),
                ms(d, &["local", "provider_of_nodes", "wall", "mean_ns"]),
                ms(d, &["local", "parse_providers", "wall", "mean_ns"]),
                ms(d, &["local", "parse_proxies_json", "wall", "mean_ns"]),
                ms(d, &["local", "parse_group_delay_json", "wall", "mean_ns"]),
                ms(d, &["local", "merge_snapshot_results", "wall", "mean_ns"]),
            );
        }
    }
    let slow = &report["delay_slow"];
    if slow.get("error").is_some() {
        println!("delay_slow: ERROR {}", slow["error"]);
    } else {
        println!(
            "delay_slow nodes={} delay_ms={} batch: wall_ms p50={:7.1} proc_cpu_ms p50={:7.1} first_event_ms p50={:7.1} max_inflight={} cap_ok={} cap_reached={} events={} | per-node: total_ms={:8.1} max_inflight={} | cancel: call_us={:6.1} state={} ok={}",
            slow["nodes"],
            slow["healthcheck_delay_ms"],
            ms(slow, &["batch", "wall", "p50_ns"]),
            ms(slow, &["batch", "process_cpu", "p50_ns"]),
            ms(slow, &["batch", "first_result_event_ns", "p50_ns"]),
            slow["batch"]["max_in_flight"],
            slow["concurrency_cap_ok"],
            slow["concurrency_cap_reached"],
            slow["batch"]["events"]["delay_test"],
            ms(slow, &["per_node", "loop", "wall", "mean_ns"]),
            slow["per_node"]["max_in_flight"],
            num(slow, &["cancel", "cancel_call_ns"]) / 1000.0,
            slow["cancel"]["state_after_cancel"],
            slow["cancel"]["cancelled_ok"],
        );
    }
}

pub(super) fn main() {
    let raw: Vec<String> = std::env::args().collect();
    if raw.iter().any(|arg| arg == "-d") && raw.iter().any(|arg| arg == "-f") {
        run_mock(&raw);
    }
    let args = Args::parse();
    if let Some(case) = args.get("case") {
        let result = match case {
            "logs" => case_logs(&args),
            "connections" => case_connections(&args),
            "groups" => case_groups(&args),
            "config" => case_config(&args),
            "reload" => case_reload(&args),
            "delay" => case_delay(&args),
            "delay_slow" => case_delay_slow(&args),
            other => Err(format!("unknown case: {other}").into()),
        };
        let value = match result {
            Ok(value) => value,
            Err(error) => {
                eprintln!("case {case} failed: {error}");
                std::process::exit(1);
            }
        };
        let text = serde_json::to_vec_pretty(&value).expect("json");
        if let Some(out) = args.get("out") {
            std::fs::write(out, &text).expect("write result");
        } else {
            println!("{}", String::from_utf8_lossy(&text));
        }
        return;
    }
    if let Err(error) = run_all(&args) {
        eprintln!("bench failed: {error}");
        std::process::exit(1);
    }
}
