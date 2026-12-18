"""Stop, the whole way on Windows, with test content only: python stop.py <crew-hands.exe> <the app's test program>
The app's own code (src-tauri/src/hands.rs, its `live` test) and the real crew-hands work in Notepad for a stand-in of Crew that speaks the same
protocol (POST /api/screen/app). The grant ends in Crew, or the person presses Stop in the app: while nothing runs, in the middle of steps, and
while the agent has the real mouse. Measured: how long until crew-hands is gone, and that nothing more is typed. Exits 1 when one of them fails."""
import ctypes, ctypes.wintypes as W, http.server, json, os, queue, subprocess, sys, tempfile, threading, time
u = ctypes.windll.user32; u.SetProcessDPIAware(); u.FindWindowW.restype = u.FindWindowExW.restype = u.GetForegroundWindow.restype = W.HWND
u.FindWindowExW.argtypes = [W.HWND, W.HWND, W.LPCWSTR, W.LPCWSTR]; u.SendMessageW.argtypes = [W.HWND, W.UINT, W.WPARAM, W.LPARAM]; u.SendMessageW.restype = ctypes.c_ssize_t
bad = []
def check(ok, what):
    print(("ok   " if ok else "FAIL ") + what, flush=True)
    if not ok: bad.append(what)
def until(f, s=20, step=.01):
    end = time.time() + s
    while time.time() < end:
        r = f()
        if r: return r
        time.sleep(step)
class Crew:
    """one grant"""
    def __init__(s): s.jobs, s.done, s.over, s.stopped, s.beat, s.n = queue.Queue(), {}, False, None, 0, 0
    def answer(s, b):
        op = b.get("op"); s.beat = time.time()
        if op == "stop": s.stopped = time.time(); s.over = True; return 200, {"ok": 1}
        if s.over: return 404, {"ok": 0, "why": "control was taken back"}
        if op == "done": s.done[b["id"]] = b["r"]
        if op != "next": return 200, {"ok": 1}
        j, end = None, time.time() + (20 if b.get("wait") != 0 else 0)
        while True:
            if s.over: return 404, {"ok": 0, "why": "control was taken back"}
            try: j = s.jobs.get_nowait(); break
            except queue.Empty: pass
            if time.time() >= end: break
            time.sleep(.01)
        return 200, {"ok": 1, "agent": "ava", "left_ms": 600000, "quiet": False, "all": False, "hold": None, "job": j}
    def put(s, act): s.n += 1; s.jobs.put({"id": s.n, "act": {"risk": "(?:send)", **act}}); return s.n
    def step(s, **act): n = s.put(act); return until(lambda: s.done.get(n), 30) or {"ok": False, "why": "no answer"}
now = None
class Http(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def do_POST(s):
        c, v = now.answer(json.loads(s.rfile.read(int(s.headers["content-length"])))); t = json.dumps(v).encode()
        try: s.send_response(c); s.send_header("content-type", "application/json"); s.send_header("content-length", str(len(t))); s.end_headers(); s.wfile.write(t)
        except OSError: pass                                        # the app is gone
    def log_message(s, *a): pass
srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Http); srv.daemon_threads = True; threading.Thread(target=srv.serve_forever, daemon=True).start()
running = lambda: "crew-hands" in subprocess.run(["tasklist", "/FI", "IMAGENAME eq crew-hands.exe", "/NH"], capture_output=True, text=True).stdout
def apps():
    p = subprocess.Popen([sys.argv[1]], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8"); p.stdin.write(json.dumps({"op": "apps", "id": 1}) + "\n"); p.stdin.flush()      # it ends when its input closes
    l = json.loads(p.stdout.readline())["apps"]; p.stdin.close(); p.wait(timeout=10); return l
note = next(a["id"] for a in apps() if "notepad" in a["id"].lower() and "++" not in a["id"]); print("app:", note)
person = subprocess.Popen([sys.executable, "-c", "import tkinter as t;r=t.Tk();r.title('The person');r.geometry('420x300+560+420');r.lift();r.mainloop()"]); mine = until(lambda: u.FindWindowW(None, "The person"), 30)
def front():
    for _ in range(20):
        u.keybd_event(0x87, 0, 0, 0); u.keybd_event(0x87, 0, 2, 0); u.SetForegroundWindow(mine)
        if until(lambda: u.GetForegroundWindow() == mine, .3): return
        u.SwitchToThisWindow(mine, True)
def notepad():
    f = os.path.join(tempfile.mkdtemp(), "stop-proof.txt"); open(f, "w").close(); p = subprocess.Popen(["notepad.exe", f]); w = until(lambda: u.FindWindowW("Notepad", None), 30); time.sleep(1); return p, w
def edit(w): return u.FindWindowExW(w, None, "Edit", None) or u.FindWindowExW(u.FindWindowExW(w, None, "NotepadTextBox", None), None, "RichEditD2DPT", None)
def end_app(app):
    """end the app and what it started (that would keep its output open), and give back what it said"""
    subprocess.run(["taskkill", "/F", "/T", "/PID", str(app.pid)], capture_output=True)
    try: return app.communicate(timeout=10)[0] or ""
    except subprocess.TimeoutExpired: return "(no output: something still holds it)"
def case(name, who, how):
    """who ends it: crew (the person in Crew) or app (Stop in the app's window)"""
    global now
    now = c = Crew(); p, w = notepad(); e = edit(w); size = lambda: u.SendMessageW(e, 14, 0, 0); front()      # WM_GETTEXTLENGTH
    stop = os.path.join(tempfile.mkdtemp(), "stop"); env = {**os.environ, "VALNIVO_HANDS": sys.argv[1], "CREW_LIVE": f"http://127.0.0.1:{srv.server_port} pass {note}", "CREW_STOP": stop}
    app = subprocess.Popen([sys.argv[2], "live", "--ignored", "--nocapture"], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace")
    k = None
    for _ in range(20):
        seen = c.step(kind="windows"); k = next((x["window"] for x in seen.get("windows", []) if "window" in x and "stop-proof" in x.get("title", "")), None)
        if k: break
        time.sleep(.3)
    r = c.step(kind="look", window=k) if k else {}; f = next((i["n"] for i in r.get("items", []) if i["r"] in ("textarea", "textfield", "edit", "document")), None)
    if f is None: check(False, f"{name}: Notepad's text box was found: {k} {r.get('why')} {[(i['n'], i['r']) for i in r.get('items', [])][:12]}"); print("     the list of windows:", str(seen)[:600]); c.over = True; print("     the app said:", end_app(app)[-900:]); p.kill(); return
    if how == "real":
        x = c.step(kind="take", window=k, seconds=60); check(x.get("held") is True, f"{name}: the real mouse is asked about"); x = c.step(kind="take", window=k, seconds=60, yes=x.get("label", ""), ask=True)
        check(x.get("ok") is True and u.GetForegroundWindow() == w, f"{name}: the agent has the real mouse: {x.get('why', '')}"); r = c.step(kind="look", window=k); f = next((i["n"] for i in r.get("items", []) if i["r"] in ("textarea", "textfield", "edit", "document")), f); c.step(kind="press", window=k, ref=f)
    if how != "idle":
        for i in range(300): c.put({"kind": "type", "window": k, "ref": f, "text": f"line {i} of the text that Stop must cut off. " * 4} if how != "real" else {"kind": "type", "window": k, "text": f"line {i} of the text that Stop must cut off. " * 4})
        check(bool(until(lambda: size() > 250, 30)), f"{name}: the agent is typing ({size()} characters)")
        if size() <= 250: print("     answers:", [(v.get("ok"), v.get("why")) for v in list(c.done.values())[-3:]])
    t, left = time.time(), len(c.done)
    if who == "crew": c.over = True
    else: open(stop, "w").close()
    until(lambda: not running(), 10, 0); gone = time.time() - t; n = size()
    try: log = app.communicate(timeout=15)[0]
    except subprocess.TimeoutExpired: log = "the app's side did not end " + end_app(app)[-300:]
    ended = time.time() - t; time.sleep(1.5); limit = 1.5 if who == "app" else 2.5
    check(gone < limit and not running(), f"{name}: crew-hands was gone after {gone * 1000:.0f} ms (the app said so after {ended * 1000:.0f} ms: {next((l for l in log.splitlines() if l.startswith('ended')), log[-200:])})")
    check(size() == n, f"{name}: nothing was typed after it ({n} characters, then {size()})")
    check(not any(u.GetAsyncKeyState(v) & 0x8000 for v in (1, 2, 16, 17, 18, 91)), f"{name}: no key or mouse button is left pressed")
    if who == "app": check(bool(c.stopped), f"{name}: Crew was told after {((c.stopped or t) - t) * 1000:.0f} ms")
    if how == "real": check(u.GetForegroundWindow() == mine, f"{name}: the person has their window back")
    p.kill(); p.wait()
for who in ("crew", "app"):
    for how in ("idle", "steps", "real"): print(f"== Stop in {'Crew' if who == 'crew' else 'the app'}: {how}", flush=True); case(f"{who}/{how}", who, how)
person.kill(); print("all rules hold" if not bad else f"BROKEN: {len(bad)}"); sys.exit(bool(bad))
