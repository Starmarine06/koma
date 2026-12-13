"""Starts the installed app and checks, from inside its own window, that the UI renders and video plays.
Uses WebKitWebDriver when the distribution has it; otherwise only checks that the app stays up."""
import json, os, shutil, subprocess, sys, time, urllib.request

app = sys.argv[1]
driver = shutil.which("WebKitWebDriver")


def fail(msg):
    print("FAIL:", msg)
    sys.exit(1)


def xshot(name):
    """What is on the X display, which is what a user would see."""
    subprocess.run(["import", "-window", "root", f"shots/{name}.png"], timeout=60)


def launch():
    """Starts the app the way a user does, with no automation attached."""
    p = subprocess.Popen([app])
    time.sleep(25)
    xshot("launch")
    if p.poll() is not None:
        fail(f"the app exited with {p.returncode}")
    crash = os.path.expanduser("~/.local/share/app.koma.desktop/crash.log")
    if os.path.exists(crash):
        fail(open(crash).read())
    if not os.path.exists(os.path.expanduser("~/.local/share/app.koma.desktop/koma.db")):
        fail("the app never created its database")
    p.terminate()
    p.wait(timeout=30)


launch()
print("launch: the app stays up", flush=True)
if not driver or app.endswith(".AppImage"):
    print("PASS: installed and running (no WebDriver here, so playback was not checked)")
    sys.exit(0)

env = dict(os.environ, TAURI_AUTOMATION="true", TAURI_WEBVIEW_AUTOMATION="true")
server = subprocess.Popen([driver, "--port=4445"], env=env)
time.sleep(2)


def call(method, path, body=None):
    req = urllib.request.Request("http://127.0.0.1:4445" + path, method=method,
                                 data=None if body is None else json.dumps(body).encode(),
                                 headers={"Content-Type": "application/json"})
    try:
        return json.load(urllib.request.urlopen(req, timeout=120))["value"]
    except urllib.error.HTTPError as e:
        fail(f"{path}: {e.read().decode()[:500]}")
    except OSError as e:
        xshot("stuck")
        subprocess.run("ps -eo pid,ppid,stat,wchan:32,args", shell=True)
        fail(f"{path}: {e}")


sid = call("POST", "/session", {"capabilities": {"alwaysMatch": {
    "webkitgtk:browserOptions": {"binary": app, "args": ["--automation"]}}}})["sessionId"]
base = f"/session/{sid}"
time.sleep(8)


def run(script):
    return call("POST", base + "/execute/async", {"script": script, "args": []})


xshot("home")
ui = run("const done = arguments[0]; done({text: document.body.innerText.slice(0, 300), kids: document.getElementById('app').children.length})")
print("UI:", ui)
if not ui["kids"]:
    fail("the window is blank")

checks = run("""
const done = arguments[0];
(async () => {
  const base = await window.__TAURI_INTERNALS__.invoke('media_base');
  const url = base + '/klocal/smoke.mp4';
  const r = await fetch(url, { headers: { Range: 'bytes=0-' } });
  const size = (await r.arrayBuffer()).byteLength;
  const denied = (await fetch(url.replace(/\\/[0-9a-f]{48}\\//, '/' + '0'.repeat(48) + '/'))).status;
  const v = document.createElement('video');
  v.muted = true;
  v.style.cssText = 'position:fixed;inset:0;width:100%;height:100%;z-index:99999;background:#000';
  v.src = url;
  document.body.appendChild(v);
  const wait = (ms) => new Promise((res) => setTimeout(res, ms));
  let error = '';
  try { await v.play() } catch (e) { error = String(e) }
  await wait(4000);
  const early = v.currentTime;
  v.currentTime = 10;
  await wait(3000);
  done({
    base: !!base, size, denied, early, late: v.currentTime, width: v.videoWidth, error,
    mse: !!window.MediaSource && MediaSource.isTypeSupported('video/mp4; codecs="avc1.64001f,mp4a.40.2"'),
  });
})().catch((e) => done({ error: String(e) }));
""")
print("checks:", checks)
xshot("playing")
call("DELETE", base)
server.terminate()

size = os.path.getsize(os.path.expanduser("~/.local/share/app.koma.desktop/downloads/smoke.mp4"))
if checks.get("size") != size:
    fail(f"the media server sent {checks.get('size')} of {size} bytes")
if checks.get("denied") != 403:
    fail("a wrong token was not refused")
if not (checks.get("width") == 1280 and checks.get("early", 0) > 1 and checks.get("late", 0) > 10):
    fail("the video did not play and seek")
if not checks.get("mse"):
    fail("Media Source (needed for HLS and DASH) can't handle H.264 with AAC")
print("PASS: installed, rendered, played and seeked")
