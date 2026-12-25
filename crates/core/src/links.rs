//! Node names of share links as mihomo's `ConvertsV2Ray` gives them, and renaming a node inside its link.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};

use crate::util;

/// Each link's node name in order, with mihomo's `-01` suffixes for repeats; `None` for links mihomo skips.
pub fn names(links: &[String]) -> Vec<Option<String>> {
    let mut seen: HashMap<String, u32> = HashMap::new();
    links
        .iter()
        .map(|link| {
            let name = base_name(link)?;
            Some(match seen.get_mut(&name) {
                Some(index) => {
                    *index += 1;
                    format!("{name}-{:02}", *index)
                }
                None => {
                    seen.insert(name.clone(), 0);
                    name
                }
            })
        })
        .collect()
}

pub fn scheme(link: &str) -> String {
    link.split_once("://")
        .map_or_else(String::new, |(scheme, _)| scheme.to_ascii_lowercase())
}

fn base_name(link: &str) -> Option<String> {
    let (_, body) = link.split_once("://")?;
    match scheme(link).as_str() {
        "vmess" => match decode(body) {
            Some(json) => serde_json::from_slice::<serde_json::Value>(&json)
                .ok()?
                .get("ps")?
                .as_str()
                .map(str::to_owned),
            None => Some(fragment(link)),
        },
        "ssr" => {
            let text = String::from_utf8(decode(body)?).ok()?;
            let (_, query) = text.split_once("/?")?;
            let remarks = query
                .split('&')
                .find_map(|pair| pair.strip_prefix("remarks="))
                .unwrap_or_default();
            Some(
                URL_SAFE_NO_PAD
                    .decode(remarks.replace('+', "-").replace('/', "_"))
                    .ok()
                    .and_then(|bytes| String::from_utf8(bytes).ok())
                    .unwrap_or_default(),
            )
        }
        "socks" | "socks5" | "socks5h" | "http" | "https" | "anytls" => {
            let (host, port) = host_port(body)?;
            let name = fragment(link);
            Some(if name.is_empty() {
                format!("{host}:{port}")
            } else {
                name
            })
        }
        "tsubasa" => tsubasa_name(link),
        "vless" | "trojan" | "ss" | "tuic" | "hysteria" => Some(fragment(link)),
        "hysteria2" | "hy2" | "hysteria2+realm" | "hy2+realm" => hysteria2_name(link),
        _ => None,
    }
}

/// The link naming its node `name`; `None` for kinds whose name this cannot rewrite.
pub fn renamed(link: &str, name: &str) -> Option<String> {
    let (scheme_text, body) = link.split_once("://")?;
    match scheme(link).as_str() {
        "vmess" if decode(body).is_some() => {
            let mut value: serde_json::Value = serde_json::from_slice(&decode(body)?).ok()?;
            value.as_object_mut()?.insert("ps".into(), name.into());
            Some(format!(
                "{scheme_text}://{}",
                STANDARD.encode(value.to_string())
            ))
        }
        "ssr" => {
            let text = String::from_utf8(decode(body)?).ok()?;
            let (head, query) = text.split_once("/?")?;
            let mut params: Vec<String> = query
                .split('&')
                .filter(|pair| !pair.is_empty() && !pair.starts_with("remarks="))
                .map(str::to_owned)
                .collect();
            params.push(format!("remarks={}", URL_SAFE_NO_PAD.encode(name)));
            let text = format!("{head}/?{}", params.join("&"));
            Some(format!("{scheme_text}://{}", URL_SAFE_NO_PAD.encode(text)))
        }
        _ if base_name(link).is_some() => {
            let base = link.split_once('#').map_or(link, |(base, _)| base);
            Some(format!("{base}#{}", util::encode_component(name)))
        }
        _ => None,
    }
}

fn decode(body: &str) -> Option<Vec<u8>> {
    let engines = if body.len().is_multiple_of(4) {
        [STANDARD, URL_SAFE]
    } else {
        [STANDARD_NO_PAD, URL_SAFE_NO_PAD]
    };
    engines.iter().find_map(|engine| engine.decode(body).ok())
}

fn fragment(link: &str) -> String {
    let Some((_, raw)) = link.split_once('#') else {
        return String::new();
    };
    percent_decode(raw).unwrap_or_else(|| raw.to_owned())
}

fn hysteria2_name(link: &str) -> Option<String> {
    let (hop_link, _) = hysteria2_hop_link(link);
    go_url_fragment(&hop_link)
}

/// Mirrors mihomo's `splitHysteria2Ports`, including its rejection of bracketed hosts.
fn hysteria2_hop_link(link: &str) -> (String, String) {
    let Some(scheme_end) = link.find("://") else {
        return (link.to_owned(), String::new());
    };
    let (head, rest) = link.split_at(scheme_end + 3);
    let tail_start = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (auth, tail) = rest.split_at(tail_start);
    let (userinfo, auth) = match auth.rfind('@') {
        Some(at) => (&auth[..=at], &auth[at + 1..]),
        None => ("", auth),
    };
    if auth.contains(']') {
        return (link.to_owned(), String::new());
    }
    let Some(colon) = auth.rfind(':') else {
        return (link.to_owned(), String::new());
    };
    let (host, port_text) = auth.split_at(colon);
    let ports = &port_text[1..];
    if !ports.contains([',', '-']) {
        return (link.to_owned(), String::new());
    }
    let first = &ports[..ports.find([',', '-']).unwrap_or(ports.len())];
    if first.is_empty() {
        return (link.to_owned(), String::new());
    }
    (
        format!("{head}{userinfo}{host}:{first}{tail}"),
        ports.to_owned(),
    )
}

/// Go's `url.Parse`: validates the parts it rejects and returns the decoded fragment.
fn go_url_fragment(raw_url: &str) -> Option<String> {
    let (before, fragment) = match raw_url.split_once('#') {
        Some((before, fragment)) => (before, Some(fragment)),
        None => (raw_url, None),
    };
    if before.bytes().any(|byte| byte < b' ' || byte == 0x7f) {
        return None;
    }
    let (_, rest) = before.split_once(':')?;
    let rest = rest.split_once('?').map_or(rest, |(rest, _)| rest);
    let rest = rest.strip_prefix("//")?;
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority, Some(path)),
        None => (rest, None),
    };
    go_validate_authority(authority)?;
    if let Some(path) = path {
        go_percent_decode(path)?;
    }
    match fragment {
        Some(raw) if !raw.is_empty() => {
            let bytes = go_percent_decode(raw)?;
            Some(String::from_utf8_lossy(&bytes).into_owned())
        }
        _ => Some(String::new()),
    }
}

fn go_validate_authority(authority: &str) -> Option<()> {
    if let Some(at) = authority.rfind('@') {
        let (userinfo, host) = authority.split_at(at);
        if !userinfo.bytes().all(go_userinfo_char) {
            return None;
        }
        match userinfo.split_once(':') {
            Some((username, password)) => {
                go_percent_decode(username)?;
                go_percent_decode(password)?;
            }
            None => {
                go_percent_decode(userinfo)?;
            }
        }
        go_validate_host(&host[1..])
    } else {
        go_validate_host(authority)
    }
}

fn go_userinfo_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'-' | b'.'
                | b'_'
                | b':'
                | b'~'
                | b'!'
                | b'$'
                | b'&'
                | b'\''
                | b'('
                | b')'
                | b'*'
                | b'+'
                | b','
                | b';'
                | b'='
                | b'%'
                | b'@'
        )
}

fn go_validate_host(host: &str) -> Option<()> {
    match host.rfind('[') {
        Some(0) => {
            let close = host.rfind(']')?;
            if !go_valid_optional_port(&host[close + 1..]) {
                return None;
            }
            let hostname = &host[1..close];
            let decoded = match hostname.find("%25") {
                Some(index) => {
                    let mut host_part = go_unescape_url(&hostname[..index], false)?;
                    host_part.extend(go_unescape_url(&hostname[index..], true)?);
                    host_part
                }
                None => go_unescape_url(hostname, false)?,
            };
            go_ipv6(&decoded)
        }
        Some(_) => None,
        None => {
            if let Some(colon) = host.rfind(':')
                && !go_valid_optional_port(&host[colon..])
            {
                return None;
            }
            go_unescape_url(host, false).map(|_| ())
        }
    }
}

fn go_ipv6(bytes: &[u8]) -> Option<()> {
    let text = String::from_utf8_lossy(bytes);
    let (address, zone) = match text.split_once('%') {
        Some((address, zone)) => (address, Some(zone)),
        None => (text.as_ref(), None),
    };
    if zone.is_some_and(|zone| zone.is_empty() || zone.contains('%')) {
        return None;
    }
    address.parse::<Ipv6Addr>().ok()?;
    Some(())
}

fn go_valid_optional_port(port: &str) -> bool {
    port.is_empty()
        || port
            .strip_prefix(':')
            .is_some_and(|digits| digits.bytes().all(|byte| byte.is_ascii_digit()))
}

fn go_unescape_url(text: &str, zone: bool) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = go_hex(*bytes.get(index + 1)?)?;
            let low = go_hex(*bytes.get(index + 2)?)?;
            let value = (high << 4) | low;
            let is_percent = &bytes[index..index + 3] == b"%25";
            if zone {
                if !is_percent && value != b' ' && !go_host_char_allowed(value) {
                    return None;
                }
            } else if value < 0x80 && !is_percent {
                return None;
            }
            out.push(value);
            index += 3;
        } else {
            if bytes[index] < 0x80 && !go_host_char_allowed(bytes[index]) {
                return None;
            }
            out.push(bytes[index]);
            index += 1;
        }
    }
    Some(out)
}

fn go_host_char_allowed(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'-' | b'_'
                | b'.'
                | b'~'
                | b'!'
                | b'$'
                | b'&'
                | b'\''
                | b'('
                | b')'
                | b'*'
                | b'+'
                | b','
                | b';'
                | b'='
                | b':'
                | b'['
                | b']'
                | b'<'
                | b'>'
                | b'"'
        )
}

fn go_hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn go_percent_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = go_hex(*bytes.get(index + 1)?)?;
            let low = go_hex(*bytes.get(index + 2)?)?;
            out.push((high << 4) | low);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    Some(out)
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = text.get(index + 1..index + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn host_port(body: &str) -> Option<(String, String)> {
    let authority = body.split(['/', '?', '#']).next()?;
    let address = authority
        .rsplit_once('@')
        .map_or(authority, |(_, address)| address);
    let (host, port) = match address.strip_prefix('[') {
        Some(rest) => {
            let (host, port) = rest.split_once("]:")?;
            (host, port)
        }
        None => address.rsplit_once(':')?,
    };
    (!host.is_empty() && !port.is_empty()).then(|| (host.to_owned(), port.to_owned()))
}

const TSUBASA_QUERY_KEYS: &[&str] = &[
    "transport",
    "tcp-port",
    "paths",
    "window",
    "stream-window",
    "conn-window",
    "policy",
    "failover",
    "sni",
    "insecure",
    "look",
    "obfs",
    "obfs-prefix",
    "fec",
    "fec-gen",
    "fec-min",
    "fec-max",
    "fec-target",
    "fec-harq",
    "cc",
    "cc-compete",
    "tail-repair",
    "streams-tcp",
    "streams-udp",
    "udp",
    "mtu",
    "max-wire",
    "keepalive",
    "handshake-timeout",
    "reorder",
    "reorder-depth",
    "reorder-hold",
    "report",
    "autotune",
    "calibrate",
    "pmtu",
    "ip",
    "ipv6",
    "remote-dns-resolve",
    "dns",
    "via",
];

const TSUBASA_WINDOW_MAX: i64 = 512 << 20;

/// Query parameters a tsubasa link carries that mihomo's converter ignores; only names, never values.
#[allow(dead_code)]
pub fn ignored_parameters(link: &str) -> Vec<String> {
    if scheme(link) != "tsubasa" {
        return Vec::new();
    }
    let Some(query) = tsubasa_query(link) else {
        return Vec::new();
    };
    let mut names: Vec<String> = query
        .iter()
        .filter(|(key, _)| !TSUBASA_QUERY_KEYS.contains(&key.as_str()))
        .map(|(key, _)| key.clone())
        .collect();
    names.sort();
    names.dedup();
    names
}

fn tsubasa_name(link: &str) -> Option<String> {
    let (_, body) = link.split_once("://")?;
    if !valid_percent_escapes(body) {
        return None;
    }
    let (host, port) = host_port(body)?;
    let port = port.parse::<i64>().ok()?;
    if !(1..=0xffff).contains(&port) || !tsubasa_has_credentials(body) {
        return None;
    }
    let query = tsubasa_query(link)?;
    if tsubasa_has_empty(&query) {
        return None;
    }

    let transport = query_get(&query, "transport").trim().to_lowercase();
    if !matches!(
        transport.as_str(),
        "" | "udp" | "tcp" | "auto" | "faketcp" | "faketcp-auto"
    ) {
        return None;
    }
    let transport = if transport.is_empty() {
        "udp"
    } else {
        transport.as_str()
    };

    let look_raw = query_get(&query, "look").trim().to_lowercase();
    let look = match look_raw.as_str() {
        "" | "none" => "",
        "quic" | "tls" => look_raw.as_str(),
        _ => return None,
    };
    let via = query_get(&query, "via");
    if !via.is_empty() && matches!(transport, "tcp" | "auto") {
        return None;
    }

    let obfs_raw = query_get(&query, "obfs").trim().to_lowercase();
    let prefix_raw = query_get(&query, "obfs-prefix").trim().to_lowercase();
    if !matches!(prefix_raw.as_str(), "" | "none" | "tls" | "quic" | "dtls") {
        return None;
    }
    let obfs_enabled = match obfs_raw.as_str() {
        "" | "none" | "false" | "0" => false,
        "tls" | "quic" | "dtls" => {
            if prefix_raw == "none" || (!prefix_raw.is_empty() && prefix_raw != obfs_raw) {
                return None;
            }
            true
        }
        "plain" | "true" | "1" => true,
        _ => return None,
    };
    if !look.is_empty() {
        if query_get(&query, "sni").trim().is_empty() || obfs_enabled {
            return None;
        }
        let want = match transport {
            "udp" | "auto" | "faketcp-auto" => "quic",
            "tcp" | "faketcp" => "tls",
            _ => "",
        };
        if look != want {
            return None;
        }
    }

    let policy = query_get(&query, "policy").trim().to_lowercase();
    if !matches!(
        policy.as_str(),
        "" | "auto" | "padup" | "pad-up" | "pad" | "split"
    ) {
        return None;
    }
    if !tsubasa_bound(&query, "tcp-port", 1, 0xffff)
        || !tsubasa_bound(&query, "paths", 1, i64::MAX)
        || !tsubasa_bound(&query, "reorder-hold", 0, i64::MAX)
        || !tsubasa_bound(&query, "failover", 1, i64::MAX)
        || !tsubasa_bound(&query, "mtu", 0, 0xffff)
        || !tsubasa_bound(&query, "max-wire", 1, 0xffff)
        || !tsubasa_bound(&query, "keepalive", 0, 1 << 20)
        || !tsubasa_bound(&query, "reorder-depth", 0, 1 << 20)
        || !tsubasa_bound(&query, "fec-gen", 0, 1 << 20)
        || !tsubasa_bound(&query, "fec-min", 0, 1 << 20)
        || !tsubasa_bound(&query, "fec-max", 0, 1 << 20)
        || !tsubasa_bound(&query, "handshake-timeout", 0, 1 << 20)
        || !tsubasa_bound(&query, "report", 0, 1 << 20)
        || !tsubasa_bound(&query, "autotune", 0, 1 << 20)
    {
        return None;
    }
    if !tsubasa_window_ok(query_get(&query, "stream-window"))
        || !tsubasa_window_ok(query_get(&query, "conn-window"))
        || !tsubasa_target_ok(query_get(&query, "fec-target"))
    {
        return None;
    }
    for key in [
        "calibrate",
        "pmtu",
        "reorder",
        "fec-harq",
        "tail-repair",
        "udp",
        "cc",
        "cc-compete",
        "remote-dns-resolve",
        "insecure",
        "fec",
    ] {
        if !tsubasa_toggle_ok(query_get(&query, key)) {
            return None;
        }
    }
    if !tsubasa_toggle_ok(query_get(&query, "streams-tcp"))
        || !tsubasa_toggle_ok(query_get(&query, "streams-udp"))
        || !tsubasa_ips_ok(
            query_get(&query, "ip").trim(),
            query_get(&query, "ipv6").trim(),
        )
    {
        return None;
    }
    for (key, value) in &query {
        if key == "dns" && value.split(',').any(|part| part.trim().is_empty()) {
            return None;
        }
    }

    let name = fragment(link);
    Some(if name.is_empty() {
        format!("{host}:{port}")
    } else {
        name
    })
}

fn valid_percent_escapes(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len()
                || !bytes[index + 1].is_ascii_hexdigit()
                || !bytes[index + 2].is_ascii_hexdigit()
            {
                return false;
            }
            index += 3;
        } else {
            index += 1;
        }
    }
    true
}

fn tsubasa_has_credentials(body: &str) -> bool {
    let authority = body.split(['/', '?', '#']).next().unwrap_or_default();
    let Some((userinfo, _)) = authority.rsplit_once('@') else {
        return false;
    };
    let (user, password) = match userinfo.split_once(':') {
        Some((user, password)) => (user, Some(password)),
        None => (userinfo, None),
    };
    let Some(user) = percent_decode(user) else {
        return false;
    };
    match password {
        Some(password) => percent_decode(password).is_some(),
        None => !user.is_empty(),
    }
}

fn tsubasa_query(link: &str) -> Option<Vec<(String, String)>> {
    let before_fragment = link.split_once('#').map_or(link, |(before, _)| before);
    let raw = before_fragment
        .split_once('?')
        .map_or("", |(_, query)| query);
    if raw.contains(';') {
        return None;
    }
    let mut query = Vec::new();
    for pair in raw.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        query.push((query_decode(key)?, query_decode(value)?));
    }
    Some(query)
}

fn query_decode(text: &str) -> Option<String> {
    let replaced = text.replace('+', " ");
    percent_decode(&replaced)
}

fn query_get<'a>(query: &'a [(String, String)], key: &str) -> &'a str {
    query
        .iter()
        .find_map(|(name, value)| (name == key).then_some(value.as_str()))
        .unwrap_or("")
}

fn query_has(query: &[(String, String)], key: &str) -> bool {
    query.iter().any(|(name, _)| name == key)
}

fn tsubasa_has_empty(query: &[(String, String)]) -> bool {
    query.iter().any(|(key, value)| {
        if key == "via" {
            value.is_empty()
        } else {
            TSUBASA_QUERY_KEYS.contains(&key.as_str()) && value.trim().is_empty()
        }
    })
}

fn tsubasa_bound(query: &[(String, String)], key: &str, min: i64, max: i64) -> bool {
    if !query_has(query, key) {
        return true;
    }
    query_get(query, key)
        .trim()
        .parse::<i64>()
        .is_ok_and(|value| (min..=max).contains(&value))
}

fn tsubasa_window_ok(raw: &str) -> bool {
    let raw = raw.trim();
    if raw.is_empty() {
        return true;
    }
    let (number, shift) = match raw.as_bytes().last() {
        Some(b'k' | b'K') => (&raw[..raw.len() - 1], 10),
        Some(b'm' | b'M') => (&raw[..raw.len() - 1], 20),
        Some(b'g' | b'G') => (&raw[..raw.len() - 1], 30),
        _ => (raw, 0),
    };
    let Ok(number) = number.parse::<i64>() else {
        return false;
    };
    if number < 0 || (shift > 0 && number > TSUBASA_WINDOW_MAX >> shift) {
        return false;
    }
    let value = number << shift;
    value == 0 || (8..=TSUBASA_WINDOW_MAX).contains(&value)
}

fn tsubasa_target_ok(raw: &str) -> bool {
    let raw = raw.trim();
    raw.is_empty()
        || raw
            .parse::<f64>()
            .is_ok_and(|value| !value.is_nan() && (0.0..1.0).contains(&value))
}

fn tsubasa_toggle_ok(raw: &str) -> bool {
    matches!(
        raw.trim().to_lowercase().as_str(),
        "" | "1" | "true" | "0" | "false"
    )
}

fn tsubasa_addr(raw: &str) -> Option<IpAddr> {
    let (address, prefix) = match raw.split_once('/') {
        Some((address, prefix)) => (address, Some(prefix)),
        None => (raw, None),
    };
    let address = address.parse::<IpAddr>().ok()?;
    if let Some(prefix) = prefix {
        let bits = prefix.parse::<u8>().ok()?;
        let max = if address.is_ipv4() { 32 } else { 128 };
        if bits > max {
            return None;
        }
    }
    Some(match address {
        IpAddr::V6(address) => address
            .to_ipv4_mapped()
            .map_or(IpAddr::V6(address), IpAddr::V4),
        address => address,
    })
}

fn tsubasa_ips_ok(raw_ip: &str, raw_ipv6: &str) -> bool {
    let mut has_v4 = false;
    let mut has_v6 = false;
    if !raw_ip.is_empty() {
        for part in raw_ip.split(',') {
            let part = part.trim();
            let Some(address) = tsubasa_addr(part) else {
                return false;
            };
            if address.is_ipv4() {
                if has_v4 {
                    return false;
                }
                has_v4 = true;
            } else {
                if has_v6 {
                    return false;
                }
                has_v6 = true;
            }
        }
    }
    raw_ipv6.is_empty()
        || (!has_v6 && tsubasa_addr(raw_ipv6).is_some_and(|address| address.is_ipv6()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vmess(name: &str) -> String {
        let json =
            serde_json::json!({ "v": "2", "ps": name, "add": "1.2.3.4", "port": "443", "id": "u" });
        format!("vmess://{}", STANDARD.encode(json.to_string()))
    }

    #[test]
    fn names_follow_mihomo() {
        let ssr_text = format!(
            "1.2.3.4:443:origin:aes-256-cfb:plain:{}/?remarks={}",
            URL_SAFE_NO_PAD.encode("p"),
            URL_SAFE_NO_PAD.encode("东京")
        );
        let links: Vec<String> = vec![
            "ss://YWVzLTEyOC1nY206cA@1.2.3.4:1#Tokyo%2001".into(),
            "trojan://p@1.2.3.4:443#Tokyo%2001".into(),
            vmess("Tokyo 01"),
            "vless://u@host:443?security=tls#".into(),
            "socks5://user:pass@[::1]:1080".into(),
            "tsubasa://pw@example.com:15300?obfs=tls#Tokyo%2001".into(),
            "tsubasa://pw@1.2.3.4:15300".into(),
            "tsubasa://pw@[::1]:15300".into(),
            format!("ssr://{}", URL_SAFE_NO_PAD.encode(ssr_text)),
            "wireguard://whatever#w".into(),
        ];
        assert_eq!(
            names(&links),
            [
                Some("Tokyo 01".into()),
                Some("Tokyo 01-01".into()),
                Some("Tokyo 01-02".into()),
                Some(String::new()),
                Some("::1:1080".into()),
                Some("Tokyo 01-03".into()),
                Some("1.2.3.4:15300".into()),
                Some("::1:15300".into()),
                Some("东京".into()),
                None,
            ]
        );
    }

    #[test]
    fn renaming_rewrites_the_name_where_each_kind_keeps_it() {
        for link in [
            "ss://YWVzLTEyOC1nY206cA@1.2.3.4:1#old".to_owned(),
            "hysteria2://p@1.2.3.4:443?sni=a".to_owned(),
            "tsubasa://pw@1.2.3.4:15300?obfs=tls#old".to_owned(),
            vmess("old"),
            format!(
                "ssr://{}",
                URL_SAFE_NO_PAD.encode(format!(
                    "h:1:o:m:p:{}/?remarks=b2xk&group=Zw",
                    URL_SAFE_NO_PAD.encode("x")
                ))
            ),
        ] {
            let renamed = renamed(&link, "新 #1").unwrap();
            assert_eq!(names(&[renamed]), [Some("新 #1".to_owned())], "{link}");
        }
        assert_eq!(renamed("wireguard://x#w", "n"), None);
    }

    #[test]
    fn shared_fixture_matches_mihomo_names() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../tests/tsubasa_share_links.json")).unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let id = case["id"].as_str().unwrap();
            let links: Vec<String> = case["links"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_str().unwrap().to_owned())
                .collect();
            let expected: Vec<Option<String>> = case["names"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_str().map(str::to_owned))
                .collect();
            assert_eq!(names(&links), expected, "{id}");
        }
    }

    #[test]
    fn ignored_parameters_name_only_what_the_converter_does_not_read() {
        let link = "tsubasa://pw@example.com:15300?faketcp=443&pq=0&hop=1000-2000&transport=udp#A";
        assert_eq!(ignored_parameters(link), ["faketcp", "hop", "pq"]);
        assert!(ignored_parameters("trojan://pw@example.com:443#A").is_empty());
        assert!(ignored_parameters("tsubasa://pw@example.com:15300?transport=udp#A").is_empty());
    }
}
