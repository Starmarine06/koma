//! The APK engine: runs Mihon extensions on a Java host (Suwayomi-Server) that Koma starts on demand,
//! hidden, bound to 127.0.0.1 on a free port. Koma does the repo and APK handling itself.
//!
//! Extensions are Android code. The host's own dex converter produces bytecode current extensions can't
//! run, so Koma converts each APK itself (Enjarify, plus generic signatures restored from the dex) and
//! swaps that jar in before the extension is used.
use include_dir::{Dir, include_dir};
use koma_core::*;
use koma_ext::{index::ApkSourceRef, net};
use serde::Serialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use crate::Emit;
use tokio::io::AsyncWriteExt;
use tokio::process::{Child, Command};

static ENJARIFY: Dir = include_dir!("$CARGO_MANIFEST_DIR/engine/enjarify");
const SIGFIX: &str = include_str!("../engine/sigfix.py");
/// Aniyomi source API, stand-ins and the host that serves anime extensions (built from engine/anime).
const ANIME_HOST: &[u8] = include_bytes!("../engine/koma-anime.jar");

pub const JAR_URL: &str = "https://github.com/Suwayomi/Suwayomi-Server/releases/download/v2.4.2373/Suwayomi-Server-v2.4.2373.jar";
pub const JAR_SHA256: &str = "dd05d523cc785b7acf90c9feac0bc84c53d5fb3af5ab2a33653646e2076e5217";
#[cfg(windows)]
const PY_URL: &str = "https://www.python.org/ftp/python/3.13.5/python-3.13.5-embed-amd64.zip";
/// SHA-256 of PY_URL, from python.org's SPDX file for that archive (python-3.13.5-embed-amd64.zip.spdx.json),
/// and matched against a download of the archive.
#[cfg(windows)]
const PY_SHA256: &str = "7d2650fd9d1b9d002d4a315d5f354247fd6a44f30517c7ef577b08f57a0fb6d9";
const JRE_API: &str = if cfg!(windows) {
    "https://api.adoptium.net/v3/assets/latest/21/hotspot?architecture=x64&image_type=jre&os=windows&vendor=eclipse"
} else if cfg!(target_arch = "aarch64") {
    "https://api.adoptium.net/v3/assets/latest/21/hotspot?architecture=aarch64&image_type=jre&os=linux&vendor=eclipse"
} else {
    "https://api.adoptium.net/v3/assets/latest/21/hotspot?architecture=x64&image_type=jre&os=linux&vendor=eclipse"
};
const JAVA_BIN: &str = if cfg!(windows) { "java.exe" } else { "java" };
const MAX_APK: u64 = 120 * 1024 * 1024;
/// Largest file each download may be. A download past its limit is deleted and fails.
const MAX_JAR: u64 = 100 * 1024 * 1024;
const MAX_JRE: u64 = 400 * 1024 * 1024;
const MAX_PYTHON: u64 = 80 * 1024 * 1024;
#[cfg(windows)]
const NO_WINDOW: u32 = 0x0800_0000;

#[derive(Default)]
struct Running {
    child: Option<Child>,
    port: u16,
    host_port: u16,
    /// Token the anime host requires on every call. New for each launch of the host.
    host_token: String,
    /// Password the manga engine (Suwayomi) requires, sent as basic auth. New for each launch.
    manga_password: String,
    /// Anime extensions (package names) loaded into the running host.
    loaded: std::collections::HashSet<String>,
}

pub struct Engine {
    dir: PathBuf,
    http: reqwest::Client,
    state: tokio::sync::Mutex<Running>,
}

#[derive(Serialize, Clone)]
pub struct EngineStatus {
    pub dir: String,
    pub java: Option<String>,
    pub python: Option<String>,
    pub jar: bool,
    pub ready: bool,
    pub running: bool,
    pub missing: Vec<String>,
}

#[derive(Serialize, Clone)]
struct Progress<'a> {
    step: &'a str,
    done: u64,
    total: u64,
}

fn cmd(program: &Path) -> Command {
    let mut c = Command::new(program);
    #[cfg(windows)]
    c.creation_flags(NO_WINDOW);
    crate::host_env(c.as_std_mut());
    c.kill_on_drop(true);
    c
}

async fn probe(program: &Path, arg: &str) -> Option<String> {
    let out = tokio::time::timeout(Duration::from_secs(8), cmd(program).arg(arg).output())
        .await
        .ok()?
        .ok()?;
    let text = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned();
    out.status.success().then_some(text)
}

/// The engine's error text without the Java stack: first line, plus the first "Caused by" or exception line.
fn clean_error(msg: &str) -> String {
    let msg = msg.replace("\r\n", "\n");
    let head = msg.lines().next().unwrap_or("").trim();
    let head = head.split(" : ").last().unwrap_or(head).trim();
    let cause = msg
        .lines()
        .skip(1)
        .map(str::trim)
        .find(|l| l.starts_with("Caused by:") || l.contains("Exception") || l.contains("Error"))
        .unwrap_or("");
    let s = if cause.is_empty() || head.contains(cause) {
        head.to_string()
    } else {
        format!("{head} ({cause})")
    };
    s.chars().take(300).collect()
}

const MANGA_USER: &str = "koma";

/// Address prefix the app uses for manga-engine images. It has no port or password, so it is the same on
/// every launch and can be stored in the image cache key and in downloads.
pub const ENGINE_PREFIX: &str = "koma-engine:";

pub fn is_engine_url(u: &str) -> bool {
    u.starts_with(ENGINE_PREFIX)
}

static SHARED: std::sync::OnceLock<Arc<Engine>> = std::sync::OnceLock::new();

/// Makes the engine available to the image and download fetchers, which get their requests by URL
/// and can't reach the app's state directly. Called once at startup.
pub fn share(engine: Arc<Engine>) {
    let _ = SHARED.set(engine);
}

/// Fetches an engine image by its engine address (see `engine_url`), with the engine's credentials.
pub async fn engine_image(url: &str) -> Result<reqwest::Response, String> {
    SHARED
        .get()
        .ok_or("the extension engine isn't set up")?
        .get_image(url)
        .await
}

/// Only covers and pages. Anything else on the engine's API, including encoded ways of climbing out of
/// these paths, is refused: sources choose these addresses and they are fetched with the password.
fn is_image_path(rel: &str) -> bool {
    let path = rel.split(['?', '#']).next().unwrap_or("");
    path.starts_with("/api/v1/manga/")
        && !path.contains("..")
        && !path.contains(['%', '\\'])
        && !path.chars().any(char::is_control)
        && (path.ends_with("/thumbnail") || path.contains("/page/"))
}

/// The app-facing address for an engine path such as `/api/v1/manga/1/thumbnail`.
pub fn engine_url(p: &str) -> String {
    if p.starts_with("http") {
        p.to_owned()
    } else if p.starts_with('/') {
        format!("{ENGINE_PREFIX}{p}")
    } else {
        format!("{ENGINE_PREFIX}/{p}")
    }
}

/// Writes a file only this user can read.
fn write_private(path: &std::path::Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(path)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .map_err(|e| format!("couldn't write the engine settings: {e}"))
}

/// 32 random bytes from the operating system, as hex. Used as the anime host's per-launch token.
fn random_token() -> Result<String, String> {
    let mut b = [0u8; 32];
    #[cfg(windows)]
    {
        use windows_sys::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
        // SAFETY: the buffer is 32 bytes and lives for the call; a null algorithm handle selects the system RNG.
        let status = unsafe { BCryptGenRandom(std::ptr::null_mut(), b.as_mut_ptr(), b.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
        if status != 0 {
            return Err("couldn't read random bytes".into());
        }
    }
    #[cfg(not(windows))]
    {
        use std::io::Read;
        std::fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut b))
            .map_err(|e| format!("couldn't read random bytes: {e}"))?;
    }
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

fn free_port() -> Result<u16, String> {
    std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .map_err(|e| e.to_string())
}

impl Engine {
    pub fn new(dir: PathBuf) -> Arc<Self> {
        let http = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(180))
            .build()
            .expect("engine http client");
        Arc::new(Self {
            dir,
            http,
            state: Default::default(),
        })
    }

    fn jar(&self) -> PathBuf {
        self.dir.join("Suwayomi-Server.jar")
    }
    fn data(&self) -> PathBuf {
        self.dir.join("data")
    }
    fn pyroot(&self) -> PathBuf {
        self.dir.join("python")
    }
    /// Not named "jre": the class scanner behind Suwayomi's GraphQL skips paths with a `jre` folder and finds no classes.
    fn jre(&self) -> PathBuf {
        self.dir.join("java21")
    }
    fn tools(&self) -> PathBuf {
        self.dir.join("tools")
    }

    async fn java(&self) -> Option<(PathBuf, String)> {
        let own = self.jre().join("bin").join(JAVA_BIN);
        for p in [own, PathBuf::from("java")] {
            if let Some(out) = probe(&p, "-version").await {
                // `openjdk version "21.0.4"`
                let major: u32 = out
                    .split('"')
                    .nth(1)
                    .and_then(|v| v.split('.').next())
                    .and_then(|m| m.parse().ok())
                    .unwrap_or(0);
                if major >= 21 {
                    return Some((p, format!("Java {major}")));
                }
            }
        }
        None
    }

    async fn python(&self) -> Option<(PathBuf, String)> {
        let own = self.pyroot().join("python.exe");
        for p in [own, PathBuf::from("python3"), PathBuf::from("python"), PathBuf::from("py")] {
            if let Some(out) = probe(&p, "--version").await
                && out.trim().starts_with("Python 3")
            {
                return Some((p, out.trim().to_string()));
            }
        }
        None
    }

    pub async fn status(&self) -> EngineStatus {
        let java = self.java().await.map(|j| j.1);
        let python = self.python().await.map(|p| p.1);
        let jar = self.jar().is_file();
        let mut missing = vec![];
        if java.is_none() {
            missing.push("Java 21".into())
        }
        if python.is_none() {
            missing.push("Python 3".into())
        }
        if !jar {
            missing.push("Extension host".into())
        }
        let running = self.state.lock().await.child.is_some();
        EngineStatus {
            dir: self.dir.display().to_string(),
            ready: missing.is_empty(),
            java,
            python,
            jar,
            running,
            missing,
        }
    }

    /// Starts the host if it isn't running and returns its port.
    /// The port of the running engine, if it is running. Holds the lock only for this check.
    async fn running_port(&self) -> Result<Option<u16>, String> {
        let mut st = self.state.lock().await;
        if let Some(c) = st.child.as_mut() {
            if c.try_wait().map_err(|e| e.to_string())?.is_none() {
                return Ok(Some(st.port));
            }
            st.child = None;
        }
        Ok(None)
    }

    pub async fn ensure_running(&self) -> Result<u16, String> {
        if let Some(port) = self.running_port().await? {
            return Ok(port);
        }
        if !self.jar().is_file() {
            return Err("The extension engine isn't set up yet. Open Settings, Sources.".into());
        }
        // Probing Java and reaping old processes can take seconds, so the lock is not held for them.
        let (java, _) = self.java().await.ok_or("Java 21 or newer is needed for Android extensions. Set up the engine in Settings, Sources.")?;
        self.reap_stale().await;
        let mut st = self.state.lock().await;
        // another call may have started the engine while this one was probing
        if let Some(c) = st.child.as_mut() {
            if c.try_wait().map_err(|e| e.to_string())?.is_none() {
                return Ok(st.port);
            }
            st.child = None;
        }
        let port = free_port()?;
        let host_port = free_port()?;
        let host_token = random_token()?;
        let manga_password = random_token()?;
        std::fs::create_dir_all(self.data()).map_err(|e| e.to_string())?;
        // the host jar is only written while nothing has it open
        let host_jar = self.tools().join("koma-anime.jar");
        if std::fs::read(&host_jar)
            .map(|b| b != ANIME_HOST)
            .unwrap_or(true)
        {
            std::fs::create_dir_all(self.tools()).map_err(|e| e.to_string())?;
            std::fs::write(&host_jar, ANIME_HOST)
                .map_err(|e| format!("couldn't write the anime host: {e}"))?;
        }
        let sep = if cfg!(windows) { ';' } else { ':' };
        let cp = format!("{}{sep}{}", self.jar().display(), host_jar.display());
        let log = std::fs::File::create(self.dir.join("engine.log")).map_err(|e| e.to_string())?;
        let log2 = log.try_clone().map_err(|e| e.to_string())?;
        let p = |k: &str, v: &str| format!("-Dsuwayomi.tachidesk.config.server.{k}={v}");
        let secrets = self.dir.join("java.args");
        write_private(&secrets, &p("authPassword", &manga_password))?;
        let child = cmd(&java)
            .arg(format!("@{}", secrets.display()))
            .args([
                "-Xmx768m",
                "-XX:+UnlockDiagnosticVMOptions",
                "-XX:-BytecodeVerificationRemote",
                "--enable-native-access=ALL-UNNAMED",
            ])
            .arg(format!("-Dkoma.host.port={host_port}"))
            // the token goes in the environment, which other users' processes can't read, not in the command line
            .env("KOMA_HOST_TOKEN", &host_token)
            .args([
                p("rootDir", &self.data().display().to_string()),
                p("ip", "127.0.0.1"),
                p("port", &port.to_string()),
                p("webUIEnabled", "false"),
                p("systemTrayEnabled", "false"),
                p("initialOpenInBrowserEnabled", "false"),
                p("kcefEnabled", "false"),
                p("flareSolverrEnabled", "false"),
                // the manga engine requires a password on every request; it comes from the argument file above
                p("authMode", "BASIC_AUTH"),
                p("authUsername", MANGA_USER),
            ])
            .arg("-cp")
            .arg(cp)
            .arg("koma.HostKt")
            .current_dir(&self.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(log2))
            .spawn()
            .map_err(|e| format!("couldn't start the extension engine: {e}"))?;
        st.child = Some(child);
        st.port = port;
        st.host_port = host_port;
        st.host_token = host_token;
        st.manga_password = manga_password.clone();
        st.loaded.clear();
        drop(st);
        let up = format!("http://127.0.0.1:{port}/api/graphql");
        for _ in 0..120 {
            if self
                .http
                .post(&up)
                .basic_auth(MANGA_USER, Some(&manga_password))
                .json(&json!({"query":"{__typename}"}))
                .send()
                .await
                .is_ok_and(|r| r.status().is_success())
            {
                // Java has read it by now; no reason to leave the password on disk
                let _ = std::fs::remove_file(&secrets);
                net::set_engine_port(port);
                return Ok(port);
            }
            let mut st = self.state.lock().await;
            if let Some(c) = st.child.as_mut()
                && c.try_wait().map_err(|e| e.to_string())?.is_some()
            {
                st.child = None;
                return Err("The extension engine stopped while starting. See engine.log in the engine folder.".into());
            }
            drop(st);
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        self.stop().await;
        Err("The extension engine didn't start in time.".into())
    }

    /// Kills engine processes left behind by an earlier run (a force-closed app leaves its Java
    /// child running, which holds the engine's database locked). Matches on this engine's folder.
    #[cfg(not(windows))]
    pub async fn reap_stale(&self) -> usize {
        let dir = self.dir.display().to_string();
        let mut n = 0;
        for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
            let Ok(raw) = std::fs::read(e.path().join("cmdline")) else { continue };
            let line = String::from_utf8_lossy(&raw);
            let mut args = line.split('\0');
            let java = args.next().is_some_and(|p| Path::new(p).file_name().is_some_and(|f| f == "java"));
            // the slash keeps "engine" from matching a sibling such as "engine-old"
            if java && args.any(|a| a.contains(&format!("{dir}/"))) {
                let _ = Command::new("kill").args(["-9", &pid.to_string()]).status().await;
                n += 1;
            }
        }
        if n > 0 {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        n
    }

    #[cfg(windows)]
    pub async fn reap_stale(&self) -> usize {
        let dir = self.dir.display().to_string().replace(char::from(39), "''");
        let script = format!(
            "$n=0; Get-CimInstance Win32_Process -Filter \"Name='java.exe'\" | Where-Object {{ $_.CommandLine -like '*{dir}*' }} | ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue; $n++ }}; $n"
        );
        let out = tokio::time::timeout(
            Duration::from_secs(15),
            cmd(Path::new("powershell.exe"))
                .args(["-NoProfile", "-NonInteractive", "-Command", &script])
                .output(),
        )
        .await;
        let n = out
            .ok()
            .and_then(|o| o.ok())
            .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<usize>().ok())
            .unwrap_or(0);
        if n > 0 {
            // give Windows a moment to release the file locks
            tokio::time::sleep(Duration::from_millis(1500)).await;
        }
        n
    }

    pub async fn stop(&self) {
        let mut st = self.state.lock().await;
        if let Some(mut c) = st.child.take() {
            let _ = c.kill().await;
        }
        st.loaded.clear();
        net::set_engine_port(0);
    }

    /// For app exit, where there is no runtime to await on.
    pub fn kill_now(&self) {
        if let Ok(mut st) = self.state.try_lock()
            && let Some(c) = st.child.as_mut()
        {
            let _ = c.start_kill();
        }
    }

    /// The manga engine's address and the password it requires. The password is only ever sent as a request
    /// header, never put in an address, so error text and the webview never see it.
    async fn endpoint(&self) -> Result<(String, String), String> {
        let port = self.ensure_running().await?;
        let pw = self.state.lock().await.manga_password.clone();
        Ok((format!("http://127.0.0.1:{port}"), pw))
    }

    /// Fetches an image the app was given as an engine address (see `engine_url`). Only the engine's own
    /// API paths are reachable, and redirects aren't followed, so the password goes to the engine and nowhere else.
    pub async fn get_image(&self, url: &str) -> Result<reqwest::Response, String> {
        let rel = url
            .strip_prefix(ENGINE_PREFIX)
            .filter(|r| is_image_path(r))
            .ok_or("not an extension engine image")?;
        let (base, pw) = self.endpoint().await?;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            // the engine is on this machine: a system proxy must not see the request or its password
            .no_proxy()
            .build()
            .map_err(|e| e.to_string())?;
        client
            .get(format!("{base}{rel}"))
            .basic_auth(MANGA_USER, Some(pw))
            .send()
            .await
            .map_err(|e| format!("extension engine image: {e}"))
    }

    pub async fn gql(&self, query: &str, vars: Value) -> Result<Value, String> {
        let (base, pw) = self.endpoint().await?;
        let v: Value = self
            .http
            .post(format!("{base}/api/graphql"))
            .basic_auth(MANGA_USER, Some(pw))
            .json(&json!({ "query": query, "variables": vars }))
            .send()
            .await
            .map_err(|e| format!("extension engine: {e}"))?
            .json()
            .await
            .map_err(|e| format!("extension engine sent something unreadable: {e}"))?;
        if let Some(e) = v.get("errors").and_then(|e| e.get(0)) {
            return Err(clean_error(
                e.get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown engine error"),
            ));
        }
        Ok(v.get("data").cloned().unwrap_or(Value::Null))
    }

    // ---------- setup ----------

    async fn download(
        &self,
        app: &dyn Emit,
        step: &str,
        url: &str,
        dest: &Path,
        sha256: Option<&str>,
        limit: u64,
    ) -> Result<(), String> {
        use futures_util::StreamExt;
        use sha2::{Digest, Sha256};
        net::check_url(url, Default::default())?;
        let r = net::async_client(Default::default())
            .get(url)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .error_for_status()
            .map_err(|e| e.to_string())?;
        let total = r.content_length().unwrap_or(0);
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let tmp = dest.with_extension("part");
        let mut f = tokio::fs::File::create(&tmp)
            .await
            .map_err(|e| e.to_string())?;
        let (mut hash, mut done, mut last) = (Sha256::new(), 0u64, std::time::Instant::now());
        let mut s = r.bytes_stream();
        while let Some(chunk) = s.next().await {
            let b = chunk.map_err(|e| e.to_string())?;
            done += b.len() as u64;
            if done > limit {
                drop(f);
                let _ = std::fs::remove_file(&tmp);
                return Err(format!("{step}: the download is bigger than expected, so it was discarded"));
            }
            hash.update(&b);
            f.write_all(&b).await.map_err(|e| e.to_string())?;
            if last.elapsed() > Duration::from_millis(300) {
                last = std::time::Instant::now();
                app.emit("engine", serde_json::to_value(Progress { step, done, total }).unwrap_or_default());
            }
        }
        f.flush().await.map_err(|e| e.to_string())?;
        drop(f);
        let got = hex::encode(hash.finalize());
        if let Some(want) = sha256
            && !got.eq_ignore_ascii_case(want)
        {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!(
                "{step}: the download doesn't match its expected checksum, so it was discarded"
            ));
        }
        std::fs::rename(&tmp, dest).map_err(|e| e.to_string())?;
        app.emit("engine", serde_json::to_value(Progress { step, done, total: done }).unwrap_or_default());
        Ok(())
    }

    fn unzip(zip: &Path, to: &Path, strip_top: bool) -> Result<(), String> {
        let mut z = zip::ZipArchive::new(std::fs::File::open(zip).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        for i in 0..z.len() {
            let mut e = z.by_index(i).map_err(|e| e.to_string())?;
            let Some(name) = e.enclosed_name() else {
                continue;
            };
            let rel: PathBuf = if strip_top {
                name.components().skip(1).collect()
            } else {
                name
            };
            if rel.as_os_str().is_empty() {
                continue;
            }
            let out = to.join(rel);
            if e.is_dir() {
                std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            } else {
                if let Some(p) = out.parent() {
                    std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
                }
                std::io::copy(
                    &mut e,
                    &mut std::fs::File::create(&out).map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    /// Java for Linux comes as tar.gz, with symlinks and execute bits that the system tar keeps.
    async fn untar(archive: &Path, to: &Path) -> Result<(), String> {
        std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
        let out = cmd(Path::new("tar"))
            .arg("-xzf")
            .arg(archive)
            .arg("-C")
            .arg(to)
            .arg("--strip-components=1")
            .output()
            .await
            .map_err(|e| format!("couldn't run tar: {e}"))?;
        if !out.status.success() {
            return Err(format!("couldn't unpack Java: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        Ok(())
    }

    /// Downloads whatever is missing. Pieces are checked against a pinned or published checksum where one exists.
    pub async fn setup(&self, app: &dyn Emit) -> Result<EngineStatus, String> {
        let st = self.status().await;
        let tmp = self.dir.join("downloads");
        if !st.jar {
            self.download(
                app,
                "Extension host",
                JAR_URL,
                &self.jar(),
                Some(JAR_SHA256),
                MAX_JAR,
            )
            .await?;
        }
        if st.java.is_none() {
            let list: Value = net::async_client(Default::default())
                .get(JRE_API)
                .timeout(Duration::from_secs(30))
                .send()
                .await
                .and_then(|r| r.error_for_status())
                .map_err(|e| e.to_string())?
                .json()
                .await
                .map_err(|e| e.to_string())?;
            let pkg = list
                .get(0)
                .and_then(|a| a.pointer("/binary/package"))
                .ok_or("couldn't find a Java download")?;
            let link = pkg
                .get("link")
                .and_then(Value::as_str)
                .ok_or("couldn't find a Java download")?;
            let sum = pkg.get("checksum").and_then(Value::as_str);
            let zip = tmp.join(if cfg!(windows) { "jre.zip" } else { "jre.tar.gz" });
            self.download(app, "Java", link, &zip, sum, MAX_JRE).await?;
            let _ = std::fs::remove_dir_all(self.jre());
            if cfg!(windows) {
                Self::unzip(&zip, &self.jre(), true)?;
            } else {
                Self::untar(&zip, &self.jre()).await?;
            }
            let _ = std::fs::remove_file(&zip);
        }
        #[cfg(windows)]
        if st.python.is_none() {
            let zip = tmp.join("python.zip");
            self.download(app, "Python", PY_URL, &zip, Some(PY_SHA256), MAX_PYTHON).await?;
            let _ = std::fs::remove_dir_all(self.pyroot());
            Self::unzip(&zip, &self.pyroot(), false)?;
            let _ = std::fs::remove_file(&zip);
        }
        // python.org has no portable Linux build; the package depends on the system's python3 instead
        #[cfg(not(windows))]
        if st.python.is_none() {
            return Err("Python 3 is missing. Install it with your package manager (the package name is python3).".into());
        }
        self.write_tools()?;
        Ok(self.status().await)
    }

    /// Writes the embedded converter next to the engine and, for the bundled Python, lets it import it.
    fn write_tools(&self) -> Result<(), String> {
        let t = self.tools();
        let _ = std::fs::remove_dir_all(t.join("enjarify"));
        std::fs::create_dir_all(&t).map_err(|e| e.to_string())?;
        ENJARIFY.extract(&t).map_err(|e| e.to_string())?;
        std::fs::write(t.join("sigfix.py"), SIGFIX).map_err(|e| e.to_string())?;
        if let Ok(rd) = std::fs::read_dir(self.pyroot()) {
            for f in rd
                .flatten()
                .filter(|f| f.path().extension().is_some_and(|e| e == "_pth"))
            {
                let mut s = std::fs::read_to_string(f.path()).unwrap_or_default();
                let line = t.display().to_string();
                if !s.contains(&line) {
                    s.push_str(&format!("\n{line}\n"));
                    std::fs::write(f.path(), s).map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(())
    }

    // ---------- extensions ----------

    async fn convert(&self, apk: &Path, out: &Path) -> Result<(), String> {
        let (py, _) = self
            .python()
            .await
            .ok_or("Python 3 is needed to prepare Android extensions")?;
        self.write_tools()?;
        let t = self.tools();
        let stage = out.with_extension("stage.jar");
        let run = |args: Vec<std::ffi::OsString>| {
            let mut c = cmd(&py);
            c.args(args)
                .env("PYTHONPATH", &t)
                .env("PYTHONIOENCODING", "utf-8")
                .current_dir(&t);
            async move { tokio::time::timeout(Duration::from_secs(600), c.output()).await }
        };
        let o = run(vec![
            "-m".into(),
            "enjarify.main".into(),
            apk.into(),
            "-o".into(),
            (&stage).into(),
            "-f".into(),
        ])
        .await
        .map_err(|_| "converting the extension took too long".to_string())?
        .map_err(|e| e.to_string())?;
        if !o.status.success() || !stage.is_file() {
            return Err(format!(
                "couldn't convert the extension: {}",
                String::from_utf8_lossy(&o.stderr)
                    .lines()
                    .last()
                    .unwrap_or("unknown error")
            ));
        }
        let o = run(vec![
            t.join("sigfix.py").into(),
            apk.into(),
            (&stage).into(),
            out.into(),
        ])
        .await
        .map_err(|_| "preparing the extension took too long".to_string())?
        .map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&stage);
        if !o.status.success() || !out.is_file() {
            return Err(format!(
                "couldn't prepare the extension: {}",
                String::from_utf8_lossy(&o.stderr)
                    .lines()
                    .last()
                    .unwrap_or("unknown error")
            ));
        }
        Ok(())
    }

    fn installed_jar(&self, pkg: &str) -> Option<PathBuf> {
        let prefix = format!("{pkg}-v");
        std::fs::read_dir(self.data().join("extensions"))
            .ok()?
            .flatten()
            .filter(|f| {
                f.file_name().to_string_lossy().starts_with(&prefix)
                    && f.path().extension().is_some_and(|e| e == "jar")
            })
            .max_by_key(|f| f.metadata().and_then(|m| m.modified()).ok())
            .map(|f| f.path())
    }

    pub async fn uninstall(&self, pkg: &str) -> Result<(), String> {
        self.gql("mutation($id:String!){updateExtension(input:{id:$id,patch:{uninstall:true}}){extension{pkgName}}}", json!({"id": pkg})).await.map(|_| ())
    }

    /// Downloads an APK, installs it into the host, swaps in the converted jar and returns the sources it provides.
    pub async fn install(
        &self,
        app: &dyn Emit,
        pkg: &str,
        apk_url: &str,
        refs: &[ApkSourceRef],
    ) -> Result<Vec<ApkSourceRef>, String> {
        // first use: fetch whatever is missing (host, Java, Python) instead of making the user do it by hand
        if !self.status().await.ready {
            self.setup(app).await?;
        }
        if pkg.contains(['/', '\\']) || pkg.contains("..") {
            return Err("bad package name".into());
        }
        let apk = self.dir.join("apks").join(format!("{pkg}.apk"));
        self.download(app, "Extension", apk_url, &apk, None, MAX_APK).await?;
        if std::fs::metadata(&apk).map(|m| m.len()).unwrap_or(0) > MAX_APK {
            let _ = std::fs::remove_file(&apk);
            return Err("that extension file is too large".into());
        }
        let (base, pw) = self.endpoint().await?;
        let _ = self.uninstall(pkg).await;
        let bytes = std::fs::read(&apk).map_err(|e| e.to_string())?;
        let form = reqwest::multipart::Form::new().part(
            "file",
            reqwest::multipart::Part::bytes(bytes).file_name(format!("{pkg}.apk")),
        );
        self.http
            .post(format!("{base}/api/v1/extension/install"))
            .basic_auth(MANGA_USER, Some(pw))
            .multipart(form)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| format!("the engine refused the extension: {e}"))?;
        let jar = self
            .installed_jar(pkg)
            .ok_or("the engine didn't keep the extension")?;
        let fixed = self.dir.join("work").join(format!("{pkg}.jar"));
        std::fs::create_dir_all(fixed.parent().unwrap()).map_err(|e| e.to_string())?;
        if let Err(e) = self.convert(&apk, &fixed).await {
            let _ = self.uninstall(pkg).await;
            return Err(e);
        }
        // The host holds the jar open while it runs, so stop it, swap the file, start again.
        self.stop().await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        std::fs::copy(&fixed, &jar)
            .map_err(|e| format!("couldn't replace the extension file: {e}"))?;
        let _ = std::fs::remove_file(&fixed);
        let data = self
            .gql("{sources{nodes{id name lang}}}", Value::Null)
            .await?;
        let have: Vec<String> = data["sources"]["nodes"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|n| n["id"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let found: Vec<ApkSourceRef> = refs
            .iter()
            .filter(|r| have.contains(&r.id))
            .cloned()
            .collect();
        if found.is_empty() {
            return Err("the engine loaded the extension but it provides no sources".into());
        }
        Ok(found)
    }
}

impl Engine {
    fn anime_jar(&self, pkg: &str) -> PathBuf {
        self.dir.join("anime_ext").join(format!("{pkg}.jar"))
    }
    fn apk_file(&self, pkg: &str) -> PathBuf {
        self.dir.join("apks").join(format!("{pkg}.apk"))
    }

    async fn host_post(&self, path: &str, body: Value) -> Result<Value, String> {
        self.ensure_running().await?;
        let (port, token) = {
            let st = self.state.lock().await;
            (st.host_port, st.host_token.clone())
        };
        let r = self
            .http
            .post(format!("http://127.0.0.1:{port}{path}"))
            .header("X-Koma-Token", token)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("anime host: {e}"))?;
        let ok = r.status().is_success();
        let v: Value = r
            .json()
            .await
            .map_err(|e| format!("anime host sent something unreadable: {e}"))?;
        if ok {
            Ok(v)
        } else {
            Err(clean_error(v["error"].as_str().unwrap_or("unknown error")))
        }
    }

    /// Makes sure an installed anime extension is loaded into the running host (it forgets them on restart).
    async fn ensure_anime(&self, pkg: &str) -> Result<(), String> {
        self.ensure_running().await?;
        if self.state.lock().await.loaded.contains(pkg) {
            return Ok(());
        }
        let (jar, apk) = (self.anime_jar(pkg), self.apk_file(pkg));
        if !jar.is_file() || !apk.is_file() {
            return Err("that anime extension's files are missing; reinstall it".into());
        }
        self.host_post(
            "/load",
            json!({"apk": apk.display().to_string(), "jar": jar.display().to_string()}),
        )
        .await?;
        self.state.lock().await.loaded.insert(pkg.to_string());
        Ok(())
    }

    pub async fn anime_call(&self, pkg: &str, body: Value) -> Result<Value, String> {
        self.anime_call_at(pkg, "/call", body).await
    }

    pub async fn anime_call_at(&self, pkg: &str, path: &str, body: Value) -> Result<Value, String> {
        self.ensure_anime(pkg).await?;
        self.host_post(path, body).await
    }

    /// Installs an Aniyomi extension: download, convert, load into the host, return the sources it provides.
    pub async fn install_anime(
        &self,
        app: &dyn Emit,
        pkg: &str,
        apk_url: &str,
    ) -> Result<Vec<ApkSourceRef>, String> {
        // first use: fetch whatever is missing (host, Java, Python) instead of making the user do it by hand
        if !self.status().await.ready {
            self.setup(app).await?;
        }
        if pkg.contains(['/', '\\']) || pkg.contains("..") {
            return Err("bad package name".into());
        }
        let apk = self.apk_file(pkg);
        self.download(app, "Extension", apk_url, &apk, None, MAX_APK).await?;
        if std::fs::metadata(&apk).map(|m| m.len()).unwrap_or(0) > MAX_APK {
            let _ = std::fs::remove_file(&apk);
            return Err("that extension file is too large".into());
        }
        let jar = self.anime_jar(pkg);
        std::fs::create_dir_all(jar.parent().unwrap()).map_err(|e| e.to_string())?;
        self.convert(&apk, &jar).await?;
        self.state.lock().await.loaded.remove(pkg);
        // reloading an already running host needs a fresh class loader, which a restart gives us
        if self.state.lock().await.child.is_some() {
            self.stop().await;
        }
        let loaded = self
            .host_post(
                "/load",
                json!({"apk": apk.display().to_string(), "jar": jar.display().to_string()}),
            )
            .await
            .map_err(|e| {
                let _ = std::fs::remove_file(&jar);
                format!("couldn't load the extension: {e}")
            })?;
        self.state.lock().await.loaded.insert(pkg.to_string());
        // the extension reports its own sources; trust those over the index
        let found: Vec<ApkSourceRef> = loaded
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|n| {
                        Some(ApkSourceRef {
                            id: n["id"].as_str()?.to_string(),
                            name: n["name"].as_str()?.to_string(),
                            lang: n["lang"].as_str().unwrap_or("all").to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        if found.is_empty() {
            return Err("the extension loaded but provides no sources".into());
        }
        Ok(found)
    }

    pub fn remove_anime_files(&self, pkg: &str) {
        let _ = std::fs::remove_file(self.anime_jar(pkg));
        let _ = std::fs::remove_file(self.apk_file(pkg));
    }
}

// ---------- Source adapter ----------

pub struct ApkSource {
    engine: Arc<Engine>,
    info: SourceInfo,
    sid: String,
}

impl ApkSource {
    pub fn new(engine: Arc<Engine>, info: SourceInfo, sid: String) -> Self {
        Self { engine, info, sid }
    }

    async fn raw_prefs(&self) -> SourceResult<Vec<Value>> {
        let d = self
      .engine
      .gql(
        "query($i:LongString!){source(id:$i){preferences{__typename ... on SwitchPreference{key title summary enabled visible b:currentValue} \
         ... on CheckBoxPreference{key title summary enabled visible b:currentValue} \
         ... on EditTextPreference{key title summary enabled visible s:currentValue} \
         ... on ListPreference{key title summary enabled visible s:currentValue entries entryValues} \
         ... on MultiSelectListPreference{key title summary enabled visible m:currentValue entries entryValues}}}}",
        json!({"i": self.sid}),
      )
      .await
      .map_err(SourceError::Other)?;
        Ok(d["source"]["preferences"]
            .as_array()
            .cloned()
            .unwrap_or_default())
    }


    async fn list(&self, kind: &str, page: u32, query: Option<&str>) -> SourceResult<EntryPage> {
        let d = self
      .engine
      .gql(
        "mutation($s:LongString!,$t:FetchSourceMangaType!,$p:Int!,$q:String){fetchSourceManga(input:{source:$s,type:$t,page:$p,query:$q}){hasNextPage mangas{id title thumbnailUrl}}}",
        json!({"s": self.sid, "t": kind, "p": page, "q": query}),
      )
      .await
      .map_err(SourceError::Other)?;
        let r = &d["fetchSourceManga"];
        let entries = r["mangas"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|m| {
                        Some(Entry {
                            title: m["title"].as_str()?.to_string(),
                            url: format!("m:{}", m["id"].as_i64()?),
                            image: m["thumbnailUrl"]
                                .as_str()
                                .filter(|s| !s.is_empty())
                                .map(engine_url),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(EntryPage {
            entries,
            has_next: r["hasNextPage"].as_bool().unwrap_or(false),
        })
    }
}

fn id_of(url: &str, tag: &str) -> SourceResult<i64> {
    url.strip_prefix(tag)
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| {
            SourceError::Other(
                "that link isn't from this kind of source; pick the title again".into(),
            )
        })
}

#[async_trait::async_trait]
impl Source for ApkSource {
    fn info(&self) -> &SourceInfo {
        &self.info
    }
    async fn popular(&self, page: u32) -> SourceResult<EntryPage> {
        self.list("POPULAR", page, None).await
    }
    async fn latest(&self, page: u32) -> SourceResult<EntryPage> {
        self.list("LATEST", page, None).await
    }
    async fn search(&self, query: &str, page: u32) -> SourceResult<EntryPage> {
        self.list("SEARCH", page, Some(query)).await
    }

    async fn detail(&self, url: &str) -> SourceResult<Detail> {
        let id = id_of(url, "m:")?;
        let m = self
      .engine
      .gql("mutation($i:Int!){fetchManga(input:{id:$i}){manga{title author artist description genre status thumbnailUrl}}}", json!({"i": id}))
      .await
      .map_err(SourceError::Other)?;
        let m = &m["fetchManga"]["manga"];
        let c = self
      .engine
      .gql("mutation($i:Int!){fetchChapters(input:{mangaId:$i}){chapters{id name uploadDate scanlator sourceOrder}}}", json!({"i": id}))
      .await
      .map_err(SourceError::Other)?;
        let mut raw: Vec<&Value> = c["fetchChapters"]["chapters"]
            .as_array()
            .map(|a| a.iter().collect())
            .unwrap_or_default();
        // sourceOrder 0 is the newest chapter
        raw.sort_by_key(|c| c["sourceOrder"].as_i64().unwrap_or(0));
        let chapters = raw
            .into_iter()
            .filter_map(|c| {
                Some(Chapter {
                    name: c["name"].as_str()?.to_string(),
                    url: format!("c:{}", c["id"].as_i64()?),
                    date: c["uploadDate"]
                        .as_str()
                        .and_then(|d| d.parse::<i64>().ok())
                        .or_else(|| c["uploadDate"].as_i64())
                        .filter(|d| *d > 0),
                    scanlator: c["scanlator"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned),
                })
            })
            .collect();
        let author = [m["author"].as_str(), m["artist"].as_str()]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>();
        Ok(Detail {
            title: m["title"].as_str().map(str::to_owned),
            image: m["thumbnailUrl"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(engine_url),
            description: m["description"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            author: (!author.is_empty()).then(|| author.join(", ")),
            genres: m["genre"]
                .as_array()
                .map(|g| {
                    g.iter()
                        .filter_map(|x| x.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            status: m["status"]
                .as_str()
                .filter(|s| *s != "UNKNOWN")
                .map(|s| s.replace('_', " ").to_lowercase()),
            chapters,
        })
    }

    async fn videos(&self, _url: &str) -> SourceResult<Vec<Video>> {
        Err(SourceError::Other("this source is a manga source".into()))
    }

    async fn prefs(&self) -> SourceResult<Vec<Pref>> {
        let strs = |v: &Value| -> Vec<String> {
            v.as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default()
        };
        Ok(self
            .raw_prefs()
            .await?
            .iter()
            .filter(|p| p["visible"].as_bool().unwrap_or(true))
            .filter_map(|p| {
                let (kind, value) = match p["__typename"].as_str()? {
                    "SwitchPreference" | "CheckBoxPreference" => {
                        ("switch", json!(p["b"].as_bool().unwrap_or(false)))
                    }
                    "EditTextPreference" => ("text", json!(p["s"].as_str().unwrap_or(""))),
                    "ListPreference" => ("list", json!(p["s"].as_str().unwrap_or(""))),
                    "MultiSelectListPreference" => ("multi", json!(strs(&p["m"]))),
                    _ => return None,
                };
                Some(Pref {
                    key: p["key"].as_str()?.to_owned(),
                    kind: kind.into(),
                    title: p["title"].as_str().unwrap_or("").to_owned(),
                    summary: p["summary"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned),
                    value,
                    entries: strs(&p["entries"]),
                    entry_values: strs(&p["entryValues"]),
                    enabled: p["enabled"].as_bool().unwrap_or(true),
                })
            })
            .collect())
    }

    async fn set_pref(&self, key: &str, value: Value) -> SourceResult<()> {
        // the engine addresses a setting by its position on the full list
        let all = self.raw_prefs().await?;
        let (pos, p) = all
            .iter()
            .enumerate()
            .find(|(_, p)| p["key"].as_str() == Some(key))
            .ok_or_else(|| SourceError::Other("no such setting".into()))?;
        let change = match p["__typename"].as_str().unwrap_or("") {
            "SwitchPreference" => json!({"position": pos, "switchState": value}),
            "CheckBoxPreference" => json!({"position": pos, "checkBoxState": value}),
            "EditTextPreference" => json!({"position": pos, "editTextState": value}),
            "ListPreference" => json!({"position": pos, "listState": value}),
            "MultiSelectListPreference" => json!({"position": pos, "multiSelectState": value}),
            _ => {
                return Err(SourceError::Other(
                    "that kind of setting isn't supported".into(),
                ));
            }
        };
        self
      .engine
      .gql("mutation($i:LongString!,$c:SourcePreferenceChangeInput!){updateSourcePreference(input:{source:$i,change:$c}){clientMutationId}}", json!({"i": self.sid, "c": change}))
      .await
      .map_err(SourceError::Other)?;
        Ok(())
    }

    async fn pages(&self, url: &str) -> SourceResult<Vec<PageImage>> {
        let id = id_of(url, "c:")?;
        let d = self
            .engine
            .gql(
                "mutation($i:Int!){fetchChapterPages(input:{chapterId:$i}){pages}}",
                json!({"i": id}),
            )
            .await
            .map_err(SourceError::Other)?;
        Ok(d["fetchChapterPages"]["pages"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(|p| PageImage {
                        url: engine_url(p),
                        headers: vec![],
                    })
                    .collect()
            })
            .unwrap_or_default())
    }
}

// ---------- Aniyomi (anime) adapter ----------

pub struct AniyomiSource {
    engine: Arc<Engine>,
    info: SourceInfo,
    pkg: String,
    sid: String,
}

impl AniyomiSource {
    pub fn new(engine: Arc<Engine>, info: SourceInfo, pkg: String, sid: String) -> Self {
        Self {
            engine,
            info,
            pkg,
            sid,
        }
    }

    async fn call(&self, mut body: Value) -> SourceResult<Value> {
        body["source"] = json!(self.sid);
        self.engine
            .anime_call(&self.pkg, body)
            .await
            .map_err(SourceError::Other)
    }

    async fn list(&self, op: &str, page: u32, query: Option<&str>) -> SourceResult<EntryPage> {
        let v = self
            .call(json!({"op": op, "page": page, "query": query}))
            .await?;
        let entries =
            v["items"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|i| {
                            Some(Entry {
              title: i["title"].as_str()?.to_string(),
              // the host needs both the url and the title to rebuild the anime later
              url: json!({"url": i["url"].as_str()?, "title": i["title"].as_str()?}).to_string(),
              image: i["thumbnail"].as_str().filter(|s| s.starts_with("http")).map(str::to_owned),
            })
                        })
                        .collect()
                })
                .unwrap_or_default();
        Ok(EntryPage {
            entries,
            has_next: v["hasNext"].as_bool().unwrap_or(false),
        })
    }
}

fn parse_ref(url: &str) -> SourceResult<Value> {
    serde_json::from_str(url).map_err(|_| {
        SourceError::Other("that link isn't from this source; pick the title again".into())
    })
}

#[async_trait::async_trait]
impl Source for AniyomiSource {
    fn info(&self) -> &SourceInfo {
        &self.info
    }
    async fn popular(&self, page: u32) -> SourceResult<EntryPage> {
        self.list("popular", page, None).await
    }
    async fn latest(&self, page: u32) -> SourceResult<EntryPage> {
        self.list("latest", page, None).await
    }
    async fn search(&self, query: &str, page: u32) -> SourceResult<EntryPage> {
        self.list("search", page, Some(query)).await
    }

    async fn detail(&self, url: &str) -> SourceResult<Detail> {
        let anime = parse_ref(url)?;
        let d = self.call(json!({"op": "detail", "anime": anime})).await?;
        let chapters = d["episodes"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|e| {
                        Some(Chapter {
                            name: e["name"].as_str()?.to_string(),
                            url: json!({"url": e["url"].as_str()?, "name": e["name"].as_str()?})
                                .to_string(),
                            date: e["date"].as_i64().filter(|d| *d > 0),
                            scanlator: e["scanlator"]
                                .as_str()
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let author = [d["author"].as_str(), d["artist"].as_str()]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>();
        // SAnime status: 1 ongoing, 2 completed, 3 licensed, 4 publishing finished, 5 cancelled, 6 on hiatus
        let status = match d["status"].as_i64() {
            Some(1) => Some("ongoing"),
            Some(2) | Some(4) => Some("completed"),
            Some(3) => Some("licensed"),
            Some(5) => Some("cancelled"),
            Some(6) => Some("on hiatus"),
            _ => None,
        };
        Ok(Detail {
            title: d["title"].as_str().map(str::to_owned),
            image: d["thumbnail"]
                .as_str()
                .filter(|s| s.starts_with("http"))
                .map(str::to_owned),
            description: d["description"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            author: (!author.is_empty()).then(|| author.join(", ")),
            genres: d["genres"]
                .as_array()
                .map(|g| {
                    g.iter()
                        .filter_map(|x| x.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            status: status.map(str::to_owned),
            chapters,
        })
    }

    async fn videos(&self, url: &str) -> SourceResult<Vec<Video>> {
        let ep = parse_ref(url)?;
        let v = self.call(json!({"op": "videos", "episode": ep})).await?;
        let list = v
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| {
                        Some(Video {
                            url: x["url"].as_str()?.to_string(),
                            quality: x["quality"].as_str().unwrap_or("").to_string(),
                            headers: x["headers"]
                                .as_object()
                                .map(|h| {
                                    h.iter()
                                        .filter_map(|(k, v)| {
                                            Some((k.clone(), v.as_str()?.to_string()))
                                        })
                                        .collect()
                                })
                                .unwrap_or_default(),
                            subtitles: x["subtitles"]
                                .as_array()
                                .map(|s| {
                                    s.iter()
                                        .filter_map(|t| {
                                            Some(Subtitle {
                                                url: t["url"].as_str()?.to_string(),
                                                label: t["label"]
                                                    .as_str()
                                                    .unwrap_or("")
                                                    .to_string(),
                                            })
                                        })
                                        .collect()
                                })
                                .unwrap_or_default(),
                            skips: x["skips"]
                                .as_array()
                                .map(|s| {
                                    s.iter()
                                        .filter_map(|t| {
                                            Some(SkipSegment {
                                                kind: t["kind"].as_str()?.to_string(),
                                                start: t["start"].as_f64()?,
                                                end: t["end"].as_f64()?,
                                            })
                                        })
                                        .collect()
                                })
                                .unwrap_or_default(),
                            preferred: x["preferred"].as_bool().unwrap_or(false),
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if list.is_empty() {
            return Err(SourceError::Other(
                "the source returned no playable streams for this episode".into(),
            ));
        }
        Ok(list)
    }

    async fn prefs(&self) -> SourceResult<Vec<Pref>> {
        let v = self
            .engine
            .anime_call_at(&self.pkg, "/prefs", json!({"source": self.sid}))
            .await
            .map_err(SourceError::Other)?;
        let strs = |v: &Value| -> Vec<String> {
            v.as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default()
        };
        Ok(v.as_array()
            .map(|a| {
                a.iter()
                    .filter(|p| p["visible"].as_bool().unwrap_or(true))
                    .filter_map(|p| {
                        Some(Pref {
                            key: p["key"].as_str()?.to_owned(),
                            kind: p["type"].as_str()?.to_owned(),
                            title: p["title"].as_str().unwrap_or("").to_owned(),
                            summary: p["summary"]
                                .as_str()
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned),
                            value: p["value"].clone(),
                            entries: strs(&p["entries"]),
                            entry_values: strs(&p["entryValues"]),
                            enabled: p["enabled"].as_bool().unwrap_or(true),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn set_pref(&self, key: &str, value: Value) -> SourceResult<()> {
        self.engine
            .anime_call_at(
                &self.pkg,
                "/setpref",
                json!({"source": self.sid, "key": key, "value": value}),
            )
            .await
            .map_err(SourceError::Other)?;
        Ok(())
    }

    async fn pages(&self, _url: &str) -> SourceResult<Vec<PageImage>> {
        Err(SourceError::Other("this source is an anime source".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_errors_lose_the_java_stack() {
        let m = "Exception while fetching data (/fetchSourceManga) : null\r\n\r\njava.lang.NullPointerException\r\n\tat a.b(Unknown Source)";
        assert_eq!(clean_error(m), "null (java.lang.NullPointerException)");
        assert_eq!(clean_error("plain message"), "plain message");
    }

    #[test]
    fn ids_must_match_their_tag() {
        assert_eq!(id_of("m:12", "m:").unwrap(), 12);
        assert!(id_of("c:12", "m:").is_err());
        assert!(id_of("/some/url", "m:").is_err());
    }
}

#[cfg(test)]
mod engine_image_tests {
    use super::*;

    #[test]
    fn engine_addresses_carry_no_port_or_password() {
        assert_eq!(engine_url("/api/v1/manga/1/thumbnail"), "koma-engine:/api/v1/manga/1/thumbnail");
        assert_eq!(engine_url("api/v1/x"), "koma-engine:/api/v1/x");
        assert_eq!(engine_url("https://cdn.example/a.jpg"), "https://cdn.example/a.jpg");
        assert!(is_engine_url(&engine_url("/api/v1/x")));
        // only the engine's own prefix counts, not any loopback address
        assert!(!is_engine_url("http://127.0.0.1:4000/api/v1/x"));
    }

    #[tokio::test]
    async fn only_engine_api_paths_are_fetched() {
        let e = Engine::new(std::env::temp_dir());
        for bad in ["koma-engine:/etc/passwd", "koma-engine:/api/../secret", "koma-engine:/api/v1/manga/%2e%2e/thumbnail", "koma-engine:/api/v1/extension/install/x", "http://127.0.0.1:1/api/v1/x"] {
            assert!(e.get_image(bad).await.is_err(), "{bad} should be refused");
        }
    }

    /// Needs a real manga engine: point KOMA_TEST_ENGINE_DIR at a folder holding Suwayomi-Server.jar and run
    /// `cargo test -p koma-engine -- --ignored`. Uses a scratch data folder, never the app's.
    #[tokio::test]
    #[ignore]
    async fn live_engine_images_are_authenticated() {
        let dir = std::path::PathBuf::from(std::env::var("KOMA_TEST_ENGINE_DIR").expect("set KOMA_TEST_ENGINE_DIR"));
        let e = Engine::new(dir);
        e.gql("{ aboutServer { name } }", json!({})).await.expect("the engine accepts the app's credentials");
        let port = e.state.lock().await.port;
        let bare = reqwest::Client::new()
            .post(format!("http://127.0.0.1:{port}/api/graphql"))
            .json(&json!({ "query": "{ aboutServer { name } }" }))
            .send()
            .await
            .expect("engine reachable")
            .text()
            .await
            .unwrap_or_default();
        assert!(!bare.contains("\"data\""), "without credentials the engine refuses: {bare}");
        e.stop().await;
    }
}
