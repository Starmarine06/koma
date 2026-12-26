//! Outbound HTTP for extension scripts. Blocks loopback and private addresses so a
//! script can't poke at local services (including Koma's own login listener).
use serde_json::{Value, json};
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, Copy, Default)]
pub struct NetPolicy {
    /// Tests only. Lets scripts reach a mock server on 127.0.0.1.
    pub allow_local: bool,
}

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36";
const MAX_BODY: usize = 20 * 1024 * 1024;

impl NetPolicy {
    /// The policy the app runs with. A debug build can allow a local mock site for testing
    /// by setting KOMA_ALLOW_LOCAL; release builds ignore it.
    pub fn app() -> Self {
        Self {
            allow_local: cfg!(debug_assertions) && std::env::var_os("KOMA_ALLOW_LOCAL").is_some(),
        }
    }
}

pub fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            v.is_loopback()
                || v.is_private()
                || v.is_link_local()
                || v.is_unspecified()
                || v.is_broadcast()
                || (o[0] == 100 && (o[1] & 0xc0) == 64)
        }
        IpAddr::V6(v) => {
            if let Some(m) = v.to_ipv4_mapped() {
                return is_private(IpAddr::V4(m));
            }
            let s = v.segments();
            v.is_loopback()
                || v.is_unspecified()
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
        }
    }
}

pub fn check_url(raw: &str, policy: NetPolicy) -> Result<url::Url, String> {
    let u = url::Url::parse(raw).map_err(|e| format!("bad url: {e}"))?;
    if u.scheme() != "http" && u.scheme() != "https" {
        return Err("only http and https are allowed".into());
    }
    if policy.allow_local {
        return Ok(u);
    }
    let host = u.host_str().ok_or("url has no host")?;
    if host.eq_ignore_ascii_case("localhost") || host.ends_with(".localhost") {
        return Err("local addresses are blocked".into());
    }
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        if is_private(ip) {
            return Err("local addresses are blocked".into());
        }
        return Ok(u);
    }
    let port = u.port_or_known_default().unwrap_or(443);
    if let Ok(addrs) = (host, port).to_socket_addrs()
        && addrs.into_iter().any(|a| is_private(a.ip()))
    {
        return Err("local addresses are blocked".into());
    }
    Ok(u)
}

static ENGINE_PORT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);

/// Tell the app-side fetchers which loopback port the APK engine listens on (0 = none).
pub fn set_engine_port(port: u16) {
    ENGINE_PORT.store(port, std::sync::atomic::Ordering::SeqCst);
}

/// Like `check_url` for the app's own fetchers (images, downloads). It also lets through the engine's
/// exact loopback port. Never use it from the JS sandbox: scripts must not reach the engine.
pub fn check_url_app(raw: &str, policy: NetPolicy) -> Result<url::Url, String> {
    let port = ENGINE_PORT.load(std::sync::atomic::Ordering::SeqCst);
    if port != 0
        && let Ok(u) = url::Url::parse(raw)
        && u.scheme() == "http"
        && u.host_str() == Some("127.0.0.1")
        && u.port() == Some(port)
    {
        return Ok(u);
    }
    check_url(raw, policy)
}

/// Keeps only the addresses a request may connect to. It runs at connect time, so a host that passed
/// `check_url` can't then resolve to a private address (DNS rebinding).
pub fn public_addrs(
    addrs: impl IntoIterator<Item = std::net::SocketAddr>,
    policy: NetPolicy,
) -> Result<Vec<std::net::SocketAddr>, String> {
    let ok: Vec<_> = addrs
        .into_iter()
        .filter(|a| policy.allow_local || !is_private(a.ip()))
        .collect();
    if ok.is_empty() {
        Err("local addresses are blocked".into())
    } else {
        Ok(ok)
    }
}

/// The resolver every outbound client uses, so the address check happens on the address that is connected to.
pub struct SafeResolver(pub NetPolicy);

impl reqwest::dns::Resolve for SafeResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        let policy = self.0;
        Box::pin(async move {
            let found = (host.as_str(), 0u16).to_socket_addrs()?;
            let ok = if is_proxy_host(&host) { found.collect() } else { public_addrs(found, policy)? };
            let it: reqwest::dns::Addrs = Box::new(ok.into_iter());
            Ok(it)
        })
    }
}

/// Whether `host` is the proxy the user configured, which is often on this machine or the local network.
fn is_proxy_host(host: &str) -> bool {
    ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .filter_map(|v| proxy_host(&v))
        .any(|p| p.eq_ignore_ascii_case(host))
}

fn proxy_host(value: &str) -> Option<String> {
    let rest = value.split_once("://").map_or(value, |(_, r)| r);
    let rest = rest.rsplit_once('@').map_or(rest, |(_, r)| r);
    let host = rest.split(['/', ':']).next()?;
    (!host.is_empty()).then(|| host.to_owned())
}

/// Redirect policy: every hop is checked like the first URL, at most 8 hops.
pub fn redirect_policy(policy: NetPolicy) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |a| {
        if a.previous().len() >= 8 || check_url(a.url().as_str(), policy).is_err() {
            a.stop()
        } else {
            a.follow()
        }
    })
}

/// Reads at most `max` bytes of a response body. Fails rather than buffering more.
pub fn read_capped(r: impl std::io::Read, max: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut buf = Vec::new();
    r.take(max as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() > max {
        return Err("response too large".into());
    }
    Ok(buf)
}

/// Async client for downloads and app fetches: every connection and redirect is checked, a connection
/// that stalls times out, and there is no overall deadline so large files can finish.
pub fn async_client(policy: NetPolicy) -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(UA)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .dns_resolver(Arc::new(SafeResolver(policy)))
        .redirect(redirect_policy(policy))
        .build()
        .expect("http client")
}

pub fn client(policy: NetPolicy) -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .user_agent(UA)
        .cookie_store(true)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(30))
        .dns_resolver(Arc::new(SafeResolver(policy)))
        .redirect(redirect_policy(policy))
        .build()
        .expect("http client")
}

/// Runs one request. Always returns a JSON string: {ok, status, body, headers} or {ok:false, error}.
pub fn request(
    c: &reqwest::blocking::Client,
    policy: NetPolicy,
    method: &str,
    url: &str,
    headers: &str,
    body: Option<&str>,
    body_kind: &str,
) -> String {
    let run = || -> Result<Value, String> {
        let u = check_url(url, policy)?;
        let m = reqwest::Method::from_bytes(method.to_uppercase().as_bytes())
            .map_err(|e| e.to_string())?;
        let mut req = c.request(m, u);
        let hs: Value = serde_json::from_str(headers).unwrap_or(Value::Null);
        if let Some(obj) = hs.as_object() {
            for (k, v) in obj {
                if let Some(v) = v.as_str() {
                    req = req.header(k, v);
                }
            }
        }
        if let Some(b) = body {
            match body_kind {
                "form" => {
                    let pairs: Vec<(String, String)> = serde_json::from_str::<Value>(b)
                        .ok()
                        .and_then(|v| v.as_object().cloned())
                        .map(|o| {
                            o.into_iter()
                                .map(|(k, v)| {
                                    (
                                        k,
                                        v.as_str()
                                            .map(str::to_owned)
                                            .unwrap_or_else(|| v.to_string()),
                                    )
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    req = req.form(&pairs);
                }
                "json" => {
                    req = req
                        .header("Content-Type", "application/json")
                        .body(b.to_owned())
                }
                _ => req = req.body(b.to_owned()),
            }
        }
        let r = req.send().map_err(|e| e.to_string())?;
        let status = r.status().as_u16();
        let mut hmap = serde_json::Map::new();
        for (k, v) in r.headers() {
            if let Ok(v) = v.to_str() {
                hmap.insert(k.as_str().to_owned(), Value::String(v.to_owned()));
            }
        }
        let bytes = read_capped(r, MAX_BODY)?;
        Ok(
            json!({ "ok": true, "status": status, "body": String::from_utf8_lossy(&bytes), "headers": hmap }),
        )
    };
    match run() {
        Ok(v) => v.to_string(),
        Err(e) => json!({ "ok": false, "error": e }).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_private_targets() {
        let p = NetPolicy::default();
        for u in [
            "http://127.0.0.1:47821/token",
            "http://localhost/x",
            "http://192.168.1.5/",
            "http://10.0.0.1/",
            "http://169.254.169.254/latest",
            "http://[::1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://100.64.0.1/",
            "file:///c:/windows/win.ini",
            "ftp://example.com/",
        ] {
            assert!(check_url(u, p).is_err(), "{u} should be blocked");
        }
        assert!(check_url("https://93.184.216.34/", p).is_ok());
        assert!(check_url("http://127.0.0.1:1/", NetPolicy { allow_local: true }).is_ok());
    }

    #[test]
    fn connect_time_addresses_drop_private_ones() {
        use std::net::SocketAddr;
        let mixed: Vec<SocketAddr> = ["127.0.0.1:443", "93.184.216.34:443"].iter().map(|s| s.parse().unwrap()).collect();
        let kept = public_addrs(mixed.clone(), NetPolicy::default()).unwrap();
        assert_eq!(kept, vec![mixed[1]]);
        let only_private: Vec<SocketAddr> = vec!["10.0.0.5:443".parse().unwrap()];
        assert!(public_addrs(only_private.clone(), NetPolicy::default()).is_err());
        assert_eq!(public_addrs(only_private.clone(), NetPolicy { allow_local: true }).unwrap(), only_private);
    }

    #[test]
    fn bodies_stop_at_the_cap() {
        assert_eq!(read_capped(&b"abcd"[..], 4).unwrap(), b"abcd");
        assert!(read_capped(&b"abcde"[..], 4).is_err());
    }
}

#[cfg(test)]
mod proxy_tests {
    #[test]
    fn reads_the_host_from_a_proxy_setting() {
        for v in ["http://localhost:7890", "localhost:7890", "http://me:pw@localhost:7890/", "localhost"] {
            assert_eq!(super::proxy_host(v).as_deref(), Some("localhost"), "{v}");
        }
        assert_eq!(super::proxy_host(""), None);
    }
}
