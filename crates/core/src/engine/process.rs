use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
#[cfg(unix)]
use std::time::{Duration, Instant};

use crate::logfile::LogFile;

pub struct Process {
    child: Mutex<Child>,
    #[cfg(target_os = "macos")]
    tun_runner: bool,
    #[cfg(windows)]
    _job: job::Job,
}

impl Process {
    pub fn spawn(
        binary: &Path,
        home: &Path,
        config: &Path,
        log: &Arc<LogFile>,
    ) -> std::io::Result<Self> {
        let mut command = Command::new(binary);
        command
            .arg("-d")
            .arg(home)
            .arg("-f")
            .arg(config)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn()?;
        #[cfg(windows)]
        let job = job::Job::kill_on_close(&child);
        if let Some(out) = child.stdout.take() {
            pipe_lines(out, log.clone());
        }
        if let Some(err) = child.stderr.take() {
            pipe_lines(err, log.clone());
        }
        Ok(Self {
            child: Mutex::new(child),
            #[cfg(target_os = "macos")]
            tun_runner: is_tun_runner(binary),
            #[cfg(windows)]
            _job: job,
        })
    }

    pub fn id(&self) -> u32 {
        self.child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .id()
    }

    pub fn kill(&self) -> std::io::Result<()> {
        let mut child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        #[cfg(target_os = "macos")]
        if self.tun_runner {
            return stop_tun_runner(&mut child, libc::SIGUSR1);
        }
        child.kill()
    }

    pub fn exited(&self) -> Option<String> {
        let mut child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        match child.try_wait() {
            Ok(Some(status)) => Some(status.to_string()),
            Ok(None) => None,
            Err(error) => Some(error.to_string()),
        }
    }

    /// SIGTERM first so mihomo removes its routes and TUN device; Windows has no such signal.
    pub fn stop(&self) -> std::io::Result<()> {
        let mut child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        #[cfg(target_os = "macos")]
        if self.tun_runner {
            return stop_tun_runner(&mut child, libc::SIGTERM);
        }
        if child.try_wait()?.is_some() {
            return Ok(());
        }
        #[cfg(unix)]
        {
            if let Ok(pid) = i32::try_from(child.id()) {
                unsafe { libc::kill(pid, libc::SIGTERM) };
            }
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline {
                if child.try_wait()?.is_some() {
                    return Ok(());
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
        child.kill()?;
        child.wait()?;
        Ok(())
    }
}

#[cfg(target_os = "macos")]
pub(super) fn is_tun_runner(binary: &Path) -> bool {
    binary
        .file_name()
        .is_some_and(|name| name == "po0-tun-runner")
}

#[cfg(target_os = "macos")]
fn stop_tun_runner(child: &mut Child, signal: i32) -> std::io::Result<()> {
    use std::os::unix::process::ExitStatusExt;

    let deadline = Instant::now() + Duration::from_secs(8);
    if child.try_wait()?.is_none() {
        let pid = i32::try_from(child.id()).map_err(std::io::Error::other)?;
        if unsafe { libc::kill(pid, signal) } != 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::ESRCH) {
                return Err(error);
            }
        }
    }
    loop {
        if let Some(status) = child.try_wait()? {
            return if status.code() == Some(70) || status.signal().is_some() {
                Err(std::io::Error::other(
                    "TUN root engine exit was not confirmed",
                ))
            } else {
                Ok(())
            };
        }
        if Instant::now() >= deadline {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "TUN root engine has not confirmed shutdown",
            ));
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn pipe_lines(stream: impl Read + Send + 'static, log: Arc<LogFile>) {
    thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        while let Ok(Some(line)) = read_line_limited(&mut reader) {
            log.line(&line);
        }
    });
}

fn read_line_limited(reader: &mut impl BufRead) -> std::io::Result<Option<String>> {
    let mut bytes = Vec::new();
    let mut truncated = false;
    let mut any = false;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            break;
        }
        any = true;
        let newline = available.iter().position(|byte| *byte == b'\n');
        let body = newline.unwrap_or(available.len());
        if bytes.len() < crate::logfile::MAX_LINE_BYTES {
            let take = body.min(crate::logfile::MAX_LINE_BYTES - bytes.len());
            bytes.extend_from_slice(&available[..take]);
            if take < body {
                truncated = true;
            }
        } else if body > 0 {
            truncated = true;
        }
        reader.consume(newline.map_or(body, |index| index + 1));
        if newline.is_some() {
            break;
        }
    }
    if !any {
        return Ok(None);
    }
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if truncated {
        return Ok(Some(crate::logfile::clip_line(&text)));
    }
    if text.ends_with('\r') {
        text.pop();
    }
    Ok(Some(text))
}

/// Best effort for a process left behind by a crashed app: only a pid that still serves our
/// controller endpoint is ours.
pub fn kill_stale(pid: u32) {
    #[cfg(unix)]
    if let Ok(pid) = i32::try_from(pid) {
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_TERMINATE, TerminateProcess,
        };
        let process = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if !process.is_null() {
            TerminateProcess(process, 1);
            CloseHandle(process);
        }
    }
}

#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };

    /// The app may be killed without running its shutdown; the job takes mihomo down with it.
    pub struct Job(HANDLE);

    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        pub fn kill_on_close(child: &Child) -> Self {
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if job.is_null() {
                    return Self(job);
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE);
                Self(job)
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CloseHandle(self.0) };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn reads_an_overlong_line_without_losing_the_next_one() {
        let mut input = vec![b'x'; crate::logfile::MAX_LINE_BYTES * 3];
        input.extend_from_slice("\n中文下一行\n".as_bytes());
        let mut reader = BufReader::new(Cursor::new(input));
        let first = read_line_limited(&mut reader).unwrap().unwrap();
        assert!(first.ends_with("[truncated]"));
        assert!(first.len() <= crate::logfile::MAX_LINE_BYTES);
        assert_eq!(
            read_line_limited(&mut reader).unwrap().unwrap(),
            "中文下一行"
        );
        assert!(read_line_limited(&mut reader).unwrap().is_none());
    }
}
