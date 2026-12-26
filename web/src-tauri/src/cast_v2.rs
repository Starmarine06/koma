//! The Chromecast side of casting: finding devices (mDNS) and driving the built-in media receiver
//! over Google's Cast protocol (JSON messages in a small protobuf envelope on TLS).
use crate::cast::{Control, Device, Load, Shared, Status, Target};
use serde_json::{Value, json};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio_rustls::rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme, crypto};

const CONNECTION: &str = "urn:x-cast:com.google.cast.tp.connection";
const HEARTBEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
const RECEIVER: &str = "urn:x-cast:com.google.cast.receiver";
const MEDIA: &str = "urn:x-cast:com.google.cast.media";
/// Google's own player, present on every Cast device.
const PLAYER_APP: &str = "CC1AD845";
const SENDER: &str = "sender-koma";
const PLATFORM: &str = "receiver-0";

pub async fn discover(wait: Duration) -> Vec<Device> {
    let Ok(mdns) = mdns_sd::ServiceDaemon::new() else { return Vec::new() };
    let Ok(found) = mdns.browse("_googlecast._tcp.local.") else { return Vec::new() };
    let mut out: Vec<Device> = Vec::new();
    let until = tokio::time::Instant::now() + wait;
    while let Ok(Ok(event)) = tokio::time::timeout_at(until, found.recv_async()).await {
        let mdns_sd::ServiceEvent::ServiceResolved(info) = event else { continue };
        let Some(ip) = info.get_addresses_v4().into_iter().next() else { continue };
        let name = info
            .get_property_val_str("fn")
            .unwrap_or_else(|| info.get_fullname().split('.').next().unwrap_or("Chromecast"))
            .to_owned();
        let addr = SocketAddr::new(IpAddr::V4(ip), info.get_port());
        let id = format!("cc:{addr}");
        if !out.iter().any(|d| d.id == id) {
            out.push(Device { id, name, kind: "chromecast", target: Target::Chromecast(addr) });
        }
    }
    let _ = mdns.shutdown();
    out
}

/// Cast devices sign their own certificates, so there is nothing to check them against.
/// The connection is only ever to a device on the local network that the user picked.
#[derive(Debug)]
struct AnyCert(Arc<crypto::CryptoProvider>);

impl ServerCertVerifier for AnyCert {
    fn verify_server_cert(&self, _: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, tokio_rustls::rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, tokio_rustls::rustls::Error> {
        crypto::verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, tokio_rustls::rustls::Error> {
        crypto::verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

fn varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn read_varint(b: &[u8], at: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *b.get(*at)?;
        *at += 1;
        v |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(v);
        }
    }
    None
}

/// One message with its 4-byte length in front.
fn encode(source: &str, dest: &str, namespace: &str, payload: &str) -> Vec<u8> {
    let mut m = Vec::new();
    m.extend([0x08, 0]); // protocol version
    for (tag, s) in [(0x12u8, source), (0x1a, dest), (0x22, namespace)] {
        m.push(tag);
        varint(&mut m, s.len() as u64);
        m.extend_from_slice(s.as_bytes());
    }
    m.extend([0x28, 0]); // payload is text
    m.push(0x32);
    varint(&mut m, payload.len() as u64);
    m.extend_from_slice(payload.as_bytes());
    let mut out = (m.len() as u32).to_be_bytes().to_vec();
    out.extend(m);
    out
}

#[derive(Debug, PartialEq)]
struct Message {
    source: String,
    namespace: String,
    payload: String,
}

fn decode(b: &[u8]) -> Option<Message> {
    let mut at = 0;
    let mut m = Message { source: String::new(), namespace: String::new(), payload: String::new() };
    while at < b.len() {
        let key = read_varint(b, &mut at)?;
        match key & 7 {
            0 => {
                read_varint(b, &mut at)?;
            }
            2 => {
                let len = usize::try_from(read_varint(b, &mut at)?).ok()?;
                let end = at.checked_add(len).filter(|&e| e <= b.len())?;
                let text = || String::from_utf8_lossy(&b[at..end]).into_owned();
                match key >> 3 {
                    2 => m.source = text(),
                    4 => m.namespace = text(),
                    6 => m.payload = text(),
                    _ => {}
                }
                at = end;
            }
            _ => return None,
        }
    }
    Some(m)
}

async fn read_message(r: &mut (impl AsyncRead + Unpin)) -> Option<Message> {
    let len = r.read_u32().await.ok()? as usize;
    if len > 1 << 20 {
        return None;
    }
    let mut b = vec![0; len];
    r.read_exact(&mut b).await.ok()?;
    decode(&b)
}

fn load_request(load: &Load, session: &str) -> Value {
    let mut media = json!({
        "contentId": load.url,
        "contentType": load.content_type,
        "streamType": "BUFFERED",
        "metadata": { "metadataType": 0, "title": load.title },
    });
    let mut req = json!({ "type": "LOAD", "requestId": 2, "sessionId": session, "autoplay": true, "currentTime": load.position });
    if let Some(url) = &load.subtitles {
        media["tracks"] = json!([{ "trackId": 1, "type": "TEXT", "subtype": "SUBTITLES", "name": "Subtitles", "language": "en-US",
            "trackContentId": url, "trackContentType": "text/vtt" }]);
        media["textTrackStyle"] = json!({ "backgroundColor": "#00000000", "edgeType": "OUTLINE", "edgeColor": "#000000FF" });
        req["activeTrackIds"] = json!([1]);
    }
    req["media"] = media;
    req
}

/// What the device is playing, as far as we know it.
#[derive(Default)]
struct Playing {
    transport: Option<String>,
    session: Option<String>,
    media_session: Option<i64>,
}

enum Next {
    Nothing,
    /// The player app is up: connect to it and load the video.
    Launched(String, String),
    Pong,
}

/// Takes one message from the device and updates what we show.
fn apply(playing: &mut Playing, status: &mut Status, msg: &Message) -> Result<Next, String> {
    let Ok(v) = serde_json::from_str::<Value>(&msg.payload) else { return Ok(Next::Nothing) };
    let kind = v["type"].as_str().unwrap_or("");
    match (msg.namespace.as_str(), kind) {
        (HEARTBEAT, "PING") => return Ok(Next::Pong),
        (CONNECTION, "CLOSE") if playing.transport.as_deref() == Some(msg.source.as_str()) => {
            status.state = "ended".into();
        }
        (RECEIVER, "LAUNCH_ERROR") => return Err("The device couldn't open its video player.".into()),
        (RECEIVER, "RECEIVER_STATUS") => {
            let app = v["status"]["applications"].as_array().and_then(|a| a.iter().find(|a| a["appId"] == PLAYER_APP));
            match app {
                Some(a) if playing.transport.is_none() => {
                    let (Some(t), Some(s)) = (a["transportId"].as_str(), a["sessionId"].as_str()) else { return Ok(Next::Nothing) };
                    playing.transport = Some(t.to_owned());
                    playing.session = Some(s.to_owned());
                    return Ok(Next::Launched(t.to_owned(), s.to_owned()));
                }
                // somebody started something else on the television
                None if playing.transport.is_some() => status.state = "ended".into(),
                _ => {}
            }
        }
        (MEDIA, "LOAD_FAILED") => return Err("The device can't play this video. Try another quality or source.".into()),
        (MEDIA, "MEDIA_STATUS") => {
            let Some(m) = v["status"].as_array().and_then(|a| a.first()) else { return Ok(Next::Nothing) };
            if let Some(id) = m["mediaSessionId"].as_i64() {
                playing.media_session = Some(id);
            }
            if let Some(t) = m["currentTime"].as_f64() {
                status.position = t;
            }
            if let Some(d) = m["media"]["duration"].as_f64() {
                status.duration = d;
            }
            match (m["playerState"].as_str(), m["idleReason"].as_str()) {
                (Some("PLAYING"), _) => status.state = "playing".into(),
                (Some("PAUSED"), _) => status.state = "paused".into(),
                (Some("BUFFERING"), _) => status.state = "buffering".into(),
                (Some("IDLE"), Some("FINISHED")) => {
                    status.state = "ended".into();
                    status.position = status.duration;
                }
                (Some("IDLE"), Some("ERROR")) => return Err("The device stopped with a playback error.".into()),
                (Some("IDLE"), Some("CANCELLED" | "INTERRUPTED")) => status.state = "ended".into(),
                _ => {}
            }
        }
        _ => {}
    }
    Ok(Next::Nothing)
}

struct Writer<W>(W);

impl<W: AsyncWrite + Unpin> Writer<W> {
    async fn send(&mut self, dest: &str, namespace: &str, payload: Value) -> Result<(), String> {
        let bytes = encode(SENDER, dest, namespace, &payload.to_string());
        let write = async {
            self.0.write_all(&bytes).await?;
            self.0.flush().await
        };
        match tokio::time::timeout(Duration::from_secs(5), write).await {
            Ok(Ok(())) => Ok(()),
            _ => Err("Lost the connection to the device.".into()),
        }
    }
}

pub async fn run(addr: SocketAddr, load: Load, control: mpsc::UnboundedReceiver<Control>, status: Shared<Status>) -> Result<(), String> {
    let provider = Arc::new(crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AnyCert(provider)))
        .with_no_client_auth();
    let connect = async {
        let tcp = TcpStream::connect(addr).await?;
        TlsConnector::from(Arc::new(config)).connect(ServerName::IpAddress(addr.ip().into()), tcp).await
    };
    let tls = tokio::time::timeout(Duration::from_secs(10), connect)
        .await
        .map_err(|_| "The device didn't answer.")?
        .map_err(|e| format!("Couldn't connect to the device: {e}"))?;
    drive(tls, load, control, status).await
}

/// The conversation with the device once connected.
async fn drive<S>(stream: S, load: Load, mut control: mpsc::UnboundedReceiver<Control>, status: Shared<Status>) -> Result<(), String>
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (mut read, write) = tokio::io::split(stream);
    let mut w = Writer(write);
    let (tx, mut incoming) = mpsc::unbounded_channel();
    let reader = tokio::spawn(async move {
        while let Some(m) = read_message(&mut read).await {
            if tx.send(m).is_err() {
                break;
            }
        }
    });
    let result = async {
        w.send(PLATFORM, CONNECTION, json!({ "type": "CONNECT" })).await?;
        w.send(PLATFORM, RECEIVER, json!({ "type": "LAUNCH", "appId": PLAYER_APP, "requestId": 1 })).await?;
        let mut playing = Playing::default();
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        let mut heard = Instant::now();
        let started = Instant::now();
        let mut ticks = 0u32;
        let mut request = 10u32;
        // a stop asked for before the player app reported in: wait a moment so it can be stopped
        let mut stopping: Option<Instant> = None;
        loop {
            tokio::select! {
                msg = incoming.recv() => {
                    let msg = msg.ok_or("Lost the connection to the device.")?;
                    heard = Instant::now();
                    let next = apply(&mut playing, &mut status.lock().unwrap(), &msg)?;
                    match next {
                        Next::Pong => w.send(&msg.source, HEARTBEAT, json!({ "type": "PONG" })).await?,
                        Next::Launched(_, session) if stopping.is_some() => {
                            w.send(PLATFORM, RECEIVER, json!({ "type": "STOP", "sessionId": session, "requestId": 3 })).await?;
                            break;
                        }
                        Next::Launched(transport, session) => {
                            w.send(&transport, CONNECTION, json!({ "type": "CONNECT" })).await?;
                            w.send(&transport, MEDIA, load_request(&load, &session)).await?;
                        }
                        Next::Nothing => {}
                    }
                }
                command = control.recv(), if stopping.is_none() => {
                    request += 1;
                    if matches!(command, None | Some(Control::Stop)) {
                        let Some(s) = &playing.session else {
                            stopping = Some(Instant::now());
                            continue;
                        };
                        w.send(PLATFORM, RECEIVER, json!({ "type": "STOP", "sessionId": s, "requestId": request })).await?;
                        break;
                    }
                    let (Some(t), Some(id)) = (playing.transport.clone(), playing.media_session) else { continue };
                    let body = match command {
                        Some(Control::Play) => json!({ "type": "PLAY" }),
                        Some(Control::Pause) => json!({ "type": "PAUSE" }),
                        Some(Control::Seek(to)) => json!({ "type": "SEEK", "currentTime": to }),
                        None | Some(Control::Stop) => break,
                    };
                    let mut body = body;
                    body["mediaSessionId"] = id.into();
                    body["requestId"] = request.into();
                    w.send(&t, MEDIA, body).await?;
                }
                _ = tick.tick() => {
                    ticks += 1;
                    if stopping.is_some_and(|at| at.elapsed() > Duration::from_secs(2)) {
                        break;
                    }
                    if heard.elapsed() > Duration::from_secs(20) {
                        return Err("The device stopped answering.".into());
                    }
                    if playing.media_session.is_none() && started.elapsed() > Duration::from_secs(45) {
                        return Err("The device never started the video.".into());
                    }
                    if ticks % 5 == 0 {
                        w.send(PLATFORM, HEARTBEAT, json!({ "type": "PING" })).await?;
                    }
                    if let (Some(t), Some(_)) = (playing.transport.clone(), playing.media_session) {
                        request += 1;
                        w.send(&t, MEDIA, json!({ "type": "GET_STATUS", "requestId": request })).await?;
                    }
                }
            }
            if status.lock().unwrap().state == "ended" {
                break;
            }
        }
        Ok(())
    }
    .await;
    reader.abort();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn stopping_while_it_starts_still_closes_the_player() {
        let (ours, mut theirs) = tokio::io::duplex(64 * 1024);
        let (tx, rx) = mpsc::unbounded_channel();
        let load = Load { url: "u".into(), content_type: "video/mp4".into(), title: "t".into(), position: 0.0, subtitles: None };
        let task = tokio::spawn(drive(ours, load, rx, Default::default()));
        read_message(&mut theirs).await.unwrap(); // connect
        read_message(&mut theirs).await.unwrap(); // launch
        tx.send(Control::Stop).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let up = json!({ "type": "RECEIVER_STATUS", "status": { "applications": [{ "appId": PLAYER_APP, "transportId": "t1", "sessionId": "s1" }] } });
        theirs.write_all(&encode(PLATFORM, SENDER, RECEIVER, &up.to_string())).await.unwrap();
        loop {
            let m = tokio::time::timeout(Duration::from_secs(5), read_message(&mut theirs)).await.unwrap().expect("a stop");
            assert!(!m.payload.contains("LOAD"));
            if m.payload.contains("\"STOP\"") {
                break;
            }
        }
        task.await.unwrap().unwrap();
    }

    #[test]
    fn messages_survive_the_round_trip() {
        let long = "x".repeat(400);
        let bytes = encode("a", "b", MEDIA, &long);
        assert_eq!(u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize, bytes.len() - 4);
        assert_eq!(decode(&bytes[4..]), Some(Message { source: "a".into(), namespace: MEDIA.into(), payload: long }));
        assert_eq!(decode(&[0x12, 0xff, 0xff]), None);
    }

    /// A pretend Chromecast: it launches the player, takes the video, reports progress and accepts a pause.
    #[tokio::test]
    async fn plays_pauses_and_stops() {
        let (ours, mut theirs) = tokio::io::duplex(64 * 1024);
        let (tx, rx) = mpsc::unbounded_channel();
        let status: Shared<Status> = Default::default();
        let load = Load { url: "http://pc/v".into(), content_type: "video/mp4".into(), title: "Ep 1".into(), position: 30.0, subtitles: Some("http://pc/sub.vtt".into()) };
        let task = tokio::spawn(drive(ours, load, rx, status.clone()));

        async fn expect(s: &mut tokio::io::DuplexStream, kind: &str) -> (Message, Value) {
            loop {
                let m = tokio::time::timeout(Duration::from_secs(10), read_message(s)).await.unwrap().expect("a message");
                let v: Value = serde_json::from_str(&m.payload).unwrap();
                if v["type"] == kind {
                    return (m, v);
                }
            }
        }
        async fn say(s: &mut tokio::io::DuplexStream, from: &str, ns: &str, v: Value) {
            s.write_all(&encode(from, SENDER, ns, &v.to_string())).await.unwrap();
        }

        expect(&mut theirs, "LAUNCH").await;
        say(&mut theirs, PLATFORM, RECEIVER, json!({ "type": "RECEIVER_STATUS", "status": { "applications": [{ "appId": PLAYER_APP, "transportId": "t1", "sessionId": "s1" }] } })).await;
        let (_, l) = expect(&mut theirs, "LOAD").await;
        assert_eq!(l["media"]["contentId"], "http://pc/v");
        assert_eq!(l["currentTime"], 30.0);
        assert_eq!(l["activeTrackIds"], json!([1]));
        assert_eq!(l["media"]["tracks"][0]["trackContentId"], "http://pc/sub.vtt");
        say(&mut theirs, "t1", MEDIA, json!({ "type": "MEDIA_STATUS", "status": [{ "mediaSessionId": 7, "playerState": "PLAYING", "currentTime": 31.5, "media": { "duration": 1440.0 } }] })).await;
        expect(&mut theirs, "GET_STATUS").await;
        tx.send(Control::Pause).unwrap();
        let (_, p) = expect(&mut theirs, "PAUSE").await;
        assert_eq!(p["mediaSessionId"], 7);
        tx.send(Control::Stop).unwrap();
        expect(&mut theirs, "STOP").await;
        task.await.unwrap().unwrap();
        let s = status.lock().unwrap();
        assert_eq!((s.state.as_str(), s.position, s.duration), ("playing", 31.5, 1440.0));
    }
}
