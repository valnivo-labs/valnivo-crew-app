//! Kabil 4 Dec: Sign in with Google from the app. Google refuses its sign-in inside an app's web view, so the app opens Valnivo Crew's
//! sign-in in the person's normal browser. When they are signed in there, the browser opens valnivo-crew://signin?code=..&s=.. and the app
//! trades that one-time code for its own session (https://crew.valnivo.eu/auth/desktop/redeem). The state `s` is random, made here and kept
//! only in memory for ten minutes: a link the app did not start (someone else's code) is ignored, so nobody can sign the app into their account.

use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{Manager, Url};
use tauri_plugin_opener::OpenerExt;

const SITE: &str = "https://crew.valnivo.eu";
const TTL: Duration = Duration::from_secs(600);

static PENDING: Mutex<Option<(String, Instant)>> = Mutex::new(None);

fn new_state() -> Result<String, String> {
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b).map_err(|e| e.to_string())?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// The page asks to sign in with Google: only Valnivo Crew's own page may, and only this one address opens in the browser.
#[tauri::command]
pub fn google_signin(app: tauri::AppHandle, window: tauri::WebviewWindow) -> Result<(), String> {
    let url = window.url().map_err(|e| e.to_string())?;
    if url.scheme() != "https" || url.host_str() != Some("crew.valnivo.eu") { return Err("not the app's page".into()); }
    let s = new_state()?;
    *PENDING.lock().map_err(|e| e.to_string())? = Some((s.clone(), Instant::now()));
    app.opener().open_url(format!("{SITE}/auth/desktop/start?s={s}"), None::<&str>).map_err(|e| e.to_string())
}

/// The address the app's window opens for a link from the browser, if it is one the app started (else none).
pub fn redeem_url(link: &Url, pending: Option<&(String, Instant)>, now: Instant) -> Option<String> {
    if link.scheme() != "valnivo-crew" || link.host_str() != Some("signin") { return None; }
    let (mut code, mut s) = (None, None);
    for (k, v) in link.query_pairs() {
        match k.as_ref() { "code" => code = Some(v.into_owned()), "s" => s = Some(v.into_owned()), _ => {} }
    }
    let (code, s) = (code?, s?);
    let ok = |x: &str| (32..=64).contains(&x.len()) && x.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !ok(&code) || !ok(&s) { return None; }
    let (want, at) = pending?;
    if *want != s || now.duration_since(*at) > TTL { return None; }
    Some(format!("{SITE}/auth/desktop/redeem?code={code}&s={s}"))
}

/// A valnivo-crew:// link arrived (the app was open, or this launch came from it): sign the window in, once.
pub fn on_links(app: &tauri::AppHandle, links: Vec<Url>) {
    let Ok(mut p) = PENDING.lock() else { return };
    for link in links {
        if let Some(target) = redeem_url(&link, p.as_ref(), Instant::now()) {
            *p = None;
            if let (Some(w), Ok(u)) = (app.get_webview_window("main"), target.parse::<Url>()) {
                let _ = w.navigate(u);
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_link_the_app_started() {
        let s = "a".repeat(64);
        let now = Instant::now();
        let pending = (s.clone(), now);
        let code = "C".repeat(43);
        let link: Url = format!("valnivo-crew://signin?code={code}&s={s}").parse().unwrap();
        assert_eq!(redeem_url(&link, Some(&pending), now).as_deref(), Some(format!("https://crew.valnivo.eu/auth/desktop/redeem?code={code}&s={s}").as_str()));
        assert_eq!(redeem_url(&link, None, now), None, "nothing started");
        assert_eq!(redeem_url(&link, Some(&("b".repeat(64), now)), now), None, "someone else's state");
        assert_eq!(redeem_url(&link, Some(&pending), now + TTL + Duration::from_secs(1)), None, "too old");
        let bad: Url = format!("valnivo-crew://signin?code=x%26y&s={s}").parse().unwrap();
        assert_eq!(redeem_url(&bad, Some(&pending), now), None, "odd characters");
        let other: Url = format!("valnivo-crew://other?code={code}&s={s}").parse().unwrap();
        assert_eq!(redeem_url(&other, Some(&pending), now), None);
    }
}
