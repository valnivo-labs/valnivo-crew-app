//! What a browser does by itself and an app's web view does not: open a link meant for a new tab, and show that a
//! download was saved. The page asks in the normal web way; nothing here is a command it can call.
use tauri::Url;

/// Where a link that wants a new tab goes.
#[derive(Debug, PartialEq, Eq)]
pub enum NewTab {
    /// a screen of Crew itself: shown in this window, where the person is signed in
    Here,
    /// everything else: the normal browser
    Browser,
    Nowhere,
}

pub fn new_tab(url: &Url) -> NewTab {
    match url.scheme() {
        "https" if url.host_str() == Some("crew.valnivo.eu") && url.path() == "/" => NewTab::Here,
        "https" | "http" | "mailto" => NewTab::Browser,
        _ => NewTab::Nowhere,
    }
}

/// Tells the page that a file was saved (`name`) or could not be (`ok` false), so it can say so.
pub fn told(name: &str, ok: bool) -> String {
    let detail = serde_json::json!({ "name": name, "ok": ok });
    format!("window.dispatchEvent(new CustomEvent(\"crew-download\", {{ detail: {detail} }}))")
}

#[cfg(target_os = "macos")]
pub mod mac {
    use super::told;
    use std::{collections::HashMap, path::{Path, PathBuf}, sync::Mutex};
    use tauri::{webview::DownloadEvent, Webview};

    /// macOS says which address is done, not which file: kept from the start of the download.
    static SAVING: Mutex<Option<HashMap<String, PathBuf>>> = Mutex::new(None);

    /// The file is saved in Downloads as before; a browser shows that, so the page is told and says it.
    pub fn download(view: Webview, event: DownloadEvent<'_>) -> bool {
        let Ok(mut map) = SAVING.lock() else { return false };
        let map = map.get_or_insert_with(HashMap::new);
        match event {
            DownloadEvent::Requested { url, destination } => {
                map.insert(url.to_string(), destination.clone());
            }
            DownloadEvent::Finished { url, success, .. } => {
                let file = map.remove(url.as_str());
                let name = file.as_deref().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let _ = view.eval(told(&name, success));
            }
            _ => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to(u: &str) -> NewTab { new_tab(&u.parse().unwrap()) }

    #[test]
    fn a_new_tab_goes_where_the_person_can_use_it() {
        assert_eq!(to("https://crew.valnivo.eu/#/console/meet/30"), NewTab::Here);
        assert_eq!(to("https://crew.valnivo.eu/api/media/3"), NewTab::Browser);
        assert_eq!(to("https://taskboard.valnivo.eu/#/task/1"), NewTab::Browser);
        assert_eq!(to("https://crew.valnivo.eu.example.com/"), NewTab::Browser);
        assert_eq!(to("http://crew.valnivo.eu/"), NewTab::Browser);
        assert_eq!(to("file:///etc/hosts"), NewTab::Nowhere);
        assert_eq!(to("javascript:alert(1)"), NewTab::Nowhere);
    }

    #[test]
    fn a_file_name_cannot_become_script() {
        let s = told("a\");alert(1)//\u{2028}.txt", true);
        assert!(s.contains(r#""name":"a\");alert(1)//"#) && s.contains(r#""ok":true"#));
    }
}
