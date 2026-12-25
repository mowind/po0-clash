use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use crate::engine::Session;
use crate::{
    Change, Core, CoreError, DELAY_TIMEOUT_MS, ProviderKind, Result, lock, resources, util,
};

const CONCURRENCY: usize = 6;
const COMMIT_INTERVAL: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DelayTestState {
    Running,
    Completed,
    Cancelled,
    Superseded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DelayResult {
    pub name: String,
    pub delay: u32,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DelayTestBatch {
    pub id: u32,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DelayTestSnapshot {
    pub id: u32,
    pub state: DelayTestState,
    pub total: u32,
    pub done: u32,
    pub results: Vec<DelayResult>,
    pub next_cursor: u32,
}

pub(crate) fn delay_query(delay_url: &str) -> String {
    format!(
        "url={}&timeout={DELAY_TIMEOUT_MS}",
        util::encode_component(delay_url)
    )
}

struct Job {
    name: String,
    path: String,
}

#[derive(Clone)]
struct Token {
    session: Weak<Session>,
    generation: u64,
    epoch: u64,
    config_generation: u64,
    profile: Option<(String, Option<i64>)>,
    delay_url: String,
}

struct Batch {
    id: u32,
    total: u32,
    jobs: Vec<Job>,
    token: Token,
}

struct RunState {
    batch: Arc<Batch>,
    state: DelayTestState,
    committed: Vec<DelayResult>,
    pending: Vec<DelayResult>,
    last_commit: Option<Instant>,
    next_job: usize,
    finished_jobs: usize,
    commit_waiting: bool,
    terminal_emit_pending: bool,
}

impl RunState {
    fn new(batch: Arc<Batch>, state: DelayTestState) -> Self {
        Self {
            batch,
            state,
            committed: Vec::new(),
            pending: Vec::new(),
            last_commit: None,
            next_job: 0,
            finished_jobs: 0,
            commit_waiting: false,
            terminal_emit_pending: false,
        }
    }

    fn flush(&mut self) {
        if !self.pending.is_empty() {
            self.committed.append(&mut self.pending);
        }
    }

    fn clear_results(&mut self) {
        self.committed.clear();
        self.pending.clear();
    }
}

#[derive(Default)]
struct Inner {
    next_id: u32,
    epoch: u64,
    config_transitions: u32,
    active: Option<RunState>,
    archived: Option<RunState>,
    in_flight: usize,
    start_ready: bool,
}

impl Inner {
    fn reserve_start(&mut self) -> (u64, u32, bool) {
        self.epoch = self.epoch.wrapping_add(1);
        let id = next_batch_id(self);
        let mut terminal = self.supersede_active(false);
        if let Some(archived) = self.archived.as_mut()
            && archived.terminal_emit_pending
        {
            archived.terminal_emit_pending = false;
            terminal = true;
        }
        (self.epoch, id, terminal)
    }

    fn archive_active(
        &mut self,
        state: DelayTestState,
        keep_results: bool,
        terminal_emit_pending: bool,
    ) -> bool {
        let Some(mut run) = self.active.take() else {
            return false;
        };
        if keep_results {
            run.flush();
        } else {
            run.clear_results();
        }
        run.state = state;
        run.terminal_emit_pending = terminal_emit_pending;
        self.archived = Some(run);
        true
    }

    fn supersede_active(&mut self, terminal_emit_pending: bool) -> bool {
        self.archive_active(DelayTestState::Superseded, false, terminal_emit_pending)
    }

    fn archive_stale(&mut self, token: Token, id: u32, total: u32) {
        if self.active.is_some() || self.archived.is_some() {
            return;
        }
        self.archived = Some(RunState::new(
            Arc::new(Batch {
                id,
                total,
                jobs: Vec::new(),
                token,
            }),
            DelayTestState::Superseded,
        ));
    }
}

pub(crate) struct Delays {
    inner: Mutex<Inner>,
    wake: Condvar,
}

impl Delays {
    pub(crate) fn new() -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            wake: Condvar::new(),
        }
    }

    pub(crate) fn config_transition(&self) -> ConfigTransition<'_> {
        lock(&self.inner).config_transitions += 1;
        ConfigTransition { delays: self }
    }
}

pub(crate) struct ConfigTransition<'a> {
    delays: &'a Delays,
}

impl Drop for ConfigTransition<'_> {
    fn drop(&mut self) {
        let mut inner = lock(&self.delays.inner);
        inner.config_transitions = inner.config_transitions.saturating_sub(1);
        self.delays.wake.notify_all();
    }
}

fn next_batch_id(inner: &mut Inner) -> u32 {
    loop {
        inner.next_id = inner.next_id.wrapping_add(1).max(1);
        let id = inner.next_id;
        let busy = inner.active.as_ref().is_some_and(|run| run.batch.id == id)
            || inner
                .archived
                .as_ref()
                .is_some_and(|run| run.batch.id == id);
        if !busy {
            return id;
        }
    }
}

fn snapshot_for(run: Option<&RunState>, id: u32, cursor: u32) -> DelayTestSnapshot {
    match run {
        Some(run) if run.batch.id == id && run.state != DelayTestState::Superseded => {
            let start = (cursor as usize).min(run.committed.len());
            DelayTestSnapshot {
                id,
                state: run.state,
                total: run.batch.total,
                done: run.committed.len() as u32,
                results: run.committed[start..].to_vec(),
                next_cursor: run.committed.len() as u32,
            }
        }
        _ => DelayTestSnapshot {
            id,
            state: DelayTestState::Superseded,
            total: 0,
            done: 0,
            results: Vec::new(),
            next_cursor: 0,
        },
    }
}

fn measure(session: &Session, path: &str) -> u32 {
    session
        .controller()
        .json("GET", path, None)
        .ok()
        .and_then(|value| value.get("delay")?.as_u64())
        .unwrap_or(0) as u32
}

fn run_worker(weak: Weak<Core>, session: Arc<Session>, batch: Arc<Batch>) {
    loop {
        let Some(core) = weak.upgrade() else {
            return;
        };
        let mut guard = lock(&core.delays.inner);
        let mut flushed = false;
        let job = loop {
            let now = Instant::now();
            let current = matches!(
                guard.active.as_ref(),
                Some(active)
                    if active.batch.id == batch.id && active.batch.token.epoch == guard.epoch
            );
            if !current {
                break None;
            }
            let (pending, due, has_job, commit_waiting) = {
                let active = guard.active.as_ref().expect("active batch");
                (
                    !active.pending.is_empty(),
                    active
                        .last_commit
                        .is_none_or(|last| now.duration_since(last) >= COMMIT_INTERVAL),
                    active.next_job < active.batch.jobs.len(),
                    active.commit_waiting,
                )
            };
            if pending && due {
                let active = guard.active.as_mut().expect("active batch");
                active.flush();
                active.last_commit = Some(now);
                flushed = true;
                core.delays.wake.notify_all();
                continue;
            }
            if pending && !due && !commit_waiting {
                let active = guard.active.as_mut().expect("active batch");
                active.commit_waiting = true;
                let wait = active
                    .last_commit
                    .map_or(Duration::ZERO, |last| last + COMMIT_INTERVAL - now);
                guard = core
                    .delays
                    .wake
                    .wait_timeout(guard, wait)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
                if let Some(active) = guard
                    .active
                    .as_mut()
                    .filter(|active| active.batch.id == batch.id)
                {
                    active.commit_waiting = false;
                }
                continue;
            }
            if !guard.start_ready || guard.in_flight >= CONCURRENCY {
                guard = core
                    .delays
                    .wake
                    .wait(guard)
                    .unwrap_or_else(PoisonError::into_inner);
                continue;
            }
            if !has_job {
                break None;
            }
            let active = guard.active.as_mut().expect("active batch");
            let index = active.next_job;
            active.next_job += 1;
            let path = active.batch.jobs[index].path.clone();
            guard.in_flight += 1;
            break Some((index, path));
        };
        let Some((index, path)) = job else {
            let pending = guard.archived.as_mut().is_some_and(|archived| {
                if archived.batch.id == batch.id && archived.terminal_emit_pending {
                    archived.terminal_emit_pending = false;
                    true
                } else {
                    false
                }
            });
            drop(guard);
            if pending || flushed {
                core.emit(&[Change::DelayTest]);
            }
            return;
        };
        drop(guard);
        if flushed {
            core.emit(&[Change::DelayTest]);
        }
        let result = core.delay_token_valid(&batch.token).then(|| DelayResult {
            name: batch.jobs[index].name.clone(),
            delay: measure(&session, &path),
            error: None,
        });
        let valid = result.is_some() && core.delay_token_valid(&batch.token);
        let mut emit = false;
        {
            let mut inner = lock(&core.delays.inner);
            inner.in_flight = inner.in_flight.saturating_sub(1);
            if inner
                .active
                .as_ref()
                .is_some_and(|active| active.batch.id == batch.id)
            {
                if let Some(result) = result.filter(|_| valid) {
                    let (completed, due, now) = {
                        let active = inner.active.as_mut().expect("active batch");
                        active.pending.push(result);
                        active.finished_jobs += 1;
                        let now = Instant::now();
                        let completed = active.finished_jobs == active.batch.jobs.len();
                        let due = active
                            .last_commit
                            .is_none_or(|last| now.duration_since(last) >= COMMIT_INTERVAL);
                        (completed, due, now)
                    };
                    if completed {
                        inner.archive_active(DelayTestState::Completed, true, false);
                        emit = true;
                    } else if due {
                        let active = inner.active.as_mut().expect("active batch");
                        active.flush();
                        active.last_commit = Some(now);
                        emit = true;
                    }
                } else {
                    inner.supersede_active(false);
                    emit = true;
                }
            } else if let Some(archived) = inner
                .archived
                .as_mut()
                .filter(|archived| archived.batch.id == batch.id && archived.terminal_emit_pending)
            {
                archived.terminal_emit_pending = false;
                emit = true;
            }
            core.delays.wake.notify_all();
        }
        if emit {
            core.emit(&[Change::DelayTest]);
        }
    }
}

impl Core {
    pub fn start_delay_test(&self, nodes: Vec<String>) -> Result<DelayTestBatch> {
        let session = self.live_session()?;
        let mut seen = HashSet::new();
        let names: Vec<String> = nodes
            .into_iter()
            .filter(|name| seen.insert(name.clone()))
            .collect();
        let (epoch, id, terminal_emit) = {
            let mut inner = lock(&self.delays.inner);
            let reserved = inner.reserve_start();
            self.delays.wake.notify_all();
            reserved
        };
        if terminal_emit {
            self.emit(&[Change::DelayTest]);
        }
        let (profile, delay_url) = self.store.read(|settings| {
            (
                settings
                    .current()
                    .map(|profile| (profile.id.clone(), profile.updated_at)),
                settings.options.delay_url().to_owned(),
            )
        });
        let token = Token {
            session: Arc::downgrade(&session),
            generation: session.generation,
            epoch,
            config_generation: self
                .config_generation
                .load(std::sync::atomic::Ordering::SeqCst),
            profile,
            delay_url: delay_url.clone(),
        };
        let total = names.len() as u32;
        if names.is_empty() {
            let current = self.delay_token_valid(&token);
            let mut inner = lock(&self.delays.inner);
            if !current || inner.epoch != epoch {
                inner.archive_stale(token, id, 0);
                return Ok(DelayTestBatch { id, total: 0 });
            }
            inner.active = None;
            inner.archived = Some(RunState::new(
                Arc::new(Batch {
                    id,
                    total: 0,
                    jobs: Vec::new(),
                    token,
                }),
                DelayTestState::Completed,
            ));
            inner.start_ready = false;
            self.delays.wake.notify_all();
            drop(inner);
            self.emit(&[Change::DelayTest]);
            return Ok(DelayTestBatch { id, total: 0 });
        }
        let providers = session.controller().json(
            "GET",
            &resources::provider_path(ProviderKind::Proxy, None),
            None,
        )?;
        let mut owners: HashMap<String, String> = HashMap::new();
        if let Some(map) = providers.get("providers").and_then(Value::as_object) {
            for (provider, value) in map {
                let Some(list) = value.get("proxies").and_then(Value::as_array) else {
                    continue;
                };
                for proxy in list {
                    let Some(name) = proxy.get("name").and_then(Value::as_str) else {
                        continue;
                    };
                    owners
                        .entry(name.to_owned())
                        .or_insert_with(|| provider.clone());
                }
            }
        }
        let missing = names.iter().any(|name| !owners.contains_key(name));
        let proxies = if missing {
            session.controller().json("GET", "/proxies", None).ok()
        } else {
            None
        };
        let known = proxies
            .as_ref()
            .and_then(|value| value.get("proxies"))
            .and_then(Value::as_object);
        let query = delay_query(&delay_url);
        let mut jobs = Vec::new();
        let mut immediate = Vec::new();
        for name in names {
            if let Some(provider) = owners.get(&name) {
                jobs.push(Job {
                    path: format!(
                        "{}/{}/healthcheck?{query}",
                        resources::provider_path(ProviderKind::Proxy, Some(provider)),
                        util::encode_component(&name)
                    ),
                    name,
                });
            } else if known.is_some_and(|map| map.contains_key(&name)) {
                jobs.push(Job {
                    path: format!("/proxies/{}/delay?{query}", util::encode_component(&name)),
                    name,
                });
            } else {
                immediate.push(DelayResult {
                    name,
                    delay: 0,
                    error: Some("no such node".into()),
                });
            }
        }
        let current = self.delay_token_valid(&token);
        let mut inner = lock(&self.delays.inner);
        if !current || inner.epoch != epoch {
            inner.archive_stale(token, id, total);
            return Ok(DelayTestBatch { id, total });
        }
        let batch = Arc::new(Batch {
            id,
            total,
            jobs,
            token,
        });
        inner.active = None;
        inner.archived = None;
        inner.start_ready = false;
        if batch.jobs.is_empty() {
            let mut run = RunState::new(batch, DelayTestState::Completed);
            run.committed = immediate;
            inner.archived = Some(run);
            self.delays.wake.notify_all();
            drop(inner);
            self.emit(&[Change::DelayTest]);
            return Ok(DelayTestBatch { id, total });
        }
        let mut run = RunState::new(batch.clone(), DelayTestState::Running);
        run.committed = immediate;
        let emit_start = !run.committed.is_empty();
        if emit_start {
            run.last_commit = Some(Instant::now());
        }
        inner.active = Some(run);
        for _ in 0..batch.jobs.len().min(CONCURRENCY) {
            let weak = self.me.clone();
            let worker_batch = batch.clone();
            let worker_session = session.clone();
            if let Err(error) = thread::Builder::new()
                .name("delay-test".into())
                .spawn(move || run_worker(weak, worker_session, worker_batch))
            {
                inner.active = None;
                inner.archived = None;
                self.delays.wake.notify_all();
                return Err(CoreError::Engine(format!(
                    "cannot start delay test: {error}"
                )));
            }
        }
        inner.start_ready = true;
        self.delays.wake.notify_all();
        drop(inner);
        if emit_start {
            self.emit(&[Change::DelayTest]);
        }
        Ok(DelayTestBatch { id, total })
    }

    pub fn cancel_delay_test(&self, id: u32) {
        let mut emit = false;
        {
            let mut inner = lock(&self.delays.inner);
            if inner
                .active
                .as_ref()
                .is_some_and(|active| active.batch.id == id)
            {
                inner.archive_active(DelayTestState::Cancelled, true, false);
                self.delays.wake.notify_all();
                emit = true;
            }
        }
        if emit {
            self.emit(&[Change::DelayTest]);
        }
    }

    pub fn delay_test_status(&self, id: u32, cursor: u32) -> DelayTestSnapshot {
        let token = {
            let inner = lock(&self.delays.inner);
            match inner.active.as_ref().filter(|active| active.batch.id == id) {
                Some(active) => active.batch.token.clone(),
                None => match inner.archived.as_ref() {
                    Some(archived)
                        if archived.batch.id == id
                            && archived.state != DelayTestState::Superseded =>
                    {
                        archived.batch.token.clone()
                    }
                    _ => return snapshot_for(inner.archived.as_ref(), id, cursor),
                },
            }
        };
        if !self.delay_token_valid(&token) {
            let mut inner = lock(&self.delays.inner);
            if inner
                .active
                .as_ref()
                .is_some_and(|active| active.batch.id == id)
            {
                inner.supersede_active(true);
                self.delays.wake.notify_all();
            }
            if let Some(archived) = inner
                .archived
                .as_mut()
                .filter(|archived| archived.batch.id == id)
                && archived.state != DelayTestState::Superseded
            {
                archived.state = DelayTestState::Superseded;
                archived.clear_results();
                archived.terminal_emit_pending = false;
            }
            return snapshot_for(inner.archived.as_ref(), id, cursor);
        }
        let inner = lock(&self.delays.inner);
        if let Some(active) = inner.active.as_ref().filter(|active| active.batch.id == id) {
            return snapshot_for(Some(active), id, cursor);
        }
        snapshot_for(inner.archived.as_ref(), id, cursor)
    }

    pub(crate) fn invalidate_delays(&self) {
        let mut inner = lock(&self.delays.inner);
        inner.epoch = inner.epoch.wrapping_add(1);
        if inner.supersede_active(true) {
            self.delays.wake.notify_all();
        } else {
            let keep = inner.archived.as_ref().is_some_and(|archived| {
                archived.state == DelayTestState::Superseded && archived.terminal_emit_pending
            });
            if !keep {
                inner.archived = None;
            }
        }
    }

    fn delay_token_valid(&self, token: &Token) -> bool {
        let (epoch, transitioning) = {
            let inner = lock(&self.delays.inner);
            (inner.epoch, inner.config_transitions > 0)
        };
        if transitioning || epoch != token.epoch {
            return false;
        }
        if self
            .config_generation
            .load(std::sync::atomic::Ordering::SeqCst)
            != token.config_generation
        {
            return false;
        }
        let Some(session) = self.engine.session() else {
            return false;
        };
        if session.generation != token.generation {
            return false;
        }
        let Some(origin) = token.session.upgrade() else {
            return false;
        };
        if !Arc::ptr_eq(&session, &origin) {
            return false;
        }
        let (profile, delay_url) = self.store.read(|settings| {
            (
                settings
                    .current()
                    .map(|profile| (profile.id.clone(), profile.updated_at)),
                settings.options.delay_url().to_owned(),
            )
        });
        profile == token.profile && delay_url == token.delay_url
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

    use serde_json::json;

    use super::*;
    use crate::engine::{self, Endpoint, Runner, Runtime, Session};
    use crate::{CoreOptions, EngineState, Listener, Platform, RouteMode};

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("po0-core-{}", util::random_id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn unused_port() -> u16 {
        TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    fn options(dir: &Path) -> CoreOptions {
        CoreOptions {
            data_dir: dir.join("core"),
            platform: Platform::MacOs,
            mihomo_path: std::env::var_os("MIHOMO_BIN").map(PathBuf::from),
            legacy_prefs: None,
            legacy_database: None,
            app_version: "test".into(),
        }
    }

    struct Events {
        changes: Mutex<Vec<(Change, Instant)>>,
        wake: Condvar,
    }

    impl Events {
        fn new() -> Self {
            Self {
                changes: Mutex::new(Vec::new()),
                wake: Condvar::new(),
            }
        }

        fn clear(&self) {
            self.changes.lock().unwrap().clear();
        }

        fn snapshot(&self) -> Vec<(Change, Instant)> {
            self.changes.lock().unwrap().clone()
        }

        fn count(&self, change: Change) -> usize {
            self.snapshot().iter().filter(|(c, _)| *c == change).count()
        }

        fn delay_times(&self) -> Vec<Instant> {
            self.snapshot()
                .into_iter()
                .filter(|(c, _)| *c == Change::DelayTest)
                .map(|(_, at)| at)
                .collect()
        }

        fn wait_for(
            &self,
            timeout: Duration,
            mut pred: impl FnMut(&[(Change, Instant)]) -> bool,
        ) -> bool {
            let deadline = Instant::now() + timeout;
            let mut guard = self.changes.lock().unwrap();
            loop {
                if pred(&guard) {
                    return true;
                }
                let now = Instant::now();
                if now >= deadline {
                    return false;
                }
                let (next, _) = self.wake.wait_timeout(guard, deadline - now).unwrap();
                guard = next;
            }
        }

        fn wait_delay_count(&self, count: usize, timeout: Duration) -> bool {
            self.wait_for(timeout, |changes| {
                changes
                    .iter()
                    .filter(|(c, _)| *c == Change::DelayTest)
                    .count()
                    >= count
            })
        }
    }

    impl Listener for Events {
        fn on_change(&self, change: Change) {
            self.changes.lock().unwrap().push((change, Instant::now()));
            self.wake.notify_all();
        }
    }

    type DelayFn = Arc<dyn Fn(&str) -> u32 + Send + Sync>;

    struct GateState {
        armed: bool,
        entered: usize,
        released: Vec<bool>,
    }

    struct Gate {
        state: Mutex<GateState>,
        wake: Condvar,
    }

    impl Gate {
        fn new() -> Self {
            Self {
                state: Mutex::new(GateState {
                    armed: false,
                    entered: 0,
                    released: Vec::new(),
                }),
                wake: Condvar::new(),
            }
        }

        fn arm(&self) {
            let mut state = self.state.lock().unwrap();
            state.armed = true;
            state.entered = 0;
            state.released.clear();
        }

        fn enter(&self) {
            let mut state = self.state.lock().unwrap();
            if !state.armed {
                return;
            }
            state.entered += 1;
            let ticket = state.entered;
            state.released.push(false);
            self.wake.notify_all();
            while state.armed && !state.released[ticket - 1] {
                state = self.wake.wait(state).unwrap();
            }
        }

        fn wait_entered(&self, count: usize, timeout: Duration) -> bool {
            let deadline = Instant::now() + timeout;
            let mut state = self.state.lock().unwrap();
            loop {
                if state.entered >= count {
                    return true;
                }
                let now = Instant::now();
                if now >= deadline {
                    return false;
                }
                let (next, _) = self.wake.wait_timeout(state, deadline - now).unwrap();
                state = next;
            }
        }

        fn release(&self, ticket: usize) {
            let mut state = self.state.lock().unwrap();
            if ticket >= 1 && ticket <= state.released.len() {
                state.released[ticket - 1] = true;
                self.wake.notify_all();
            }
        }

        fn release_all(&self) {
            let mut state = self.state.lock().unwrap();
            state.armed = false;
            state.entered = 0;
            state.released.clear();
            self.wake.notify_all();
        }
    }

    struct MockState {
        providers: Value,
        proxies: Value,
        delay: DelayFn,
        providers_gate: Gate,
        configs_gate: Gate,
        healthcheck_delay_ms: AtomicU64,
        fail_nodes: Mutex<HashSet<String>>,
        close_nodes: Mutex<HashSet<String>>,
        omit_delay_nodes: Mutex<HashSet<String>>,
        requests: Mutex<Vec<String>>,
        bytes_in: AtomicUsize,
        bytes_out: AtomicUsize,
        current: AtomicUsize,
        max_concurrent: AtomicUsize,
        healthcheck_hits: AtomicUsize,
        providers_hits: AtomicUsize,
        proxies_hits: AtomicUsize,
        put_providers: AtomicUsize,
        configs_puts: AtomicUsize,
        fail_providers: AtomicBool,
    }

    impl MockState {
        fn new(providers: Value, proxies: Value, delay: DelayFn) -> Self {
            Self {
                providers,
                proxies,
                delay,
                providers_gate: Gate::new(),
                configs_gate: Gate::new(),
                healthcheck_delay_ms: AtomicU64::new(0),
                fail_nodes: Mutex::new(HashSet::new()),
                close_nodes: Mutex::new(HashSet::new()),
                omit_delay_nodes: Mutex::new(HashSet::new()),
                requests: Mutex::new(Vec::new()),
                bytes_in: AtomicUsize::new(0),
                bytes_out: AtomicUsize::new(0),
                current: AtomicUsize::new(0),
                max_concurrent: AtomicUsize::new(0),
                healthcheck_hits: AtomicUsize::new(0),
                providers_hits: AtomicUsize::new(0),
                proxies_hits: AtomicUsize::new(0),
                put_providers: AtomicUsize::new(0),
                configs_puts: AtomicUsize::new(0),
                fail_providers: AtomicBool::new(false),
            }
        }

        fn request_paths(&self) -> Vec<String> {
            self.requests.lock().unwrap().clone()
        }

        fn clear_requests(&self) {
            self.requests.lock().unwrap().clear();
        }

        fn node_delay(&self, node: &str) -> u32 {
            (self.delay)(node)
        }
    }

    fn provider_node(name: &str) -> Value {
        json!({ "name": name })
    }

    fn providers_json(entries: &[(&str, &[&str])]) -> Value {
        let mut providers = serde_json::Map::new();
        for (name, nodes) in entries {
            providers.insert(
                (*name).to_owned(),
                json!({
                    "vehicleType": "File",
                    "proxies": nodes.iter().map(|n| provider_node(n)).collect::<Vec<_>>(),
                }),
            );
        }
        json!({ "providers": providers })
    }

    fn proxies_json(names: &[&str]) -> Value {
        let mut proxies = serde_json::Map::new();
        for name in names {
            proxies.insert(
                (*name).to_owned(),
                json!({ "name": name, "type": "Shadowsocks" }),
            );
        }
        json!({ "proxies": proxies })
    }

    fn map_delay(pairs: &[(&str, u32)]) -> DelayFn {
        let map: HashMap<String, u32> = pairs.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect();
        Arc::new(move |name| map.get(name).copied().unwrap_or(100))
    }

    fn node_names(prefix: &str, count: usize) -> Vec<String> {
        (0..count).map(|i| format!("{prefix}-{i:04}")).collect()
    }

    fn find_header_end(buf: &[u8]) -> Option<usize> {
        buf.windows(4).position(|w| w == b"\r\n\r\n")
    }

    fn percent_decode(input: &str) -> String {
        let bytes = input.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%'
                && i + 2 < bytes.len()
                && let Ok(hex) = u8::from_str_radix(&input[i + 1..i + 3], 16)
            {
                out.push(hex);
                i += 3;
            } else {
                out.push(bytes[i]);
                i += 1;
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    fn read_request(stream: &mut UnixStream, state: &MockState) -> Option<(String, String)> {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let header_end = loop {
            let n = stream.read(&mut chunk).ok()?;
            if n == 0 {
                return None;
            }
            buf.extend_from_slice(&chunk[..n]);
            state.bytes_in.fetch_add(n, Ordering::SeqCst);
            if let Some(pos) = find_header_end(&buf) {
                break pos + 4;
            }
        };
        let head = String::from_utf8_lossy(&buf[..header_end]).into_owned();
        let mut lines = head.lines();
        let mut parts = lines.next()?.split_whitespace();
        let method = parts.next()?.to_owned();
        let path = parts.next()?.to_owned();
        let mut content_length = 0usize;
        for line in lines {
            if let Some((key, value)) = line.split_once(':')
                && key.eq_ignore_ascii_case("content-length")
            {
                content_length = value.trim().parse().unwrap_or(0);
            }
        }
        let mut have = buf.len() - header_end;
        while have < content_length {
            let n = stream.read(&mut chunk).ok()?;
            if n == 0 {
                break;
            }
            have += n;
            state.bytes_in.fetch_add(n, Ordering::SeqCst);
        }
        Some((method, path))
    }

    fn respond(stream: &mut UnixStream, state: &MockState, status: &str, body: &str) -> bool {
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        state.bytes_out.fetch_add(reply.len(), Ordering::SeqCst);
        stream.write_all(reply.as_bytes()).is_ok() && stream.flush().is_ok()
    }

    struct InFlight(Arc<MockState>);

    impl Drop for InFlight {
        fn drop(&mut self) {
            self.0.current.fetch_sub(1, Ordering::SeqCst);
        }
    }

    fn healthcheck(stream: &mut UnixStream, state: &Arc<MockState>, node: &str) {
        state.healthcheck_hits.fetch_add(1, Ordering::SeqCst);
        let current = state.current.fetch_add(1, Ordering::SeqCst) + 1;
        state.max_concurrent.fetch_max(current, Ordering::SeqCst);
        let _guard = InFlight(state.clone());
        let delay_ms = state.healthcheck_delay_ms.load(Ordering::SeqCst);
        if delay_ms > 0 {
            thread::sleep(Duration::from_millis(delay_ms));
        }
        if state.close_nodes.lock().unwrap().contains(node) {
            return;
        }
        if state.fail_nodes.lock().unwrap().contains(node) {
            respond(
                stream,
                state,
                "500 Internal Server Error",
                "{\"message\":\"timeout\"}",
            );
            return;
        }
        let body = if state.omit_delay_nodes.lock().unwrap().contains(node) {
            "{}".to_owned()
        } else {
            json!({ "delay": state.node_delay(node) }).to_string()
        };
        respond(stream, state, "200 OK", &body);
    }

    fn handle_connection(mut stream: UnixStream, state: Arc<MockState>) {
        let Some((method, path)) = read_request(&mut stream, &state) else {
            return;
        };
        state
            .requests
            .lock()
            .unwrap()
            .push(format!("{method} {path}"));
        let (route, _query) = path.split_once('?').unwrap_or((path.as_str(), ""));
        let segments: Vec<&str> = route.trim_matches('/').split('/').collect();
        match (method.as_str(), segments.as_slice()) {
            ("GET", ["providers", "proxies"]) => {
                state.providers_hits.fetch_add(1, Ordering::SeqCst);
                state.providers_gate.enter();
                if state.fail_providers.load(Ordering::SeqCst) {
                    respond(
                        &mut stream,
                        &state,
                        "500 Internal Server Error",
                        "{\"message\":\"providers down\"}",
                    );
                } else {
                    let body = state.providers.to_string();
                    respond(&mut stream, &state, "200 OK", &body);
                }
            }
            ("GET", ["proxies"]) => {
                state.proxies_hits.fetch_add(1, Ordering::SeqCst);
                let body = state.proxies.to_string();
                respond(&mut stream, &state, "200 OK", &body);
            }
            ("GET", ["proxies", node]) => {
                let node = percent_decode(node);
                let known = state
                    .proxies
                    .get("proxies")
                    .and_then(Value::as_object)
                    .is_some_and(|map| map.contains_key(&node));
                if known {
                    let body = json!({ "name": node }).to_string();
                    respond(&mut stream, &state, "200 OK", &body);
                } else {
                    respond(
                        &mut stream,
                        &state,
                        "404 Not Found",
                        "{\"message\":\"not found\"}",
                    );
                }
            }
            ("GET", ["proxies", node, "delay"]) => {
                let node = percent_decode(node);
                healthcheck(&mut stream, &state, &node);
            }
            ("GET", ["providers", "proxies", _provider, node, "healthcheck"]) => {
                let node = percent_decode(node);
                healthcheck(&mut stream, &state, &node);
            }
            ("PUT", ["configs"]) => {
                state.configs_puts.fetch_add(1, Ordering::SeqCst);
                state.configs_gate.enter();
                respond(&mut stream, &state, "200 OK", "{}");
            }
            ("PUT", ["providers", "proxies", ..]) => {
                state.put_providers.fetch_add(1, Ordering::SeqCst);
                respond(&mut stream, &state, "200 OK", "{}");
            }
            ("PUT", ["proxies", _group]) => {
                respond(&mut stream, &state, "200 OK", "{}");
            }
            _ => {
                respond(
                    &mut stream,
                    &state,
                    "404 Not Found",
                    "{\"message\":\"not found\"}",
                );
            }
        }
    }

    struct MockController {
        core: Arc<Core>,
        state: Arc<MockState>,
        events: Arc<Events>,
        confirmed: Arc<AtomicBool>,
        stop: Arc<AtomicBool>,
        accept: Option<thread::JoinHandle<()>>,
        handlers: Arc<Mutex<Vec<thread::JoinHandle<()>>>>,
        dir: PathBuf,
    }

    impl Drop for MockController {
        fn drop(&mut self) {
            self.confirmed.store(true, Ordering::SeqCst);
            self.state.providers_gate.release_all();
            self.state.configs_gate.release_all();
            self.core.shutdown();
            self.stop.store(true, Ordering::SeqCst);
            if let Some(accept) = self.accept.take() {
                let _ = accept.join();
            }
            let handlers: Vec<_> = self.handlers.lock().unwrap().drain(..).collect();
            for handler in handlers {
                let _ = handler.join();
            }
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    fn setup(providers: Value, proxies: Value, delay: DelayFn) -> MockController {
        let dir = temp_dir();
        let core = Core::new(options(&dir)).unwrap();
        let events = Arc::new(Events::new());
        core.set_listener(events.clone());
        let confirmed = Arc::new(AtomicBool::new(true));
        let runtime = Runtime::new(
            Platform::MacOs,
            &core.paths.run,
            core.paths.home.clone(),
            RouteMode::SystemProxy,
            None,
            unused_port(),
        )
        .unwrap();
        let Endpoint::Unix(socket) = runtime.controller.endpoint.clone() else {
            panic!("expected unix controller endpoint");
        };
        let listener = UnixListener::bind(&socket).unwrap();
        let state = Arc::new(MockState::new(providers, proxies, delay));
        let accept_state = state.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let handlers = Arc::new(Mutex::new(Vec::new()));
        listener.set_nonblocking(true).unwrap();
        let accept_stop = stop.clone();
        let accept_handlers = handlers.clone();
        let accept = thread::spawn(move || {
            while !accept_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        stream
                            .set_read_timeout(Some(Duration::from_secs(5)))
                            .unwrap();
                        let state = accept_state.clone();
                        let mut handlers = accept_handlers.lock().unwrap();
                        handlers.push(thread::spawn(move || handle_connection(stream, state)));
                        if handlers.len() >= 64 {
                            let mut index = 0;
                            while index < handlers.len() {
                                if handlers[index].is_finished() {
                                    let handle = handlers.remove(index);
                                    let _ = handle.join();
                                } else {
                                    index += 1;
                                }
                            }
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(1));
                    }
                    Err(_) => break,
                }
            }
        });
        let session = Arc::new(Session::new(
            runtime,
            Runner::Controlled(confirmed.clone()),
            1,
        ));
        engine::save_record(&core.paths.run, &session).unwrap();
        core.engine.install(session);
        core.engine.set_state(EngineState::Running);
        events.clear();
        MockController {
            core,
            state,
            events,
            confirmed,
            stop,
            accept: Some(accept),
            handlers,
            dir,
        }
    }

    fn install_session(core: &Core, generation: u64) -> Arc<Session> {
        let runtime = Runtime::new(
            Platform::MacOs,
            &core.paths.run,
            core.paths.home.clone(),
            RouteMode::SystemProxy,
            None,
            unused_port(),
        )
        .unwrap();
        let session = Arc::new(Session::new(
            runtime,
            Runner::Controlled(Arc::new(AtomicBool::new(true))),
            generation,
        ));
        engine::save_record(&core.paths.run, &session).unwrap();
        core.engine.install(session.clone());
        core.engine.set_state(EngineState::Running);
        session
    }

    fn serve_subscription() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let body = "proxies: []\n";
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/yaml\r\nContent-Disposition: attachment; filename=\"sub.yaml\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        format!("http://127.0.0.1:{port}/sub.yaml")
    }

    fn collect_batch(core: &Core, id: u32, timeout: Duration) -> DelayTestSnapshot {
        let deadline = Instant::now() + timeout;
        let mut cursor = 0u32;
        let mut results = Vec::new();
        loop {
            let snapshot = core.delay_test_status(id, cursor);
            results.extend(snapshot.results);
            cursor = snapshot.next_cursor;
            if snapshot.state != DelayTestState::Running {
                return DelayTestSnapshot {
                    results,
                    ..snapshot
                };
            }
            assert!(
                Instant::now() < deadline,
                "batch {id} timed out at {cursor}"
            );
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn result_map(snapshot: &DelayTestSnapshot) -> HashMap<String, (u32, Option<String>)> {
        snapshot
            .results
            .iter()
            .map(|r| (r.name.clone(), (r.delay, r.error.clone())))
            .collect()
    }

    #[test]
    fn batch_matches_single_node_and_shares_provider_lookup() {
        let providers = providers_json(&[
            ("Compatible", &["n1"]),
            ("provider-a", &["n1", "n2", "n3"]),
            ("provider-b", &["n4"]),
        ]);
        let proxies = proxies_json(&["config-1", "config-2"]);
        let delay = map_delay(&[("n1", 111), ("n2", 222), ("n3", 0), ("config-1", 333)]);
        let mock = setup(providers, proxies, delay);
        let state = &mock.state;
        let core = &mock.core;
        state.fail_nodes.lock().unwrap().insert("n4".into());
        state
            .omit_delay_nodes
            .lock()
            .unwrap()
            .insert("config-2".into());

        let expected = [
            ("n1", 111, None),
            ("n2", 222, None),
            ("n3", 0, None),
            ("n4", 0, None),
            ("config-1", 333, None),
            ("config-2", 0, None),
        ];
        for (name, delay, _error) in expected {
            assert_eq!(
                core.test_node_delay((*name).to_owned()).unwrap(),
                delay,
                "single node {name}"
            );
        }
        assert!(matches!(
            core.test_node_delay("ghost".into()),
            Err(CoreError::Invalid(_))
        ));
        let single_paths: Vec<String> = state
            .request_paths()
            .into_iter()
            .filter(|r| {
                r.contains("/healthcheck?")
                    || (r.starts_with("GET /proxies/") && r.contains("/delay?"))
            })
            .collect();
        assert_eq!(single_paths.len(), 6);
        assert!(state.providers_hits.load(Ordering::SeqCst) >= 7);

        mock.events.clear();
        assert_eq!(core.test_node_delay("n1".into()).unwrap(), 111);
        assert!(
            mock.events
                .snapshot()
                .iter()
                .any(|(c, _)| *c == Change::Status)
        );
        mock.events.clear();
        state.clear_requests();
        let providers_before = state.providers_hits.load(Ordering::SeqCst);
        let proxies_before = state.proxies_hits.load(Ordering::SeqCst);

        let batch = core
            .start_delay_test(vec![
                "n1".into(),
                "n2".into(),
                "n3".into(),
                "n4".into(),
                "config-1".into(),
                "config-2".into(),
                "ghost".into(),
                "n1".into(),
            ])
            .unwrap();
        assert_eq!(batch.total, 7);
        let snapshot = collect_batch(core, batch.id, Duration::from_secs(5));
        assert_eq!(snapshot.state, DelayTestState::Completed);
        assert_eq!(snapshot.total, 7);
        assert_eq!(snapshot.done, 7);
        let mut got = result_map(&snapshot);
        assert_eq!(got.len(), 7);
        for (name, delay, error) in expected {
            assert_eq!(
                got.remove(name),
                Some((delay, error.map(str::to_owned))),
                "batch node {name}"
            );
        }
        assert_eq!(
            got.remove("ghost"),
            Some((0, Some("no such node".to_owned())))
        );
        assert!(got.is_empty());
        assert_eq!(
            state.providers_hits.load(Ordering::SeqCst) - providers_before,
            1
        );
        assert_eq!(
            state.proxies_hits.load(Ordering::SeqCst) - proxies_before,
            1
        );
        let batch_paths: Vec<String> = state
            .request_paths()
            .into_iter()
            .filter(|r| {
                r.contains("/healthcheck?")
                    || (r.starts_with("GET /proxies/") && r.contains("/delay?"))
            })
            .collect();
        let mut single_sorted = single_paths.clone();
        single_sorted.sort();
        let mut batch_sorted = batch_paths.clone();
        batch_sorted.sort();
        assert_eq!(batch_sorted, single_sorted);
        let changes: Vec<Change> = mock.events.snapshot().into_iter().map(|(c, _)| c).collect();
        assert!(!changes.is_empty());
        assert!(
            changes.iter().all(|c| *c == Change::DelayTest),
            "{changes:?}"
        );

        let all = core.delay_test_status(batch.id, 0);
        assert_eq!(all.results.len(), 7);
        assert_eq!(all.next_cursor, 7);
        let tail = core.delay_test_status(batch.id, 3);
        assert_eq!(tail.results.len(), 4);
        assert_eq!(tail.next_cursor, 7);
        assert_eq!(tail.results, all.results[3..]);
        let beyond = core.delay_test_status(batch.id, 99);
        assert!(beyond.results.is_empty());
        assert_eq!(beyond.next_cursor, 7);
    }

    #[test]
    fn batch_is_bounded_parallel_and_commits_progressively() {
        let names = node_names("s", 40);
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mock = setup(
            providers_json(&[("provider-a", &refs)]),
            proxies_json(&[]),
            map_delay(&[]),
        );
        let core = &mock.core;
        let state = &mock.state;
        state.healthcheck_delay_ms.store(40, Ordering::SeqCst);
        let start = Instant::now();
        let batch = core.start_delay_test(names.clone()).unwrap();
        assert_eq!(batch.total, 40);
        assert!(mock.events.wait_delay_count(1, Duration::from_secs(3)));
        let first_event = mock.events.delay_times()[0];
        let early = core.delay_test_status(batch.id, 0);
        assert_eq!(early.state, DelayTestState::Running);
        assert!(!early.results.is_empty());
        assert!(early.done < 40);
        let snapshot = collect_batch(core, batch.id, Duration::from_secs(10));
        let elapsed = start.elapsed();
        assert_eq!(snapshot.state, DelayTestState::Completed);
        assert_eq!(snapshot.results.len(), 40);
        let mut seen: HashMap<String, u32> = HashMap::new();
        for result in &snapshot.results {
            seen.insert(result.name.clone(), result.delay);
        }
        for name in &names {
            assert_eq!(seen.get(name), Some(&100));
        }
        let max = state.max_concurrent.load(Ordering::SeqCst);
        assert!(max <= 6, "max concurrency {max}");
        assert!(max >= 2, "max concurrency {max}");
        let events = mock.events.delay_times();
        assert!(events.len() >= 2, "events {}", events.len());
        assert!(events.len() < 40, "events {}", events.len());
        assert!(
            mock.events
                .snapshot()
                .iter()
                .all(|(c, _)| *c == Change::DelayTest)
        );
        let first_latency = first_event.duration_since(start);
        assert!(first_latency < elapsed);
        println!(
            "progressive: first_result={:?} total={:?} events={} max_concurrent={}",
            first_latency,
            elapsed,
            events.len(),
            max
        );
    }

    #[test]
    fn commit_deadline_flushes_pending_results_without_completion_event() {
        let fast_names = node_names("f6", 5);
        let fast_delays = [20u64, 35, 45, 60, 90];
        let closure_names = fast_names.clone();
        let delay: DelayFn = Arc::new(move |name| {
            if let Some(index) = closure_names.iter().position(|fast| fast == name) {
                thread::sleep(Duration::from_millis(fast_delays[index]));
                fast_delays[index] as u32
            } else {
                thread::sleep(Duration::from_millis(DELAY_TIMEOUT_MS.into()));
                DELAY_TIMEOUT_MS
            }
        });
        let mut names = fast_names.clone();
        names.push("f6-slow".into());
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mock = setup(
            providers_json(&[("provider-a", &refs)]),
            proxies_json(&[]),
            delay,
        );
        let core = &mock.core;

        let start = Instant::now();
        let batch = core.start_delay_test(names).unwrap();
        assert_eq!(batch.total, 6);
        assert!(mock.events.wait_delay_count(1, Duration::from_secs(3)));
        let first_latency = mock.events.delay_times()[0].duration_since(start);
        assert!(
            first_latency < Duration::from_millis(150),
            "first={first_latency:?}"
        );

        // A busy scheduler can delay a fast result past the first deadline.
        let deadline = Instant::now() + Duration::from_secs(2);
        let partial = loop {
            let snapshot = core.delay_test_status(batch.id, 0);
            if snapshot.done == 5 {
                break snapshot;
            }
            assert!(
                Instant::now() < deadline,
                "pending results were not committed: {snapshot:?}"
            );
            thread::sleep(Duration::from_millis(10));
        };
        let committed_at = Instant::now().duration_since(start);
        assert!(
            committed_at < Duration::from_secs(2),
            "merged={committed_at:?}"
        );
        assert_eq!(partial.state, DelayTestState::Running);
        assert!(mock.events.wait_delay_count(2, Duration::from_secs(1)));
        let times = mock.events.delay_times();
        assert!(times.len() >= 2);
        let commit_gap = times[1].duration_since(times[0]);
        assert!(
            commit_gap >= Duration::from_millis(140),
            "pending results committed early: {commit_gap:?}"
        );

        assert_eq!(partial.total, 6);
        assert_eq!(partial.done, 5);
        let got = result_map(&partial);
        for (index, name) in fast_names.iter().enumerate() {
            assert_eq!(got.get(name), Some(&(fast_delays[index] as u32, None)));
        }
        assert!(!got.contains_key("f6-slow"));

        let done = collect_batch(core, batch.id, Duration::from_secs(8));
        assert_eq!(done.state, DelayTestState::Completed);
        assert_eq!(done.total, 6);
        assert_eq!(done.done, 6);
        let got = result_map(&done);
        for (index, name) in fast_names.iter().enumerate() {
            assert_eq!(got.get(name), Some(&(fast_delays[index] as u32, None)));
        }
        assert_eq!(got.get("f6-slow"), Some(&(DELAY_TIMEOUT_MS, None)));
        let total_events = mock.events.count(Change::DelayTest);
        assert!(
            (3..=6).contains(&total_events),
            "unexpected event count: {total_events}"
        );
    }

    #[test]
    fn cancel_keeps_committed_results_and_stops_events() {
        let names = node_names("c", 12);
        let c_refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let fresh = node_names("fresh", 3);
        let f_refs: Vec<&str> = fresh.iter().map(String::as_str).collect();
        let mock = setup(
            providers_json(&[("provider-a", &c_refs), ("provider-b", &f_refs)]),
            proxies_json(&[]),
            map_delay(&[]),
        );
        let core = &mock.core;
        let state = &mock.state;
        state.healthcheck_delay_ms.store(150, Ordering::SeqCst);
        let batch = core.start_delay_test(names.clone()).unwrap();
        assert!(mock.events.wait_delay_count(1, Duration::from_secs(3)));
        let running = core.delay_test_status(batch.id, 0);
        assert_eq!(running.state, DelayTestState::Running);
        assert!(!running.results.is_empty());
        let events_before = mock.events.delay_times().len();
        let cancelled_at = Instant::now();
        core.cancel_delay_test(batch.id);
        assert!(cancelled_at.elapsed() < Duration::from_millis(100));
        let after = core.delay_test_status(batch.id, 0);
        assert_eq!(after.state, DelayTestState::Cancelled);
        assert_eq!(after.results.len(), after.done as usize);
        assert!(after.done >= 1 && after.done < 12);
        assert_eq!(mock.events.delay_times().len(), events_before + 1);
        core.cancel_delay_test(batch.id);
        core.cancel_delay_test(batch.id.wrapping_add(99));
        thread::sleep(Duration::from_millis(250));
        assert_eq!(mock.events.delay_times().len(), events_before + 1);
        assert_eq!(
            core.delay_test_status(batch.id, 0).state,
            DelayTestState::Cancelled
        );

        state.healthcheck_delay_ms.store(0, Ordering::SeqCst);
        let next = core.start_delay_test(fresh.clone()).unwrap();
        let done = collect_batch(core, next.id, Duration::from_secs(3));
        assert_eq!(done.state, DelayTestState::Completed);
        assert_eq!(done.total, 3);
        let got = result_map(&done);
        for name in &fresh {
            assert_eq!(got.get(name), Some(&(100, None)));
        }
        let old = core.delay_test_status(batch.id, 0);
        assert_eq!(old.state, DelayTestState::Superseded);
        assert_eq!(old.total, 0);
        assert!(old.results.is_empty());
        let total_events = mock.events.delay_times().len();
        assert_eq!(total_events, events_before + 1 + 2);
        thread::sleep(Duration::from_millis(250));
        assert_eq!(mock.events.delay_times().len(), total_events);
    }

    #[test]
    fn new_batch_supersedes_running_batch_with_terminal_event() {
        let a_names = node_names("a", 18);
        let a_refs: Vec<&str> = a_names.iter().map(String::as_str).collect();
        let b_names = node_names("b", 3);
        let b_refs: Vec<&str> = b_names.iter().map(String::as_str).collect();
        let mock = setup(
            providers_json(&[("provider-a", &a_refs), ("provider-b", &b_refs)]),
            proxies_json(&[]),
            map_delay(&[]),
        );
        let core = &mock.core;
        let state = &mock.state;
        state.healthcheck_delay_ms.store(120, Ordering::SeqCst);
        let first = core.start_delay_test(a_names.clone()).unwrap();
        assert!(mock.events.wait_delay_count(1, Duration::from_secs(3)));
        let events_before = mock.events.delay_times().len();
        state.healthcheck_delay_ms.store(0, Ordering::SeqCst);
        let second = core.start_delay_test(b_names.clone()).unwrap();
        let old = core.delay_test_status(first.id, 0);
        assert_eq!(old.state, DelayTestState::Superseded);
        assert_eq!(old.total, 0);
        assert!(old.results.is_empty());
        let done = collect_batch(core, second.id, Duration::from_secs(3));
        assert_eq!(done.state, DelayTestState::Completed);
        assert_eq!(done.total, 3);
        let got = result_map(&done);
        for name in &b_names {
            assert_eq!(got.get(name), Some(&(100, None)));
        }
        assert!(got.keys().all(|name| b_names.contains(name)));
        let events_after = mock.events.delay_times().len();
        assert_eq!(events_after - events_before, 3);
        assert_eq!(
            core.delay_test_status(first.id, 0).state,
            DelayTestState::Superseded
        );
        thread::sleep(Duration::from_millis(250));
        assert_eq!(mock.events.delay_times().len(), events_after);
        assert!(
            mock.events
                .snapshot()
                .iter()
                .all(|(c, _)| *c == Change::DelayTest)
        );
    }

    #[test]
    fn provider_update_supersedes_running_batch() {
        let names = node_names("p", 12);
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mock = setup(
            providers_json(&[("provider-a", &refs)]),
            proxies_json(&[]),
            map_delay(&[]),
        );
        let core = &mock.core;
        let state = &mock.state;
        state.healthcheck_delay_ms.store(200, Ordering::SeqCst);
        let batch = core.start_delay_test(names.clone()).unwrap();
        mock.events.clear();
        core.update_provider(ProviderKind::Proxy, "provider-a".into())
            .unwrap();
        assert_eq!(state.put_providers.load(Ordering::SeqCst), 1);
        let immediate = core.delay_test_status(batch.id, 0);
        assert_eq!(immediate.state, DelayTestState::Superseded);
        assert!(immediate.results.is_empty());
        assert!(
            mock.events
                .snapshot()
                .iter()
                .any(|(c, _)| *c == Change::Groups)
        );
        assert!(
            mock.events.wait_delay_count(1, Duration::from_secs(3)),
            "missing terminal DelayTest event after provider update"
        );
        assert_eq!(mock.events.count(Change::DelayTest), 1);
        thread::sleep(Duration::from_millis(250));
        assert_eq!(mock.events.count(Change::DelayTest), 1);
        assert_eq!(
            core.delay_test_status(batch.id, 0).state,
            DelayTestState::Superseded
        );
        state.healthcheck_delay_ms.store(0, Ordering::SeqCst);
        let next = core.start_delay_test(names[..2].to_vec()).unwrap();
        let done = collect_batch(core, next.id, Duration::from_secs(3));
        assert_eq!(done.state, DelayTestState::Completed);
        assert_eq!(done.total, 2);
    }

    #[test]
    fn profile_switch_supersedes_running_batch() {
        let names = node_names("ps", 12);
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mock = setup(
            providers_json(&[("provider-a", &refs)]),
            proxies_json(&[]),
            map_delay(&[]),
        );
        let core = &mock.core;
        let state = &mock.state;
        let links = core.import_links("vless://u@h:1#b".into()).unwrap().profile;
        assert!(links.selected);
        let sub = core.add_subscription(serve_subscription()).unwrap();
        assert!(!sub.selected);
        mock.events.clear();
        state.healthcheck_delay_ms.store(200, Ordering::SeqCst);
        let batch = core.start_delay_test(names.clone()).unwrap();
        mock.events.clear();
        core.select_profile(sub.id.clone()).unwrap();
        assert_eq!(core.status().profile_id.as_deref(), Some(sub.id.as_str()));
        let immediate = core.delay_test_status(batch.id, 0);
        assert_eq!(immediate.state, DelayTestState::Superseded);
        assert!(immediate.results.is_empty());
        assert!(
            mock.events.wait_delay_count(1, Duration::from_secs(3)),
            "missing terminal event after profile switch"
        );
        assert_eq!(mock.events.count(Change::DelayTest), 1);
        thread::sleep(Duration::from_millis(250));
        assert_eq!(mock.events.count(Change::DelayTest), 1);
        state.healthcheck_delay_ms.store(0, Ordering::SeqCst);
        let next = core.start_delay_test(names[..2].to_vec()).unwrap();
        let done = collect_batch(core, next.id, Duration::from_secs(3));
        assert_eq!(done.state, DelayTestState::Completed);
        assert_eq!(done.total, 2);
    }

    #[test]
    fn delay_url_change_supersedes_and_new_batch_uses_new_url() {
        let names = node_names("du", 12);
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mock = setup(
            providers_json(&[("provider-a", &refs)]),
            proxies_json(&[]),
            map_delay(&[]),
        );
        let core = &mock.core;
        let state = &mock.state;
        core.import_links("vless://u@h:1#b".into()).unwrap();
        mock.events.clear();
        state.healthcheck_delay_ms.store(150, Ordering::SeqCst);
        let batch = core.start_delay_test(names.clone()).unwrap();
        mock.events.clear();
        let mut options = core.engine_options();
        options.test_url = "https://example.com/check".into();
        core.set_engine_options(options).unwrap();
        assert!(state.configs_puts.load(Ordering::SeqCst) >= 1);
        let immediate = core.delay_test_status(batch.id, 0);
        assert_eq!(immediate.state, DelayTestState::Superseded);
        assert!(
            mock.events.wait_delay_count(1, Duration::from_secs(3)),
            "missing terminal event after delay url change"
        );
        assert_eq!(mock.events.count(Change::DelayTest), 1);
        thread::sleep(Duration::from_millis(200));
        assert_eq!(mock.events.count(Change::DelayTest), 1);
        state.clear_requests();
        state.healthcheck_delay_ms.store(0, Ordering::SeqCst);
        let next = core.start_delay_test(names[..2].to_vec()).unwrap();
        let done = collect_batch(core, next.id, Duration::from_secs(3));
        assert_eq!(done.state, DelayTestState::Completed);
        assert_eq!(done.total, 2);
        let expected_url = util::encode_component("https://example.com/check");
        let requests = state.request_paths();
        let healthchecks: Vec<&String> = requests
            .iter()
            .filter(|r| r.contains("/healthcheck?"))
            .collect();
        assert_eq!(healthchecks.len(), 2);
        for request in healthchecks {
            assert!(
                request.contains(&format!("url={expected_url}&timeout={DELAY_TIMEOUT_MS}")),
                "request {request}"
            );
        }
    }

    #[test]
    fn engine_stop_restart_and_crash_supersede_running_batch() {
        let names = node_names("e", 12);
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mock = setup(
            providers_json(&[("provider-a", &refs)]),
            proxies_json(&[]),
            map_delay(&[]),
        );
        let core = &mock.core;
        let state = &mock.state;
        state.healthcheck_delay_ms.store(200, Ordering::SeqCst);
        let batch = core.start_delay_test(names.clone()).unwrap();
        mock.events.clear();
        core.stop();
        assert_eq!(core.engine.state(), EngineState::Stopped);
        assert_eq!(
            core.delay_test_status(batch.id, 0).state,
            DelayTestState::Superseded
        );
        assert!(mock.events.wait_delay_count(1, Duration::from_secs(3)));
        assert_eq!(mock.events.count(Change::DelayTest), 1);
        thread::sleep(Duration::from_millis(250));
        assert_eq!(mock.events.count(Change::DelayTest), 1);

        let session = install_session(core, 2);
        mock.events.clear();
        state.healthcheck_delay_ms.store(200, Ordering::SeqCst);
        let crashed = core.start_delay_test(names.clone()).unwrap();
        mock.events.clear();
        core.on_exit(session.generation, "exit status: 1");
        assert!(matches!(core.engine.state(), EngineState::Failed(_)));
        assert_eq!(
            core.delay_test_status(crashed.id, 0).state,
            DelayTestState::Superseded
        );
        assert!(mock.events.wait_delay_count(1, Duration::from_secs(3)));
        assert_eq!(mock.events.count(Change::DelayTest), 1);
        thread::sleep(Duration::from_millis(250));
        assert_eq!(mock.events.count(Change::DelayTest), 1);

        install_session(core, 3);
        state.healthcheck_delay_ms.store(0, Ordering::SeqCst);
        let next = core.start_delay_test(names[..2].to_vec()).unwrap();
        let done = collect_batch(core, next.id, Duration::from_secs(3));
        assert_eq!(done.state, DelayTestState::Completed);
        assert_eq!(done.total, 2);
    }

    #[test]
    fn blocked_providers_during_profile_switch_discards_start() {
        let names = node_names("bps", 3);
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mock = setup(
            providers_json(&[("provider-a", &refs)]),
            proxies_json(&[]),
            map_delay(&[]),
        );
        let core = mock.core.clone();
        let state = mock.state.clone();
        let links = core.import_links("vless://u@h:1#b".into()).unwrap().profile;
        assert!(links.selected);
        let sub = core.add_subscription(serve_subscription()).unwrap();
        assert!(!sub.selected);
        mock.events.clear();
        state.providers_gate.arm();
        let start_core = core.clone();
        let start_names = names.clone();
        let handle = thread::spawn(move || start_core.start_delay_test(start_names));
        assert!(state.providers_gate.wait_entered(1, Duration::from_secs(3)));
        core.select_profile(sub.id.clone()).unwrap();
        state.providers_gate.release(1);
        let batch = handle.join().unwrap().unwrap();
        state.providers_gate.release_all();
        assert_eq!(batch.total, 3);
        assert!(lock(&core.delays.inner).active.is_none());
        let snapshot = core.delay_test_status(batch.id, 0);
        assert_eq!(snapshot.state, DelayTestState::Superseded);
        assert_eq!(snapshot.total, 0);
        assert!(snapshot.results.is_empty());
        assert_eq!(state.healthcheck_hits.load(Ordering::SeqCst), 0);
        assert_eq!(mock.events.count(Change::DelayTest), 0);
    }

    #[test]
    fn blocked_providers_during_provider_update_discards_start() {
        let names = node_names("bpu", 3);
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mock = setup(
            providers_json(&[("provider-a", &refs)]),
            proxies_json(&[]),
            map_delay(&[]),
        );
        let core = mock.core.clone();
        let state = mock.state.clone();
        mock.events.clear();
        state.providers_gate.arm();
        let start_core = core.clone();
        let start_names = names.clone();
        let handle = thread::spawn(move || start_core.start_delay_test(start_names));
        assert!(state.providers_gate.wait_entered(1, Duration::from_secs(3)));
        core.update_provider(ProviderKind::Proxy, "provider-a".into())
            .unwrap();
        state.providers_gate.release(1);
        let batch = handle.join().unwrap().unwrap();
        state.providers_gate.release_all();
        assert_eq!(state.put_providers.load(Ordering::SeqCst), 1);
        assert_eq!(batch.total, 3);
        assert!(lock(&core.delays.inner).active.is_none());
        let snapshot = core.delay_test_status(batch.id, 0);
        assert_eq!(snapshot.state, DelayTestState::Superseded);
        assert_eq!(snapshot.total, 0);
        assert!(snapshot.results.is_empty());
        assert_eq!(state.healthcheck_hits.load(Ordering::SeqCst), 0);
        assert_eq!(mock.events.count(Change::DelayTest), 0);
    }

    #[test]
    fn blocked_providers_during_engine_restart_discards_start() {
        let names = node_names("bpe", 3);
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mock = setup(
            providers_json(&[("provider-a", &refs)]),
            proxies_json(&[]),
            map_delay(&[]),
        );
        let core = mock.core.clone();
        let state = mock.state.clone();
        mock.events.clear();
        state.providers_gate.arm();
        let start_core = core.clone();
        let start_names = names.clone();
        let handle = thread::spawn(move || start_core.start_delay_test(start_names));
        assert!(state.providers_gate.wait_entered(1, Duration::from_secs(3)));
        core.stop();
        assert_eq!(core.engine.state(), EngineState::Stopped);
        install_session(&core, 2);
        state.providers_gate.release(1);
        let batch = handle.join().unwrap().unwrap();
        state.providers_gate.release_all();
        assert_eq!(batch.total, 3);
        assert!(lock(&core.delays.inner).active.is_none());
        let snapshot = core.delay_test_status(batch.id, 0);
        assert_eq!(snapshot.state, DelayTestState::Superseded);
        assert_eq!(snapshot.total, 0);
        assert!(snapshot.results.is_empty());
        assert_eq!(state.healthcheck_hits.load(Ordering::SeqCst), 0);
        assert_eq!(mock.events.count(Change::DelayTest), 0);
        let next = core.start_delay_test(names.clone()).unwrap();
        let done = collect_batch(&core, next.id, Duration::from_secs(3));
        assert_eq!(done.state, DelayTestState::Completed);
        assert_eq!(done.total, 3);
        assert_eq!(state.healthcheck_hits.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn reload_suspended_config_apply_discards_delay_test_start() {
        let names = node_names("rs", 3);
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mock = setup(
            providers_json(&[("provider-a", &refs)]),
            proxies_json(&[]),
            map_delay(&[]),
        );
        let core = mock.core.clone();
        let state = mock.state.clone();
        core.import_links("vless://u@h:1#b".into()).unwrap();
        mock.events.clear();
        let generation = core.status().config_generation;
        let configs_before = state.configs_puts.load(Ordering::SeqCst);
        state.configs_gate.arm();
        let reload_core = core.clone();
        let reload = thread::spawn(move || reload_core.reload());
        assert!(state.configs_gate.wait_entered(1, Duration::from_secs(3)));

        let batch = core.start_delay_test(names.clone()).unwrap();
        assert_eq!(batch.total, 3);
        let snapshot = core.delay_test_status(batch.id, 0);
        assert_eq!(snapshot.state, DelayTestState::Superseded);
        assert_eq!(snapshot.total, 0);
        assert!(snapshot.results.is_empty());
        assert!(lock(&core.delays.inner).active.is_none());
        assert_eq!(state.healthcheck_hits.load(Ordering::SeqCst), 0);

        state.configs_gate.release(1);
        reload.join().unwrap().unwrap();
        state.configs_gate.release_all();
        assert_eq!(
            state.configs_puts.load(Ordering::SeqCst),
            configs_before + 1
        );
        assert_eq!(core.status().config_generation, generation + 1);
        let snapshot = core.delay_test_status(batch.id, 0);
        assert_eq!(snapshot.state, DelayTestState::Superseded);
        assert_eq!(snapshot.total, 0);
        assert!(snapshot.results.is_empty());
        assert_eq!(state.healthcheck_hits.load(Ordering::SeqCst), 0);
        assert!(
            state
                .request_paths()
                .iter()
                .all(|request| !request.contains("healthcheck"))
        );
    }

    #[test]
    fn concurrent_starts_later_intent_wins() {
        let a_names = node_names("a", 3);
        let b_names = node_names("b", 3);
        let a_refs: Vec<&str> = a_names.iter().map(String::as_str).collect();
        let b_refs: Vec<&str> = b_names.iter().map(String::as_str).collect();
        let delay = map_delay(&[
            ("a-0000", 111),
            ("a-0001", 111),
            ("a-0002", 111),
            ("b-0000", 222),
            ("b-0001", 222),
            ("b-0002", 222),
        ]);
        let mock = setup(
            providers_json(&[("provider-a", &a_refs), ("provider-b", &b_refs)]),
            proxies_json(&[]),
            delay,
        );
        let core = mock.core.clone();
        let state = mock.state.clone();
        mock.events.clear();
        state.providers_gate.arm();
        let first_core = core.clone();
        let first_names = a_names.clone();
        let first = thread::spawn(move || first_core.start_delay_test(first_names));
        assert!(state.providers_gate.wait_entered(1, Duration::from_secs(3)));
        let second_core = core.clone();
        let second_names = b_names.clone();
        let second = thread::spawn(move || second_core.start_delay_test(second_names));
        assert!(state.providers_gate.wait_entered(2, Duration::from_secs(3)));
        state.providers_gate.release(2);
        let second_batch = second.join().unwrap().unwrap();
        let done = collect_batch(&core, second_batch.id, Duration::from_secs(3));
        assert_eq!(done.state, DelayTestState::Completed);
        assert_eq!(done.total, 3);
        let events_after_second = mock.events.count(Change::DelayTest);
        state.providers_gate.release(1);
        let first_batch = first.join().unwrap().unwrap();
        state.providers_gate.release_all();
        assert_ne!(first_batch.id, second_batch.id);
        let stale = core.delay_test_status(first_batch.id, 0);
        assert_eq!(stale.state, DelayTestState::Superseded);
        assert_eq!(stale.total, 0);
        assert!(stale.results.is_empty());
        let results: HashMap<&str, u32> = done
            .results
            .iter()
            .map(|result| (result.name.as_str(), result.delay))
            .collect();
        for name in &b_names {
            assert_eq!(results.get(name.as_str()), Some(&222));
        }
        assert!(
            done.results
                .iter()
                .all(|result| b_names.contains(&result.name))
        );
        assert_eq!(state.healthcheck_hits.load(Ordering::SeqCst), 3);
        let requests = state.request_paths();
        assert!(requests.iter().all(|request| !request.contains("a-000")));
        let healthchecks: Vec<&String> = requests
            .iter()
            .filter(|request| request.contains("/healthcheck?"))
            .collect();
        assert_eq!(healthchecks.len(), 3);
        assert!(healthchecks.iter().all(|request| request.contains("b-000")));
        assert!(lock(&core.delays.inner).active.is_none());
        assert!(events_after_second >= 1);
        thread::sleep(Duration::from_millis(150));
        assert_eq!(mock.events.count(Change::DelayTest), events_after_second);
    }

    #[test]
    fn invalidation_stops_workers_from_starting_new_requests() {
        let names = node_names("iv", 12);
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mock = setup(
            providers_json(&[("provider-a", &refs)]),
            proxies_json(&[]),
            map_delay(&[]),
        );
        let core = &mock.core;
        let state = &mock.state;
        state.healthcheck_delay_ms.store(200, Ordering::SeqCst);
        let batch = core.start_delay_test(names.clone()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while state.current.load(Ordering::SeqCst) < 6 {
            assert!(Instant::now() < deadline, "healthchecks did not start");
            thread::sleep(Duration::from_millis(5));
        }
        mock.events.clear();
        core.update_provider(ProviderKind::Proxy, "provider-a".into())
            .unwrap();
        assert_eq!(
            core.delay_test_status(batch.id, 0).state,
            DelayTestState::Superseded
        );
        assert!(
            mock.events.wait_delay_count(1, Duration::from_secs(3)),
            "missing terminal DelayTest event after invalidation"
        );
        thread::sleep(Duration::from_millis(350));
        assert_eq!(state.healthcheck_hits.load(Ordering::SeqCst), 6);
        assert_eq!(mock.events.count(Change::DelayTest), 1);
        assert!(lock(&core.delays.inner).active.is_none());
    }

    #[test]
    fn start_errors_supersede_running_batch_and_empty_batch_completes() {
        let dir = temp_dir();
        let core = Core::new(options(&dir)).unwrap();
        let events = Arc::new(Events::new());
        core.set_listener(events.clone());
        let err = core.start_delay_test(vec!["n1".into()]).unwrap_err();
        assert!(
            matches!(err, CoreError::Engine(ref message) if message == "not connected"),
            "{err:?}"
        );
        core.shutdown();
        let _ = fs::remove_dir_all(&dir);

        let f_names = node_names("f", 3);
        let f_refs: Vec<&str> = f_names.iter().map(String::as_str).collect();
        let g_names = node_names("g", 6);
        let g_refs: Vec<&str> = g_names.iter().map(String::as_str).collect();
        let mock = setup(
            providers_json(&[("provider-a", &f_refs), ("provider-b", &g_refs)]),
            proxies_json(&[]),
            map_delay(&[]),
        );
        let core = &mock.core;
        let state = &mock.state;
        mock.events.clear();
        state.fail_providers.store(true, Ordering::SeqCst);
        let err = core.start_delay_test(f_names.clone()).unwrap_err();
        assert!(matches!(err, CoreError::Engine(_)), "{err:?}");
        assert_eq!(mock.events.count(Change::DelayTest), 0);
        assert_eq!(state.providers_hits.load(Ordering::SeqCst), 1);
        state.fail_providers.store(false, Ordering::SeqCst);

        state.healthcheck_delay_ms.store(100, Ordering::SeqCst);
        let running = core.start_delay_test(g_names.clone()).unwrap();
        mock.events.clear();
        state.fail_providers.store(true, Ordering::SeqCst);
        let err = core.start_delay_test(f_names.clone()).unwrap_err();
        assert!(matches!(err, CoreError::Engine(_)), "{err:?}");
        assert!(lock(&core.delays.inner).active.is_none());
        let snapshot = core.delay_test_status(running.id, 0);
        assert_eq!(snapshot.state, DelayTestState::Superseded);
        assert_eq!(snapshot.total, 0);
        assert!(snapshot.results.is_empty());
        thread::sleep(Duration::from_millis(250));
        assert_eq!(mock.events.count(Change::DelayTest), 1);
        state.fail_providers.store(false, Ordering::SeqCst);

        mock.events.clear();
        let before = state.providers_hits.load(Ordering::SeqCst);
        let empty = core.start_delay_test(Vec::new()).unwrap();
        assert_eq!(empty.total, 0);
        assert_eq!(state.providers_hits.load(Ordering::SeqCst), before);
        assert_eq!(mock.events.count(Change::DelayTest), 1);
        let snapshot = core.delay_test_status(empty.id, 0);
        assert_eq!(snapshot.state, DelayTestState::Completed);
        assert_eq!(snapshot.total, 0);
        assert!(snapshot.results.is_empty());
    }

    #[test]
    fn supersede_and_cancel_do_not_wait_for_in_flight() {
        let slow_names = node_names("old", 6);
        let slow_refs: Vec<&str> = slow_names.iter().map(String::as_str).collect();
        let fast_names = node_names("new", 3);
        let fast_refs: Vec<&str> = fast_names.iter().map(String::as_str).collect();
        let mock = setup(
            providers_json(&[("provider-old", &slow_refs), ("provider-new", &fast_refs)]),
            proxies_json(&[]),
            map_delay(&[]),
        );
        let core = &mock.core;
        let state = &mock.state;
        state.healthcheck_delay_ms.store(300, Ordering::SeqCst);
        let old = core.start_delay_test(slow_names.clone()).unwrap();
        let wait_in_flight = Instant::now() + Duration::from_secs(2);
        while state.current.load(Ordering::SeqCst) < 6 {
            assert!(
                Instant::now() < wait_in_flight,
                "old batch did not reach 6 in-flight"
            );
            thread::sleep(Duration::from_millis(1));
        }
        let hits_before = state.healthcheck_hits.load(Ordering::SeqCst);
        assert_eq!(hits_before, 6);
        mock.events.clear();
        state.healthcheck_delay_ms.store(0, Ordering::SeqCst);
        let start_new = Instant::now();
        let new_batch = core.start_delay_test(fast_names.clone()).unwrap();
        let start_returned = start_new.elapsed();
        assert!(
            start_returned < Duration::from_millis(100),
            "start_delay_test blocked {start_returned:?}"
        );
        assert_eq!(
            core.delay_test_status(old.id, 0).state,
            DelayTestState::Superseded
        );
        assert!(
            mock.events.wait_delay_count(2, Duration::from_secs(3)),
            "new batch first result not visible"
        );
        let delay_times = mock.events.delay_times();
        let terminal_latency = delay_times[0].duration_since(start_new);
        assert!(
            terminal_latency < Duration::from_millis(100),
            "old batch terminal event was not immediate: {terminal_latency:?}"
        );
        let first_latency = delay_times[1].duration_since(start_new);
        let done = collect_batch(core, new_batch.id, Duration::from_secs(3));
        assert_eq!(done.state, DelayTestState::Completed);
        assert_eq!(done.total, 3);
        let got = result_map(&done);
        for name in &fast_names {
            assert_eq!(got.get(name), Some(&(100, None)));
        }
        assert!(
            first_latency >= Duration::from_millis(150),
            "new batch did not wait for old permits: {first_latency:?}"
        );
        let total_hits = state.healthcheck_hits.load(Ordering::SeqCst);
        assert_eq!(
            total_hits,
            6 + 3,
            "old workers retried after supersede: {total_hits}"
        );
        assert!(
            mock.events
                .snapshot()
                .iter()
                .all(|(c, _)| *c == Change::DelayTest)
        );
        let events_after_new = mock.events.delay_times().len();
        thread::sleep(Duration::from_millis(350));
        assert_eq!(mock.events.delay_times().len(), events_after_new);
        assert_eq!(
            core.delay_test_status(old.id, 0).state,
            DelayTestState::Superseded
        );
        println!(
            "supersede_wait: start_returned={start_returned:?} new_first_result={first_latency:?} old_in_flight=6 new_jobs=3"
        );

        state.healthcheck_delay_ms.store(300, Ordering::SeqCst);
        mock.events.clear();
        let hits_start = state.healthcheck_hits.load(Ordering::SeqCst);
        let batch = core.start_delay_test(slow_names.clone()).unwrap();
        let wait_in_flight = Instant::now() + Duration::from_secs(2);
        while state.healthcheck_hits.load(Ordering::SeqCst) < hits_start + 6 {
            assert!(
                Instant::now() < wait_in_flight,
                "cancel batch did not reach 6 in-flight"
            );
            thread::sleep(Duration::from_millis(1));
        }
        let cancel_start = Instant::now();
        core.cancel_delay_test(batch.id);
        let cancel_elapsed = cancel_start.elapsed();
        assert!(
            cancel_elapsed < Duration::from_millis(100),
            "cancel blocked {cancel_elapsed:?}"
        );
        assert_eq!(
            core.delay_test_status(batch.id, 0).state,
            DelayTestState::Cancelled
        );
        thread::sleep(Duration::from_millis(400));
        assert_eq!(
            state.healthcheck_hits.load(Ordering::SeqCst),
            hits_start + 6,
            "cancelled workers started new requests"
        );
        assert_eq!(mock.events.count(Change::DelayTest), 1);
        println!("cancel: returned_in={cancel_elapsed:?} requests_after_cancel=0");
    }

    #[test]
    fn per_node_baseline_measurement() {
        let names = node_names("n", 2000);
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mock = setup(
            providers_json(&[("provider-a", &refs)]),
            proxies_json(&[]),
            map_delay(&[]),
        );
        let core = &mock.core;
        let state = &mock.state;
        for scale in [100usize, 500, 1000, 2000] {
            let subset = &names[..scale];
            let providers_before = state.providers_hits.load(Ordering::SeqCst);
            let health_before = state.healthcheck_hits.load(Ordering::SeqCst);
            let bytes_in_before = state.bytes_in.load(Ordering::SeqCst);
            let bytes_out_before = state.bytes_out.load(Ordering::SeqCst);
            mock.events.clear();
            let mut old_results: HashMap<String, u32> = HashMap::with_capacity(scale);
            let old_start = Instant::now();
            for name in subset {
                let delay = core.test_node_delay(name.clone()).unwrap();
                assert!(old_results.insert(name.clone(), delay).is_none());
            }
            let old_core_elapsed = old_start.elapsed();
            let old_merge_start = Instant::now();
            let base: Vec<(String, u32)> = subset.iter().map(|name| (name.clone(), 0)).collect();
            let mut merged = base.clone();
            for (name, delay) in &old_results {
                merged = merged
                    .into_iter()
                    .map(|(node, value)| {
                        if node == *name {
                            (node, *delay)
                        } else {
                            (node, value)
                        }
                    })
                    .collect();
            }
            let old_merge_elapsed = old_merge_start.elapsed();
            let old_providers = state.providers_hits.load(Ordering::SeqCst) - providers_before;
            let old_health = state.healthcheck_hits.load(Ordering::SeqCst) - health_before;
            let old_bytes_in = state.bytes_in.load(Ordering::SeqCst) - bytes_in_before;
            let old_bytes_out = state.bytes_out.load(Ordering::SeqCst) - bytes_out_before;
            let old_events = mock.events.count(Change::Status);
            assert_eq!(old_providers, scale);
            assert_eq!(old_health, scale);
            assert_eq!(old_events, scale);
            assert_eq!(merged.len(), scale);

            let providers_before = state.providers_hits.load(Ordering::SeqCst);
            let health_before = state.healthcheck_hits.load(Ordering::SeqCst);
            let bytes_in_before = state.bytes_in.load(Ordering::SeqCst);
            let bytes_out_before = state.bytes_out.load(Ordering::SeqCst);
            mock.events.clear();
            let new_start = Instant::now();
            let batch = core.start_delay_test(subset.to_vec()).unwrap();
            let snapshot = collect_batch(core, batch.id, Duration::from_secs(5));
            let new_elapsed = new_start.elapsed();
            assert_eq!(snapshot.state, DelayTestState::Completed);
            let new_merge_start = Instant::now();
            let mut local: HashMap<String, u32> = HashMap::with_capacity(scale);
            for result in &snapshot.results {
                local.insert(result.name.clone(), result.delay);
            }
            let mut next = base.clone();
            for node in &mut next {
                if let Some(delay) = local.get(&node.0) {
                    node.1 = *delay;
                }
            }
            let new_merge_elapsed = new_merge_start.elapsed();
            assert_eq!(next.len(), scale);
            let new_providers = state.providers_hits.load(Ordering::SeqCst) - providers_before;
            let new_health = state.healthcheck_hits.load(Ordering::SeqCst) - health_before;
            let new_bytes_in = state.bytes_in.load(Ordering::SeqCst) - bytes_in_before;
            let new_bytes_out = state.bytes_out.load(Ordering::SeqCst) - bytes_out_before;
            let new_events = mock.events.count(Change::DelayTest);
            assert_eq!(new_providers, 1);
            assert_eq!(new_health, scale);
            assert_eq!(mock.events.count(Change::Status), 0);
            println!(
                "scale={scale} old: core={old_core_elapsed:?} merge={old_merge_elapsed:?} providers={old_providers} healthchecks={old_health} events={old_events} bytes_in={old_bytes_in} bytes_out={old_bytes_out} | new: core={new_elapsed:?} merge={new_merge_elapsed:?} providers={new_providers} healthchecks={new_health} events={new_events} bytes_in={new_bytes_in} bytes_out={new_bytes_out}"
            );
        }
    }

    #[test]
    fn scale_batches_and_local_merge_cost() {
        let names = node_names("n", 4000);
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let delay: DelayFn = Arc::new(|name| {
            name.strip_prefix("n-")
                .and_then(|index| index.parse::<u32>().ok())
                .map_or(100, |index| 100 + index)
        });
        let mock = setup(
            providers_json(&[("provider-a", &refs)]),
            proxies_json(&[]),
            delay,
        );
        let core = &mock.core;
        let state = &mock.state;
        let mut merge_2000 = Duration::ZERO;
        for scale in [100usize, 500, 1000, 2000, 4000] {
            mock.events.clear();
            state.clear_requests();
            let providers_before = state.providers_hits.load(Ordering::SeqCst);
            let bytes_in_before = state.bytes_in.load(Ordering::SeqCst);
            let bytes_out_before = state.bytes_out.load(Ordering::SeqCst);
            let start = Instant::now();
            let batch = core.start_delay_test(names[..scale].to_vec()).unwrap();
            assert_eq!(batch.total, scale as u32);
            let deadline = Instant::now() + Duration::from_secs(60);
            let snapshot = loop {
                let snapshot = core.delay_test_status(batch.id, 0);
                if snapshot.state != DelayTestState::Running {
                    break snapshot;
                }
                assert!(Instant::now() < deadline, "scale {scale} timed out");
                thread::sleep(Duration::from_millis(1));
            };
            let times = mock.events.delay_times();
            let first_latency = times
                .first()
                .map(|at| at.duration_since(start))
                .unwrap_or_default();
            let total = times
                .last()
                .map(|at| at.duration_since(start))
                .unwrap_or_else(|| start.elapsed());
            assert_eq!(snapshot.state, DelayTestState::Completed);
            assert_eq!(snapshot.total, scale as u32);
            assert_eq!(snapshot.done, scale as u32);
            assert_eq!(snapshot.results.len(), scale);
            let mut got: HashMap<String, u32> = HashMap::with_capacity(scale);
            for result in &snapshot.results {
                assert_eq!(result.error, None);
                assert!(got.insert(result.name.clone(), result.delay).is_none());
            }
            for (index, name) in names[..scale].iter().enumerate() {
                assert_eq!(got.get(name), Some(&(100 + index as u32)));
            }
            assert_eq!(got.len(), scale);
            assert_eq!(
                state.providers_hits.load(Ordering::SeqCst) - providers_before,
                1
            );
            assert!(state.healthcheck_hits.load(Ordering::SeqCst) >= scale);
            let request_bytes = state.bytes_in.load(Ordering::SeqCst) - bytes_in_before;
            let response_bytes = state.bytes_out.load(Ordering::SeqCst) - bytes_out_before;
            let snapshot_bytes = serde_json::to_vec(&snapshot).unwrap().len();
            let events = times.len();
            assert!(events >= 2, "scale {scale} events {events}");
            assert!(events < scale / 4 + 4, "scale {scale} events {events}");
            assert!(
                mock.events
                    .snapshot()
                    .iter()
                    .all(|(c, _)| *c == Change::DelayTest)
            );
            println!(
                "scale={scale} total={total:?} first_result={first_latency:?} events={events} requests={} providers_requests=1 snapshot_json_bytes={snapshot_bytes} controller_bytes_in={request_bytes} controller_bytes_out={response_bytes}",
                state.request_paths().len()
            );
            if scale == 2000 {
                let existing: Vec<(String, u32)> = names[..scale]
                    .iter()
                    .map(|name| (name.clone(), 0))
                    .collect();
                let mut delays: HashMap<String, u32> = HashMap::with_capacity(scale);
                let merge_start = Instant::now();
                for result in &snapshot.results {
                    delays.insert(result.name.clone(), result.delay);
                }
                let merged: Vec<(String, u32)> = existing
                    .iter()
                    .map(|(name, _)| (name.clone(), delays.get(name).copied().unwrap_or(0)))
                    .collect();
                merge_2000 = merge_start.elapsed();
                std::hint::black_box(&merged);
                assert!(
                    merge_2000 < Duration::from_millis(20),
                    "2000-node local merge took {merge_2000:?}"
                );
            }
        }
        println!("local_merge_2000={merge_2000:?}");
    }
}
