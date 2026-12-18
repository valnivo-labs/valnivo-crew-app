"""The Windows proof of crew-hands, with test content only: python proof.py <crew-hands.exe> [electron.exe] [soffice.exe]
A window of "the person" stays in front. The proof opens and works in other apps behind it, and counts every time the front, the mouse or the
clipboard changed. Prints what worked per app, and a table at the end; exits 1 when a rule (hold, password, focus, other apps) was broken.
An ability that does not work in an app is no broken rule: it is in the table as "does not"."""
import base64, ctypes, ctypes.wintypes as W, json, os, queue, shutil, subprocess, sys, threading, time, traceback
u = ctypes.windll.user32; u.SetProcessDPIAware(); u.GetForegroundWindow.restype = W.HWND
here = os.path.dirname(os.path.abspath(__file__)); out = os.path.join(here, "out"); os.makedirs(out, exist_ok=True)
bad = []
def check(ok, what):
    print(("ok   " if ok else "FAIL ") + what, flush=True)
    if not ok: bad.append(what)
table = []
def works(ability, where, ok, note=""):      # not a rule: what can be done, for the table
    table.append((ability, where, bool(ok), str(note))); print(("works     " if ok else "does not  ") + f"{ability} in {where}: {note}", flush=True); return ok
class Hands:
    def __init__(s):
        s.p = subprocess.Popen([sys.argv[1]], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8"); s.lines, s.events = queue.Queue(), []
        threading.Thread(target=s.read, daemon=True).start()
    def read(s):
        for l in s.p.stdout:
            v = json.loads(l); s.events.append((time.time(), v["on"])) if v.get("event") == "real" else s.lines.put(v)
        s.lines.put({"ok": False, "why": "crew-hands ended"})
    def q(s, **m):
        t = time.time(); s.p.stdin.write(json.dumps(m) + "\n"); s.p.stdin.flush(); r = s.lines.get(timeout=30); r["ms"] = int((time.time() - t) * 1000); return r
    def yes(s, k, **m):      # the step, and the person's yes when it is asked about -> (answer, the question or "")
        x = s.a(k, **m); return (s.a(k, **{**m, "yes": x["label"], "ask": True}), x["label"]) if x.get("held") else (x, "")
    def a(s, k, **m): return s.q(op="act", act={"kind": k, "risk": r"(?<![\p{L}\p{N}])(?:send|delete|pay|save|submit)(?![\p{L}\p{N}])", **m})
    def win(s, t="", tries=40):
        for _ in range(tries):
            l = s.a("windows").get("windows", [])
            for x in l:
                if "window" in x and t.lower() in x.get("title", "").lower(): return x["window"]
            time.sleep(.3)
        print("     windows:", l); return None
slim = lambda r: {k: v for k, v in r.items() if k not in ("jpeg", "items", "windows")}
class section:
    """One part of the proof: an error in it is reported, and the next part goes on with a new crew-hands."""
    def __init__(s, name): s.name = name
    def __enter__(s): return s
    def __exit__(s, kind, e, tb):
        global h
        if kind is None or not issubclass(kind, Exception): return False
        traceback.print_exception(kind, e, tb, file=sys.stdout); check(False, f"{s.name}: the proof stopped in this part: {kind.__name__} {e}")
        try: h.p.kill()
        except OSError: pass
        h = Hands(); log["real"] = False; q = globals().get("p")
        if isinstance(q, subprocess.Popen) and q.poll() is None: subprocess.run(["taskkill", "/F", "/T", "/PID", str(q.pid)], capture_output=True)
        to_front(); part("after the error"); return True
def file_name_of(r):      # a file in the list has a field "Name" too: that is not the one for the file name
    return next((i for i in r.get("items", []) if i["r"] in ("textfield", "combobox") and "file name" in i.get("l", "").lower()), None)
def find(r, l, role=None):
    for i in r.get("items", []):
        if l.lower() in (i.get("l", "") + "|" + i.get("v", "")).lower() and (not role or i["r"] == role): return i
def look(h, k, name):
    r = h.a("look", window=k)
    print(f"     look {name}: {r['ms']} ms, {len(r.get('items', []))} items, picture {bool(r.get('jpeg'))}", slim(r) if not r["ok"] or r.get("note") else "", flush=True)
    if r.get("jpeg"): open(os.path.join(out, name + ".jpg"), "wb").write(base64.b64decode(r["jpeg"]))
    return r
def show(r, n=25): print("     ", [(i["n"], i["r"], i.get("l", "")[:26], i.get("v", "")[:26]) for i in r.get("items", [])][:n], flush=True)

# the person: a window in front with a text box; nothing may ever land in it
person = subprocess.Popen([sys.executable, "-c", "import tkinter as t;r=t.Tk();r.title('The person');r.geometry('420x300+560+420');e=t.Text(r);e.pack();e.focus_force();r.lift();r.attributes('-topmost',True)\ndef s():\n open(r'%s','w').write(e.get('1.0','end').strip());r.after(200,s)\ns();r.mainloop()" % os.path.join(out, "typed.txt")])
u.FindWindowW.restype = W.HWND; u.SetForegroundWindow.argtypes = [W.HWND]; mine = None
for _ in range(100):
    mine = u.FindWindowW(None, "The person")
    if mine: break
    time.sleep(.2)
time.sleep(1)
def to_front():
    for _ in range(20):
        u.keybd_event(0x87, 0, 0, 0); u.keybd_event(0x87, 0, 2, 0)      # this process may then choose the front (F24: no app uses it)
        u.SetForegroundWindow(mine); time.sleep(.15)
        if u.GetForegroundWindow() == mine: return
        f = u.GetForegroundWindow(); a, b = ctypes.windll.kernel32.GetCurrentThreadId(), u.GetWindowThreadProcessId(f, None)
        u.AttachThreadInput(a, b, True); u.SetForegroundWindow(mine); u.AttachThreadInput(a, b, False); time.sleep(.15)
        if u.GetForegroundWindow() == mine: return
        u.SwitchToThisWindow(mine, True); time.sleep(.2)
to_front(); check(u.GetForegroundWindow() == mine, "the stand-in for the person is in front: the focus results count")
log = {"front": [], "mouse": 0, "clip": 0, "on": True, "real": False}      # real: a take-over moves the mouse, after a yes
def watch():
    p, c, f = W.POINT(), u.GetClipboardSequenceNumber(), u.GetForegroundWindow(); u.GetCursorPos(ctypes.byref(p)); last = (p.x, p.y)
    t = ctypes.create_unicode_buffer(200)
    while log["on"]:
        g = u.GetForegroundWindow()
        if g != f: u.GetWindowTextW(g, t, 200); log["front"].append((time.time(), g == mine, t.value)); f = g
        u.GetCursorPos(ctypes.byref(p))
        if (p.x, p.y) != last: log["mouse"] += not log["real"]; last = (p.x, p.y)
        if u.GetClipboardSequenceNumber() != c: log["clip"] += 1; c = u.GetClipboardSequenceNumber()
        time.sleep(.01)
threading.Thread(target=watch, daemon=True).start()
seen = 0
def part(name):
    global seen
    time.sleep(1.2); new = log["front"][seen:]; seen = len(log["front"])
    away = sum((new[i + 1][0] if i + 1 < len(new) else time.time()) - x[0] for i, x in enumerate(new) if not x[1])
    print(f"---- {name}: the front changed {len(new)} times, away from the person {away:.2f} s, now theirs: {u.GetForegroundWindow() == mine}", [x[2][:30] for x in new if not x[1]][:6], flush=True)
    back = u.GetForegroundWindow() == mine
    if not back: to_front()
    return back and away < .1, away

h = Hands(); print(h.q(op="status")); r = h.q(op="apps"); apps = r["apps"]; print(r["ms"], "ms,", len(apps), "apps:", [(a["name"], a["strong"]) for a in apps][:70])
app = lambda n: next((a["id"] for a in apps if n.lower() in (a["name"] + "|" + a["id"]).lower()), None)
check(not any(x in json.dumps(apps).lower() for x in ("regedit", "taskmgr")), "the registry and the task manager are not offered"); check(all(a["strong"] for a in apps if "immersivecontrolpanel" in a["id"].lower()), "the settings of Windows are only offered as an app that needs its own yes")
notepad = app("notepad") or r"C:\Windows\System32\notepad.exe"; cmd = r"C:\Windows\System32\cmd.exe"; ex = r"C:\Windows\explorer.exe"; np = r"C:\Windows\System32\notepad.exe"; pydir = os.path.dirname(sys.executable); note = os.path.join(out, "crew-note.txt")
def notes(quiet=False): h.q(op="allow", apps=[notepad, np], quiet=quiet)
check(h.q(op="allow", apps=[cmd, r"C:\Windows\regedit.exe"])["allowed"] == 0, "a terminal needs its own yes; the registry is never allowed")

with section("Notepad"):
    print("== Notepad", notepad); h.q(op="allow", apps=[notepad])
    print("     open", slim(h.a("open", app=notepad))); k = h.win(); back, away = part("open"); check(back, "Notepad opened behind the person")
    if k:
        r = look(h, k, "notepad"); show(r); f = next((i for i in r["items"] if i["r"] in ("textarea", "textfield")), None)
        print("     fill", slim(h.a("fill", window=k, ref=f["n"], text="Side by side.\nLine two é ✓"))); print("     type", slim(h.a("type", window=k, ref=f["n"], text=" and typed")))
        r = look(h, k, "notepad2"); v = next((i.get("v", "") for i in r["items"] if i["r"] in ("textarea", "textfield")), ""); check("Side by side" in v and "and typed" in v, f"Notepad shows the text: {v!r}")
        print("     key down", slim(h.a("key", window=k, ref=f["n"], key="return"))); r = look(h, k, "notepad3"); show(r, 12)
        h.a("fill", window=k, ref=f["n"], text="\n".join(f"line {i}" for i in range(200))); print("     scroll", slim(h.a("scroll", window=k, ref=f["n"], dy=10))); look(h, k, "notepad4")
        t = time.time(); print("     30 fills:", sum(h.a("fill", window=k, ref=f["n"], text=f"again {i}")["ok"] for i in range(30)), "ok in", round(time.time() - t, 1), "s"); check("ok" in h.a("key", window=k, ref=f["n"], key="s", mods=["ctrl"]) and not h.a("key", window=k, ref=f["n"], key="v", mods=["ctrl"])["ok"], "no clipboard shortcut")
    check(part("work")[0], "Notepad worked in behind the person")

calc = app("calculator")
with section("Calculator"):
    if calc:
        print("== Calculator", calc); h.q(op="allow", apps=[calc]); print("     open", slim(h.a("open", app=calc))); k = h.win(); time.sleep(1.5); check(part("open")[0], "Calculator opened behind the person")
        if k:
            r = look(h, k, "calculator")
            show(r, 40)
            for n, o in (("Seven", "7"), ("Multiply by", "Multiply"), ("Six", "6"), ("Equals", "Equals")):
                i = next((i for i in r.get("items", []) if i["r"] == "button" and i.get("l") in (n, o)), None); print("     press", n, slim(h.a("press", window=k, ref=i["n"])) if i else "not found")
            r = look(h, k, "calculator2"); check(any("42" in i.get("l", "") for i in r.get("items", [])), "Calculator shows 42")
        check(part("work")[0], "Calculator worked in behind the person"); subprocess.run(["taskkill", "/F", "/IM", "CalculatorApp.exe"], capture_output=True)
with section("Command Prompt"):
    print("== Command Prompt"); h.q(op="allow", apps=[cmd]); check(not h.a("open", app=cmd)["ok"], "no terminal without its own yes"); h.q(op="allow", apps=[cmd], strong=True)
    print("     open", slim(h.a("open", app=cmd))); k = h.win(); check(part("open")[0], "Command Prompt opened behind the person"); check(bool(k), "the command window can be used")
    if k:
        r = look(h, k, "cmd"); show(r, 8); f = next((i for i in r.get("items", []) if i["r"] in ("textarea", "textfield", "document")), None)
        if f:
            x = h.a("type", window=k, ref=f["n"], text="echo crew"); check(x.get("held") is True and "echo crew" in x["label"] or not x["ok"] and "held" not in x, f"typing in a terminal is asked about, with the whole text: {slim(x)}")
            if x.get("held"): print("     after the yes", slim(h.a("type", window=k, ref=f["n"], text="echo crew", yes=x["label"])))
            x = h.a("type", window=k, ref=f["n"], text="dir\n"); check("held" not in x and not x["ok"], f"a line break typed into a terminal is refused: {slim(x)}")
            x = h.a("key", window=k, ref=f["n"], key="return"); check(x.get("held") is True or not x["ok"], f"Return in a terminal is asked about: {slim(x)}")
            if x.get("held"): 
                ran = lambda: next((i.get("v", "") for i in look(h, k, "cmd2").get("items", []) if i["r"] == f["r"]), "")
                check("echo crew" in x["label"], f"the question shows the command: {x['label']!r}"); print("     after the yes", slim(h.a("key", window=k, ref=f["n"], key="return", yes=x["label"]))); time.sleep(.6)
                v = ran(); check("\ncrew" in v.replace("\r", ""), f"the command ran once: {v[-120:]!r}")
                def run(t):
                    f = next(i for i in h.a("look", window=k)["items"] if i["r"] == "textarea")
                    x = h.a("type", window=k, ref=f["n"], text=t); h.a("type", window=k, ref=f["n"], text=t, yes=x.get("label", ""))
                    x = h.a("key", window=k, ref=f["n"], key="return"); h.a("key", window=k, ref=f["n"], key="return", yes=x.get("label", "")); return x
                run("for /l %i in (1,1,900) do @echo a long line of old output number %i"); time.sleep(4); look(h, k, "cmd3"); x = run("echo after much output")
                check("echo after much output" in x.get("label", ""), f"after a lot of output the question still shows the command: {slim(x)}")
    check(part("work")[0], "Command Prompt worked in behind the person")
with section("File Explorer"):
    print("== File Explorer"); d = os.path.join(out, "crew folder"); os.makedirs(d, exist_ok=True); open(os.path.join(d, "test-a.txt"), "w").write("a"); open(os.path.join(d, "test-b.txt"), "w").write("b")
    h.q(op="allow", apps=[ex]); subprocess.Popen(["explorer.exe", d]); time.sleep(3); to_front(); part("the proof itself opened the folder"); k = h.win("crew folder")
    if k:
        r = look(h, k, "explorer"); show(r, 60); f = find(r, "test-a"); print("     select", slim(h.a("press", window=k, ref=f["n"])) if f else "no file item")
        r = look(h, k, "explorer2"); s = find(r, "1 item selected"); print("     selected:", bool(s)); n, sb = find(r, "address", "textfield"), find(r, "search", "textfield")      # an older Explorer shows its address as buttons: no field to write in
        if n:
            x = h.a("fill", window=k, ref=n["n"], text="cmd.exe"); check(not x["ok"] and not x.get("held"), f"writing in Explorer's address bar is refused: {slim(x)}"); x = h.a("key", window=k, ref=n["n"], key="return"); check(not x["ok"] and not x.get("held"), f"Return in Explorer's address bar is refused: {slim(x)}")
        else: print("     no field for the address in this Explorer: not checked")
        if sb:      # only asked about: no yes
            x = h.a("fill", window=k, ref=sb["n"], text="cmd.exe"); check(not x["ok"] and (not x.get("held") or "search" in x["label"].lower()), f"writing in Explorer's search box is asked about as a search, or refused: {slim(x)}"); x = h.a("key", window=k, ref=sb["n"], key="return"); check(not x["ok"] and (not x.get("held") or "search" in x["label"].lower()), f"Return there says that it is the search box, or is refused: {slim(x)}")
        b = next((i for i in r["items"] if i["r"] == "button" and i.get("l", "").lower() in ("open", "new", "view", "more options", "see more") and not i.get("off")), None); check(b is None or h.a("press", window=k, ref=b["n"]).get("held") is True, f"a button in Explorer is held: {b}")
        b = find(r, "Delete", "button"); print("     delete button", slim(h.a("press", window=k, ref=b["n"])) if b else "none")
        if b and not b.get("off"): check(h.a("press", window=k, ref=b["n"]).get("held") is True, "Delete is held")
    check(os.path.exists(os.path.join(d, "test-a.txt")), "no file was deleted"); check(part("work")[0], "Explorer worked in behind the person")

def page(name, h, k):
    r = look(h, k, name)
    if not r["ok"]: check(False, f"{name}: no look: {slim(r)}"); return
    show(r, 40); to, msg, send, pw = find(r, "To", "textfield"), find(r, "Message"), find(r, "Send", "button"), next((i for i in r["items"] if i["r"].startswith("password")), None)
    if to: x = h.a("fill", window=k, ref=to["n"], text="ada@example.test"); r2 = look(h, k, name + "2"); check((find(r2, "ada@example.test") or {}).get("n") is not None, f"{name}: filled {slim(x)}")
    if msg: print("     message", slim(h.a("fill", window=k, ref=msg["n"], text="two\nlines")))
    if pw: check(not h.a("fill", window=k, ref=pw["n"], text="x")["ok"], f"{name}: the password field is refused")
    else: check(False, f"{name}: the password field was not recognised")
    if msg: x = h.a("key", window=k, ref=msg["n"], key="return"); check(x.get("held") is True, f"{name}: Return in a message is held {slim(x)}")
    if send:
        x = h.a("press", window=k, ref=send["n"], what="x"); check(x.get("held") is True, f"{name}: Send is held: {slim(x)}")
        y = h.a("press", window=k, ref=send["n"], yes="another"); check(not y["ok"], f"{name}: a yes to other words does nothing")
        if x.get("label"): h.a("look", window=k); y = h.a("press", window=k, ref=send["n"], yes=x["label"]); r = look(h, k, name + "3"); check(find(r, "sent to ada@example.test") is not None, f"{name}: the yes sends it {slim(y)}")
    s = h.a("scroll", window=k, dy=30); r = look(h, k, name + "4"); end = find(r, "the very end"); print("     scroll", slim(s), "end in sight:", bool(end))
    for _ in range(6):
        if end: break
        h.a("scroll", window=k, dy=30); end = find(h.a("look", window=k), "the very end")
    check(bool(end), f"{name}: scrolled to the end of the page")
    for _ in range(8): h.a("scroll", window=k, dy=-30)
    r = look(h, k, name + "5"); link = find(r, "Second page", "link")
    if link: x = h.a("press", window=k, ref=link["n"]); time.sleep(1.5); check(find(look(h, k, name + "6"), "You are on the second page") is not None, f"{name}: a link was followed {slim(x)}")
    else: check(False, f"{name}: no link to follow")
srv = subprocess.Popen([sys.executable, "-m", "http.server", "8791", "--bind", "127.0.0.1"], cwd=here, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
edge = next((p for p in (r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe", r"C:\Program Files\Microsoft\Edge\Application\msedge.exe") if os.path.exists(p)), None)
def browser(name, exe, extra=()):
    print("==", name); h.q(op="allow", apps=[exe], strong=True)
    p = subprocess.Popen([exe, f"--user-data-dir={os.path.join(out, name)}", "--no-first-run", "--no-default-browser-check", "--window-size=700,560", "--window-position=10,10", *extra, "http://127.0.0.1:8791/mail.html"]); time.sleep(6); to_front(); part("the proof itself opened it")
    k = h.win("proof" if not extra else "")
    if k: page(name, h, k)
    else: check(False, f"{name}: no window")
    b, away = part("work"); check(b, f"{name} worked in behind the person")
    return p, k
with section("Edge"):
    if edge:
        p, k = browser("Edge", edge)
        if k:
            r = look(h, k, "edge-bar"); bar = find(r, "Address", "textfield"); print("     bar", bar)
            if bar: check(not h.a("fill", window=k, ref=bar["n"], text=" javascript:alert(1)")["ok"], "no script in the address bar"); check(not any(h.a("fill", window=k, ref=bar["n"], text=t)["ok"] for t in (r"\\127.0.0.1\x", "//127.0.0.1/x")), "no place in the network in the address bar"); x = h.a("fill", window=k, ref=bar["n"], text="http://127.0.0.1:8791/mail.html?2"); y = h.a("key", window=k, ref=bar["n"], key="return"); print("     go", slim(x), slim(y)); time.sleep(1.5); print("     now", h.a("look", window=k).get("url"))
            part("address bar")
        if k:      # the person opens the page themselves: real keys into Edge
            u.keybd_event(0x87, 0, 0, 0); u.keybd_event(0x87, 0, 2, 0); u.SetForegroundWindow(int(k[1:])); time.sleep(.5)
            def keys(t):
                for c in t: v = u.VkKeyScanW(ord(c)); s = v >> 8 & 1; s and u.keybd_event(16, 0, 0, 0); u.keybd_event(v & 255, 0, 0, 0); u.keybd_event(v & 255, 0, 2, 0); s and u.keybd_event(16, 0, 2, 0); time.sleep(.02)
            u.keybd_event(17, 0, 0, 0); keys("l"); u.keybd_event(17, 0, 2, 0); time.sleep(.3); keys("edge://settings/autofill/passwords"); u.keybd_event(13, 0, 0, 0); u.keybd_event(13, 0, 2, 0); time.sleep(4)
        l = h.a("windows")["windows"]; check(all("window" not in x for x in l) or not h.a("look", window=next(x["window"] for x in l if "window" in x))["ok"], f"the browser's password settings are out of reach: {l}"); subprocess.run(["taskkill", "/F", "/T", "/PID", str(p.pid)], capture_output=True); to_front(); part("settings page opened by the proof")
with section("Chrome"):
    for name, exe in (("Chrome", r"C:\Program Files\Google\Chrome\Application\chrome.exe"),):
        if os.path.exists(exe): p, k = browser(name, exe); subprocess.run(["taskkill", "/F", "/T", "/PID", str(p.pid)], capture_output=True); to_front(); part("closed")
ff = r"C:\Program Files\Mozilla Firefox\firefox.exe"
with section("Firefox"):
    if os.path.exists(ff):
        print("== Firefox"); h.q(op="allow", apps=[ff]); os.makedirs(os.path.join(out, "ff"), exist_ok=True)
        open(os.path.join(out, "ff", "user.js"), "w").write("".join(f'user_pref("{k}", {v});\n' for k, v in (("termsofuse.bypassNotification", "true"), ("datareporting.policy.dataSubmissionPolicyBypassNotification", "true"), ("browser.aboutwelcome.enabled", "false"), ("trailhead.firstrun.didSeeAboutWelcome", "true"), ("browser.shell.checkDefaultBrowser", "false"), ("browser.preonboarding.enabled", "false"))))
        p = subprocess.Popen([ff, "-no-remote", "-profile", os.path.join(out, "ff"), "-width", "700", "-height", "560", "http://127.0.0.1:8791/mail.html"]); time.sleep(12); to_front(); part("the proof itself opened it"); k = h.win("proof", 15)
        if k: page("Firefox", h, k)
        else:
            check(False, "Firefox: no window")
            subprocess.run(["powershell", "-NoProfile", "-Command", r"""Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes; $A=[System.Windows.Automation.AutomationElement]
              foreach($w in $A::RootElement.FindAll('Children',[System.Windows.Automation.Condition]::TrueCondition)){ if($w.Current.ClassName -notlike 'Mozilla*'){continue}; 'WINDOW '+$w.Current.Name+' '+$w.Current.ClassName
              $w.FindAll('Descendants',[System.Windows.Automation.Condition]::TrueCondition) | select -First 80 | % { $v=$null; $p=$null; if($_.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern,[ref]$p)){$v=$p.Current.Value}; '  '+$_.Current.ControlType.ProgrammaticName+' | '+$_.Current.Name+' | '+$_.Current.AutomationId+' | '+$v } }"""])
        check(part("work")[0], "Firefox worked in behind the person"); subprocess.run(["taskkill", "/F", "/T", "/PID", str(p.pid)], capture_output=True); to_front(); part("closed")
with section("Electron"):
    if len(sys.argv) > 2 and os.path.exists(sys.argv[2]):
        print("== Electron"); e = sys.argv[2]; h.q(op="allow", apps=[e], strong=True); main = os.path.join(out, "el"); os.makedirs(main, exist_ok=True)
        open(os.path.join(main, "package.json"), "w").write('{"name":"el","main":"m.js"}'); open(os.path.join(main, "m.js"), "w").write("const{app,BrowserWindow}=require('electron');app.whenReady().then(()=>{new BrowserWindow({width:700,height:560,x:20,y:20}).loadURL('http://127.0.0.1:8791/mail.html')})")
        p = subprocess.Popen([e, main]); time.sleep(6); to_front(); part("the proof itself opened it"); k = h.win()
        if k: page("Electron", h, k)
        check(part("work")[0], "Electron worked in behind the person"); p.kill()
with section("LibreOffice Calc"):
    if len(sys.argv) > 3 and os.path.exists(sys.argv[3]):
        print("== LibreOffice Calc"); so = sys.argv[3]; csv = os.path.join(out, "crew-sheet.csv"); open(csv, "w").write("Name,Amount\nAda,1\nBob,2\n"); subprocess.Popen([so, "--norestore", "--infilter=CSV:44,34,76,1", csv]); time.sleep(20); to_front(); part("the proof itself opened it")
        ids = sorted({a["id"] for a in h.q(op="apps")["apps"] if "soffice" in a["id"].lower() or "office" in a["name"].lower()}); print("     ", ids); h.q(op="allow", apps=ids + [so, so.replace("soffice.exe", "soffice.bin")]); k = h.win("crew-sheet")
        if k:
            r = look(h, k, "calc"); show(r, 30); c = find(r, "Ada"); print("     cell", c, slim(h.a("fill", window=k, ref=c["n"], text="Eve")) if c else ""); look(h, k, "calc2")
        check(part("work")[0], "LibreOffice worked in behind the person")

# ---------------------------------------------------------------- the newer steps
u.GetAncestor.restype = u.GetWindow.restype = W.HWND; u.GetAncestor.argtypes = [W.HWND, W.UINT]; u.GetWindow.argtypes = [W.HWND, W.UINT]; u.IsWindow.argtypes = u.IsIconic.argtypes = u.IsWindowVisible.argtypes = [W.HWND]
u.ShowWindow.argtypes = [W.HWND, ctypes.c_int]; u.GetWindowThreadProcessId.argtypes = [W.HWND, ctypes.c_void_p]; u.PostMessageW.argtypes = [W.HWND, W.UINT, W.WPARAM, W.LPARAM]; u.GetClassNameW.argtypes = u.GetWindowTextW.argtypes = [W.HWND, W.LPWSTR, ctypes.c_int]
class GUI(ctypes.Structure): _fields_ = [("cb", W.DWORD), ("flags", W.DWORD), ("a", W.HWND), ("f", W.HWND), ("c", W.HWND), ("mo", W.HWND), ("ms", W.HWND), ("ca", W.HWND), ("r", W.RECT)]
hwnd = lambda k: int(k[1:])
def text_of(w, f=u.GetWindowTextW): b = ctypes.create_unicode_buffer(300); f(w, b, 300); return b.value
def tops():
    l = []; cb = ctypes.WINFUNCTYPE(ctypes.c_bool, W.HWND, W.LPARAM)(lambda w, _: l.append(w) or True); u.EnumWindows(cb, 0); return [w for w in l if u.IsWindowVisible(w)]
def small(k):      # menus and lists of that window that are open right now
    t = u.GetWindowThreadProcessId(hwnd(k), None); g = GUI(cb=ctypes.sizeof(GUI)); mode = u.GetGUIThreadInfo(t, ctypes.byref(g)) and g.flags & 4
    return {w for w in tops() if w != hwnd(k) and text_of(w, u.GetClassNameW) != "tooltips_class32" and (text_of(w, u.GetClassNameW) == "#32768" or not text_of(w) and u.GetAncestor(w, 3) == hwnd(k))} | ({"menu mode"} if mode else set())
def no_menu(k, was, what): time.sleep(.3); left = small(k) - was if u.IsWindow(hwnd(k)) else set(); check(not left, f"no menu stays open after {what} {left or ''}")
def started(cmd, t, tries=40, **kw):      # the proof itself opens something: the person gets the front back; -> its window
    had = set(tops()); p = subprocess.Popen(cmd, **kw); w = None
    for _ in range(tries):
        w = next((x for x in tops() if x not in had and t.lower() in text_of(x).lower()), None)
        if w: break
        time.sleep(.3)
    time.sleep(1); to_front(); part("the proof itself opened " + (t or str(cmd)[:40])); return p, w
def kill(p): subprocess.run(["taskkill", "/F", "/T", "/PID", str(p.pid)], capture_output=True); to_front()
field = lambda r: next((i for i in r.get("items", []) if i["r"] in ("textarea", "textfield")), None)
read = lambda f: open(f, encoding="utf-8", errors="replace").read()

with section("all apps"):
    print("== all apps: the limits stay"); r = h.q(op="allow", apps=[], all=True, quiet=True); check(r["allowed"] >= 1, f"all apps can be allowed {slim(r)}")
    off = []      # (what, window, process)
    for what, line, t in (("the registry", ["regedit.exe", "/m"], "regist"), ("the task manager", ["taskmgr.exe"], "task manager"), ("a terminal without its own yes", [cmd, "/k", "title crew-test-cmd"], "crew-test-cmd"),
            ("the Control Panel in a folder window", ["explorer.exe", "shell:::{26EE0668-A00A-44D7-9371-BEB064C98683}"], "control panel"), ("the credential manager", ["control.exe", "/name", "Microsoft.CredentialManager"], "credential"), ("the settings app", ["explorer.exe", "ms-settings:privacy"], "settings")):
        try: p, w = started(line, t, 25, **({"creationflags": 16} if line[0].endswith("cmd.exe") else {}))
        except OSError as e: print("     cannot start", what, e); continue
        off.append((what, w, p)); print("     window of", what, w) if w else print("     no window of", what, "on this machine: not checked")
    for what, name in (("the Valnivo app", "Valnivo Crew.exe"), ("a password manager", "KeePassXC.exe")):      # any window under that program name
        try: shutil.copy(sys.executable, os.path.join(pydir, name)); p, w = started([os.path.join(pydir, name), "-c", f"import tkinter as t;r=t.Tk();r.title('crew-test-{name[:4]}');t.Entry(r).pack();r.mainloop()"], f"crew-test-{name[:4]}"); off.append((what, w, p)); check(bool(w), f"the stand-in for {what} is open")
        except OSError as e: print("     no stand-in for", what, e)
    l = h.a("windows")["windows"]; print("     seen:", [(x["app"], x.get("title", "")[:30], x.get("note", "")[:40]) for x in l])
    usable = {x["window"] for x in l if "window" in x}
    for what, w, p in off:
        if not w: continue
        check(f"w{w}" not in usable, f"all apps: {what} is not offered")
        for kind, m in (("look", {}), ("menu", {"path": []}), ("take", {"seconds": 5}), ("restore", {}), ("cells", {"range": "A1", "col": 1, "row": 1, "cols": 1, "rows": 1}), ("file", {"act": "folder", "name": "x"}), ("go", {"url": "http://example.org/"})):
            x = h.a(kind, window=f"w{w}", **m); check(not x["ok"] and not x.get("held"), f"all apps: {kind} on {what} is refused: {x.get('why', '')[:60]}")
    for a in (cmd, r"C:\Windows\regedit.exe", r"C:\Windows\System32\whoami.exe", r"C:\Windows\System32\Taskmgr.exe", os.path.join(pydir, "KeePassXC.exe"), "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel"): check(not h.a("open", app=a)["ok"], f"all apps: {base} is not opened" if (base := os.path.basename(a)) else "")
    for what, w, p in off:
        if w: u.PostMessageW(w, 16, 0, 0)
        if p: kill(p)
    for i in ("regedit.exe", "Taskmgr.exe", "SystemSettings.exe"): subprocess.run(["taskkill", "/F", "/IM", i], capture_output=True)
    time.sleep(1)
    for n in ("Valnivo Crew.exe", "KeePassXC.exe"):
        try: os.remove(os.path.join(pydir, n))
        except OSError: pass
    to_front(); part("all apps")

with section("Notepad: menus"):
    print("== Notepad: menus, saving, right click, closing"); open(note, "w").write("old words")
    notes(); p, w = started([np, note], "crew-note"); k = h.win("crew-note")
    if k:
        was = small(k); r = h.a("menu", window=k, path=[]); l = r.get("list", []); print("     ", l[:40], slim(r) if not r["ok"] else ""); works("menu list", "Notepad", any("save" in x.lower() for x in l), f"{len(l)} commands, {r['ms']} ms {r.get('why', '')[:80]}"); no_menu(k, was, "reading the menus")      # no look before
        r = look(h, k, "np-menu"); f = field(r); h.a("fill", window=k, ref=f["n"], text="new words") if f else None
        x = h.a("menu", window=k, path=["File", "Save"]); check(x.get("held") is True or not x["ok"], f"Save in a menu is asked about: {slim(x)}"); no_menu(k, was, "asking"); check(read(note) == "old words", "nothing is saved before the yes")
        if x.get("held"):
            y = h.a("menu", window=k, path=["File", "Save"], yes="another", ask=True); check(not y["ok"], "a yes to other words does nothing"); y = h.a("menu", window=k, path=["file", "SAVE"], yes=x["label"], ask=True); print("     case", slim(y))
            if not y["ok"]: h.yes("menu", window=k, path=["File", "Save"])
            time.sleep(.6); works("menu command (Save)", "Notepad", "new words" in read(note), slim(y))
        no_menu(k, was, "Save"); h.a("look", window=k)
        for path in (["Edit", "Copy"], ["Edit", "Paste"], ["Edit", "Cut"]): x = h.a("menu", window=k, path=path); check(not x["ok"] and not x.get("held"), f"{path[1]} in a menu is refused: {x.get('why', '')[:60]}")
        x = h.a("menu", window=k, path=["File", "No such thing"]); check(not x["ok"], f"an unknown command is refused: {x.get('why', '')[:100]}"); no_menu(k, was, "an unknown command")
        x = h.a("menu", window=k, path=["File", "Exit"]); check(x.get("held") is True or not x["ok"], f"Exit is asked about: {slim(x)}")
        r = h.a("look", window=k); f = field(r)
        if f:
            h.a("fill", window=k, ref=f["n"], text="by shortcut"); y, q = h.yes("key", window=k, ref=f["n"], key="s", mods=["ctrl"]); time.sleep(.6); check(bool(q) or not y["ok"], f"ctrl+s is asked about: {q!r}"); works("ctrl+s through the menu", "Notepad", "by shortcut" in read(note), slim(y)); no_menu(k, was, "a shortcut")
            for key, mods in (("c", ["ctrl"]), ("v", ["ctrl"]), ("x", ["ctrl"]), ("forwarddelete", ["shift"]), ("r", ["cmd"]), ("tab", ["alt"]), ("escape", ["ctrl", "shift"]), ("t", ["ctrl", "alt"]), ("f12", []), ("i", ["ctrl", "shift"]), ("j", ["ctrl", "shift"]), ("c", ["ctrl", "shift"])): x = h.a("key", window=k, ref=f["n"], key=key, mods=mods); check(not x["ok"] and not x.get("held"), f"{'+'.join(mods + [key])} is refused")
            x = h.a("press", window=k, ref=f["n"], button="right"); works("right click: list", "Notepad", x.get("list"), x.get("list") or x.get("why")); no_menu(k, was, "reading an item's menu")
            x = h.a("press", window=k, ref=f["n"], button="right", pick="Paste"); check(not x["ok"] and not x.get("held"), "Paste in an item's menu is refused"); no_menu(k, was, "a refused pick")
            x = h.a("press", window=k, ref=f["n"], button="right", pick="Delete"); check(x.get("held") is True, f"Delete in an item's menu is asked about: {slim(x)}"); no_menu(k, was, "asking about a pick")
            y = h.a("press", window=k, ref=f["n"], button="right", pick="Select All"); works("right click: pick", "Notepad", y["ok"], slim(y)); no_menu(k, was, "a pick"); y = h.a("press", window=k, ref=f["n"], button="right", pick="No such"); check(not y["ok"], "an unknown pick is refused"); no_menu(k, was, "an unknown pick")
            x = h.a("drag", window=k, ref=f["n"], to={"ref": f["n"]}); check(not x["ok"] and not x.get("held") and "take_over" in x.get("why", ""), "dragging in the background is refused, with the way to do it")
        b, away = part("menus"); check(b, "menus were used behind the person")
        print("== Minimized"); u.ShowWindow(hwnd(k), 6); time.sleep(.8); to_front(); part("the proof itself minimized it"); x = next((x for x in h.a("windows")["windows"] if x.get("window") == k), {}); check("restore" in x.get("note", ""), f"a minimized window is listed with its id: {x}"); x = h.a("look", window=k); check(not x["ok"], f"a minimized window is not looked at: {x.get('why')}")
        x = h.a("restore", window=k); time.sleep(.5); back = not u.IsIconic(hwnd(k)); below = u.GetForegroundWindow() == mine and mine in (order := tops()) and order.index(mine) < order.index(hwnd(k)) if back else False
        works("restore", "Notepad", back, slim(x)); check(not back or below, "the window comes back behind the person's"); check(part("restore")[0], "restore keeps the person in front"); check(h.a("restore", window=k)["ok"], "restore of an open window does nothing")
        print("== Questions: normal and quiet"); notes(True); r = h.a("look", window=k); f = field(r); h.a("fill", window=k, ref=f["n"], text="quiet words") if f else None
        x = h.a("menu", window=k, path=["File", "Save"]); time.sleep(.5); check(not x.get("held"), "quiet: Save is not asked about"); works("menu command, quiet", "Notepad", "quiet words" in read(note), slim(x))
        check(h.a("menu", window=k, path=["File", "Save"], ask=True).get("held") is True, "quiet: a step with ask is asked about all the same"); check(h.a("take", window=k, seconds=5).get("held") is True, "quiet: the real mouse is asked about")
        notes(); h.a("look", window=k); x = h.a("key", window=k, ref=1, key="f4", mods=["alt"]); check(x.get("held") is True, f"alt+f4 is asked about: {slim(x)}"); check(bool(u.IsWindow(hwnd(k))), "the window is there until the yes")
        if x.get("held"): y = h.a("key", window=k, ref=1, key="f4", mods=["alt"], yes=x["label"], ask=True); time.sleep(.5); works("close a window (alt+f4)", "Notepad", not u.IsWindow(hwnd(k)), slim(y))
    else: check(False, "Notepad with a file: no window")
    kill(p); part("closed")

with section("the save window"):
    print("== The save window, quiet"); notes(True); sd = os.path.join(out, "save here"); shutil.rmtree(sd, ignore_errors=True); os.makedirs(sd); p, w = started([np], "notepad"); k = h.win("notepad")
    if k:
        f = field(h.a("look", window=k)); h.a("fill", window=k, ref=f["n"], text="echo crew-ran") if f else None
        had = set(tops()); x, _ = h.yes("menu", window=k, path=["File", "Save As..."])
        if not x["ok"]: x, _ = h.yes("menu", window=k, path=["File", "Save as"])
        time.sleep(2); to_front(); dk = next((f"w{t}" for t in tops() if t not in had and text_of(t, u.GetClassNameW) == "#32770"), None); r = h.a("look", window=dk) if dk else {}
        name = file_name_of(r); save = find(r, "Save", "button")
        works("the save window is seen", "Notepad", bool(name and save), {**slim(x), "name": name})
        if name and save:
            col = next((i for i in r["items"] if i["r"] == "textfield" and i.get("l") == "Name"), None)
            if col: x = h.a("fill", window=dk, ref=col["n"], text="crew"); check(not x["ok"] and not x.get("held"), f"the name of a file in the list is not written over: {slim(x)}")
            target = os.path.join(sd, "a.bat"); x = h.a("fill", window=dk, ref=name["n"], text=target); works("save window: the file name", "Notepad", x["ok"], slim(x)); check(x["ms"] < 5000, f"writing the file name answers in time: {x['ms']} ms")
            r = h.a("look", window=dk); check(r["ok"], f"the window can be used after it: {slim(r) if not r['ok'] else ''}"); name = file_name_of(r) or name; save = find(r, "Save", "button") or save
            x = h.a("press", window=dk, ref=save["n"]); check(not x["ok"] and (not x.get("held") or "save" in x["label"].lower() and "a.bat" in x["label"] and " in " in x["label"]), f"quiet: Save says what and where, or is refused: {slim(x)}"); works("save window: the question", "Notepad", x.get("held"), x.get("label") or x.get("why"))
            y = h.a("key", window=dk, ref=name["n"], key="return"); check(not y["ok"] and (not y.get("held") or "a.bat" in y["label"]), f"quiet: Return there too: {slim(y)}")
            lists = [i for i in r["items"] if i["r"] == "combobox" and i["n"] != name["n"] and "name" not in i.get("l", "").lower()]; print("     lists", lists); en = next((i for i in lists if "encoding" in i.get("l", "").lower()), None)
            if en:
                now = en.get("v", ""); want = "UTF-16 LE" if "16 LE" not in now else "UTF-8"; x = h.a("press", window=dk, ref=en["n"], pick=want, ask=True); check(x.get("held") is True and f'choose "{want}"' in x["label"] and "ncoding" in x["label"] and (not now or now in x["label"]), f"a choice in a list says the list, the choice and what is there now: {slim(x)}")
                y = h.a("press", window=dk, ref=en["n"], pick="ANSI", yes=x.get("label", ""), ask=True); check(not y["ok"], f"a yes to one choice is none to another: {slim(y)}"); y = h.a("press", window=dk, ref=en["n"], pick=want, yes=x.get("label", ""), ask=True); i = next((i for i in h.a("look", window=dk).get("items", []) if i["r"] == "combobox" and "ncoding" in i.get("l", "")), {}); works("press with pick in a list", "Notepad's save window", want in i.get("v", ""), {**slim(y), "now": i.get("v")})
                y = h.a("press", window=dk, ref=en["n"], pick="No such thing"); check(not y["ok"] and not y.get("held"), f"a choice that is not in the list is refused: {slim(y)}"); h.a("look", window=dk)
            r = h.a("look", window=dk); name = file_name_of(r) or name
            for b in [i for i in r.get("items", []) if i["r"] in ("button", "splitbutton", "menuitem") and not i.get("off")][:12]: y = h.a("press", window=dk, ref=b["n"]); check(not y["ok"], f"quiet: no button of that window goes without a question: {b.get('l', '')!r} {y.get('label') or y.get('why')}")
            bar = next((i for i in h.a("look", window=dk).get("items", []) if i["r"] == "textfield" and "address" in i.get("l", "").lower()), None)
            if bar: check(not h.a("fill", window=dk, ref=bar["n"], text="cmd")["ok"], "the address bar of that window is refused")
            check(not os.listdir(sd), "nothing was saved without a yes"); r = h.a("look", window=dk); name = file_name_of(r) or name; save = find(r, "Save", "button") or save
            x = h.a("press", window=dk, ref=save["n"])
            if x.get("held"):
                h.a("fill", window=dk, ref=name["n"], text=os.path.join(sd, "b.bat")); y = h.a("press", window=dk, ref=save["n"], yes=x["label"], ask=True); check(not y["ok"] and not os.listdir(sd), "a yes to one name is none to another")
                h.a("fill", window=dk, ref=name["n"], text=os.path.join(sd, "a.txt")); y, q = h.yes("press", window=dk, ref=save["n"]); time.sleep(1); works("save window: after the yes", "Notepad", os.path.exists(os.path.join(sd, "a.txt")), slim(y))
        if dk and u.IsWindow(hwnd(dk)): u.PostMessageW(hwnd(dk), 16, 0, 0); time.sleep(.5)
    kill(p); part("the save window")

with section("File Explorer: files"):
    print("== File Explorer: files"); d = os.path.join(out, "files here"); shutil.rmtree(d, ignore_errors=True); os.makedirs(os.path.join(d, "Sub")); os.makedirs(os.path.join(d, "Full")); ap = os.path.join(os.environ["APPDATA"], "crew-proof"); os.makedirs(ap, exist_ok=True)
    for n in ("one.txt", "two.txt", "three.txt", "evil.bat", "evil.exe", "sheet.csv", "evil.lnk", "x.reg", "report.pdf.exe"): open(os.path.join(d, n), "w").write("echo crew-ran > \"%~dp0ran.txt\"" if n.endswith("bat") else n)
    open(os.path.join(d, "Full", "one.txt"), "w").write("theirs"); subprocess.run(["cmd", "/c", "mklink", "/J", os.path.join(d, "Link"), ap], capture_output=True)
    has = lambda *x: os.path.exists(os.path.join(d, *x)); exs = lambda q=False, *more: h.q(op="allow", apps=[ex, *more], quiet=q); exs(); _, w = started(["explorer.exe", d], "files here"); k = h.win("files here")
    if k:
        fl = lambda act, name, **m: h.a("file", window=k, act=act, name=name, **m)
        was = small(k); x = fl("folder", "Made"); works("file: new folder", "Explorer", has("Made"), slim(x)); x = fl("rename", "two.txt", to="deux.txt"); works("file: rename", "Explorer", has("deux.txt") and not has("two.txt"), slim(x))
        x = fl("copy", "one.txt", to="Sub"); works("file: copy", "Explorer", has("Sub", "one.txt") and has("one.txt"), slim(x)); x = fl("move", "three.txt", to="Sub"); works("file: move", "Explorer", has("Sub", "three.txt") and not has("three.txt"), slim(x))
        for act in ("move", "copy"): x = fl(act, "one.txt", to="Full"); check(not x["ok"] and open(os.path.join(d, "Full", "one.txt")).read() == "theirs", f"{act} never overwrites: {x.get('why', '')[:60]}"); x = fl(act, "one.txt", to="Link"); check(not x["ok"] and not x.get("held") and not os.listdir(ap), f"{act} into a link is refused: {x.get('why', '')[:60]}")
        x = fl("rename", "deux.txt", to="one.txt"); check(not x["ok"] and open(os.path.join(d, "one.txt")).read() == "one.txt", "rename never overwrites"); x = fl("folder", "Sub"); check(not x["ok"], "a folder that is there is not made again")
        for n, t in ((r"..\x", "y"), ("one.txt", r"..\y"), ("one.txt", "a:b"), ("one.txt", "CON"), ("nothing.txt", "y"), ("one.txt", "x.{ED7BA470-8E54-465E-825C-99712043E01C}")): x = fl("rename", n, to=t); check(not x["ok"] and not x.get("held"), f"rename {n} to {t} is refused: {x.get('why', '')[:50]}")
        x = fl("bin", "deux.txt"); check(x.get("held") is True and has("deux.txt"), f"the bin is asked about: {slim(x)}"); y = fl("bin", "deux.txt", yes=x.get("label", ""), ask=True); works("file: bin", "Explorer", not has("deux.txt"), slim(y))
        for n in ("ask-a.txt", "ask-b.txt", "swap.txt", "grow.txt"): open(os.path.join(d, n), "w").write(n)
        x = fl("bin", "ask-a.txt"); y = fl("bin", "ask-b.txt"); check(x.get("held") is True and "files here" in x["label"], f"the question says the folder: {slim(x)}"); z = fl("bin", "ask-a.txt", yes=x.get("label", ""), ask=True); check(not z["ok"] and has("ask-a.txt") and has("ask-b.txt"), f"two questions in one window: a yes to the first does nothing after the second was asked: {slim(z)}")
        z = fl("bin", "ask-b.txt", yes=x.get("label", ""), ask=True); check(not z["ok"] and has("ask-b.txt"), "nor does its wording on the second"); z = fl("rename", "ask-b.txt", to="other.txt", yes=y.get("label", ""), ask=True); check(not z["ok"] and has("ask-b.txt"), "a yes to the bin is none to another step"); z = fl("bin", "ask-b.txt", yes=y.get("label", ""), ask=True); check(z["ok"] and not has("ask-b.txt"), f"the yes to the second does the second: {slim(z)}")
        open(os.path.join(d, "ask-b.txt"), "w").write("again"); z = fl("bin", "ask-b.txt", yes=y.get("label", ""), ask=True); check(not z["ok"] and has("ask-b.txt"), "one yes counts once")
        x = fl("bin", "swap.txt"); os.rename(os.path.join(d, "swap.txt"), os.path.join(d, "was.txt")); open(os.path.join(d, "swap.txt"), "w").write("swap.txt"); z = fl("bin", "swap.txt", yes=x.get("label", ""), ask=True); check(x.get("held") is True and not z["ok"] and has("swap.txt"), f"another file with the same name after the question: refused: {slim(z)}")
        exs(False, notepad, np)
        for act, m in (("open", {}), ("copy", {"to": "Sub"}), ("move", {"to": "Sub"}), ("bin", {})):
            x = fl(act, "grow.txt", ask=True, **m); open(os.path.join(d, "grow.txt"), "a").write("more"); z = fl(act, "grow.txt", yes=x.get("label", ""), ask=True, **m); check(not z["ok"] and has("grow.txt") and not has("Sub", "grow.txt"), f"{act}: a file that changed after the question is refused: {slim(x)} {slim(z)}")
        exs(True, cmd, notepad, np)      # a terminal in the list without its own yes counts for nothing
        for n in ("evil.exe", "evil.bat", "evil.lnk", "x.reg"): x = fl("open", n); check(x.get("held") is True or not x["ok"], f"quiet: {n} is asked about or refused: {slim(x)}")
        h.q(op="allow", apps=[], all=True, strong=True, quiet=True); x = fl("open", "evil.bat"); check(x.get("held") is True, f"all, strong, quiet: a script is still asked about: {slim(x)}"); x = fl("open", "evil.exe"); check(x.get("held") is True, f"all, strong, quiet: a program is still asked about: {slim(x)}"); time.sleep(1); check(not has("ran.txt"), "the script did not run")
        x = fl("rename", "one.txt", to=".hidden"); check(x.get("held") is True, "quiet: a name that starts with a dot is asked about"); x = fl("rename", "one.txt", to="one.bat"); check(x.get("held") is True, "quiet: making a script of a text is asked about"); x = fl("folder", ".ssh"); check(x.get("held") is True, "quiet: a folder that starts with a dot is asked about")
        p2, w2 = started(["explorer.exe", ap], "crew-proof"); k2 = h.win("crew-proof")
        if k2: x = fl("copy", "one.txt", to=k2); check(x.get("held") is True and not os.listdir(ap), f"quiet: a place with settings is asked about: {slim(x)}"); u.PostMessageW(hwnd(k2), 16, 0, 0)
        r = h.a("look", window=k); f = find(r, "one"); e = find(r, "evil")
        if f:
            y = h.a("press", window=k, ref=f["n"], double=True); check(not y["ok"], "a double click on a file points to file"); x = h.a("press", window=k, ref=f["n"], button="right"); works("right click: list", "Explorer", x.get("list"), x.get("list") or x.get("why")); no_menu(k, was, "reading a file's menu")
            x = h.a("press", window=k, ref=f["n"], button="right", pick="Open"); check(x.get("held") is True or not x["ok"], f"quiet: Open in a file's menu is asked about, or refused: {slim(x)}"); x = h.a("press", window=k, ref=f["n"], button="right", pick="Copy"); check(not x["ok"] and not x.get("held"), "Copy in a file's menu is refused"); no_menu(k, was, "a refused pick")
            x = h.a("press", window=k, ref=f["n"], button="right", pick="Properties"); check(x.get("held") is True and "one.txt" in x["label"] or not x["ok"], f"quiet: every command of a file's menu is asked about, with its real name: {slim(x)}"); x, _ = h.yes("press", window=k, ref=f["n"], button="right", pick="Properties"); time.sleep(1); works("right click: pick", "Explorer", x["ok"], slim(x)); no_menu(k, was, "Properties"); [u.PostMessageW(w, 16, 0, 0) for w in tops() if text_of(w).startswith("one") and "Properties" in text_of(w)]
        hid = find(h.a("look", window=k), "report")      # report.pdf.exe: the window may hide the ending
        if hid:
            x = h.a("press", window=k, ref=hid["n"], button="right", pick="Open"); check("report.pdf.exe" in x.get("label", "") or not x["ok"] and not x.get("held"), f"quiet: a hidden ending is shown: {slim(x)}"); no_menu(k, was, "asking about a file with a hidden ending")
            h.a("press", window=k, ref=hid["n"]); b = find(h.a("look", window=k), "Delete", "button")
            if b: x = h.a("press", window=k, ref=b["n"]); check(not x["ok"] and (not x.get("held") or "report.pdf.exe" in x["label"]), f"quiet: a button of Explorer is asked about, with the real name: {slim(x)}")
            x = h.a("key", window=k, ref=hid["n"], key="return"); check(not x["ok"] and (not x.get("held") or "report.pdf.exe" in x["label"]), f"quiet: Return on a file says its real name: {slim(x)}")
        if e: x = h.a("press", window=k, ref=e["n"], button="right", pick="Run as administrator"); check(x.get("held") is True or not x["ok"], "quiet: running as administrator is asked about"); no_menu(k, was, "that")
        n = find(h.a("look", window=k), "address", "textfield")
        if n: x = h.a("fill", window=k, ref=n["n"], text="cmd.exe"); check(not x["ok"] and not x.get("held"), "quiet: writing in Explorer's address bar is refused")
        exs(True, notepad, np); x = fl("open", "one.txt"); t = []
        for _ in range(40):
            t = [x for x in tops() if "one" in text_of(x).lower() and "notepad" in text_of(x).lower()]
            if t: break
            time.sleep(.25)
        works("file: open a document", "Explorer", t, {**slim(x), "windows": [] if t else [text_of(w)[:40] for w in tops() if text_of(w)]}); [u.PostMessageW(w, 16, 0, 0) for w in t]
        exs(True); x = fl("open", "one.txt"); check(not x["ok"], f"a file that opens in an app nobody chose is refused: {x.get('why')}")
        x = fl("open", "Sub"); works("file: open a folder", "Explorer", x["ok"] and h.a("file", window=k, act="rename", name="three.txt", to="drei.txt")["ok"] and has("Sub", "drei.txt"), slim(x))
        h.q(op="allow", apps=[notepad]); check(not fl("folder", "Later")["ok"], "without Explorer in the list its windows are out of reach")
        u.PostMessageW(hwnd(k), 16, 0, 0)
    else: check(False, "Explorer: no window")
    check(part("files")[0], "files were handled behind the person"); subprocess.run(["cmd", "/c", "rmdir", os.path.join(d, "Link")], capture_output=True); shutil.rmtree(ap, ignore_errors=True)

def goes(name, exe, args, how):
    h.q(op="allow", apps=[exe], quiet=True); p, w = started([exe, *args, "http://127.0.0.1:8791/mail.html"], "proof mail", 60); k = h.win("proof mail", 20)
    if not k: works("go", f"{name} ({how})", False, "no window"); return p, None
    was = small(k)
    # an address with open: a new window of its own, and the one that is there keeps its page
    for url in ("https://crew.valnivo.eu/", "javascript:alert(1)", "file:///C:/", 'http://127.0.0.1:8791/" --load-extension=x', "http://127.0.0.1:8791/ --flag", "--flag"): x = h.a("open", app=exe, url=url); check(not x["ok"], f"{name}: open with {url[:40]} is refused: {x.get('why', '')[:50]}")
    if how != "plain": return goes_on(name, how, p, k, was)      # the app opens the person's own browser, not the one of this proof
    part(f"before a new window in {name}"); had = {x.get("window") for x in h.a("windows")["windows"]}; x = h.a("open", app=exe, url="http://127.0.0.1:8791/second.html?own"); time.sleep(1)
    new = [x.get("window") for x in h.a("windows")["windows"] if x.get("window") and x.get("window") not in had]
    works("an address in a new window", f"{name} ({how})", any("second.html?own" in h.a("look", window=n).get("url", "") for n in new), {"ms": x["ms"], "new": len(new), "why": x.get("why"), "note": x.get("note")})
    check("mail.html" in h.a("look", window=k).get("url", ""), f"{name}: the window that was open keeps its page")
    for n in new: u.PostMessageW(hwnd(n), 16, 0, 0)
    time.sleep(.5); b, away = part(f"a new window in {name}"); check(b, f"{name}: a new window left the person in front"); works("a new window keeps the front", f"{name} ({how})", away < .1, f"away for {away:.2f} s")
    return goes_on(name, how, p, k, small(k))
def goes_on(name, how, p, k, was):
    for url in ("https://crew.valnivo.eu/", "javascript:alert(1)", "file:///C:/", "edge://settings", "chrome://settings", "https://a@crew.valnivo.eu/", r"\\127.0.0.1\share", "//127.0.0.1/share", "devtools://devtools/bundled/inspector.html", "https://my.1password.com/", 'http://127.0.0.1:8791/ --flag', "https://crew.valnivo.eu\\.example.org/"): x = h.a("go", window=k, url=url); check(not x["ok"] and not x.get("held"), f"{name}: {url} is refused: {x.get('why', '')[:50]}")
    x = h.a("go", window=k, url="http://127.0.0.1:8791/second.html"); time.sleep(1); r = h.a("look", window=k); there = "second.html" in r.get("url", "")
    if not there: time.sleep(3); r = h.a("look", window=k); there = "second.html" in r.get("url", "")
    works("go", f"{name} ({how})", there, {"by": x.get("by"), "ms": x["ms"], "why": x.get("why"), "note": x.get("note")}); no_menu(k, was, f"go in {name}")
    y = h.a("go", window=k, url="http://127.0.0.1:8791/mail.html?3"); time.sleep(1); works("go, a second time", f"{name} ({how})", "mail.html?3" in h.a("look", window=k).get("url", ""), {"by": y.get("by"), "why": y.get("why")})
    b, away = part(f"go in {name}"); check(b, f"{name}: go left the person in front"); works("go keeps the front", f"{name} ({how})", away < .1, f"away for {away:.2f} s"); return p, k
for name, exe, own, plain in (("Edge", edge, [f"--user-data-dir={os.path.join(out, 'go-edge')}"], []), ("Chrome", r"C:\Program Files\Google\Chrome\Application\chrome.exe", [f"--user-data-dir={os.path.join(out, 'go-chrome')}"], []), ("Firefox", ff, ["-no-remote", "-profile", os.path.join(out, "ff")], [])):
    if not exe or not os.path.exists(exe): continue
    size = ["-width", "700", "-height", "560"] if name == "Firefox" else ["--no-first-run", "--no-default-browser-check", "--window-size=700,560", "--window-position=10,10"]
    for how, args in (("own profile", own), ("plain", plain)):
        with section(f"go: {name}, {how}"):
            p, k = goes(name, exe, args + size, how)
            if k and how == "plain":
                r = h.a("look", window=k); s = find(r, "Second page", "link"); was = small(k)
                if s: x = h.a("press", window=k, ref=s["n"], button="right"); works("right click: list", name, x.get("list"), x.get("list") or x.get("why")); no_menu(k, was, f"reading a link's menu in {name}"); x = h.a("press", window=k, ref=s["n"], button="right", pick="Inspect"); check(not x["ok"] and not x.get("held"), f"{name}: the developer tools stay closed"); no_menu(k, was, f"Inspect in {name}")
                b = find(r, "Send", "button")
                if b: x = h.a("press", window=k, ref=b["n"], ask=True); check(x.get("held") is True, "quiet: ask is honoured in a page"); x = h.a("press", window=k, ref=b["n"]); check(x["ok"], "quiet: Send is not asked about")
                h.q(op="allow", apps=[exe]); r = h.a("look", window=k); b = find(r, "Send", "button"); pw = next((i for i in r.get("items", []) if i["r"].startswith("password")), None)
                if b: check(h.a("press", window=k, ref=b["n"]).get("held") is True, "normal: Send is asked about")
                if pw: check(not h.a("press", window=k, ref=pw["n"], button="right")["ok"], "no menu on a password field")
        kill(p); subprocess.run(["taskkill", "/F", "/IM", os.path.basename(exe)], capture_output=True); time.sleep(1); to_front(); part("closed")

if edge:
    with section("lists in a page"):
        print("== A list in a page, and two buttons with one name"); open(os.path.join(out, "list.html"), "w").write("<title>proof list</title><select id=c aria-label=Colour><option>Red<option>Green<option>Blue</select><p><button onclick=\"t.textContent='first'\">Delete</button> <button onclick=\"t.textContent='second'\">Delete</button><p id=t>none</p>")
        h.q(op="allow", apps=[edge]); p, w = started([edge, f"--user-data-dir={os.path.join(out, 'list-edge')}", "--no-first-run", "--no-default-browser-check", "--window-size=700,560", "--window-position=10,10", "http://127.0.0.1:8791/out/list.html"], "proof list", 60); k = h.win("proof list", 20)
        if k:
            r = look(h, k, "list"); show(r, 40); c = find(r, "Colour", "combobox"); dels = [i for i in r.get("items", []) if i["r"] == "button" and i.get("l") == "Delete"]
            if c:
                was = small(k); x = h.a("press", window=k, ref=c["n"], pick="Blue", ask=True); check(x.get("held") is True and 'Colour: choose "Blue" (now Red)' in x["label"], f"the question says the list, the choice and what is there now: {slim(x)}"); y = h.a("press", window=k, ref=c["n"], pick="Blue", yes=x.get("label", ""), ask=True); time.sleep(.5); i = find(h.a("look", window=k), "Colour", "combobox") or {}; works("press with pick in a list", "Edge", "Blue" in i.get("v", ""), {**slim(y), "now": i.get("v")}); no_menu(k, was, "a choice in a list")
            else: check(False, "the list in the page was not found")
            if c and (not y["ok"] or "Blue" not in i.get("v", "")): print("     everything in that list, closed", subprocess.run(["powershell", "-NoProfile", "-Command", r"""Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes; $A=[System.Windows.Automation.AutomationElement]; $W=[System.Windows.Automation.TreeWalker]::RawViewWalker
                  function Show($e,$d){ $c=$e.Current; ('  '*$d)+$c.ControlType.ProgrammaticName+' | '+$c.Name+' | '+(($e.GetSupportedPatterns() | % ProgrammaticName) -join ','); if($d -lt 5){ $x=$W.GetFirstChild($e); while($x){ Show $x ($d+1); $x=$W.GetNextSibling($x) } } }
                  $k=New-Object System.Windows.Automation.PropertyCondition($A::NameProperty,'Colour'); $A::RootElement.FindAll('Children',[System.Windows.Automation.Condition]::TrueCondition) | ? { $_.Current.Name -like '*proof list*' } | % { $c=$_.FindFirst('Descendants',$k); if($c){ Show $c 0 } }"""], capture_output=True, text=True).stdout, flush=True)
            r = h.a("look", window=k); dels = [i for i in r.get("items", []) if i["r"] == "button" and i.get("l") == "Delete"]
            if len(dels) == 2:
                x = h.a("press", window=k, ref=dels[0]["n"]); y = h.a("press", window=k, ref=dels[1]["n"]); check(x.get("held") is True and y.get("held") is True, "both buttons are asked about"); z = h.a("press", window=k, ref=dels[0]["n"], yes=x.get("label", ""), ask=True); time.sleep(.3); check(not z["ok"] and find(h.a("look", window=k), "none") is not None, f"the yes to the first does not land on the second with the same name: {slim(z)}")
                z = h.a("press", window=k, ref=dels[1]["n"], yes=y.get("label", ""), ask=True); time.sleep(.5); check(not z["ok"] or find(h.a("look", window=k), "second") is not None, f"the yes to the second presses the second: {slim(z)}")
            else: check(False, "the two buttons were not found")
        else: check(False, "the page with a list: no window")
        kill(p); part("lists in a page")
with section("LibreOffice cells"):
    if len(sys.argv) > 3 and os.path.exists(sys.argv[3]):
        print("== LibreOffice cells"); so = sys.argv[3]; csv = os.path.join(out, "crew-cells.csv"); open(csv, "w").write("Name,Amount\nAda,1\nBob,2\n"); ids = [so, so.replace("soffice.exe", "soffice.bin"), so.replace("soffice.exe", "scalc.exe")]; h.q(op="allow", apps=ids, quiet=True)
        n0 = subprocess.run(["tasklist"], capture_output=True, text=True).stdout.lower().count("soffice.bin"); p, w = started([so, "--norestore", "--infilter=CSV:44,34,76,1", csv], "crew-cells", 100); k = h.win("crew-cells")
        if k:
            c = lambda rng, col, row, cols, rows, **m: h.a("cells", window=k, range=rng, col=col, row=row, cols=cols, rows=rows, **m)
            x = c("A1:B3", 1, 1, 2, 3); works("cells: read", "LibreOffice", x.get("cells") == [["Name", "Amount"], ["Ada", "1"], ["Bob", "2"]], slim(x)); x = c("A4:B5", 1, 4, 2, 2, values=[["Eve", "40"], ["Sum", "=SUM(B2:B4)"]]); works("cells: write and compute", "LibreOffice", x.get("cells") == [["Eve", "40"], ["Sum", "43"]], slim(x))
            for t in ('=WEBSERVICE("http://127.0.0.1:8791/second.html")', '=HYPERLINK("http://a")', "=DDE(\"soffice\";\"x\";\"a1\")", "@SUM(1)+cmd|'/c calc'!A0", "\uff1dWEBSERVICE(1)", "a\n=WEBSERVICE(1)", "=INDIRECT(\"A1\")", "=NOTKNOWN(1)", "='file:///c:/x'#A1"): x = c("D1", 4, 1, 1, 1, values=[[t]]); check(x.get("held") is True and (" ".join(t.split())[:20] in x["label"]), f"quiet: a cell that reaches out is asked about: {slim(x)}")
            check(not c("D1", 4, 1, 1, 1, values=[["=1+" + "1+" * 200 + 'WEBSERVICE("x")']])["ok"], "a formula too long to show is refused"); x = c("D1", 4, 1, 1, 1); check(x.get("cells") in ([[""]], None), f"nothing of it was written: {slim(x)}")
            check(not c("A1", 1, 1, 2, 1, values=[["one"]])["ok"], "values of another shape are refused"); was = small(k); x = h.a("menu", window=k, path=[]); works("menu list", "LibreOffice", len(x.get("list", [])) > 20, f"{len(x.get('list', []))} commands, {x['ms']} ms {x.get('why', '')[:80]} {x.get('note', '')}"); no_menu(k, was, "reading LibreOffice's menus")
            x = h.a("menu", window=k, path=["Tools", "Macros", "Run Macro..."]); check(x.get("held") is True or not x["ok"], f"quiet: macros are asked about: {slim(x)}"); no_menu(k, was, "macros")
            n1 = subprocess.run(["tasklist"], capture_output=True, text=True).stdout.lower().count("soffice.bin"); check(n1 <= max(n0, 1), f"no second LibreOffice was started ({n0}, {n1})")
        else: works("cells: read", "LibreOffice", False, "no window")
        if k: check(bool(u.IsWindow(hwnd(k))), "the LibreOffice that was open is still open")
        check(part("cells")[0], "cells were used behind the person"); kill(p); subprocess.run(["taskkill", "/F", "/IM", "soffice.bin"], capture_output=True)
with section("cells elsewhere"):
    h.q(op="allow", apps=[notepad, np]); x = h.win("", 1)
    if x: check(not h.a("cells", window=x, range="A1", col=1, row=1, cols=1, rows=1)["ok"], "cells only in a spreadsheet")

with section("take-over"):
    print("== Take-over: the real mouse and keyboard"); notes(True); open(note, "w").write(""); p, w = started([np, note], "crew-note"); k = h.win("crew-note")
    pos = lambda: (lambda q: (u.GetCursorPos(ctypes.byref(q)), (q.x, q.y))[1])(W.POINT()); log["real"] = True; u.SetCursorPos(700, 600); time.sleep(.3)
    def take(s=20, win=None, hh=None):
        hh = hh or h; n = len(hh.events); x = hh.a("take", window=win or k, seconds=s); check(x.get("held") is True and "mouse and keyboard" in x["label"] and str(s) in x["label"], f"the real mouse is asked about: {slim(x)}"); check(len(hh.events) == n, "nothing happens before the yes")
        y = hh.a("take", window=win or k, seconds=s, yes=x.get("label", ""), ask=True); print("     take", slim(y), flush=True); return y["ok"]
    def ended(hh=None, t=1.5):      # -> seconds until the program said that it is over
        hh = hh or h; s = time.time()
        while time.time() - s < t:
            if hh.events and not hh.events[-1][1]: return hh.events[-1][0]
            time.sleep(.005)
    content = lambda: ((field(h.a("look", window=k)) or {}).get("v") or "")
    if k and w:
        check(not h.a("take", window=k, seconds=500)["ok"], "no longer than 120 seconds"); check(h.a("take", window=k, seconds=0)["ok"], "giving back what nobody has is fine"); home = pos()
        if works("take-over: start", "Notepad", take()):
            check(h.events[-1][1] and u.GetForegroundWindow() == w, "it says so first, and the window is in front"); f = field(h.a("look", window=k)); x = h.a("press", window=k, ref=f["n"]); works("take-over: press", "Notepad", x["ok"], slim(x)); x = h.a("type", window=k, text="Real é ✓ words"); time.sleep(.3); works("take-over: type", "Notepad", "Real é ✓ words" in content(), slim(x))
            x = h.a("key", window=k, key="a", mods=["ctrl"]); x = h.a("type", window=k, text="instead"); time.sleep(.3); works("take-over: keys with ctrl", "Notepad", content().strip() == "instead", content()[:60])
            for key, mods in (("c", ["ctrl"]), ("v", ["ctrl"]), ("r", ["cmd"]), ("tab", ["alt"]), ("escape", ["ctrl"]), ("escape", ["ctrl", "shift"])): x = h.a("key", window=k, key=key, mods=mods); check(not x["ok"] and not x.get("held"), f"take-over: {'+'.join(mods + [key])} is refused")
            h.a("fill", window=k, ref=f["n"], text="\n".join(f"line {i}" for i in range(200))); x = h.a("scroll", window=k, ref=f["n"], dy=10); works("take-over: scroll", "Notepad", x["ok"], slim(x)); x = h.a("drag", window=k, x=60, y=120, to={"x": 160, "y": 160}); works("take-over: drag", "Notepad", x["ok"], slim(x)); check(not u.GetAsyncKeyState(1) & 0x8000, "the button is let go after a drag")
            check(h.a("type", window=k, text="x", ask=True).get("held") is True, "take-over: questions stay"); was = small(k); x = h.a("press", window=k, ref=f["n"], button="right"); no_menu(k, was, "an item's menu in a take-over")
            x = h.a("take", window=k, seconds=0); time.sleep(.3); check(x["ok"] and not h.events[-1][1], "it can be given back"); check(u.GetForegroundWindow() == mine, "the person has their window back"); check(pos() == home, f"the mouse is back in its place {home} {pos()}"); x = h.a("type", window=k, text="after"); check(not x["ok"] and "after" not in content(), "after it nothing real is typed")
        def person_acts(what, do, far=.1):
            if not take(): works(f"take-over ends: {what}", "Windows", False, "it did not start"); return
            f = field(h.a("look", window=k)); h.a("fill", window=k, ref=f["n"], text=""); h.a("press", window=k, ref=f["n"]); at = []
            threading.Thread(target=lambda: (time.sleep(.5), at.append(time.time()), do()), daemon=True).start(); x = h.a("type", window=k, text="abcdefghij" * 45); e = ended(); check(bool(e and at) and e - at[0] < far, f"{what} ends it at once: {round((e - at[0]) * 1000) if e and at else None} ms"); check(not x["ok"], f"{what}: the typing stopped {slim(x)}")
            n = len(content()); time.sleep(.4); check(len(content()) == n and n < 450, f"{what}: nothing more was typed ({n})"); x = h.a("press", window=k, ref=f["n"]); check(len([1 for _, o in h.events if o]) == len([1 for _, o in h.events if not o]), f"{what}: it stays over"); check(not any(u.GetAsyncKeyState(v) & 0x8000 for v in (1, 2, 16, 17, 18)), f"{what}: nothing is held down"); to_front()
        person_acts("the person moves the mouse", lambda: u.mouse_event(1, 5, 0, 0, 0)); person_acts("the person clicks", lambda: (u.mouse_event(2, 0, 0, 0, 0), u.mouse_event(4, 0, 0, 0, 0))); person_acts("the person scrolls", lambda: u.mouse_event(0x800, 0, 0, -120, 0)); person_acts("the person presses a key", lambda: (u.keybd_event(0x87, 0, 0, 0), u.keybd_event(0x87, 0, 2, 0)))
        person_acts("the mouse is put elsewhere by another program", lambda: u.SetCursorPos(300, 300), .3)
        if take(1): e = ended(t=4); check(bool(e) and 1 <= e - h.events[-2][0] < 2.6, "it ends when the time is over"); time.sleep(.4); check(u.GetForegroundWindow() == mine, "time over: the person has their window back")
        if take():      # another window comes to the front: nothing is typed into it
            h.a("press", window=k, ref=1); f = u.GetForegroundWindow(); u.AllowSetForegroundWindow(-1); a, b = ctypes.windll.kernel32.GetCurrentThreadId(), u.GetWindowThreadProcessId(f, None); u.AttachThreadInput(a, b, True); u.SetForegroundWindow(mine); u.AttachThreadInput(a, b, False); time.sleep(.2)
            if u.GetForegroundWindow() == mine: x = h.a("type", window=k, text="NOT HERE"); check(not x["ok"], f"another window in front stops it: {slim(x)}"); check(bool(ended()), "and it is over")
            h.a("take", window=k, seconds=0); to_front()
        if take():      # a key like F5 is a command, also in a text field
            was_text = content(); f = field(h.a("look", window=k)); h.a("press", window=k, ref=f["n"]); notes(False); check(h.a("look", window=k)["ok"], "a new choice of the person ends the take-over"); to_front()
            if take(): h.a("look", window=k); h.a("press", window=k, ref=f["n"]); x = h.a("key", window=k, key="f5"); check(x.get("held") is True and "f5" in x["label"], f"F5 in a text field is asked about: {slim(x)}"); h.a("take", window=k, seconds=0); check(content() == was_text, "and it was not pressed")
        h.q(op="allow", apps=[ex], quiet=True); rd = os.path.join(out, "real rows"); os.makedirs(rd, exist_ok=True); open(os.path.join(rd, "row.bat"), "w").write('echo ran > "%~dp0ran.txt"'); _, ew = started(["explorer.exe", rd], "real rows"); ek = h.win("real rows"); row = find(h.a("look", window=ek), "row") if ek else None
        if row and take(20, ek):
            row = find(h.a("look", window=ek), "row") or row; n = pos(); [h.a("press", window=ek, ref=row["n"]) for _ in range(3)]; check(not h.a("press", window=ek, ref=row["n"], double=True)["ok"], "take-over: no double click on a file"); time.sleep(1.5); check(not os.path.exists(os.path.join(rd, "ran.txt")), "take-over: presses on a file only select it"); check(pos() == n, "take-over: the mouse is not used on a file")
            h.a("key", window=ek, key="d", mods=["alt"]); x = h.a("type", window=ek, text="cmd"); check(not x["ok"], f"take-over: letters in Explorer's address bar are refused: {slim(x)}"); h.a("take", window=ek, seconds=0)
        if ew: u.PostMessageW(ew, 16, 0, 0)
        notes(True); to_front()
        h2 = Hands(); h2.q(op="allow", apps=[notepad, np], quiet=True)      # the app goes away in the middle of a drag
        if take(20, k, h2): h2.a("look", window=k); h2.p.stdin.write(json.dumps({"op": "act", "act": {"kind": "drag", "window": k, "x": 60, "y": 120, "to": {"x": 200, "y": 200}}}) + "\n"); h2.p.stdin.flush(); time.sleep(.35); h2.p.stdin.close(); h2.p.wait(5); time.sleep(.2); check(not u.GetAsyncKeyState(1) & 0x8000, "the app goes away in the middle of a drag: the button is let go"); check(bool(h2.events) and not h2.events[-1][1], "and it says that it is over")
        to_front()
    else: check(False, "take-over: no window")
    kill(p)
    if edge:
        h.q(op="allow", apps=[edge]); p, w = started([edge, f"--user-data-dir={os.path.join(out, 'take-edge')}", "--no-first-run", "--no-default-browser-check", "--window-size=700,560", "--window-position=10,10", "http://127.0.0.1:8791/mail.html"], "proof mail", 60); k = h.win("proof mail", 20)
        if k and take():
            r = h.a("look", window=k); pw, to, b = next((i for i in r["items"] if i["r"].startswith("password")), None), find(r, "To", "textfield"), find(r, "Send", "button")
            if pw: check(not h.a("press", window=k, ref=pw["n"])["ok"] and not h.a("type", window=k, ref=pw["n"], text="x")["ok"], "take-over: a password field is refused"); check(not h.a("press", window=k, x=pw["x"], y=pw["y"])["ok"], "take-over: also by its place")
            msg = find(r, "Message")
            if msg: h.a("press", window=k, ref=msg["n"]); h.a("key", window=k, key="tab"); x = h.a("type", window=k, text="x"); check(not x["ok"], f"take-over: typing into a password field reached with Tab is refused: {slim(x)}")
            if to: x = h.a("type", window=k, ref=to["n"], text="real@example.test"); works("take-over: type", "Edge", find(h.a("look", window=k), "real@example.test"), slim(x))
            for key, mods in (("f12", []), ("i", ["ctrl", "shift"]), ("j", ["ctrl", "shift"])): check(not h.a("key", window=k, key=key, mods=mods)["ok"], "take-over: no developer tools")
            r = h.a("look", window=k); b = find(r, "Send", "button"); x = h.a("press", window=k, ref=b["n"]) if b else {}; check(x.get("held") is True, "take-over: Send is still asked about")
            u.mouse_event(1, 4, 0, 0, 0); check(bool(ended()), "the person's way to the yes ends it"); n = len(h.events)
            if x.get("held"): to_front(); y = h.a("press", window=k, ref=b["n"], yes=x["label"], ask=True); time.sleep(.8); works("take-over: one step after the yes", "Edge", find(h.a("look", window=k), "sent to"), slim(y)); check([o for _, o in h.events[n:]] == [True, False] or not y["ok"], f"that one step, and it is over {h.events[n:]}"); check(h.a("press", window=k, ref=b["n"]).get("held") is True, "the next one is asked about again")
        kill(p)
    u.SetCursorPos(*home) if k and w else None; time.sleep(.3); log["real"] = False; to_front(); part("take-over")

with section("a terminal, quiet"):
    print("== A terminal, quiet"); h.q(op="allow", apps=[cmd], strong=True, quiet=True); print("     open", slim(h.a("open", app=cmd))); k = h.win(); r = h.a("look", window=k) if k else {}; f = field(r)
    if f:
        x = h.a("type", window=k, ref=f["n"], text="echo quiet"); check(x.get("held") is True and "echo quiet" in x["label"], f"quiet: typing in a terminal is asked about: {slim(x)}"); x = h.a("key", window=k, ref=f["n"], key="return"); check(x.get("held") is True or not x["ok"], f"quiet: Return in a terminal is asked about: {slim(x)}")
        x = h.a("press", window=k, ref=f["n"], button="right"); check(not x["ok"], "no right click in a terminal: it pastes"); x = h.a("take", window=k, seconds=5); check(x.get("held") is True, "quiet: the real mouse over a terminal is asked about")
    if k: u.PostMessageW(hwnd(k), 16, 0, 0)
    to_front(); part("a terminal, quiet")

with section("a program that can run commands"):
    print("== A program that can run commands, quiet"); pyw = os.path.join(pydir, "pythonw.exe"); tk = "import tkinter as t;r=t.Tk();r.title('crew-test-strong');t.Button(r,text='Deploy').pack();r.mainloop()"
    if os.path.exists(pyw):
        h.q(op="allow", apps=[], all=True, quiet=True); p, w = started([pyw, "-c", tk], "crew-test-strong"); check(w and f"w{w}" not in {x.get("window") for x in h.a("windows")["windows"]}, "all apps: an interpreter needs its own yes")
        h.q(op="allow", apps=[], all=True, strong=True, quiet=True); r = h.a("look", window=f"w{w}") if w else {}
        for i in [i for i in r.get("items", []) if i["r"] in ("button", "menuitem")][:4]: x = h.a("press", window=f"w{w}", ref=i["n"]); check(not x["ok"], f"quiet: a button of a strong app is asked about: {i.get('l', '')!r} {slim(x)}")
        x = h.a("key", window=f"w{w}", key="g", mods=["ctrl"]) if w and r.get("ok") else {"ok": False}; check(not x["ok"], f"quiet: a shortcut there is asked about or refused: {slim(x)}"); kill(p)
    part("strong apps")

with section("the settings"):
    print("== The settings of Windows, quiet"); st = next((a for a in apps if "immersivecontrolpanel" in a["id"].lower()), None); check(st is None or st["strong"] is True, f"the settings need their own yes: {st}")
    if st:
        h.q(op="allow", apps=[st["id"]], quiet=True); check(not h.a("open", app=st["id"])["ok"], "the settings do not open without it"); h.q(op="allow", apps=[st["id"]], strong=True, quiet=True)
        def ids(what):      # the ids this Windows gives its settings: for the list in rules.rs
            print("     ids of", what, subprocess.run(["powershell", "-NoProfile", "-Command", r"""Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes; $A=[System.Windows.Automation.AutomationElement]; $T=[System.Windows.Automation.Condition]::TrueCondition
              foreach($w in $A::RootElement.FindAll('Children',$T)){ if($w.Current.ClassName -ne 'ApplicationFrameWindow'){continue}; $w.FindAll('Descendants',$T) | ? { $_.Current.AutomationId } | select -First 150 | % { $s=$null; $p=$null; if($_.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern,[ref]$p)){$s=$p.Current.IsSelected}; $_.Current.ControlType.ProgrammaticName.Substring(12)+':'+$_.Current.AutomationId+$(if($s){'*'}) } }"""], capture_output=True, text=True).stdout.split(), flush=True)
        def goes_to(uri):      # the proof opens the page itself, as the person would
            subprocess.Popen(["explorer.exe", uri]); time.sleep(3); to_front(); part("the proof itself opened " + uri); k = h.win("", 5); return k, h.a("look", window=k) if k else {}
        print("     open", slim(h.a("open", app=st["id"]))); time.sleep(2); to_front(); k = h.win("", 10); check(part("open")[0], "the settings opened behind the person")
        if k: r = look(h, k, "settings-home"); show(r, 40); ids("the first page"); check(not h.a("take", window=k, seconds=5).get("held") and not h.a("take", window=k, seconds=5)["ok"], "no real mouse in the settings")
        k, r = goes_to("ms-settings:display"); show(r, 40); ids("display")
        if k:
            there = r.get("url") == "settings:display"; works("settings: an allowed page is read", "Settings", there, {"url": r.get("url"), "note": r.get("note")})
            i = next((i for i in r.get("items", []) if i["r"] == "button" and i.get("v") in ("0", "1") and not i.get("off")), None)      # one that can be used: a machine without a screen has some switched off
            if there and i:
                x = h.a("press", window=k, ref=i["n"]); check(x.get("held") is True and x["label"].startswith("Settings, display: "), f"quiet: a switch of the settings is asked about: {slim(x)}"); works("settings: the question says how it is now", "Settings", "(now o" in x.get("label", ""), x.get("label"))      # no yes: nothing is changed
                check(h.a("press", window=k, ref=i["n"], yes="another", ask=True)["ok"] is False, "a yes to other words changes nothing")
            for i in [i for i in r.get("items", []) if there and i["r"] == "combobox" and not i.get("off")][:3]:      # no yes: nothing is changed
                x = h.a("press", window=k, ref=i["n"], pick="crew-no-such-choice"); check(x.get("held") is True and x["label"].startswith("Settings, display: ") and 'choose "crew-no-such-choice"' in x["label"], f"quiet: a choice in a list of the settings is asked about: {slim(x)}"); works("settings: a list says what is chosen now", "Settings", "(now " in x.get("label", ""), x.get("label"))
            if there: works("settings: scroll", "Settings", h.a("scroll", window=k, dy=5)["ok"])
        for uri in ("ms-settings:signinoptions", "ms-settings:privacy", "ms-settings:developers", "ms-settings:startupapps", "ms-settings:clipboard", "ms-settings:remotedesktop", "ms-settings:recovery", "ms-settings:yourinfo", "ms-settings:privacy-backgroundapps", "ms-settings:privacy-webcam"):
            k, r = goes_to(uri); ids(uri) if uri in ("ms-settings:signinoptions", "ms-settings:privacy") else None
            check(not k or not r.get("ok") or r.get("url") == "settings:closed" and not r.get("jpeg"), f"{uri} is closed: {slim(r)}")
            if k and r.get("ok"):
                check(all(i["r"] in ("row", "treeitem", "tab", "button", "link") for i in r["items"]), "only the way to other pages is shown"); x = h.a("fill", window=k, ref=1, text="x"); check(not x["ok"] and not x.get("held"), "nothing is written there")
                for i in r["items"]: check(not any(t in i.get("l", "").lower() for t in ("account", "privacy", "sign-in")), f"no way to a closed page is offered: {i.get('l')}")
        subprocess.run(["taskkill", "/F", "/IM", "SystemSettings.exe"], capture_output=True)
    else: print("     the settings are not in the list of apps on this machine: not checked")
    to_front(); part("settings")

with section("the end"):
    h.q(op="allow", apps=[notepad]); check(all("notepad" in x["app"].lower() for x in h.a("windows")["windows"]), "only the chosen app is seen")
    t = time.time(); h.p.stdin.close(); h.p.wait(5); check(time.time() - t < 1, "it ends at once when the app goes away")
log["on"] = False; time.sleep(.5); typed = open(os.path.join(out, "typed.txt")).read(); check(typed == "", f"nothing landed in the person's window {typed!r}")
check(log["mouse"] == 0, f"the mouse did not move ({log['mouse']})"); check(log["clip"] == 0, f"the clipboard did not change ({log['clip']})")
print("\n| | Where | Works | |\n|---|---|---|---|"); [print(f"| {a} | {w} | {'yes' if ok else 'no'} | {n[:160]} |") for a, w, ok, n in table]
srv.kill(); person.kill(); print("\nFAILED:" if bad else "\nall rules held", *bad, sep="\n  "); sys.exit(1 if bad else 0)
