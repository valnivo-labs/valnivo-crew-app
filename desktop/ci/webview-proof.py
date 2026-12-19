#!/usr/bin/env python3
"""Does the app's window do what a browser does? Builds a copy of the app that opens a local test page instead of Crew, clicks there, and checks what
happened: a link for a new tab, two downloads, the message about them. Usage: python3 ci/webview-proof.py <folder for the copy> (run in desktop/)."""
import http.server, os, pathlib, re, shutil, subprocess, sys, threading, time, urllib.parse

here, work, port = pathlib.Path.cwd(), pathlib.Path(sys.argv[1]).resolve(), 47990
mac = sys.platform == "darwin"
PAGE = """<!doctype html><meta charset=utf-8><title>proof</title><body>
<script>
const say=(k,v)=>fetch('/log?'+encodeURIComponent(k+'='+v));
const link=(h,n,t)=>{const a=document.createElement('a');a.href=h;a.textContent='x';if(n)a.download=n;if(t)a.target='_blank';document.body.append(a);a.click();};
addEventListener('crew-download',e=>say('told',e.detail.name+' '+e.detail.ok));
window.go=k=>{say('go',k);
 if(k=='blob')link(URL.createObjectURL(new Blob(['blob text'])),'crew-proof-blob.txt');
 if(k=='file')link('/file','crew-proof-file.txt',1);
 if(k=='away')link('https://taskboard.valnivo.eu/#/task/1',null,1);
 if(k=='listen'){const R=window.SpeechRecognition||window.webkitSpeechRecognition;say('speech',R?'there':'missing');}
 if(k=='here')link('https://crew.valnivo.eu/#/console/agents',null,1);};
say('load',navigator.userAgent);
</script>"""

log = []
class Page(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        u = urllib.parse.unquote(self.path)
        if u.startswith("/log?"):
            log.append(u[5:]); print("page:", u[5:], flush=True); self.send_response(204); self.end_headers(); return
        body = b"file text" if u == "/file" else PAGE.encode()
        self.send_response(200); self.send_header("content-type", "text/plain" if u == "/file" else "text/html"); self.send_header("content-length", str(len(body))); self.end_headers(); self.wfile.write(body)

shutil.copytree(here, work, dirs_exist_ok=True, ignore=shutil.ignore_patterns("node_modules", "target", "gen"))
p = work / "src-tauri/src/main.rs"; s = p.read_text(encoding="utf-8")
def swap(a, b):
    global s
    assert s.count(a) == 1, a
    s = s.replace(a, b)
swap('const HOME: &str = "https://crew.valnivo.eu/";', f'const HOME: &str = "http://localhost:{port}/";')
swap('        "https" => url.host_str()', '        "http" => url.host_str() == Some("localhost"),\n        "https" => url.host_str()')
swap("let _ = control::start(app.handle().clone());", ""); swap("vnb::init(app.handle());", "")
swap("match page::new_tab(&url) {", 'eprintln!("NEW {url} {:?}", page::new_tab(&url)); if page::new_tab(&url) == page::NewTab::Browser { return tauri::webview::NewWindowResponse::Deny; }\n                    match page::new_tab(&url) {')
swap("let _window = builder.build()?;", """let _window = builder.build()?;
            { let w = _window.clone(); std::thread::spawn(move || { for k in std::env::var("PROOF").unwrap_or_default().split(' ') { std::thread::sleep(std::time::Duration::from_secs(4)); let _ = w.eval(format!("window.go && go('{k}')")); } std::thread::sleep(std::time::Duration::from_secs(8)); eprintln!("WINDOW AT {}", w.url().map(|u| u.to_string()).unwrap_or_default()); }); }""")
p.write_text('#![allow(unused_imports, dead_code)]\n' + s, encoding="utf-8")
c = work / "src-tauri/tauri.conf.json"; t = c.read_text(encoding="utf-8")
c.write_text(t.replace('"eu.valnivo.crew"', '"eu.valnivo.crewproof"').replace('"productName": "Valnivo Crew"', '"productName": "Crew Proof"').replace('"valnivo-crew"', '"valnivo-crewproof"'), encoding="utf-8")

(work / "ci/proof.json").write_text('{"bundle":{"createUpdaterArtifacts":false}}')
if not (work / "node_modules").exists() and (here / "node_modules").exists() and mac: (work / "node_modules").symlink_to(here / "node_modules")
elif not (work / "node_modules").exists(): subprocess.run("npm ci", shell=True, cwd=work, check=True)
subprocess.run(f"npx tauri build --debug {'--bundles app' if mac else '--no-bundle'} --config ci/proof.json", shell=True, cwd=work, check=True)
out = pathlib.Path(os.environ.get("CARGO_TARGET_DIR") or work / "src-tauri/target") / "debug"
exe = out / "bundle/macos/Crew Proof.app/Contents/MacOS/valnivo-console" if mac else out / "valnivo-console.exe"

srv = http.server.ThreadingHTTPServer(("127.0.0.1", port), Page); threading.Thread(target=srv.serve_forever, daemon=True).start()
saved = pathlib.Path.home() / "Downloads"
for f in saved.glob("crew-proof-*.txt") if saved.exists() else []: f.unlink()
err = []
def run(steps):
    app = subprocess.Popen([str(exe)], env={**os.environ, "PROOF": steps}, stderr=subprocess.PIPE, text=True, encoding="utf-8", errors="replace"); seen = []
    threading.Thread(target=lambda: [(seen.append(l), err.append(l), print("app:", l, end="", flush=True)) for l in app.stderr], daemon=True).start()
    end = time.time() + 120
    while time.time() < end and app.poll() is None and not any("WINDOW AT" in l for l in seen): time.sleep(.3)
    app.kill(); app.wait()
# one download for each start: nobody clicks here, and Chromium stops a second download that no click asked for
run("file"); run("blob listen away here")
srv.shutdown()

e = "".join(err); files = {f.name: f.read_text() for f in saved.glob("crew-proof-*.txt")} if saved.exists() else {}
for f in saved.glob("crew-proof-*.txt") if saved.exists() else []: f.unlink()
checks = {
    "the page opened": any(l.startswith("load=") for l in log),
    "a made file is saved": files.get("crew-proof-blob.txt") == "blob text",
    "a file behind a new-tab link is saved": files.get("crew-proof-file.txt") == "file text",
    "a link to another site is for the browser": bool(re.search(r"NEW https://taskboard\.valnivo\.eu/\S* Browser", e)),
    "a link to Crew is shown in this window": bool(re.search(r"NEW https://crew\.valnivo\.eu/\S* Here", e)) and "WINDOW AT https://crew.valnivo.eu/" in e,
}
if mac: checks["the page is told what was saved"] = "told=crew-proof-blob.txt true" in log and "told=crew-proof-file.txt true" in log
for k, v in checks.items(): print("ok  " if v else "FAIL", k)
print("speech recognition:", next((l for l in log if l.startswith("speech=")), "not asked"))
sys.exit(0 if all(checks.values()) else 1)
