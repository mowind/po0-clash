use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use ureq::config::IpFamily;
use ureq::{Agent, Proxy};

use super::route::{self, Hop};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REDIRECTS: u32 = 5;
const BODY_LIMIT: u64 = 1 << 20;
const USER_AGENT: &str = "po0-clash";
const CONTENT_TYPE: &str = "application/json; charset=utf-8";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

impl Method {
    #[cfg(test)]
    pub fn parse(method: &str) -> Result<Self, SendError> {
        match method {
            "GET" => Ok(Self::Get),
            "POST" => Ok(Self::Post),
            _ => Err(SendError::Invalid("unsupported method")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendError {
    Invalid(&'static str),
    Timeout,
    Cancelled,
    Failed(String),
}

impl SendError {
    /// Whitelist URLs carry credentials, so no message may repeat one.
    fn from_ureq(error: ureq::Error, url: &str) -> Self {
        match error {
            ureq::Error::Timeout(_) => Self::Timeout,
            ureq::Error::BadUri(_) | ureq::Error::Http(_) => Self::Invalid("invalid url"),
            other => Self::Failed(other.to_string().replace(url, "<url>")),
        }
    }
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(reason) => f.write_str(reason),
            Self::Timeout => f.write_str("timed out"),
            Self::Cancelled => f.write_str("cancelled"),
            Self::Failed(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for SendError {}

/// Keeps the DIRECT agent and the agent of the latest proxy. A failure drops
/// both: the socket it used may belong to a network that is already gone.
#[derive(Default)]
pub struct Transport {
    pool: Mutex<Pool>,
}

#[derive(Default)]
struct Pool {
    generation: u64,
    epoch: u64,
    direct: Option<Arc<Agent>>,
    proxy: Option<(String, Arc<Agent>)>,
    live: Vec<Weak<Agent>>,
}

impl Transport {
    pub fn send(
        &self,
        method: Method,
        url: &str,
        route: &str,
        timeout: Duration,
        epoch: u64,
    ) -> Result<Response, SendError> {
        let hops = route::parse(route).map_err(|_| SendError::Invalid("invalid route"))?;
        let (generation, agents) = self.agents(&hops, epoch)?;
        let deadline = Instant::now() + timeout;
        let mut failure = SendError::Timeout;
        for agent in &agents {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                failure = SendError::Timeout;
                break;
            }
            match execute(agent, method, url, remaining) {
                Ok(response) => return Ok(response),
                Err(error) => failure = error,
            }
            if self.lock().epoch != epoch {
                return Err(SendError::Cancelled);
            }
        }
        let mut pool = self.lock();
        if pool.epoch != epoch {
            return Err(SendError::Cancelled);
        }
        if pool.generation == generation {
            pool.clear();
        }
        Err(failure)
    }

    pub fn reset(&self) {
        self.lock().clear();
    }

    pub fn cancel(&self, epoch: u64) {
        let agents: Vec<Arc<Agent>> = {
            let mut pool = self.lock();
            pool.generation += 1;
            pool.epoch = epoch;
            pool.direct = None;
            pool.proxy = None;
            pool.live
                .drain(..)
                .filter_map(|agent| agent.upgrade())
                .collect()
        };
        for agent in agents {
            agent.as_ref().clone().shutdown();
        }
    }

    fn agents(&self, hops: &[Hop], epoch: u64) -> Result<(u64, Vec<Arc<Agent>>), SendError> {
        let mut pool = self.lock();
        if pool.epoch != epoch {
            return Err(SendError::Cancelled);
        }
        let mut agents = Vec::with_capacity(hops.len());
        for hop in hops {
            let agent = match hop {
                Hop::Direct => pool.direct_agent(),
                Hop::Proxy(uri) => pool.proxy_agent(uri)?,
            };
            agents.push(agent);
        }
        Ok((pool.generation, agents))
    }

    fn lock(&self) -> MutexGuard<'_, Pool> {
        self.pool.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Pool {
    fn direct_agent(&mut self) -> Arc<Agent> {
        if let Some(agent) = &self.direct {
            return agent.clone();
        }
        let agent = self.register(new_agent(None));
        self.direct = Some(agent.clone());
        agent
    }

    fn proxy_agent(&mut self, uri: &str) -> Result<Arc<Agent>, SendError> {
        if let Some((current, agent)) = &self.proxy
            && current == uri
        {
            return Ok(agent.clone());
        }
        let proxy = Proxy::new(uri).map_err(|_| SendError::Invalid("invalid route"))?;
        let agent = self.register(new_agent(Some(proxy)));
        self.proxy = Some((uri.to_owned(), agent.clone()));
        Ok(agent)
    }

    fn register(&mut self, agent: Agent) -> Arc<Agent> {
        let agent = Arc::new(agent);
        self.live.push(Arc::downgrade(&agent));
        agent
    }

    fn clear(&mut self) {
        self.generation += 1;
        self.direct = None;
        self.proxy = None;
        self.live.retain(|agent| agent.strong_count() > 0);
    }
}

/// Both services whitelist the caller's IPv4 /24, so a request must never leave over IPv6.
fn new_agent(proxy: Option<Proxy>) -> Agent {
    Agent::new_with_config(
        Agent::config_builder()
            .ip_family(IpFamily::Ipv4Only)
            .proxy(proxy)
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .max_idle_age(IDLE_TIMEOUT)
            .max_redirects(MAX_REDIRECTS)
            .http_status_as_error(false)
            .user_agent(USER_AGENT)
            .build(),
    )
}

fn execute(
    agent: &Agent,
    method: Method,
    url: &str,
    timeout: Duration,
) -> Result<Response, SendError> {
    let failed = |error: ureq::Error| SendError::from_ureq(error, url);
    let sent = match method {
        Method::Get => agent
            .get(url)
            .header("content-type", CONTENT_TYPE)
            .config()
            .timeout_global(Some(timeout))
            .build()
            .call(),
        Method::Post => agent
            .post(url)
            .header("content-type", CONTENT_TYPE)
            .config()
            .timeout_global(Some(timeout))
            .build()
            .send_empty(),
    };
    let mut response = sent.map_err(failed)?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(BODY_LIMIT)
        .read_to_string()
        .map_err(failed)?;
    Ok(Response { status, body })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write, copy};
    use std::net::{Shutdown, TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
    use std::sync::{Arc, mpsc};
    use std::thread;

    const SECOND: Duration = Duration::from_secs(1);

    struct Server {
        port: u16,
        heads: mpsc::Receiver<String>,
        connections: Arc<AtomicUsize>,
        closed: Arc<AtomicUsize>,
        stop: Arc<AtomicBool>,
        accept: Option<thread::JoinHandle<()>>,
        handlers: Arc<Mutex<Vec<thread::JoinHandle<()>>>>,
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.stop.store(true, SeqCst);
            if let Some(accept) = self.accept.take() {
                let _ = accept.join();
            }
            let handlers: Vec<_> = self.handlers.lock().unwrap().drain(..).collect();
            for handler in handlers {
                let _ = handler.join();
            }
        }
    }

    impl Server {
        fn url(&self, path: &str) -> String {
            format!("http://127.0.0.1:{}{path}", self.port)
        }

        fn head(&self) -> String {
            self.heads
                .recv_timeout(SECOND * 5)
                .expect("a request arrived")
        }

        fn connections(&self) -> usize {
            self.connections.load(SeqCst)
        }

        fn closed(&self) -> usize {
            self.closed.load(SeqCst)
        }
    }

    fn serve<F>(handle: F) -> Server
    where
        F: Fn(BufReader<TcpStream>, TcpStream, mpsc::Sender<String>, Arc<AtomicBool>)
            + Send
            + Sync
            + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let (sender, heads) = mpsc::channel();
        let connections = Arc::new(AtomicUsize::new(0));
        let accepted = connections.clone();
        let closed = Arc::new(AtomicUsize::new(0));
        let finished = closed.clone();
        let handle = Arc::new(handle);
        let stop = Arc::new(AtomicBool::new(false));
        let accept_stop = stop.clone();
        let handlers = Arc::new(Mutex::new(Vec::new()));
        let accept_handlers = handlers.clone();
        let accept = thread::spawn(move || {
            while !accept_stop.load(SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        // BSD/macOS accepted sockets inherit the listener's non-blocking flag.
                        stream.set_nonblocking(false).unwrap();
                        accepted.fetch_add(1, SeqCst);
                        let (handle, sender, finished) =
                            (handle.clone(), sender.clone(), finished.clone());
                        let handler_stop = accept_stop.clone();
                        accept_handlers.lock().unwrap().push(thread::spawn(move || {
                            let reader = BufReader::new(stream.try_clone().unwrap());
                            handle(reader, stream, sender, handler_stop);
                            finished.fetch_add(1, SeqCst);
                        }));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(1));
                    }
                    Err(_) => break,
                }
            }
        });
        Server {
            port,
            heads,
            connections,
            closed,
            stop,
            accept: Some(accept),
            handlers,
        }
    }

    fn read_head(reader: &mut BufReader<TcpStream>, stop: &AtomicBool) -> Option<String> {
        let mut head = String::new();
        loop {
            match reader.read_line(&mut head) {
                Ok(0) => return None,
                Ok(_) => {
                    if head.ends_with("\r\n\r\n") {
                        return Some(head);
                    }
                }
                Err(error)
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        || error.kind() == std::io::ErrorKind::TimedOut =>
                {
                    if stop.load(SeqCst) {
                        return None;
                    }
                }
                Err(_) => return None,
            }
        }
    }

    #[test]
    fn a_head_split_across_a_read_timeout_is_kept_whole() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let mut writer = TcpStream::connect(address).unwrap();
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_millis(50)))
            .unwrap();
        let mut reader = BufReader::new(stream);
        let writing = thread::spawn(move || {
            writer
                .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n")
                .unwrap();
            thread::sleep(Duration::from_millis(100));
            writer.write_all(b"\r\n").unwrap();
        });
        let head = read_head(&mut reader, &AtomicBool::new(false)).expect("a complete head");
        assert!(head.ends_with("\r\n\r\n"), "{head:?}");
        writing.join().unwrap();
    }

    fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
        head.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }

    /// Answers every request on a connection, which stays open for the next one.
    fn origin(status: u16, body: &'static str) -> Server {
        serve(move |mut reader, mut stream, heads, stop| {
            stream
                .set_read_timeout(Some(Duration::from_millis(50)))
                .ok();
            while let Some(head) = read_head(&mut reader, &stop) {
                heads.send(head).ok();
                let reply = format!(
                    "HTTP/1.1 {status} X\r\ncontent-length: {}\r\n\r\n{body}",
                    body.len()
                );
                if stream.write_all(reply.as_bytes()).is_err() {
                    return;
                }
            }
        })
    }

    fn connect_proxy() -> Server {
        serve(|mut reader, mut stream, heads, stop| {
            stream
                .set_read_timeout(Some(Duration::from_millis(50)))
                .ok();
            let Some(head) = read_head(&mut reader, &stop) else {
                return;
            };
            stream.set_read_timeout(None).ok();
            heads.send(head.clone()).ok();
            if header(&head, "proxy-authorization") != Some("Basic dXNlcjpwYXNz") {
                stream
                    .write_all(
                        b"HTTP/1.1 407 Proxy Authentication Required\r\ncontent-length: 0\r\n\r\n",
                    )
                    .ok();
                return;
            }
            let target = head.split_whitespace().nth(1).unwrap_or_default();
            let Ok(upstream) = TcpStream::connect(target) else {
                return;
            };
            stream
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .ok();
            let mut upstream_writer = upstream.try_clone().unwrap();
            thread::spawn(move || {
                copy(&mut reader, &mut upstream_writer).ok();
                upstream_writer.shutdown(Shutdown::Write).ok();
            });
            let mut upstream = upstream;
            copy(&mut upstream, &mut stream).ok();
            stream.shutdown(Shutdown::Write).ok();
        })
    }

    fn stalled() -> Server {
        serve(|mut reader, stream, heads, stop| {
            stream
                .set_read_timeout(Some(Duration::from_millis(50)))
                .ok();
            if let Some(head) = read_head(&mut reader, &stop) {
                heads.send(head).ok();
            }
            let deadline = Instant::now() + SECOND * 10;
            while !stop.load(SeqCst) && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(20));
            }
        })
    }

    fn hang_after(prefix: &'static [u8]) -> Server {
        serve(move |mut reader, mut stream, heads, stop| {
            stream
                .set_read_timeout(Some(Duration::from_millis(50)))
                .ok();
            let Some(head) = read_head(&mut reader, &stop) else {
                return;
            };
            heads.send(head).ok();
            if !prefix.is_empty() && stream.write_all(prefix).is_err() {
                return;
            }
            heads.send("ready".into()).ok();
            stream
                .set_read_timeout(Some(Duration::from_millis(50)))
                .ok();
            let mut byte = [0u8; 1];
            loop {
                match stream.read(&mut byte) {
                    Ok(0) => break,
                    Ok(_) => continue,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            || error.kind() == std::io::ErrorKind::TimedOut =>
                    {
                        if stop.load(SeqCst) {
                            break;
                        }
                        continue;
                    }
                    Err(_) => break,
                }
            }
            heads.send("closed".into()).ok();
        })
    }

    fn tls_hang() -> Server {
        serve(|mut reader, mut stream, heads, stop| {
            stream
                .set_read_timeout(Some(Duration::from_millis(50)))
                .ok();
            let mut first = [0u8; 64];
            let count = loop {
                match reader.read(&mut first) {
                    Ok(count) => break count,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            || error.kind() == std::io::ErrorKind::TimedOut =>
                    {
                        if stop.load(SeqCst) {
                            return;
                        }
                        continue;
                    }
                    Err(_) => return,
                }
            };
            if count == 0 {
                return;
            }
            heads.send(format!("hello:{count}")).ok();
            let mut byte = [0u8; 1];
            loop {
                match stream.read(&mut byte) {
                    Ok(0) => break,
                    Ok(_) => continue,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            || error.kind() == std::io::ErrorKind::TimedOut =>
                    {
                        if stop.load(SeqCst) {
                            break;
                        }
                        continue;
                    }
                    Err(_) => break,
                }
            }
            heads.send("closed".into()).ok();
        })
    }

    fn closed_port() -> u16 {
        TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    fn get(transport: &Transport, url: &str, route: &str) -> Result<Response, SendError> {
        transport.send(Method::Get, url, route, SECOND * 5, 0)
    }

    #[test]
    fn direct_requests_return_any_status_with_its_body() {
        let server = origin(503, "busy");
        let response = get(&Transport::default(), &server.url("/api"), "DIRECT");
        assert_eq!(
            response,
            Ok(Response {
                status: 503,
                body: "busy".into()
            })
        );
        let head = server.head();
        assert!(head.starts_with("GET /api HTTP/1.1\r\n"), "{head}");
        assert_eq!(header(&head, "content-type"), Some(CONTENT_TYPE));
        assert_eq!(header(&head, "user-agent"), Some(USER_AGENT));
    }

    #[test]
    fn posts_carry_an_empty_body() {
        let server = origin(200, "{}");
        let transport = Transport::default();
        transport
            .send(Method::Post, &server.url("/add"), "DIRECT", SECOND * 5, 0)
            .unwrap();
        let head = server.head();
        assert!(head.starts_with("POST /add HTTP/1.1\r\n"), "{head}");
        assert_eq!(header(&head, "content-length"), Some("0"));
    }

    #[test]
    fn proxies_tunnel_with_the_session_login() {
        let server = origin(200, "ok");
        let proxy = connect_proxy();
        let route = format!("PROXY user:pass@127.0.0.1:{}", proxy.port);
        let response = get(&Transport::default(), &server.url("/"), &route).unwrap();
        assert_eq!(response.body, "ok");
        let head = proxy.head();
        let expected = format!("CONNECT 127.0.0.1:{} HTTP/1.1\r\n", server.port);
        assert!(head.starts_with(&expected), "{head}");
    }

    #[test]
    fn a_wrong_login_never_reaches_the_target() {
        let server = origin(200, "ok");
        let proxy = connect_proxy();
        let route = format!("PROXY user:nope@127.0.0.1:{}", proxy.port);
        assert!(get(&Transport::default(), &server.url("/"), &route).is_err());
        assert_eq!(server.connections(), 0);
    }

    #[test]
    fn only_a_listed_direct_hop_replaces_a_dead_proxy() {
        let server = origin(200, "ok");
        let dead = format!("PROXY user:pass@127.0.0.1:{}", closed_port());
        let transport = Transport::default();
        assert!(get(&transport, &server.url("/"), &dead).is_err());
        assert_eq!(server.connections(), 0);
        let response = get(&transport, &server.url("/"), &format!("{dead}; DIRECT")).unwrap();
        assert_eq!(response.body, "ok");
    }

    #[test]
    fn a_silent_server_runs_out_the_deadline() {
        let server = stalled();
        let started = Instant::now();
        let result = Transport::default().send(
            Method::Get,
            &server.url("/"),
            "DIRECT",
            Duration::from_millis(300),
            0,
        );
        assert_eq!(result, Err(SendError::Timeout));
        assert!(started.elapsed() < SECOND * 3);
    }

    #[test]
    fn requests_never_leave_over_ipv6() {
        let Ok(listener) = TcpListener::bind("[::1]:0") else {
            return;
        };
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://[::1]:{}/", listener.local_addr().unwrap().port());
        assert!(get(&Transport::default(), &url, "DIRECT").is_err());
        assert!(listener.accept().is_err());
    }

    #[test]
    fn connections_are_pooled_until_a_reset_or_a_failure() {
        let server = origin(200, "ok");
        let transport = Transport::default();
        get(&transport, &server.url("/"), "DIRECT").unwrap();
        get(&transport, &server.url("/"), "DIRECT").unwrap();
        assert_eq!(server.connections(), 1);

        transport.reset();
        get(&transport, &server.url("/"), "DIRECT").unwrap();
        assert_eq!(server.connections(), 2);

        let dead = format!("http://127.0.0.1:{}/", closed_port());
        assert!(get(&transport, &dead, "DIRECT").is_err());
        get(&transport, &server.url("/"), "DIRECT").unwrap();
        assert_eq!(server.connections(), 3);
    }

    #[test]
    fn refuses_what_it_cannot_send_without_echoing_the_url() {
        let transport = Transport::default();
        assert_eq!(
            Method::parse("PUT"),
            Err(SendError::Invalid("unsupported method"))
        );
        assert_eq!(
            get(&transport, "http://127.0.0.1/", "SOCKS 127.0.0.1:1"),
            Err(SendError::Invalid("invalid route"))
        );
        let error = get(&transport, "http://exa mple/pgnfw_secret", "DIRECT").unwrap_err();
        assert!(!error.to_string().contains("pgnfw_secret"), "{error}");
    }

    #[test]
    #[ignore = "reaches the real po0 API"]
    fn the_po0_certificate_verifies() {
        let response = new_agent(None)
            .get("https://124.221.69.228/")
            .config()
            .max_redirects(0)
            .build()
            .call();
        assert!(response.is_ok(), "{response:?}");
    }

    #[test]
    fn cancelling_interrupts_a_request_awaiting_headers() {
        let server = hang_after(b"");
        let transport = Arc::new(Transport::default());
        let url = server.url("/");
        let sender = transport.clone();
        let worker =
            thread::spawn(move || sender.send(Method::Get, &url, "DIRECT", SECOND * 10, 0));
        assert!(server.head().starts_with("GET /"));
        assert_eq!(server.head(), "ready");
        let started = Instant::now();
        transport.cancel(1);
        assert_eq!(worker.join().unwrap(), Err(SendError::Cancelled));
        assert!(
            started.elapsed() < SECOND,
            "cancel took {:?}",
            started.elapsed()
        );
        assert_eq!(server.head(), "closed");
    }

    #[test]
    fn cancelling_interrupts_a_hanging_response_body() {
        let server = hang_after(b"HTTP/1.1 200 OK\r\ncontent-length: 10\r\n\r\nhello");
        let transport = Arc::new(Transport::default());
        let url = server.url("/");
        let sender = transport.clone();
        let worker =
            thread::spawn(move || sender.send(Method::Get, &url, "DIRECT", SECOND * 10, 0));
        assert!(server.head().starts_with("GET /"));
        assert_eq!(server.head(), "ready");
        thread::sleep(Duration::from_millis(20));
        let started = Instant::now();
        transport.cancel(1);
        assert_eq!(worker.join().unwrap(), Err(SendError::Cancelled));
        assert!(
            started.elapsed() < SECOND,
            "cancel took {:?}",
            started.elapsed()
        );
        assert_eq!(server.head(), "closed");
    }

    #[test]
    fn cancelling_interrupts_a_hanging_proxy_negotiation() {
        let proxy = stalled();
        let transport = Arc::new(Transport::default());
        let route = format!("PROXY user:pass@127.0.0.1:{}", proxy.port);
        let url = format!("http://127.0.0.1:{}/", closed_port());
        let sender = transport.clone();
        let worker = thread::spawn(move || sender.send(Method::Get, &url, &route, SECOND * 10, 0));
        assert!(proxy.head().starts_with("CONNECT "));
        let started = Instant::now();
        transport.cancel(1);
        assert_eq!(worker.join().unwrap(), Err(SendError::Cancelled));
        assert!(
            started.elapsed() < SECOND,
            "cancel took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn cancelling_interrupts_a_tls_handshake() {
        let server = tls_hang();
        let transport = Arc::new(Transport::default());
        let url = format!("https://127.0.0.1:{}/", server.port);
        let sender = transport.clone();
        let worker =
            thread::spawn(move || sender.send(Method::Get, &url, "DIRECT", SECOND * 10, 0));
        assert!(server.head().starts_with("hello:"));
        let started = Instant::now();
        transport.cancel(1);
        assert_eq!(worker.join().unwrap(), Err(SendError::Cancelled));
        assert!(
            started.elapsed() < SECOND,
            "cancel took {:?}",
            started.elapsed()
        );
        assert_eq!(server.head(), "closed");
    }

    #[test]
    fn cancelling_closes_idle_connections_and_retires_the_epoch() {
        let server = origin(200, "ok");
        let transport = Transport::default();
        get(&transport, &server.url("/"), "DIRECT").unwrap();
        assert_eq!(server.connections(), 1);
        transport.cancel(1);
        let deadline = Instant::now() + SECOND;
        while server.closed() == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(server.closed(), 1);
        let stale = transport.send(Method::Get, &server.url("/"), "DIRECT", SECOND * 5, 0);
        assert_eq!(stale, Err(SendError::Cancelled));
        assert_eq!(server.connections(), 1);
        let fresh = transport
            .send(Method::Get, &server.url("/"), "DIRECT", SECOND * 5, 1)
            .unwrap();
        assert_eq!(fresh.body, "ok");
        assert_eq!(server.connections(), 2);
    }

    #[test]
    fn cancelling_interrupts_a_request_even_after_a_reset() {
        let server = hang_after(b"");
        let transport = Arc::new(Transport::default());
        let url = server.url("/");
        let sender = transport.clone();
        let worker =
            thread::spawn(move || sender.send(Method::Get, &url, "DIRECT", SECOND * 10, 0));
        assert!(server.head().starts_with("GET /"));
        assert_eq!(server.head(), "ready");
        transport.reset();
        let started = Instant::now();
        transport.cancel(1);
        assert_eq!(worker.join().unwrap(), Err(SendError::Cancelled));
        assert!(
            started.elapsed() < SECOND,
            "cancel took {:?}",
            started.elapsed()
        );
        assert_eq!(server.head(), "closed");
    }

    #[test]
    #[ignore = "fills the accept queue and waits out the connect timeout"]
    fn connect_stage_cancel_waits_for_the_connect_timeout() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let mut fillers = Vec::new();
        let mut blocked = false;
        for _ in 0..512 {
            match TcpStream::connect_timeout(&addr, Duration::from_millis(50)) {
                Ok(stream) => fillers.push(stream),
                Err(_) => {
                    blocked = true;
                    break;
                }
            }
        }
        assert!(blocked, "could not fill the accept queue");
        let transport = Arc::new(Transport::default());
        let url = format!("http://127.0.0.1:{}/", addr.port());
        let sender = transport.clone();
        let worker =
            thread::spawn(move || sender.send(Method::Get, &url, "DIRECT", SECOND * 20, 0));
        thread::sleep(Duration::from_millis(100));
        let started = Instant::now();
        transport.cancel(1);
        let result = worker.join().unwrap();
        eprintln!(
            "connect-stage cancel wait ({} fillers): {:?} result={result:?}",
            fillers.len(),
            started.elapsed()
        );
        assert_eq!(result, Err(SendError::Cancelled));
        drop(fillers);
        drop(listener);
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "reads process-wide thread count; run alone with --test-threads=1"]
    fn dropping_server_leaves_no_threads() {
        fn threads() -> usize {
            std::fs::read_to_string("/proc/self/status")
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
            let server = origin(200, "ok");
            let transport = Transport::default();
            get(&transport, &server.url("/"), "DIRECT").unwrap();
            drop(server);
            drop(transport);
        }
        let after = threads();
        eprintln!("server threads: before={before} after={after}");
        assert_eq!(after, before);
    }
}
