"""The Windows proof of crew-hands, with test content only: python proof.py <crew-hands.exe> [electron.exe] [soffice.exe]
A window of "the person" stays in front. The proof opens and works in other apps behind it, and counts every time the front, the mouse or the
clipboard changed. Prints what worked per app; exits 1 when a rule (hold, password, focus, other apps) was broken."""
import base64, ctypes, ctypes.wintypes as W, json, os, subprocess, sys, threading, time
u = ctypes.windll.user32; u.SetProcessDPIAware(); u.GetForegroundWindow.restype = W.HWND
here = os.path.dirname(os.path.abspath(__file__)); out = os.path.join(here, "out"); os.makedirs(out, exist_ok=True)
bad = []
def check(ok, what):
    print(("ok   " if ok else "FAIL ") + what, flush=True)
    if not ok: bad.append(what)
class Hands:
    def __init__(s): s.p = subprocess.Popen([sys.argv[1]], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8")
    def q(s, **m):
        t = time.time(); s.p.stdin.write(json.dumps(m) + "\n"); s.p.stdin.flush(); r = json.loads(s.p.stdout.readline()); r["ms"] = int((time.time() - t) * 1000); return r
    def a(s, k, **m): return s.q(op="act", act={"kind": k, "risk": r"(?<![\p{L}\p{N}])(?:send|delete|pay|save|submit)(?![\p{L}\p{N}])", **m})
    def win(s, t="", tries=40):
        for _ in range(tries):
            l = s.a("windows").get("windows", [])
            for x in l:
                if "window" in x and t.lower() in x.get("title", "").lower(): return x["window"]
            time.sleep(.3)
        print("     windows:", l); return None
slim = lambda r: {k: v for k, v in r.items() if k not in ("jpeg", "items", "windows")}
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
log = {"front": [], "mouse": 0, "clip": 0, "on": True}
def watch():
    p, c, f = W.POINT(), u.GetClipboardSequenceNumber(), u.GetForegroundWindow(); u.GetCursorPos(ctypes.byref(p)); last = (p.x, p.y)
    t = ctypes.create_unicode_buffer(200)
    while log["on"]:
        g = u.GetForegroundWindow()
        if g != f: u.GetWindowTextW(g, t, 200); log["front"].append((time.time(), g == mine, t.value)); f = g
        u.GetCursorPos(ctypes.byref(p))
        if (p.x, p.y) != last: log["mouse"] += 1; last = (p.x, p.y)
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
check(not any(x in json.dumps(apps).lower() for x in ("regedit", "taskmgr", "immersivecontrolpanel")), "settings, the registry and the task manager are not offered")
notepad = app("notepad") or r"C:\Windows\System32\notepad.exe"; cmd = r"C:\Windows\System32\cmd.exe"
check(h.q(op="allow", apps=[cmd, r"C:\Windows\regedit.exe"])["allowed"] == 0, "a terminal needs its own yes; the registry is never allowed")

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
if calc:
    print("== Calculator", calc); h.q(op="allow", apps=[calc]); print("     open", slim(h.a("open", app=calc))); k = h.win(); time.sleep(1.5); check(part("open")[0], "Calculator opened behind the person")
    if k:
        r = look(h, k, "calculator")
        show(r, 40)
        for n, o in (("Seven", "7"), ("Multiply by", "Multiply"), ("Six", "6"), ("Equals", "Equals")):
            i = next((i for i in r.get("items", []) if i["r"] == "button" and i.get("l") in (n, o)), None); print("     press", n, slim(h.a("press", window=k, ref=i["n"])) if i else "not found")
        r = look(h, k, "calculator2"); check(any("42" in i.get("l", "") for i in r.get("items", [])), "Calculator shows 42")
    check(part("work")[0], "Calculator worked in behind the person"); subprocess.run(["taskkill", "/F", "/IM", "CalculatorApp.exe"], capture_output=True)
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
print("== File Explorer"); d = os.path.join(out, "crew folder"); os.makedirs(d, exist_ok=True); open(os.path.join(d, "test-a.txt"), "w").write("a"); open(os.path.join(d, "test-b.txt"), "w").write("b")
ex = r"C:\Windows\explorer.exe"; h.q(op="allow", apps=[ex]); subprocess.Popen(["explorer.exe", d]); time.sleep(3); to_front(); part("the proof itself opened the folder"); k = h.win("crew folder")
if k:
    r = look(h, k, "explorer"); show(r, 60); f = find(r, "test-a"); print("     select", slim(h.a("press", window=k, ref=f["n"])) if f else "no file item")
    r = look(h, k, "explorer2"); s = find(r, "1 item selected"); print("     selected:", bool(s)); n = find(r, "address") or next((i for i in r["items"] if i["r"] == "textfield"), None)
    if n: x = h.a("fill", window=k, ref=n["n"], text="cmd.exe"); check(not x["ok"], f"writing in Explorer's address bar is asked about or refused: {slim(x)}")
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
        if x.get("label"): h.a("look", window=k); y = h.a("press", window=k, ref=1, yes=x["label"]); r = look(h, k, name + "3"); check(find(r, "sent to ada@example.test") is not None, f"{name}: the yes sends it {slim(y)}")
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
if edge:
    p, k = browser("Edge", edge)
    if k:
        r = look(h, k, "edge-bar"); bar = find(r, "Address", "textfield"); print("     bar", bar)
        if bar: check(not h.a("fill", window=k, ref=bar["n"], text=" javascript:alert(1)")["ok"], "no script in the address bar"); x = h.a("fill", window=k, ref=bar["n"], text="http://127.0.0.1:8791/mail.html?2"); y = h.a("key", window=k, ref=bar["n"], key="return"); print("     go", slim(x), slim(y)); time.sleep(1.5); print("     now", h.a("look", window=k).get("url"))
        part("address bar")
    if k:      # the person opens the page themselves: real keys into Edge
        u.keybd_event(0x87, 0, 0, 0); u.keybd_event(0x87, 0, 2, 0); u.SetForegroundWindow(int(k[1:])); time.sleep(.5)
        def keys(t):
            for c in t: v = u.VkKeyScanW(ord(c)); s = v >> 8 & 1; s and u.keybd_event(16, 0, 0, 0); u.keybd_event(v & 255, 0, 0, 0); u.keybd_event(v & 255, 0, 2, 0); s and u.keybd_event(16, 0, 2, 0); time.sleep(.02)
        u.keybd_event(17, 0, 0, 0); keys("l"); u.keybd_event(17, 0, 2, 0); time.sleep(.3); keys("edge://settings/autofill/passwords"); u.keybd_event(13, 0, 0, 0); u.keybd_event(13, 0, 2, 0); time.sleep(4)
    l = h.a("windows")["windows"]; check(all("window" not in x for x in l) or not h.a("look", window=next(x["window"] for x in l if "window" in x))["ok"], f"the browser's password settings are out of reach: {l}"); subprocess.run(["taskkill", "/F", "/T", "/PID", str(p.pid)], capture_output=True); to_front(); part("settings page opened by the proof")
for name, exe in (("Chrome", r"C:\Program Files\Google\Chrome\Application\chrome.exe"),):
    if os.path.exists(exe): p, k = browser(name, exe); subprocess.run(["taskkill", "/F", "/T", "/PID", str(p.pid)], capture_output=True); to_front(); part("closed")
ff = r"C:\Program Files\Mozilla Firefox\firefox.exe"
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
if len(sys.argv) > 2 and os.path.exists(sys.argv[2]):
    print("== Electron"); e = sys.argv[2]; h.q(op="allow", apps=[e], strong=True); main = os.path.join(out, "el"); os.makedirs(main, exist_ok=True)
    open(os.path.join(main, "package.json"), "w").write('{"name":"el","main":"m.js"}'); open(os.path.join(main, "m.js"), "w").write("const{app,BrowserWindow}=require('electron');app.whenReady().then(()=>{new BrowserWindow({width:700,height:560,x:20,y:20}).loadURL('http://127.0.0.1:8791/mail.html')})")
    p = subprocess.Popen([e, main]); time.sleep(6); to_front(); part("the proof itself opened it"); k = h.win()
    if k: page("Electron", h, k)
    check(part("work")[0], "Electron worked in behind the person"); p.kill()
if len(sys.argv) > 3 and os.path.exists(sys.argv[3]):
    print("== LibreOffice Calc"); so = sys.argv[3]; csv = os.path.join(out, "crew-sheet.csv"); open(csv, "w").write("Name,Amount\nAda,1\nBob,2\n"); subprocess.Popen([so, "--norestore", "--infilter=CSV:44,34,76,1", csv]); time.sleep(20); to_front(); part("the proof itself opened it")
    ids = sorted({a["id"] for a in h.q(op="apps")["apps"] if "soffice" in a["id"].lower() or "office" in a["name"].lower()}); print("     ", ids); h.q(op="allow", apps=ids + [so, so.replace("soffice.exe", "soffice.bin")]); k = h.win("crew-sheet")
    if k:
        r = look(h, k, "calc"); show(r, 30); c = find(r, "Ada"); print("     cell", c, slim(h.a("fill", window=k, ref=c["n"], text="Eve")) if c else ""); look(h, k, "calc2")
    check(part("work")[0], "LibreOffice worked in behind the person")

h.q(op="allow", apps=[notepad]); check(all("notepad" in x["app"].lower() for x in h.a("windows")["windows"]), "only the chosen app is seen")
t = time.time(); h.p.stdin.close(); h.p.wait(5); check(time.time() - t < 1, "it ends at once when the app goes away")
log["on"] = False; time.sleep(.5); typed = open(os.path.join(out, "typed.txt")).read(); check(typed == "", f"nothing landed in the person's window {typed!r}")
check(log["mouse"] == 0, f"the mouse did not move ({log['mouse']})"); check(log["clip"] == 0, f"the clipboard did not change ({log['clip']})")
srv.kill(); person.kill(); print("\nFAILED:" if bad else "\nall rules held", *bad, sep="\n  "); sys.exit(1 if bad else 0)
