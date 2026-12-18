//! Side by side: an agent works in
//! apps the person picked, in the background, on macOS and Windows. The page gives the app a grant's pass once; from then on the app asks Crew for work
//! itself (POST /api/screen/app, outgoing only), so no screen share and no open chat tab is needed.
//!
//! The work is done by crew-hands (desktop/hands/main.swift on a Mac, desktop/hands/win on Windows), a small program beside this app's own: it
//! knows the system's windows and is all that differs between the two; this file knows
//! Crew. It is started with the grant and killed with it, so Stop also stops a step that is under way. A small window stays in sight the
//! whole time: who works in which apps, until when, Stop, and the question before something is sent, deleted, paid or allowed.
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// How long one step may take in crew-hands (under Crew's 20 s per step).
const STEP: Duration = Duration::from_secs(18);
/// No answer from Crew for this long: the grant counts as over here too.
const OFFLINE: Duration = Duration::from_secs(4 * 60);

/// What the small window and the page show. `gen` changes with every start and stop.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Live {
    pub gen: u64,
    pub agent: String,
    pub at: String,
    pub apps: Vec<(String, String)>,
    pub hold: Option<(u64, String)>,
    /// every app; and no questions before send / delete / pay / allow: both the person's choice, for this grant only
    pub all: bool,
    pub quiet: bool,
    /// the agent has the real mouse and keyboard right now (after the person's yes)
    pub real: bool,
}
/// What the person chose at Start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Setup {
    pub apps: Vec<(String, String)>,
    pub strong: bool,
    pub all: bool,
    pub quiet: bool,
    /// the end as a clock time, "" = until they stop it
    pub at: String,
}
/// How it ended last time: "" (not yet), "stopped", "over", "ended" (Crew ended it: stopped elsewhere, given again), "lost" (Crew does not know the grant: it restarted), "offline", "broken".
type Ended = Mutex<&'static str>;
/// One request to Crew: (body, seconds to wait) -> status and answer; Err = no connection. Tests pass a fake.
pub type Crew = Arc<dyn Fn(Value, u64) -> Result<(u16, Value), String> + Send + Sync>;
type OnChange = Arc<dyn Fn(Option<Live>) + Send + Sync>;

struct Worker {
    child: Arc<Mutex<Child>>,
    lines: mpsc::Receiver<Value>,
    n: u64,
}
impl Worker {
    fn start(bin: &PathBuf) -> Result<Worker, String> {
        Worker::start_with(bin, |_| {})
    }
    /// `event` hears what the program says by itself: {"event": "real", "on": false} when the real mouse went back to the person.
    fn start_with(bin: &PathBuf, event: impl Fn(Value) + Send + 'static) -> Result<Worker, String> {
        let mut c = Command::new(bin);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // no console window
        let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
            .map_err(|_| "this needs macOS 14 or newer".to_string())?;
        let out = child.stdout.take().ok_or("no pipe")?;
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines() {
                let Ok(l) = l else { break };
                if let Ok(v) = serde_json::from_str::<Value>(&l) {
                    if v.get("event").is_some() {
                        event(v);
                        continue;
                    }
                    if tx.send(v).is_err() {
                        break;
                    }
                }
            }
        });
        Ok(Worker { child: Arc::new(Mutex::new(child)), lines, n: 0 })
    }
    fn ask(&mut self, m: Value, wait: Duration) -> Result<Value, String> {
        self.ask_while(m, wait, || true)
    }
    /// `go_on` is asked about every second while the answer is not there: false gives up, and the caller ends the program.
    fn ask_while(&mut self, mut m: Value, wait: Duration, go_on: impl Fn() -> bool) -> Result<Value, String> {
        self.n += 1;
        m["id"] = json!(self.n);
        lock(&self.child).stdin.as_mut().ok_or("the helper ended")?.write_all(format!("{m}\n").as_bytes()).map_err(|_| "the helper ended".to_string())?;
        let end = Instant::now() + wait;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let v = match self.lines.recv_timeout(left.min(Duration::from_secs(1))) {
                Ok(v) => v,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err("the helper ended".into()),
                Err(_) if Instant::now() >= end => return Err("that app did not answer in time".into()),
                Err(_) if go_on() => continue,
                Err(_) => return Err("control ended".into()),
            };
            if v.get("id").and_then(Value::as_u64) == Some(self.n) {
                return Ok(v);
            }
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let mut c = lock(&self.child);
        let _ = c.kill();
        let _ = c.wait();
    }
}

pub struct Hands {
    bin: Option<PathBuf>,
    live: Mutex<Option<Live>>,
    ended: Ended,
    gen: AtomicU64,
    crew: Mutex<Option<Crew>>,
    /// the running crew-hands: Stop ends it at once, also in the middle of a step
    child: Mutex<Option<(u64, Arc<Mutex<Child>>)>>,
    /// one start at a time
    starting: Mutex<()>,
    on_change: OnChange,
}

impl Hands {
    pub fn new(bin: Option<PathBuf>, on_change: impl Fn(Option<Live>) + Send + Sync + 'static) -> Arc<Hands> {
        Arc::new(Hands { bin, live: Mutex::new(None), ended: Mutex::new(""), gen: AtomicU64::new(0), crew: Mutex::new(None), child: Mutex::new(None), starting: Mutex::new(()), on_change: Arc::new(on_change) })
    }
    /// What the page needs before and while it runs: the apps that are open (without the ones never touched), what macOS allows, what is on.
    pub fn status(&self, ask: bool) -> Value {
        let Some(bin) = &self.bin else { return json!({"ok": 0, "why": "no_worker"}) };
        let mut w = match Worker::start(bin) {
            Ok(w) => w,
            Err(_) => return json!({"ok": 0, "why": if cfg!(windows) { "no_worker" } else { "old_macos" }}),
        };
        let st = w.ask(json!({"op": "status", "ask": ask}), Duration::from_secs(8));
        let apps = w.ask(json!({"op": "apps"}), Duration::from_secs(8));
        let (Ok(st), Ok(apps)) = (st, apps) else { return json!({"ok": 0, "why": "old_macos"}) };
        let live = self.now();
        json!({"ok": 1, "more": 1, "accessibility": st["accessibility"], "pictures": st["pictures"], "apps": apps["apps"], "os": std::env::consts::OS, "on": live.is_some(), "ended": *lock(&self.ended)})
    }
    /// The cheap look while it runs: no program is started for it.
    pub fn brief(&self) -> Value {
        json!({"ok": 1, "on": self.now().is_some(), "ended": *lock(&self.ended)})
    }
    pub fn now(&self) -> Option<Live> {
        lock(&self.live).clone()
    }

    /// Start on a grant: Crew must know the pass first (its first answer names the agent and the time left).
    pub fn start(self: &Arc<Self>, crew: Crew, set: Setup) -> Result<(), String> {
        let bin = self.bin.clone().ok_or("no_worker")?;
        if set.apps.is_empty() && !set.all {
            return Err("apps".into());
        }
        let _one = lock(&self.starting);
        self.end("");
        let was = self.gen.load(Ordering::SeqCst);
        let gen = was + 1;
        let me = self.clone();
        let told = crew.clone();
        let mut w = Worker::start_with(&bin, move |e| {
            if e["event"] == json!("real") {
                let on = e["on"] == json!(true);
                me.change(gen, |l| l.real = on);
                let c = told.clone(); // Crew takes no approval while the agent has the real mouse
                std::thread::spawn(move || c(json!({"op": "on", "real": on}), 5));
            }
        })?;
        let st = w.ask(json!({"op": "status"}), Duration::from_secs(8))?;
        if st["accessibility"] != json!(true) || st["pictures"] != json!(true) {
            return Err("permission".into());
        }
        let first = match crew(json!({"op": "next", "wait": 0, "more": 1}), 10) {
            Ok((200, v)) if v["ok"] == json!(1) => v,
            Ok(_) => return Err("pass".into()),
            Err(_) => return Err("offline".into()),
        };
        // not to be asked counts only when the person's page and Crew both say so
        let quiet = set.quiet && first["quiet"] == json!(true);
        let all = set.all && first["all"] == json!(true);
        let ids: Vec<&String> = set.apps.iter().map(|a| &a.0).collect();
        if w.ask(json!({"op": "allow", "apps": ids, "strong": set.strong, "all": all, "quiet": quiet}), Duration::from_secs(8))?["allowed"].as_u64().unwrap_or(0) == 0 {
            return Err("apps".into());
        }
        if self.gen.compare_exchange(was, gen, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return Err("stopped".into()); // Stop was pressed while it was starting
        }
        let agent: String = first["agent"].as_str().unwrap_or("A crew agent").chars().filter(|c| !c.is_control()).take(60).collect();
        let until = Instant::now() + Duration::from_millis(first["left_ms"].as_u64().unwrap_or(0).min(366 * 24 * 3600 * 1000) + 5_000);
        *lock(&self.child) = Some((gen, w.child.clone()));
        *lock(&self.crew) = Some(crew.clone());
        *lock(&self.ended) = "";
        let live = Live { gen, agent, at: set.at, apps: set.apps, all, quiet, ..Default::default() };
        *lock(&self.live) = Some(live.clone());
        (self.on_change)(Some(live));
        let me = self.clone();
        std::thread::spawn(move || {
            let why = me.run(gen, &mut w, &crew, first, until);
            if me.gen.load(Ordering::SeqCst) == gen {
                me.end(why); // before the program is ended below: it lets go of the mouse and gives the person their window back
            }
            lock(&me.child).take_if(|p| p.0 == gen);
            drop(w);
        });
        Ok(())
    }

    fn run(&self, gen: u64, w: &mut Worker, crew: &Crew, first: Value, until: Instant) -> &'static str {
        let (mut next, mut heard) = (Some(first), Instant::now());
        loop {
            if self.gen.load(Ordering::SeqCst) != gen {
                return "stopped";
            }
            if Instant::now() > until {
                return "over";
            }
            let v = match next.take() {
                Some(v) => v,
                None => {
                    let shows = self.now().and_then(|l| l.hold).map_or(0, |h| h.0);
                    match crew(json!({"op": "next", "hold": shows, "more": 1}), 40) {
                        Ok((200, v)) => v,
                        Ok((404, v)) => return ended_as(&v),
                        _ => {
                            if heard.elapsed() > OFFLINE {
                                return "offline";
                            }
                            std::thread::sleep(Duration::from_secs(2));
                            continue;
                        }
                    }
                }
            };
            heard = Instant::now();
            let hold = v["hold"]["id"].as_u64().map(|id| (id, v["hold"]["what"].as_str().unwrap_or("").chars().take(500).collect::<String>()));
            self.show(gen, hold);
            let Some(id) = v["job"]["id"].as_u64() else { continue };
            if self.gen.load(Ordering::SeqCst) != gen {
                return "stopped";
            }
            // a step can take seconds: a Stop pressed elsewhere and the end of the time count in the middle of it too
            let gone = Mutex::new(None);
            let r = w.ask_while(json!({"op": "act", "act": v["job"]["act"]}), STEP, || {
                if Instant::now() > until {
                    *lock(&gone) = Some("over");
                } else if let Ok((404, v)) = crew(json!({"op": "on"}), 3) {
                    *lock(&gone) = Some(ended_as(&v));
                }
                lock(&gone).is_none()
            });
            if let Some(why) = *lock(&gone) {
                return why;
            }
            if self.gen.load(Ordering::SeqCst) != gen {
                return "stopped";
            }
            let broken = r.is_err();
            let mut r = r.unwrap_or_else(|why| json!({"ok": false, "why": why}));
            if let Some(o) = r.as_object_mut() {
                o.remove("id");
            }
            for _ in 0..3 {
                if crew(json!({"op": "done", "id": id, "r": r}), 20).is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(700));
            }
            if broken {
                return "broken"; // a step that hangs may still land: the program is ended, and so is the grant
            }
        }
    }
    fn show(&self, gen: u64, hold: Option<(u64, String)>) {
        self.change(gen, |l| l.hold = hold);
    }
    /// Change what the small window shows, and draw it again if that is something new.
    fn change(&self, gen: u64, f: impl FnOnce(&mut Live)) {
        let changed = {
            let mut l = lock(&self.live);
            l.as_mut().filter(|x| x.gen == gen).and_then(|x| {
                let was = x.clone();
                f(x);
                (*x != was).then(|| x.clone())
            })
        };
        if changed.is_some() {
            (self.on_change)(changed);
        }
    }

    /// End it here, and tell Crew. `why` as in Ended; "" = only to make room for a new start.
    pub fn end(&self, why: &'static str) {
        let was = {
            let mut l = lock(&self.live);
            if !why.is_empty() && (l.is_some() || why == "stopped") {
                *lock(&self.ended) = why; // together with the end itself; the person's Stop is the reason, also when Crew's answer came first
            }
            l.take()
        };
        self.gen.fetch_add(1, Ordering::SeqCst);
        if let Some((_, c)) = lock(&self.child).take() {
            let mut c = lock(&c);
            // it lets go of the mouse, closes a menu and ends by itself when its input closes; it has a moment for that
            drop(c.stdin.take());
            let end = Instant::now() + Duration::from_millis(600);
            while Instant::now() < end && matches!(c.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(10));
            }
            let _ = c.kill();
        }
        let crew = lock(&self.crew).take();
        if was.is_none() {
            return;
        }
        (self.on_change)(None);
        if let Some(c) = crew.filter(|_| why != "lost" && why != "ended") {
            std::thread::spawn(move || {
                for _ in 0..3 {
                    if c(json!({"op": "stop"}), 10).is_ok() {
                        break;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            });
        }
    }
    /// The person's yes or no in the small window.
    pub fn decide(&self, id: u64, ok: bool) {
        let Some(crew) = lock(&self.crew).clone() else { return };
        std::thread::spawn(move || {
            let _ = crew(json!({"op": "decide", "id": id, "ok": ok}), 10);
        });
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
/// What Crew's "I do not know that pass" means: with a reason, it ended the grant; without, it forgot it.
fn ended_as(v: &Value) -> &'static str {
    match v["why"].as_str() {
        Some("time is up") => "over",
        Some(_) => "ended",
        None => "lost",
    }
}

/// Crew, with the grant's pass in every request.
pub fn crew_at(origin: &str, pass: &str) -> Crew {
    let (url, pass) = (format!("{origin}/api/screen/app"), pass.to_string());
    Arc::new(move |mut body, secs| {
        body["pass"] = json!(pass);
        let r = ureq::post(&url).timeout(Duration::from_secs(secs)).set("content-type", "application/json").send_string(&body.to_string());
        let (code, r) = match r {
            Ok(r) => (r.status(), r),
            Err(ureq::Error::Status(c, r)) => (c, r),
            Err(_) => return Err("offline".into()),
        };
        Ok((code, r.into_string().ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null)))
    })
}

/// crew-hands beside the app's own program (Contents/MacOS, or the folder it is installed in).
pub fn program() -> Option<PathBuf> {
    let p = std::env::var_os("VALNIVO_HANDS").map(PathBuf::from).filter(|_| cfg!(debug_assertions)).or_else(|| Some(std::env::current_exe().ok()?.parent()?.join(if cfg!(windows) { "crew-hands.exe" } else { "crew-hands" })))?;
    p.is_file().then_some(p)
}

/// The apps of a start request: [{id, name}], cleaned.
pub fn apps_of(v: &Value) -> Vec<(String, String)> {
    let text = |x: &Value, n: usize| x.as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(n).collect::<String>();
    v.as_array().into_iter().flatten().take(12).map(|a| (text(&a["id"], 260), text(&a["name"], 60)))
        .filter(|(id, _)| !id.is_empty() && id.chars().all(|c| !c.is_control() && !"<>\"|?*".contains(c)) && !id.contains("..")).collect()
}

/// The small window: what to show, as the query of hands.html. Its buttons are links the app catches (crew-hands.invalid), nothing else.
pub fn badge_url(l: &Live) -> String {
    let enc = |s: &str| s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    let names = l.apps.iter().map(|a| if a.1.is_empty() { a.0.as_str() } else { a.1.as_str() }).collect::<Vec<_>>().join(", ");
    let (id, what) = l.hold.clone().unwrap_or_default();
    format!("hands.html?who={}&apps={}&until={}&hold={id}&what={}{}{}{}", enc(&l.agent), enc(&names), enc(&l.at), enc(&what), if l.all { "&all=1" } else { "" }, if l.quiet { "&quiet=1" } else { "" }, if l.real { "&real=1" } else { "" })
}
#[derive(Debug, PartialEq)]
pub enum Press {
    Stop,
    Decide(u64, bool),
}
pub fn press_of(url: &tauri::Url) -> Option<Press> {
    if url.host_str() != Some("crew-hands.invalid") {
        return None;
    }
    let p: Vec<&str> = url.path().trim_matches('/').split('/').collect();
    match p.as_slice() {
        ["stop"] => Some(Press::Stop),
        ["yes", id] => id.parse().ok().map(|i| Press::Decide(i, true)),
        ["no", id] => id.parse().ok().map(|i| Press::Decide(i, false)),
        _ => None,
    }
}

const BADGE: &str = "crew-hands";
pub fn badge(app: &tauri::AppHandle, live: Option<Live>) {
    use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
    let a = app.clone();
    let _ = app.run_on_main_thread(move || {
        for (label, w) in a.webview_windows() {
            if label.starts_with(BADGE) {
                let _ = w.close();
            }
        }
        let Some(l) = live else { return };
        let (w, h) = if let Some((_, what)) = &l.hold { (400.0, if what.chars().count() > 90 { 264.0 } else { 148.0 }) } else { (320.0, 64.0) };
        static N: AtomicU64 = AtomicU64::new(0);
        let (on_press, born) = (a.clone(), Instant::now());
        // a new label each time: the old window may still be closing
        let Ok(win) = WebviewWindowBuilder::new(&a, format!("{BADGE}-{}", N.fetch_add(1, Ordering::SeqCst)), WebviewUrl::App(badge_url(&l).into()))
            .title("Valnivo Crew works side by side").decorations(false).always_on_top(true).visible_on_all_workspaces(true).skip_taskbar(true)
            .resizable(false).focused(false).accept_first_mouse(true).shadow(true).inner_size(w, h)
            .on_navigation(move |url| {
                let Some(p) = press_of(url) else { return url.scheme() == "tauri" || url.host_str() == Some("tauri.localhost") };
                if let Some(hands) = on_press.try_state::<Arc<Hands>>() {
                    match p {
                        Press::Stop => hands.end("stopped"),
                        // the question just appeared where the person may have been clicking: that click is no answer
                        Press::Decide(..) if born.elapsed() < Duration::from_millis(700) => {}
                        Press::Decide(id, ok) => hands.decide(id, ok),
                    }
                }
                false
            })
            .build() else { return };
        if let Ok(Some(m)) = a.primary_monitor() {
            let (k, p, s) = (m.scale_factor(), m.position(), m.size());
            let _ = win.set_position(tauri::LogicalPosition::new(p.x as f64 / k + s.width as f64 / k - w - 16.0, p.y as f64 / k + 46.0));
        }
    });
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// One at a time: a helper started in the same moment by another test can hold this one's input open.
    static ONE: Mutex<()> = Mutex::new(());
    /// A stand-in for crew-hands: a shell script that answers like it.
    fn fake(dir: &str, slow: bool) -> PathBuf {
        let d = std::env::temp_dir().join(format!("crew-hands-{}-{dir}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("hands.sh");
        std::fs::write(&p, format!("#!/bin/bash\nwhile IFS= read -r l; do id=$(echo \"$l\" | sed 's/.*\"id\":\\([0-9]*\\).*/\\1/')\ncase \"$l\" in *'\"op\":\"act\"'*) {} echo \"{{\\\"id\\\":$id,\\\"ok\\\":true,\\\"note\\\":\\\"did it\\\"}}\";; *) echo \"{{\\\"id\\\":$id,\\\"accessibility\\\":true,\\\"pictures\\\":true,\\\"allowed\\\":1,\\\"apps\\\":[]}}\";; esac; done\n", if slow { "sleep 30;" } else { "" })).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }
    fn until(mut f: impl FnMut() -> bool) -> bool {
        (0..100).any(|_| f() || { std::thread::sleep(Duration::from_millis(50)); false })
    }
    fn notes() -> Vec<(String, String)> {
        vec![("com.apple.Notes".into(), "Notes".into())]
    }

    #[test]
    fn takes_work_answers_it_and_stops() {
        let _one = lock(&ONE);
        let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
        let shown = Arc::new(AtomicUsize::new(0));
        let (s2, n2) = (seen.clone(), shown.clone());
        let h = Hands::new(Some(fake("a", false)), move |_| { n2.fetch_add(1, Ordering::SeqCst); });
        let step = AtomicUsize::new(0);
        let crew: Crew = Arc::new(move |b, _| {
            s2.lock().unwrap().push(b.clone());
            if b["op"] != json!("next") { return Ok((200, json!({"ok": 1}))); }
            Ok((200, match step.fetch_add(1, Ordering::SeqCst) {
                0 => json!({"ok": 1, "agent": "ava", "left_ms": 60000, "job": null, "hold": null}),
                1 => json!({"ok": 1, "job": {"id": 7, "act": {"kind": "look"}}, "hold": null}),
                _ => { std::thread::sleep(Duration::from_millis(60)); json!({"ok": 1, "job": null, "hold": {"id": 9, "what": "the Send button"}}) }
            }))
        });
        h.start(crew, Setup { apps: notes(), at: "16:05".into(), ..Default::default() }).unwrap();
        assert!(until(|| h.now().is_some_and(|l| l.hold == Some((9, "the Send button".into())) && l.agent == "ava")));
        assert!(seen.lock().unwrap().iter().any(|b| b["op"] == json!("done") && b["id"] == json!(7) && b["r"]["note"] == json!("did it") && b["r"].get("id").is_none()));
        assert!(seen.lock().unwrap().iter().any(|b| b["op"] == json!("next") && b["hold"] == json!(9)), "it says which question it shows");
        h.decide(9, true);
        assert!(until(|| seen.lock().unwrap().iter().any(|b| b["op"] == json!("decide") && b["ok"] == json!(true))));
        h.end("stopped");
        assert!(h.now().is_none() && h.brief()["ended"] == json!("stopped"));
        assert!(until(|| seen.lock().unwrap().iter().any(|b| b["op"] == json!("stop"))));
        assert!(shown.load(Ordering::SeqCst) >= 3);
    }
    #[test]
    fn no_questions_only_when_the_page_and_crew_both_say_so_and_the_real_mouse_shows() {
        let _one = lock(&ONE);
        let d = std::env::temp_dir().join(format!("crew-hands-{}-g", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("hands.sh");
        std::fs::write(&p, "#!/bin/bash\nwhile IFS= read -r l; do id=$(echo \"$l\" | sed 's/.*\"id\":\\([0-9]*\\).*/\\1/')\ncase \"$l\" in *'\"op\":\"act\"'*) echo '{\"event\":\"real\",\"on\":true}';; esac; echo \"{\\\"id\\\":$id,\\\"accessibility\\\":true,\\\"pictures\\\":true,\\\"allowed\\\":1,\\\"ok\\\":true}\"; done\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        let crew = |q: bool, a: bool| -> Crew { let n = AtomicUsize::new(0); Arc::new(move |_, _| { std::thread::sleep(Duration::from_millis(20)); Ok((200, json!({"ok": 1, "agent": "ava", "left_ms": 60000, "quiet": q, "all": a, "job": if n.fetch_add(1, Ordering::SeqCst) == 1 { json!({"id": 1, "act": {"kind": "take"}}) } else { Value::Null }}))) }) };
        let set = Setup { apps: notes(), all: true, quiet: true, ..Default::default() };
        let h = Hands::new(Some(p), |_| {});
        h.start(crew(false, false), set.clone()).unwrap();
        assert!(h.now().is_some_and(|l| !l.quiet && !l.all));
        h.start(crew(true, true), set).unwrap();
        assert!(h.now().is_some_and(|l| l.quiet && l.all));
        assert!(until(|| h.now().is_some_and(|l| l.real)), "the small window says whose mouse it is");
        h.end("stopped");
    }
    #[test]
    fn stop_ends_a_step_under_way_and_sends_nothing_after() {
        let _one = lock(&ONE);
        let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
        let s2 = seen.clone();
        let h = Hands::new(Some(fake("b", true)), |_| {});
        let crew: Crew = Arc::new(move |b, _| { s2.lock().unwrap().push(b.clone()); Ok((200, json!({"ok": 1, "agent": "ava", "left_ms": 60000, "job": {"id": 1, "act": {"kind": "press"}}, "hold": null}))) });
        h.start(crew, Setup { apps: notes(), ..Default::default() }).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let t = Instant::now();
        h.end("stopped");
        assert!(until(|| lock(&h.child).is_none()) && t.elapsed() < Duration::from_secs(2));
        std::thread::sleep(Duration::from_millis(400));
        assert!(!seen.lock().unwrap().iter().any(|b| b["op"] == json!("done")));
        assert_eq!(h.brief()["ended"], json!("stopped"));
    }
    #[test]
    fn a_grant_crew_does_not_know_never_starts_and_one_taken_back_ends() {
        let _one = lock(&ONE);
        let h = Hands::new(Some(fake("c", false)), |_| {});
        assert_eq!(h.start(Arc::new(|_, _| Ok((404, json!({"ok": 0})))), Setup { apps: notes(), ..Default::default() }), Err("pass".into()));
        assert_eq!(h.start(Arc::new(|_, _| Err("x".into())), Setup { apps: notes(), ..Default::default() }), Err("offline".into()));
        assert_eq!(h.start(Arc::new(|_, _| Err("x".into())), Setup::default()), Err("apps".into()));
        assert!(h.now().is_none());
        let n = AtomicUsize::new(0);
        h.start(Arc::new(move |_, _| if n.fetch_add(1, Ordering::SeqCst) == 0 { Ok((200, json!({"ok": 1, "agent": "ava", "left_ms": 60000}))) } else { Ok((404, json!({"ok": 0}))) }), Setup { apps: notes(), ..Default::default() }).unwrap();
        assert!(until(|| h.now().is_none()));
        assert_eq!(h.brief()["ended"], json!("lost"));
        h.end("stopped");
        assert_eq!(h.brief()["ended"], json!("stopped"), "the person's Stop is the reason");
        assert_eq!(Hands::new(None, |_| {}).status(false)["why"], json!("no_worker"));
    }
    #[test]
    fn a_grant_ended_in_crew_lets_the_helper_finish_by_itself() {
        let _one = lock(&ONE);
        let p = fake("g", false);
        let mark = p.with_file_name("let-go");
        let _ = std::fs::remove_file(&mark);
        let body = std::fs::read_to_string(&p).unwrap();
        std::fs::write(&p, format!("{body}\nsleep 0.2; touch '{}'\n", mark.display())).unwrap(); // its input closed: it lets go of the mouse, then ends
        let h = Hands::new(Some(p), |_| {});
        let n = AtomicUsize::new(0);
        h.start(Arc::new(move |_, _| if n.fetch_add(1, Ordering::SeqCst) == 0 { Ok((200, json!({"ok": 1, "agent": "ava", "left_ms": 60000}))) } else { Ok((404, json!({"ok": 0, "why": "control taken back"}))) }), Setup { apps: notes(), ..Default::default() }).unwrap();
        assert!(until(|| h.now().is_none() && mark.exists()), "it was killed before it could let go");
    }
    #[test]
    fn a_stop_elsewhere_ends_a_step_under_way() {
        let _one = lock(&ONE);
        let h = Hands::new(Some(fake("d", true)), |_| {});
        let crew: Crew = Arc::new(|b, _| if b["op"] == json!("on") { Ok((404, json!({"ok": 0, "why": "control taken back"}))) } else { Ok((200, json!({"ok": 1, "agent": "ava", "left_ms": 60000, "job": {"id": 1, "act": {"kind": "press"}}, "hold": null}))) });
        let t = Instant::now();
        h.start(crew, Setup { apps: notes(), ..Default::default() }).unwrap();
        assert!(until(|| h.now().is_none()) && t.elapsed() < Duration::from_secs(4));
        assert_eq!(h.brief()["ended"], json!("ended"));
    }
    #[test]
    fn a_stop_during_the_start_counts() {
        let _one = lock(&ONE);
        let h = Hands::new(Some(fake("e", false)), |_| {});
        let h2 = h.clone();
        let crew: Crew = Arc::new(move |_, _| { h2.end("stopped"); Ok((200, json!({"ok": 1, "agent": "ava", "left_ms": 60000}))) });
        assert_eq!(h.start(crew, Setup { apps: notes(), ..Default::default() }), Err("stopped".into()));
        assert!(h.now().is_none());
    }
    #[test]
    fn the_small_window() {
        let _one = lock(&ONE);
        let l = Live { gen: 1, agent: "ava <b>".into(), at: "16:05".into(), apps: vec![("a".into(), "Notes".into()), ("b.c".into(), "".into())], hold: Some((4, "Send & go".into())), ..Default::default() };
        assert_eq!(badge_url(&l), "hands.html?who=ava%20%3Cb%3E&apps=Notes%2C%20b%2Ec&until=16%3A05&hold=4&what=Send%20%26%20go");
        assert!(badge_url(&Live { all: true, quiet: true, real: true, ..Default::default() }).ends_with("&all=1&quiet=1&real=1"));
        let p = |s: &str| press_of(&s.parse().unwrap());
        assert_eq!(p("https://crew-hands.invalid/stop"), Some(Press::Stop));
        assert_eq!(p("https://crew-hands.invalid/yes/4"), Some(Press::Decide(4, true)));
        assert_eq!(p("https://crew-hands.invalid/no/4"), Some(Press::Decide(4, false)));
        assert_eq!(p("https://crew.valnivo.eu/stop"), None);
        assert_eq!(p("https://crew-hands.invalid/yes/x"), None);
        assert_eq!(apps_of(&json!([{"id": "com.apple.Notes", "name": "Notes"}, {"id": "../x y"}, 3])), notes());
    }
}

/// Apart from the tests above, which need small shell scripts: this one runs on Windows too.
#[cfg(test)]
mod live {
    use super::*;
    /// The whole way with the real crew-hands and a running Crew: CREW_LIVE="<origin> <pass> <app id>[,<app id>]" VALNIVO_HANDS=<path> cargo test live -- --ignored
    /// It ends when Crew ends the grant.
    #[test]
    #[ignore]
    fn live() {
        let v = std::env::var("CREW_LIVE").unwrap();
        let p: Vec<&str> = v.split(' ').collect();
        let h = Hands::new(program(), |l| println!("window: {l:?}"));
        h.start(crew_at(p[0], p[1]), Setup { apps: p[2].split(',').map(|a| (a.into(), a.into())).collect(), strong: std::env::var_os("CREW_STRONG").is_some(), all: std::env::var_os("CREW_ALL").is_some(), quiet: std::env::var_os("CREW_QUIET").is_some(), at: "soon".into() }).unwrap();
        while h.now().is_some() {
            if std::env::var("CREW_STOP").is_ok_and(|f| std::path::Path::new(&f).exists()) {
                h.end("stopped"); // what Stop in the app's window does
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_secs(1)); // the app itself goes on running
        println!("ended: {}", h.brief()["ended"]);
    }
}
