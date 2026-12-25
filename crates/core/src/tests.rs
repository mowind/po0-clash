use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::AtomicUsize;

use super::*;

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

#[derive(Default)]
struct Counter(AtomicUsize);

impl Listener for Counter {
    fn on_change(&self, _change: Change) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn imports_links_into_one_profile() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let counter = Arc::new(Counter::default());
    core.set_listener(counter.clone());
    let first = core
        .import_links("ss://YWVzLTEyOC1nY206cA@1.1.1.1:1#a\nvless://u@h:1#b".into())
        .unwrap();
    assert_eq!(first.added, 2);
    assert!(first.profile.selected);
    assert_eq!(first.profile.kind, ProfileKind::Links);
    let again = core
        .import_links("vless://u@h:1#b\ntrojan://p@h:2#c".into())
        .unwrap();
    assert_eq!(again.added, 1);
    assert_eq!(again.profile.id, first.profile.id);
    assert_eq!(core.profiles().len(), 1);
    assert!(core.import_links("nothing here".into()).is_err());
    assert!(counter.0.load(Ordering::SeqCst) > 0);
    assert_eq!(core.status().profile_id, Some(first.profile.id.clone()));
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn import_links_does_not_count_links_mihomo_skips() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let imported = core
        .import_links(
            "vless://u@h:1#a\nwireguard://whatever#bad\ntsubasa://pw@example.com:15300?transport=quic#bad2\nvless://u@h:2#b\ntrojan://p@h:2#c"
                .into(),
        )
        .unwrap();
    assert_eq!(imported.added, 3);
    assert_eq!(
        core.share_nodes(imported.profile.id.clone()).unwrap().len(),
        3
    );
    let again = core.import_links("wireguard://whatever#bad".into());
    assert!(again.is_err());
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn appending_links_keeps_existing_links_that_rust_cannot_parse() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let imported = core.import_links("trojan://p@h:2#two".into()).unwrap();
    let id = imported.profile.id.clone();
    let existing =
        "hy2://test@example.org:443-445#hop\nwireguard://whatever#bad\ntrojan://p@h:2#two";
    core.save_profile_content(id.clone(), existing.into())
        .unwrap();
    let appended = core.import_links("vless://u@h:1#new".into()).unwrap();
    assert_eq!(appended.added, 1);
    let content = core.profile_content(id.clone()).unwrap();
    assert_eq!(
        content.lines().collect::<Vec<_>>(),
        [
            "hy2://test@example.org:443-445#hop",
            "wireguard://whatever#bad",
            "trojan://p@h:2#two",
            "vless://u@h:1#new",
        ]
    );
    let names = |core: &Core| {
        core.share_nodes(id.clone())
            .unwrap()
            .into_iter()
            .map(|node| node.name)
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&core), ["hop", "two", "new"]);
    core.rename_share_node(id.clone(), "hop".into(), "Hop".into())
        .unwrap();
    let content = core.profile_content(id.clone()).unwrap();
    assert!(content.contains("hy2://test@example.org:443-445#Hop"));
    assert!(content.contains("wireguard://whatever#bad"));
    assert!(content.contains("trojan://p@h:2#two"));
    assert!(content.contains("vless://u@h:1#new"));
    core.remove_share_node(id.clone(), "new".into()).unwrap();
    let content = core.profile_content(id.clone()).unwrap();
    assert_eq!(
        content.lines().collect::<Vec<_>>(),
        [
            "hy2://test@example.org:443-445#Hop",
            "wireguard://whatever#bad",
            "trojan://p@h:2#two",
        ]
    );
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_corrupt_session_record_blocks_startup_and_is_left_alone() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let run_dir = core.paths.run.clone();
    core.shutdown();
    drop(core);
    fs::create_dir_all(&run_dir).unwrap();
    let record = run_dir.join("session.json");
    fs::write(&record, b"{not json").unwrap();
    let error = match Core::new(options(&dir)) {
        Ok(_) => panic!("a corrupt session record must block startup"),
        Err(error) => error.to_string(),
    };
    assert!(
        error.contains("cannot parse the previous session record"),
        "{error}"
    );
    assert_eq!(fs::read(&record).unwrap(), b"{not json");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn preview_and_import_agree_on_validity_and_names() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let text = "vless://u@example.com#A\nvless://u@example.com:443#A\nvless://u@h:1#A";
    let review = share_link_preview::preview_share_links(text);
    assert_eq!(review.valid_count, 2);
    assert_eq!(review.invalid_count, 1);
    assert_eq!(
        review
            .items
            .iter()
            .map(|item| item.name.as_str())
            .collect::<Vec<_>>(),
        ["", "A", "A-01"]
    );
    let imported = core.import_links(text.into()).unwrap();
    assert_eq!(imported.added, 2);
    let nodes: Vec<String> = core
        .share_nodes(imported.profile.id.clone())
        .unwrap()
        .into_iter()
        .map(|node| node.name)
        .collect();
    assert_eq!(nodes, ["A", "A-01"]);
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn provider_update_does_not_block_stop_and_is_discarded_after() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let selected = Arc::new(Mutex::new("a".to_owned()));
    let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let mock = MockController::start(&dir, {
        let selected = selected.clone();
        move |method, path, body| {
            if method == "PUT" && path == "/providers/proxies/provider-a" {
                entered_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                *lock(&selected) = "b".to_owned();
                return (204, String::new());
            }
            selector_mock(&selected, method, path, body)
        }
    });
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    core.import_links("vless://u@h:1#a\nvless://u@h:2#b".into())
        .unwrap();
    install_mock_session(&core, &mock);
    core.reload().unwrap();
    assert_eq!(core.status().current_node.as_deref(), Some("a"));
    let generation = core.status().config_generation;
    recorder.take();
    mock.clear();

    let updating_core = core.clone();
    let updating = thread::spawn(move || {
        updating_core.update_provider(ProviderKind::Proxy, "provider-a".into())
    });
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("provider update did not reach its request");
    let (stopped_tx, stopped_rx) = std::sync::mpsc::channel::<()>();
    let stopping_core = core.clone();
    let stopping = thread::spawn(move || {
        stopping_core.stop();
        stopped_tx.send(()).unwrap();
    });
    let stopped_before_release = stopped_rx.recv_timeout(Duration::from_secs(1)).is_ok();
    let stop_events = recorder.take();
    let replacement = install_mock_session(&core, &mock);
    let replacement_status = core.status();
    assert_eq!(
        replacement_status.session_generation,
        replacement.generation
    );
    assert_eq!(replacement_status.config_generation, generation);
    release_tx.send(()).unwrap();
    let update_result = updating.join().unwrap();
    stopping.join().unwrap();

    assert!(
        stopped_before_release,
        "stop waited for the provider update"
    );
    assert!(update_result.is_err());
    assert_eq!(core.status(), replacement_status);
    assert_eq!(stop_events, [Change::Status, Change::Groups]);
    assert!(recorder.take().is_empty());
    assert_eq!(mock.requests(), ["PUT /providers/proxies/provider-a"]);

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn restore_does_not_overwrite_whitelist_changed_while_reload_is_pending() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    core.set_active(false);
    core.import_links("vless://u@h:1#a".into()).unwrap();
    core.add_whitelist_entries("pgnfw_backup_old".into(), "old".into(), None, 5)
        .unwrap();
    core.set_whitelist_enabled(true).unwrap();
    let backup = core.backup().unwrap();
    core.add_whitelist_entries("pgnfw_backup_new".into(), "new".into(), None, 5)
        .unwrap();
    let baseline = core.store.get().whitelist.clone();
    assert_eq!(baseline.entries.len(), 2);

    let attempts = Arc::new(AtomicUsize::new(0));
    let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let mock = MockController::start(&dir, {
        let attempts = attempts.clone();
        move |method, path, _| {
            if method == "PUT" && path.starts_with("/configs") {
                if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                    entered_tx.send(()).unwrap();
                    release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                }
                return (204, String::new());
            }
            (204, String::new())
        }
    });
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    install_mock_session(&core, &mock);
    recorder.take();
    mock.clear();

    let restoring_core = core.clone();
    let restoring = thread::spawn(move || restoring_core.restore(backup, RestoreScope::All));
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("restore did not reach its reload");
    core.set_whitelist_enabled(false).unwrap();
    let changed = core.store.get().whitelist.clone();
    assert!(!changed.enabled);
    assert_eq!(changed.entries.len(), 2);
    release_tx.send(()).unwrap();
    restoring.join().unwrap().unwrap();

    assert_eq!(core.store.get().whitelist, changed);
    assert_eq!(core.whitelist().enabled, changed.enabled);
    assert_eq!(core.whitelist().entries.len(), changed.entries.len());
    for (state, record) in core.whitelist().entries.iter().zip(&changed.entries) {
        assert_eq!(state.id, record.id);
        assert_eq!(state.name, record.name);
    }
    let saved: Settings =
        serde_json::from_slice(&fs::read(dir.join("core/settings.json")).unwrap()).unwrap();
    assert_eq!(saved.whitelist, changed);

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn failed_restore_reverts_restored_settings_but_keeps_unrelated_change() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let yaml = "proxies:\n  - {name: a, type: ss, server: 1.2.3.4, port: 1, cipher: aes-128-gcm, password: p}\n";
    let profile = core.import_file("work.yaml".into(), yaml.into()).unwrap();
    let before = core.engine_options();
    let mut restored = before.clone();
    restored.test_url = "https://example.com/restored".into();
    core.set_engine_options(restored).unwrap();
    let backup = core.backup().unwrap();
    core.set_engine_options(before.clone()).unwrap();
    let before_settings = core.store.get();

    let attempts = Arc::new(AtomicUsize::new(0));
    let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let mock = MockController::start(&dir, {
        let attempts = attempts.clone();
        move |method, path, _| {
            if method == "PUT" && path.starts_with("/configs") {
                if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                    entered_tx.send(()).unwrap();
                    release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                    return (400, json!({"message": "boom"}).to_string());
                }
                return (204, String::new());
            }
            (204, String::new())
        }
    });
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    install_mock_session(&core, &mock);
    recorder.take();
    mock.clear();

    let restoring_core = core.clone();
    let restoring = thread::spawn(move || restoring_core.restore(backup, RestoreScope::All));
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("restore did not reach its reload");
    core.store
        .update(|s| {
            s.app.capture_logs = true;
            Ok(())
        })
        .unwrap();
    release_tx.send(()).unwrap();
    assert!(restoring.join().unwrap().is_err());

    let mut expected = before_settings.clone();
    expected.app.capture_logs = true;
    assert_eq!(core.store.get(), expected);
    assert_eq!(core.engine_options(), before);
    assert_eq!(core.profile_content(profile.id).unwrap(), yaml);
    let saved: Settings =
        serde_json::from_slice(&fs::read(dir.join("core/settings.json")).unwrap()).unwrap();
    assert_eq!(saved, expected);

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
use std::io::BufRead;
#[cfg(unix)]
use std::os::unix::net::UnixListener;
#[cfg(unix)]
use std::sync::atomic::AtomicBool;

#[cfg(unix)]
struct MockController {
    socket: PathBuf,
    requests: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

#[cfg(unix)]
impl MockController {
    fn start(
        dir: &Path,
        respond: impl Fn(&str, &str, &str) -> (u16, String) + Send + 'static,
    ) -> Self {
        let socket = dir.join(format!("mock-{}.sock", util::random_id()));
        let listener = UnixListener::bind(&socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (recorded, stopping) = (requests.clone(), stop.clone());
        let handle = thread::spawn(move || {
            while !stopping.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                        let mut head = String::new();
                        loop {
                            let mut line = String::new();
                            if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                                break;
                            }
                            head.push_str(&line);
                        }
                        let length = head
                            .lines()
                            .find_map(|line| {
                                let (key, value) = line.split_once(':')?;
                                key.eq_ignore_ascii_case("content-length")
                                    .then(|| value.trim().parse::<usize>().ok())?
                            })
                            .unwrap_or(0);
                        let mut body = vec![0; length];
                        let _ = reader.read_exact(&mut body);
                        let body = String::from_utf8_lossy(&body).into_owned();
                        let mut parts = head.lines().next().unwrap_or_default().split_whitespace();
                        let method = parts.next().unwrap_or_default().to_owned();
                        let path = parts.next().unwrap_or_default().to_owned();
                        lock(&recorded).push(format!("{method} {path}"));
                        let (status, reply) = respond(&method, &path, &body);
                        let response = format!(
                            "HTTP/1.1 {status} OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{reply}",
                            reply.len()
                        );
                        let _ = stream.write_all(response.as_bytes());
                        let _ = stream.flush();
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(1));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            socket,
            requests,
            stop,
            handle: Some(handle),
        }
    }

    fn requests(&self) -> Vec<String> {
        lock(&self.requests).clone()
    }

    fn clear(&self) {
        lock(&self.requests).clear();
    }
}

#[cfg(unix)]
impl Drop for MockController {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(unix)]
#[derive(Default)]
struct Recorder(Mutex<Vec<Change>>);

#[cfg(unix)]
impl Listener for Recorder {
    fn on_change(&self, change: Change) {
        lock(&self.0).push(change);
    }
}

#[cfg(unix)]
impl Recorder {
    fn take(&self) -> Vec<Change> {
        std::mem::take(&mut *lock(&self.0))
    }
}

#[cfg(unix)]
fn selector_mock(selected: &Mutex<String>, method: &str, path: &str, body: &str) -> (u16, String) {
    if method == "GET" && path == "/group" {
        let now = lock(selected).clone();
        return (
            200,
            json!({"proxies": [
                {"name": "GLOBAL", "type": "Selector", "now": "PROXY", "all": ["DIRECT", "REJECT", "PROXY"]},
                {"name": "PROXY", "type": "Selector", "now": now, "all": ["a", "b"]}
            ]})
            .to_string(),
        );
    }
    if method == "GET" && path == "/proxies/PROXY" {
        let now = lock(selected).clone();
        return (
            200,
            json!({"name": "PROXY", "type": "Selector", "now": now, "all": ["a", "b"]}).to_string(),
        );
    }
    if method == "PUT"
        && path == "/proxies/PROXY"
        && let Some(name) = serde_json::from_str::<Value>(body)
            .ok()
            .and_then(|value| value.get("name").and_then(Value::as_str).map(str::to_owned))
    {
        *lock(selected) = name;
    }
    (204, String::new())
}

#[cfg(unix)]
fn install_mock_session(core: &Arc<Core>, mock: &MockController) -> Arc<Session> {
    let mut runtime = Runtime::new(
        core.platform,
        &core.paths.run,
        core.paths.home.clone(),
        core.store.read(|s| s.route_mode),
        None,
        unused_port(),
    )
    .unwrap();
    runtime.controller =
        engine::Controller::new(engine::Endpoint::Unix(mock.socket.clone()), String::new());
    let session = Arc::new(Session::new(
        runtime,
        engine::Runner::Controlled(Arc::new(AtomicBool::new(true))),
        1,
    ));
    engine::save_record(&core.paths.run, &session).unwrap();
    core.engine.install(session.clone());
    core.engine.set_state(EngineState::Running);
    session
}

#[cfg(unix)]
fn selector_core(dir: &Path) -> (Arc<Core>, MockController, Arc<Recorder>) {
    let core = Core::new(options(dir)).unwrap();
    let selected = Arc::new(Mutex::new("a".to_owned()));
    let mock = MockController::start(dir, {
        let selected = selected.clone();
        move |method, path, body| selector_mock(&selected, method, path, body)
    });
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    (core, mock, recorder)
}

#[cfg(unix)]
#[test]
fn select_node_queries_groups_once_and_merges_events() {
    let dir = temp_dir();
    let (core, mock, recorder) = selector_core(&dir);
    core.import_links("vless://u@h:1#a\nvless://u@h:2#b".into())
        .unwrap();
    install_mock_session(&core, &mock);
    recorder.take();
    mock.clear();

    core.select_node("PROXY".into(), "b".into()).unwrap();
    assert_eq!(
        mock.requests(),
        [
            "GET /proxies/PROXY",
            "PUT /proxies/PROXY",
            "DELETE /connections",
            "GET /group"
        ]
    );
    assert_eq!(recorder.take(), [Change::Status, Change::Groups]);
    assert_eq!(core.status().current_node.as_deref(), Some("b"));

    mock.clear();
    core.set_mode(Mode::Direct).unwrap();
    assert_eq!(mock.requests(), ["PATCH /configs"]);
    assert_eq!(recorder.take(), [Change::Status, Change::Groups]);
    assert_eq!(core.status().current_node.as_deref(), Some("DIRECT"));

    mock.clear();
    core.select_node("PROXY".into(), "a".into()).unwrap();
    assert_eq!(
        mock.requests(),
        [
            "GET /proxies/PROXY",
            "PUT /proxies/PROXY",
            "DELETE /connections"
        ]
    );
    assert_eq!(recorder.take(), [Change::Status, Change::Groups]);
    assert_eq!(core.status().current_node.as_deref(), Some("DIRECT"));

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn profile_reload_uses_group_queries_and_merges_events() {
    let dir = temp_dir();
    let (core, mock, recorder) = selector_core(&dir);
    install_mock_session(&core, &mock);
    mock.clear();
    recorder.take();

    let yaml = "proxies:\n  - {name: a, type: ss, server: 1.2.3.4, port: 1, cipher: aes-128-gcm, password: p}\n";
    core.import_file("work.yaml".into(), yaml.into()).unwrap();
    assert_eq!(
        mock.requests(),
        [
            "PUT /configs?force=true",
            "GET /group",
            "PUT /proxies/GLOBAL",
            "GET /group"
        ]
    );
    assert_eq!(
        recorder.take(),
        [Change::Profiles, Change::Status, Change::Groups]
    );
    assert_eq!(core.status().current_node.as_deref(), Some("a"));

    mock.clear();
    core.set_mode(Mode::Direct).unwrap();
    assert_eq!(mock.requests(), ["PATCH /configs"]);
    assert_eq!(recorder.take(), [Change::Status, Change::Groups]);

    mock.clear();
    core.set_mode(Mode::Direct).unwrap();
    assert!(mock.requests().is_empty());
    assert!(recorder.take().is_empty());

    core.set_mode(Mode::Global).unwrap();
    assert_eq!(mock.requests(), ["PATCH /configs", "GET /group"]);
    assert_eq!(recorder.take(), [Change::Status, Change::Groups]);
    assert_eq!(core.status().current_node.as_deref(), Some("a"));

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn engine_options_skip_identical_and_emit_merged_reload() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    let options = core.engine_options();
    core.set_engine_options(options.clone()).unwrap();
    assert!(recorder.take().is_empty());

    let mut changed = options;
    changed.bypass_domains.push("localhost".into());
    core.set_engine_options(changed.clone()).unwrap();
    assert_eq!(recorder.take(), [Change::Status, Change::Groups]);
    core.set_engine_options(changed).unwrap();
    assert!(recorder.take().is_empty());

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn route_mode_switch_emits_single_status_and_noop_is_silent() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    let next = match core.status().route_mode {
        RouteMode::SystemProxy => RouteMode::Tun,
        RouteMode::Tun => RouteMode::SystemProxy,
    };
    core.set_route_mode(next).unwrap();
    assert_eq!(recorder.take(), [Change::Status]);
    core.set_route_mode(next).unwrap();
    assert!(recorder.take().is_empty());

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn android_route_mode_switch_skips_restart_and_emits_single_status() {
    let dir = temp_dir();
    let mut android = options(&dir);
    android.platform = Platform::Android;
    let core = Core::new(android).unwrap();
    let selected = Arc::new(Mutex::new("a".to_owned()));
    let mock = MockController::start(&dir, {
        let selected = selected.clone();
        move |method, path, body| selector_mock(&selected, method, path, body)
    });
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    install_mock_session(&core, &mock);
    mock.clear();
    recorder.take();
    let next = match core.status().route_mode {
        RouteMode::SystemProxy => RouteMode::Tun,
        RouteMode::Tun => RouteMode::SystemProxy,
    };
    core.set_route_mode(next).unwrap();
    assert!(mock.requests().is_empty());
    assert_eq!(recorder.take(), [Change::Status]);

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn select_profile_emits_only_when_switching() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    let yaml = "proxies:\n  - {name: a, type: ss, server: 1.2.3.4, port: 1, cipher: aes-128-gcm, password: p}\n";
    let first = core.import_file("a.yaml".into(), yaml.into()).unwrap();
    assert_eq!(
        recorder.take(),
        [Change::Profiles, Change::Status, Change::Groups]
    );
    assert_eq!(core.status().profile_id.as_deref(), Some(first.id.as_str()));
    let second = core
        .import_file("b.yaml".into(), yaml.replace("name: a", "name: c"))
        .unwrap();
    assert_eq!(recorder.take(), [Change::Profiles]);
    core.select_profile(second.id.clone()).unwrap();
    assert_eq!(recorder.take(), [Change::Profiles, Change::Status]);
    assert_eq!(
        core.status().profile_id.as_deref(),
        Some(second.id.as_str())
    );
    core.select_profile(second.id.clone()).unwrap();
    assert!(recorder.take().is_empty());
    assert!(core.select_profile("missing".into()).is_err());
    assert!(recorder.take().is_empty());

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn whitelist_events_are_deduplicated() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    let current = core.store.read(|s| s.whitelist.enabled);
    core.set_whitelist_enabled(current).unwrap();
    assert!(recorder.take().is_empty());
    core.set_whitelist_enabled(!current).unwrap();
    assert_eq!(recorder.take(), [Change::Whitelist]);
    core.set_whitelist_enabled(!current).unwrap();
    assert!(recorder.take().is_empty());
    core.emit_whitelist_change();
    assert!(recorder.take().is_empty());
    core.set_whitelist_enabled(current).unwrap();
    assert_eq!(recorder.take(), [Change::Whitelist]);

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn stop_engine_is_silent_when_nothing_runs() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    core.stop();
    assert!(recorder.take().is_empty());
    core.pause();
    assert!(recorder.take().is_empty());

    let selected = Arc::new(Mutex::new("a".to_owned()));
    let mock = MockController::start(&dir, {
        let selected = selected.clone();
        move |method, path, body| selector_mock(&selected, method, path, body)
    });
    install_mock_session(&core, &mock);
    core.stop();
    assert_eq!(recorder.take(), [Change::Status, Change::Groups]);
    core.stop();
    assert!(recorder.take().is_empty());

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn failed_profile_save_restores_content_and_keeps_reload_semantics() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let yaml = "proxies:\n  - {name: a, type: ss, server: 1.2.3.4, port: 1, cipher: aes-128-gcm, password: p}\n";
    let file = core.import_file("work.yaml".into(), yaml.into()).unwrap();
    let mock = MockController::start(&dir, |method, path, _body| {
        if method == "PUT" && path.starts_with("/configs") {
            return (400, json!({"message": "boom"}).to_string());
        }
        (204, String::new())
    });
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    install_mock_session(&core, &mock);
    mock.clear();
    recorder.take();

    assert!(
        core.save_profile_content(file.id.clone(), yaml.replace("name: a", "name: c"))
            .is_err()
    );
    assert_eq!(core.profile_content(file.id.clone()).unwrap(), yaml);
    assert_eq!(recorder.take(), [Change::Status, Change::Groups]);
    assert_eq!(
        mock.requests(),
        ["PUT /configs?force=true", "PUT /configs?force=true"]
    );

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn failed_profile_switch_rolls_back_to_previous_selection() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let yaml = "proxies:\n  - {name: a, type: ss, server: 1.2.3.4, port: 1, cipher: aes-128-gcm, password: p}\n";
    let first = core.import_file("a.yaml".into(), yaml.into()).unwrap();
    let second = core
        .import_file("b.yaml".into(), yaml.replace("name: a", "name: c"))
        .unwrap();
    let selected = Arc::new(Mutex::new("a".to_owned()));
    let attempts = Arc::new(AtomicUsize::new(0));
    let mock = MockController::start(&dir, {
        let selected = selected.clone();
        let attempts = attempts.clone();
        move |method, path, body| {
            if method == "PUT" && path.starts_with("/configs") {
                if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                    return (400, json!({"message": "boom"}).to_string());
                }
                return (204, String::new());
            }
            selector_mock(&selected, method, path, body)
        }
    });
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    install_mock_session(&core, &mock);
    mock.clear();
    recorder.take();

    assert!(core.select_profile(second.id.clone()).is_err());
    assert_eq!(core.status().profile_id.as_deref(), Some(first.id.as_str()));
    assert_eq!(recorder.take(), [Change::Profiles, Change::Status]);
    assert_eq!(
        mock.requests(),
        [
            "PUT /configs?force=true",
            "PUT /configs?force=true",
            "GET /group",
            "PUT /proxies/GLOBAL",
            "GET /group"
        ]
    );

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn developer_tools_prune_and_clear_data() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let kept = core
        .import_links("ss://YWVzLTEyOC1nY206cA@1.1.1.1:1#a".into())
        .unwrap();
    let profiles = dir.join("core").join("profiles");
    fs::write(profiles.join("orphan.yaml"), "proxies: []").unwrap();
    assert_eq!(core.prune_cache().unwrap(), 1);
    assert_eq!(core.profiles().len(), 1);
    core.clear_data().unwrap();
    core.shutdown();
    drop(core);

    let core = Core::new(options(&dir)).unwrap();
    assert!(core.profiles().is_empty());
    assert!(!profiles.join(format!("{}.txt", kept.profile.id)).exists());
    assert!(!dir.join("core").join(CLEAR_MARKER).exists());
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn profiles_can_be_switched_and_removed() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let links = core.import_links("vless://u@h:1#b".into()).unwrap().profile;
    let server = serve_once(
        "HTTP/1.1 200 OK\r\nsubscription-userinfo: upload=1; download=2; total=3; expire=4\r\ncontent-disposition: attachment; filename=\"airport.yaml\"\r\nContent-Length: 15\r\nConnection: close\r\n\r\nproxies: []\n\n\n\n",
    );
    let sub = core.add_subscription(server).unwrap();
    assert_eq!(sub.name, "airport");
    assert_eq!(sub.usage.as_ref().map(|u| u.total), Some(3));
    assert!(!sub.selected);
    core.select_profile(sub.id.clone()).unwrap();
    assert_eq!(core.status().profile_id.as_deref(), Some(sub.id.as_str()));
    core.remove_profile(sub.id.clone()).unwrap();
    assert_eq!(core.status().profile_id.as_deref(), Some(links.id.as_str()));
    assert!(core.update_profile(links.id.clone()).is_err());
    assert!(core.select_profile("missing".into()).is_err());
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

fn serve_once(reply: impl Into<String>) -> String {
    let reply = reply.into();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 4096];
        let _ = stream.read(&mut buf);
        stream.write_all(reply.as_bytes()).unwrap();
    });
    format!("http://127.0.0.1:{port}/sub?token=secret")
}

#[test]
fn launches_that_never_finish_skip_connecting_then_deselect_the_profile() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let id = core
        .import_links("vless://u@h:1#b".into())
        .unwrap()
        .profile
        .id;
    assert_eq!(core.launch_started(None).recovery, LaunchRecovery::Normal);
    core.launch_finished();
    assert_eq!(core.launch_started(None).recovery, LaunchRecovery::Normal);
    let first = core.launch_started(None);
    assert_eq!(first.recovery, LaunchRecovery::SkipAutoConnect);
    assert_eq!(core.status().profile_id.as_deref(), Some(id.as_str()));
    let second = core.launch_started(None);
    assert_eq!(second.recovery, LaunchRecovery::ClearProfile);
    assert_eq!(second.profile_name.as_deref(), Some("Share links"));
    assert_eq!(core.status().profile_id, None);
    core.launch_finished();
    assert_eq!(core.launch_started(None).recovery, LaunchRecovery::Normal);
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn whitelist_entries_persist() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let added = core
        .add_whitelist_entries(
            "pgnfw_abcdefghijkl https://guguyun.com/w?token=xyz".into(),
            " home ".into(),
            None,
            5,
        )
        .unwrap();
    assert_eq!(added.len(), 2);
    assert_eq!(added[0].name, "home");
    assert_eq!(added[0].kind, WhitelistKind::Po0);
    assert_eq!(added[0].slot, None);
    assert_eq!(added[0].interval_secs, 5);
    assert_eq!(added[1].kind, WhitelistKind::Ggy);
    assert_eq!(added[1].slot, None);
    assert_eq!(added[1].interval_secs, 5);
    assert!(
        core.add_whitelist_entries("pgnfw_abcdefghijkl".into(), String::new(), None, 5)
            .unwrap()
            .is_empty()
    );
    assert!(
        core.add_whitelist_entries("nope".into(), String::new(), None, 5)
            .is_err()
    );
    core.remove_whitelist_entry(added[1].id.clone()).unwrap();
    core.set_whitelist_enabled(false).unwrap();
    core.shutdown();
    let reopened = Core::new(options(&dir)).unwrap();
    let state = reopened.whitelist();
    assert!(!state.enabled);
    assert_eq!(state.entries.len(), 1);
    assert_eq!(state.entries[0].label, "pgnfw_abcdef…");
    reopened.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn whitelist_slot_and_interval_round_trip() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let pinned = core
        .add_whitelist_entries("pgnfw_slotvalue01@0".into(), "line".into(), Some(3), 5)
        .unwrap();
    assert_eq!(pinned[0].slot, Some(0));
    assert_eq!(pinned[0].interval_secs, 5);
    let id = pinned[0].id.clone();
    core.update_whitelist_entry(id.clone(), " renamed ".into(), None, Some(4), 120)
        .unwrap();
    let updated = core.whitelist().entries.into_iter().next().unwrap();
    assert_eq!(updated.name, "renamed");
    assert_eq!(updated.slot, Some(4));
    assert_eq!(updated.interval_secs, 120);
    let fifo = core
        .add_whitelist_entries("pgnfw_slotvalue02".into(), String::new(), Some(2), 0)
        .unwrap();
    assert_eq!(fifo[0].slot, Some(2));
    assert_eq!(fifo[0].interval_secs, 1);
    let ggy = core
        .add_whitelist_entries(
            "https://guguyun.com/w?token=slotggy".into(),
            String::new(),
            Some(1),
            30,
        )
        .unwrap();
    assert_eq!(ggy[0].slot, None);
    assert_eq!(ggy[0].interval_secs, 5);
    assert_eq!(ggy[0].label, "slotggy…");
    core.update_whitelist_entry(
        ggy[0].id.clone(),
        "ggy".into(),
        Some("https://www.guguyun.com/f/whitelist?token=slotggy2".into()),
        Some(4),
        90,
    )
    .unwrap();
    let ggy = core
        .whitelist()
        .entries
        .into_iter()
        .find(|entry| entry.kind == WhitelistKind::Ggy)
        .unwrap();
    assert_eq!(ggy.name, "ggy");
    assert_eq!(ggy.label, "slotggy2…");
    assert_eq!(ggy.slot, None);
    assert_eq!(ggy.interval_secs, 5);
    assert!(
        core.add_whitelist_entries("pgnfw_slotvalue03@9".into(), String::new(), None, 5)
            .is_err()
    );
    assert!(
        core.update_whitelist_entry(id, "line".into(), None, Some(8), 5)
            .is_err()
    );
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn imports_the_flutter_app_once() {
    let dir = temp_dir();
    let prefs = dir.join("shared_preferences.json");
    let config = r#"{"po0FirewallProps":{"enable":true,"tokenEntries":[{"token":"pgnfw_legacy1@2","name":"old"}]}}"#;
    fs::write(&prefs, json!({ "flutter.config": config }).to_string()).unwrap();
    let mut opts = options(&dir);
    opts.legacy_prefs = Some(prefs.clone());
    let core = Core::new(opts.clone()).unwrap();
    let state = core.whitelist();
    assert!(state.enabled);
    assert_eq!(state.entries[0].name, "old");
    assert_eq!(state.entries[0].slot, None);
    assert_eq!(state.entries[0].interval_secs, 5);
    assert!(!state.entries[0].label.contains('@'));
    core.set_whitelist_enabled(false).unwrap();
    core.shutdown();
    let again = Core::new(opts).unwrap();
    assert!(!again.whitelist().enabled);
    again.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

const LEGACY_NODES: &str = "proxies:\n  - name: preserved-manual\n    type: socks5\n    server: 127.0.0.1\n    port: 9\n    username: fixture-user\n    password: fixture-password\nproxy-groups:\n  - name: Proxy\n    type: select\n    proxies: [preserved-manual, DIRECT]\nrules: ['MATCH,Proxy']\n";

fn legacy_nodes(dir: &Path) -> CoreOptions {
    let database = dir.join("database.sqlite");
    let connection = rusqlite::Connection::open(&database).unwrap();
    connection
        .execute_batch(
            r#"CREATE TABLE profiles (id INTEGER PRIMARY KEY, label TEXT NOT NULL, url TEXT NOT NULL, "order" INTEGER);
            INSERT INTO profiles VALUES (7, 'Manual nodes', '', 0), (8, 'Subscription', 'https://example.com/sub', 1);"#,
        )
        .unwrap();
    fs::create_dir_all(dir.join("profiles")).unwrap();
    fs::write(dir.join("profiles/7.yaml"), LEGACY_NODES).unwrap();
    let prefs = dir.join("shared_preferences.json");
    fs::write(
        &prefs,
        json!({"flutter.config": "{\"currentProfileId\":7}"}).to_string(),
    )
    .unwrap();
    CoreOptions {
        legacy_database: Some(database),
        legacy_prefs: Some(prefs),
        ..options(dir)
    }
}

#[test]
fn flutter_upgrade_keeps_manual_nodes_and_the_selected_profile() {
    let dir = temp_dir();
    let opts = legacy_nodes(&dir);
    let core = Core::new(opts.clone()).unwrap();
    let profiles = core.profiles();
    assert_eq!(profiles.len(), 2);
    let manual = profiles
        .iter()
        .find(|p| p.kind == ProfileKind::File)
        .unwrap();
    assert!(manual.selected);
    assert!(!manual.auto_update);
    assert_eq!(
        core.profile_content(manual.id.clone()).unwrap(),
        LEGACY_NODES
    );
    let id = manual.id.clone();
    core.shutdown();
    drop(core);

    let reopened = Core::new(opts.clone()).unwrap();
    assert_eq!(reopened.profiles().len(), 2);
    assert_eq!(reopened.status().profile_id.as_deref(), Some(id.as_str()));
    assert_eq!(reopened.profile_content(id.clone()).unwrap(), LEGACY_NODES);
    reopened.remove_profile(id).unwrap();
    reopened.shutdown();
    drop(reopened);

    let reopened = Core::new(opts).unwrap();
    assert_eq!(
        reopened.profiles().len(),
        1,
        "deleted nodes must stay deleted"
    );
    reopened.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_existing_native_install_recovers_skipped_local_profiles_once() {
    let dir = temp_dir();
    let opts = legacy_nodes(&dir);
    let core = Core::new(options(&dir)).unwrap();
    let native = core
        .import_links("vless://u@h:1#native".into())
        .unwrap()
        .profile;
    core.set_mode(Mode::Global).unwrap();
    core.add_whitelist_entries("pgnfw_kept".into(), "kept".into(), None, 5)
        .unwrap();
    core.shutdown();
    drop(core);
    let settings = dir.join("core/settings.json");
    let mut saved: Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
    saved
        .as_object_mut()
        .unwrap()
        .remove("legacyLocalProfilesMigrated");
    fs::write(&settings, serde_json::to_vec(&saved).unwrap()).unwrap();

    let core = Core::new(opts.clone()).unwrap();
    assert_eq!(
        core.profiles().len(),
        2,
        "recover local profiles, not old subscriptions"
    );
    assert_eq!(
        core.status().profile_id.as_deref(),
        Some(native.id.as_str())
    );
    assert_eq!(core.status().mode, Mode::Global);
    assert_eq!(core.whitelist().entries[0].name, "kept");
    let manual = core
        .profiles()
        .into_iter()
        .find(|p| p.kind == ProfileKind::File)
        .unwrap();
    assert_eq!(
        core.profile_content(manual.id.clone()).unwrap(),
        LEGACY_NODES
    );
    core.shutdown();
    drop(core);

    let core = Core::new(opts.clone()).unwrap();
    assert_eq!(core.profiles().len(), 2);
    core.clear_data().unwrap();
    core.shutdown();
    drop(core);
    let core = Core::new(opts.clone()).unwrap();
    assert!(core.profiles().is_empty());
    core.shutdown();
    drop(core);
    let core = Core::new(opts).unwrap();
    assert!(
        core.profiles().is_empty(),
        "clearing data must not trigger recovery"
    );
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn imported_share_links_survive_an_application_version_change() {
    let dir = temp_dir();
    let mut opts = options(&dir);
    opts.app_version = "8.0.0".into();
    let core = Core::new(opts.clone()).unwrap();
    let text = "vless://u@h:1#manual\ntrojan://fixture@h:2#second";
    let imported = core.import_links(text.into()).unwrap().profile;
    core.rename_share_node(imported.id.clone(), "manual".into(), "renamed".into())
        .unwrap();
    let saved = core.profile_content(imported.id.clone()).unwrap();
    core.shutdown();
    drop(core);
    opts.app_version = "8.1.1".into();
    let core = Core::new(opts).unwrap();
    assert_eq!(core.profiles().len(), 1);
    assert_eq!(core.status().profile_id, Some(imported.id.clone()));
    assert_eq!(core.profile_content(imported.id.clone()).unwrap(), saved);
    assert_eq!(core.share_nodes(imported.id).unwrap()[0].name, "renamed");
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn saved_nodes_and_selections_are_available_without_starting_the_proxy() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let profile = core
        .import_links("vless://u@h:1#one\ntrojan://fixture@h:2#two".into())
        .unwrap()
        .profile;
    core.set_mode(Mode::Direct).unwrap();
    let group = core.groups().unwrap().remove(0);
    assert_eq!(
        group
            .nodes
            .iter()
            .map(|n| n.name.as_str())
            .collect::<Vec<_>>(),
        ["one", "two"]
    );
    assert!(group.nodes.iter().all(|node| node.delay.is_none()));
    core.select_node(group.name.clone(), "two".into()).unwrap();
    assert_eq!(core.groups().unwrap()[0].now.as_deref(), Some("two"));
    assert_eq!(core.status().engine, EngineState::Stopped);
    core.shutdown();
    drop(core);
    let core = Core::new(options(&dir)).unwrap();
    assert_eq!(core.status().profile_id, Some(profile.id));
    assert_eq!(core.groups().unwrap()[0].now.as_deref(), Some("two"));
    assert_eq!(core.status().engine, EngineState::Stopped);
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn unreadable_settings_never_replace_existing_nodes_with_defaults() {
    let dir = temp_dir();
    let opts = legacy_nodes(&dir);
    fs::create_dir_all(dir.join("core/profiles")).unwrap();
    let original = b"{\"profiles\":[{\"id\":\"kept\",\"kind\":\"links\"}],\"unfinished\":";
    let nodes = b"vless://u@h:1#kept";
    fs::write(dir.join("core/settings.json"), original).unwrap();
    fs::write(dir.join("core/profiles/kept.txt"), nodes).unwrap();
    assert!(Core::new(opts).is_err());
    assert_eq!(fs::read(dir.join("core/settings.json")).unwrap(), original);
    assert_eq!(fs::read(dir.join("core/profiles/kept.txt")).unwrap(), nodes);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn local_profile_recovery_preserves_existing_copies_and_keeps_subscriptions_separate() {
    for (id, kind, content, count) in [
        ("7", "file", "proxies: []\n", 1),
        ("existing", "file", LEGACY_NODES, 1),
        ("subscription", "subscription", LEGACY_NODES, 2),
    ] {
        let dir = temp_dir();
        let opts = legacy_nodes(&dir);
        fs::create_dir_all(dir.join("core/profiles")).unwrap();
        fs::write(dir.join(format!("core/profiles/{id}.yaml")), content).unwrap();
        fs::write(
            dir.join("core/settings.json"),
            json!({
                "currentProfile": id,
                "profiles": [{"id": id, "name": "Existing name", "kind": kind, "url": "https://example.com/kept"}],
            }).to_string(),
        ).unwrap();
        let core = Core::new(opts.clone()).unwrap();
        assert_eq!(core.profiles().len(), count);
        assert_eq!(core.status().profile_id.as_deref(), Some(id));
        assert_eq!(core.profiles()[0].name, "Existing name");
        assert_eq!(core.profile_content(id.into()).unwrap(), content);
        core.shutdown();
        drop(core);
        let core = Core::new(opts).unwrap();
        assert_eq!(core.profiles().len(), count);
        core.shutdown();
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn failed_local_profile_recovery_retries_without_changing_native_profiles() {
    let dir = temp_dir();
    let opts = legacy_nodes(&dir);
    let database = opts.legacy_database.as_ref().unwrap();
    let original = fs::read(database).unwrap();
    fs::write(database, b"unreadable old database").unwrap();
    fs::create_dir_all(dir.join("core")).unwrap();
    fs::write(dir.join("core/settings.json"), b"{}").unwrap();
    let core = Core::new(opts.clone()).unwrap();
    let native = core
        .import_links("vless://u@h:1#kept".into())
        .unwrap()
        .profile;
    core.shutdown();
    drop(core);
    fs::write(database, original).unwrap();
    let core = Core::new(opts).unwrap();
    assert_eq!(core.profiles().len(), 2);
    assert_eq!(core.status().profile_id, Some(native.id));
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires MIHOMO_BIN"]
fn engine_uses_manual_nodes_after_flutter_upgrade() {
    let dir = temp_dir();
    let opts = legacy_nodes(&dir);
    for _ in 0..2 {
        let core = Core::new(opts.clone()).unwrap();
        core.start(None).unwrap();
        assert!(core.groups().unwrap().iter().any(|group| {
            group
                .nodes
                .iter()
                .any(|node| node.name == "preserved-manual")
        }));
        core.stop();
        core.shutdown();
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires MIHOMO_BIN"]
fn engine_provider_nodes_remain_available_offline_with_the_same_filters() {
    let dir = temp_dir();
    let body = "proxies: [{name: UK, type: ss, server: 127.0.0.1, port: 9, cipher: aes-128-gcm, password: fixture}, {name: HK, type: ss, server: 127.0.0.1, port: 9, cipher: aes-128-gcm, password: fixture}, {name: US, type: trojan, server: 127.0.0.1, port: 9, password: fixture}]";
    let reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let url = serve_once(reply);
    let yaml = format!(
        "proxy-providers:\n  airport: {{type: http, url: '{url}', path: ./cached.yaml}}\nproxy-groups:\n  - {{name: Proxy, type: select, proxies: [DIRECT], use: [airport], filter: '(?i)^(?!.*UK).*', exclude-type: Trojan}}\nrules: ['MATCH,Proxy']\n"
    );
    let core = Core::new(options(&dir)).unwrap();
    core.import_file("Cached airport".into(), yaml).unwrap();
    assert_eq!(
        core.groups().unwrap()[0].nodes.len(),
        1,
        "uncached nodes stay unavailable"
    );
    core.start(None).unwrap();
    let live = core.groups().unwrap().remove(0);
    assert_eq!(
        live.nodes
            .iter()
            .map(|n| n.name.as_str())
            .collect::<Vec<_>>(),
        ["DIRECT", "HK"]
    );
    core.stop();
    let offline = core.groups().unwrap().remove(0);
    assert_eq!(
        offline.nodes.iter().map(|n| &n.name).collect::<Vec<_>>(),
        live.nodes.iter().map(|n| &n.name).collect::<Vec<_>>()
    );
    assert!(offline.nodes.iter().all(|node| node.delay.is_none()));
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn diagnostics_never_contain_secrets() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    core.add_whitelist_entries("pgnfw_topsecretvalue123".into(), String::new(), None, 5)
        .unwrap();
    logfile::info("request for pgnfw_topsecretvalue123 failed");
    let out = dir.join("diag.txt");
    core.export_diagnostics(out.clone()).unwrap();
    let text = fs::read_to_string(out).unwrap();
    assert!(text.contains("po0-clash diagnostics"));
    assert!(!text.contains("pgnfw_topsecretvalue123"), "{text}");
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_subscription_without_content_is_downloaded_before_starting() {
    let dir = temp_dir();
    let database = dir.join("database.sqlite");
    let url = serve_once("HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nmode: ");
    let connection = rusqlite::Connection::open(&database).unwrap();
    connection
        .execute_batch(&format!(
            r#"CREATE TABLE profiles (id INTEGER PRIMARY KEY, label TEXT NOT NULL, url TEXT NOT NULL, "order" INTEGER);
            INSERT INTO profiles VALUES (1, 'old', '{url}', 0);"#
        ))
        .unwrap();
    drop(connection);
    let mut opts = options(&dir);
    opts.legacy_database = Some(database);
    let core = Core::new(opts).unwrap();
    assert_eq!(core.profiles()[0].updated_at, None);
    let error = core.start(None).unwrap_err();
    assert!(
        error.to_string().contains("not a Clash/mihomo config"),
        "{error}"
    );
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn settings_and_whitelist_results_survive_a_restart() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    assert!(
        dir.join("core/settings.json").exists(),
        "written on first run"
    );
    let entry = core
        .add_whitelist_entries("pgnfw_persisted01".into(), String::new(), None, 5)
        .unwrap()
        .remove(0);
    core.shutdown();
    let result = WhitelistResult {
        outcome: WhitelistOutcome::Applied,
        ip: Some("1.2.3.4".into()),
        message: None,
        at: 1,
    };
    fs::write(
        dir.join("core/whitelist-results.json"),
        serde_json::to_vec(&std::collections::HashMap::from([(
            entry.id.clone(),
            result.clone(),
        )]))
        .unwrap(),
    )
    .unwrap();
    let reopened = Core::new(options(&dir)).unwrap();
    assert_eq!(reopened.whitelist().entries[0].result, Some(result));
    assert!(!reopened.was_connected());
    reopened.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn only_a_setuid_root_binary_is_privileged() {
    let dir = temp_dir();
    let binary = dir.join("mihomo");
    fs::write(&binary, "").unwrap();
    assert!(!engine::is_privileged(&binary));
    assert!(!engine::is_privileged(&dir.join("missing")));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn starting_without_a_profile_fails_cleanly() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    assert!(matches!(core.start(None), Err(CoreError::Invalid(_))));
    assert!(matches!(core.status().engine, EngineState::Failed(_)));
    assert!(core.groups().unwrap().is_empty());
    assert_eq!(core.traffic(), Traffic::default());
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn pausing_preserves_connection_intent_and_stopping_clears_it() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    core.request_connection().unwrap();
    core.pause();
    assert!(core.was_connected());
    assert_eq!(core.status().engine, EngineState::Stopped);
    core.shutdown();
    let reopened = Core::new(options(&dir)).unwrap();
    assert!(reopened.was_connected());
    reopened.stop();
    assert!(!reopened.was_connected());
    reopened.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_unconfirmed_stop_keeps_the_session_and_recovery_record() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    core.request_connection().unwrap();
    let confirmed = Arc::new(std::sync::atomic::AtomicBool::new(false));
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
        engine::Runner::Controlled(confirmed.clone()),
        1,
    ));
    engine::save_record(&core.paths.run, &session).unwrap();
    core.engine.install(session.clone());
    core.engine.set_state(EngineState::Running);
    core.stop();
    assert!(!core.was_connected());
    assert!(matches!(core.status().engine, EngineState::Failed(_)));
    assert_eq!(core.mixed_proxy_port(), session.runtime.mixed_port);
    assert!(core.paths.run.join("session.json").exists());
    assert!(core.engine.session().is_some());
    assert!(matches!(core.start(None), Err(CoreError::Engine(_))));
    core.on_exit(1, "unconfirmed");
    assert!(core.engine.session().is_some());
    assert!(core.paths.run.join("session.json").exists());
    confirmed.store(true, Ordering::SeqCst);
    core.stop();
    assert_eq!(core.status().engine, EngineState::Stopped);
    assert!(core.engine.session().is_none());
    assert!(!core.paths.run.join("session.json").exists());
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mixed_proxy_port_normalizes_zero_and_occupied_ports_fail() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let mut settings = core.engine_options();
    settings.mixed_port = 0;
    core.set_engine_options(settings.clone()).unwrap();
    assert_eq!(core.mixed_proxy_port(), DEFAULT_MIXED_PORT);
    let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = occupied.local_addr().unwrap().port();
    settings.mixed_port = port;
    core.set_engine_options(settings).unwrap();
    assert_eq!(core.mixed_proxy_port(), port);
    let result = Runtime::new(
        Platform::MacOs,
        &dir.join("run"),
        dir.join("engine"),
        RouteMode::SystemProxy,
        None,
        port,
    );
    assert!(matches!(result, Err(error) if error.kind() == std::io::ErrorKind::AddrInUse));
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn profile_text_can_be_edited() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let yaml = "proxies:\n  - {name: a, type: ss, server: 1.2.3.4, port: 1, cipher: aes-128-gcm, password: p}\n";
    let file = core.import_file("work.yaml".into(), yaml.into()).unwrap();
    let edited = yaml.replace("name: a", "name: c");
    core.save_profile_content(file.id.clone(), edited.clone())
        .unwrap();
    assert_eq!(core.profile_content(file.id.clone()).unwrap(), edited);
    assert!(
        core.save_profile_content(file.id.clone(), "hello".into())
            .is_err()
    );
    assert_eq!(core.profile_content(file.id.clone()).unwrap(), edited);
    let links = core
        .import_links("ss://YWVzLTEyOC1nY206cA@1.2.3.4:1#b".into())
        .unwrap()
        .profile;
    assert!(
        core.save_profile_content(links.id.clone(), yaml.into())
            .is_err()
    );
    assert!(
        core.save_profile_content("missing".into(), yaml.into())
            .is_err()
    );
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn share_nodes_can_be_renamed_and_removed() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let profile = core
        .import_links("ss://YWVzLTEyOC1nY206cA@1.2.3.4:1#a\ntrojan://p@1.2.3.4:443#a\nhysteria2://p@5.6.7.8:443#b".into())
        .unwrap()
        .profile;
    let names = |core: &Core| {
        core.share_nodes(profile.id.clone())
            .unwrap()
            .into_iter()
            .map(|node| node.name)
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&core), ["a", "a-01", "b"]);
    assert_eq!(
        core.share_nodes(profile.id.clone()).unwrap()[1].kind,
        "trojan"
    );
    assert!(
        core.rename_share_node(profile.id.clone(), "a-01".into(), "b".into())
            .is_err()
    );
    assert!(
        core.rename_share_node(profile.id.clone(), "missing".into(), "c".into())
            .is_err()
    );
    core.rename_share_node(profile.id.clone(), "a-01".into(), " Tokyo ".into())
        .unwrap();
    assert_eq!(names(&core), ["a", "Tokyo", "b"]);
    core.remove_share_node(profile.id.clone(), "a".into())
        .unwrap();
    assert_eq!(names(&core), ["Tokyo", "b"]);
    assert!(
        core.profile_content(profile.id.clone())
            .unwrap()
            .contains("#Tokyo")
    );
    core.remove_share_node(profile.id.clone(), "b".into())
        .unwrap();
    assert!(
        core.remove_share_node(profile.id.clone(), "Tokyo".into())
            .is_err()
    );
    let yaml = "proxies:\n  - {name: a, type: ss, server: 1.2.3.4, port: 1, cipher: aes-128-gcm, password: p}\n";
    let file = core.import_file("work.yaml".into(), yaml.into()).unwrap();
    assert!(core.share_nodes(file.id).is_err());
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn tsubasa_share_links_import_rename_remove_and_report_kind() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let profile = core
        .import_links(
            "tsubasa://pw1@example.com:15300?obfs=tls#Tokyo\ntsubasa://pw2@1.2.3.4:15300".into(),
        )
        .unwrap()
        .profile;
    let nodes = core.share_nodes(profile.id.clone()).unwrap();
    assert_eq!(nodes.len(), 2);
    assert_eq!(nodes[0].name, "Tokyo");
    assert_eq!(nodes[0].kind, "tsubasa");
    assert_eq!(nodes[1].name, "1.2.3.4:15300");
    assert_eq!(nodes[1].kind, "tsubasa");

    let groups = core.groups().unwrap();
    let proxy = groups.iter().find(|g| g.name == "PROXY").unwrap();
    assert_eq!(proxy.nodes[0].kind, "Tsubasa");
    assert_eq!(proxy.nodes[1].kind, "Tsubasa");

    core.rename_share_node(profile.id.clone(), "Tokyo".into(), "Osaka".into())
        .unwrap();
    let renamed = core.share_nodes(profile.id.clone()).unwrap();
    assert_eq!(renamed[0].name, "Osaka");
    core.remove_share_node(profile.id.clone(), "Osaka".into())
        .unwrap();
    assert_eq!(core.share_nodes(profile.id).unwrap().len(), 1);
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn overrides_and_scripts_shape_the_running_config() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let yaml = "proxies:\n  - {name: a, type: ss, server: 1.2.3.4, port: 1, cipher: aes-128-gcm, password: p}\nrules:\n  - MATCH,DIRECT\n";
    let file = core.import_file("work.yaml".into(), yaml.into()).unwrap();
    core.set_profile_override(
        file.id.clone(),
        ProfileOverride {
            added_rules: vec![" DOMAIN,a.example,MATCH ".into(), String::new()],
            ..ProfileOverride::default()
        },
    )
    .unwrap();
    let saved = core.profile_override(file.id.clone()).unwrap();
    assert_eq!(saved.added_rules, ["DOMAIN,a.example,MATCH"]);
    assert!(
        core.preview_config(file.id.clone())
            .unwrap()
            .contains("DOMAIN,a.example,DIRECT")
    );
    assert!(
        core.save_script(Script {
            id: String::new(),
            name: " ".into(),
            content: "function main(c) { return c; }".into()
        })
        .is_err()
    );
    assert!(
        core.save_script(Script {
            id: String::new(),
            name: "x".into(),
            content: "const y = 1;".into()
        })
        .is_err()
    );
    let script = core
        .save_script(Script {
            id: String::new(),
            name: " tag ".into(),
            content: "function main(config) { config.rules.unshift('DOMAIN,s.example,DIRECT'); return config; }".into(),
        })
        .unwrap();
    assert_eq!((script.name.as_str(), core.scripts().len()), ("tag", 1));
    let scripted = ProfileOverride {
        mode: OverrideMode::Script,
        script_id: Some(script.id.clone()),
        ..saved
    };
    core.set_profile_override(file.id.clone(), scripted.clone())
        .unwrap();
    let preview = core.preview_config(file.id.clone()).unwrap();
    assert!(preview.contains("DOMAIN,s.example,DIRECT") && !preview.contains("a.example"));
    let failing = Script {
        content: "function main(config) { throw new Error('boom'); }".into(),
        ..script.clone()
    };
    assert!(core.save_script(failing).is_err());
    assert_eq!(core.scripts()[0], script);
    let missing = ProfileOverride {
        script_id: Some("missing".into()),
        ..scripted
    };
    assert!(core.set_profile_override(file.id.clone(), missing).is_err());
    let custom = ProfileOverride {
        mode: OverrideMode::Custom,
        custom_groups: "proxy-groups: [{name: G}]".into(),
        ..ProfileOverride::default()
    };
    assert!(core.set_profile_override(file.id.clone(), custom).is_err());
    assert_eq!(
        core.profile_override(file.id.clone()).unwrap().mode,
        OverrideMode::Script
    );
    let (groups, rules) = core.profile_groups_and_rules(file.id.clone()).unwrap();
    assert!(groups.is_empty() && rules == ["MATCH,DIRECT"]);
    core.remove_script(script.id).unwrap();
    assert!(core.scripts().is_empty());
    assert_eq!(
        core.profile_override(file.id.clone()).unwrap().script_id,
        None
    );
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn file_profiles_can_be_edited_exported_previewed_and_ordered() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let yaml = "proxies:\n  - {name: a, type: ss, server: 1.2.3.4, port: 1, cipher: aes-128-gcm, password: p}\n";
    let first = core.import_file("work.yaml".into(), yaml.into()).unwrap();
    assert_eq!(
        (first.name.as_str(), first.kind, first.selected),
        ("work", ProfileKind::File, true)
    );
    assert!(matches!(
        core.import_file("x.txt".into(), "hello".into()),
        Err(CoreError::Invalid(_))
    ));
    let links = "ss://YWVzLTEyOC1nY206cA@1.2.3.4:1#b";
    let second = core.import_file("nodes.txt".into(), links.into()).unwrap();
    assert_eq!(core.profile_content(second.id.clone()).unwrap(), links);
    assert!(matches!(
        core.update_profile(first.id.clone()),
        Err(CoreError::Invalid(_))
    ));

    let edited = core
        .edit_profile(
            first.id.clone(),
            ProfileEdit {
                name: " Work ".into(),
                url: Some("https://ignored.example".into()),
                auto_update: false,
                update_hours: 0,
            },
        )
        .unwrap();
    assert_eq!(
        (
            edited.name.as_str(),
            edited.url,
            edited.auto_update,
            edited.update_hours
        ),
        ("Work", None, false, 1)
    );
    assert!(
        core.edit_profile(
            first.id.clone(),
            ProfileEdit {
                name: " ".into(),
                url: None,
                auto_update: true,
                update_hours: 24,
            },
        )
        .is_err()
    );

    let preview = core.preview_config(first.id.clone()).unwrap();
    assert!(preview.contains("name: a"), "{preview}");
    assert!(preview.contains("<hidden>"));
    assert!(
        core.preview_config(second.id.clone())
            .unwrap()
            .contains("po0-links-")
    );

    core.reorder_profiles(vec![second.id.clone()]).unwrap();
    let order: Vec<String> = core.profiles().into_iter().map(|p| p.id).collect();
    assert_eq!(order, [second.id, first.id]);
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

/// Runs the real engine: `MIHOMO_BIN=/path/to/mihomo cargo test -- --ignored engine`.
#[cfg(unix)]
#[test]
#[ignore = "needs MIHOMO_BIN and network access"]
fn engine_runs_a_real_mihomo() {
    let binary = PathBuf::from(std::env::var("MIHOMO_BIN").expect("MIHOMO_BIN"));
    let dir = temp_dir();
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let server_dir = dir.join("server");
    fs::create_dir_all(&server_dir).unwrap();
    fs::write(
        server_dir.join("config.yaml"),
        format!(
            "log-level: warning\nlisteners:\n  - {{name: ss-in, type: shadowsocks, listen: 127.0.0.1, port: {port}, cipher: aes-128-gcm, password: test-password-123}}\n"
        ),
    )
    .unwrap();
    let mut server = std::process::Command::new(&binary)
        .args([
            "-d",
            server_dir.to_str().unwrap(),
            "-f",
            server_dir.join("config.yaml").to_str().unwrap(),
        ])
        .spawn()
        .unwrap();
    thread::sleep(Duration::from_secs(1));

    let core = Core::new(options(&dir)).unwrap();
    let mut app_settings = core.app_settings();
    app_settings.capture_logs = true;
    core.set_app_settings(app_settings).unwrap();
    let userinfo = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        "aes-128-gcm:test-password-123",
    );
    core.import_links(format!("ss://{userinfo}@127.0.0.1:{port}#local-ss"))
        .unwrap();
    let mut engine_options = core.engine_options();
    engine_options.mixed_port = unused_port();
    engine_options.log_level = LogLevel::Info;
    core.set_engine_options(engine_options).unwrap();
    core.start(None).unwrap();
    assert_eq!(core.status().engine, EngineState::Running);

    let groups = core.groups().unwrap();
    let group = groups
        .iter()
        .find(|g| g.name == "PROXY")
        .expect("PROXY group");
    assert_eq!(
        group
            .nodes
            .iter()
            .map(|n| n.name.as_str())
            .collect::<Vec<_>>(),
        ["local-ss"]
    );
    assert_eq!(core.status().current_node.as_deref(), Some("local-ss"));
    let tested = core.test_delay("PROXY".into()).unwrap();
    assert!(tested.nodes[0].delay.unwrap_or(0) > 0, "{tested:?}");
    let kept = core.groups().unwrap();
    let node = &kept.iter().find(|g| g.name == "PROXY").unwrap().nodes[0];
    assert_eq!(node.kind, "Shadowsocks", "{kept:?}");
    assert!(node.delay.unwrap_or(0) > 0, "{kept:?}");

    let exit = core.exit_ip().unwrap();
    assert!(!exit.ip.is_empty());
    thread::sleep(Duration::from_millis(1500));

    let mixed = core.proxy_url().unwrap();
    let mut held = std::net::TcpStream::connect(mixed.trim_start_matches("http://")).unwrap();
    write!(held, "CONNECT 127.0.0.1:{port} HTTP/1.1\r\n\r\n").unwrap();
    thread::sleep(Duration::from_millis(2500));
    let target = format!("127.0.0.1:{port}");
    let connections = core.connections();
    assert!(
        connections.items.iter().any(|c| c.host == target),
        "{connections:?}"
    );
    assert!(connections.download_total > 0);
    assert!(core.requests().iter().any(|c| c.host == target));
    assert!(
        core.logs().iter().any(|l| l.message.contains(&target)),
        "{:?}",
        core.logs()
    );
    assert!(!core.traffic_history().is_empty());
    assert!(core.memory() > 0);
    core.close_all_connections().unwrap();
    assert!(core.connections().items.iter().all(|c| c.host != target));
    drop(held);
    assert!(core.test_node_delay("local-ss".into()).unwrap() > 0);
    assert!(!core.rules().unwrap().is_empty());
    let providers = core.providers().unwrap();
    let links = providers
        .iter()
        .find(|p| p.kind == ProviderKind::Proxy && p.vehicle == "File")
        .unwrap_or_else(|| panic!("{providers:?}"));
    assert_eq!(links.count, 1);
    core.update_provider(ProviderKind::Proxy, links.name.clone())
        .unwrap();
    assert_eq!(core.geo_files().len(), 4);

    core.set_mode(Mode::Global).unwrap();
    let global = core.groups().unwrap().remove(0);
    assert_eq!(global.name, "GLOBAL");
    assert_eq!(global.now.as_deref(), Some("PROXY"), "{global:?}");
    assert_eq!(core.status().current_node.as_deref(), Some("local-ss"));
    core.set_mode(Mode::Rule).unwrap();
    core.import_links(format!("ss://{userinfo}@127.0.0.1:{port}#second"))
        .unwrap();
    let nodes = core.groups().unwrap()[0].nodes.len();
    assert_eq!(nodes, 2, "reload picked up the new link");
    core.select_node("PROXY".into(), "second".into()).unwrap();
    assert_eq!(core.status().current_node.as_deref(), Some("second"));

    let pid: u32 =
        serde_json::from_slice::<Value>(&fs::read(dir.join("core/run/session.json")).unwrap())
            .unwrap()["pid"]
            .as_u64()
            .unwrap() as u32;
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    thread::sleep(Duration::from_secs(2));
    assert!(
        matches!(core.status().engine, EngineState::Failed(_)),
        "{:?}",
        core.status()
    );

    core.start(None).unwrap();
    assert_eq!(core.status().engine, EngineState::Running);
    assert!(core.was_connected());
    core.shutdown();
    let reopened = Core::new(options(&dir)).unwrap();
    assert!(reopened.was_connected(), "quitting keeps the intent");
    reopened.start(None).unwrap();
    reopened.stop();
    assert_eq!(reopened.status().engine, EngineState::Stopped);
    assert!(reopened.connections().items.is_empty());
    assert!(reopened.traffic_history().is_empty());
    assert!(!reopened.was_connected());
    reopened.shutdown();
    server.kill().unwrap();
    server.wait().unwrap();
    fs::remove_dir_all(dir).unwrap();
}

/// A provider that takes a while to download must be loaded by the time `start` returns.
#[cfg(unix)]
#[test]
#[ignore = "needs MIHOMO_BIN"]
fn engine_waits_for_providers() {
    let dir = temp_dir();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            let _ = stream.read(&mut [0; 4096]);
            thread::sleep(Duration::from_secs(3));
            let body = "proxies:\n  - {name: slow, type: ss, server: 127.0.0.1, port: 1, cipher: aes-128-gcm, password: p}\n";
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let core = Core::new(options(&dir)).unwrap();
    core.set_engine_options(EngineOptions {
        mixed_port: unused_port(),
        ..core.engine_options()
    })
    .unwrap();
    core.import_file(
        "slow.yaml".into(),
        format!(
            "proxy-providers:\n  slow: {{type: http, url: 'http://127.0.0.1:{port}/'}}\nproxy-groups:\n  - {{name: PROXY, type: select, use: [slow]}}\nrules:\n  - IP-CIDR,127.0.0.0/8,DIRECT,no-resolve\n  - MATCH,PROXY\n"
        ),
    )
    .unwrap();
    core.start(None).unwrap();
    let groups = core.groups().unwrap();
    let names: Vec<&str> = groups[0].nodes.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["slow"], "{groups:?}");
    assert_eq!(groups[0].nodes[0].kind, "Shadowsocks");
    assert_eq!(core.status().current_node.as_deref(), Some("slow"));
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn groups_carry_their_icon() {
    let proxies = json!({
        "Proxy": {"type": "Selector", "now": "a", "all": ["a"], "icon": " https://example.com/hk.png "},
        "Auto": {"type": "URLTest", "now": "a", "all": ["a"], "icon": ""},
        "a": {"type": "Shadowsocks", "history": [{"delay": 42}]},
    });
    let proxies = proxies.as_object().unwrap();
    let group = Core::build_group(proxies, "Proxy").unwrap();
    assert_eq!(group.icon.as_deref(), Some("https://example.com/hk.png"));
    assert_eq!(group.nodes[0].delay, Some(42));
    assert_eq!(Core::build_group(proxies, "Auto").unwrap().icon, None);
}

#[test]
fn a_backup_restores_profiles_and_settings() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let saved = core.import_links("vless://u@h:1#a".into()).unwrap().profile;
    core.set_mode(Mode::Global).unwrap();
    core.set_app_settings(AppSettings {
        pure_black: true,
        android_vpn: AndroidVpnOptions {
            allow_bypass: true,
            system_proxy: true,
            ipv6: false,
        },
        ..core.app_settings()
    })
    .unwrap();
    let backup = core.backup().unwrap();
    core.shutdown();

    let other = temp_dir();
    let restored = Core::new(options(&other)).unwrap();
    let local = restored
        .import_file("local.yaml".into(), "proxies: []\n".into())
        .unwrap();
    restored
        .restore(backup.clone(), RestoreScope::Profiles)
        .unwrap();
    assert_eq!(
        restored.profiles().len(),
        2,
        "the default strategy keeps local profiles"
    );
    assert_eq!(restored.status().mode, Mode::Rule);
    assert!(!restored.app_settings().pure_black);
    assert_eq!(
        restored.app_settings().android_vpn,
        AndroidVpnOptions::default()
    );

    restored
        .set_app_settings(AppSettings {
            restore_strategy: RestoreStrategy::Override,
            ..restored.app_settings()
        })
        .unwrap();
    restored.restore(backup, RestoreScope::All).unwrap();
    let profiles = restored.profiles();
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].id, saved.id);
    assert!(profiles[0].selected);
    assert_eq!(restored.status().mode, Mode::Global);
    assert!(restored.app_settings().pure_black);
    assert_eq!(
        restored.app_settings().android_vpn,
        AndroidVpnOptions {
            allow_bypass: true,
            system_proxy: true,
            ipv6: false,
        }
    );
    assert!(restored.profile_content(local.id).is_err());
    assert!(
        restored
            .restore(b"not a zip".to_vec(), RestoreScope::All)
            .is_err()
    );
    restored.shutdown();
    fs::remove_dir_all(dir).unwrap();
    fs::remove_dir_all(other).unwrap();
}

#[cfg(unix)]
#[test]
fn restoring_statistics_mode_changes_which_traffic_is_counted() {
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::AtomicBool;

    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let socket = dir.join("monitor.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = thread::spawn(move || {
        for _ in 0..4 {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let body = json!({
                "uploadTotal": 600, "downloadTotal": 6000,
                "connections": [
                    {"id": "proxy", "metadata": {}, "upload": 100, "download": 1000, "chains": ["node", "PROXY"]},
                    {"id": "direct", "metadata": {}, "upload": 500, "download": 5000, "chains": ["DIRECT"]},
                ],
            }).to_string();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    let controller = engine::Controller::new(engine::Endpoint::Unix(socket), String::new());
    let stopped = AtomicBool::new(false);
    for target in [true, false] {
        core.set_app_settings(AppSettings {
            only_proxy_traffic: target,
            ..core.app_settings()
        })
        .unwrap();
        let saved = core.backup().unwrap();
        core.set_app_settings(AppSettings {
            only_proxy_traffic: !target,
            ..core.app_settings()
        })
        .unwrap();
        core.engine.monitor.poll(&controller, &stopped).unwrap();
        assert_eq!(
            core.engine.monitor.connections().upload_total,
            if target { 600 } else { 100 }
        );
        core.restore(saved, RestoreScope::All).unwrap();
        core.engine.monitor.poll(&controller, &stopped).unwrap();
        let counts = core.engine.monitor.connections();
        assert_eq!(
            (counts.upload_total, counts.download_total),
            if target { (100, 1000) } else { (600, 6000) }
        );
    }
    server.join().unwrap();
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "needs MIHOMO_BIN on Linux"]
fn engine_rejects_invalid_profile_without_changing_selection() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    core.set_engine_options(EngineOptions {
        mixed_port: unused_port(),
        ..core.engine_options()
    })
    .unwrap();
    let a = core.import_file("a.yaml".into(), "proxies: []\nproxy-groups: [{name: A, type: select, proxies: [DIRECT]}]\nrules: ['MATCH,A']\n".into()).unwrap();
    let b = core.import_file("b.yaml".into(), "proxies: []\nproxy-groups: [{name: B, type: select, proxies: [MISSING]}]\nrules: ['MATCH,B']\n".into()).unwrap();
    core.start(None).unwrap();
    for _ in 0..2 {
        assert!(core.select_profile(b.id.clone()).is_err());
        assert_eq!(core.status().profile_id.as_ref(), Some(&a.id));
        assert!(
            core.profiles()
                .iter()
                .find(|p| p.id == a.id)
                .unwrap()
                .selected
        );
        assert!(core.groups().unwrap().iter().any(|group| group.name == "A"));
        let saved: Settings =
            serde_json::from_slice(&fs::read(dir.join("core/settings.json")).unwrap()).unwrap();
        assert_eq!(saved.current_profile.as_ref(), Some(&a.id));
    }
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "needs MIHOMO_BIN on Linux"]
fn engine_does_not_reuse_another_profiles_provider_cache() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    core.set_engine_options(EngineOptions {
        mixed_port: unused_port(),
        ..core.engine_options()
    })
    .unwrap();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let requested = Arc::new(Mutex::new(Vec::new()));
    let requests = requested.clone();
    thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            let mut buffer = [0; 4096];
            let length = stream.read(&mut buffer).unwrap();
            let request = String::from_utf8_lossy(&buffer[..length]);
            let path = request.split_whitespace().nth(1).unwrap().to_owned();
            let body = match path.as_str() {
                "/proxy-a" => {
                    "proxies: [{name: nodeA, type: ss, server: 127.0.0.1, port: 1, cipher: aes-128-gcm, password: fixture}]\n"
                }
                "/proxy-b" => {
                    "proxies: [{name: nodeB, type: ss, server: 127.0.0.1, port: 1, cipher: aes-128-gcm, password: fixture}]\n"
                }
                "/rule-a" => "payload:\n  - a.invalid\n",
                "/rule-b" => "payload:\n  - b.invalid\n  - c.invalid\n",
                _ => panic!("unexpected provider {path}"),
            };
            lock(&requests).push(path);
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    let config = |suffix: &str| {
        format!(
            "proxy-providers:\n  p: {{type: http, url: http://127.0.0.1:{port}/proxy-{suffix}, path: ./same.yaml, interval: 3600, health-check: {{enable: false}}}}\nrule-providers:\n  r: {{type: http, behavior: domain, url: http://127.0.0.1:{port}/rule-{suffix}, path: ./same-rules.yaml, interval: 3600}}\nproxy-groups: [{{name: PROXY, type: select, use: [p]}}]\nrules: ['RULE-SET,r,DIRECT', 'MATCH,DIRECT']\n"
        )
    };
    core.import_file("a.yaml".into(), config("a")).unwrap();
    let b = core.import_file("b.yaml".into(), config("b")).unwrap();
    core.start(None).unwrap();
    core.select_profile(b.id).unwrap();
    let group = core
        .groups()
        .unwrap()
        .into_iter()
        .find(|group| group.name == "PROXY")
        .unwrap();
    assert_eq!(
        group
            .nodes
            .into_iter()
            .map(|node| node.name)
            .collect::<Vec<_>>(),
        ["nodeB"]
    );
    let rule = core
        .providers()
        .unwrap()
        .into_iter()
        .find(|provider| provider.kind == ProviderKind::Rule && provider.name == "r")
        .unwrap();
    assert_eq!(rule.count, 2);
    let mut paths = lock(&requested).clone();
    paths.sort();
    assert_eq!(paths, ["/proxy-a", "/proxy-b", "/rule-a", "/rule-b"]);
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "needs MIHOMO_BIN on Linux"]
fn engine_android_port_changes_require_disconnect_before_settings_or_restore() {
    let dir = temp_dir();
    let mut config = options(&dir);
    config.platform = Platform::Android;
    let core = Core::new(config).unwrap();
    let profile = core
        .import_file(
            "a.yaml".into(),
            "proxies: []\nrules: ['MATCH,DIRECT']\n".into(),
        )
        .unwrap();
    let mut changed = core.engine_options();
    changed.mixed_port = unused_port();
    core.set_engine_options(changed.clone()).unwrap();
    let backup = core.backup().unwrap();
    let mut current = changed.clone();
    current.mixed_port = unused_port();
    core.set_engine_options(current.clone()).unwrap();
    core.save_profile_content(
        profile.id.clone(),
        "proxies: []\nrules: ['MATCH,REJECT']\n".into(),
    )
    .unwrap();
    core.start(None).unwrap();
    let before = fs::read(dir.join("core/settings.json")).unwrap();
    let content = core.profile_content(profile.id.clone()).unwrap();
    assert_eq!(core.mixed_proxy_port(), current.mixed_port);
    assert!(matches!(
        core.set_engine_options(changed),
        Err(CoreError::Invalid(_))
    ));
    assert!(matches!(
        core.restore(backup, RestoreScope::All),
        Err(CoreError::Invalid(_))
    ));
    assert_eq!(core.engine_options(), current);
    assert_eq!(fs::read(dir.join("core/settings.json")).unwrap(), before);
    assert_eq!(core.profile_content(profile.id).unwrap(), content);
    assert_eq!(core.mixed_proxy_port(), current.mixed_port);
    core.pause();
    assert!(core.was_connected());
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

/// A WebDAV server holding one file, which answers each request on its own connection and logs its request line.
fn serve_webdav() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = Arc::new(Mutex::new(Vec::new()));
    let seen = log.clone();
    thread::spawn(move || {
        let mut stored: Option<Vec<u8>> = None;
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut data = Vec::new();
            let mut buf = [0u8; 8192];
            let head_end = loop {
                if let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    break at + 4;
                }
                let read = stream.read(&mut buf).unwrap();
                assert!(read > 0, "the request ended early");
                data.extend_from_slice(&buf[..read]);
            };
            let head = String::from_utf8_lossy(&data[..head_end]).to_ascii_lowercase();
            let length: usize = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .map_or(0, |value| value.trim().parse().unwrap());
            while data.len() < head_end + length {
                let read = stream.read(&mut buf).unwrap();
                data.extend_from_slice(&buf[..read]);
            }
            let line = head
                .lines()
                .next()
                .unwrap()
                .trim_end_matches(" http/1.1")
                .to_owned();
            lock(&seen).push(line.clone());
            let reply = |status: &str, body: &[u8]| {
                let mut reply = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .into_bytes();
                reply.extend_from_slice(body);
                reply
            };
            let response = if !head.contains("authorization: basic dxnlcjpwyxnz") {
                reply("401 Unauthorized", b"")
            } else if line == "propfind /dav/" {
                reply("207 Multi-Status", b"<multistatus xmlns=\"DAV:\"/>")
            } else if line == "mkcol /dav/po0-clash/" {
                reply("201 Created", b"")
            } else if line == "put /dav/po0-clash/backup.zip" {
                stored = Some(data[head_end..].to_vec());
                reply("201 Created", b"")
            } else if let ("get /dav/po0-clash/backup.zip", Some(file)) = (line.as_str(), &stored) {
                reply("200 OK", file)
            } else {
                reply("404 Not Found", b"")
            };
            stream.write_all(&response).unwrap();
        }
    });
    (format!("http://127.0.0.1:{port}/dav"), log)
}

#[test]
fn backups_go_to_webdav_and_come_back() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let links = core.import_links("vless://u@h:1#b".into()).unwrap().profile;
    let (url, requests) = serve_webdav();
    let dav = WebDav {
        url,
        user: "user".into(),
        password: "pass".into(),
        file_name: String::new(),
    };
    let wrong = WebDav {
        password: "wrong".into(),
        ..dav.clone()
    };
    assert!(core.check_webdav(wrong).is_err());
    core.check_webdav(dav.clone()).unwrap();
    assert!(core.backup_to_webdav().is_err(), "nothing set up yet");
    core.set_app_settings(AppSettings {
        webdav: Some(dav),
        ..core.app_settings()
    })
    .unwrap();
    assert!(
        core.restore_from_webdav(RestoreScope::All).is_err(),
        "nothing uploaded yet"
    );
    core.backup_to_webdav().unwrap();
    core.remove_profile(links.id.clone()).unwrap();
    core.restore_from_webdav(RestoreScope::Profiles).unwrap();
    assert_eq!(core.profiles()[0].id, links.id);
    assert_eq!(core.profile_content(links.id).unwrap(), "vless://u@h:1#b");
    assert_eq!(
        *lock(&requests),
        [
            "propfind /dav/",
            "propfind /dav/",
            "get /dav/po0-clash/backup.zip",
            "mkcol /dav/po0-clash/",
            "put /dav/po0-clash/backup.zip",
            "get /dav/po0-clash/backup.zip",
        ]
    );
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn failed_capture_logs_reload_restores_previous_settings() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    core.import_links("vless://u@h:1#a".into()).unwrap();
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
        engine::Runner::Controlled(Arc::new(std::sync::atomic::AtomicBool::new(true))),
        1,
    ));
    engine::save_record(&core.paths.run, &session).unwrap();
    core.engine.install(session.clone());
    core.engine.set_state(EngineState::Running);

    let before = core.app_settings();
    let before_level = core.store.get().effective_log_level();
    assert!(!before.capture_logs);
    let mut changed = before.clone();
    changed.capture_logs = true;
    changed.only_proxy_traffic = !before.only_proxy_traffic;
    assert!(core.set_app_settings(changed.clone()).is_err());
    assert_eq!(core.app_settings(), before);
    assert_eq!(core.engine.monitor.log_level(), before_level);
    assert_eq!(core.engine.monitor.only_proxy(), before.only_proxy_traffic);
    let saved: Settings =
        serde_json::from_slice(&fs::read(dir.join("core/settings.json")).unwrap()).unwrap();
    assert_eq!(saved.app, before);

    assert!(
        core.set_app_settings(changed).is_err(),
        "retrying the same value must still try the reload"
    );
    assert_eq!(core.app_settings(), before);

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
fn install_controlled_session(
    core: &Arc<Core>,
    mock: &MockController,
    confirmed: Arc<AtomicBool>,
) -> Arc<Session> {
    let mut runtime = Runtime::new(
        core.platform,
        &core.paths.run,
        core.paths.home.clone(),
        core.store.read(|s| s.route_mode),
        None,
        unused_port(),
    )
    .unwrap();
    runtime.controller =
        engine::Controller::new(engine::Endpoint::Unix(mock.socket.clone()), String::new());
    let session = Arc::new(Session::new(
        runtime,
        engine::Runner::Controlled(confirmed),
        1,
    ));
    engine::save_record(&core.paths.run, &session).unwrap();
    core.engine.install(session.clone());
    core.engine.set_state(EngineState::Running);
    session
}

#[cfg(unix)]
#[test]
fn failed_engine_options_roll_back_and_retry_reaches_the_engine() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let yaml = "proxies:\n  - {name: a, type: ss, server: 1.2.3.4, port: 1, cipher: aes-128-gcm, password: p}\n";
    core.import_file("work.yaml".into(), yaml.into()).unwrap();
    let mut app = core.app_settings();
    app.capture_logs = true;
    core.set_app_settings(app).unwrap();
    let selected = Arc::new(Mutex::new("a".to_owned()));
    let attempts = Arc::new(AtomicUsize::new(0));
    let mock = MockController::start(&dir, {
        let selected = selected.clone();
        let attempts = attempts.clone();
        move |method, path, body| {
            if method == "PUT" && path.starts_with("/configs") {
                if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                    return (400, json!({"message": "boom"}).to_string());
                }
                return (204, String::new());
            }
            selector_mock(&selected, method, path, body)
        }
    });
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    install_mock_session(&core, &mock);
    mock.clear();
    recorder.take();

    let before = core.engine_options();
    let before_level = core.engine.monitor.log_level();
    assert_eq!(before_level, LogLevel::Info);
    let mut changed = before.clone();
    changed.test_url = "https://example.com/check".into();
    changed.log_level = LogLevel::Debug;

    assert!(core.set_engine_options(changed.clone()).is_err());
    assert_eq!(core.engine_options(), before);
    assert_eq!(core.engine.monitor.log_level(), before_level);
    let saved: Settings =
        serde_json::from_slice(&fs::read(dir.join("core/settings.json")).unwrap()).unwrap();
    assert_eq!(saved.options, before);
    assert_eq!(recorder.take(), [Change::Status, Change::Groups]);
    assert_eq!(mock.requests(), ["PUT /configs?force=true"]);

    mock.clear();
    core.set_engine_options(changed.clone()).unwrap();
    assert_eq!(core.engine_options(), changed);
    assert_eq!(core.engine.monitor.log_level(), LogLevel::Debug);
    let saved: Settings =
        serde_json::from_slice(&fs::read(dir.join("core/settings.json")).unwrap()).unwrap();
    assert_eq!(saved.options, changed);
    assert_eq!(recorder.take(), [Change::Status, Change::Groups]);
    assert_eq!(
        mock.requests(),
        [
            "PUT /configs?force=true",
            "GET /group",
            "PUT /proxies/GLOBAL",
            "GET /group"
        ]
    );

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn failed_mode_patch_rolls_back_and_retry_succeeds() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let yaml = "proxies:\n  - {name: a, type: ss, server: 1.2.3.4, port: 1, cipher: aes-128-gcm, password: p}\n";
    core.import_file("work.yaml".into(), yaml.into()).unwrap();
    let selected = Arc::new(Mutex::new("a".to_owned()));
    let attempts = Arc::new(AtomicUsize::new(0));
    let mock = MockController::start(&dir, {
        let selected = selected.clone();
        let attempts = attempts.clone();
        move |method, path, body| {
            if method == "PATCH" && path == "/configs" {
                if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                    return (400, json!({"message": "boom"}).to_string());
                }
                return (204, String::new());
            }
            selector_mock(&selected, method, path, body)
        }
    });
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    install_mock_session(&core, &mock);
    mock.clear();
    recorder.take();

    assert_eq!(core.status().mode, Mode::Rule);
    assert!(core.set_mode(Mode::Global).is_err());
    assert_eq!(core.status().mode, Mode::Rule);
    let saved: Settings =
        serde_json::from_slice(&fs::read(dir.join("core/settings.json")).unwrap()).unwrap();
    assert_eq!(saved.mode, Mode::Rule);
    assert_eq!(mock.requests(), ["PATCH /configs"]);
    assert!(recorder.take().is_empty());

    mock.clear();
    core.set_mode(Mode::Global).unwrap();
    assert_eq!(core.status().mode, Mode::Global);
    let saved: Settings =
        serde_json::from_slice(&fs::read(dir.join("core/settings.json")).unwrap()).unwrap();
    assert_eq!(saved.mode, Mode::Global);
    assert_eq!(mock.requests(), ["PATCH /configs", "GET /group"]);
    assert_eq!(recorder.take(), [Change::Status, Change::Groups]);
    assert_eq!(core.status().current_node.as_deref(), Some("a"));

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn failed_route_mode_restart_rolls_back_and_retry_succeeds() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let yaml = "proxies:\n  - {name: a, type: ss, server: 1.2.3.4, port: 1, cipher: aes-128-gcm, password: p}\n";
    core.import_file("work.yaml".into(), yaml.into()).unwrap();
    let mock = MockController::start(&dir, |_, _, _| (204, String::new()));
    let confirmed = Arc::new(AtomicBool::new(false));
    let session = install_controlled_session(&core, &mock, confirmed.clone());
    assert_eq!(session.runtime.tun_fd, None);
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    recorder.take();

    assert_eq!(core.status().route_mode, RouteMode::SystemProxy);
    assert!(core.set_route_mode(RouteMode::Tun).is_err());
    assert_eq!(core.status().route_mode, RouteMode::SystemProxy);
    let saved: Settings =
        serde_json::from_slice(&fs::read(dir.join("core/settings.json")).unwrap()).unwrap();
    assert_eq!(saved.route_mode, RouteMode::SystemProxy);
    assert_eq!(recorder.take(), [Change::Status, Change::Groups]);
    assert!(core.engine.session().is_some());

    // The controlled runner cannot launch mihomo; drop the failed session so the retry takes the
    // no-session path and proves the rolled-back route mode is applied again.
    confirmed.store(true, Ordering::SeqCst);
    core.engine.take();
    core.set_route_mode(RouteMode::Tun).unwrap();
    assert_eq!(core.status().route_mode, RouteMode::Tun);
    let saved: Settings =
        serde_json::from_slice(&fs::read(dir.join("core/settings.json")).unwrap()).unwrap();
    assert_eq!(saved.route_mode, RouteMode::Tun);
    assert_eq!(recorder.take(), [Change::Status]);
    assert!(mock.requests().is_empty());

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn failed_engine_options_restart_rolls_back_and_keeps_the_failed_engine_state() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let yaml = "proxies:\n  - {name: a, type: ss, server: 1.2.3.4, port: 1, cipher: aes-128-gcm, password: p}\n";
    core.import_file("work.yaml".into(), yaml.into()).unwrap();
    let mock = MockController::start(&dir, |_, _, _| (204, String::new()));
    let confirmed = Arc::new(AtomicBool::new(false));
    install_controlled_session(&core, &mock, confirmed);
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    recorder.take();

    let before = core.engine_options();
    let mut changed = before.clone();
    changed.bypass_domains.push("localhost".into());
    assert!(core.set_engine_options(changed.clone()).is_err());
    assert_eq!(core.engine_options(), before);
    let saved: Settings =
        serde_json::from_slice(&fs::read(dir.join("core/settings.json")).unwrap()).unwrap();
    assert_eq!(saved.options, before);
    assert!(matches!(core.engine.state(), EngineState::Failed(_)));
    assert_eq!(recorder.take(), [Change::Status, Change::Groups]);
    assert!(core.engine.session().is_some());

    assert!(
        core.set_engine_options(changed).is_err(),
        "retrying the same options must still attempt the restart"
    );
    assert_eq!(core.engine_options(), before);
    assert_eq!(recorder.take(), [Change::Status, Change::Groups]);
    assert!(core.engine.session().is_some());

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn provider_update_refreshes_current_node_and_generation_for_proxy_only() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let selected = Arc::new(Mutex::new("a".to_owned()));
    let mock = MockController::start(&dir, {
        let selected = selected.clone();
        move |method, path, body| {
            if method == "PUT" && path == "/providers/proxies/provider-a" {
                *lock(&selected) = "b".to_owned();
            }
            selector_mock(&selected, method, path, body)
        }
    });
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    core.import_links("vless://u@h:1#a\nvless://u@h:2#b".into())
        .unwrap();
    install_mock_session(&core, &mock);
    core.reload().unwrap();
    assert_eq!(core.status().current_node.as_deref(), Some("a"));
    let generation = core.status().config_generation;
    mock.clear();
    recorder.take();

    core.update_provider(ProviderKind::Proxy, "provider-a".into())
        .unwrap();
    assert_eq!(
        mock.requests(),
        ["PUT /providers/proxies/provider-a", "GET /group"]
    );
    assert_eq!(core.status().current_node.as_deref(), Some("b"));
    assert_eq!(core.status().config_generation, generation + 1);
    assert_eq!(
        recorder.take(),
        [Change::Providers, Change::Groups, Change::Status]
    );

    mock.clear();
    core.update_provider(ProviderKind::Rule, "rules".into())
        .unwrap();
    assert_eq!(mock.requests(), ["PUT /providers/rules/rules"]);
    assert_eq!(core.status().current_node.as_deref(), Some("b"));
    assert_eq!(core.status().config_generation, generation + 1);
    assert!(recorder.take().is_empty());

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn noop_lifecycle_operations_do_not_suspend_whitelist_requests() {
    let dir = temp_dir();
    let (core, mock, recorder) = selector_core(&dir);
    core.import_links("vless://u@h:1#a".into()).unwrap();
    recorder.take();
    let transitions = core.whitelist.transition_count();
    core.stop();
    core.pause();
    assert_eq!(core.whitelist.transition_count(), transitions);
    assert!(recorder.take().is_empty());

    let session = install_mock_session(&core, &mock);
    mock.clear();
    recorder.take();
    core.start(session.runtime.tun_fd).unwrap();
    let options = core.engine_options();
    core.set_engine_options(options).unwrap();
    let current = core.status().profile_id.unwrap();
    core.select_profile(current).unwrap();
    assert!(core.select_profile("missing".into()).is_err());
    assert_eq!(core.whitelist.transition_count(), transitions);
    assert!(mock.requests().is_empty());
    assert!(recorder.take().is_empty());
    assert!(core.engine.session().is_some());

    core.stop();
    assert_eq!(core.whitelist.transition_count(), transitions + 1);
    assert_eq!(recorder.take(), [Change::Status, Change::Groups]);
    core.stop();
    assert_eq!(core.whitelist.transition_count(), transitions + 1);
    assert!(recorder.take().is_empty());

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn rejected_android_port_change_does_not_suspend_whitelist_requests() {
    let dir = temp_dir();
    let mut android = options(&dir);
    android.platform = Platform::Android;
    let core = Core::new(android).unwrap();
    core.import_links("vless://u@h:1#a".into()).unwrap();
    let mock = MockController::start(&dir, |_, _, _| (204, String::new()));
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    install_mock_session(&core, &mock);
    mock.clear();
    recorder.take();
    let transitions = core.whitelist.transition_count();
    let before = core.engine_options();
    let mut changed = before.clone();
    changed.mixed_port = before.mixed_port.wrapping_add(1);
    assert!(matches!(
        core.set_engine_options(changed),
        Err(CoreError::Invalid(_))
    ));
    assert_eq!(core.engine_options(), before);
    assert_eq!(core.whitelist.transition_count(), transitions);
    assert!(mock.requests().is_empty());
    assert!(recorder.take().is_empty());

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn whitelist_check_time_updates_are_notified_but_identical_state_is_not() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    let entries = core
        .add_whitelist_entries("pgnfw_abcdefghijkl".into(), "home".into(), None, 5)
        .unwrap();
    let id = entries[0].id.clone();
    recorder.take();

    let result = |at| WhitelistResult {
        outcome: WhitelistOutcome::Applied,
        ip: Some("1.2.3.4".into()),
        message: None,
        at,
    };
    core.whitelist.record_result(&id, result(100));
    core.emit_whitelist_change();
    assert_eq!(recorder.take(), [Change::Whitelist]);
    core.emit_whitelist_change();
    assert!(recorder.take().is_empty());

    core.whitelist.record_result(&id, result(101));
    core.emit_whitelist_change();
    assert_eq!(recorder.take(), [Change::Whitelist]);
    assert_eq!(core.whitelist().entries[0].result.as_ref().unwrap().at, 101);

    let state = core.whitelist();
    let json = serde_json::to_vec(&state).unwrap();
    let started = std::time::Instant::now();
    for at in 102..1102 {
        core.whitelist.record_result(&id, result(at));
        core.emit_whitelist_change();
    }
    let elapsed = started.elapsed();
    assert_eq!(recorder.take().len(), 1000);
    println!(
        "whitelist notification cost: {} bytes for {} entries, 1000 updates in {:?}",
        json.len(),
        state.entries.len(),
        elapsed
    );
    assert!(json.len() < 512);
    assert!(elapsed < Duration::from_secs(2));

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn failed_restore_rolls_back_settings_and_retry_succeeds() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let yaml = "proxies:\n  - {name: a, type: ss, server: 1.2.3.4, port: 1, cipher: aes-128-gcm, password: p}\n";
    let profile = core.import_file("work.yaml".into(), yaml.into()).unwrap();
    let before = core.engine_options();
    let mut restored = before.clone();
    restored.test_url = "https://example.com/restored".into();
    core.set_engine_options(restored.clone()).unwrap();
    let backup = core.backup().unwrap();
    core.set_engine_options(before.clone()).unwrap();

    let changed_yaml = "proxies:\n  - {name: a, type: ss, server: 5.6.7.8, port: 2, cipher: aes-128-gcm, password: p}\n";
    core.save_profile_content(profile.id.clone(), changed_yaml.into())
        .unwrap();
    let before_settings = core.store.get();
    let before_content = core.profile_content(profile.id.clone()).unwrap();

    let selected = Arc::new(Mutex::new("a".to_owned()));
    let attempts = Arc::new(AtomicUsize::new(0));
    let mock = MockController::start(&dir, {
        let selected = selected.clone();
        let attempts = attempts.clone();
        move |method, path, body| {
            if method == "PUT" && path.starts_with("/configs") {
                if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                    return (400, json!({"message": "boom"}).to_string());
                }
                return (204, String::new());
            }
            selector_mock(&selected, method, path, body)
        }
    });
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    install_mock_session(&core, &mock);
    mock.clear();
    recorder.take();

    assert!(core.restore(backup.clone(), RestoreScope::All).is_err());
    assert_eq!(core.engine_options(), before);
    assert_eq!(core.store.get(), before_settings);
    assert_eq!(
        core.profile_content(profile.id.clone()).unwrap(),
        before_content
    );
    let saved: Settings =
        serde_json::from_slice(&fs::read(dir.join("core/settings.json")).unwrap()).unwrap();
    assert_eq!(saved, before_settings);
    assert!(core.engine.session().is_some());
    assert_eq!(
        mock.requests()
            .iter()
            .filter(|request| request.ends_with("/configs?force=true"))
            .count(),
        1
    );
    let changes = recorder.take();
    assert!(changes.contains(&Change::Profiles));
    assert!(changes.contains(&Change::Status));
    assert!(changes.contains(&Change::Groups));

    mock.clear();
    core.restore(backup, RestoreScope::All).unwrap();
    assert_eq!(core.engine_options(), restored);
    assert_eq!(core.profile_content(profile.id.clone()).unwrap(), yaml);
    let saved: Settings =
        serde_json::from_slice(&fs::read(dir.join("core/settings.json")).unwrap()).unwrap();
    assert_eq!(saved.options, restored);

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn status_generations_track_session_config_and_network_changes() {
    let dir = temp_dir();
    let (core, mock, _recorder) = selector_core(&dir);
    let initial = core.status();
    assert_eq!(
        (
            initial.session_generation,
            initial.config_generation,
            initial.network_generation
        ),
        (0, 0, 0)
    );
    let json = serde_json::to_value(&initial).unwrap();
    for field in ["sessionGeneration", "configGeneration", "networkGeneration"] {
        assert!(json.get(field).is_some(), "missing {field}");
    }

    core.network_changed();
    assert_eq!(core.status().network_generation, 1);
    core.import_links("vless://u@h:1#a".into()).unwrap();
    assert_eq!(core.status().config_generation, 0);

    let session = install_mock_session(&core, &mock);
    assert_eq!(core.status().session_generation, session.generation);
    assert_eq!(core.status().session_generation, 1);
    assert_eq!(core.status().config_generation, 0);

    core.reload().unwrap();
    assert_eq!(core.status().config_generation, 1);
    core.set_mode(Mode::Global).unwrap();
    assert_eq!(core.status().config_generation, 2);
    let mut options = core.engine_options();
    options.test_url = "https://example.com/generation".into();
    core.set_engine_options(options).unwrap();
    assert_eq!(core.status().config_generation, 3);
    core.network_changed();
    assert_eq!(core.status().network_generation, 2);
    assert_eq!(core.status().config_generation, 3);

    let status = core.status();
    let json = serde_json::to_value(&status).unwrap();
    assert_eq!(json["sessionGeneration"].as_u64(), Some(1));
    assert_eq!(json["configGeneration"].as_u64(), Some(3));
    assert_eq!(json["networkGeneration"].as_u64(), Some(2));

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn config_generation_ignores_subscription_list_changes() {
    let dir = temp_dir();
    let (core, mock, recorder) = selector_core(&dir);
    let yaml = "proxies:\n  - {name: a, type: ss, server: 1.2.3.4, port: 1, cipher: aes-128-gcm, password: p}\n";
    let first = core.import_file("first.yaml".into(), yaml.into()).unwrap();
    let second = core.import_file("second.yaml".into(), yaml.into()).unwrap();
    install_mock_session(&core, &mock);
    let base = core.status().config_generation;
    recorder.take();

    core.reorder_profiles(vec![second.id.clone(), first.id.clone()])
        .unwrap();
    assert_eq!(core.status().config_generation, base);
    assert_eq!(recorder.take(), [Change::Profiles]);

    core.edit_profile(
        second.id.clone(),
        ProfileEdit {
            name: "renamed".into(),
            url: None,
            auto_update: false,
            update_hours: 24,
        },
    )
    .unwrap();
    assert_eq!(core.status().config_generation, base);
    assert_eq!(recorder.take(), [Change::Profiles]);

    let changed = "proxies:\n  - {name: a, type: ss, server: 5.6.7.8, port: 2, cipher: aes-128-gcm, password: p}\n";
    core.save_profile_content(second.id.clone(), changed.into())
        .unwrap();
    assert_eq!(core.status().config_generation, base);
    assert_eq!(recorder.take(), [Change::Profiles]);

    core.select_profile(second.id.clone()).unwrap();
    assert_eq!(core.status().config_generation, base + 1);

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn failed_restore_keeps_content_edited_while_reload_is_pending() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let yaml = "proxies:\n  - {name: a, type: ss, server: 1.2.3.4, port: 1, cipher: aes-128-gcm, password: p}\n";
    let profile = core.import_file("work.yaml".into(), yaml.into()).unwrap();
    let backup = core.backup().unwrap();
    let changed_yaml = "proxies:\n  - {name: a, type: ss, server: 5.6.7.8, port: 2, cipher: aes-128-gcm, password: p}\n";
    core.save_profile_content(profile.id.clone(), changed_yaml.into())
        .unwrap();
    let before_settings = core.store.get();

    let selected = Arc::new(Mutex::new("a".to_owned()));
    let attempts = Arc::new(AtomicUsize::new(0));
    let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let mock = MockController::start(&dir, {
        let selected = selected.clone();
        let attempts = attempts.clone();
        move |method, path, body| {
            if method == "PUT" && path.starts_with("/configs") {
                if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                    entered_tx.send(()).unwrap();
                    release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                    return (400, json!({"message": "boom"}).to_string());
                }
                return (204, String::new());
            }
            selector_mock(&selected, method, path, body)
        }
    });
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    install_mock_session(&core, &mock);
    recorder.take();
    mock.clear();
    let generation = core.status().config_generation;

    let restore_core = core.clone();
    let restore_data = backup.clone();
    let restoring = thread::spawn(move || restore_core.restore(restore_data, RestoreScope::All));
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("restore did not reach its reload");

    let concurrent_yaml = "proxies:\n  - {name: a, type: ss, server: 9.9.9.9, port: 3, cipher: aes-128-gcm, password: p}\n";
    let edit_core = core.clone();
    let edit_id = profile.id.clone();
    let edit_text = concurrent_yaml.to_owned();
    let editing = thread::spawn(move || edit_core.save_profile_content(edit_id, edit_text));
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while core.profile_content(profile.id.clone()).unwrap() != concurrent_yaml {
        assert!(
            std::time::Instant::now() < deadline,
            "concurrent edit did not write while restore reload was pending"
        );
        thread::sleep(Duration::from_millis(5));
    }
    release_tx.send(()).unwrap();
    assert!(restoring.join().unwrap().is_err());
    assert!(editing.join().unwrap().is_ok());

    assert_eq!(
        core.profile_content(profile.id.clone()).unwrap(),
        concurrent_yaml
    );
    assert_eq!(core.store.get(), before_settings);
    assert_eq!(core.status().config_generation, generation + 1);
    assert_eq!(
        mock.requests()
            .iter()
            .filter(|request| request.ends_with("/configs?force=true"))
            .count(),
        2
    );

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn failed_restore_with_different_whitelist_leaves_old_results() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    core.import_links("vless://u@h:1#a".into()).unwrap();
    let backup = core.backup().unwrap();
    let entries = core
        .add_whitelist_entries("pgnfw_abcdefghijkl".into(), "home".into(), None, 5)
        .unwrap();
    let id = entries[0].id.clone();
    let recorded = WhitelistResult {
        outcome: WhitelistOutcome::Applied,
        ip: Some("1.2.3.4".into()),
        message: None,
        at: 100,
    };
    core.whitelist.record_result(&id, recorded.clone());
    let before = core.whitelist();
    assert_eq!(before.entries[0].result.as_ref(), Some(&recorded));
    let before_settings = core.store.get();

    let mock = MockController::start(&dir, |method, path, _| {
        if method == "PUT" && path.starts_with("/configs") {
            return (400, json!({"message": "boom"}).to_string());
        }
        (204, String::new())
    });
    let recorder = Arc::new(Recorder::default());
    core.set_listener(recorder.clone());
    install_mock_session(&core, &mock);
    recorder.take();

    assert!(core.restore(backup, RestoreScope::All).is_err());
    assert_eq!(core.whitelist(), before);
    assert_eq!(core.whitelist().entries[0].result.as_ref(), Some(&recorded));
    assert_eq!(core.store.get(), before_settings);

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn capture_logs_change_reload_emits_status_and_groups() {
    let dir = temp_dir();
    let (core, mock, recorder) = selector_core(&dir);
    core.import_links("vless://u@h:1#a".into()).unwrap();
    install_mock_session(&core, &mock);
    recorder.take();
    mock.clear();
    let generation = core.status().config_generation;
    assert!(!core.app_settings().capture_logs);
    let mut app = core.app_settings();
    app.capture_logs = true;
    core.set_app_settings(app).unwrap();

    assert_eq!(core.status().config_generation, generation + 1);
    assert_eq!(recorder.take(), [Change::Status, Change::Groups]);
    assert!(core.app_settings().capture_logs);

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

fn serve_geo(payloads: Vec<Vec<u8>>) -> Vec<String> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let urls = (0..payloads.len())
        .map(|index| format!("http://{address}/{index}"))
        .collect();
    thread::spawn(move || {
        for payload in payloads {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(&payload).unwrap();
        }
    });
    urls
}

fn geo_asset(name: &str) -> Vec<u8> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/data");
    fs::read(root.join(name)).unwrap()
}

#[test]
fn offline_geo_update_keeps_old_files_when_a_download_is_not_a_database() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let old = b"old GeoIP database";
    fs::write(core.paths.home.join("GeoIP.dat"), old).unwrap();
    let html = "<html>blocked</html>";
    let url = serve_once(format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
        html.len()
    ));
    core.store
        .update(|settings| {
            settings.options.geox_url = GeoxUrl {
                geoip: url.clone(),
                geosite: url.clone(),
                mmdb: url.clone(),
                asn: url,
            };
            Ok(())
        })
        .unwrap();
    let error = core.update_geo().unwrap_err().to_string();
    assert!(error.contains("GeoIP.dat"), "{error}");
    assert_eq!(fs::read(core.paths.home.join("GeoIP.dat")).unwrap(), old);
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn offline_geo_update_replaces_all_databases_after_validation() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let payloads = vec![
        geo_asset("GEOIP.dat"),
        geo_asset("GEOSITE.dat"),
        geo_asset("GEOIP.metadb"),
        geo_asset("ASN.mmdb"),
    ];
    let urls = serve_geo(payloads.clone());
    core.store
        .update(|settings| {
            settings.options.geox_url = GeoxUrl {
                geoip: urls[0].clone(),
                geosite: urls[1].clone(),
                mmdb: urls[2].clone(),
                asn: urls[3].clone(),
            };
            Ok(())
        })
        .unwrap();
    core.update_geo().unwrap();
    assert_eq!(
        fs::read(core.paths.home.join("GeoIP.dat")).unwrap(),
        payloads[0]
    );
    assert_eq!(
        fs::read(core.paths.home.join("GeoSite.dat")).unwrap(),
        payloads[1]
    );
    assert_eq!(
        fs::read(core.paths.home.join("geoip.metadb")).unwrap(),
        payloads[2]
    );
    assert_eq!(
        fs::read(core.paths.home.join("ASN.mmdb")).unwrap(),
        payloads[3]
    );
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn offline_geo_update_rejects_a_database_of_the_wrong_purpose() {
    let dir = temp_dir();
    let core = Core::new(options(&dir)).unwrap();
    let names = ["GeoIP.dat", "GeoSite.dat", "geoip.metadb", "ASN.mmdb"];
    for name in names {
        fs::write(core.paths.home.join(name), format!("old {name}")).unwrap();
    }
    let urls = serve_geo(vec![
        geo_asset("GEOIP.dat"),
        geo_asset("GEOSITE.dat"),
        geo_asset("ASN.mmdb"),
    ]);
    core.store
        .update(|settings| {
            settings.options.geox_url = GeoxUrl {
                geoip: urls[0].clone(),
                geosite: urls[1].clone(),
                mmdb: urls[2].clone(),
                asn: urls[0].clone(),
            };
            Ok(())
        })
        .unwrap();
    let error = core.update_geo().unwrap_err().to_string();
    assert!(error.contains("geoip.metadb"), "{error}");
    for name in names {
        assert_eq!(
            fs::read(core.paths.home.join(name)).unwrap(),
            format!("old {name}").into_bytes(),
            "{name}"
        );
    }
    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}
