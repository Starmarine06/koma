//! Casting to televisions that speak DLNA (UPnP "media renderers"): found with an SSDP search and
//! controlled with small SOAP requests. These sets generally play MP4 and MKV but not every stream.
use crate::cast::{Control, Device, Load, Shared, Status, Target, lan_ip, text_up_to};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::sync::mpsc;

/// Most a television's description or reply may weigh.
const REPLY_MAX: usize = 256 * 1024;
const SERVICE: &str = "urn:schemas-upnp-org:service:AVTransport:1";

fn http() -> reqwest::Client {
    // televisions are on the local network: no system proxy, no following them elsewhere
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(6))
        .build()
        .unwrap_or_default()
}

pub fn host_of(url: &str) -> Option<Ipv4Addr> {
    reqwest::Url::parse(url).ok()?.host_str()?.parse().ok()
}

/// The text inside the first `<name>` element (with or without a namespace prefix).
fn tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = xml[from..].find('<') {
        let open = from + i + 1;
        let end = open + xml[open..].find('>')?;
        let head = xml[open..end].split_whitespace().next().unwrap_or("");
        if head.rsplit(':').next() == Some(name) && !head.starts_with('/') {
            let close = end + 1 + xml[end + 1..].find(&format!("</{head}>"))?;
            return Some(xml[end + 1..close].trim());
        }
        from = end + 1;
    }
    None
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The television's name and AVTransport control address, from its description page.
fn read_description(xml: &str, location: &reqwest::Url) -> Option<(String, String)> {
    let name = unescape(tag(xml, "friendlyName")?);
    let control = xml
        .split("<service>")
        .skip(1)
        .find(|s| tag(s, "serviceType").is_some_and(|t| t.starts_with("urn:schemas-upnp-org:service:AVTransport:")))
        .and_then(|s| tag(s, "controlURL"))?;
    let control = location.join(&unescape(control)).ok()?;
    // a description may not send commands to some other machine
    (control.host_str() == location.host_str() && control.scheme() == "http").then(|| (name, control.to_string()))
}

/// The description address in a search reply, only when it belongs to the machine that replied.
fn location_of(reply: &str, from: IpAddr) -> Option<reqwest::Url> {
    let line = reply.lines().find(|l| l.to_ascii_lowercase().starts_with("location:"))?;
    let url = reqwest::Url::parse(line[9..].trim()).ok()?;
    (url.scheme() == "http" && url.host_str()?.parse::<IpAddr>().ok()? == from).then_some(url)
}

pub async fn discover(wait: Duration) -> Vec<Device> {
    let ip = lan_ip(Ipv4Addr::new(239, 255, 255, 250)).unwrap_or(Ipv4Addr::UNSPECIFIED);
    let Ok(sock) = UdpSocket::bind((ip, 0)).await else { return Vec::new() };
    let search = format!("M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {SERVICE}\r\n\r\n");
    for _ in 0..2 {
        let _ = sock.send_to(search.as_bytes(), "239.255.255.250:1900").await;
    }
    let mut seen: Vec<reqwest::Url> = Vec::new();
    let mut buf = [0u8; 2048];
    let until = tokio::time::Instant::now() + wait;
    while let Ok(Ok((n, from))) = tokio::time::timeout_at(until, sock.recv_from(&mut buf)).await {
        let SocketAddr::V4(from) = from else { continue };
        if let Some(url) = location_of(&String::from_utf8_lossy(&buf[..n]), IpAddr::V4(*from.ip()))
            && !seen.contains(&url)
            && seen.len() < 16
        {
            seen.push(url);
        }
    }
    let client = http();
    let described = futures_util::future::join_all(seen.into_iter().map(|url| {
        let client = client.clone();
        async move {
            let xml = text_up_to(client.get(url.clone()).send().await.ok()?, REPLY_MAX).await?;
            let (name, control) = read_description(&xml, &url)?;
            Some(Device { id: format!("dlna:{control}"), name, kind: "dlna", target: Target::Dlna(control) })
        }
    }))
    .await;
    described.into_iter().flatten().collect()
}

fn envelope(action: &str, args: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"{SERVICE}\">\
         <InstanceID>0</InstanceID>{args}</u:{action}></s:Body></s:Envelope>"
    )
}

/// The title and type of the video, which many sets insist on before they play anything.
fn didl(load: &Load) -> String {
    format!(
        "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\"><item id=\"0\" parentID=\"-1\" restricted=\"1\">\
         <dc:title>{}</dc:title><upnp:class>object.item.videoItem</upnp:class>\
         <res protocolInfo=\"http-get:*:{}:*\">{}</res></item></DIDL-Lite>",
        escape(&load.title),
        escape(&load.content_type),
        escape(&load.url),
    )
}

async fn soap(client: &reqwest::Client, control: &str, action: &str, args: &str) -> Result<String, String> {
    let r = client
        .post(control)
        .header("Content-Type", "text/xml; charset=\"utf-8\"")
        .header("SOAPACTION", format!("\"{SERVICE}#{action}\""))
        .body(envelope(action, args))
        .send()
        .await
        .map_err(|_| "The television stopped answering.")?;
    let ok = r.status().is_success();
    let text = text_up_to(r, REPLY_MAX).await.ok_or("The television stopped answering.")?;
    if ok {
        Ok(text)
    } else {
        let why = tag(&text, "errorDescription").unwrap_or("it refused");
        Err(format!("The television couldn't do that ({why})."))
    }
}

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn seconds(clock: &str) -> Option<f64> {
    let mut total = 0.0;
    let mut parts = 0;
    for p in clock.split(':') {
        total = total * 60.0 + p.parse::<f64>().ok()?;
        parts += 1;
    }
    (parts == 3).then_some(total)
}

pub async fn run(control: String, load: Load, mut commands: mpsc::UnboundedReceiver<Control>, status: Shared<Status>) -> Result<(), String> {
    let client = http();
    let args = format!("<CurrentURI>{}</CurrentURI><CurrentURIMetaData>{}</CurrentURIMetaData>", escape(&load.url), escape(&didl(&load)));
    soap(&client, &control, "SetAVTransportURI", &args).await?;
    soap(&client, &control, "Play", "<Speed>1</Speed>").await?;
    let mut seek_to = (load.position > 5.0).then_some(load.position);
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    let (mut failures, mut waiting, mut has_played) = (0, 0, false);
    loop {
        tokio::select! {
            command = commands.recv() => {
                let done = match command {
                    Some(Control::Play) => soap(&client, &control, "Play", "<Speed>1</Speed>").await,
                    Some(Control::Pause) => soap(&client, &control, "Pause", "").await,
                    Some(Control::Seek(to)) => soap(&client, &control, "Seek", &format!("<Unit>REL_TIME</Unit><Target>{}</Target>", clock(to))).await,
                    None | Some(Control::Stop) => {
                        let _ = soap(&client, &control, "Stop", "").await;
                        return Ok(());
                    }
                };
                // a set that can't pause or seek this video keeps playing; that isn't the end of casting
                if let Err(e) = done {
                    status.lock().unwrap().error = Some(e);
                }
            }
            _ = tick.tick() => {
                let state = soap(&client, &control, "GetTransportInfo", "").await;
                let at = soap(&client, &control, "GetPositionInfo", "").await;
                let (Ok(state), Ok(at)) = (state, at) else {
                    failures += 1;
                    if failures >= 5 {
                        return Err("The television stopped answering.".into());
                    }
                    continue;
                };
                failures = 0;
                let state = tag(&state, "CurrentTransportState").unwrap_or("").to_owned();
                if state == "PLAYING" {
                    has_played = true;
                    if let Some(to) = seek_to.take() {
                        let _ = soap(&client, &control, "Seek", &format!("<Unit>REL_TIME</Unit><Target>{}</Target>", clock(to))).await;
                        continue;
                    }
                }
                let mut s = status.lock().unwrap();
                if let Some(t) = tag(&at, "RelTime").and_then(seconds)
                    && (t > 0.0 || has_played)
                    && seek_to.is_none()
                    && state != "STOPPED"
                {
                    s.position = t;
                }
                if let Some(d) = tag(&at, "TrackDuration").and_then(seconds).filter(|d| *d > 0.0) {
                    s.duration = d;
                }
                match state.as_str() {
                    "PLAYING" => s.state = "playing".into(),
                    "PAUSED_PLAYBACK" => s.state = "paused".into(),
                    "TRANSITIONING" => s.state = "buffering".into(),
                    "STOPPED" | "NO_MEDIA_PRESENT" if has_played => {
                        s.state = "ended".into();
                        return Ok(());
                    }
                    _ => {
                        waiting += 1;
                        if !has_played && waiting > 20 {
                            return Err("The television never started the video. It may not support this format.".into());
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_description_and_stays_on_that_machine() {
        let at = reqwest::Url::parse("http://192.168.1.9:1400/desc.xml").unwrap();
        let xml = "<root><device><friendlyName>Den &amp; TV</friendlyName><serviceList>\
            <service><serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType><controlURL>/rc</controlURL></service>\
            <service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType><controlURL>/av/control</controlURL></service>\
            </serviceList></device></root>";
        assert_eq!(read_description(xml, &at), Some(("Den & TV".into(), "http://192.168.1.9:1400/av/control".into())));
        assert_eq!(read_description(&xml.replace("/av/control", "http://10.0.0.1/x"), &at), None);
        let from: IpAddr = "192.168.1.9".parse().unwrap();
        assert!(location_of("HTTP/1.1 200 OK\r\nLOCATION: http://192.168.1.9:1400/desc.xml\r\n", from).is_some());
        assert!(location_of("HTTP/1.1 200 OK\r\nLocation: http://192.168.1.10/desc.xml\r\n", from).is_none());
    }

    #[test]
    fn clock_times_round_trip() {
        assert_eq!(clock(3723.9), "01:02:03");
        assert_eq!(seconds("01:02:03"), Some(3723.0));
        assert_eq!(seconds("NOT_IMPLEMENTED"), None);
    }
}
