#![cfg(unix)]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use po0_core::{Core, CoreOptions, EngineState, Mode, Platform};

struct InteropServer {
    child: Child,
    udp_port: u16,
    fec_port: u16,
    lossy_port: u16,
    no_pq_port: u16,
    tls_port: u16,
    http_port: u16,
}

impl InteropServer {
    fn start() -> Self {
        use std::os::unix::process::CommandExt;

        let module = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mihomo/tsubasa");
        let mut command = Command::new("go");
        command
            .args([
                "run",
                "./cmd/interopserver",
                "-password",
                "interop-live-pass",
            ])
            .current_dir(module)
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        command.process_group(0);
        let mut child = command.spawn().expect("start go run ./cmd/interopserver");
        let stdout = child.stdout.take().unwrap();
        let mut line = String::new();
        BufReader::new(stdout)
            .read_line(&mut line)
            .expect("read interopserver announcement");
        let value: serde_json::Value = serde_json::from_str(&line).expect("announcement JSON");
        let port = |key: &str| value[key].as_u64().expect(key) as u16;
        Self {
            child,
            udp_port: port("udp_port"),
            fec_port: port("fec_port"),
            lossy_port: port("lossy_port"),
            no_pq_port: port("no_pq_port"),
            tls_port: port("tls_port"),
            http_port: port("http_port"),
        }
    }
}

impl Drop for InteropServer {
    fn drop(&mut self) {
        unsafe {
            libc::kill(-(self.child.id() as i32), libc::SIGKILL);
        }
        let _ = self.child.wait();
    }
}

fn unused_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn temp_dir() -> PathBuf {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "po0-core-tsubasa-live-{}-{now}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn decode_chunked_prefix(data: &[u8]) -> Option<Vec<u8>> {
    let mut rest = data;
    let mut body = Vec::new();
    loop {
        let line_end = rest.windows(2).position(|w| w == b"\r\n")?;
        let line = std::str::from_utf8(&rest[..line_end]).ok()?;
        let size = usize::from_str_radix(line.split(';').next()?.trim(), 16).ok()?;
        rest = &rest[line_end + 2..];
        if size == 0 {
            return Some(body);
        }
        if rest.len() < size + 2 {
            return None;
        }
        body.extend_from_slice(&rest[..size]);
        rest = &rest[size + 2..];
    }
}

fn http_proxy_post(proxy_port: u16, host: &str, http_port: u16, payload: &[u8]) -> Vec<u8> {
    let mut stream = TcpStream::connect(("127.0.0.1", proxy_port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let url = format!("http://{host}:{http_port}/echo");
    let mut request = format!(
        "POST {url} HTTP/1.1\r\nHost: {host}:{http_port}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    )
    .into_bytes();
    request.extend_from_slice(payload);
    stream.write_all(&request).unwrap();

    let mut response = Vec::new();
    let mut buf = [0u8; 8192];
    let header_end = loop {
        if let Some(end) = response.windows(4).position(|w| w == b"\r\n\r\n") {
            break end;
        }
        let read = stream.read(&mut buf).expect("read proxy response headers");
        assert!(read > 0, "proxy closed before response headers for {host}");
        response.extend_from_slice(&buf[..read]);
    };
    let headers = String::from_utf8_lossy(&response[..header_end]).into_owned();
    let status = headers.lines().next().unwrap_or_default();
    assert!(
        status.starts_with("HTTP/1.1 200") || status.starts_with("HTTP/1.0 200"),
        "unexpected proxy status for {host}: {status}"
    );
    let lower = headers.to_ascii_lowercase();
    let chunked = lower
        .split("\r\n")
        .any(|line| line.starts_with("transfer-encoding:") && line.contains("chunked"));
    let content_length = lower.split("\r\n").find_map(|line| {
        line.strip_prefix("content-length:")
            .and_then(|value| value.trim().parse::<usize>().ok())
    });
    let body_start = header_end + 4;
    if chunked {
        loop {
            if let Some(body) = decode_chunked_prefix(&response[body_start..]) {
                return body;
            }
            let read = stream.read(&mut buf).expect("read chunked proxy body");
            assert!(read > 0, "proxy closed mid chunked body for {host}");
            response.extend_from_slice(&buf[..read]);
        }
    }
    if let Some(length) = content_length {
        while response.len() < body_start + length {
            let read = stream.read(&mut buf).expect("read proxy body");
            assert!(read > 0, "proxy closed mid body for {host}");
            response.extend_from_slice(&buf[..read]);
        }
        return response[body_start..body_start + length].to_vec();
    }
    loop {
        let read = stream.read(&mut buf).expect("read proxy body to EOF");
        if read == 0 {
            return response[body_start..].to_vec();
        }
        response.extend_from_slice(&buf[..read]);
    }
}

/// Runs the real mihomo engine against the local Go interop server:
/// MIHOMO_BIN=/path/to/mihomo cargo test -p po0-core --test tsubasa_live_interop -- --ignored
#[test]
#[ignore = "needs MIHOMO_BIN and Go"]
fn tsubasa_engine_live_interop_udp_fec_lossy_tcp() {
    if std::env::var_os("MIHOMO_BIN").is_none() {
        panic!("MIHOMO_BIN is not set; the live interop test needs a real mihomo binary");
    }
    let server = InteropServer::start();
    let links = [
        format!(
            "tsubasa://interop-live-pass@127.0.0.1:{}?streams-tcp=1#interop-udp",
            server.udp_port
        ),
        format!(
            "tsubasa://interop-live-pass@127.0.0.1:{}?streams-tcp=1&fec=1&fec-harq=1#interop-fec",
            server.fec_port
        ),
        format!(
            "tsubasa://interop-live-pass@127.0.0.1:{}?streams-tcp=1#interop-lossy",
            server.lossy_port
        ),
        format!(
            "tsubasa://interop-live-pass@127.0.0.1:{}?streams-tcp=1#interop-no-pq",
            server.no_pq_port
        ),
        format!(
            "tsubasa://interop-live-pass@127.0.0.1:{}?transport=tcp&sni=interop.test&insecure=1#interop-tcp",
            server.tls_port
        ),
    ];

    let dir = temp_dir();
    let core = Core::new(CoreOptions {
        data_dir: dir.join("core"),
        platform: Platform::MacOs,
        mihomo_path: std::env::var_os("MIHOMO_BIN").map(PathBuf::from),
        legacy_prefs: None,
        legacy_database: None,
        app_version: "test".into(),
    })
    .unwrap();
    let mut app_settings = core.app_settings();
    app_settings.capture_logs = true;
    core.set_app_settings(app_settings).unwrap();
    let mut options = core.engine_options();
    options.mixed_port = unused_port();
    options.test_url = format!("http://127.0.0.1:{}/", server.http_port);
    core.set_engine_options(options).unwrap();
    core.import_links(links.join("\n")).unwrap();
    core.start(None).unwrap();
    assert_eq!(core.status().engine, EngineState::Running);

    let group = core
        .groups()
        .unwrap()
        .into_iter()
        .find(|group| group.name == "PROXY")
        .expect("PROXY group");
    let names: Vec<&str> = group.nodes.iter().map(|node| node.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "interop-udp",
            "interop-fec",
            "interop-lossy",
            "interop-no-pq",
            "interop-tcp"
        ]
    );
    for &name in &names {
        if name == "interop-tcp" {
            let mut options = core.engine_options();
            options.test_url = format!("http://10.9.0.1:{}/", server.http_port);
            core.set_engine_options(options).unwrap();
        }
        let delay = core.test_node_delay(name.into()).unwrap();
        if delay == 0 {
            let logs: Vec<String> = core.logs().iter().map(|l| l.message.clone()).collect();
            eprintln!("logs for {name}: {logs:?}");
        }
        assert!(delay > 0, "{name} did not answer over the real engine");
    }

    core.set_mode(Mode::Global).unwrap();
    let proxy_port = core.mixed_proxy_port();
    let payloads: Vec<Vec<u8>> = vec![
        Vec::new(),
        vec![0x00],
        b"tsubasa interop echo".to_vec(),
        (0..=255u8).cycle().take(4096).collect(),
        (0..=255u8).cycle().take(16384).collect(),
    ];
    for &name in &names {
        core.select_node("PROXY".into(), name.into()).unwrap();
        assert_eq!(
            core.status().current_node.as_deref(),
            Some(name),
            "{name} is not the active node"
        );
        let host = if name == "interop-tcp" {
            "10.9.0.1"
        } else {
            "127.0.0.1"
        };
        for (index, payload) in payloads.iter().enumerate() {
            let echoed = http_proxy_post(proxy_port, host, server.http_port, payload);
            assert_eq!(
                echoed,
                *payload,
                "{name} echoed payload {index} ({} bytes)",
                payload.len()
            );
        }
    }

    core.shutdown();
    fs::remove_dir_all(dir).unwrap();
}
