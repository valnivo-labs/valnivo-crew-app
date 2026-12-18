//! What crew-hands may never touch on Windows, and what is asked first. Plain text in, plain answers out: tested on any system.
//! The Mac has the same rules in desktop/hands/main.swift.

pub const FIELD_SECRET: &str = r"(?i)pass ?(word|code|phrase)|passwort|kennwort|mot de passe|contrase|\bpin\b|\bcvv|\bcvc|one.time code|seed phrase|secret|api key|token";

/// The name of an app's program without folder and .exe, lower case; for a Store app its whole id.
pub fn base(id: &str) -> String {
    let l = id.to_lowercase();
    if l.contains('!') && !l.contains('\\') {
        return l;
    }
    let f = l.rsplit(['\\', '/']).next().unwrap_or("").to_string();
    f.strip_suffix(".exe").map(str::to_string).unwrap_or(f)
}
/// Whatever the person picked: Valnivo itself, password managers, system and security settings, programs that run macros.
pub fn never(id: &str) -> bool {
    let b = base(id);
    b.is_empty()
        || ["valnivo", "crew-hands", "1password", "keepass", "bitwarden", "lastpass", "dashlane", "nordpass", "enpass", "keeperpassword", "protonpass", "proton pass", "roboform", "strongbox",
            "immersivecontrolpanel", "sechealthui", "securityhealth", "credentialuibroker", "autohotkey", "powerautomate", "power automate", "pad.console"].iter().any(|x| b.contains(x))
        || ["systemsettings", "control", "taskmgr", "regedit", "mmc", "secpol", "gpedit", "lusrmgr", "consent", "msconfig", "eventvwr", "dllhost", "rundll32", "lockapp", "logonui", "searchhost", "searchapp",
            "shellexperiencehost", "startmenuexperiencehost", "textinputhost", "applicationframehost", "certmgr", "services", "useraccountcontrolsettings", "wscript", "cscript", "mshta", "msiexec", "odbcad32", "recoverydrive", "dfrgui", "cleanmgr", "perfmon", "resmon"].contains(&b.as_str())
}
/// Terminals: every Return runs something.
pub fn terminal(id: &str) -> bool {
    let b = base(id);
    b.contains("windowsterminal") || b.contains("canonicalgroup") || b.starts_with("ubuntu") || b.contains("debian") || b.contains("kalilinux") || b.contains("powershell")
        || ["cmd", "pwsh", "wt", "conhost", "openconsole", "mintty", "bash", "git-bash", "git-cmd", "wsl", "alacritty", "wezterm-gui", "warp", "hyper", "tabby", "putty", "kitty"].contains(&b.as_str())
}
/// Can run any command: needs the person's own extra yes.
pub fn strong(id: &str) -> bool {
    let b = base(id);
    terminal(id)
        || ["code", "code - insiders", "vscodium", "cursor", "windsurf", "antigravity", "kiro", "trae", "zed", "devenv", "studio64", "claude", "codex", "chatgpt", "docker desktop", "virtualbox", "virtualboxvm", "vmware", "vmconnect", "mstsc", "msrdc", "pgadmin4", "python", "pythonw", "node"].contains(&b.as_str())
        || ["idea", "webstorm", "pycharm", "rider", "clion", "goland", "phpstorm", "rustrover", "datagrip", "rubymine"].iter().any(|x| b.starts_with(x))
        || b.contains("claude_") || b.contains("openai.")
}
pub fn browser(id: &str) -> bool {
    ["chrome", "msedge", "brave", "firefox", "opera", "vivaldi", "arc", "chromium", "zen", "librewolf", "duckduckgo"].contains(&base(id).as_str())
}
pub fn chat(id: &str) -> bool {
    let b = base(id);
    ["slack", "discord", "teams", "whatsapp", "telegram", "signal", "zoom", "messenger", "skype"].iter().any(|x| b.contains(x))
}
/// The same app? A program that updates itself sits in a folder app-1.2.3 that changes.
pub fn same_app(a: &str, b: &str) -> bool {
    let n = |s: &str| s.to_lowercase().split('\\').filter(|p| !p.starts_with("app-")).collect::<Vec<_>>().join("\\");
    n(a) == n(b)
}
/// A page the agent may not see or use: Crew and the other Valnivo sites, a browser's own settings and passwords, password sites, files.
pub fn bad_page(url: &str) -> bool {
    let u = url.trim().to_lowercase();
    if u.starts_with("about:") {
        return !["about:blank", "about:newtab", "about:home", "about:srcdoc"].contains(&u.as_str());
    }
    let Some((scheme, rest)) = u.split_once(':') else { return true };
    let host = rest.trim_start_matches('/').split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or("").split(':').next().unwrap_or("").trim_matches('.');
    if ["chrome", "edge", "brave", "arc", "opera", "vivaldi"].contains(&scheme) {
        return !["newtab", "new-tab-page", "new-tab-page-third-party"].contains(&host);
    }
    if scheme == "data" || scheme == "blob" {
        return false;
    }
    if scheme != "http" && scheme != "https" {
        return true;
    }
    let on = |d: &str| host == d || host.ends_with(&format!(".{d}"));
    ["valnivo.eu", "passwords.google.com", "pass.proton.me"].iter().any(|d| on(d))
        || ["1password.com", "1password.eu", "bitwarden.com", "bitwarden.eu", "lastpass.com", "dashlane.com", "keepersecurity.com", "keepersecurity.eu", "nordpass.com"].iter().any(|d| host.ends_with(d))
}
/// An address that runs a script or leads out of the browser. host:8080 is no scheme.
pub fn bad_address(text: &str) -> bool {
    let t = text.trim().to_lowercase();
    let Some((s, rest)) = t.split_once(':') else { return false };
    let scheme = s.starts_with(|c: char| c.is_ascii_lowercase()) && s.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
    let port = { let d = rest.split('/').next().unwrap_or(""); !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()) };
    scheme && s != "http" && s != "https" && !port
}
pub fn clip(s: &str, n: usize) -> String {
    let t = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() > n { t.chars().take(n).collect::<String>() + "…" } else { t }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn apps() {
        assert!(never(r"C:\Program Files\1Password\app\8\1Password.exe") && never("windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel") && never(r"C:\Windows\regedit.exe") && never(r"C:\x\Valnivo Crew.exe") && never(""));
        assert!(!never(r"C:\Windows\System32\notepad.exe") && !never("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App") && !never(r"C:\Windows\explorer.exe"));
        assert!(strong("Microsoft.PowerShell_8wekyb3d8bbwe!App") && terminal("TheDebianProject.DebianGNULinux_76v4gfsz19hv4!debian"));
        assert!(strong(r"C:\Windows\System32\cmd.exe") && strong("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App") && strong(r"C:\Users\a\AppData\Local\Programs\Microsoft VS Code\Code.exe") && !strong(r"C:\Windows\explorer.exe"));
        assert!(same_app(r"C:\Users\a\AppData\Local\slack\app-4.1.0\slack.exe", r"c:\users\a\appdata\local\slack\slack.exe") && !same_app(r"C:\a\x.exe", r"C:\b\x.exe"));
    }
    #[test]
    fn pages_and_addresses() {
        for u in ["https://crew.valnivo.eu/x", "chrome://settings", "edge://wallet/passwords", "about:logins", "https://my.1password.com", "file:///C:/x", "", "https://a@crew.valnivo.eu:443/", "devtools://x"] { assert!(bad_page(u), "{u}"); }
        for u in ["https://example.org/a", "about:blank", "edge://newtab/", "http://localhost:8791/mail.html"] { assert!(!bad_page(u), "{u}"); }
        for a in ["javascript:alert(1)", "  JavaScript:x", "ms-settings:privacy", "mailto:a@b", "file:///c:/", "view-source:https://x"] { assert!(bad_address(a), "{a}"); }
        for a in ["https://a.b", "localhost:8080/x", "weather paris", "example.org"] { assert!(!bad_address(a), "{a}"); }
    }
}
