// Card 1071 (Kabil 1 Dec): Network access built into the app. Settings > Network access shows "Use this computer" only inside the app;
// switching it on asks Crew for a pairing code (the signed-in page, POST /api/console/vnb/pair) and hands it here; the app registers
// itself (desktop/vnb-connector, the same vnb.v1 connector as the Node file), keeps the device secret in its OWN data folder (never in
// the page, never in a log) and keeps the tunnel up, also after a restart, until the person switches it off or removes the computer.
// The page only gets the state (paired, name, on, what is allowed, connection status): no secret, no file path.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};
use vnb_connector::{register, Connector, Cred, Opts, Status};

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    cred: Option<Cred>,
    #[serde(default)]
    opts: Opts,
    #[serde(default)]
    on: bool,
}

pub struct Vnb {
    saved: Mutex<Saved>,
    conn: Mutex<Option<Connector>>,
    file: Option<PathBuf>,
}

/// the app's own data folder only (review 972: never a shared temp folder); None = Network access cannot be kept on this computer
fn file_of(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join("network-access.json"))
}

/// the file is created private (0600 on macOS/Linux; the user's own profile folder on Windows) before the secret is written into it
fn write(file: &Option<PathBuf>, s: &Saved) -> bool {
    use std::io::Write;
    let Some(file) = file else { return false };
    if let Some(d) = file.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = file.with_extension("json.tmp");
    let _ = std::fs::remove_file(&tmp);
    let Ok(body) = serde_json::to_vec_pretty(s) else { return false };
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let ok = o.open(&tmp).and_then(|mut f| { f.write_all(&body)?; f.sync_all() }).is_ok() && std::fs::rename(&tmp, file).is_ok();
    if !ok { let _ = std::fs::remove_file(&tmp); }
    ok
}

/// at app start: load the pairing and reconnect when it was on
pub fn init(app: &AppHandle) {
    let file = file_of(app);
    let saved: Saved = file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let on = saved.on && saved.cred.is_some();
    app.manage(Vnb { saved: Mutex::new(saved), conn: Mutex::new(None), file });
    if on {
        start(app);
    }
}

fn start(app: &AppHandle) {
    let st = app.state::<Vnb>();
    let (cred, opts) = match st.saved.lock() {
        Ok(s) => match &s.cred { Some(c) => (c.clone(), s.opts.clone()), None => return },
        Err(_) => return,
    };
    stop(app);
    let h = app.clone();
    // a rotated device secret is saved at once (the old one stops working after its grace)
    let on_rotate: Arc<dyn Fn(&Cred) + Send + Sync> = Arc::new(move |c: &Cred| {
        let st = h.state::<Vnb>();
        if let Ok(mut s) = st.saved.lock() {
            s.cred = Some(c.clone());
            write(&st.file, &s);
        };                                                // a statement: the lock guard ends before `st`
    });
    let _guard = tauri::async_runtime::handle().inner().enter();
    let c = Connector::start(cred, opts, on_rotate);
    if let Ok(mut g) = st.conn.lock() {
        *g = Some(c);
    };
}

fn stop(app: &AppHandle) {
    if let Some(c) = app.state::<Vnb>().conn.lock().ok().and_then(|mut g| g.take()) {
        c.stop();
    }
}

fn view(app: &AppHandle) -> serde_json::Value {
    let st = app.state::<Vnb>();
    let status = st.conn.lock().ok().and_then(|g| g.as_ref().map(|c| c.status())).unwrap_or(Status::Off);
    let s = st.saved.lock();
    match s {
        Ok(s) => serde_json::json!({
            "supported": true, "paired": s.cred.is_some(), "on": s.on,
            "name": s.cred.as_ref().map(|c| c.name.clone()), "device": s.cred.as_ref().map(|c| c.device.clone()),
            "lan": s.opts.lan, "localhost": s.opts.localhost, "status": status, "version": vnb_connector::VERSION,
        }),
        Err(_) => serde_json::json!({ "supported": true, "paired": false, "on": false, "status": Status::Off }),
    }
}

/// Crew's own address, from the WINDOW (never from the page): only https on a valnivo.eu host
fn server_of(window: &tauri::WebviewWindow) -> Result<String, String> {
    let url = window.url().map_err(|e| e.to_string())?;
    match (url.scheme(), url.host_str()) {
        ("https", Some("crew.valnivo.eu")) => Ok("https://crew.valnivo.eu".into()),     // review 972: the one site the commands are given to
        _ => Err("not the app's page".into()),
    }
}

fn computer_name() -> String {
    let n = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_default();
    let n: String = n.chars().filter(|c| !c.is_control()).take(60).collect();
    if n.trim().is_empty() { "This computer".into() } else { n }
}

#[tauri::command]
pub fn vnb_state(window: tauri::WebviewWindow) -> Result<serde_json::Value, String> {
    server_of(&window)?;
    Ok(view(window.app_handle()))
}

/// pair this computer with a code the signed-in page just asked for, then switch it on
#[tauri::command]
pub async fn vnb_pair(window: tauri::WebviewWindow, code: String, lan: bool, localhost: Vec<u16>) -> Result<serde_json::Value, String> {
    let server = server_of(&window)?;
    if code.len() > 40 || !code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("bad code".into());
    }
    let name = computer_name();
    let cred = tauri::async_runtime::spawn_blocking(move || register(&server, &code, &name)).await.map_err(|e| e.to_string())??;
    let app = window.app_handle().clone();
    {
        let st = app.state::<Vnb>();
        let mut s = st.saved.lock().map_err(|_| "busy")?;
        *s = Saved { cred: Some(cred), opts: Opts { lan, localhost }.clean(), on: true };
        if !write(&st.file, &s) {
            *s = Saved::default();
            return Err("this computer's pairing could not be saved in the app's folder".into());
        }
    }
    start(&app);
    Ok(view(&app))
}

/// switch on or off, or change what is allowed (reconnects with the new settings)
#[tauri::command]
pub fn vnb_set(window: tauri::WebviewWindow, on: bool, lan: bool, localhost: Vec<u16>) -> Result<serde_json::Value, String> {
    server_of(&window)?;
    let app = window.app_handle().clone();
    {
        let st = app.state::<Vnb>();
        let mut s = st.saved.lock().map_err(|_| "busy")?;
        s.on = on && s.cred.is_some();
        s.opts = Opts { lan, localhost }.clean();
        write(&st.file, &s);
    }
    if on { start(&app) } else { stop(&app) }
    Ok(view(&app))
}

/// forget this computer here (the page removes the device in Crew first)
#[tauri::command]
pub fn vnb_forget(window: tauri::WebviewWindow) -> Result<serde_json::Value, String> {
    server_of(&window)?;
    let app = window.app_handle().clone();
    stop(&app);
    let st = app.state::<Vnb>();
    if let Ok(mut s) = st.saved.lock() {
        *s = Saved::default();
    }
    if let Some(f) = &st.file { let _ = std::fs::remove_file(f); }
    Ok(view(&app))
}
