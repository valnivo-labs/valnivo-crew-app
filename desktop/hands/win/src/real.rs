//! The real mouse and keyboard, for a moment, after the person's yes. It ends as soon as the person touches theirs.
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicIsize, AtomicU32, AtomicU64, Ordering::SeqCst};
use std::sync::Mutex;

use super::*;

const MARK: usize = 0x564C_4E56; // on every event of this program; one without it is the person's
const GONE: &str = "the person has their mouse and keyboard back: ask again with take_over if it is still needed";

static ON: AtomicBool = AtomicBool::new(false); // events may be sent now
static PERSON: AtomicBool = AtomicBool::new(false); // the person ended it
static WIN: AtomicIsize = AtomicIsize::new(0);
static UNTIL: AtomicU64 = AtomicU64::new(0);
static MOVING: AtomicBool = AtomicBool::new(false); // this program is moving the mouse at this moment
static ENDED: AtomicU64 = AtomicU64::new(0);
static SPOT: AtomicI64 = AtomicI64::new(0); // where this program put the mouse last
static ROUND: AtomicU32 = AtomicU32::new(0);
/// What was there before. Some = a take-over is running or still being tidied up.
static WAS: Mutex<Option<Was>> = Mutex::new(None);
/// One event at a time; true = the left button is held down by a drag.
static HELD: Mutex<bool> = Mutex::new(false);
struct Was {
    front: isize,
    mouse: POINT,
    told: bool,
}

fn pack(p: POINT) -> i64 {
    (p.x as i64) << 32 | p.y as u32 as i64
}
fn cursor() -> POINT {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
}
pub fn on(w: isize) -> bool {
    ON.load(SeqCst) && WIN.load(SeqCst) == w && ms() < UNTIL.load(SeqCst)
}
/// This program is the one pressing keys and buttons, or was just now.
pub fn busy() -> bool {
    ON.load(SeqCst) || WAS.lock().unwrap().is_some() || ms().saturating_sub(ENDED.load(SeqCst)) < 150
}
/// The mouse is not where this program left it, however it got there. Looked at twice: the first time a move of its own may just have ended.
fn strayed() -> bool {
    (0..2).all(|_| !MOVING.load(SeqCst) && pack(cursor()) != SPOT.load(SeqCst))
}
fn theirs() {
    if ON.swap(false, SeqCst) {
        PERSON.store(true, SeqCst);
    }
}
unsafe extern "system" fn mouse_event(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        let m = unsafe { &*(lp.0 as *const MSLLHOOKSTRUCT) };
        if m.dwExtraInfo != MARK {
            theirs();
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}
unsafe extern "system" fn key_event(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 && unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) }.dwExtraInfo != MARK {
        theirs();
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}
/// Every mouse and key event of this computer passes the two hooks while it is on. Their thread also ends it: time over, locked, or told to.
fn listen(round: u32) -> R<()> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || unsafe {
        let me = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).ok().map(|h| HINSTANCE(h.0));
        let (m, k) = (SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_event), me, 0), SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_event), me, 0));
        let ok = m.is_ok() && k.is_ok() && SetTimer(None, 0, 15, None) != 0;
        let _ = tx.send(ok);
        let (mut msg, mut n) = (MSG::default(), 0u32);
        while ok && ON.load(SeqCst) && ROUND.load(SeqCst) == round && GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            n += 1;
            if ms() >= UNTIL.load(SeqCst) || n % 8 == 0 && !desktop_free() {
                break;
            }
            // a mouse that moved without passing here (over a window of an administrator's app, or put there by a program) ends it too, also while keys are typed
            if strayed() {
                theirs();
            }
        }
        ON.store(false, SeqCst);
        for h in [m, k].into_iter().flatten() {
            let _ = UnhookWindowsHookEx(h);
        }
        finish();
    });
    if rx.recv().unwrap_or(false) { Ok(()) } else { no("Windows does not let this program see when the person moves the mouse, so it cannot take over") }
}
/// Let go of everything, tell the app, and put the person's window and mouse back, unless they took over themselves.
fn finish() {
    let person = PERSON.load(SeqCst);
    {
        let mut held = HELD.lock().unwrap();
        if std::mem::take(&mut *held) {
            raw(&[button(false, false)]);
        }
    }
    let mut was = WAS.lock().unwrap();
    let Some(t) = was.as_ref() else { return };
    if !person {
        unsafe {
            let _ = SetCursorPos(t.mouse.x, t.mouse.y);
        }
    }
    if t.told {
        say(&json!({"event": "real", "on": false}));
    }
    let back = HWND(t.front as *mut _);
    if person {
        LAST.store(ms(), SeqCst);
    } else if inside(front(), HWND(WIN.load(SeqCst) as *mut _)) && !back.is_invalid() {
        give_back(back);
    }
    ENDED.store(ms(), SeqCst);
    *was = None;
}
/// Ends it and waits until everything is let go.
pub fn end() {
    ON.store(false, SeqCst);
    for _ in 0..150 {
        if WAS.lock().unwrap().is_none() {
            return;
        }
        nap(10);
    }
}
/// Is this window the one that was given, or a menu or dialog of it?
pub fn inside(f: HWND, w: HWND) -> bool {
    !f.is_invalid() && (f == w || (pid_of(f) == pid_of(w) && (unsafe { GetAncestor(f, GA_ROOTOWNER) } == w || class_of(f) == "#32768" && thread_of(f) == thread_of(w))))
}

/// After the person's yes. Waits until their hands are still, remembers what is in front, and brings the window forward.
pub fn begin(w: HWND, seconds: u64) -> R<()> {
    end();
    let last = || {
        let mut l = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        unsafe {
            let _ = GetLastInputInfo(&mut l);
        }
        l.dwTime
    };
    let down = || (1..255).any(|k| unsafe { GetAsyncKeyState(k) } as u16 & 0x8000 != 0);
    let (mut seen, mut since, stop) = ((last(), pack(cursor())), Instant::now(), Instant::now() + Duration::from_secs(5));
    while since.elapsed() < Duration::from_millis(500) {
        nap(30);
        let now = (last(), pack(cursor()));
        if now != seen || down() {
            (seen, since) = (now, Instant::now());
        }
        if Instant::now() > stop {
            return no("the person is using the mouse or the keyboard right now: wait a moment, then ask again");
        }
    }
    let before = front();
    PERSON.store(false, SeqCst);
    WIN.store(w.0 as isize, SeqCst);
    SPOT.store(pack(cursor()), SeqCst);
    UNTIL.store(ms() + 6000, SeqCst);
    *WAS.lock().unwrap() = Some(Was { front: before.0 as isize, mouse: cursor(), told: false });
    ON.store(true, SeqCst);
    let round = ROUND.fetch_add(1, SeqCst) + 1;
    if let Err(e) = listen(round) {
        end();
        return Err(e);
    }
    for i in 0..12 {
        if !ON.load(SeqCst) {
            break;
        }
        unsafe {
            if i == 2 && desktop_free() {
                nudge();
            }
            let f = front();
            let (me, now) = (GetCurrentThreadId(), thread_of(f));
            let joined = now != 0 && now != me && !IsHungAppWindow(f).as_bool() && AttachThreadInput(me, now, true).as_bool();
            let _ = SetForegroundWindow(w);
            if joined {
                let _ = AttachThreadInput(me, now, false);
            }
            nap(40);
            if inside(front(), w) {
                break;
            }
            if i > 3 {
                SwitchToThisWindow(w, true);
                nap(60);
            }
        }
        if inside(front(), w) {
            break;
        }
    }
    if !ON.load(SeqCst) {
        end();
        return no(GONE);
    }
    if !inside(front(), w) {
        end();
        return no("Windows did not bring that window forward: nothing was done");
    }
    UNTIL.store(ms() + 600 + seconds * 1000, SeqCst);
    {
        let mut was = WAS.lock().unwrap();
        let Some(t) = was.as_mut().filter(|_| ON.load(SeqCst)) else { return no(GONE) };
        t.told = true;
        say(&json!({"event": "real", "on": true}));
    }
    nap(600); // the notice is in sight before anything moves
    if on(w.0 as isize) { Ok(()) } else { no(GONE) }
}

/// A key that means nothing: after it Windows lets this program choose the front.
pub fn nudge() {
    raw(&[key(0xE8, 0, KEYBD_EVENT_FLAGS(0)), key(0xE8, 0, KEYEVENTF_KEYUP)]);
}
fn raw(l: &[INPUT]) -> bool {
    unsafe { SendInput(l, size_of::<INPUT>() as i32) as usize == l.len() }
}
fn key(vk: u16, scan: u16, f: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: f, time: 0, dwExtraInfo: MARK } } }
}
fn mouse(x: i32, y: i32, data: i32, f: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: x, dy: y, mouseData: data as u32, dwFlags: f, time: 0, dwExtraInfo: MARK } } }
}
fn button(right: bool, down: bool) -> INPUT {
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    mouse(0, 0, 0, match (right != swapped, down) { (false, true) => MOUSEEVENTF_LEFTDOWN, (false, false) => MOUSEEVENTF_LEFTUP, (true, true) => MOUSEEVENTF_RIGHTDOWN, (true, false) => MOUSEEVENTF_RIGHTUP })
}
/// Right before every event: it is still on, that window is in front, and at the spot of the mouse nothing else lies over it.
fn send(w: HWND, at: Option<POINT>, l: &[INPUT], holds: Option<bool>) -> R<()> {
    let mut held = HELD.lock().unwrap();
    if !on(w.0 as isize) {
        return no(GONE);
    }
    if strayed() {
        theirs();
        return no(GONE);
    }
    if !desktop_free() || !inside(front(), w) {
        ON.store(false, SeqCst);
        return no("another window came to the front: the mouse and keyboard were given back");
    }
    if at.is_some_and(|p| !unsafe { inside(GetAncestor(WindowFromPoint(p), GA_ROOT), w) }) {
        return no("another window is over that spot");
    }
    if !raw(l) {
        ON.store(false, SeqCst);
        return no("Windows did not take that: the mouse and keyboard were given back");
    }
    if let Some(h) = holds {
        *held = h;
    }
    Ok(())
}
fn go_to(w: HWND, p: POINT) -> R<()> {
    let at = |v: i32, from, len| unsafe { let (from, len) = (GetSystemMetrics(from), GetSystemMetrics(len).max(2)); (((v - from) as i64 * 65535 + (len as i64 - 1) / 2) / (len as i64 - 1)) as i32 };
    if strayed() {
        theirs();
        return no(GONE);
    }
    struct Moving;
    impl Drop for Moving {
        fn drop(&mut self) {
            MOVING.store(false, SeqCst);
        }
    }
    MOVING.store(true, SeqCst);
    let _moving = Moving; // until the new place is written down
    send(w, Some(p), &[mouse(at(p.x, SM_XVIRTUALSCREEN, SM_CXVIRTUALSCREEN), at(p.y, SM_YVIRTUALSCREEN, SM_CYVIRTUALSCREEN), 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK)], None)?;
    nap(12);
    let c = cursor();
    if (c.x - p.x).abs() > 3 || (c.y - p.y).abs() > 3 {
        theirs(); // it is somewhere else by now: their hand, or a program that holds it
        return no(GONE);
    }
    SPOT.store(pack(c), SeqCst);
    Ok(())
}
/// When and where the last click was: two steps never become a double click by themselves.
static CLICKED: Mutex<(u64, i64)> = Mutex::new((0, 0));
/// `last` looks once more at what is under the mouse, right before the button goes down. Down and up go out together: nothing stays pressed.
pub fn click(w: HWND, p: POINT, right: bool, twice: bool, last: impl FnOnce() -> R<()>) -> R<()> {
    go_to(w, p)?;
    nap(50);
    let before = *CLICKED.lock().unwrap();
    let (x, y) = ((before.1 >> 32) as i32, before.1 as i32);
    if (x - p.x).abs() < 12 && (y - p.y).abs() < 12 {
        nap((before.0 + unsafe { GetDoubleClickTime() } as u64 + 60).saturating_sub(ms()).min(1500));
    }
    last()?;
    *CLICKED.lock().unwrap() = (ms(), pack(p));
    let one = [button(right, true), button(right, false)];
    send(w, Some(p), &if twice { [one, one].concat() } else { one.to_vec() }, None)
}
pub fn drag(w: HWND, from: POINT, to: POINT, last: impl FnOnce() -> R<()>) -> R<()> {
    go_to(w, from)?;
    nap(60);
    last()?;
    send(w, Some(from), &[button(false, true)], Some(true))?;
    let r = (|| {
        nap(80);
        for i in 1..=24 {
            go_to(w, POINT { x: from.x + (to.x - from.x) * i / 24, y: from.y + (to.y - from.y) * i / 24 })?;
        }
        nap(120);
        send(w, Some(to), &[button(false, false)], Some(false))
    })();
    if r.is_err() {
        // an app takes Escape as "put it back"; then the button is let go where it is
        let mut held = HELD.lock().unwrap();
        if std::mem::take(&mut *held) {
            if on(w.0 as isize) && inside(front(), w) {
                raw(&[key(VK_ESCAPE.0, 0, KEYBD_EVENT_FLAGS(0)), key(VK_ESCAPE.0, 0, KEYEVENTF_KEYUP)]);
            }
            raw(&[button(false, false)]);
        }
    }
    r
}
pub fn wheel(w: HWND, p: POINT, dy: i32) -> R<()> {
    go_to(w, p)?;
    for _ in 0..dy.abs().min(50) {
        send(w, Some(p), &[mouse(0, 0, -120 * dy.signum(), MOUSEEVENTF_WHEEL)], None)?;
        nap(12);
    }
    Ok(())
}
/// `look` is asked before the first letter and then every few: is the cursor still where it was?
pub fn write(w: HWND, text: &str, look: impl Fn() -> R<()>) -> R<()> {
    for (i, c) in text.chars().enumerate() {
        if i % 8 == 0 {
            look()?;
        }
        if c == '\n' {
            press(w, &[VK_SHIFT], VK_RETURN)?; // a new line, not "send"
        } else {
            let mut b = [0u16; 2];
            send(w, None, &c.encode_utf16(&mut b).iter().flat_map(|u| [key(0, *u, KEYEVENTF_UNICODE), key(0, *u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)]).collect::<Vec<_>>(), None)?;
        }
        nap(6);
    }
    Ok(())
}
/// A key with its modifiers, all of it in one go.
pub fn press(w: HWND, mods: &[VIRTUAL_KEY], vk: VIRTUAL_KEY) -> R<()> {
    let far = [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_HOME, VK_END, VK_PRIOR, VK_NEXT, VK_DELETE, VK_INSERT].contains(&vk);
    let one = |k: VIRTUAL_KEY, up: bool| key(k.0, unsafe { MapVirtualKeyW(k.0 as u32, MAPVK_VK_TO_VSC) } as u16, (if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }) | if k == vk && far { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) });
    let l: Vec<INPUT> = mods.iter().map(|m| one(*m, false)).chain([one(vk, false), one(vk, true)]).chain(mods.iter().rev().map(|m| one(*m, true))).collect();
    send(w, None, &l, None)
}
