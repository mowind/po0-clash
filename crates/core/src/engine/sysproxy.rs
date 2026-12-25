use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct State {
    pub enable: bool,
    pub host: String,
    pub port: u16,
    pub bypass: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ProtocolState {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ServiceState {
    pub name: String,
    pub http: ProtocolState,
    pub https: ProtocolState,
    pub socks: ProtocolState,
    pub bypass: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct MacSaved {
    pub before: Vec<ServiceState>,
    pub after: Vec<ServiceState>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RegistryValue {
    pub kind: u32,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct WindowsState {
    pub proxy_enable: Option<RegistryValue>,
    pub proxy_server: Option<RegistryValue>,
    pub proxy_override: Option<RegistryValue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct WindowsSaved {
    pub before: WindowsState,
    pub after: WindowsState,
}

/// The previous release stored a collapsed view of the platform proxy. Keep reading those records
/// for crash recovery, but new records carry the full per-service/per-protocol snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Saved {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<State>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<State>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac: Option<MacSaved>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows: Option<WindowsSaved>,
}

#[cfg_attr(not(test), allow(dead_code))]
fn service_missing(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    message.contains("not a network service")
        || message.contains("not a valid network service")
        || message.contains("no such service")
}

#[cfg_attr(not(test), allow(dead_code))]
fn mac_snapshot(before: Vec<ServiceState>, port: u16, bypass: &[String]) -> MacSaved {
    let protocol = ProtocolState {
        enabled: true,
        host: "127.0.0.1".into(),
        port,
    };
    let domains: Vec<String> = bypass
        .iter()
        .map(|domain| domain.trim())
        .filter(|domain| !domain.is_empty())
        .map(str::to_owned)
        .collect();
    let mut changed_before = Vec::new();
    let mut after = Vec::new();
    for service in before {
        let target = ServiceState {
            name: service.name.clone(),
            http: protocol.clone(),
            https: protocol.clone(),
            socks: protocol.clone(),
            bypass: domains.clone(),
        };
        if service != target {
            changed_before.push(service);
            after.push(target);
        }
    }
    MacSaved {
        before: changed_before,
        after,
    }
}

#[cfg_attr(not(test), allow(dead_code))]
fn mac_restore_targets(mac: &MacSaved) -> Vec<(&ServiceState, &ServiceState)> {
    mac.after
        .iter()
        .filter_map(|after| {
            mac.before
                .iter()
                .find(|before| before.name == after.name)
                .map(|before| (before, after))
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct WindowsRestorePlan {
    proxy_enable: bool,
    proxy_server: bool,
    proxy_override: bool,
}

#[cfg_attr(not(test), allow(dead_code))]
fn windows_restore_plan(current: &WindowsState, saved: &WindowsSaved) -> WindowsRestorePlan {
    let matches =
        |before: &Option<RegistryValue>,
         after: &Option<RegistryValue>,
         current: &Option<RegistryValue>| before != after && current == after;
    WindowsRestorePlan {
        proxy_enable: matches(
            &saved.before.proxy_enable,
            &saved.after.proxy_enable,
            &current.proxy_enable,
        ),
        proxy_server: matches(
            &saved.before.proxy_server,
            &saved.after.proxy_server,
            &current.proxy_server,
        ),
        proxy_override: matches(
            &saved.before.proxy_override,
            &saved.after.proxy_override,
            &current.proxy_override,
        ),
    }
}

#[cfg_attr(not(test), allow(dead_code))]
fn windows_apply_with(
    current: &mut WindowsState,
    target: &WindowsState,
    mut write: impl FnMut(usize, Option<&RegistryValue>) -> Result<(), String>,
) -> Result<(), String> {
    for (index, value) in [
        &target.proxy_enable,
        &target.proxy_server,
        &target.proxy_override,
    ]
    .into_iter()
    .enumerate()
    {
        write(index, value.as_ref())?;
        match index {
            0 => current.proxy_enable = value.clone(),
            1 => current.proxy_server = value.clone(),
            _ => current.proxy_override = value.clone(),
        }
    }
    Ok(())
}

#[cfg_attr(not(test), allow(dead_code))]
fn legacy_restore_target(current: &State, saved: &Saved) -> Option<State> {
    let (Some(before), Some(after)) = (&saved.before, &saved.after) else {
        return None;
    };
    (current == after).then(|| before.clone())
}

#[cfg(any(target_os = "macos", windows))]
fn restore_legacy(saved: &Saved) -> Result<(), String> {
    use sysproxy::Sysproxy;

    let current = Sysproxy::get_system_proxy()
        .map_err(|error| format!("cannot read the system proxy: {error}"))?;
    let current = State {
        enable: current.enable,
        host: current.host.clone(),
        port: current.port,
        bypass: current.bypass.clone(),
    };
    let Some(target) = legacy_restore_target(&current, saved) else {
        return Ok(());
    };
    Sysproxy {
        enable: target.enable,
        host: target.host,
        port: target.port,
        bypass: target.bypass,
    }
    .set_system_proxy()
    .map_err(|error| format!("cannot restore the system proxy: {error}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
enum WindowsProxyKind {
    Missing,
    Standard,
    Different,
}

#[cfg_attr(not(test), allow(dead_code))]
fn registry_dword(value: &RegistryValue) -> Option<u32> {
    if value.kind != 4 || value.data.len() != 4 {
        return None;
    }
    Some(u32::from_le_bytes(value.data.as_slice().try_into().ok()?))
}

#[cfg_attr(not(test), allow(dead_code))]
fn registry_string(value: &RegistryValue) -> Option<String> {
    if value.kind != 1 && value.kind != 2 || !value.data.len().is_multiple_of(2) {
        return None;
    }
    let mut units: Vec<u16> = value
        .data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    while units.last() == Some(&0) {
        units.pop();
    }
    String::from_utf16(&units).ok()
}

#[cfg_attr(not(test), allow(dead_code))]
fn windows_proxy_kind(state: &WindowsState) -> WindowsProxyKind {
    if state.proxy_enable.is_none()
        && state.proxy_server.is_none()
        && state.proxy_override.is_none()
    {
        return WindowsProxyKind::Missing;
    }
    match state
        .proxy_server
        .as_ref()
        .and_then(registry_string)
        .and_then(|value| value.parse::<std::net::SocketAddr>().ok())
    {
        Some(_) => WindowsProxyKind::Standard,
        None => WindowsProxyKind::Different,
    }
}

#[cfg_attr(not(test), allow(dead_code))]
fn windows_points_at(state: &WindowsState, port: u16) -> bool {
    registry_dword(state.proxy_enable.as_ref().unwrap_or(&RegistryValue {
        kind: 0,
        data: Vec::new(),
    })) == Some(1)
        && state
            .proxy_server
            .as_ref()
            .and_then(registry_string)
            .and_then(|value| value.parse::<std::net::SocketAddr>().ok())
            .is_some_and(|address| {
                address.ip().to_string() == "127.0.0.1" && address.port() == port
            })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(not(test), allow(dead_code))]
struct RestoreField {
    write: bool,
    owned: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(not(test), allow(dead_code))]
struct ProtocolRestorePlan {
    server: RestoreField,
    enabled: RestoreField,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(not(test), allow(dead_code))]
struct MacRestorePlan {
    http: ProtocolRestorePlan,
    https: ProtocolRestorePlan,
    socks: ProtocolRestorePlan,
    bypass: RestoreField,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
enum MacProtocol {
    Http,
    Https,
    Socks,
}

#[cfg_attr(not(test), allow(dead_code))]
impl MacProtocol {
    fn all() -> [Self; 3] {
        [Self::Http, Self::Https, Self::Socks]
    }

    fn name(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
            Self::Socks => "socks",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
enum MacRestoreAction {
    Server(MacProtocol, ProtocolState),
    Enabled(MacProtocol, bool),
    Bypass(Vec<String>),
}

#[cfg_attr(not(test), allow(dead_code))]
fn restore_field<T: PartialEq>(current: &T, before: &T, after: &T) -> RestoreField {
    if before == after {
        RestoreField::default()
    } else if current == after {
        RestoreField {
            write: true,
            owned: true,
        }
    } else if current == before {
        RestoreField {
            write: false,
            owned: true,
        }
    } else {
        RestoreField::default()
    }
}

#[cfg_attr(not(test), allow(dead_code))]
fn protocol_restore_plan(
    current: &ProtocolState,
    before: &ProtocolState,
    after: &ProtocolState,
) -> ProtocolRestorePlan {
    fn server(state: &ProtocolState) -> (&str, u16) {
        (state.host.as_str(), state.port)
    }
    ProtocolRestorePlan {
        server: restore_field(&server(current), &server(before), &server(after)),
        enabled: restore_field(&current.enabled, &before.enabled, &after.enabled),
    }
}

#[cfg_attr(not(test), allow(dead_code))]
fn mac_restore_plan(
    current: &ServiceState,
    before: &ServiceState,
    after: &ServiceState,
) -> MacRestorePlan {
    MacRestorePlan {
        http: protocol_restore_plan(&current.http, &before.http, &after.http),
        https: protocol_restore_plan(&current.https, &before.https, &after.https),
        socks: protocol_restore_plan(&current.socks, &before.socks, &after.socks),
        bypass: restore_field(&current.bypass, &before.bypass, &after.bypass),
    }
}

#[cfg_attr(not(test), allow(dead_code))]
fn protocol_restore_missed(
    plan: &ProtocolRestorePlan,
    current: &ProtocolState,
    before: &ProtocolState,
) -> bool {
    (plan.server.owned
        && (current.host.as_str(), current.port) != (before.host.as_str(), before.port))
        || (plan.enabled.owned && current.enabled != before.enabled)
}

#[cfg_attr(not(test), allow(dead_code))]
fn mac_restore_missed(
    current: &ServiceState,
    before: &ServiceState,
    plan: &MacRestorePlan,
) -> bool {
    protocol_restore_missed(&plan.http, &current.http, &before.http)
        || protocol_restore_missed(&plan.https, &current.https, &before.https)
        || protocol_restore_missed(&plan.socks, &current.socks, &before.socks)
        || (plan.bypass.owned && current.bypass != before.bypass)
}

#[cfg_attr(not(test), allow(dead_code))]
fn mac_restore_service_with(
    before: &ServiceState,
    after: &ServiceState,
    mut read: impl FnMut() -> Result<Option<ServiceState>, String>,
    mut write: impl FnMut(&MacRestoreAction) -> Result<(), String>,
) -> Result<(), String> {
    let Some(current) = read()? else {
        return Ok(());
    };
    let plan = mac_restore_plan(&current, before, after);
    let mut errors = Vec::new();
    for protocol in MacProtocol::all() {
        let (field, state) = match protocol {
            MacProtocol::Http => (plan.http, &before.http),
            MacProtocol::Https => (plan.https, &before.https),
            MacProtocol::Socks => (plan.socks, &before.socks),
        };
        if field.server.write
            && let Err(error) = write(&MacRestoreAction::Server(protocol, state.clone()))
        {
            errors.push(error);
        }
        if field.enabled.write
            && let Err(error) = write(&MacRestoreAction::Enabled(protocol, state.enabled))
        {
            errors.push(error);
        }
    }
    if plan.bypass.write
        && let Err(error) = write(&MacRestoreAction::Bypass(before.bypass.clone()))
    {
        errors.push(error);
    }
    match read() {
        Ok(Some(actual)) if mac_restore_missed(&actual, before, &plan) => errors.push(format!(
            "the system proxy for {} did not restore as requested",
            before.name
        )),
        Ok(_) => {}
        Err(error) => errors.push(error),
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

#[cfg_attr(not(test), allow(dead_code))]
fn parse_services(output: &str) -> Vec<String> {
    let mut lines = output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let first = lines.next().unwrap_or_default();
    let lines: Vec<&str> = if first.contains("denotes that a network service is disabled") {
        lines.collect()
    } else {
        std::iter::once(first).chain(lines).collect()
    };
    lines
        .into_iter()
        .map(|line| line.trim_start_matches('*').trim())
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg_attr(not(test), allow(dead_code))]
fn parse_proxy_output(output: &str) -> Option<ProtocolState> {
    let field = |key: &str| {
        output
            .lines()
            .map(str::trim)
            .find_map(|line| line.strip_prefix(key).map(str::trim))
    };
    let enabled = match field("Enabled:")? {
        "Yes" => true,
        "No" => false,
        _ => return None,
    };
    Some(ProtocolState {
        enabled,
        host: field("Server:").unwrap_or_default().to_owned(),
        port: field("Port:")?.parse().ok()?,
    })
}

#[cfg_attr(not(test), allow(dead_code))]
fn parse_bypass_output(output: &str) -> Vec<String> {
    if output.trim().is_empty() || output.contains("There aren't any bypass domains") {
        return Vec::new();
    }
    output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(target_os = "macos")]
mod imp {
    use std::process::Command;

    use super::{
        MacProtocol, MacRestoreAction, ProtocolState, Saved, ServiceState,
        mac_restore_service_with, mac_restore_targets, mac_snapshot, parse_bypass_output,
        parse_proxy_output, parse_services, service_missing,
    };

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
            return Err(format!(
                "networksetup {} failed: {}",
                args.join(" "),
                detail
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn run_for_service(args: &[&str]) -> Result<Option<String>, String> {
        match run(args) {
            Ok(output) => Ok(Some(output)),
            Err(error) if service_missing(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn read_protocol(flag: &str, service: &str) -> Result<Option<ProtocolState>, String> {
        let Some(output) = run_for_service(&[flag, service])? else {
            return Ok(None);
        };
        parse_proxy_output(&output)
            .map(Some)
            .ok_or_else(|| format!("cannot read {flag} for {service}: {output:?}"))
    }

    fn read_service(service: &str) -> Result<Option<ServiceState>, String> {
        let Some(http) = read_protocol("-getwebproxy", service)? else {
            return Ok(None);
        };
        let Some(https) = read_protocol("-getsecurewebproxy", service)? else {
            return Ok(None);
        };
        let Some(socks) = read_protocol("-getsocksfirewallproxy", service)? else {
            return Ok(None);
        };
        let Some(bypass) = run_for_service(&["-getproxybypassdomains", service])? else {
            return Ok(None);
        };
        Ok(Some(ServiceState {
            name: service.into(),
            http,
            https,
            socks,
            bypass: parse_bypass_output(&bypass),
        }))
    }

    fn read_all() -> Result<Vec<ServiceState>, String> {
        let output = run(&["-listallnetworkservices"])?;
        let mut states = Vec::new();
        for service in parse_services(&output) {
            if let Some(state) = read_service(&service)? {
                states.push(state);
            }
        }
        Ok(states)
    }

    fn protocol_flags(protocol: &str) -> (&'static str, &'static str) {
        match protocol {
            "http" => ("-setwebproxy", "-setwebproxystate"),
            "https" => ("-setsecurewebproxy", "-setsecurewebproxystate"),
            _ => ("-setsocksfirewallproxy", "-setsocksfirewallproxystate"),
        }
    }

    fn set_server(service: &str, protocol: &str, host: &str, port: u16) -> Result<(), String> {
        let (set, _) = protocol_flags(protocol);
        let port = port.to_string();
        run(&[set, service, host, &port])?;
        Ok(())
    }

    fn set_enabled(service: &str, protocol: &str, enabled: bool) -> Result<(), String> {
        let (_, set_state) = protocol_flags(protocol);
        run(&[set_state, service, if enabled { "on" } else { "off" }])?;
        Ok(())
    }

    fn set_protocol(service: &str, protocol: &str, state: &ProtocolState) -> Result<(), String> {
        set_server(service, protocol, &state.host, state.port)?;
        set_enabled(service, protocol, state.enabled)
    }

    fn set_bypass(service: &str, domains: &[String]) -> Result<(), String> {
        let mut args = vec!["-setproxybypassdomains", service];
        args.extend(domains.iter().map(String::as_str));
        if domains.is_empty() {
            args.push("");
        }
        run(&args)?;
        Ok(())
    }

    fn write_service(service: &ServiceState) -> Result<(), String> {
        set_protocol(&service.name, "http", &service.http)?;
        set_protocol(&service.name, "https", &service.https)?;
        set_protocol(&service.name, "socks", &service.socks)?;
        set_bypass(&service.name, &service.bypass)
    }

    pub fn prepare(port: u16, bypass: &[String]) -> Result<Saved, String> {
        let before = read_all()?;
        let mac = mac_snapshot(before, port, bypass);
        Ok(Saved {
            mac: Some(mac),
            ..Saved::default()
        })
    }

    pub fn apply(saved: &Saved) -> Result<(), String> {
        let Some(mac) = &saved.mac else {
            return Ok(());
        };
        let mut errors = Vec::new();
        for target in &mac.after {
            match read_service(&target.name) {
                Ok(Some(_)) => {
                    if let Err(error) = write_service(target) {
                        if !service_missing(&error) {
                            errors.push(error);
                        }
                    }
                }
                Ok(None) => {}
                Err(error) => errors.push(error),
            }
        }
        if !errors.is_empty() {
            return Err(errors.join("; "));
        }
        for target in &mac.after {
            match read_service(&target.name) {
                Ok(Some(current)) if current != *target => errors.push(format!(
                    "the system proxy for {} did not change as requested",
                    target.name
                )),
                Ok(Some(_)) | Ok(None) => {}
                Err(error) => errors.push(error),
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }

    fn restore_service(before: &ServiceState, after: &ServiceState) -> Result<(), String> {
        mac_restore_service_with(
            before,
            after,
            || read_service(&before.name),
            |action| {
                let result = match action {
                    MacRestoreAction::Server(protocol, state) => {
                        set_server(&before.name, (*protocol).name(), &state.host, state.port)
                    }
                    MacRestoreAction::Enabled(protocol, enabled) => {
                        set_enabled(&before.name, (*protocol).name(), *enabled)
                    }
                    MacRestoreAction::Bypass(domains) => set_bypass(&before.name, domains),
                };
                match result {
                    Err(error) if service_missing(&error) => Ok(()),
                    result => result,
                }
            },
        )
    }

    pub fn restore(saved: &Saved) -> Result<(), String> {
        if let Some(mac) = &saved.mac {
            let mut errors = Vec::new();
            for (before, after) in mac_restore_targets(mac) {
                if let Err(error) = restore_service(before, after) {
                    errors.push(error);
                }
            }
            return if errors.is_empty() {
                Ok(())
            } else {
                Err(errors.join("; "))
            };
        }
        super::restore_legacy(saved)
    }

    pub fn restore_port(port: u16) -> Result<(), String> {
        let services = read_all()?;
        let mut errors = Vec::new();
        for service in services {
            let protocols = [
                ("http", &service.http),
                ("https", &service.https),
                ("socks", &service.socks),
            ];
            for (name, state) in protocols {
                if state.enabled && state.host == "127.0.0.1" && state.port == port {
                    let disabled = ProtocolState {
                        enabled: false,
                        host: state.host.clone(),
                        port: state.port,
                    };
                    if let Err(error) = set_protocol(&service.name, name, &disabled) {
                        if !service_missing(&error) {
                            errors.push(error);
                        }
                    }
                }
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::borrow::Cow;
    use std::io;

    use windows_sys::Win32::Networking::WinInet::{
        INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED, InternetSetOptionA,
    };
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, RegType};
    use winreg::{RegKey, RegValue};

    use super::{
        RegistryValue, Saved, WindowsSaved, WindowsState, registry_dword, windows_apply_with,
        windows_points_at, windows_restore_plan,
    };

    const KEY: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Internet Settings";
    const FIELDS: [&str; 3] = ["ProxyEnable", "ProxyServer", "ProxyOverride"];

    fn read_value(key: &RegKey, name: &str) -> Result<Option<RegistryValue>, String> {
        match key.get_raw_value(name) {
            Ok(value) => Ok(Some(RegistryValue {
                kind: value.vtype as u32,
                data: value.bytes.into_owned(),
            })),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!(
                "cannot read the Windows proxy setting {name}: {error}"
            )),
        }
    }

    fn read_state() -> Result<WindowsState, String> {
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(KEY, KEY_READ)
            .map_err(|error| format!("cannot read the Windows proxy settings: {error}"))?;
        Ok(WindowsState {
            proxy_enable: read_value(&key, "ProxyEnable")?,
            proxy_server: read_value(&key, "ProxyServer")?,
            proxy_override: read_value(&key, "ProxyOverride")?,
        })
    }

    fn reg_type(kind: u32) -> Option<RegType> {
        Some(match kind {
            0 => RegType::REG_NONE,
            1 => RegType::REG_SZ,
            2 => RegType::REG_EXPAND_SZ,
            3 => RegType::REG_BINARY,
            4 => RegType::REG_DWORD,
            5 => RegType::REG_DWORD_BIG_ENDIAN,
            6 => RegType::REG_LINK,
            7 => RegType::REG_MULTI_SZ,
            8 => RegType::REG_RESOURCE_LIST,
            9 => RegType::REG_FULL_RESOURCE_DESCRIPTOR,
            10 => RegType::REG_RESOURCE_REQUIREMENTS_LIST,
            11 => RegType::REG_QWORD,
            _ => return None,
        })
    }

    fn write_value(key: &RegKey, name: &str, value: Option<&RegistryValue>) -> Result<(), String> {
        let result = match value {
            Some(value) => {
                let vtype = reg_type(value.kind).ok_or_else(|| {
                    format!("unsupported registry value type {} for {name}", value.kind)
                })?;
                key.set_raw_value(
                    name,
                    &RegValue {
                        bytes: Cow::Owned(value.data.clone()),
                        vtype,
                    },
                )
            }
            None => match key.delete_value(name) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error),
            },
        };
        result.map_err(|error| format!("cannot write the Windows proxy setting {name}: {error}"))
    }

    fn write_item(key: &RegKey, index: usize, value: Option<&RegistryValue>) -> Result<(), String> {
        write_value(key, FIELDS[index], value)
    }

    fn notify() {
        unsafe {
            InternetSetOptionA(
                std::ptr::null(),
                INTERNET_OPTION_SETTINGS_CHANGED,
                std::ptr::null(),
                0,
            );
            InternetSetOptionA(
                std::ptr::null(),
                INTERNET_OPTION_REFRESH,
                std::ptr::null(),
                0,
            );
        }
    }

    fn write_state(state: &WindowsState) -> Result<(), String> {
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(KEY, KEY_READ | KEY_SET_VALUE)
            .map_err(|error| format!("cannot write the Windows proxy settings: {error}"))?;
        write_value(&key, "ProxyEnable", state.proxy_enable.as_ref())?;
        write_value(&key, "ProxyServer", state.proxy_server.as_ref())?;
        write_value(&key, "ProxyOverride", state.proxy_override.as_ref())?;
        notify();
        Ok(())
    }

    fn dword(value: u32) -> RegistryValue {
        RegistryValue {
            kind: 4,
            data: value.to_le_bytes().to_vec(),
        }
    }

    fn text(value: &str) -> RegistryValue {
        let mut data = Vec::new();
        for unit in value.encode_utf16().chain(std::iter::once(0)) {
            data.extend_from_slice(&unit.to_le_bytes());
        }
        RegistryValue { kind: 1, data }
    }

    fn desired(port: u16, bypass: &[String]) -> WindowsState {
        let domains: Vec<&str> = bypass
            .iter()
            .map(|domain| domain.trim())
            .filter(|domain| !domain.is_empty())
            .collect();
        WindowsState {
            proxy_enable: Some(dword(1)),
            proxy_server: Some(text(&format!("127.0.0.1:{port}"))),
            proxy_override: Some(text(&domains.join(";"))),
        }
    }

    pub fn prepare(port: u16, bypass: &[String]) -> Result<Saved, String> {
        let before = read_state()?;
        let after = desired(port, bypass);
        Ok(Saved {
            windows: Some(WindowsSaved { before, after }),
            ..Saved::default()
        })
    }

    pub fn apply(saved: &Saved) -> Result<(), String> {
        let Some(windows) = &saved.windows else {
            return Ok(());
        };
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(KEY, KEY_READ | KEY_SET_VALUE)
            .map_err(|error| format!("cannot write the Windows proxy settings: {error}"))?;
        let mut current = read_state()?;
        windows_apply_with(&mut current, &windows.after, |index, value| {
            write_item(&key, index, value)
        })?;
        notify();
        let actual = read_state()?;
        if actual != windows.after {
            return Err("the Windows proxy settings did not change as requested".into());
        }
        Ok(())
    }

    pub fn restore(saved: &Saved) -> Result<(), String> {
        if let Some(windows) = &saved.windows {
            let current = read_state()?;
            let plan = windows_restore_plan(&current, windows);
            let items = [
                (plan.proxy_enable, windows.before.proxy_enable.as_ref()),
                (plan.proxy_server, windows.before.proxy_server.as_ref()),
                (plan.proxy_override, windows.before.proxy_override.as_ref()),
            ];
            if !items.iter().any(|(needed, _)| *needed) {
                return Ok(());
            }
            let key = RegKey::predef(HKEY_CURRENT_USER)
                .open_subkey_with_flags(KEY, KEY_READ | KEY_SET_VALUE)
                .map_err(|error| format!("cannot write the Windows proxy settings: {error}"))?;
            let mut errors = Vec::new();
            for (index, (needed, value)) in items.into_iter().enumerate() {
                if needed {
                    if let Err(error) = write_item(&key, index, value) {
                        errors.push(error);
                    }
                }
            }
            if errors.is_empty() {
                notify();
                Ok(())
            } else {
                Err(errors.join("; "))
            }
        } else {
            super::restore_legacy(saved)
        }
    }

    pub fn restore_port(port: u16) -> Result<(), String> {
        let mut current = read_state()?;
        if windows_points_at(&current, port) {
            current.proxy_enable = Some(dword(0));
            write_state(&current)?;
        }
        Ok(())
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    use super::Saved;

    pub fn prepare(_port: u16, _bypass: &[String]) -> Result<Saved, String> {
        Ok(Saved::default())
    }

    pub fn apply(_saved: &Saved) -> Result<(), String> {
        Ok(())
    }

    pub fn restore(_saved: &Saved) -> Result<(), String> {
        Ok(())
    }

    pub fn restore_port(_port: u16) -> Result<(), String> {
        Ok(())
    }
}

pub use imp::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn sz(value: &str) -> RegistryValue {
        let mut data = Vec::new();
        for unit in value.encode_utf16().chain(std::iter::once(0)) {
            data.extend_from_slice(&unit.to_le_bytes());
        }
        RegistryValue { kind: 1, data }
    }

    fn dw(value: u32) -> RegistryValue {
        RegistryValue {
            kind: 4,
            data: value.to_le_bytes().to_vec(),
        }
    }

    #[test]
    fn windows_snapshot_keeps_registry_formats_it_cannot_parse() {
        let split = WindowsState {
            proxy_enable: Some(dw(1)),
            proxy_server: Some(sz("http=127.0.0.1:7890;https=127.0.0.1:7890")),
            proxy_override: None,
        };
        assert_eq!(windows_proxy_kind(&split), WindowsProxyKind::Different);
        assert_eq!(
            registry_string(split.proxy_server.as_ref().unwrap()).as_deref(),
            Some("http=127.0.0.1:7890;https=127.0.0.1:7890")
        );
        assert_eq!(
            windows_proxy_kind(&WindowsState::default()),
            WindowsProxyKind::Missing
        );
        assert_eq!(
            windows_proxy_kind(&WindowsState {
                proxy_enable: Some(dw(1)),
                proxy_server: Some(sz("127.0.0.1:7890")),
                proxy_override: None,
            }),
            WindowsProxyKind::Standard
        );
    }

    #[test]
    fn windows_restore_reverts_each_value_only_while_it_matches() {
        let before = WindowsState {
            proxy_enable: Some(dw(0)),
            proxy_server: None,
            proxy_override: Some(sz("localhost")),
        };
        let after = WindowsState {
            proxy_enable: Some(dw(1)),
            proxy_server: Some(sz("127.0.0.1:7890")),
            proxy_override: Some(sz("localhost;127.*")),
        };
        let saved = WindowsSaved {
            before: before.clone(),
            after: after.clone(),
        };
        let changed = WindowsState {
            proxy_override: Some(sz("localhost")),
            ..after.clone()
        };
        assert_eq!(
            windows_restore_plan(&changed, &saved),
            WindowsRestorePlan {
                proxy_enable: true,
                proxy_server: true,
                proxy_override: false,
            }
        );
        let manual = WindowsState {
            proxy_enable: Some(dw(0)),
            proxy_server: None,
            proxy_override: Some(sz("manual")),
        };
        assert_eq!(
            windows_restore_plan(&manual, &saved),
            WindowsRestorePlan::default()
        );
        assert!(!windows_points_at(&after, 1));
        assert!(windows_points_at(&after, 7890));
    }

    #[test]
    fn windows_apply_retries_after_the_third_write_fails() {
        let before = WindowsState {
            proxy_enable: Some(dw(0)),
            proxy_server: None,
            proxy_override: Some(sz("localhost")),
        };
        let after = WindowsState {
            proxy_enable: Some(dw(1)),
            proxy_server: Some(sz("127.0.0.1:7890")),
            proxy_override: Some(sz("localhost;127.*")),
        };
        let saved = WindowsSaved {
            before: before.clone(),
            after: after.clone(),
        };
        let mut current = before.clone();
        let mut writes = Vec::new();
        let error = windows_apply_with(&mut current, &after, |index, value| {
            writes.push(index);
            assert!(value.is_some());
            if index == 2 {
                return Err(format!("write {index} failed"));
            }
            Ok(())
        })
        .unwrap_err();
        assert_eq!(error, "write 2 failed");
        assert_eq!(writes, vec![0, 1, 2]);
        assert_eq!(current.proxy_enable, after.proxy_enable);
        assert_eq!(current.proxy_server, after.proxy_server);
        assert_eq!(current.proxy_override, before.proxy_override);
        let plan = windows_restore_plan(&current, &saved);
        assert!(plan.proxy_enable && plan.proxy_server && !plan.proxy_override);
        current.proxy_enable = before.proxy_enable.clone();
        current.proxy_server = before.proxy_server.clone();
        assert_eq!(
            windows_restore_plan(&current, &saved),
            WindowsRestorePlan::default()
        );
    }

    #[test]
    fn mac_restore_plan_is_per_service_protocol_and_bypass() {
        assert_eq!(MacProtocol::Http.name(), "http");
        assert_eq!(MacProtocol::Https.name(), "https");
        assert_eq!(MacProtocol::Socks.name(), "socks");
        let on = ProtocolState {
            enabled: true,
            host: "127.0.0.1".into(),
            port: 7890,
        };
        let off = ProtocolState {
            enabled: false,
            host: String::new(),
            port: 0,
        };
        let before = ServiceState {
            name: "Wi-Fi".into(),
            http: off.clone(),
            https: off.clone(),
            socks: off.clone(),
            bypass: vec![],
        };
        let after = ServiceState {
            name: "Wi-Fi".into(),
            http: on.clone(),
            https: on.clone(),
            socks: on.clone(),
            bypass: vec!["localhost".into()],
        };
        let owned = RestoreField {
            write: false,
            owned: true,
        };
        let restore = RestoreField {
            write: true,
            owned: true,
        };
        let mut current = after.clone();
        current.http = before.http.clone();
        current.https = ProtocolState {
            enabled: false,
            host: "127.0.0.1".into(),
            port: 7890,
        };
        current.bypass = vec!["manual".into()];
        assert_eq!(
            mac_restore_plan(&current, &before, &after),
            MacRestorePlan {
                http: ProtocolRestorePlan {
                    server: owned,
                    enabled: owned,
                },
                https: ProtocolRestorePlan {
                    server: restore,
                    enabled: owned,
                },
                socks: ProtocolRestorePlan {
                    server: restore,
                    enabled: restore,
                },
                bypass: RestoreField::default(),
            }
        );
        assert_eq!(
            mac_restore_plan(&after, &before, &after),
            MacRestorePlan {
                http: ProtocolRestorePlan {
                    server: restore,
                    enabled: restore,
                },
                https: ProtocolRestorePlan {
                    server: restore,
                    enabled: restore,
                },
                socks: ProtocolRestorePlan {
                    server: restore,
                    enabled: restore,
                },
                bypass: restore,
            }
        );
        assert_ne!(before, after);
    }

    #[test]
    fn mac_restore_retries_after_a_partial_networksetup_failure() {
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        fn slot(state: &mut ServiceState, protocol: MacProtocol) -> &mut ProtocolState {
            match protocol {
                MacProtocol::Http => &mut state.http,
                MacProtocol::Https => &mut state.https,
                MacProtocol::Socks => &mut state.socks,
            }
        }

        fn attempt(
            shared: &Rc<RefCell<ServiceState>>,
            fail_once: &Cell<bool>,
            before: &ServiceState,
            after: &ServiceState,
        ) -> Result<(), String> {
            let read_shared = Rc::clone(shared);
            let read = move || Ok(Some(read_shared.borrow().clone()));
            let write_shared = Rc::clone(shared);
            let write = move |action: &MacRestoreAction| -> Result<(), String> {
                match action {
                    MacRestoreAction::Server(protocol, value) => {
                        let mut state = write_shared.borrow_mut();
                        let target = slot(&mut state, *protocol);
                        target.host = value.host.clone();
                        target.port = value.port;
                        Ok(())
                    }
                    MacRestoreAction::Enabled(MacProtocol::Http, _) if fail_once.replace(false) => {
                        Err("networksetup -setwebproxystate Wi-Fi failed: simulated".into())
                    }
                    MacRestoreAction::Enabled(protocol, enabled) => {
                        let mut state = write_shared.borrow_mut();
                        slot(&mut state, *protocol).enabled = *enabled;
                        Ok(())
                    }
                    MacRestoreAction::Bypass(domains) => {
                        write_shared.borrow_mut().bypass = domains.clone();
                        Ok(())
                    }
                }
            };
            mac_restore_service_with(before, after, read, write)
        }

        let off = ProtocolState {
            enabled: false,
            host: "10.0.0.1".into(),
            port: 8080,
        };
        let on = ProtocolState {
            enabled: true,
            host: "127.0.0.1".into(),
            port: 7890,
        };
        let before = ServiceState {
            name: "Wi-Fi".into(),
            http: off.clone(),
            https: off.clone(),
            socks: off.clone(),
            bypass: vec!["localhost".into()],
        };
        let after = ServiceState {
            name: "Wi-Fi".into(),
            http: on.clone(),
            https: on.clone(),
            socks: on.clone(),
            bypass: vec!["corp".into()],
        };
        let shared = Rc::new(RefCell::new(after.clone()));
        let fail_once = Cell::new(true);
        let error = attempt(&shared, &fail_once, &before, &after).unwrap_err();
        assert!(error.contains("simulated"), "{error}");
        assert!(error.contains("did not restore as requested"), "{error}");
        assert_ne!(*shared.borrow(), before);
        assert!(shared.borrow().http.enabled);
        attempt(&shared, &fail_once, &before, &after).unwrap();
        assert_eq!(*shared.borrow(), before);
    }

    #[test]
    fn networksetup_output_keeps_each_protocol_separate() {
        let http = "Enabled: Yes\nServer: 127.0.0.1\nPort: 7890\nAuthenticated Proxy Enabled: 0\n";
        let https = "Enabled: No\nServer: \nPort: 0\nAuthenticated Proxy Enabled: 0\n";
        assert_eq!(
            parse_proxy_output(http),
            Some(ProtocolState {
                enabled: true,
                host: "127.0.0.1".into(),
                port: 7890
            })
        );
        assert_eq!(
            parse_proxy_output(https),
            Some(ProtocolState {
                enabled: false,
                host: String::new(),
                port: 0
            })
        );
        assert_eq!(
            parse_services(
                "An asterisk (*) denotes that a network service is disabled.\nWi-Fi\n*Bluetooth PAN\n"
            ),
            vec!["Wi-Fi", "Bluetooth PAN"]
        );
        assert_eq!(
            parse_bypass_output("There aren't any bypass domains set on Wi-Fi.\n"),
            Vec::<String>::new()
        );
        assert_eq!(
            parse_bypass_output("localhost\n*.local\n"),
            vec!["localhost", "*.local"]
        );
    }

    #[test]
    fn mac_snapshot_records_only_services_it_changes() {
        let on = ProtocolState {
            enabled: true,
            host: "127.0.0.1".into(),
            port: 7890,
        };
        let already = ServiceState {
            name: "Wi-Fi".into(),
            http: on.clone(),
            https: on.clone(),
            socks: on.clone(),
            bypass: vec!["localhost".into()],
        };
        let off = ProtocolState {
            enabled: false,
            host: String::new(),
            port: 0,
        };
        let changed = ServiceState {
            name: "USB LAN".into(),
            http: off.clone(),
            https: off.clone(),
            socks: off.clone(),
            bypass: vec![],
        };
        let mut snapshot = mac_snapshot(
            vec![already, changed.clone()],
            7890,
            &["localhost".into(), "  ".into()],
        );
        assert_eq!(snapshot.before, vec![changed]);
        assert_eq!(snapshot.after.len(), 1);
        assert_eq!(snapshot.after[0].name, "USB LAN");
        assert_eq!(snapshot.after[0].bypass, vec!["localhost"]);
        let mut added = snapshot.after[0].clone();
        added.name = "Thunderbolt".into();
        snapshot.after.push(added);
        let targets = mac_restore_targets(&snapshot);
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].0.name, "USB LAN");
        assert_eq!(targets[0].1.name, "USB LAN");
    }

    #[test]
    fn missing_network_services_are_recognized_and_ignored() {
        assert!(service_missing(
            "networksetup -getwebproxy Wi-Fi failed: Wi-Fi is not a network service."
        ));
        assert!(service_missing(
            "networksetup -getwebproxy Wi-Fi failed: no such service"
        ));
        assert!(!service_missing(
            "networksetup -getwebproxy Wi-Fi failed: the server timed out"
        ));
    }

    #[test]
    fn legacy_restore_reverts_only_the_value_it_wrote() {
        let before = State {
            enable: false,
            host: String::new(),
            port: 0,
            bypass: String::new(),
        };
        let after = State {
            enable: true,
            host: "127.0.0.1".into(),
            port: 7890,
            bypass: String::new(),
        };
        let saved = Saved {
            before: Some(before.clone()),
            after: Some(after.clone()),
            ..Saved::default()
        };
        assert_eq!(legacy_restore_target(&after, &saved), Some(before.clone()));
        assert_eq!(legacy_restore_target(&before, &saved), None);
        let current = State {
            enable: true,
            host: "127.0.0.1".into(),
            port: 8080,
            bypass: String::new(),
        };
        assert_eq!(legacy_restore_target(&current, &saved), None);
    }

    #[test]
    fn old_saved_proxy_records_still_load() {
        let saved: Saved = serde_json::from_str(
            r#"{"before":{"enable":false,"host":"","port":0,"bypass":""},"after":{"enable":true,"host":"127.0.0.1","port":7890,"bypass":""}}"#,
        )
        .unwrap();
        assert!(saved.mac.is_none() && saved.windows.is_none());
        assert!(saved.before.is_some() && saved.after.is_some());
    }
}
