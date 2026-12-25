mod client;
mod route;
mod transport;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::logfile;
use crate::model::{
    WhitelistEntry, WhitelistKind, WhitelistOutcome, WhitelistResult, WhitelistState,
};
use crate::settings::{EntryRecord, WhitelistSettings};
use crate::util;
use client::Client;
pub(crate) use route::RequestRoute;
use transport::Transport;

const PO0_PREFIX: &str = "pgnfw_";
const PO0_API_PATH: &str = "/api/firewall/";
const GGY_REQUEST: &str = "https://www.guguyun.com/f/whitelist";
const PO0_INTERVAL: Duration = Duration::from_secs(5);
const GGY_INTERVAL: Duration = Duration::from_secs(11);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const PIGGYBACK_WINDOW: Duration = Duration::from_secs(30);
const COALESCE_WINDOW: Duration = Duration::from_secs(1);
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const FAILURE_TRIGGER_COOLDOWN: Duration = Duration::from_secs(15);
pub const DEFAULT_INTERVAL_SECS: u32 = 5;
const BAD_SLOT: &str = "slot must be 0, 1, 2, 3, or 4";

/// A po0 or ggy key. `value` is always the key alone — never a URL. `slot` is only set for po0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Secret {
    pub kind: WhitelistKind,
    pub value: String,
    pub slot: Option<u8>,
}

impl Secret {
    pub fn new(value: &str) -> Option<Self> {
        parse_one(value.trim()).unwrap_or_default()
    }

    /// Stored rows may still hold a full URL until migration; `kind` unlocks a bare ggy key.
    pub fn from_stored(value: &str, kind: Option<WhitelistKind>) -> Option<Self> {
        let value = value.trim();
        if let Ok(Some(secret)) = parse_one(value) {
            return Some(secret);
        }
        match kind {
            Some(WhitelistKind::Ggy) if is_bare_key(value) => Some(Self {
                kind: WhitelistKind::Ggy,
                value: value.to_owned(),
                slot: None,
            }),
            Some(WhitelistKind::Po0) if is_po0_token(value) => Some(Self {
                kind: WhitelistKind::Po0,
                value: value.to_owned(),
                slot: None,
            }),
            _ => None,
        }
    }

    pub fn request_url(&self) -> String {
        match self.kind {
            WhitelistKind::Po0 => format!(
                "https://{}{PO0_API_PATH}{}",
                crate::config::PO0_HOST,
                crate::util::encode_component(&self.value)
            ),
            WhitelistKind::Ggy => ggy_request_url(&self.value),
        }
    }

    pub fn label(&self) -> String {
        let head: String = self.value.chars().take(12).collect();
        format!("{head}…")
    }

    pub fn redact(&self, text: &str) -> String {
        let label = self.label();
        let encoded = crate::util::encode_component(&self.value);
        let mut lowercase_hex = String::with_capacity(encoded.len());
        let mut chars = encoded.chars();
        while let Some(ch) = chars.next() {
            lowercase_hex.push(ch);
            if ch == '%' {
                for _ in 0..2 {
                    if let Some(digit) = chars.next() {
                        lowercase_hex.push(digit.to_ascii_lowercase());
                    }
                }
            }
        }
        text.replace(&encoded, &label)
            .replace(&lowercase_hex, &label)
            .replace(&self.value, &label)
    }
}

pub fn ggy_request_url(key: &str) -> String {
    format!("{GGY_REQUEST}?token={}", crate::util::encode_component(key))
}

fn is_po0_token(value: &str) -> bool {
    value.len() > PO0_PREFIX.len()
        && value.starts_with(PO0_PREFIX)
        && !value.contains(|c: char| c.is_whitespace() || ",|;、@".contains(c))
}

fn is_bare_key(value: &str) -> bool {
    !value.is_empty()
        && !value.contains(char::is_whitespace)
        && !value.contains("://")
        && !value.contains(['?', '#', '/', '\\'])
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn slot_from_query(query: &str) -> Result<Option<u8>, &'static str> {
    let mut slot = None;
    for pair in query.split('&') {
        let Some(raw) = pair.strip_prefix("slot=") else {
            continue;
        };
        let raw = raw.split('#').next().unwrap_or(raw);
        if raw.len() == 1
            && let Some(digit) = raw.as_bytes().first()
            && digit.is_ascii_digit()
        {
            let value = *digit - b'0';
            if value <= 4 {
                slot = Some(value);
                continue;
            }
        }
        return Err(BAD_SLOT);
    }
    Ok(slot)
}

fn parse_po0_url(value: &str) -> Result<Option<Secret>, &'static str> {
    if value.contains(char::is_whitespace) {
        return Ok(None);
    }
    let rest = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"));
    let Some(rest) = rest else {
        return Ok(None);
    };
    let Some(idx) = rest.find(PO0_API_PATH) else {
        return Ok(None);
    };
    let after = &rest[idx + PO0_API_PATH.len()..];
    let (path, query) = match after.split_once('?') {
        Some((path, query)) => (path, Some(query.split('#').next().unwrap_or(query))),
        None => (after.split('#').next().unwrap_or(after), None),
    };
    let token = path
        .strip_suffix("/add")
        .unwrap_or(path)
        .trim_end_matches('/');
    if token.is_empty() {
        return Ok(None);
    }
    let token = percent_decode(token).unwrap_or_else(|| token.to_owned());
    if !is_po0_token(&token) {
        return Ok(None);
    }
    Ok(Some(Secret {
        kind: WhitelistKind::Po0,
        value: token,
        slot: query.map(slot_from_query).transpose()?.flatten(),
    }))
}

fn ggy_key_from_url(value: &str) -> Option<String> {
    if value.contains(char::is_whitespace) {
        return None;
    }
    let rest = value.strip_prefix("https://")?;
    let (authority, tail) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let host = authority
        .rsplit('@')
        .next()?
        .split(':')
        .next()?
        .to_ascii_lowercase();
    if host != "guguyun.com" && !host.ends_with(".guguyun.com") {
        return None;
    }
    let query = tail.split_once('?')?.1.split('#').next()?;
    let raw = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("token="))
        .filter(|token| !token.is_empty())?;
    let key = percent_decode(raw).unwrap_or_else(|| raw.to_owned());
    is_bare_key(&key).then_some(key)
}

fn parts(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || ",|;、".contains(c))
        .filter(|part| !part.is_empty())
}

/// A single `@0` to `@4` is a slot. Any other all-digit suffix is rejected. A note is dropped.
fn po0_token(part: &str) -> Result<(String, Option<u8>), &'static str> {
    let Some((head, suffix)) = part.split_once('@') else {
        return Ok((part.to_owned(), None));
    };
    if let Some(digit) = suffix.as_bytes().first()
        && suffix.len() == 1
        && digit.is_ascii_digit()
    {
        let slot = *digit - b'0';
        if slot <= 4 {
            return Ok((head.to_owned(), Some(slot)));
        }
    }
    if !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(BAD_SLOT);
    }
    Ok((head.to_owned(), None))
}

fn push_unique(secrets: &mut Vec<Secret>, secret: Secret) {
    if !secrets
        .iter()
        .any(|kept| kept.kind == secret.kind && kept.value == secret.value)
    {
        secrets.push(secret);
    }
}

fn parse_one(part: &str) -> Result<Option<Secret>, &'static str> {
    if let Some(secret) = parse_po0_url(part)? {
        return Ok(Some(secret));
    }
    let po0_head = part.split_once('@').map_or(part, |(head, _)| head);
    if po0_head.starts_with(PO0_PREFIX) {
        let (value, slot) = po0_token(part)?;
        if !is_po0_token(&value) {
            return Ok(None);
        }
        return Ok(Some(Secret {
            kind: WhitelistKind::Po0,
            value,
            slot,
        }));
    }
    if let Some(key) = ggy_key_from_url(part) {
        return Ok(Some(Secret {
            kind: WhitelistKind::Ggy,
            value: key,
            slot: None,
        }));
    }
    Ok(None)
}

/// Splits pasted text into po0 / ggy keys. URLs are reduced to the key. `pgnfw_…@N` keeps slot N.
pub fn parse_secrets(text: &str) -> Result<Vec<Secret>, &'static str> {
    let mut secrets = Vec::new();
    for part in parts(text) {
        if let Some(secret) = parse_one(part)? {
            push_unique(&mut secrets, secret);
        }
    }
    Ok(secrets)
}

/// Flutter import drops every `@suffix`, including a real slot. ADR 0007 still applies there.
pub fn parse_secrets_ignoring_slots(text: &str) -> Vec<Secret> {
    let mut secrets = Vec::new();
    for part in parts(text) {
        let part = if part
            .split_once('@')
            .is_some_and(|(head, _)| head.starts_with(PO0_PREFIX))
        {
            part.split('@').next().unwrap_or(part)
        } else {
            part
        };
        if let Ok(Some(mut secret)) = parse_one(part) {
            secret.slot = None;
            push_unique(&mut secrets, secret);
        }
    }
    secrets
}

/// Rewrite stored URLs to keys and fill `kind`. Returns whether anything changed.
pub fn normalize_settings(settings: &mut WhitelistSettings) -> bool {
    let mut changed = false;
    for entry in &mut settings.entries {
        let Some(secret) = Secret::from_stored(&entry.value, Some(entry.kind)) else {
            continue;
        };
        if entry.value != secret.value || entry.kind != secret.kind {
            entry.value = secret.value;
            entry.kind = secret.kind;
            changed = true;
        }
        if secret.kind == WhitelistKind::Ggy {
            if entry.slot.take().is_some() {
                changed = true;
            }
        } else if entry.slot.is_none()
            && let Some(slot) = secret.slot
        {
            entry.slot = Some(slot);
            changed = true;
        }
    }
    changed
}

pub fn checked_slot(slot: Option<u8>) -> Result<Option<u8>, &'static str> {
    if slot.is_some_and(|slot| slot > 4) {
        Err(BAD_SLOT)
    } else {
        Ok(slot)
    }
}

pub fn clamp_interval(secs: u32) -> u32 {
    secs.clamp(1, 3600)
}

pub fn entry_interval(entry: &EntryRecord) -> Duration {
    Duration::from_secs(u64::from(clamp_interval(entry.interval_secs)))
}

pub fn next_delay(failures: u32, interval: Duration) -> Duration {
    if failures == 0 {
        return interval;
    }
    let backoff = interval * (1 << failures.min(5));
    backoff.min(interval.max(MAX_BACKOFF))
}

type RouteFn = Box<dyn Fn() -> RequestRoute + Send + Sync>;
type NotifyFn = Box<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
    #[cfg(test)]
    transitions: AtomicUsize,
}

#[derive(Default)]
struct GateState {
    epoch: u64,
    active: usize,
    transitioning: bool,
}

pub(crate) struct InFlight<'a> {
    gate: &'a Gate,
    epoch: u64,
}

impl InFlight<'_> {
    fn epoch(&self) -> u64 {
        self.epoch
    }

    fn cancelled(&self) -> bool {
        lock(&self.gate.state).epoch != self.epoch
    }

    fn wait(&self, duration: Duration) -> bool {
        let deadline = Instant::now() + duration;
        let mut state = lock(&self.gate.state);
        loop {
            if state.epoch != self.epoch {
                return true;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            state = self
                .gate
                .changed
                .wait_timeout(state, remaining)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        let mut state = lock(&self.gate.state);
        state.active -= 1;
        if state.active == 0 {
            self.gate.changed.notify_all();
        }
    }
}

impl Gate {
    fn enter(&self) -> InFlight<'_> {
        let mut state = lock(&self.state);
        while state.transitioning {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        state.active += 1;
        InFlight {
            gate: self,
            epoch: state.epoch,
        }
    }

    fn begin(&self) -> u64 {
        let mut state = lock(&self.state);
        while state.transitioning {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        state.transitioning = true;
        state.epoch += 1;
        #[cfg(test)]
        self.transitions.fetch_add(1, Ordering::SeqCst);
        let epoch = state.epoch;
        self.changed.notify_all();
        epoch
    }
}

pub(crate) struct TransitionGuard<'a> {
    shared: &'a Shared,
}

impl Drop for TransitionGuard<'_> {
    fn drop(&mut self) {
        let mut state = lock(&self.shared.gate.state);
        state.transitioning = false;
        self.shared.gate.changed.notify_all();
    }
}

struct Shared {
    settings: Mutex<WhitelistSettings>,
    results: Mutex<HashMap<String, WhitelistResult>>,
    results_path: PathBuf,
    smart_power: bool,
    active: AtomicBool,
    suspended: AtomicBool,
    engine_running: AtomicBool,
    stopped: AtomicBool,
    traffic_until: Mutex<Option<Instant>>,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    last_failure_trigger: Mutex<Option<Instant>>,
    transport: Transport,
    gate: Gate,
    route: RouteFn,
    notify: NotifyFn,
}

impl Shared {
    fn with_route<T>(&self, request: impl FnOnce(RequestRoute, &InFlight<'_>) -> T) -> T {
        let in_flight = self.gate.enter();
        request((self.route)(), &in_flight)
    }

    fn begin_transition(&self) -> TransitionGuard<'_> {
        let epoch = self.gate.begin();
        self.transport.cancel(epoch);
        let mut state = lock(&self.gate.state);
        while state.active > 0 {
            state = self
                .gate
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        drop(state);
        TransitionGuard { shared: self }
    }

    fn can_piggyback_poll(&self, now: Instant) -> bool {
        if !self.smart_power {
            return true;
        }
        if !self.engine_running.load(Ordering::Relaxed) {
            return false;
        }
        lock(&self.traffic_until).is_some_and(|until| now < until)
    }
}

struct Lane {
    kind: WhitelistKind,
    interval: Duration,
    wake: Mutex<Wake>,
    signal: Condvar,
}

#[derive(Default)]
struct Wake {
    pending: bool,
    reset_failures: bool,
    traffic_hint: bool,
    failure_hint: bool,
}

/// Keeps the current exit whitelisted for as long as the app runs, whether or not the proxy
/// is started. Each po0 entry waits its own `interval_secs` (ADR 0023). Every ggy entry waits
/// 11 s on one shared lane (ADR 0013). The two kinds use separate threads.
pub struct Whitelist {
    shared: Arc<Shared>,
    lanes: [Arc<Lane>; 2],
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Whitelist {
    #[cfg(test)]
    pub fn start(
        settings: WhitelistSettings,
        results_path: PathBuf,
        route: RouteFn,
        notify: NotifyFn,
    ) -> Self {
        Self::start_with_power(settings, results_path, false, route, notify)
    }

    pub fn start_with_power(
        settings: WhitelistSettings,
        results_path: PathBuf,
        smart_power: bool,
        route: RouteFn,
        notify: NotifyFn,
    ) -> Self {
        let results = fs::read(&results_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let shared = Arc::new(Shared {
            settings: Mutex::new(settings),
            results: Mutex::new(results),
            results_path,
            smart_power,
            active: AtomicBool::new(true),
            suspended: AtomicBool::new(false),
            engine_running: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            traffic_until: Mutex::new(None),
            last_failure_trigger: Mutex::new(None),
            transport: Transport::default(),
            gate: Gate::default(),
            route,
            notify,
        });
        let lane = |kind, interval| {
            Arc::new(Lane {
                kind,
                interval,
                wake: Mutex::new(Wake::default()),
                signal: Condvar::new(),
            })
        };
        let lanes = [
            lane(WhitelistKind::Po0, PO0_INTERVAL),
            lane(WhitelistKind::Ggy, GGY_INTERVAL),
        ];
        for lane in &lanes {
            let (shared, lane) = (shared.clone(), lane.clone());
            thread::Builder::new()
                .name(format!("whitelist-{:?}", lane.kind).to_lowercase())
                .spawn(move || {
                    if lane.kind == WhitelistKind::Po0 {
                        run_po0(&shared, &lane);
                    } else {
                        run(&shared, &lane);
                    }
                })
                .expect("spawn whitelist thread");
        }
        Self { shared, lanes }
    }

    pub fn state(&self) -> WhitelistState {
        let settings = lock(&self.shared.settings).clone();
        let results = lock(&self.shared.results);
        WhitelistState {
            enabled: settings.enabled,
            entries: settings
                .entries
                .iter()
                .filter_map(|entry| {
                    let secret = describe(entry)?;
                    Some(WhitelistEntry {
                        id: entry.id.clone(),
                        kind: secret.kind,
                        name: entry.name.clone(),
                        label: secret.label(),
                        slot: secret.slot,
                        interval_secs: if secret.kind == WhitelistKind::Po0 {
                            clamp_interval(entry.interval_secs)
                        } else {
                            DEFAULT_INTERVAL_SECS
                        },
                        result: results.get(&entry.id).cloned(),
                    })
                })
                .collect(),
        }
    }

    pub fn update(&self, settings: WhitelistSettings) {
        let mut current = lock(&self.shared.settings);
        let previous = current.clone();
        {
            let mut results = lock(&self.shared.results);
            let before = results.len();
            results.retain(|id, _| {
                let old = previous.entries.iter().find(|entry| &entry.id == id);
                let new = settings.entries.iter().find(|entry| &entry.id == id);
                old.zip(new).is_some_and(|(old, new)| {
                    old.kind == new.kind && old.value == new.value && old.slot == new.slot
                })
            });
            if results.len() != before {
                save_results(&self.shared.results_path, &results);
            }
        }
        *current = settings;
        drop(current);
        self.kick(false);
    }

    pub fn now(&self) {
        self.kick(false);
    }

    pub fn network_changed(&self) {
        self.shared.transport.reset();
        self.kick(true);
    }

    pub fn set_active(&self, active: bool) {
        if self.shared.active.swap(active, Ordering::SeqCst) != active && active {
            if self.shared.smart_power {
                self.notify_traffic();
            } else {
                self.kick(false);
            }
        }
    }

    pub fn set_suspended(&self, suspended: bool) {
        if self.shared.suspended.swap(suspended, Ordering::SeqCst) != suspended && !suspended {
            self.notify_traffic();
        }
    }

    pub fn set_engine_running(&self, running: bool) {
        if self.shared.engine_running.swap(running, Ordering::SeqCst) != running {
            if running {
                self.kick(false);
            } else {
                *lock(&self.shared.traffic_until) = None;
                self.notify_traffic();
            }
        }
    }

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn on_traffic_activity(&self) {
        if !self.shared.smart_power || self.shared.suspended.load(Ordering::Relaxed) {
            return;
        }
        *lock(&self.shared.traffic_until) = Some(Instant::now() + PIGGYBACK_WINDOW);
        self.notify_traffic();
    }

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn on_proxy_failure(&self) {
        if self.shared.suspended.load(Ordering::Relaxed) {
            return;
        }
        let now = Instant::now();
        {
            let mut last = lock(&self.shared.last_failure_trigger);
            if last.is_some_and(|at| now.saturating_duration_since(at) < FAILURE_TRIGGER_COOLDOWN) {
                return;
            }
            *last = Some(now);
        }
        self.kick_on_failure();
    }

    pub fn stop(&self) {
        self.shared.stopped.store(true, Ordering::SeqCst);
        self.kick(false);
        let _transition = self.shared.begin_transition();
    }

    pub fn suspend_requests(&self) -> TransitionGuard<'_> {
        self.shared.begin_transition()
    }

    #[cfg(test)]
    pub(crate) fn transition_count(&self) -> usize {
        self.shared.gate.transitions.load(Ordering::SeqCst)
    }

    #[cfg(test)]
    pub(crate) fn record_result(&self, id: &str, result: WhitelistResult) {
        lock(&self.shared.results).insert(id.to_owned(), result);
    }

    fn notify_traffic(&self) {
        for lane in &self.lanes {
            let mut wake = lock(&lane.wake);
            wake.traffic_hint = true;
            lane.signal.notify_all();
        }
    }

    fn kick(&self, reset_failures: bool) {
        for lane in &self.lanes {
            let mut wake = lock(&lane.wake);
            wake.pending = true;
            wake.reset_failures |= reset_failures;
            lane.signal.notify_all();
        }
    }

    fn kick_on_failure(&self) {
        for lane in &self.lanes {
            let mut wake = lock(&lane.wake);
            wake.failure_hint = true;
            lane.signal.notify_all();
        }
    }
}

fn describe(entry: &EntryRecord) -> Option<Secret> {
    let mut secret = Secret::from_stored(&entry.value, Some(entry.kind))?;
    if secret.kind == WhitelistKind::Po0 {
        secret.slot = entry.slot.filter(|slot| *slot <= 4).or(secret.slot);
    } else {
        secret.slot = None;
    }
    Some(secret)
}

fn configured_entries(shared: &Shared, kind: WhitelistKind) -> Option<Vec<(EntryRecord, Secret)>> {
    let settings = lock(&shared.settings);
    configured_entries_from(&settings, kind)
}

fn configured_entries_from(
    settings: &WhitelistSettings,
    kind: WhitelistKind,
) -> Option<Vec<(EntryRecord, Secret)>> {
    if !settings.enabled {
        return None;
    }
    let entries: Vec<_> = settings
        .entries
        .iter()
        .filter_map(|entry| {
            let secret = describe(entry)?;
            (secret.kind == kind).then(|| (entry.clone(), secret))
        })
        .collect();
    (!entries.is_empty()).then_some(entries)
}

fn runnable_entries(
    shared: &Shared,
    kind: WhitelistKind,
    allow_inactive: bool,
) -> Option<Vec<(EntryRecord, Secret)>> {
    if shared.suspended.load(Ordering::SeqCst) {
        return None;
    }
    if !shared.active.load(Ordering::SeqCst) && !allow_inactive {
        return None;
    }
    configured_entries(shared, kind)
}

#[cfg(test)]
fn entries_of(shared: &Shared, kind: WhitelistKind) -> Option<Vec<(EntryRecord, Secret)>> {
    runnable_entries(shared, kind, false)
}

fn entries_still_configured(
    shared: &Shared,
    kind: WhitelistKind,
    entries: &[(EntryRecord, Secret)],
) -> bool {
    let Some(current) = configured_entries(shared, kind) else {
        return false;
    };
    entries.iter().all(|(entry, secret)| {
        current
            .iter()
            .any(|(candidate, candidate_secret)| candidate == entry && candidate_secret == secret)
    })
}

fn poll_all(
    shared: &Shared,
    kind: WhitelistKind,
    entries: &[(EntryRecord, Secret)],
) -> Vec<Option<client::Polled>> {
    shared.with_route(|route, request| {
        if shared.stopped.load(Ordering::SeqCst) {
            return Vec::new();
        }
        if !entries_still_configured(shared, kind, entries) {
            return entries.iter().map(|_| None).collect();
        }
        let client = Client {
            transport: &shared.transport,
            route,
            request,
        };
        let mut unique: Vec<&Secret> = Vec::new();
        let mut owners: Vec<usize> = Vec::with_capacity(entries.len());
        for (_, secret) in entries {
            let index = match unique.iter().position(|candidate| *candidate == secret) {
                Some(index) => index,
                None => {
                    unique.push(secret);
                    unique.len() - 1
                }
            };
            owners.push(index);
        }
        let polled = if unique.len() == 1 {
            vec![client.poll(unique[0])]
        } else {
            thread::scope(|scope| {
                let handles: Vec<_> = unique
                    .iter()
                    .map(|secret| scope.spawn(|| client.poll(secret)))
                    .collect();
                handles
                    .into_iter()
                    .map(|handle| handle.join().expect("whitelist request thread"))
                    .collect()
            })
        };
        if request.cancelled() {
            return entries.iter().map(|_| None).collect();
        }
        owners
            .into_iter()
            .map(|index| polled[index].clone())
            .collect()
    })
}

fn store_round(
    shared: &Shared,
    lane: &Lane,
    entries: &[(EntryRecord, Secret)],
    polled: &[Option<client::Polled>],
    signatures: &mut HashMap<String, String>,
) {
    let settings = lock(&shared.settings);
    let Some(current) = configured_entries_from(&settings, lane.kind) else {
        return;
    };
    let mut recorded = false;
    {
        let mut results = lock(&shared.results);
        let mut changed = false;
        for ((entry, secret), polled) in entries.iter().zip(polled) {
            let Some(polled) = polled else {
                continue;
            };
            if current
                .iter()
                .any(|(still, still_secret)| still == entry && still_secret == secret)
            {
                recorded = true;
                let previous = results.insert(entry.id.clone(), polled.result.clone());
                changed |= previous.is_none_or(|previous| !same_outcome(&previous, &polled.result));
                log_result(signatures, lane.kind, entry, secret, polled);
            }
        }
        if changed {
            save_results(&shared.results_path, &results);
        }
    }
    drop(settings);
    if recorded {
        (shared.notify)();
    }
}

fn run(shared: &Shared, lane: &Lane) {
    let mut failures = 0u32;
    let mut due = Instant::now();
    let mut initial = true;
    let mut forced = false;
    let mut signatures: HashMap<String, String> = HashMap::new();
    loop {
        let entries = {
            let mut wake = lock(&lane.wake);
            loop {
                if shared.stopped.load(Ordering::SeqCst) {
                    return;
                }
                wake.traffic_hint = false;
                let now = Instant::now();
                let piggyback = shared.can_piggyback_poll(now);
                let allow_inactive =
                    shared.smart_power && (wake.failure_hint || (wake.pending && piggyback));
                let Some(entries) = runnable_entries(shared, lane.kind, allow_inactive) else {
                    wake = lane
                        .signal
                        .wait(wake)
                        .unwrap_or_else(PoisonError::into_inner);
                    continue;
                };
                if wake.pending {
                    wake.pending = false;
                    if std::mem::take(&mut wake.reset_failures) {
                        failures = 0;
                    }
                    due = now;
                    forced = true;
                }
                if wake.failure_hint {
                    wake.failure_hint = false;
                    if failures == 0 {
                        due = now;
                        forced = true;
                    }
                }
                let allowed = initial || forced || failures > 0 || piggyback;
                if allowed && now >= due {
                    initial = false;
                    forced = false;
                    break entries;
                }
                wake = if allowed {
                    lane.signal
                        .wait_timeout(wake, due.saturating_duration_since(now))
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                } else {
                    lane.signal
                        .wait(wake)
                        .unwrap_or_else(PoisonError::into_inner)
                };
            }
        };
        let polled = poll_all(shared, lane.kind, &entries);
        let cancelled = polled.iter().any(Option::is_none);
        let failed = polled
            .iter()
            .flatten()
            .any(|polled| polled.result.outcome == WhitelistOutcome::Error);
        if cancelled {
            forced = true;
            due = Instant::now();
        } else {
            failures = if failed { failures + 1 } else { 0 };
            due = Instant::now() + next_delay(failures, lane.interval);
        }
        store_round(shared, lane, &entries, &polled, &mut signatures);
    }
}

/// Each po0 entry has its own due time and failure count. In smart-power mode pinned slots
/// skip periodic polling after succeeding and unpinned slots piggyback on active traffic.
fn run_po0(shared: &Shared, lane: &Lane) {
    let mut failures: HashMap<String, u32> = HashMap::new();
    let mut due: HashMap<String, Instant> = HashMap::new();
    let mut forced: HashSet<String> = HashSet::new();
    let mut settled_pinned: HashSet<String> = HashSet::new();
    let mut signatures: HashMap<String, String> = HashMap::new();
    loop {
        let ready = {
            let mut wake = lock(&lane.wake);
            loop {
                if shared.stopped.load(Ordering::SeqCst) {
                    return;
                }
                wake.traffic_hint = false;
                let now = Instant::now();
                let piggyback = shared.can_piggyback_poll(now);
                let allow_inactive =
                    shared.smart_power && (wake.failure_hint || (wake.pending && piggyback));
                let Some(entries) = runnable_entries(shared, lane.kind, allow_inactive) else {
                    wake = lane
                        .signal
                        .wait(wake)
                        .unwrap_or_else(PoisonError::into_inner);
                    continue;
                };
                if wake.pending {
                    wake.pending = false;
                    let reset = std::mem::take(&mut wake.reset_failures);
                    for (entry, _) in &entries {
                        if reset {
                            failures.insert(entry.id.clone(), 0);
                        }
                        settled_pinned.remove(&entry.id);
                        forced.insert(entry.id.clone());
                        due.insert(entry.id.clone(), now);
                    }
                }
                if wake.failure_hint {
                    wake.failure_hint = false;
                    for (entry, _) in &entries {
                        if failures.get(&entry.id).copied().unwrap_or(0) == 0 {
                            settled_pinned.remove(&entry.id);
                            forced.insert(entry.id.clone());
                            due.insert(entry.id.clone(), now);
                        }
                    }
                }
                failures.retain(|id, _| entries.iter().any(|(entry, _)| entry.id == *id));
                due.retain(|id, _| entries.iter().any(|(entry, _)| entry.id == *id));
                forced.retain(|id| entries.iter().any(|(entry, _)| entry.id == *id));
                settled_pinned.retain(|id| {
                    entries
                        .iter()
                        .any(|(entry, secret)| entry.id == *id && secret.slot.is_some())
                });
                for (entry, secret) in &entries {
                    if shared.smart_power
                        && secret.slot.is_some()
                        && settled_pinned.contains(&entry.id)
                    {
                        continue;
                    }
                    if !due.contains_key(&entry.id) {
                        forced.insert(entry.id.clone());
                        due.insert(entry.id.clone(), now);
                    }
                }
                let eligible = |entry: &EntryRecord, secret: &Secret| -> bool {
                    if !shared.smart_power {
                        return true;
                    }
                    if forced.contains(&entry.id)
                        || failures.get(&entry.id).copied().unwrap_or(0) > 0
                    {
                        return true;
                    }
                    if secret.slot.is_some() {
                        return !settled_pinned.contains(&entry.id);
                    }
                    piggyback
                };
                let next = entries
                    .iter()
                    .filter(|(entry, secret)| eligible(entry, secret))
                    .filter_map(|(entry, _)| due.get(&entry.id).copied())
                    .min();
                let Some(next) = next else {
                    wake = lane
                        .signal
                        .wait(wake)
                        .unwrap_or_else(PoisonError::into_inner);
                    continue;
                };
                if now >= next {
                    let cutoff = if shared.smart_power {
                        now + COALESCE_WINDOW
                    } else {
                        now
                    };
                    let batch: Vec<_> = entries
                        .into_iter()
                        .filter(|(entry, secret)| {
                            eligible(entry, secret)
                                && due.get(&entry.id).is_some_and(|at| *at <= cutoff)
                        })
                        .collect();
                    for (entry, _) in &batch {
                        forced.remove(&entry.id);
                    }
                    break batch;
                }
                wake = lane
                    .signal
                    .wait_timeout(wake, next.saturating_duration_since(now))
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
        };
        if ready.is_empty() {
            continue;
        }
        let polled = poll_all(shared, lane.kind, &ready);
        let now = Instant::now();
        for ((entry, secret), polled) in ready.iter().zip(&polled) {
            let Some(polled) = polled else {
                forced.insert(entry.id.clone());
                due.insert(entry.id.clone(), now);
                continue;
            };
            let count = failures.get(&entry.id).copied().unwrap_or(0);
            let next_failures = if polled.result.outcome == WhitelistOutcome::Error {
                count + 1
            } else {
                0
            };
            failures.insert(entry.id.clone(), next_failures);
            if shared.smart_power && secret.slot.is_some() && next_failures == 0 {
                settled_pinned.insert(entry.id.clone());
                due.remove(&entry.id);
            } else {
                settled_pinned.remove(&entry.id);
                due.insert(
                    entry.id.clone(),
                    now + next_delay(next_failures, entry_interval(entry)),
                );
            }
        }
        store_round(shared, lane, &ready, &polled, &mut signatures);
    }
}

/// Only a change in what the entry shows is written, not every poll's timestamp.
fn same_outcome(a: &WhitelistResult, b: &WhitelistResult) -> bool {
    a.outcome == b.outcome && a.ip == b.ip && a.message == b.message
}

fn save_results(path: &Path, results: &HashMap<String, WhitelistResult>) {
    if let Ok(json) = serde_json::to_vec(results) {
        let _ = util::write_atomic(path, &json);
    }
}

fn log_result(
    signatures: &mut HashMap<String, String>,
    kind: WhitelistKind,
    entry: &EntryRecord,
    secret: &Secret,
    polled: &client::Polled,
) {
    let result = &polled.result;
    let signature = format!("{:?} {:?}", result.outcome, result.ip);
    let key = format!("{}:{}", entry.id, secret.value);
    let changed = signatures.insert(key, signature.clone()) != Some(signature);
    let evicted = result.outcome == WhitelistOutcome::Applied && result.message.is_some();
    if !changed && !evicted && !polled.added {
        return;
    }
    let action = if polled.added { "whitelist" } else { "poll" };
    let detail = [result.ip.as_deref(), result.message.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
    let line = format!(
        "{kind:?} {action} {} {:?} {detail}",
        secret.label(),
        result.outcome
    );
    if result.outcome == WhitelistOutcome::Applied {
        logfile::info(line);
    } else {
        logfile::warn(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpListener;
    use std::sync::mpsc;

    struct HangingProxy {
        port: u16,
        heads: mpsc::Receiver<String>,
        closed: mpsc::Receiver<()>,
        stop: Arc<AtomicBool>,
        accept: Option<thread::JoinHandle<()>>,
        handlers: Arc<Mutex<Vec<thread::JoinHandle<()>>>>,
    }

    impl Drop for HangingProxy {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(accept) = self.accept.take() {
                let _ = accept.join();
            }
            let handlers: Vec<_> = self.handlers.lock().unwrap().drain(..).collect();
            for handler in handlers {
                let _ = handler.join();
            }
        }
    }

    fn hanging_proxy() -> HangingProxy {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let (heads, head_rx) = mpsc::channel();
        let (closed, closed_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let handlers = Arc::new(Mutex::new(Vec::new()));
        let accept_stop = stop.clone();
        let accept_handlers = handlers.clone();
        let accept = thread::spawn(move || {
            while !accept_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        let (heads, closed) = (heads.clone(), closed.clone());
                        let handler_stop = accept_stop.clone();
                        accept_handlers.lock().unwrap().push(thread::spawn(move || {
                            stream
                                .set_read_timeout(Some(Duration::from_millis(50)))
                                .ok();
                            let mut reader = BufReader::new(stream.try_clone().unwrap());
                            let mut head = String::new();
                            loop {
                                let mut line = String::new();
                                match reader.read_line(&mut line) {
                                    Ok(0) => return,
                                    Ok(_) => {}
                                    Err(error)
                                        if error.kind() == std::io::ErrorKind::WouldBlock
                                            || error.kind() == std::io::ErrorKind::TimedOut =>
                                    {
                                        if handler_stop.load(Ordering::SeqCst) {
                                            return;
                                        }
                                        continue;
                                    }
                                    Err(_) => return,
                                }
                                head.push_str(&line);
                                if line == "\r\n" {
                                    break;
                                }
                            }
                            heads.send(head).ok();
                            let mut stream = stream;
                            let mut byte = [0u8; 1];
                            loop {
                                match stream.read(&mut byte) {
                                    Ok(0) => break,
                                    Ok(_) => continue,
                                    Err(error)
                                        if error.kind() == std::io::ErrorKind::WouldBlock
                                            || error.kind() == std::io::ErrorKind::TimedOut =>
                                    {
                                        if handler_stop.load(Ordering::SeqCst) {
                                            break;
                                        }
                                        continue;
                                    }
                                    Err(_) => break,
                                }
                            }
                            closed.send(()).ok();
                        }));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(1));
                    }
                    Err(_) => break,
                }
            }
        });
        HangingProxy {
            port,
            heads: head_rx,
            closed: closed_rx,
            stop,
            accept: Some(accept),
            handlers,
        }
    }

    fn unused_port() -> u16 {
        TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    fn poll_after_settings_change(
        old: WhitelistSettings,
        new: WhitelistSettings,
        port: u16,
    ) -> Vec<Option<client::Polled>> {
        let shared = Arc::new(Shared {
            settings: Mutex::new(old),
            results: Mutex::default(),
            results_path: PathBuf::new(),
            smart_power: false,
            active: AtomicBool::new(true),
            suspended: AtomicBool::new(false),
            engine_running: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            traffic_until: Mutex::new(None),
            last_failure_trigger: Mutex::new(None),
            transport: Transport::default(),
            gate: Gate::default(),
            route: Box::new(move || RequestRoute::Listener {
                proxy: format!("PROXY user:pass@127.0.0.1:{port}"),
                allow_po0_fallback: false,
            }),
            notify: Box::new(|| {}),
        });
        let entries = configured_entries(&shared, WhitelistKind::Po0).unwrap();
        let guard = shared.begin_transition();
        let waiting = shared.clone();
        let (started, started_rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            started.send(()).unwrap();
            poll_all(&waiting, WhitelistKind::Po0, &entries)
        });
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        thread::sleep(Duration::from_millis(50));
        *lock(&shared.settings) = new;
        drop(guard);
        let polled = worker.join().unwrap();
        assert_eq!(polled.len(), 1);
        assert!(polled.iter().all(Option::is_none));
        polled
    }

    #[test]
    fn recognizes_tokens_and_links() {
        let po0 = Secret::new("pgnfw_abc123").unwrap();
        assert_eq!(po0.kind, WhitelistKind::Po0);
        assert_eq!(po0.label(), "pgnfw_abc123…");
        let ggy = Secret::new("https://x.guguyun.com/api/wl?a=1&token=t0ken").unwrap();
        assert_eq!(ggy.kind, WhitelistKind::Ggy);
        assert_eq!(ggy.value, "t0ken");
        let from_url =
            Secret::new("https://124.221.69.228/api/firewall/pgnfw_fromurl01/add?slot=2").unwrap();
        assert_eq!(from_url.value, "pgnfw_fromurl01");
        assert_eq!(from_url.slot, Some(2));
        assert_eq!(
            Secret::from_stored("bareggykey01", Some(WhitelistKind::Ggy))
                .unwrap()
                .value,
            "bareggykey01"
        );
        for invalid in [
            "pgnfw_",
            "pgnfw_a b",
            "http://guguyun.com/?token=x",
            "https://guguyun.com.evil.com/?token=x",
            "https://guguyun.com/?token=",
            "https://evilguguyun.com/?token=x",
            "token",
            "bareggykey01",
        ] {
            assert_eq!(Secret::new(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn splits_pasted_text() {
        let text = "pgnfw_one@note, pgnfw_two;https://guguyun.com/w?token=g、pgnfw_one\nrubbish";
        let parsed = parse_secrets(text).unwrap();
        let values: Vec<_> = parsed.iter().map(|s| s.value.as_str()).collect();
        assert_eq!(values, ["pgnfw_one", "pgnfw_two", "g"]);
        assert!(parsed.iter().all(|secret| secret.slot.is_none()));
    }

    #[test]
    fn normalizes_stored_urls_to_keys() {
        let mut settings = WhitelistSettings {
            enabled: true,
            entries: vec![
                EntryRecord {
                    kind: WhitelistKind::Po0,
                    value: "https://124.221.69.228/api/firewall/pgnfw_legacyurl".into(),
                    ..EntryRecord::new("a", "", "unused", WhitelistKind::Po0)
                },
                EntryRecord {
                    kind: WhitelistKind::Ggy,
                    value: "https://www.guguyun.com/f/whitelist?token=ctecsfw_old".into(),
                    slot: Some(1),
                    ..EntryRecord::new("b", "", "unused", WhitelistKind::Ggy)
                },
            ],
        };
        assert!(normalize_settings(&mut settings));
        assert_eq!(settings.entries[0].value, "pgnfw_legacyurl");
        assert_eq!(settings.entries[0].kind, WhitelistKind::Po0);
        assert_eq!(settings.entries[1].value, "ctecsfw_old");
        assert_eq!(settings.entries[1].slot, None);
        assert!(!normalize_settings(&mut settings));
    }

    #[test]
    fn keeps_a_slot_and_rejects_one_outside_0_to_4() {
        let parsed = parse_secrets("pgnfw_zero@0 pgnfw_four@4 pgnfw_zero@3").unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].value, "pgnfw_zero");
        assert_eq!(parsed[0].slot, Some(0));
        assert_eq!(parsed[1].slot, Some(4));
        assert_eq!(parse_secrets("pgnfw_bad@5"), Err(BAD_SLOT));
        assert_eq!(parse_secrets("pgnfw_bad@12"), Err(BAD_SLOT));
        assert_eq!(parse_secrets("pgnfw_bad@00"), Err(BAD_SLOT));
        let ignored = parse_secrets_ignoring_slots("pgnfw_keep@2 pgnfw_also@9");
        assert_eq!(ignored.len(), 2);
        assert!(ignored.iter().all(|secret| secret.slot.is_none()));
        assert_eq!(ignored[0].value, "pgnfw_keep");
        assert_eq!(ignored[1].value, "pgnfw_also");
    }

    #[test]
    fn po0_interval_stays_between_one_second_and_one_hour() {
        let entry = EntryRecord::new("a", "", "pgnfw_abc", WhitelistKind::Po0);
        assert_eq!(entry.interval_secs, DEFAULT_INTERVAL_SECS);
        assert_eq!(entry_interval(&entry), Duration::from_secs(5));
        let mut fast = entry.clone();
        fast.interval_secs = 0;
        assert_eq!(entry_interval(&fast), Duration::from_secs(1));
        fast.interval_secs = 10_000;
        assert_eq!(entry_interval(&fast), Duration::from_secs(3600));
    }

    #[test]
    fn backs_off_up_to_the_cap() {
        let five = Duration::from_secs(5);
        assert_eq!(next_delay(0, five), five);
        assert_eq!(next_delay(1, five), Duration::from_secs(10));
        assert_eq!(next_delay(2, five), Duration::from_secs(20));
        assert_eq!(next_delay(9, five), MAX_BACKOFF);
        assert_eq!(
            next_delay(3, Duration::from_secs(60)),
            Duration::from_secs(60)
        );
    }

    #[test]
    fn a_disabled_whitelist_sends_nothing_and_stops() {
        let route_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = route_calls.clone();
        let dir = std::env::temp_dir().join(format!("po0-wl-{}", util::random_id()));
        let whitelist = Whitelist::start(
            WhitelistSettings {
                enabled: false,
                entries: vec![EntryRecord::new("a", "", "pgnfw_abc", WhitelistKind::Po0)],
            },
            dir.join("whitelist.json"),
            Box::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
                RequestRoute::Direct
            }),
            Box::new(|| {}),
        );
        whitelist.now();
        thread::sleep(Duration::from_millis(200));
        assert_eq!(route_calls.load(Ordering::SeqCst), 0);
        let state = whitelist.state();
        assert!(!state.enabled);
        assert_eq!(state.entries[0].label, "pgnfw_abc…");
        whitelist.stop();
    }

    #[test]
    fn transitions_wait_for_a_request_that_already_captured_direct() {
        let current = Mutex::new("DIRECT".to_owned());
        let shared = Shared {
            settings: Mutex::default(),
            results: Mutex::default(),
            results_path: PathBuf::new(),
            smart_power: false,
            active: AtomicBool::new(true),
            suspended: AtomicBool::new(false),
            engine_running: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            traffic_until: Mutex::new(None),
            last_failure_trigger: Mutex::new(None),
            transport: Transport::default(),
            gate: Gate::default(),
            route: Box::new(|| RequestRoute::Direct),
            notify: Box::new(|| {}),
        };
        let (captured, capture) = std::sync::mpsc::channel();
        let (finish, finished) = std::sync::mpsc::channel();
        let (transition, transitioned) = std::sync::mpsc::channel();
        let (shared, current) = (&shared, &current);
        thread::scope(|scope| {
            scope.spawn(move || {
                shared.with_route(|route, _| {
                    captured.send(route).unwrap();
                    finished.recv().unwrap();
                    assert_eq!(*lock(current), "DIRECT");
                });
            });
            assert!(matches!(capture.recv().unwrap(), RequestRoute::Direct));
            scope.spawn(|| {
                let _requests = shared.begin_transition();
                *lock(current) = "po0-direct".into();
                transition.send(()).unwrap();
            });
            assert!(
                transitioned
                    .recv_timeout(Duration::from_millis(50))
                    .is_err()
            );
            finish.send(()).unwrap();
            transitioned.recv_timeout(Duration::from_secs(2)).unwrap();
        });
    }

    #[test]
    fn requests_take_the_route_after_a_transition_finishes() {
        let route = Arc::new(Mutex::new(RequestRoute::Direct));
        let source = route.clone();
        let dir = std::env::temp_dir().join(format!("po0-wl-{}", util::random_id()));
        let whitelist = Whitelist::start(
            WhitelistSettings::default(),
            dir.join("results.json"),
            Box::new(move || lock(&source).clone()),
            Box::new(|| {}),
        );
        let paused = whitelist.suspend_requests();
        let (sent, received) = std::sync::mpsc::channel();
        thread::scope(|scope| {
            scope.spawn(|| {
                whitelist
                    .shared
                    .with_route(|route, _| sent.send(route).unwrap())
            });
            assert!(received.recv_timeout(Duration::from_millis(50)).is_err());
            *lock(&route) = RequestRoute::Listener {
                proxy: "po0-direct".into(),
                allow_po0_fallback: false,
            };
            drop(paused);
            assert_eq!(
                received
                    .recv_timeout(Duration::from_secs(2))
                    .unwrap()
                    .for_url(""),
                "po0-direct"
            );
        });
        whitelist.stop();
    }

    #[test]
    fn gate_rechecks_after_an_entry_is_deleted() {
        let proxy = hanging_proxy();
        let old = WhitelistSettings {
            enabled: true,
            entries: vec![EntryRecord::new(
                "a",
                "",
                "pgnfw_gate_deleted",
                WhitelistKind::Po0,
            )],
        };
        let new = WhitelistSettings {
            enabled: true,
            entries: Vec::new(),
        };
        poll_after_settings_change(old, new, proxy.port);
        assert!(
            proxy.heads.try_recv().is_err(),
            "stale credential reached the proxy"
        );
    }

    #[test]
    fn gate_rechecks_after_the_whitelist_is_disabled() {
        let proxy = hanging_proxy();
        let entry = EntryRecord::new("a", "", "pgnfw_gate_disabled", WhitelistKind::Po0);
        let old = WhitelistSettings {
            enabled: true,
            entries: vec![entry.clone()],
        };
        let new = WhitelistSettings {
            enabled: false,
            entries: vec![entry],
        };
        poll_after_settings_change(old, new, proxy.port);
        assert!(
            proxy.heads.try_recv().is_err(),
            "stale credential reached the proxy"
        );
    }

    #[test]
    fn gate_rechecks_after_restoring_a_different_backup() {
        let proxy = hanging_proxy();
        let old = WhitelistSettings {
            enabled: true,
            entries: vec![EntryRecord::new(
                "a",
                "",
                "pgnfw_backup_old",
                WhitelistKind::Po0,
            )],
        };
        let new = WhitelistSettings {
            enabled: true,
            entries: vec![EntryRecord::new(
                "a",
                "",
                "pgnfw_backup_new",
                WhitelistKind::Po0,
            )],
        };
        poll_after_settings_change(old, new, proxy.port);
        assert!(
            proxy.heads.try_recv().is_err(),
            "stale credential reached the proxy"
        );
    }

    #[test]
    fn smart_power_gates_piggyback_and_suspends_cleanly() {
        let shared = Shared {
            settings: Mutex::default(),
            results: Mutex::default(),
            results_path: PathBuf::new(),
            smart_power: true,
            active: AtomicBool::new(true),
            suspended: AtomicBool::new(false),
            engine_running: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            traffic_until: Mutex::new(None),
            last_failure_trigger: Mutex::new(None),
            transport: Transport::default(),
            gate: Gate::default(),
            route: Box::new(|| RequestRoute::Direct),
            notify: Box::new(|| {}),
        };
        let now = Instant::now();
        assert!(!shared.can_piggyback_poll(now));
        shared.engine_running.store(true, Ordering::SeqCst);
        assert!(!shared.can_piggyback_poll(now));
        *lock(&shared.traffic_until) = Some(now + Duration::from_secs(10));
        assert!(shared.can_piggyback_poll(now));
        assert!(!shared.can_piggyback_poll(now + Duration::from_secs(11)));
        shared.suspended.store(true, Ordering::SeqCst);
        assert!(entries_of(&shared, WhitelistKind::Po0).is_none());
    }

    #[test]
    fn smart_power_activity_and_failure_triggers_update_state() {
        let dir = std::env::temp_dir().join(format!("po0-wl-smart-{}", util::random_id()));
        let whitelist = Whitelist::start_with_power(
            WhitelistSettings::default(),
            dir.join("results.json"),
            true,
            Box::new(|| RequestRoute::Direct),
            Box::new(|| {}),
        );
        whitelist.set_engine_running(true);
        assert!(!whitelist.shared.can_piggyback_poll(Instant::now()));
        whitelist.on_traffic_activity();
        assert!(whitelist.shared.can_piggyback_poll(Instant::now()));
        whitelist.on_proxy_failure();
        assert!(lock(&whitelist.shared.last_failure_trigger).is_some());
        whitelist.set_suspended(true);
        assert!(whitelist.shared.suspended.load(Ordering::SeqCst));
        whitelist.set_suspended(false);
        assert!(!whitelist.shared.suspended.load(Ordering::SeqCst));
        whitelist.stop();
    }

    #[test]
    fn smart_power_preserves_network_change_while_inactive() {
        let dir = std::env::temp_dir().join(format!("po0-wl-net-{}", util::random_id()));
        let (polled_tx, polled_rx) = std::sync::mpsc::channel();
        let whitelist = Whitelist::start_with_power(
            WhitelistSettings::default(),
            dir.join("results.json"),
            true,
            Box::new(move || {
                let _ = polled_tx.send(());
                RequestRoute::Listener {
                    proxy: "http://127.0.0.1:1".into(),
                    allow_po0_fallback: false,
                }
            }),
            Box::new(|| {}),
        );
        whitelist.set_active(false);
        whitelist.update(WhitelistSettings {
            enabled: true,
            entries: vec![EntryRecord {
                id: "p1".into(),
                kind: WhitelistKind::Po0,
                name: "pinned".into(),
                value: "pgnfw_pinned01".into(),
                slot: Some(1),
                interval_secs: DEFAULT_INTERVAL_SECS,
            }],
        });
        thread::sleep(Duration::from_millis(30));
        assert!(polled_rx.try_recv().is_err());

        whitelist.network_changed();
        thread::sleep(Duration::from_millis(30));
        assert!(polled_rx.try_recv().is_err());
        let po0_lane = whitelist
            .lanes
            .iter()
            .find(|lane| lane.kind == WhitelistKind::Po0)
            .expect("po0 lane");
        assert!(lock(&po0_lane.wake).pending);

        whitelist.set_active(true);
        polled_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("po0 poll after wake");
        whitelist.stop();
    }

    #[test]
    fn smart_power_proxy_failure_polls_while_inactive_but_not_when_suspended() {
        let dir = std::env::temp_dir().join(format!("po0-wl-fail-{}", util::random_id()));
        let (polled_tx, polled_rx) = std::sync::mpsc::channel();
        let whitelist = Whitelist::start_with_power(
            WhitelistSettings::default(),
            dir.join("results.json"),
            true,
            Box::new(move || {
                let _ = polled_tx.send(());
                RequestRoute::Listener {
                    proxy: "http://127.0.0.1:1".into(),
                    allow_po0_fallback: false,
                }
            }),
            Box::new(|| {}),
        );
        whitelist.set_active(false);
        whitelist.update(WhitelistSettings {
            enabled: true,
            entries: vec![EntryRecord {
                id: "p1".into(),
                kind: WhitelistKind::Po0,
                name: "pinned".into(),
                value: "pgnfw_pinned01".into(),
                slot: Some(1),
                interval_secs: DEFAULT_INTERVAL_SECS,
            }],
        });
        thread::sleep(Duration::from_millis(30));
        assert!(polled_rx.try_recv().is_err());

        whitelist.set_suspended(true);
        whitelist.on_proxy_failure();
        thread::sleep(Duration::from_millis(30));
        assert!(polled_rx.try_recv().is_err());

        whitelist.set_suspended(false);
        whitelist.on_proxy_failure();
        polled_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("po0 poll on proxy failure while screen off");
        whitelist.stop();
    }

    #[test]
    fn transition_wait_for_a_hanging_request_is_short() {
        let runs: usize = std::env::var("PO0_WL_MEASURE_RUNS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(8);
        let mut samples = Vec::with_capacity(runs);
        for _ in 0..runs {
            let dir = std::env::temp_dir().join(format!("po0-wl-measure-{}", util::random_id()));
            let proxy = hanging_proxy();
            let live = Arc::new(AtomicBool::new(true));
            let source = live.clone();
            let port = proxy.port;
            let whitelist = Whitelist::start(
                WhitelistSettings {
                    enabled: true,
                    entries: vec![EntryRecord::new(
                        "a",
                        "",
                        "pgnfw_measure01",
                        WhitelistKind::Po0,
                    )],
                },
                dir.join("results.json"),
                Box::new(move || {
                    let port = if source.load(Ordering::SeqCst) {
                        port
                    } else {
                        unused_port()
                    };
                    RequestRoute::Listener {
                        proxy: format!("PROXY user:pass@127.0.0.1:{port}"),
                        allow_po0_fallback: false,
                    }
                }),
                Box::new(|| {}),
            );
            proxy
                .heads
                .recv_timeout(Duration::from_secs(5))
                .expect("request reached the proxy");
            let started = Instant::now();
            let guard = whitelist.suspend_requests();
            samples.push(started.elapsed());
            live.store(false, Ordering::SeqCst);
            whitelist.set_active(false);
            drop(guard);
            whitelist.stop();
        }
        samples.sort();
        let p50 = samples[(samples.len() - 1) / 2];
        let p95 = samples[(samples.len() * 95).div_ceil(100).min(samples.len()) - 1];
        eprintln!(
            "whitelist transition wait (n={}): p50={p50:?} p95={p95:?} max={:?}",
            samples.len(),
            samples[samples.len() - 1]
        );
        assert!(p95 < Duration::from_millis(100), "p95={p95:?}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "reads process-wide thread count; run alone with --test-threads=1"]
    fn dropping_hanging_proxy_leaves_no_threads() {
        fn threads() -> usize {
            fs::read_to_string("/proc/self/status")
                .unwrap()
                .lines()
                .find_map(|line| {
                    line.strip_prefix("Threads:")
                        .and_then(|value| value.trim().parse().ok())
                })
                .unwrap()
        }
        let before = threads();
        for _ in 0..8 {
            drop(hanging_proxy());
        }
        let after = threads();
        eprintln!("hanging proxy threads: before={before} after={after}");
        assert_eq!(after, before);
    }

    #[test]
    fn transition_cancels_hanging_requests_and_keeps_old_route_quiet() {
        let dir = std::env::temp_dir().join(format!("po0-wl-cancel-{}", util::random_id()));
        let old = hanging_proxy();
        let new = hanging_proxy();
        let live = Arc::new(AtomicBool::new(true));
        let source = live.clone();
        let (old_port, new_port) = (old.port, new.port);
        let notified = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = notified.clone();
        let whitelist = Whitelist::start(
            WhitelistSettings {
                enabled: true,
                entries: vec![
                    EntryRecord::new("a", "", "pgnfw_cancel01", WhitelistKind::Po0),
                    EntryRecord::new("b", "", "pgnfw_cancel02", WhitelistKind::Po0),
                ],
            },
            dir.join("results.json"),
            Box::new(move || {
                let port = if source.load(Ordering::SeqCst) {
                    old_port
                } else {
                    new_port
                };
                RequestRoute::Listener {
                    proxy: format!("PROXY user:pass@127.0.0.1:{port}"),
                    allow_po0_fallback: false,
                }
            }),
            Box::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
            }),
        );
        old.heads
            .recv_timeout(Duration::from_secs(5))
            .expect("first request reached the old route");
        old.heads
            .recv_timeout(Duration::from_secs(5))
            .expect("second request reached the old route");
        let started = Instant::now();
        let guard = whitelist.suspend_requests();
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(500),
            "transition took {elapsed:?}"
        );
        live.store(false, Ordering::SeqCst);
        old.closed
            .recv_timeout(Duration::from_secs(1))
            .expect("first request closed before the route switch");
        old.closed
            .recv_timeout(Duration::from_secs(1))
            .expect("second request closed before the route switch");
        assert!(
            new.heads.try_recv().is_err(),
            "new route polled during the transition"
        );
        drop(guard);
        new.heads
            .recv_timeout(Duration::from_secs(2))
            .expect("retry on the new route");
        new.heads
            .recv_timeout(Duration::from_secs(2))
            .expect("second retry on the new route");
        assert!(old.heads.try_recv().is_err(), "old route was polled again");
        let stopped = Instant::now();
        whitelist.stop();
        assert!(
            stopped.elapsed() < Duration::from_secs(1),
            "stop took {:?}",
            stopped.elapsed()
        );
        assert!(
            old.heads.try_recv().is_err(),
            "old route was polled after stop"
        );
        assert_eq!(notified.load(Ordering::SeqCst), 0);
        assert!(
            whitelist
                .state()
                .entries
                .iter()
                .all(|entry| entry.result.is_none())
        );
    }

    #[test]
    fn cancelled_hanging_poll_keeps_the_seeded_result() {
        let dir = std::env::temp_dir().join(format!("po0-wl-keep-{}", util::random_id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("results.json");
        let seeded = WhitelistResult {
            outcome: WhitelistOutcome::Applied,
            ip: Some("1.2.3.0/24".into()),
            message: None,
            at: 1_700_000_000,
        };
        let mut results = HashMap::new();
        results.insert("a".to_string(), seeded.clone());
        save_results(&path, &results);
        let before = fs::read(&path).unwrap();
        let proxy = hanging_proxy();
        let port = proxy.port;
        let notified = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = notified.clone();
        let whitelist = Whitelist::start(
            WhitelistSettings {
                enabled: true,
                entries: vec![EntryRecord::new(
                    "a",
                    "",
                    "pgnfw_keep0001",
                    WhitelistKind::Po0,
                )],
            },
            path.clone(),
            Box::new(move || RequestRoute::Listener {
                proxy: format!("PROXY user:pass@127.0.0.1:{port}"),
                allow_po0_fallback: false,
            }),
            Box::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
            }),
        );
        proxy
            .heads
            .recv_timeout(Duration::from_secs(5))
            .expect("request reached the proxy");
        let guard = whitelist.suspend_requests();
        assert_eq!(whitelist.state().entries[0].result, Some(seeded.clone()));
        assert_eq!(notified.load(Ordering::SeqCst), 0);
        assert_eq!(fs::read(&path).unwrap(), before);
        drop(guard);
        whitelist.stop();
        assert_eq!(whitelist.state().entries[0].result, Some(seeded));
        assert_eq!(notified.load(Ordering::SeqCst), 0);
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[test]
    fn stop_cancels_a_hanging_request_and_leaves_no_retry() {
        let dir = std::env::temp_dir().join(format!("po0-wl-stop-{}", util::random_id()));
        let proxy = hanging_proxy();
        let port = proxy.port;
        let notified = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = notified.clone();
        let whitelist = Whitelist::start(
            WhitelistSettings {
                enabled: true,
                entries: vec![EntryRecord::new(
                    "a",
                    "",
                    "pgnfw_stop0001",
                    WhitelistKind::Po0,
                )],
            },
            dir.join("results.json"),
            Box::new(move || RequestRoute::Listener {
                proxy: format!("PROXY user:pass@127.0.0.1:{port}"),
                allow_po0_fallback: false,
            }),
            Box::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
            }),
        );
        proxy
            .heads
            .recv_timeout(Duration::from_secs(5))
            .expect("request reached the proxy");
        let started = Instant::now();
        whitelist.stop();
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "stop took {:?}",
            started.elapsed()
        );
        proxy
            .closed
            .recv_timeout(Duration::from_secs(1))
            .expect("request closed by stop");
        thread::sleep(Duration::from_millis(100));
        assert!(
            proxy.heads.try_recv().is_err(),
            "request retried after stop"
        );
        assert_eq!(notified.load(Ordering::SeqCst), 0);
        assert!(
            whitelist
                .state()
                .entries
                .iter()
                .all(|entry| entry.result.is_none())
        );
    }

    #[test]
    fn cancelling_wakes_a_waiting_request_and_counts_it_out() {
        let shared = Shared {
            settings: Mutex::default(),
            results: Mutex::default(),
            results_path: PathBuf::new(),
            smart_power: false,
            active: AtomicBool::new(true),
            suspended: AtomicBool::new(false),
            engine_running: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            traffic_until: Mutex::new(None),
            last_failure_trigger: Mutex::new(None),
            transport: Transport::default(),
            gate: Gate::default(),
            route: Box::new(|| RequestRoute::Direct),
            notify: Box::new(|| {}),
        };
        thread::scope(|scope| {
            let (entered, entered_rx) = mpsc::channel();
            let (woke, woke_rx) = mpsc::channel();
            let shared_ref = &shared;
            scope.spawn(move || {
                shared_ref.with_route(|_, request| {
                    entered.send(request.epoch()).unwrap();
                    let started = Instant::now();
                    assert!(request.wait(Duration::from_secs(10)));
                    assert!(started.elapsed() < Duration::from_secs(1));
                    assert!(request.cancelled());
                    woke.send(()).unwrap();
                });
            });
            assert_eq!(entered_rx.recv_timeout(Duration::from_secs(2)).unwrap(), 0);
            let started = Instant::now();
            let guard = shared.begin_transition();
            assert!(started.elapsed() < Duration::from_secs(1));
            woke_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            drop(guard);
        });
        shared.with_route(|_, request| {
            assert_eq!(request.epoch(), 1);
            assert!(!request.cancelled());
            assert!(!request.wait(Duration::from_millis(20)));
        });
    }

    #[test]
    fn a_timestamp_only_round_notifies_without_rewriting_results() {
        let dir = std::env::temp_dir().join(format!("po0-wl-{}", util::random_id()));
        let settings = WhitelistSettings {
            enabled: true,
            entries: vec![EntryRecord::new("a", "", "pgnfw_abc", WhitelistKind::Po0)],
        };
        let notified = Arc::new(AtomicUsize::new(0));
        let counted = notified.clone();
        let shared = Shared {
            settings: Mutex::new(settings.clone()),
            results: Mutex::default(),
            results_path: dir.join("whitelist.json"),
            smart_power: false,
            active: AtomicBool::new(true),
            suspended: AtomicBool::new(false),
            engine_running: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            traffic_until: Mutex::new(None),
            last_failure_trigger: Mutex::new(None),
            transport: Transport::default(),
            gate: Gate::default(),
            route: Box::new(|| RequestRoute::Direct),
            notify: Box::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
            }),
        };
        let lane = Lane {
            kind: WhitelistKind::Po0,
            interval: PO0_INTERVAL,
            wake: Mutex::default(),
            signal: Condvar::new(),
        };
        let entry = settings.entries[0].clone();
        let secret = Secret::new(&entry.value).unwrap();
        let entries = vec![(entry, secret)];
        let mut signatures = HashMap::new();
        let polled = |at| {
            vec![Some(client::Polled {
                result: WhitelistResult {
                    outcome: WhitelistOutcome::Applied,
                    ip: Some("1.2.3.4".into()),
                    message: None,
                    at,
                },
                added: false,
            })]
        };
        store_round(&shared, &lane, &entries, &polled(100), &mut signatures);
        assert_eq!(notified.load(Ordering::SeqCst), 1);
        let saved = fs::read(shared.results_path.clone()).unwrap();
        store_round(&shared, &lane, &entries, &polled(101), &mut signatures);
        assert_eq!(notified.load(Ordering::SeqCst), 2);
        assert_eq!(lock(&shared.results)["a"].at, 101);
        assert_eq!(fs::read(shared.results_path.clone()).unwrap(), saved);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn redacts_percent_encoded_secrets() {
        let secret = Secret::new("pgnfw_redact/half+one").unwrap();
        let encoded = crate::util::encode_component(&secret.value);
        let lowercase = encoded.replace("%2F", "%2f").replace("%2B", "%2b");
        let text = format!("{} {encoded} {lowercase}", secret.value);
        assert_eq!(secret.redact(&text), format!("{0} {0} {0}", secret.label()));
    }

    #[test]
    fn duplicate_secrets_share_one_request() {
        let proxy = hanging_proxy();
        let port = proxy.port;
        let shared = Arc::new(Shared {
            settings: Mutex::new(WhitelistSettings {
                enabled: true,
                entries: vec![
                    EntryRecord::new("a", "", "pgnfw_shared001", WhitelistKind::Po0),
                    EntryRecord::new("b", "", "pgnfw_shared001", WhitelistKind::Po0),
                ],
            }),
            results: Mutex::default(),
            results_path: PathBuf::new(),
            smart_power: false,
            active: AtomicBool::new(true),
            suspended: AtomicBool::new(false),
            engine_running: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            traffic_until: Mutex::new(None),
            last_failure_trigger: Mutex::new(None),
            transport: Transport::default(),
            gate: Gate::default(),
            route: Box::new(move || RequestRoute::Listener {
                proxy: format!("PROXY user:pass@127.0.0.1:{port}"),
                allow_po0_fallback: false,
            }),
            notify: Box::new(|| {}),
        });
        let entries = configured_entries(&shared, WhitelistKind::Po0).unwrap();
        assert_eq!(entries.len(), 2);
        let waiting = shared.clone();
        let worker = thread::spawn(move || poll_all(&waiting, WhitelistKind::Po0, &entries));
        proxy
            .heads
            .recv_timeout(Duration::from_secs(5))
            .expect("request reached the proxy");
        assert!(
            proxy
                .heads
                .recv_timeout(Duration::from_millis(200))
                .is_err(),
            "duplicate secret polled twice"
        );
        let guard = shared.begin_transition();
        let polled = worker.join().unwrap();
        assert_eq!(polled.len(), 2);
        assert!(polled.iter().all(Option::is_none));
        drop(guard);
        assert!(proxy.heads.try_recv().is_err());
    }

    #[test]
    fn a_result_for_a_replaced_secret_is_not_stored() {
        let current = WhitelistSettings {
            enabled: true,
            entries: vec![EntryRecord::new(
                "a",
                "",
                "pgnfw_current001",
                WhitelistKind::Po0,
            )],
        };
        let seeded = WhitelistResult {
            outcome: WhitelistOutcome::Applied,
            ip: Some("1.1.1.0/24".into()),
            message: None,
            at: 100,
        };
        let mut results = HashMap::new();
        results.insert("a".to_string(), seeded.clone());
        let notified = Arc::new(AtomicUsize::new(0));
        let counted = notified.clone();
        let shared = Shared {
            settings: Mutex::new(current),
            results: Mutex::new(results),
            results_path: PathBuf::new(),
            smart_power: false,
            active: AtomicBool::new(true),
            suspended: AtomicBool::new(false),
            engine_running: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            traffic_until: Mutex::new(None),
            last_failure_trigger: Mutex::new(None),
            transport: Transport::default(),
            gate: Gate::default(),
            route: Box::new(|| RequestRoute::Direct),
            notify: Box::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
            }),
        };
        let lane = Lane {
            kind: WhitelistKind::Po0,
            interval: PO0_INTERVAL,
            wake: Mutex::default(),
            signal: Condvar::new(),
        };
        let old_entry = EntryRecord::new("a", "", "pgnfw_oldvalue01", WhitelistKind::Po0);
        let old_secret = Secret::new(&old_entry.value).unwrap();
        let entries = vec![(old_entry, old_secret)];
        let polled = vec![Some(client::Polled {
            result: WhitelistResult {
                outcome: WhitelistOutcome::Applied,
                ip: Some("2.2.2.0/24".into()),
                message: None,
                at: 200,
            },
            added: false,
        })];
        let mut signatures = HashMap::new();
        store_round(&shared, &lane, &entries, &polled, &mut signatures);
        assert_eq!(lock(&shared.results)["a"], seeded);
        assert_eq!(notified.load(Ordering::SeqCst), 0);
        assert!(signatures.is_empty());
    }

    #[test]
    fn a_concurrent_secret_change_never_leaves_its_old_result() {
        for _ in 0..500 {
            let old = WhitelistSettings {
                enabled: true,
                entries: vec![EntryRecord::new(
                    "a",
                    "",
                    "pgnfw_oldvalue01",
                    WhitelistKind::Po0,
                )],
            };
            let new = WhitelistSettings {
                enabled: true,
                entries: vec![EntryRecord::new(
                    "a",
                    "",
                    "pgnfw_current001",
                    WhitelistKind::Po0,
                )],
            };
            let shared = Arc::new(Shared {
                settings: Mutex::new(old),
                results: Mutex::default(),
                results_path: PathBuf::new(),
                smart_power: false,
                active: AtomicBool::new(true),
                suspended: AtomicBool::new(false),
                engine_running: AtomicBool::new(false),
                stopped: AtomicBool::new(false),
                traffic_until: Mutex::new(None),
                last_failure_trigger: Mutex::new(None),
                transport: Transport::default(),
                gate: Gate::default(),
                route: Box::new(|| RequestRoute::Direct),
                notify: Box::new(|| {}),
            });
            let lane = |kind| {
                Arc::new(Lane {
                    kind,
                    interval: PO0_INTERVAL,
                    wake: Mutex::default(),
                    signal: Condvar::new(),
                })
            };
            let whitelist = Whitelist {
                shared: shared.clone(),
                lanes: [lane(WhitelistKind::Po0), lane(WhitelistKind::Ggy)],
            };
            let entries = configured_entries(&shared, WhitelistKind::Po0).unwrap();
            let polled = vec![Some(client::Polled {
                result: WhitelistResult {
                    outcome: WhitelistOutcome::Applied,
                    ip: Some("2.2.2.0/24".into()),
                    message: None,
                    at: 200,
                },
                added: false,
            })];
            let barrier = Arc::new(std::sync::Barrier::new(2));
            thread::scope(|scope| {
                let waiter = barrier.clone();
                let worker_shared = &shared;
                let worker_entries = &entries;
                let worker_polled = &polled;
                let worker_lane = &whitelist.lanes[0];
                scope.spawn(move || {
                    waiter.wait();
                    let mut signatures = HashMap::new();
                    store_round(
                        worker_shared,
                        worker_lane,
                        worker_entries,
                        worker_polled,
                        &mut signatures,
                    );
                });
                barrier.wait();
                whitelist.update(new);
            });
            assert!(
                lock(&shared.results).is_empty(),
                "a result for the replaced secret survived the concurrent update"
            );
        }
    }

    #[test]
    fn changing_an_entry_secret_drops_its_old_result() {
        let dir = std::env::temp_dir().join(format!("po0-wl-change-{}", util::random_id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("results.json");
        let seeded = WhitelistResult {
            outcome: WhitelistOutcome::Applied,
            ip: Some("1.1.1.0/24".into()),
            message: None,
            at: 100,
        };
        let mut results = HashMap::new();
        results.insert("a".to_string(), seeded.clone());
        save_results(&path, &results);
        let proxy = hanging_proxy();
        let port = proxy.port;
        let whitelist = Whitelist::start(
            WhitelistSettings {
                enabled: true,
                entries: vec![EntryRecord::new(
                    "a",
                    "",
                    "pgnfw_oldvalue01",
                    WhitelistKind::Po0,
                )],
            },
            path,
            Box::new(move || RequestRoute::Listener {
                proxy: format!("PROXY user:pass@127.0.0.1:{port}"),
                allow_po0_fallback: false,
            }),
            Box::new(|| {}),
        );
        assert_eq!(whitelist.state().entries[0].result, Some(seeded));
        whitelist.update(WhitelistSettings {
            enabled: true,
            entries: vec![EntryRecord::new(
                "a",
                "",
                "pgnfw_newvalue01",
                WhitelistKind::Po0,
            )],
        });
        assert_eq!(whitelist.state().entries[0].result, None);
        whitelist.stop();
        let _ = fs::remove_dir_all(dir);
    }
}
