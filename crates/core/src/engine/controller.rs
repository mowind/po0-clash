use std::borrow::Cow;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[cfg(windows)]
mod pipe;

use serde_json::Value;

use crate::error::{CoreError, Result};

const TIMEOUT: Duration = Duration::from_secs(15);
const STREAM_READ: usize = 64 * 1024;
// Bounds the pending buffer when a peer streams without a newline.
const STREAM_LINE_LIMIT: usize = 1024 * 1024;
const HEAD_LIMIT: usize = 64 * 1024;
const LINE_LIMIT: usize = 8 * 1024;
const REQUEST_BODY_LIMIT: usize = 16 * 1024 * 1024;
const RESPONSE_BODY_LIMIT: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy)]
enum Timeout {
    Deadline(Instant),
    Idle(Duration),
}

impl Timeout {
    fn remaining(self) -> io::Result<Duration> {
        match self {
            Self::Deadline(deadline) => deadline
                .checked_duration_since(Instant::now())
                .filter(|remaining| !remaining.is_zero())
                .ok_or_else(timed_out),
            Self::Idle(timeout) => Ok(timeout),
        }
    }
}

fn timed_out() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "controller request timed out")
}

#[cfg(unix)]
struct UnixConnection {
    stream: std::os::unix::net::UnixStream,
    timeout: Timeout,
}

#[cfg(unix)]
impl Read for UnixConnection {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let remaining = self.timeout.remaining()?;
        // macOS answers EINVAL once the peer has closed; buffered data can still be read and the read cannot block.
        match self.stream.set_read_timeout(Some(remaining)) {
            Err(error) if error.raw_os_error() != Some(libc::EINVAL) => return Err(error),
            _ => {}
        }
        self.stream.read(buffer)
    }
}

#[cfg(unix)]
impl Write for UnixConnection {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.stream
            .set_write_timeout(Some(self.timeout.remaining()?))?;
        self.stream.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    Unix(PathBuf),
    Pipe(String),
}

impl Endpoint {
    pub fn config_entry(&self) -> (&'static str, String) {
        match self {
            Self::Unix(path) => (
                "external-controller-unix",
                path.to_string_lossy().into_owned(),
            ),
            Self::Pipe(name) => ("external-controller-pipe", name.clone()),
        }
    }

    pub fn describe(&self) -> String {
        self.config_entry().1
    }

    #[cfg_attr(target_os = "android", allow(dead_code))]
    pub fn parse(text: &str) -> Self {
        if text.starts_with(r"\\.\pipe\") {
            Self::Pipe(text.to_owned())
        } else {
            Self::Unix(PathBuf::from(text))
        }
    }
}

trait Conn: Read + Write + Send {}
impl<T: Read + Write + Send> Conn for T {}

/// A minimal HTTP/1.1 client for mihomo's external-controller over a Unix socket or named pipe.
#[derive(Clone)]
pub struct Controller {
    pub endpoint: Endpoint,
    secret: String,
}

impl std::fmt::Debug for Controller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Controller")
            .field("endpoint", &self.endpoint)
            .field("secret", &"<redacted>")
            .finish()
    }
}

impl Controller {
    pub fn new(endpoint: Endpoint, secret: String) -> Self {
        Self { endpoint, secret }
    }

    pub fn secret(&self) -> &str {
        &self.secret
    }

    fn connect(&self, timeout: Timeout) -> io::Result<Box<dyn Conn>> {
        match &self.endpoint {
            #[cfg(unix)]
            Endpoint::Unix(path) => {
                let stream = std::os::unix::net::UnixStream::connect(path)?;
                Ok(Box::new(UnixConnection { stream, timeout }))
            }
            #[cfg(windows)]
            Endpoint::Pipe(name) => Ok(Box::new(pipe::Pipe::connect(name, timeout)?)),
            #[allow(unreachable_patterns)]
            _ => {
                let _ = timeout;
                Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "controller endpoint",
                ))
            }
        }
    }

    fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        timeout: Timeout,
    ) -> io::Result<BufReader<Box<dyn Conn>>> {
        let body = body.map(Value::to_string).unwrap_or_default();
        if body.len() > REQUEST_BODY_LIMIT {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "controller request body too large",
            ));
        }
        if path.bytes().any(|byte| byte == b'\r' || byte == b'\n')
            || self
                .secret
                .bytes()
                .any(|byte| byte == b'\r' || byte == b'\n')
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "controller request contains a newline",
            ));
        }
        let mut conn = self.connect(timeout)?;
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: mihomo\r\nAuthorization: Bearer {}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            self.secret,
            body.len()
        );
        conn.write_all(head.as_bytes())?;
        conn.write_all(body.as_bytes())?;
        conn.flush()?;
        Ok(BufReader::new(conn))
    }

    pub(super) fn request_within(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> io::Result<(u16, String)> {
        let (status, bytes) = self.request_bytes_within(method, path, body, timeout)?;
        Ok((status, String::from_utf8_lossy(&bytes).into_owned()))
    }

    fn request_bytes_within(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> io::Result<(u16, Vec<u8>)> {
        let deadline = Timeout::Deadline(Instant::now() + timeout);
        let mut reader = self.send(method, path, body, deadline)?;
        let (status, chunked, length) = read_head(&mut reader)?;
        let mut bytes = Vec::new();
        if chunked {
            while let Some(chunk) = read_chunk(&mut reader, RESPONSE_BODY_LIMIT - bytes.len())? {
                if bytes.len() + chunk.len() > RESPONSE_BODY_LIMIT {
                    return Err(response_too_large());
                }
                bytes.extend_from_slice(&chunk);
            }
        } else if let Some(length) = length {
            if length > RESPONSE_BODY_LIMIT {
                return Err(response_too_large());
            }
            bytes.resize(length, 0);
            reader.read_exact(&mut bytes)?;
        } else {
            reader
                .by_ref()
                .take(RESPONSE_BODY_LIMIT as u64 + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() > RESPONSE_BODY_LIMIT {
                return Err(response_too_large());
            }
        }
        Ok((status, bytes))
    }

    pub fn json(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value> {
        self.json_within(method, path, body, TIMEOUT)
    }

    pub(super) fn bytes(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Vec<u8>> {
        self.bytes_within(method, path, body, TIMEOUT)
    }

    /// For calls that make mihomo download something, which can take far longer than a lookup.
    pub fn json_within(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<Value> {
        Ok(parse_json_bytes(
            &self.bytes_within(method, path, body, timeout)?,
        ))
    }

    fn bytes_within(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<Vec<u8>> {
        let (status, bytes) = self
            .request_bytes_within(method, path, body, timeout)
            .map_err(|error| CoreError::Engine(format!("controller: {error}")))?;
        if !(200..300).contains(&status) {
            let value = parse_json_bytes(&bytes);
            let message = value
                .get("message")
                .and_then(Value::as_str)
                .map_or_else(|| format!("HTTP {status}"), str::to_owned);
            return Err(CoreError::Engine(message));
        }
        Ok(bytes)
    }

    /// Reads a streaming endpoint such as `/traffic` line by line until `stop` or an error.
    pub fn stream(
        &self,
        path: &str,
        stop: &AtomicBool,
        mut on_line: impl FnMut(&str),
    ) -> io::Result<()> {
        let mut reader = self.send("GET", path, None, Timeout::Idle(Duration::from_secs(5)))?;
        let (status, chunked, _) = read_head(&mut reader)?;
        if status != 200 {
            return Err(io::Error::other(format!("HTTP {status}")));
        }
        let mut pending = Vec::new();
        let mut piece = vec![0; STREAM_READ];
        let mut header = Vec::new();
        while !stop.load(Ordering::SeqCst) {
            if chunked {
                read_header_line(&mut reader, &mut header)?;
                let size = std::str::from_utf8(&header)
                    .ok()
                    .and_then(|line| {
                        usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16).ok()
                    })
                    .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad chunk size"))?;
                if size == 0 {
                    let _ = read_header_line(&mut reader, &mut header);
                    return Ok(());
                }
                let mut remaining = size;
                while remaining > 0 {
                    if stop.load(Ordering::SeqCst) {
                        return Ok(());
                    }
                    let take = remaining.min(piece.len());
                    reader.read_exact(&mut piece[..take])?;
                    remaining -= take;
                    pending.extend_from_slice(&piece[..take]);
                    drain_lines(&mut pending, &mut on_line)?;
                }
                read_header_line(&mut reader, &mut header)?;
            } else {
                let read = reader.read(&mut piece)?;
                if read == 0 {
                    return Ok(());
                }
                pending.extend_from_slice(&piece[..read]);
                drain_lines(&mut pending, &mut on_line)?;
            }
        }
        Ok(())
    }
}

pub(super) fn parse_json_bytes(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes)
        .or_else(|_| serde_json::from_str(&String::from_utf8_lossy(bytes)))
        .unwrap_or(Value::Null)
}

fn drain_lines(pending: &mut Vec<u8>, on_line: &mut impl FnMut(&str)) -> io::Result<()> {
    let mut start = 0;
    while let Some(offset) = pending[start..].iter().position(|byte| *byte == b'\n') {
        let end = start + offset;
        emit_line(&pending[start..end], on_line);
        start = end + 1;
    }
    if start > 0 {
        pending.copy_within(start.., 0);
        pending.truncate(pending.len() - start);
    }
    if pending.len() > STREAM_LINE_LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "stream line too long",
        ));
    }
    Ok(())
}

fn emit_line(bytes: &[u8], on_line: &mut impl FnMut(&str)) {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => Cow::Borrowed(text),
        Err(_) => String::from_utf8_lossy(bytes),
    };
    let text = text.trim();
    if !text.is_empty() {
        on_line(text);
    }
}

fn response_too_large() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "controller response too large")
}

fn read_header_line(reader: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<()> {
    *line = read_line_bytes(reader, LINE_LIMIT)?;
    Ok(())
}

fn read_line_bytes(reader: &mut impl BufRead, limit: usize) -> io::Result<Vec<u8>> {
    let mut line = Vec::new();
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "connection closed",
            ));
        }
        let take = available
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(available.len(), |offset| offset + 1);
        if line.len() + take > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "controller line too long",
            ));
        }
        line.extend_from_slice(&available[..take]);
        reader.consume(take);
        if line.last() == Some(&b'\n') {
            break;
        }
    }
    while line
        .last()
        .is_some_and(|byte| *byte == b'\n' || *byte == b'\r')
    {
        line.pop();
    }
    Ok(line)
}

fn read_line(reader: &mut impl BufRead) -> io::Result<String> {
    String::from_utf8(read_line_bytes(reader, LINE_LIMIT)?)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "controller line is not UTF-8"))
}

fn read_head(reader: &mut impl BufRead) -> io::Result<(u16, bool, Option<usize>)> {
    let status_line = read_line(reader)?;
    let mut total = status_line.len();
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad status line"))?;
    let (mut chunked, mut length) = (false, None);
    loop {
        let line = read_line(reader)?;
        total = total.saturating_add(line.len());
        if total > HEAD_LIMIT {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "controller response headers too large",
            ));
        }
        if line.is_empty() {
            return Ok((status, chunked, length));
        }
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
        if name == "transfer-encoding" && value.to_ascii_lowercase().contains("chunked") {
            chunked = true;
        } else if name == "content-length" {
            length =
                Some(value.parse().map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "bad content-length")
                })?);
        }
    }
}

fn read_chunk(reader: &mut impl BufRead, limit: usize) -> io::Result<Option<Vec<u8>>> {
    let size_line = read_line(reader)?;
    let size = usize::from_str_radix(size_line.split(';').next().unwrap_or("").trim(), 16)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad chunk size"))?;
    if size == 0 {
        let _ = read_line(reader);
        return Ok(None);
    }
    if size > limit {
        return Err(response_too_large());
    }
    let mut chunk = vec![0; size];
    reader.read_exact(&mut chunk)?;
    read_line(reader)?;
    Ok(Some(chunk))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::thread;

    #[test]
    fn reads_what_the_peer_sent_before_closing() {
        let (stream, mut peer) = std::os::unix::net::UnixStream::pair().unwrap();
        peer.write_all(b"reply").unwrap();
        drop(peer);
        let mut connection = UnixConnection {
            stream,
            timeout: Timeout::Idle(TIMEOUT),
        };
        let mut reply = String::new();
        connection.read_to_string(&mut reply).unwrap();
        assert_eq!(reply, "reply");
    }

    fn serve(reply: &'static str) -> (Controller, thread::JoinHandle<String>) {
        let dir = std::env::temp_dir().join(format!("po0-ctl-{}", crate::util::random_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ctl.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                head.push_str(&line);
                if line == "\r\n" {
                    break;
                }
            }
            stream.write_all(reply.as_bytes()).unwrap();
            head
        });
        (
            Controller::new(Endpoint::Unix(path), "s3cret".into()),
            handle,
        )
    }

    #[test]
    fn reads_sized_bodies_and_sends_the_secret() {
        let (controller, server) =
            serve("HTTP/1.1 200 OK\r\nContent-Length: 15\r\n\r\n{\"version\":\"x\"}");
        let value = controller.json("GET", "/version", None).unwrap();
        assert_eq!(value["version"], "x");
        let head = server.join().unwrap();
        assert!(head.starts_with("GET /version HTTP/1.1\r\n"));
        assert!(head.contains("Authorization: Bearer s3cret\r\n"));
    }

    #[test]
    fn decodes_chunked_bodies_and_errors() {
        let (controller, _server) = serve(
            "HTTP/1.1 400 Bad Request\r\nTransfer-Encoding: chunked\r\n\r\n7\r\n{\"messa\r\n10\r\nge\":\"bad group\"}\r\n0\r\n\r\n",
        );
        assert_eq!(
            controller.json("PUT", "/proxies/x", None),
            Err(CoreError::Engine("bad group".into()))
        );
    }

    #[test]
    fn streams_lines_across_chunks() {
        let (controller, _server) = serve(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n8\r\n{\"up\":1,\r\na\r\n\"down\":2}\n\r\n0\r\n\r\n",
        );
        let mut lines = Vec::new();
        controller
            .stream("/traffic", &AtomicBool::new(false), |line| {
                lines.push(line.to_owned())
            })
            .unwrap();
        assert_eq!(lines, ["{\"up\":1,\"down\":2}"]);
    }

    #[test]
    fn response_reads_share_one_deadline() {
        let dir = std::env::temp_dir().join(format!("po0-ctl-{}", crate::util::random_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ctl.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n")
                .unwrap();
            for _ in 0..10 {
                thread::sleep(Duration::from_millis(40));
                if stream.write_all(b"x").is_err() {
                    break;
                }
            }
        });
        let controller = Controller::new(Endpoint::Unix(path), String::new());
        let error = controller
            .request_within("GET", "/version", None, Duration::from_millis(100))
            .unwrap_err();
        assert!(matches!(
            error.kind(),
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
        ));
        server.join().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn parses_endpoints() {
        assert_eq!(
            Endpoint::parse(r"\\.\pipe\x"),
            Endpoint::Pipe(r"\\.\pipe\x".into())
        );
        assert_eq!(
            Endpoint::parse("/tmp/x.sock"),
            Endpoint::Unix("/tmp/x.sock".into())
        );
    }

    fn stream_lines(reply: Vec<u8>) -> (Vec<String>, io::Result<()>) {
        let dir = std::env::temp_dir().join(format!("po0-ctl-{}", crate::util::random_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ctl.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
            }
            let _ = stream.write_all(&reply);
        });
        let controller = Controller::new(Endpoint::Unix(path), String::new());
        let mut lines = Vec::new();
        let result = controller.stream("/logs", &AtomicBool::new(false), |line| {
            lines.push(line.to_owned())
        });
        handle.join().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        (lines, result)
    }

    #[test]
    fn stream_keeps_partial_lines_and_drops_blank_or_unterminated_ones() {
        let body: &[u8] = b"{\"a\":1}\r\n\n   \n{\"b\":\r\n2}\nlast-without-newline";
        let mut reply = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
        for chunk in body.chunks(3) {
            reply.extend_from_slice(format!("{:x}\r\n", chunk.len()).as_bytes());
            reply.extend_from_slice(chunk);
            reply.extend_from_slice(b"\r\n");
        }
        reply.extend_from_slice(b"0\r\n\r\n");
        let (lines, result) = stream_lines(reply);
        result.unwrap();
        assert_eq!(lines, ["{\"a\":1}", "{\"b\":", "2}"]);
    }

    #[test]
    fn stream_reads_sized_responses_and_lossy_bytes() {
        let reply =
            b"HTTP/1.1 200 OK\r\nContent-Length: 14\r\n\r\nline\r\n\xff\xfe\r\nok\r\n".to_vec();
        let (lines, result) = stream_lines(reply);
        result.unwrap();
        assert_eq!(lines, ["line", "\u{fffd}\u{fffd}", "ok"]);
    }

    #[test]
    fn stream_reports_non_200_statuses() {
        let reply = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec();
        let (lines, result) = stream_lines(reply);
        assert!(lines.is_empty());
        assert_eq!(result.unwrap_err().to_string(), "HTTP 404");
    }

    #[test]
    fn stream_bounds_unterminated_lines() {
        let body = vec![b'x'; STREAM_LINE_LIMIT + 1];
        let mut reply = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
        reply.extend_from_slice(format!("{:x}\r\n", body.len()).as_bytes());
        reply.extend_from_slice(&body);
        reply.extend_from_slice(b"\r\n0\r\n\r\n");
        let (lines, result) = stream_lines(reply);
        assert!(lines.is_empty());
        let error = result.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(error.to_string(), "stream line too long");
    }

    #[test]
    fn rejects_oversized_header_lines() {
        let mut reader = io::Cursor::new(vec![b'x'; LINE_LIMIT + 1]);
        let error = read_head(&mut reader).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(error.to_string(), "controller line too long");
    }

    #[test]
    fn rejects_oversized_response_bodies() {
        let error = read_chunk(&mut io::Cursor::new(b"10\r\n"), 4).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(error.to_string(), "controller response too large");
        let mut reader =
            io::Cursor::new(b"HTTP/1.1 200 OK\r\nContent-Length: 999999999999\r\n\r\n".to_vec());
        assert!(read_head(&mut reader).is_ok());

        let declared = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            RESPONSE_BODY_LIMIT + 1
        );
        let (controller, server) = serve(Box::leak(declared.into_boxed_str()));
        let error = controller
            .request_bytes_within("GET", "/version", None, Duration::from_secs(1))
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(error.to_string(), "controller response too large");
        server.join().unwrap();

        let chunked = format!(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n",
            RESPONSE_BODY_LIMIT + 1
        );
        let (controller, server) = serve(Box::leak(chunked.into_boxed_str()));
        let error = controller
            .request_bytes_within("GET", "/version", None, Duration::from_secs(1))
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(error.to_string(), "controller response too large");
        server.join().unwrap();
    }

    #[test]
    fn rejects_oversized_requests_before_connecting() {
        let controller = Controller::new(Endpoint::Unix(PathBuf::new()), String::new());
        let body = Value::String("x".repeat(REQUEST_BODY_LIMIT + 1));
        let error = match controller.send(
            "PUT",
            "/configs",
            Some(&body),
            Timeout::Idle(Duration::from_secs(1)),
        ) {
            Ok(_) => panic!("oversized request was accepted"),
            Err(error) => error,
        };
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn debug_does_not_print_the_secret() {
        let controller = Controller::new(Endpoint::Unix("/tmp/x".into()), "s3cret".into());
        let formatted = format!("{controller:?}");
        assert!(!formatted.contains("s3cret"));
        assert!(formatted.contains("<redacted>"));
    }
}
