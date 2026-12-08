//! Implicit-grant login. AniList redirects to http://127.0.0.1:PORT/callback with the
//! token in the URL fragment. Browsers never send fragments to servers, so the callback
//! page runs a few lines of JS that forwards the fragment to /token on the same listener.
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

pub const PORT: u16 = 47821;
pub const CLIENT_ID: u32 = 59172;

pub fn auth_url() -> String {
    format!("https://anilist.co/api/v2/oauth/authorize?client_id={CLIENT_ID}&response_type=token")
}

const PAGE: &str = "<!doctype html><meta charset=utf-8><title>Koma</title>\
<body style=\"font-family:Segoe UI,sans-serif;background:#0e0f13;color:#e8e9ee;display:grid;place-items:center;height:100vh;margin:0\">\
<h2 id=m>Signing you in…</h2>\
<script>fetch('/token?'+location.hash.slice(1)).then(function(){document.getElementById('m').textContent='Signed in. You can close this tab and go back to Koma.'}).catch(function(){document.getElementById('m').textContent='Something went wrong. Try again from Koma.'})</script>";

/// Pull `access_token` out of a request line like `GET /token?access_token=abc&x=y HTTP/1.1`.
pub fn token_from_request_line(line: &str) -> Option<String> {
    let path = line.split_whitespace().nth(1)?;
    let query = path.strip_prefix("/token?")?;
    query
        .split('&')
        .find_map(|kv| kv.strip_prefix("access_token="))
        .filter(|t| {
            !t.is_empty()
                && t.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
        })
        .map(str::to_owned)
}

fn respond(mut s: TcpStream, status: &str, ctype: &str, body: &str) {
    let _ = write!(
        s,
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

/// Blocks until a token arrives or the timeout passes. Run on a blocking thread.
pub fn wait_for_token(port: u16, timeout: Duration) -> Result<String, String> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("couldn't listen on port {port}: {e}"))?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let end = Instant::now() + timeout;
    while Instant::now() < end {
        match listener.accept() {
            Ok((mut s, _)) => {
                let _ = s.set_nonblocking(false);
                let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let line = req.lines().next().unwrap_or("");
                if line.contains(" /callback") {
                    respond(s, "200 OK", "text/html; charset=utf-8", PAGE);
                } else if let Some(t) = token_from_request_line(line) {
                    respond(s, "200 OK", "text/plain", "ok");
                    return Ok(t);
                } else {
                    respond(s, "404 Not Found", "text/plain", "no");
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("login timed out".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_token() {
        let l = "GET /token?access_token=ab-C_1.x&token_type=Bearer&expires_in=1 HTTP/1.1";
        assert_eq!(token_from_request_line(l).as_deref(), Some("ab-C_1.x"));
    }

    #[test]
    fn rejects_bad_tokens() {
        assert_eq!(
            token_from_request_line("GET /token?access_token= HTTP/1.1"),
            None
        );
        assert_eq!(
            token_from_request_line("GET /token?access_token=a<b HTTP/1.1"),
            None
        );
        assert_eq!(
            token_from_request_line("GET /other?access_token=abc HTTP/1.1"),
            None
        );
    }

    #[test]
    fn full_flow_over_a_socket() {
        let port = 47922;
        let h = std::thread::spawn(move || wait_for_token(port, Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(300));
        let get = |path: &str| {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            out
        };
        assert!(get("/callback").contains("Signing you in"));
        assert!(get("/nope").starts_with("HTTP/1.1 404"));
        get("/token?access_token=tok123&token_type=Bearer");
        assert_eq!(h.join().unwrap().unwrap(), "tok123");
    }
}
