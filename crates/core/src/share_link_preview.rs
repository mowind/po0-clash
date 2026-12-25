//! A read-only, credential-free view of share links as mihomo's `ConvertsV2Ray` reads them.

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use url::Url;

use crate::links;

const MAX_TEXT: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareLinkRisk {
    NoTls,
    SkippedCertCheck,
    NoSni,
    Unparsed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareLinkItem {
    pub index: u32,
    pub valid: bool,
    pub name: String,
    pub scheme: String,
    pub host: String,
    pub port: String,
    pub sni: String,
    pub transport: String,
    pub obfs: String,
    pub look: String,
    pub tls: bool,
    pub risks: Vec<ShareLinkRisk>,
    pub warnings: Vec<String>,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareLinkReview {
    pub items: Vec<ShareLinkItem>,
    pub from_base64: bool,
    pub valid_count: u32,
    pub invalid_count: u32,
}

struct Details {
    host: String,
    port: String,
    sni: String,
    transport: String,
    tls: bool,
    skip_cert_verify: bool,
}

struct ParsedDetails {
    details: Details,
    obfs: String,
    look: String,
}

/// Preview every share-link candidate in `text`, in input order and without credentials.
pub fn preview_share_links(text: &str) -> ShareLinkReview {
    let extracted = crate::profiles::extract_links_with_source(text);
    let links = extracted.links;
    let from_base64 = extracted.from_base64;
    let validity: Vec<bool> = links.iter().map(|link| link_is_valid(link)).collect();
    let valid_links: Vec<String> = links
        .iter()
        .zip(&validity)
        .filter(|(_, valid)| **valid)
        .map(|(link, _)| link.clone())
        .collect();
    let mut valid_names = links::names(&valid_links).into_iter();
    let names: Vec<Option<String>> = links
        .iter()
        .zip(&validity)
        .map(|(link, valid)| {
            if *valid {
                valid_names.next().flatten()
            } else {
                links::names(std::slice::from_ref(link))
                    .into_iter()
                    .next()
                    .flatten()
            }
        })
        .collect();
    let mut items = Vec::with_capacity(links.len());
    let mut valid_count = 0;

    for (index, link) in links.iter().enumerate() {
        let mut item = preview_one(index as u32 + 1, link, names[index].clone());
        if !item.valid {
            item.name.clear();
        }
        if item.valid {
            valid_count += 1;
        }
        items.push(item);
    }

    ShareLinkReview {
        valid_count,
        invalid_count: items.len() as u32 - valid_count,
        items,
        from_base64,
    }
}

/// A link is importable when it has a node name and its scheme's fields parse for preview.
fn link_is_valid(link: &str) -> bool {
    let link = link.to_owned();
    links::names(std::slice::from_ref(&link))[0].is_some() && parse_details(&link).is_ok()
}

pub(crate) fn valid_share_links(text: &str) -> Vec<String> {
    crate::profiles::extract_links(text)
        .into_iter()
        .filter(|link| link_is_valid(link))
        .collect()
}

fn preview_one(index: u32, link: &str, name: Option<String>) -> ShareLinkItem {
    let scheme = links::scheme(link);
    let has_name = name.is_some();
    let mut item = ShareLinkItem {
        index,
        valid: false,
        name: name
            .map(|value| truncate(value, MAX_TEXT))
            .unwrap_or_default(),
        scheme: truncate(scheme, 24),
        host: String::new(),
        port: String::new(),
        sni: String::new(),
        transport: String::new(),
        obfs: String::new(),
        look: String::new(),
        tls: false,
        risks: Vec::new(),
        warnings: Vec::new(),
        error: String::new(),
    };

    let parsed = if has_name {
        parse_details(link)
    } else {
        Err("not a supported share-link scheme".to_owned())
    };
    match parsed {
        Ok(ParsedDetails {
            details,
            obfs,
            look,
        }) => {
            let sni_empty = details.sni.is_empty();
            item.valid = true;
            item.host = truncate(details.host, MAX_TEXT);
            item.port = truncate(details.port, 16);
            item.sni = truncate(details.sni, MAX_TEXT);
            item.transport = truncate(details.transport, 24);
            item.obfs = truncate(obfs, 24);
            item.look = truncate(look, 24);
            item.tls = details.tls;
            if !details.tls {
                item.risks.push(ShareLinkRisk::NoTls);
                item.warnings.push("tls is not enabled".to_owned());
            }
            if details.skip_cert_verify {
                item.risks.push(ShareLinkRisk::SkippedCertCheck);
                item.warnings
                    .push("certificate verification is skipped".to_owned());
            }
            if details.tls && sni_empty {
                item.risks.push(ShareLinkRisk::NoSni);
                item.warnings.push("tls has no sni".to_owned());
            }
        }
        Err(error) => {
            item.valid = false;
            item.risks.push(ShareLinkRisk::Unparsed);
            item.error = error.clone();
            item.warnings.push(error);
        }
    }
    item
}

fn truncate(value: String, max: usize) -> String {
    if value.chars().count() <= max {
        value
    } else {
        value.chars().take(max).collect()
    }
}

fn parse_details(link: &str) -> Result<ParsedDetails, String> {
    let scheme = links::scheme(link);
    let details = match scheme.as_str() {
        "hysteria" => parse_hysteria(link),
        "hysteria2" | "hy2" | "hysteria2+realm" | "hy2+realm" => parse_hysteria2(link),
        "tuic" => parse_tuic(link),
        "trojan" => parse_trojan(link),
        "vless" => parse_vless(link),
        "vmess" => parse_vmess(link),
        "ss" => parse_ss(link),
        "ssr" => parse_ssr(link),
        "socks" | "socks5" | "socks5h" | "http" | "https" => parse_socks_http(link, &scheme),
        "anytls" => parse_anytls(link),
        "tsubasa" => return parse_tsubasa(link),
        _ => Err("not a supported share-link scheme".to_owned()),
    }?;
    Ok(ParsedDetails {
        details,
        obfs: String::new(),
        look: String::new(),
    })
}

fn parse_url(link: &str) -> Result<Url, String> {
    Url::parse(link).map_err(|_| "invalid URL".to_owned())
}

fn query(url: &Url, key: &str) -> String {
    url.query_pairs()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.into_owned())
        .unwrap_or_default()
}

fn host_of(url: &Url) -> String {
    url.host_str().unwrap_or_default().to_owned()
}

fn explicit_port(link: &str) -> String {
    let after = match link.split_once("://") {
        Some((_, rest)) => rest,
        None => return String::new(),
    };
    let authority = after.split(['/', '?', '#']).next().unwrap_or_default();
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, host_port)| host_port)
        .unwrap_or(authority);
    if let Some(tail) = host_port
        .strip_prefix('[')
        .and_then(|rest| rest.find(']').map(|end| &rest[end + 1..]))
    {
        return tail
            .strip_prefix(':')
            .filter(|port| !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()))
            .unwrap_or_default()
            .to_owned();
    }
    match host_port.rsplit_once(':') {
        Some((_, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => {
            port.to_owned()
        }
        _ => String::new(),
    }
}

fn required_host_port(link: &str, url: &Url) -> Result<(String, String), String> {
    let host = host_of(url);
    if host.is_empty() {
        return Err("missing host".to_owned());
    }
    let port = explicit_port(link);
    if port.is_empty() {
        return Err("missing port".to_owned());
    }
    Ok((host, port))
}

/// Go's `strconv.ParseBool`: invalid input becomes false because callers discard the error.
fn go_bool(value: &str) -> bool {
    matches!(value, "1" | "t" | "T" | "TRUE" | "true" | "True")
}

fn parse_hysteria(link: &str) -> Result<Details, String> {
    let url = parse_url(link)?;
    let (host, port) = required_host_port(link, &url)?;
    Ok(Details {
        host,
        port,
        sni: query(&url, "peer"),
        transport: "quic".to_owned(),
        tls: true,
        skip_cert_verify: go_bool(&query(&url, "insecure")),
    })
}

fn parse_hysteria2(link: &str) -> Result<Details, String> {
    let (hop_link, ports) = split_hysteria2_ports(link);
    if !ports.is_empty() && !hysteria2_ports_valid(&ports) {
        return Err("invalid port range".to_owned());
    }
    let url = parse_url(&hop_link)?;
    let host = host_of(&url);
    if host.is_empty() {
        return Err("missing host".to_owned());
    }
    let port = match explicit_port(&hop_link) {
        port if port.is_empty() => "443".to_owned(),
        port => port,
    };
    if ports.is_empty() && port.parse::<u64>().is_ok_and(|value| value == 0) {
        return Err("invalid port".to_owned());
    }
    Ok(Details {
        host,
        port,
        sni: query(&url, "sni"),
        transport: "quic".to_owned(),
        tls: true,
        skip_cert_verify: go_bool(&query(&url, "insecure")),
    })
}

/// Mirrors mihomo's `splitHysteria2Ports`, including its rejection of bracketed hosts.
fn split_hysteria2_ports(link: &str) -> (String, String) {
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

/// Mirrors `utils.NewUnsignedRanges[uint16]`, which mihomo applies when building a Hysteria2 outbound.
fn hysteria2_ports_valid(ports: &str) -> bool {
    let ports = ports.trim();
    if ports.is_empty() || ports == "*" {
        return true;
    }
    let normalized = ports.replace(',', "/");
    let list: Vec<&str> = normalized.split('/').collect();
    if list.len() > 28 {
        return false;
    }
    list.into_iter()
        .filter(|segment| !segment.is_empty())
        .all(|segment| {
            let segment = segment.trim();
            if segment.is_empty() {
                return true;
            }
            let parts: Vec<&str> = segment.split('-').collect();
            if parts.len() > 2 {
                return false;
            }
            let parse = |part: &str| {
                let trimmed = part.trim_matches(|c| c == '[' || c == ' ' || c == ']');
                if trimmed.is_empty() || !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
                    return None;
                }
                trimmed.parse::<u64>().ok().map(|value| value as u16)
            };
            parse(parts[0]).is_some() && (parts.len() == 1 || parse(parts[1]).is_some())
        })
}

fn parse_tuic(link: &str) -> Result<Details, String> {
    let url = parse_url(link)?;
    let (host, port) = required_host_port(link, &url)?;
    Ok(Details {
        host,
        port,
        sni: query(&url, "sni"),
        transport: "quic".to_owned(),
        tls: true,
        skip_cert_verify: false,
    })
}

fn network_from_queries(type_value: &str, header_type: &str) -> String {
    let network = type_value.to_ascii_lowercase();
    let network = if network.is_empty() {
        "tcp".to_owned()
    } else {
        network
    };
    if network == "tcp" && header_type.eq_ignore_ascii_case("http") {
        "http".to_owned()
    } else if network == "http" {
        "h2".to_owned()
    } else {
        network
    }
}

fn parse_trojan(link: &str) -> Result<Details, String> {
    let url = parse_url(link)?;
    let (host, port) = required_host_port(link, &url)?;
    Ok(Details {
        host,
        port,
        sni: query(&url, "sni"),
        transport: network_from_queries(&query(&url, "type"), ""),
        tls: true,
        skip_cert_verify: go_bool(&query(&url, "allowInsecure")),
    })
}

fn parse_vless(link: &str) -> Result<Details, String> {
    let url = parse_url(link)?;
    let (host, port) = required_host_port(link, &url)?;
    let security = query(&url, "security").to_ascii_lowercase();
    Ok(Details {
        host,
        port,
        sni: query(&url, "sni"),
        transport: network_from_queries(&query(&url, "type"), &query(&url, "headerType")),
        tls: security.ends_with("tls") || security == "reality",
        skip_cert_verify: false,
    })
}

fn parse_vmess(link: &str) -> Result<Details, String> {
    let (_, body) = link
        .split_once("://")
        .ok_or_else(|| "invalid URL".to_owned())?;
    if let Some(decoded) = try_decode_base64(body.as_bytes()) {
        let value: serde_json::Value =
            serde_json::from_slice(&decoded).map_err(|_| "invalid vmess JSON".to_owned())?;
        let object = value
            .as_object()
            .ok_or_else(|| "invalid vmess JSON".to_owned())?;
        let text = |key: &str| -> Option<String> {
            object.get(key).and_then(|value| match value {
                serde_json::Value::String(text) => Some(text.clone()),
                _ => None,
            })
        };
        let _name = text("ps").ok_or_else(|| "vmess link has no ps field".to_owned())?;
        let host = text("add").ok_or_else(|| "missing host".to_owned())?;
        if host.is_empty() {
            return Err("missing host".to_owned());
        }
        let port = object
            .get("port")
            .and_then(|value| match value {
                serde_json::Value::String(text) => Some(text.clone()),
                serde_json::Value::Number(number) => Some(number.to_string()),
                _ => None,
            })
            .filter(|text| !text.is_empty())
            .ok_or_else(|| "missing port".to_owned())?;
        let mut network = text("net").unwrap_or_default().to_ascii_lowercase();
        if !network.is_empty() {
            if text("type").as_deref() == Some("http") {
                network = "http".to_owned();
            } else if network == "http" {
                network = "h2".to_owned();
            }
        } else {
            network = "tcp".to_owned();
        }
        let tls = text("tls")
            .map(|value| value.to_ascii_lowercase().ends_with("tls"))
            .unwrap_or(false);
        return Ok(Details {
            host,
            port,
            sni: text("sni").unwrap_or_default(),
            transport: network,
            tls,
            skip_cert_verify: false,
        });
    }

    let url = parse_url(link)?;
    let (host, port) = required_host_port(link, &url)?;
    let security = query(&url, "security").to_ascii_lowercase();
    Ok(Details {
        host,
        port,
        sni: query(&url, "sni"),
        transport: network_from_queries(&query(&url, "type"), &query(&url, "headerType")),
        tls: security.ends_with("tls") || security == "reality",
        skip_cert_verify: false,
    })
}

fn try_decode_base64(input: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(input).ok()?;
    if let Ok(decoded) = STANDARD.decode(text) {
        return Some(decoded);
    }
    if let Ok(decoded) = STANDARD_NO_PAD.decode(text) {
        return Some(decoded);
    }
    if let Ok(decoded) = URL_SAFE.decode(text) {
        return Some(decoded);
    }
    if let Ok(decoded) = URL_SAFE_NO_PAD.decode(text) {
        return Some(decoded);
    }
    None
}

fn parse_ss(link: &str) -> Result<Details, String> {
    let mut url = parse_url(link)?;
    if explicit_port(link).is_empty() {
        let encoded = host_of(&url);
        let decoded = try_decode_base64(encoded.as_bytes())
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .ok_or_else(|| "invalid ss link".to_owned())?;
        url = Url::parse(&format!("ss://{decoded}")).map_err(|_| "invalid ss link".to_owned())?;
    }
    let (host, port) = required_host_port(url.as_str(), &url)?;
    let plugin = query(&url, "plugin").to_ascii_lowercase();
    let v2ray_tls = plugin.contains("v2ray-plugin") && plugin.contains("tls");
    let transport = if plugin.contains("v2ray-plugin") {
        "ws".to_owned()
    } else if plugin.contains("obfs") {
        "obfs".to_owned()
    } else {
        "tcp".to_owned()
    };
    Ok(Details {
        host,
        port,
        sni: String::new(),
        transport,
        tls: v2ray_tls,
        skip_cert_verify: false,
    })
}

fn parse_ssr(link: &str) -> Result<Details, String> {
    let (_, body) = link
        .split_once("://")
        .ok_or_else(|| "invalid URL".to_owned())?;
    let decoded =
        try_decode_base64(body.as_bytes()).ok_or_else(|| "invalid ssr link".to_owned())?;
    let text = String::from_utf8(decoded).map_err(|_| "invalid ssr link".to_owned())?;
    let (before, _after) = text
        .split_once("/?")
        .ok_or_else(|| "invalid ssr link".to_owned())?;
    let fields: Vec<&str> = before.split(':').collect();
    if fields.len() != 6 {
        return Err("invalid ssr link".to_owned());
    }
    if fields[0].is_empty() || fields[1].is_empty() {
        return Err("missing host".to_owned());
    }
    let obfs = fields[4].to_ascii_lowercase();
    Ok(Details {
        host: fields[0].to_owned(),
        port: fields[1].to_owned(),
        sni: String::new(),
        transport: "tcp".to_owned(),
        tls: obfs.contains("tls"),
        skip_cert_verify: false,
    })
}

fn parse_socks_http(link: &str, scheme: &str) -> Result<Details, String> {
    let url = parse_url(link)?;
    let (host, port) = required_host_port(link, &url)?;
    Ok(Details {
        host,
        port,
        sni: String::new(),
        transport: "tcp".to_owned(),
        tls: scheme == "https",
        skip_cert_verify: true,
    })
}

fn parse_anytls(link: &str) -> Result<Details, String> {
    let url = parse_url(link)?;
    let (host, port) = required_host_port(link, &url)?;
    Ok(Details {
        host,
        port,
        sni: query(&url, "sni"),
        transport: "tcp".to_owned(),
        tls: true,
        skip_cert_verify: query(&url, "insecure") == "1",
    })
}

fn parse_tsubasa(link: &str) -> Result<ParsedDetails, String> {
    let url = parse_url(link)?;
    let (host, port) = required_host_port(link, &url)?;
    let raw_transport = query(&url, "transport").trim().to_owned();
    let transport = if raw_transport.is_empty() {
        "udp".to_owned()
    } else {
        raw_transport.to_ascii_lowercase()
    };
    let look = tsubasa_look(&query(&url, "look"));
    let obfs = tsubasa_obfs(&query(&url, "obfs"), &query(&url, "obfs-prefix"));
    let sni = query(&url, "sni");
    let tls = matches!(transport.as_str(), "tcp" | "auto") && !sni.is_empty() && look.is_empty();
    Ok(ParsedDetails {
        details: Details {
            host,
            port,
            sni,
            transport,
            tls,
            skip_cert_verify: go_bool(&query(&url, "insecure")) && tls,
        },
        obfs,
        look,
    })
}

fn tsubasa_look(raw: &str) -> String {
    let mode = raw.trim().to_ascii_lowercase();
    match mode.as_str() {
        "" | "none" => String::new(),
        "quic" | "tls" => mode,
        _ => String::new(),
    }
}

fn tsubasa_obfs(raw: &str, prefix: &str) -> String {
    let mode = raw.trim().to_ascii_lowercase();
    let prefix = prefix.trim().to_ascii_lowercase();
    let fallback = if prefix.is_empty() || prefix == "none" {
        "plain".to_owned()
    } else {
        prefix
    };
    match mode.as_str() {
        "" | "none" | "false" | "0" => String::new(),
        "true" | "1" | "plain" => fallback,
        "tls" | "quic" | "dtls" => mode,
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_structured_fields_without_credentials() {
        let review = preview_share_links(
            "vless://uuid@example.com:443?security=tls&sni=edge.example.com&type=ws#My%20Node",
        );
        assert_eq!(review.valid_count, 1);
        assert_eq!(review.invalid_count, 0);
        let item = &review.items[0];
        assert!(item.valid);
        assert_eq!(item.name, "My Node");
        assert_eq!(item.host, "example.com");
        assert_eq!(item.port, "443");
        assert_eq!(item.sni, "edge.example.com");
        assert_eq!(item.transport, "ws");
        assert!(item.tls);
        assert!(item.risks.is_empty());
        let text = format!("{review:?}");
        assert!(!text.contains("uuid"));
    }

    #[test]
    fn uses_mihomo_transport_rules() {
        let tsubasa = preview_share_links("tsubasa://pw@example.com:15300#T");
        assert_eq!(tsubasa.items[0].transport, "udp");
        let vless_http =
            preview_share_links("vless://u@example.com:443?security=tls&sni=a.example&type=http#H");
        assert_eq!(vless_http.items[0].transport, "h2");
        let vless_tcp_http = preview_share_links(
            "vless://u@example.com:443?security=tls&sni=a.example&type=tcp&headerType=http#H",
        );
        assert_eq!(vless_tcp_http.items[0].transport, "http");
    }

    #[test]
    fn distinguishes_tls_and_insecure_semantics() {
        let trojan =
            preview_share_links("trojan://p@example.com:443?security=none&sni=a.example#T");
        assert!(trojan.items[0].tls);
        assert!(!trojan.items[0].risks.contains(&ShareLinkRisk::NoTls));

        let hysteria2 = preview_share_links("hysteria2://p@example.com:443?insecure=1#H");
        assert!(
            hysteria2.items[0]
                .risks
                .contains(&ShareLinkRisk::SkippedCertCheck)
        );

        let vless = preview_share_links(
            "vless://u@example.com:443?security=tls&sni=a.example&allowInsecure=1#V",
        );
        assert!(
            !vless.items[0]
                .risks
                .contains(&ShareLinkRisk::SkippedCertCheck)
        );
    }

    #[test]
    fn hysteria2_hop_ports_follow_mihomo_syntax() {
        let valid = [
            ("hysteria2://pw@example.com:443-445#hop", "443"),
            ("hy2://pw@example.com:443,5000-6000?x=1#list", "443"),
            ("hy2://pw@example.com:443,,445#empties", "443"),
            ("hy2://pw@example.com:443, 445#space", "443"),
            ("hy2://pw@example.com:0-445#zero-range", "0"),
            ("hy2://pw@example.com#default", "443"),
            ("hy2://pw@example.com:443-445?sni=edge.example#sni", "443"),
        ];
        for (link, port) in valid {
            let review = preview_share_links(link);
            assert_eq!(review.valid_count, 1, "{link}");
            assert_eq!(review.items[0].host, "example.com", "{link}");
            assert_eq!(review.items[0].port, port, "{link}");
            assert_eq!(review.items[0].transport, "quic", "{link}");
        }
        let invalid = [
            "hy2://pw@example.com:443-445-446#triple",
            "hy2://pw@example.com:443-#trailing",
            "hy2://pw@example.com:-445#leading",
            "hy2://pw@example.com:443,-445#list",
            "hy2://pw@example.com:443,*#star",
            "hy2://pw@example.com:443,[445-446]#bracket",
            "hy2://pw@example.com:abc#letters",
            "hy2://pw@example.com:0#zero",
            "hy2://pw@[::1]:443-445#v6",
        ];
        for link in invalid {
            let review = preview_share_links(link);
            assert_eq!(review.valid_count, 0, "{link}");
            let item = &review.items[0];
            assert_eq!(item.name, "", "{link}");
            assert_eq!(item.host, "", "{link}");
            assert_eq!(item.port, "", "{link}");
            assert_eq!(item.risks, [ShareLinkRisk::Unparsed], "{link}");
        }
        let ranged_sni = preview_share_links("hy2://pw@example.com:443-445?sni=edge.example#sni");
        assert_eq!(ranged_sni.items[0].sni, "edge.example");
        assert!(ranged_sni.items[0].risks.is_empty());
        let hop = preview_share_links("hy2://pw@example.com:443-445#hop");
        assert_eq!(hop.items[0].risks, [ShareLinkRisk::NoSni]);
        assert!(!format!("{hop:?}").contains("pw@"));
    }

    #[test]
    fn splits_hysteria2_hop_ports_like_mihomo() {
        assert_eq!(
            split_hysteria2_ports("hy2://pw@example.com:443-445?x=1#f"),
            (
                "hy2://pw@example.com:443?x=1#f".to_owned(),
                "443-445".to_owned()
            )
        );
        assert_eq!(
            split_hysteria2_ports("hysteria2://u:p@example.com:443,5000-6000#f"),
            (
                "hysteria2://u:p@example.com:443#f".to_owned(),
                "443,5000-6000".to_owned()
            )
        );
        for line in [
            "hy2://pw@example.com:443#f",
            "hy2://pw@example.com:-445#f",
            "hy2://pw@[::1]:443-445#f",
        ] {
            assert_eq!(
                split_hysteria2_ports(line),
                (line.to_owned(), String::new()),
                "{line}"
            );
        }
        for ports in [
            "443-445",
            "443,5000-6000",
            "443,",
            "443,, 445",
            "[443-445]",
            "443,[445-446]",
            "443 - 445",
            "443-70000",
            "*",
            " ",
        ] {
            assert!(hysteria2_ports_valid(ports), "{ports}");
        }
        for ports in [
            "443-",
            "-445",
            "443--445",
            "443-445-446",
            "443,-445",
            "443,*",
            "abc",
            "443,abc",
        ] {
            assert!(!hysteria2_ports_valid(ports), "{ports}");
        }
        assert!(hysteria2_ports_valid(&vec!["1"; 28].join(",")));
        assert!(!hysteria2_ports_valid(&vec!["1"; 29].join(",")));
    }

    #[test]
    fn legacy_ss_base64_credentials_never_become_host() {
        let body = STANDARD.encode("aes-256-gcm:secret@10.0.0.1:8388");
        let link = format!("ss://{body}#SS");
        let review = preview_share_links(&link);
        let item = &review.items[0];
        assert!(item.valid);
        assert_eq!(item.host, "10.0.0.1");
        assert_eq!(item.port, "8388");
        assert!(!format!("{item:?}").contains("secret"));

        let bad = preview_share_links("ss://bm90IGEgdmFsaWQgc3M link");
        assert!(bad.items.is_empty() || bad.items[0].host.is_empty());
    }

    #[test]
    fn counts_valid_and_invalid_candidates() {
        let review = preview_share_links(
            "vless://u@example.com:443?security=tls&sni=a.example#A\nbogus://onlyhost\nvless://u@example.com#missingport",
        );
        assert_eq!(review.items.len(), 3);
        assert_eq!(review.valid_count, 1);
        assert_eq!(review.invalid_count, 2);
        assert!(review.items[1].risks.contains(&ShareLinkRisk::Unparsed));
        assert!(!review.items[1].error.is_empty());
        assert!(!review.items[1].warnings.is_empty());
    }

    #[test]
    fn invalid_candidates_do_not_reserve_names() {
        let review = preview_share_links("vless://u@example.com#A\nvless://u@example.com:443#A");
        assert_eq!(review.valid_count, 1);
        assert_eq!(review.invalid_count, 1);
        assert_eq!(review.items[0].name, "");
        assert_eq!(review.items[0].error, "missing port");
        assert_eq!(review.items[1].name, "A");
    }

    #[test]
    fn marks_base64_wrapped_reviews() {
        let text = STANDARD.encode("vless://u@a.example:443?security=tls&sni=a.example#A\ntrojan://p@b.example:443?security=tls&sni=b.example#B");
        let review = preview_share_links(&text);
        assert!(review.from_base64);
        assert_eq!(review.valid_count, 2);
        assert_eq!(
            review
                .items
                .iter()
                .map(|item| item.name.as_str())
                .collect::<Vec<_>>(),
            ["A", "B"]
        );
    }

    #[test]
    fn keeps_explicit_default_ports_for_special_url_schemes() {
        let review = preview_share_links("https://user:secret@example.com:443/?a=1#H");
        assert_eq!(review.valid_count, 1);
        assert_eq!(review.items[0].host, "example.com");
        assert_eq!(review.items[0].port, "443");
        assert!(review.items[0].tls);
        assert!(!format!("{review:?}").contains("secret"));
    }

    fn risk_name(risk: ShareLinkRisk) -> &'static str {
        match risk {
            ShareLinkRisk::NoTls => "NO_TLS",
            ShareLinkRisk::SkippedCertCheck => "SKIPPED_CERT_CHECK",
            ShareLinkRisk::NoSni => "NO_SNI",
            ShareLinkRisk::Unparsed => "UNPARSED",
        }
    }

    #[test]
    fn shared_fixture_matches_go_tls_and_obfs_semantics() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../tests/tsubasa_share_links.json")).unwrap();
        let cases = fixture["preview_cases"].as_array().unwrap();
        assert_eq!(cases.len(), 3);
        for case in cases {
            let id = case["id"].as_str().unwrap();
            let links = case["links"]
                .as_array()
                .unwrap()
                .iter()
                .map(|link| link.as_str().unwrap())
                .collect::<Vec<_>>();
            let expected = case["items"].as_array().unwrap();
            let review = preview_share_links(&links.join("\n"));
            assert_eq!(review.items.len(), expected.len(), "{id}");
            let expected_valid = expected
                .iter()
                .filter(|item| item["valid"].as_bool().unwrap())
                .count() as u32;
            assert_eq!(review.valid_count, expected_valid, "{id}");
            assert_eq!(
                review.invalid_count,
                expected.len() as u32 - expected_valid,
                "{id}"
            );
            for (actual, expected) in review.items.iter().zip(expected) {
                assert_eq!(actual.valid, expected["valid"].as_bool().unwrap(), "{id}");
                assert_eq!(actual.name, expected["name"].as_str().unwrap(), "{id}");
                assert_eq!(
                    actual.transport,
                    expected["transport"].as_str().unwrap(),
                    "{id}"
                );
                assert_eq!(actual.sni, expected["sni"].as_str().unwrap(), "{id}");
                assert_eq!(actual.obfs, expected["obfs"].as_str().unwrap(), "{id}");
                assert_eq!(actual.look, expected["look"].as_str().unwrap(), "{id}");
                assert_eq!(actual.tls, expected["tls"].as_bool().unwrap(), "{id}");
                let risks = actual
                    .risks
                    .iter()
                    .map(|risk| risk_name(*risk))
                    .collect::<Vec<_>>();
                let expected_risks = expected["risks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|risk| risk.as_str().unwrap())
                    .collect::<Vec<_>>();
                assert_eq!(risks, expected_risks, "{id}");
                if !actual.valid {
                    assert_eq!(actual.name, "", "{id}");
                    assert_eq!(actual.transport, "", "{id}");
                    assert_eq!(actual.sni, "", "{id}");
                    assert_eq!(actual.obfs, "", "{id}");
                    assert_eq!(actual.look, "", "{id}");
                    assert!(!actual.tls, "{id}");
                    assert_eq!(risks, ["UNPARSED"], "{id}");
                }
            }
            let debug = format!("{review:?}");
            assert!(!debug.contains("pw@"), "{id}");
            assert!(!debug.contains("PASSWORD"), "{id}");
        }

        let port_cases = fixture["hysteria2_port_cases"].as_array().unwrap();
        assert_eq!(port_cases.len(), 2);
        for case in port_cases {
            let id = case["id"].as_str().unwrap();
            let links = case["links"]
                .as_array()
                .unwrap()
                .iter()
                .map(|link| link.as_str().unwrap())
                .collect::<Vec<_>>();
            let expected = case["items"].as_array().unwrap();
            let review = preview_share_links(&links.join("\n"));
            assert_eq!(review.items.len(), expected.len(), "{id}");
            let expected_valid = expected
                .iter()
                .filter(|item| item["valid"].as_bool().unwrap())
                .count() as u32;
            assert_eq!(review.valid_count, expected_valid, "{id}");
            assert_eq!(
                review.invalid_count,
                expected.len() as u32 - expected_valid,
                "{id}"
            );
            for (actual, expected) in review.items.iter().zip(expected) {
                assert_eq!(actual.valid, expected["valid"].as_bool().unwrap(), "{id}");
                assert_eq!(actual.name, expected["name"].as_str().unwrap(), "{id}");
                assert_eq!(actual.host, expected["host"].as_str().unwrap(), "{id}");
                assert_eq!(actual.port, expected["port"].as_str().unwrap(), "{id}");
                assert!(expected["ports"].is_string(), "{id}");
                if !actual.valid {
                    assert_eq!(actual.name, "", "{id}");
                    assert_eq!(actual.host, "", "{id}");
                    assert_eq!(actual.port, "", "{id}");
                    assert_eq!(actual.risks, [ShareLinkRisk::Unparsed], "{id}");
                }
            }
            assert!(!format!("{review:?}").contains("pw@"), "{id}");
        }
    }
}
