use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use serde_yaml::Value;
use ureq::{Agent, Proxy};

use crate::error::{CoreError, Result};
use crate::model::Usage;

const BODY_LIMIT: u64 = 32 << 20;
const DOWNLOAD_LIMIT: u64 = 128 << 20;
const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Yaml(String),
    /// One share link per line.
    Links(String),
}

#[derive(Debug)]
pub struct Fetched {
    pub content: Content,
    pub name: Option<String>,
    pub usage: Option<Usage>,
    pub update_hours: Option<u32>,
}

/// Airports pick the format from the user agent; these tokens get a mihomo YAML from the common panels.
fn user_agent(app_version: &str) -> String {
    format!("clash-verge/v2 mihomo/1.19 po0-clash/{app_version}")
}

pub fn fetch(
    url: &str,
    proxy: Option<&str>,
    app_version: &str,
    custom_agent: Option<&str>,
    verify_tls: bool,
) -> Result<Fetched> {
    let parsed = url.parse::<ureq::http::Uri>().ok();
    let scheme_ok = parsed
        .as_ref()
        .and_then(|uri| uri.scheme_str())
        .is_some_and(|scheme| scheme == "http" || scheme == "https");
    if !scheme_ok {
        return Err(CoreError::Invalid("not an http(s) link".into()));
    }
    let proxy = proxy
        .map(Proxy::new)
        .transpose()
        .map_err(|error| CoreError::Network(error.to_string()))?;
    let agent = Agent::new_with_config(
        Agent::config_builder()
            .proxy(proxy)
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .user_agent(custom_agent.map_or_else(|| user_agent(app_version), str::to_owned))
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .disable_verification(!verify_tls)
                    .build(),
            )
            .build(),
    );
    let mut response = agent
        .get(url)
        .call()
        .map_err(|error| CoreError::Network(error.to_string().replace(url, "<url>")))?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(CoreError::Network(format!("HTTP {status}")));
    }
    let header = |name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    let usage = header("subscription-userinfo").map(|value| parse_userinfo(&value));
    let name = header("profile-title")
        .and_then(|value| decode_title(&value))
        .or_else(|| header("content-disposition").and_then(|value| disposition_name(&value)))
        .or_else(|| parsed.and_then(|uri| uri.host().map(str::to_owned)));
    let update_hours =
        header("profile-update-interval").and_then(|value| value.trim().parse().ok());
    let body = response
        .body_mut()
        .with_config()
        .limit(BODY_LIMIT)
        .read_to_string()
        .map_err(|error| CoreError::Network(error.to_string()))?;
    Ok(Fetched {
        content: classify(&body)?,
        name,
        usage,
        update_hours,
    })
}

/// A file such as a geo database, through the engine's proxy when there is one.
pub fn download(url: &str, proxy: Option<&str>) -> Result<Vec<u8>> {
    let parsed = url.parse::<ureq::http::Uri>().ok();
    let scheme_ok = parsed
        .as_ref()
        .and_then(|uri| uri.scheme_str())
        .is_some_and(|scheme| scheme == "http" || scheme == "https");
    if !scheme_ok {
        return Err(CoreError::Invalid("not an http(s) link".into()));
    }
    download_with_limit(url, proxy, DOWNLOAD_LIMIT)
}

fn download_with_limit(url: &str, proxy: Option<&str>, limit: u64) -> Result<Vec<u8>> {
    let network = |error: ureq::Error| CoreError::Network(error.to_string());
    let proxy = proxy.map(Proxy::new).transpose().map_err(network)?;
    let agent = Agent::new_with_config(
        Agent::config_builder()
            .proxy(proxy)
            .timeout_global(Some(Duration::from_secs(180)))
            .http_status_as_error(false)
            .build(),
    );
    let mut response = agent.get(url).call().map_err(network)?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(CoreError::Network(format!("HTTP {status}")));
    }
    response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(network)
}

/// Decode a downloaded Geo database before it can replace the working file. A database must
/// contain a populated CN entry and its MMDB `database_type` must match the target file.
pub fn validate_geo_file(name: &str, bytes: &[u8]) -> Result<()> {
    let lower = name.to_ascii_lowercase();
    let valid = if lower.ends_with(".dat") {
        if lower.contains("geosite") {
            valid_geosite(bytes)
        } else if lower.contains("geoip") {
            valid_geoip(bytes)
        } else {
            valid_geoip(bytes) || valid_geosite(bytes)
        }
    } else if lower.ends_with(".mmdb") || lower.ends_with(".db") || lower.ends_with(".metadb") {
        valid_mmdb(bytes, lower.contains("asn"))
    } else {
        false
    };
    if valid {
        Ok(())
    } else {
        Err(CoreError::Invalid(format!("invalid Geo database {name}")))
    }
}

#[derive(Clone, PartialEq, prost::Message)]
struct GeoIpList {
    #[prost(message, repeated, tag = "1")]
    entry: Vec<GeoIp>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct GeoIp {
    #[prost(string, tag = "1")]
    country_code: String,
    #[prost(message, repeated, tag = "2")]
    cidr: Vec<Cidr>,
    #[prost(bool, tag = "3")]
    reverse_match: bool,
}

#[derive(Clone, PartialEq, prost::Message)]
struct Cidr {
    #[prost(bytes = "vec", tag = "1")]
    ip: Vec<u8>,
    #[prost(uint32, tag = "2")]
    prefix: u32,
}

#[derive(Clone, PartialEq, prost::Message)]
struct GeoSiteList {
    #[prost(message, repeated, tag = "1")]
    entry: Vec<GeoSite>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct GeoSite {
    #[prost(string, tag = "1")]
    country_code: String,
    #[prost(message, repeated, tag = "2")]
    domain: Vec<Domain>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct Domain {
    #[prost(int32, tag = "1")]
    r#type: i32,
    #[prost(string, tag = "2")]
    value: String,
    #[prost(message, repeated, tag = "3")]
    attribute: Vec<DomainAttribute>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct DomainAttribute {
    #[prost(string, tag = "1")]
    key: String,
    #[prost(bool, optional, tag = "2")]
    bool_value: Option<bool>,
    #[prost(int64, optional, tag = "3")]
    int_value: Option<i64>,
}

fn valid_geoip(bytes: &[u8]) -> bool {
    let Ok(list) = <GeoIpList as prost::Message>::decode(bytes) else {
        return false;
    };
    let Some(cn) = list
        .entry
        .iter()
        .find(|entry| entry.country_code.eq_ignore_ascii_case("cn"))
    else {
        return false;
    };
    cn.cidr.iter().any(|cidr| {
        matches!(cidr.ip.len(), 4 | 16) && cidr.prefix <= if cidr.ip.len() == 4 { 32 } else { 128 }
    })
}

fn valid_geosite(bytes: &[u8]) -> bool {
    let Ok(list) = <GeoSiteList as prost::Message>::decode(bytes) else {
        return false;
    };
    let Some(cn) = list
        .entry
        .iter()
        .find(|entry| entry.country_code.eq_ignore_ascii_case("cn"))
    else {
        return false;
    };
    cn.domain.iter().any(|domain| !domain.value.is_empty())
}

const MMDB_MARKER: &[u8] = b"\xab\xcd\xefMaxMind.com";
const MMDB_METADATA_WINDOW: usize = 128 * 1024;

#[derive(Debug)]
enum MmdbValue {
    Uint(u64),
    Str(Vec<u8>),
    Map(Vec<(Vec<u8>, MmdbValue)>),
    Other,
}

struct MmdbReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> MmdbReader<'a> {
    fn byte(&mut self) -> Option<u8> {
        let value = *self.bytes.get(self.pos)?;
        self.pos += 1;
        Some(value)
    }

    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(length)?;
        if end > self.bytes.len() {
            return None;
        }
        let value = &self.bytes[self.pos..end];
        self.pos = end;
        Some(value)
    }

    fn uint(&mut self, size: usize) -> Option<u64> {
        if size > 8 {
            return None;
        }
        let mut value = 0u64;
        for byte in self.take(size)? {
            value = (value << 8) | u64::from(*byte);
        }
        Some(value)
    }

    fn value(&mut self, depth: usize) -> Option<MmdbValue> {
        if depth == 0 {
            return None;
        }
        let control = self.byte()?;
        let mut kind = control >> 5;
        if kind == 0 {
            kind = self.byte()?.checked_add(7)?;
        }
        if kind == 1 {
            return None;
        }
        let mut size = usize::from(control & 0x1f);
        size = match size {
            29 => 29 + usize::from(self.byte()?),
            30 => 285 + usize::from(u16::from_be_bytes(self.take(2)?.try_into().ok()?)),
            31 => {
                65821
                    + (usize::from(self.byte()?) << 16)
                    + (usize::from(self.byte()?) << 8)
                    + usize::from(self.byte()?)
            }
            other => other,
        };
        match kind {
            2 => Some(MmdbValue::Str(self.take(size)?.to_vec())),
            3 => {
                self.take(8)?;
                Some(MmdbValue::Other)
            }
            4 => {
                self.take(size)?;
                Some(MmdbValue::Other)
            }
            5 | 6 | 9 | 10 => Some(MmdbValue::Uint(self.uint(size)?)),
            7 => {
                let mut map = Vec::with_capacity(size.min(64));
                for _ in 0..size {
                    let MmdbValue::Str(key) = self.value(depth - 1)? else {
                        return None;
                    };
                    map.push((key, self.value(depth - 1)?));
                }
                Some(MmdbValue::Map(map))
            }
            8 => {
                self.take(size)?;
                Some(MmdbValue::Other)
            }
            11 => {
                for _ in 0..size {
                    self.value(depth - 1)?;
                }
                Some(MmdbValue::Other)
            }
            14 => Some(MmdbValue::Other),
            15 => {
                self.take(4)?;
                Some(MmdbValue::Other)
            }
            _ => None,
        }
    }
}

struct MmdbMetadata {
    marker_at: usize,
    node_count: u64,
    record_size: usize,
    ip_version: u64,
    database_type: String,
}

fn mmdb_metadata(bytes: &[u8]) -> Option<MmdbMetadata> {
    let window = bytes.len().saturating_sub(MMDB_METADATA_WINDOW);
    let marker = bytes[window..]
        .windows(MMDB_MARKER.len())
        .rposition(|window| window == MMDB_MARKER)?;
    let marker_at = window + marker;
    let mut reader = MmdbReader {
        bytes,
        pos: marker_at + MMDB_MARKER.len(),
    };
    let MmdbValue::Map(entries) = reader.value(32)? else {
        return None;
    };
    if reader.pos != bytes.len() {
        return None;
    }
    let number = |name: &str| {
        entries.iter().find_map(|(key, value)| {
            if key.as_slice() != name.as_bytes() {
                return None;
            }
            match value {
                MmdbValue::Uint(number) => Some(*number),
                _ => None,
            }
        })
    };
    let text = |name: &str| {
        entries.iter().find_map(|(key, value)| {
            if key.as_slice() != name.as_bytes() {
                return None;
            }
            match value {
                MmdbValue::Str(value) => std::str::from_utf8(value).ok().map(str::to_owned),
                _ => None,
            }
        })
    };
    let major = number("binary_format_major_version")?;
    let node_count = number("node_count")?;
    let record_size = usize::try_from(number("record_size")?).ok()?;
    let ip_version = number("ip_version")?;
    let database_type = text("database_type")?;
    (major == 2).then_some(MmdbMetadata {
        marker_at,
        node_count,
        record_size,
        ip_version,
        database_type,
    })
}

const ASN_DATABASE_TYPES: &[&str] = &[
    "GeoLite2-ASN",
    "DBIP-ASN-Lite (compat=GeoLite2-ASN)",
    "ipinfo generic_asn_free.mmdb",
];

fn valid_mmdb(bytes: &[u8], asn_target: bool) -> bool {
    let Some(metadata) = mmdb_metadata(bytes) else {
        return false;
    };
    let is_asn = ASN_DATABASE_TYPES.contains(&metadata.database_type.as_str());
    if is_asn != asn_target {
        return false;
    }
    let MmdbMetadata {
        marker_at,
        node_count,
        record_size,
        ip_version,
        ..
    } = metadata;
    if node_count == 0 || !matches!(record_size, 24 | 28 | 32) {
        return false;
    }
    if !matches!(ip_version, 4 | 6) {
        return false;
    }
    let Some(tree_bytes) = node_count
        .checked_mul((record_size / 4) as u64)
        .and_then(|value| usize::try_from(value).ok())
    else {
        return false;
    };
    tree_bytes
        .checked_add(16)
        .is_some_and(|start| start <= marker_at)
}

pub fn classify(body: &str) -> Result<Content> {
    if let Ok(Value::Mapping(map)) = serde_yaml::from_str::<Value>(body) {
        let has = |key: &str| map.get(key).is_some_and(|value| !value.is_null());
        if has("proxies") || has("proxy-providers") {
            return Ok(Content::Yaml(body.to_owned()));
        }
    }
    let links = extract_links(body);
    if !links.is_empty() {
        return Ok(Content::Links(links.join("\n")));
    }
    Err(CoreError::Invalid(
        "not a Clash/mihomo config or a share-link list".into(),
    ))
}

/// Share links one per line, or the same list base64-encoded as V2RayN subscriptions serve it.
pub struct ExtractedLinks {
    pub links: Vec<String>,
    pub from_base64: bool,
}

pub fn extract_links_with_source(text: &str) -> ExtractedLinks {
    let direct = links_in(text);
    if !direct.is_empty() {
        return ExtractedLinks {
            links: direct,
            from_base64: false,
        };
    }
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let decoded = [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD]
        .iter()
        .find_map(|engine| engine.decode(&compact).ok())
        .and_then(|bytes| String::from_utf8(bytes).ok());
    let links = decoded
        .map(|decoded| links_in(&decoded))
        .unwrap_or_default();
    ExtractedLinks {
        from_base64: !links.is_empty(),
        links,
    }
}

pub fn extract_links(text: &str) -> Vec<String> {
    extract_links_with_source(text).links
}

fn links_in(text: &str) -> Vec<String> {
    let mut links: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim) {
        let Some((scheme, rest)) = line.split_once("://") else {
            continue;
        };
        let valid = !rest.is_empty()
            && !scheme.is_empty()
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-');
        if valid && !links.iter().any(|existing| existing == line) {
            links.push(line.to_owned());
        }
    }
    links
}

pub fn parse_userinfo(value: &str) -> Usage {
    let mut usage = Usage::default();
    for part in value.split(';') {
        let Some((key, number)) = part.split_once('=') else {
            continue;
        };
        let number = number.trim().parse::<f64>().unwrap_or(0.0).max(0.0) as u64;
        match key.trim() {
            "upload" => usage.upload = number,
            "download" => usage.download = number,
            "total" => usage.total = number,
            "expire" if number > 0 => usage.expire = Some(number as i64),
            _ => {}
        }
    }
    usage
}

fn decode_title(value: &str) -> Option<String> {
    let value = value.trim();
    let title = match value.strip_prefix("base64:") {
        Some(encoded) => String::from_utf8(STANDARD.decode(encoded.trim()).ok()?).ok()?,
        None => value.to_owned(),
    };
    (!title.trim().is_empty()).then(|| title.trim().to_owned())
}

fn disposition_name(value: &str) -> Option<String> {
    let mut plain = None;
    for part in value.split(';').map(str::trim) {
        if let Some(encoded) = part.strip_prefix("filename*=") {
            let encoded = encoded.trim_matches('"');
            let encoded = encoded.split_once("''").map_or(encoded, |(_, rest)| rest);
            if let Some(name) = percent_decode(encoded) {
                return strip_extension(name);
            }
        } else if let Some(name) = part.strip_prefix("filename=") {
            plain = Some(name.trim_matches('"').to_owned());
        }
    }
    plain.and_then(strip_extension)
}

fn strip_extension(name: String) -> Option<String> {
    let name = name
        .strip_suffix(".yaml")
        .or_else(|| name.strip_suffix(".yml"))
        .unwrap_or(&name)
        .trim()
        .to_owned();
    (!name.is_empty()).then_some(name)
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_mihomo_yaml_as_is() {
        let yaml = "proxies:\n  - {name: a, type: ss, server: 1.1.1.1, port: 1, cipher: aes-128-gcm, password: p}\n";
        assert_eq!(classify(yaml), Ok(Content::Yaml(yaml.into())));
        let providers = "proxy-providers:\n  p: {type: http, url: 'https://x'}\n";
        assert!(matches!(classify(providers), Ok(Content::Yaml(_))));
    }

    #[test]
    fn reads_plain_and_base64_link_lists() {
        let list =
            "vless://id@h:443?x=1#a\n\n ss://abc@h:1#b \nnot a link\nvless://id@h:443?x=1#a\n";
        let expected = Content::Links("vless://id@h:443?x=1#a\nss://abc@h:1#b".into());
        assert_eq!(classify(list), Ok(expected.clone()));
        let encoded = STANDARD.encode(list);
        let wrapped = format!("{}\n{}", &encoded[..20], &encoded[20..]);
        assert_eq!(classify(&wrapped), Ok(expected));
    }

    #[test]
    fn rejects_anything_else() {
        assert!(classify("<html>login</html>").is_err());
        assert!(classify("mode: rule\n").is_err());
        assert!(classify("").is_err());
    }

    #[test]
    fn parses_subscription_userinfo() {
        let usage = parse_userinfo("upload=1024; download=2048;total=1e10; expire=1767225600");
        assert_eq!(
            usage,
            Usage {
                upload: 1024,
                download: 2048,
                total: 10_000_000_000,
                expire: Some(1_767_225_600),
            }
        );
        assert_eq!(parse_userinfo("expire=0").expire, None);
    }

    #[test]
    fn names_profiles_from_headers() {
        assert_eq!(decode_title("base64:5py65Zy6"), Some("机场".into()));
        assert_eq!(decode_title(" Plain "), Some("Plain".into()));
        assert_eq!(
            disposition_name("attachment; filename*=UTF-8''%E6%9C%BA%E5%9C%BA.yaml"),
            Some("机场".into())
        );
        assert_eq!(
            disposition_name("attachment; filename=\"sub.yml\""),
            Some("sub".into())
        );
    }

    #[test]
    fn refuses_non_http_links() {
        assert!(matches!(
            fetch("file:///etc/passwd", None, "0", None, true),
            Err(CoreError::Invalid(_))
        ));
    }

    fn geo_asset(name: &str) -> Vec<u8> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/data");
        std::fs::read(root.join(name)).unwrap()
    }

    #[test]
    fn accepts_the_bundled_geo_databases() {
        for name in ["GEOIP.dat", "GEOSITE.dat"] {
            assert!(validate_geo_file(name, &geo_asset(name)).is_ok(), "{name}");
        }
        assert!(validate_geo_file("ASN.mmdb", &geo_asset("ASN.mmdb")).is_ok());
        assert!(validate_geo_file("geoip.metadb", &geo_asset("GEOIP.metadb")).is_ok());
    }

    #[test]
    fn rejects_malformed_geo_databases_with_their_names() {
        for name in ["GeoIP.dat", "GeoSite.dat", "ASN.mmdb"] {
            let error = validate_geo_file(name, b"<html>login</html>").unwrap_err();
            assert!(error.to_string().contains(name), "{error}");
            assert!(validate_geo_file(name, b"").is_err());
        }
        let mut truncated = geo_asset("GEOSITE.dat");
        truncated.truncate(truncated.len() / 2);
        assert!(validate_geo_file("GEOSITE.dat", &truncated).is_err());
        let mut mmdb = geo_asset("ASN.mmdb");
        let length = mmdb.len();
        mmdb.truncate(length - 1000);
        assert!(validate_geo_file("ASN.mmdb", &mmdb).is_err());
    }

    #[test]
    fn rejects_nested_geo_corruption_and_mismatched_database_types() {
        let truncated_geoip = [
            0x0a, 0x09, 0x0a, 0x02, b'c', b'n', 0x12, 0x03, 0x0a, 0x09, 0x01,
        ];
        assert!(validate_geo_file("GeoIP.dat", &truncated_geoip).is_err());
        let truncated_geosite = [
            0x0a, 0x0b, 0x0a, 0x02, b'c', b'n', 0x12, 0x05, 0x1a, 0x03, 0x0a, 0x09, 0x01,
        ];
        assert!(validate_geo_file("GeoSite.dat", &truncated_geosite).is_err());

        let geoip = geo_asset("GEOIP.dat");
        let geosite = geo_asset("GEOSITE.dat");
        assert!(validate_geo_file("GeoIP.dat", &geosite).is_err());
        assert!(validate_geo_file("GeoSite.dat", &geoip).is_err());
        assert!(validate_geo_file("geodata.dat", &geoip).is_ok());
        let asn = geo_asset("ASN.mmdb");
        let country = geo_asset("GEOIP.metadb");
        assert!(validate_geo_file("Country.mmdb", &asn).is_err());
        assert!(validate_geo_file("ASN.mmdb", &country).is_err());
    }

    #[test]
    fn download_refuses_oversized_bodies() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let _ = stream.read(&mut request);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello")
                .unwrap();
        });
        let error = download_with_limit(&format!("http://{address}"), None, 3).unwrap_err();
        assert!(error.to_string().contains("limit"), "{error}");
        server.join().unwrap();
    }
}
