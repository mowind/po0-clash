//! Restore DNS left behind by versions that patched it; macOS apps own current DNS changes.

use serde::{Deserialize, Serialize};

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const FALLBACK: &str = "223.5.5.5";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub service: String,
    pub servers: Vec<String>,
    #[serde(default)]
    pub patched: Vec<String>,
}

impl Saved {
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn applied(&self) -> Vec<String> {
        if self.patched.is_empty() {
            let mut servers = self.servers.clone();
            servers.push(FALLBACK.into());
            servers
        } else {
            self.patched.clone()
        }
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn should_restore(current: &[String], saved: &Saved) -> bool {
    current == saved.applied()
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn service_missing(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    message.contains("not a network service")
        || message.contains("not a valid network service")
        || message.contains("no such service")
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn restore_with(
    saved: &Saved,
    read: impl FnOnce() -> Result<Option<Vec<String>>, String>,
    write: impl FnOnce(&[String]) -> Result<(), String>,
) -> Result<(), String> {
    let Some(current) = read()? else {
        return Ok(());
    };
    if should_restore(&current, saved) {
        write(&saved.servers)?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
mod imp {
    use std::net::IpAddr;
    use std::process::Command;

    use super::{Saved, restore_with, service_missing};

    const NETWORKSETUP: &str = "/usr/sbin/networksetup";

    fn run(args: &[&str]) -> Result<String, String> {
        let output = Command::new(NETWORKSETUP)
            .args(args)
            .output()
            .map_err(|error| format!("cannot run networksetup: {error}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            let detail = if stderr.is_empty() { stdout } else { stderr };
            return Err(format!("networksetup {} failed: {detail}", args.join(" ")));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn read(service: &str) -> Result<Option<Vec<String>>, String> {
        match run(&["-getdnsservers", service]) {
            Ok(output) => Ok(Some(
                output
                    .lines()
                    .map(str::trim)
                    .filter(|line| line.parse::<IpAddr>().is_ok())
                    .map(str::to_owned)
                    .collect(),
            )),
            Err(error) if service_missing(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn write(service: &str, servers: &[String]) -> Result<(), String> {
        let mut args = vec!["-setdnsservers", service];
        if servers.is_empty() {
            args.push("Empty");
        } else {
            args.extend(servers.iter().map(String::as_str));
        }
        run(&args).map(|_| ())
    }

    pub fn restore(saved: &Saved) -> Result<(), String> {
        restore_with(
            saved,
            || {
                read(&saved.service).map_err(|error| {
                    format!("cannot read DNS servers for {}: {error}", saved.service)
                })
            },
            |servers| {
                write(&saved.service, servers).map_err(|error| {
                    format!("cannot restore DNS servers for {}: {error}", saved.service)
                })
            },
        )
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::Saved;

    pub fn restore(_saved: &Saved) -> Result<(), String> {
        Ok(())
    }
}

pub use imp::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_saved_dns_records_still_load() {
        let saved: Saved =
            serde_json::from_str(r#"{"service":"Wi-Fi","servers":["192.168.1.1"]}"#).unwrap();
        assert_eq!(saved.applied(), ["192.168.1.1", FALLBACK]);
    }

    #[test]
    fn a_manual_dns_change_is_not_restored() {
        let saved = Saved {
            service: "Wi-Fi".into(),
            servers: vec!["192.168.1.1".into()],
            patched: vec!["192.168.1.1".into(), FALLBACK.into()],
        };
        assert!(should_restore(&saved.applied(), &saved));
        assert!(!should_restore(&["1.1.1.1".into()], &saved));
        assert!(!should_restore(&saved.servers, &saved));
    }

    #[test]
    fn a_deleted_service_needs_no_restore_but_a_temporary_error_is_kept() {
        let saved = Saved {
            service: "Wi-Fi".into(),
            servers: vec!["192.168.1.1".into()],
            patched: vec!["192.168.1.1".into(), FALLBACK.into()],
        };
        let written = std::cell::Cell::new(false);
        restore_with(
            &saved,
            || Ok(None),
            |_| {
                written.set(true);
                Ok(())
            },
        )
        .unwrap();
        assert!(!written.get());
        let error = restore_with(
            &saved,
            || Err("networksetup -getdnsservers Wi-Fi failed: timeout".into()),
            |_| Ok(()),
        )
        .unwrap_err();
        assert!(error.contains("timeout"));
        restore_with(
            &saved,
            || Ok(Some(saved.applied())),
            |servers| {
                assert_eq!(servers, saved.servers);
                written.set(true);
                Ok(())
            },
        )
        .unwrap();
        assert!(written.get());
        written.set(false);
        restore_with(
            &saved,
            || Ok(Some(vec!["1.1.1.1".into()])),
            |_| {
                written.set(true);
                Ok(())
            },
        )
        .unwrap();
        assert!(!written.get());
        assert!(service_missing("Error: Wi-Fi is not a network service."));
        assert!(!service_missing("temporary failure"));
    }
}
