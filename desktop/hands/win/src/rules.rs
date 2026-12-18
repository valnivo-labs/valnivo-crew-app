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
        || b.contains("systemsettings") && !settings(id) // its helpers that change things as administrator
        || ["valnivo", "crew-hands", "1password", "keepass", "bitwarden", "lastpass", "dashlane", "nordpass", "enpass", "keeperpassword", "protonpass", "proton pass", "roboform", "strongbox",
            "sechealthui", "securityhealth", "credentialuibroker", "credentialmanager", "authenticator", "winauth", "authy", "passbolt", "systemproperties", "smartscreen", "creddialoghost", "credentialenrollment", "credentialprovider", "credwiz", "aad.brokerplugin", "accountscontrol", "bioenrollment", "webauthn", "useraccountbroker", "autohotkey", "powerautomate", "power automate", "pad.console"].iter().any(|x| b.contains(x))
        || ["control", "taskmgr", "regedit", "mmc", "secpol", "gpedit", "lusrmgr", "consent", "msconfig", "eventvwr", "dllhost", "rundll32", "lockapp", "logonui", "searchhost", "searchapp",
            "shellexperiencehost", "startmenuexperiencehost", "textinputhost", "applicationframehost", "certmgr", "services", "useraccountcontrolsettings", "wscript", "cscript", "mshta", "msiexec", "odbcad32", "recoverydrive", "dfrgui", "cleanmgr", "perfmon", "resmon",
            "netplwiz", "optionalfeatures", "rstrui", "dcomcnfg", "fodhelper", "computerdefaults", "bitlockerwizard", "fvenotify", "tpminit", "hdwwiz", "sdclt", "runas", "osk", "processhacker", "systeminformer", "procexp", "procexp64", "autoruns", "autoruns64", "autorunsc", "wmiprvse", "msdt", "lsass", "winlogon", "dwm", "useroobebroker"].contains(&b.as_str())
}
/// Terminals: every Return runs something.
pub fn terminal(id: &str) -> bool {
    let b = base(id);
    b.contains("windowsterminal") || b.contains("canonicalgroup") || b.starts_with("ubuntu") || b.contains("debian") || b.contains("kalilinux") || b.contains("powershell") || b.starts_with("conemu") || b.starts_with("cmder")
        || ["cmd", "pwsh", "wt", "conhost", "openconsole", "mintty", "bash", "git-bash", "git-cmd", "wsl", "alacritty", "wezterm-gui", "warp", "hyper", "tabby", "putty", "kitty"].contains(&b.as_str())
}
/// The Settings app of Windows.
pub fn settings(id: &str) -> bool {
    let b = base(id);
    b == "systemsettings" || b.starts_with("windows.immersivecontrolpanel_") && b.ends_with("!microsoft.windows.immersivecontrolpanel")
}
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Place {
    Page(&'static str),
    /// a part of the settings with several pages in it
    Group(&'static str),
    Closed,
    Unknown,
}
/// Which page of the Settings app an item belongs to, by the id the app gives it: the same in every language. What is not listed here is closed.
pub fn settings_place(id: &str) -> Place {
    let l = id.to_lowercase();
    let (way, rest) = if let Some(x) = l.strip_prefix("settingspage").or_else(|| l.strip_prefix("settingsgroup")) { (true, x.strip_prefix("group").unwrap_or(x)) } else if let Some(x) = l.strip_prefix("systemsettings_") { (false, x) } else { return Place::Unknown };
    let x: String = rest.chars().filter(|c| c.is_alphanumeric()).collect();
    let x = x.strip_prefix("pcsystem").unwrap_or(&x);
    // wherever it stands in the id
    if ["account", "signin", "logon", "privacy", "security", "defender", "permission", "password", "passkey", "family", "workplace", "workaccess", "otherusers", "otherpeople", "developer", "remote", "recovery", "reset", "update", "insider", "startupapp", "startuptask", "optional", "backup", "findmydevice", "clipboard", "activation", "bitlocker", "encryption", "administrator", "hello", "backgroundapp", "powershell"].iter().any(|w| x.contains(w)) || x.starts_with("startup") {
        return Place::Closed;
    }
    if way {
        for (n, name) in [("system", "system"), ("devices", "devices"), ("bluetoothanddevices", "devices"), ("bluetoothdevices", "devices"), ("network", "network"), ("networkinternet", "network"), ("networkandinternet", "network"), ("apps", "apps"), ("time", "time and language"), ("timelanguage", "time and language"), ("timeandlanguage", "time and language")] {
            if x == n {
                return Place::Group(name);
            }
        }
    }
    // whole names only: "powershell" is not "power"
    const PAGES: &[(&str, &[&str])] = &[
        ("display", &["display", "displayadvanced", "advanceddisplay", "displaygraphics", "nightlight", "displaynightlight", "bluelight"]),
        ("sound", &["sound", "sounds", "audio", "volume", "volumemixer", "appvolume", "soundproperties"]),
        ("notifications", &["notifications", "notification", "notificationsandactions"]),
        ("focus", &["focus", "focusassist", "quiethours", "quietmoments", "focussessions"]),
        ("power", &["power", "powersleep", "powerandsleep", "powerandbattery", "powerbattery", "battery", "batterysaver", "energysaver", "energyrecommendations"]),
        ("storage", &["storage", "storagesense", "storagepolicies", "storagerecommendations"]),
        ("multitasking", &["multitasking"]),
        ("bluetooth", &["bluetooth", "devicesbluetooth", "devicebluetooth"]),
        ("printers", &["printers", "printer", "printersandscanners", "devicesprinters"]),
        ("mouse", &["mouse", "devicesmouse", "inputmouse", "mousetouchpad"]),
        ("touchpad", &["touchpad", "devicestouchpad", "inputtouchpad"]),
        ("typing", &["typing", "devicestyping", "inputtyping", "keyboard", "devicekeyboard", "devicestypinghwkbtextsuggestions"]),
        ("network status", &["networkstatus"]), ("wifi", &["wifi", "networkwifi", "wifisettings"]), ("ethernet", &["ethernet", "networkethernet"]), ("vpn", &["vpn", "networkvpn"]),
        ("personalization", &["personalization", "personalize", "personalizationbackground", "personalizebackground", "background", "personalizationcolors", "personalizecolor", "personalizecolors", "colors", "personalizationthemes", "personalizethemes", "themes", "personalizationlockscreen", "personalizelockscreen", "lockscreen", "personalizationtextinput", "personalizationdynamiclighting", "dynamiclighting"]),
        ("taskbar", &["taskbar", "desktoptaskbar", "personalizationtaskbar"]), ("start", &["start", "startmenu", "personalizationstart", "personalizestart"]), ("fonts", &["fonts", "personalizationfonts"]),
        ("date and time", &["datetime", "dateandtime", "timedatetime", "timedateandtime"]), ("language", &["language", "languageandregion", "timelanguageregion", "timeregionlanguage", "regionlanguage"]), ("region", &["region", "timeregion", "regionformatting"]),
        ("accessibility", &["accessibility", "easeofaccess", "easeofaccessdisplay", "easeofaccessmousepointer", "easeofaccesscursor", "easeofaccesstextcursor", "easeofaccessmagnifier", "easeofaccesscolorfilter", "easeofaccesshighcontrast", "easeofaccessnarrator", "easeofaccessaudio", "easeofaccessclosedcaptioning", "easeofaccesskeyboard", "easeofaccessmouse", "easeofaccessvisualeffects", "accessibilitytextsize", "accessibilityvisualeffects"]),
        ("gaming", &["gaming", "gamebar", "gaminggamebar", "gamemode", "gaminggamemode", "gamingcaptures"]), ("default apps", &["defaultapps", "appsdefaults", "appsdefaultapps", "defaultappssettings"]), ("about", &["about"]),
    ];
    let page = |x: &str| PAGES.iter().find(|p| p.1.contains(&x)).map(|p| Place::Page(p.0));
    if way {
        return page(x).unwrap_or(Place::Unknown);
    }
    // a control: its id starts with the page, in one part or in two
    let parts: Vec<String> = rest.split('_').map(|p| p.chars().filter(|c| c.is_alphanumeric()).collect()).collect();
    let one = parts[0].strip_prefix("pcsystem").filter(|x| !x.is_empty()).unwrap_or(&parts[0]).to_string();
    page(&one).or_else(|| page(&format!("{one}{}", parts.get(1)?))).unwrap_or(Place::Unknown)
}
/// What makes a step this step and no other, its item's number too: two items can have the same name. A yes counts for one step only.
pub fn step_of(a: &serde_json::Value) -> serde_json::Value {
    let mut s = a.clone();
    if let Some(o) = s.as_object_mut() {
        for k in ["yes", "ask", "risk", "window", "what", "id"] {
            o.remove(k);
        }
    }
    s
}
pub const SETTINGS_CLOSED: &str = "settings:closed";
/// The page the Settings app shows, decided by what is on it. `chosen`: the ids of the chosen lines of its list, where they have one; `there`: the ids of everything beside that list.
/// Open only when something of a known page is there, and nothing of another one.
pub fn settings_page(chosen: &[String], there: &[String]) -> String {
    let closed = SETTINGS_CLOSED.to_string();
    let way = |id: &str| id.to_lowercase().starts_with("settingspage") || id.to_lowercase().starts_with("settingsgroup");
    let (mut page, mut ways) = (None, 0);
    for id in there {
        match settings_place(id) {
            p if way(id) => ways += matches!(p, Place::Page(_) | Place::Group(_)) as u32, // a line that leads to a page: judged when it is pressed
            Place::Page(n) if page.is_none_or(|p| p == n) => page = Some(n),
            _ if id.to_lowercase().starts_with("systemsettings_") => return closed, // of a page that is closed, not known, or not this one
            _ => {}
        }
    }
    let group = match chosen {
        [] => None,
        [one] => match settings_place(one) { Place::Page(_) => None, Place::Group(n) => Some(n), _ => return closed },
        _ => return closed,
    };
    page.or(group.filter(|_| ways >= 3)).map_or(closed, |p| format!("settings:{p}"))
}
/// Files and addresses that change the computer when they are opened: only the person does that.
pub fn changes_computer(name: &str) -> bool {
    let l = name.trim().to_lowercase();
    l.starts_with("ms-settings") || l.contains(":ms-settings") || l.rsplit_once('.').is_some_and(|x| ["reg", "msc", "cpl", "ps1xml", "psc1", "pssc", "settingcontent-ms", "diagcab", "theme", "themepack", "deskthemepack"].contains(&x.1))
}
/// Can run any command, or change the computer: needs the person's own extra yes.
pub fn strong(id: &str) -> bool {
    let b = base(id);
    terminal(id) || settings(id)
        || ["code", "code - insiders", "vscodium", "cursor", "windsurf", "antigravity", "kiro", "trae", "zed", "devenv", "studio64", "claude", "codex", "chatgpt", "docker desktop", "virtualbox", "virtualboxvm", "vmware", "vmconnect", "mstsc", "msrdc", "pgadmin4", "python", "pythonw", "node",
            "sublime_text", "notepad++", "eclipse", "netbeans", "qtcreator", "fleet", "lapce", "gvim", "vim", "nvim-qt", "emacs", "runemacs", "powershell_ise", "rstudio", "matlab", "spyder", "positron", "arduino ide", "dbeaver", "ssms", "azuredatastudio", "heidisql", "mysqlworkbench",
            "windbg", "windbgx", "x64dbg", "x32dbg", "dnspy", "mobaxterm", "securecrt", "termius", "winscp", "teamviewer", "anydesk", "rustdesk", "parsecd", "vncviewer", "tvnviewer",
            "totalcmd", "totalcmd64", "doublecmd", "far", "freecommander", "xyplorer", "launchy", "keypirinha", "flow.launcher", "wox", "powertoys.powerlauncher", "ueli"].contains(&b.as_str())
        || ["idea", "webstorm", "pycharm", "rider", "clion", "goland", "phpstorm", "rustrover", "datagrip", "rubymine"].iter().any(|x| b.starts_with(x))
        || b.contains("claude_") || b.contains("openai.")
        // file managers, archivers and launchers that start programs; interpreters; other computers on the screen
        || ["7zfm", "7zg", "winrar", "rar", "peazip", "bandizip", "dopus", "dopusrt", "everything", "everything64", "explorer++", "onecommander", "q-dir", "listary", "py", "pyw", "ipython", "idle", "r", "rgui", "rterm", "rscript", "julia", "octave-gui", "octave", "java", "javaw", "deno", "bun", "ruby", "perl", "lua",
            "msrdcw", "wfica32", "cdviewer", "nxplayer", "dwagent", "supremo", "aeroadmin", "moonlight", "parsec", "remote-viewer", "virt-viewer", "vmplayer", "utm", "bluestacks", "hd-player", "dnplayer"].contains(&b.as_str())
        || ["python", "jupyter", "matlab", "qemu", "vmware", "virtualbox", "teamviewer", "anydesk", "rustdesk", "ultraviewer", "splashtop", "remoting_", "logmein", "lmi_", "gotoassist", "screenconnect", "connectwise", "bomgar", "zohoassist", "ammyy", "windowssandbox", "wsl", "totalcmd", "xyplorer"].iter().any(|x| b.starts_with(x))
        || ["quickassist", "quick assist", "powertoys", "vncviewer", "vnc-viewer", "remotedesktop", "remote desktop", "windows365", "pythonsoftwarefoundation", "nanazip", "filesuwp", "devhome"].iter().any(|x| b.contains(x))
}
/// Programs that are known and cannot run any command. Store apps are known to Windows by their package.
pub fn harmless(id: &str) -> bool {
    let b = base(id);
    b.contains('!') || browser(id) || sheets(id) || chat(id)
        || ["explorer", "notepad", "wordpad", "write", "mspaint", "calc", "win32calc", "snippingtool", "charmap", "wmplayer", "winword", "powerpnt", "outlook", "onenote", "acrobat", "acrord32", "vlc", "thunderbird", "soffice", "soffice.bin", "swriter", "simpress", "spotify"].contains(&b.as_str())
}
pub fn browser(id: &str) -> bool {
    ["chrome", "msedge", "brave", "firefox", "opera", "vivaldi", "arc", "chromium", "zen", "librewolf", "duckduckgo", "iexplore", "waterfox", "floorp", "palemoon", "seamonkey", "thorium", "browser", "whale", "helium", "comet", "dia", "maxthon", "epic", "tor", "mullvadbrowser", "360chrome", "qqbrowser", "slimjet", "iridium"].contains(&base(id).as_str())
        || ["mozilla.firefox", "thebrowsercompany.arc", "duckduckgo.", "brave.browser"].iter().any(|x| base(id).contains(x))
}
/// How that browser is told to show an address in a new window; None for one that is not known to do it.
pub fn new_window(id: &str) -> Option<&'static str> {
    if id.contains('!') || !id.to_lowercase().ends_with(".exe") {
        return None;
    }
    match base(id).as_str() {
        "chrome" | "msedge" | "brave" | "vivaldi" | "opera" | "chromium" => Some("--new-window"),
        "firefox" | "librewolf" | "waterfox" => Some("-new-window"),
        _ => None,
    }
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
    if t.chars().take(2).filter(|c| "\\/".contains(*c)).count() == 2 {
        return true; // a place in the network: opening it already sends the person's sign-in there
    }
    let Some((s, rest)) = t.split_once(':') else { return false };
    let scheme = s.starts_with(|c: char| c.is_ascii_lowercase()) && s.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
    let port = { let d = rest.split('/').next().unwrap_or(""); !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()) };
    scheme && s != "http" && s != "https" && !port
}
/// A short name for the question: "notepad", also for a Store app's long id.
pub fn called(id: &str) -> String {
    let b = base(id);
    match b.split_once('!') {
        Some((p, _)) => p.split('_').next().unwrap_or(p).rsplit('.').next().unwrap_or(p).to_string(),
        None => b,
    }
}

/// Does the pattern fit? A pattern that cannot be judged counts as yes: then the person is asked.
pub fn hit(pattern: &str, text: &str) -> bool {
    fancy_regex::Regex::new(&format!("(?i){pattern}")).ok().and_then(|r| r.is_match(text).ok()).unwrap_or(true)
}
fn word(list: &str, text: &str) -> bool {
    hit(&format!(r"(?<!\p{{L}})(?:{list})(?!\p{{L}})"), text)
}
/// Closing, hiding and quitting touch the person's windows.
pub fn closes(t: &str) -> bool {
    word("close|exit|quit|hide|minimi[sz]e|fermer|quitter|masquer|réduire|cerrar|salir|ocultar|minimizar|schließen|beenden|ausblenden|minimieren", t)
}
/// In File Explorer and file dialogs these start something.
pub fn opens(t: &str) -> bool {
    word(r"open|run|start|launch|extract|install|mount|\p{L}*öffnen|\p{L}*ausführen|starten|extrahieren|installieren|bereitstellen|ouvrir|exécuter|démarrer|extraire|installer|monter|abrir|ejecutar|iniciar|extraer|instalar|montar", t) || t.to_lowercase().contains("powershell") || t.to_lowercase().contains("terminal")
}
/// Outside the page a browser shows what was downloaded: pressing it opens it.
pub fn opens_download(t: &str) -> bool {
    opens(t) || word("keep|behalten|conserver|conservar|mantener", t) || names_other_file(t)
}
/// A file name whose ending is not the one of a document.
pub fn names_other_file(t: &str) -> bool {
    names_program(t) || clean(t).split([' ', ',', ';', '"', '(', ')', '|']).any(|w| {
        let w = w.trim_end_matches(['.', ':', '!', '?', '…']);
        w.rsplit_once('.').is_some_and(|(s, x)| !s.is_empty() && (1..=10).contains(&x.len()) && x.chars().all(|c| c.is_ascii_alphanumeric()) && !x.chars().all(|c| c.is_ascii_digit()) && !document(w))
    })
}
/// The shortcut an entry shows: after a tab, or at the end in brackets.
pub fn shows_keys(t: &str) -> Option<String> {
    t.split('\t').nth(1).and_then(chord).or_else(|| t.trim().strip_suffix(')')?.rsplit_once('(').map(|x| x.1).filter(|x| x.contains('+')).and_then(chord))
}
fn bare(t: &str) -> String {
    let t = t.split('\t').next().unwrap_or("").trim();
    plain(match t.strip_suffix(')').and_then(|x| x.rsplit_once('(')) { Some((n, k)) if k.contains('+') => n, _ => t })
}
/// In a program that can run commands only these go without a question: save, undo, redo, find, select all.
pub fn everyday(t: &str) -> bool {
    !runs(t) && !macros(t) && (shows_keys(t).is_some_and(|c| everyday_keys(&c))
        || ["save", "undo", "redo", "find", "select all", "speichern", "rückgängig", "rückgängig machen", "wiederholen", "suchen", "alles auswählen", "alles markieren", "enregistrer", "annuler", "rétablir", "rechercher", "tout sélectionner", "sélectionner tout", "guardar", "deshacer", "rehacer", "buscar", "seleccionar todo"].contains(&bare(t).as_str()))
}
pub fn everyday_keys(c: &str) -> bool {
    ["ctrl+s", "ctrl+z", "ctrl+y", "ctrl+shift+z", "ctrl+f", "ctrl+a"].contains(&c)
}
/// In File Explorer only these go without a question: select all, a new window, how the list looks, back, forward and up.
pub fn browsing(t: &str) -> bool {
    shows_keys(t).is_some_and(|c| browsing_keys(&c))
        || ["select all", "select none", "new window", "back", "forward", "up", "refresh", "extra large icons", "large icons", "medium icons", "small icons", "list", "details", "tiles", "content",
            "alles auswählen", "neues fenster", "zurück", "vorwärts", "nach oben", "aktualisieren", "extra große symbole", "große symbole", "mittelgroße symbole", "kleine symbole", "liste", "kacheln", "inhalt",
            "sélectionner tout", "tout sélectionner", "nouvelle fenêtre", "précédent", "suivant", "haut", "actualiser", "très grandes icônes", "grandes icônes", "icônes moyennes", "petites icônes", "détails", "mosaïques", "contenu",
            "seleccionar todo", "nueva ventana", "atrás", "adelante", "arriba", "actualizar", "iconos muy grandes", "iconos grandes", "iconos medianos", "iconos pequeños", "lista", "detalles", "mosaicos", "contenido"].contains(&bare(t).as_str())
}
pub fn browsing_keys(c: &str) -> bool {
    ["ctrl+a", "ctrl+n", "alt+left", "alt+right", "alt+up", "f5"].contains(&c) || c.strip_prefix("ctrl+shift+").is_some_and(|k| k.len() == 1 && ("1"..="8").contains(&k))
}
/// The button beside an address bar that opens what is written in it.
pub fn goes_to(t: &str) -> bool {
    let t = plain(t);
    ["go to", "go", "wechseln zu", "gehe zu", "atteindre", "accéder à", "aller à", "ir a"].iter().any(|x| t == *x || t.starts_with(&format!("{x} ")))
}
/// In a program that can run commands: what may run one.
pub fn runs(t: &str) -> bool {
    word(r"runs?|rerun|execute|debug|start|restart|launch|build|rebuild|compile|task|test|terminal|console|command|deploy|eval|evaluate|install|\p{L}*ausführen|starten|debuggen|erstellen|befehl|exécuter|démarrer|lancer|déboguer|commande|ejecutar|iniciar|depurar|comando", t)
}
/// Macros and the script editors of office programs run anything.
pub fn macros(t: &str) -> bool {
    word("macros?|makros?|visual basic|vba|scripts?|skripte?", t)
}
pub fn devtools(t: &str) -> bool {
    word(r"inspect|developer tools|devtools|web developer|untersuchen|entwickler(?:tools|werkzeuge)|inspecter|outils de développement|inspeccionar|herramientas para desarrolladores", t)
}
/// Copy, cut and paste: the clipboard is the person's. A whole command, not a word inside a sentence.
pub fn clipboard(command: &str) -> bool {
    let t = plain(command);
    ["copy", "cut", "paste", "kopieren", "ausschneiden", "einfügen", "copier", "couper", "coller", "copiar", "cortar", "pegar"].iter().any(|w| t == *w || t.starts_with(&format!("{w} "))) || chord(command.split('\t').nth(1).unwrap_or("")).is_some_and(|c| clipboard_keys(&c))
}

/// The name of a menu entry as a person reads it: "&Save As...\tF12" -> "save as".
pub fn plain(s: &str) -> String {
    let s = s.split('\t').next().unwrap_or("");
    let (mut out, mut c) = (String::new(), s.chars().peekable());
    while let Some(x) = c.next() {
        if x == '&' {
            if c.peek() == Some(&'&') { out.push('&'); c.next(); }
        } else {
            out.push(x);
        }
    }
    // "Datei(F)" with the letter in brackets, as in East Asian menus: "&F" was there
    if let Some(i) = s.find("(&").filter(|i| s[*i..].chars().nth(3) == Some(')')) {
        let key: String = format!("({})", s[i..].chars().nth(2).unwrap_or(' '));
        out = out.replace(&key, "");
    }
    let t = out.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    t.trim_end_matches("...").trim_end_matches('…').trim().to_string()
}
/// A shortcut in one spelling: "Strg+Umschalt+S" and ("s", [shift, ctrl]) -> "ctrl+shift+s". None = no shortcut.
pub fn chord(t: &str) -> Option<String> {
    let t = t.trim().to_lowercase();
    if t.is_empty() {
        return None;
    }
    let (mut mods, mut key) = ([false; 4], String::new());
    let parts: Vec<&str> = if let Some(x) = t.strip_suffix("++") { x.split('+').chain(["+"]).collect() } else { t.split('+').collect() };
    for p in parts.iter().map(|p| p.trim()) {
        match p {
            "ctrl" | "control" | "strg" => mods[0] = true,
            "alt" => mods[1] = true,
            "shift" | "umschalt" | "maj" | "mayús" | "mayus" => mods[2] = true,
            "cmd" | "win" | "windows" | "meta" => mods[3] = true,
            _ => key = match p { "enter" | "eingabe" | "entrée" => "return", "esc" => "escape", "del" | "entf" | "suppr" | "supr" | "delete" | "forwarddelete" => "del", "back" => "backspace", "insert" | "einfg" => "ins", "page up" | "pgup" | "bild auf" => "pageup", "page down" | "pgdn" | "pgdown" | "bild ab" => "pagedown", x => x }.to_string(),
        }
    }
    (!key.is_empty() && key.chars().count() < 14).then(|| ["ctrl+", "alt+", "shift+", "win+"].into_iter().zip(mods).filter(|x| x.1).map(|x| x.0).collect::<String>() + &key)
}
pub fn clipboard_keys(c: &str) -> bool {
    ["ctrl+c", "ctrl+x", "ctrl+v", "ctrl+shift+c", "ctrl+shift+x", "ctrl+shift+v", "ctrl+alt+v", "ctrl+ins", "ctrl+shift+ins", "shift+ins", "shift+del"].contains(&c)
}
/// Keys that belong to Windows, not to one app: switching windows, the Start menu, the task manager, shortcuts that start programs.
pub fn system_keys(c: &str) -> bool {
    c.contains("win+") || c.contains("ctrl+alt+") || ["alt+tab", "alt+shift+tab", "ctrl+alt+tab", "alt+escape", "alt+shift+escape", "ctrl+escape", "ctrl+shift+escape", "alt+space"].contains(&c)
}
/// The developer tools run scripts in any page. Many apps are made of pages: these keys stay closed in all of them. `web`: the ones only a browser has.
pub fn devtools_keys(c: &str, web: bool) -> bool {
    ["f12", "shift+f12", "ctrl+shift+i", "ctrl+shift+j", "ctrl+shift+c"].contains(&c) || web && ["ctrl+shift+k", "ctrl+shift+e", "ctrl+shift+m", "shift+f7", "shift+f5", "shift+f9"].contains(&c)
}
pub fn f_key(k: &str) -> bool {
    k.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=24).contains(&n))
}
/// Moving, selecting and undoing inside a window.
pub fn moving_keys(c: &str) -> bool {
    let (m, k) = c.rsplit_once('+').unwrap_or(("", c));
    ["left", "right", "up", "down", "home", "end", "pageup", "pagedown"].contains(&k) && !m.contains("alt") || ["tab", "escape"].contains(&k) && ["", "shift", "ctrl", "ctrl+shift"].contains(&m) && !system_keys(c) || ["ctrl+a", "ctrl+z", "ctrl+y", "ctrl+f"].contains(&c)
}
/// What was typed into a program that can run commands, after one more key: the question before Return says all of it.
pub fn after_key(typed: &str, c: &str) -> String {
    let k = c.rsplit('+').next().unwrap_or("");
    if typed.is_empty() {
        return if ["up", "down", "pageup", "pagedown"].contains(&k) { RECALLED.into() } else { String::new() }; // an older command may stand there now
    }
    let name = c.split('+').map(|p| { let mut x = p.chars(); x.next().map(|f| f.to_uppercase().collect::<String>() + x.as_str()).unwrap_or_default() }).collect::<Vec<_>>().join("+");
    let (one, more) = (format!("[then {name}]"), format!("[then {name}, more than once]"));
    let t = typed.trim_end();
    if t.ends_with(&more) { typed.into() } else if let Some(t) = t.strip_suffix(&one) { format!("{t}{more} ") } else { format!("{typed} {one} ") }
}
pub const RECALLED: &str = "a command that cannot be read here";
/// The question before Return in such a program.
pub fn run_words(typed: &str, at: &str) -> String {
    match typed.strip_prefix(RECALLED) { Some(x) => format!("Return: runs {RECALLED}{x}"), None => format!("run: {typed} | {at}") }
}

/// Kinds of files that open as a document. Everything else may run something, also old office files with macros.
pub fn document(name: &str) -> bool {
    let n = name.to_lowercase();
    let Some((stem, ext)) = n.rsplit_once('.') else { return false };
    !stem.is_empty() && ["txt", "md", "rtf", "pdf", "csv", "tsv", "json", "xml", "yaml", "yml", "log", "docx", "odt", "xlsx", "ods", "pptx", "odp", "png", "jpg", "jpeg", "gif", "heic", "tif", "tiff", "bmp", "webp", "mp3", "m4a", "wav", "aac", "flac", "mp4", "mov", "m4v", "avi", "mkv", "epub", "ics", "vcf", "eml", "zip", "psd"].contains(&ext)
}
/// Words on a button or a row that name a program: "setup.exe".
pub fn names_program(t: &str) -> bool {
    hit(r"\.(?:exe|bat|cmd|msi|msix|appx|appinstaller|ps1|psm1|vbs|vbe|jse|wsf|wsh|hta|scr|pif|cpl|msc|reg|lnk|jar|pyw|appref-ms|inf|dll|chm|iso|vhdx?|docm|xlsm|pptm|xll)(?![\p{L}\p{N}])", t)
}
/// A name for one file or folder, never a path and nothing Windows reads in another way.
pub fn file_name(n: &str) -> bool {
    let stem = n.split('.').next().unwrap_or("").trim().to_uppercase();
    let device = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str()) || (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.chars().count() == 4 && stem.ends_with(|c: char| c.is_ascii_digit() || "¹²³".contains(c));
    let hidden = |c: char| c.is_control() || ('\u{200b}'..='\u{200f}').contains(&c) || ('\u{202a}'..='\u{202e}').contains(&c) || ('\u{2066}'..='\u{2069}').contains(&c); // they make "exe.txt" of "txt.exe" on the screen
    !n.is_empty() && n.chars().count() <= 250 && !n.chars().any(|c| hidden(c) || r#"/\:*?"<>|"#.contains(c)) && !n.ends_with(['.', ' ']) && !n.starts_with(' ') && !device && !n.contains(".{")
}
/// Places that hold settings or start things by themselves. The path is the real one, without links and short names.
pub fn protected(path: &str) -> bool {
    let l = path.to_lowercase();
    let p: Vec<&str> = l.trim_start_matches(r"\\?\").split('\\').filter(|x| !x.is_empty()).collect();
    const ROOTS: [&str; 10] = ["windows", "program files", "program files (x86)", "program files (arm)", "programdata", "perflogs", "recovery", "boot", "$recycle.bin", "system volume information"];
    p.iter().any(|x| x.starts_with('.') || ["appdata", "programdata", "start menu", "startup", "library", "xlstart", "addins", "windowspowershell", "powershell", "sendto"].contains(x))
        || p.get(1).is_some_and(|x| ROOTS.contains(x))
        || p.first() == Some(&"c:") && (p.len() <= 2 || p[1] == "users" && p.len() <= 3)
}
/// What a File Explorer window may show: folders, this PC, the bin. Not the Control Panel, which lives in the same windows.
pub fn folder_ok(place: &str) -> bool {
    let l = place.to_lowercase();
    if ["26ee0668-a00a-44d7-9371-beb064c98683", "21ec2020-3aea-1069-a2dd-08002b30309d", "5399e694-6ce5-4d6c-8fce-1d8870fdcba0", "ed7ba470-8e54-465e-825c-99712043e01c", "1206f5f1-0569-412c-8fec-3204630dfb70", "d20ea4e1-3957-11d2-a40b-0c5020524153", "60632754-c523-4b62-b45c-4172da012619", "bb06c0e4-d293-4f75-8a90-cb05b6477eee"].iter().any(|x| l.contains(x)) {
        return false;
    }
    on_disk(place) || l.starts_with("search-ms:")
        || ["20d04fe0-3aea-1069-a2d8-08002b30309d", "679f85cb-0220-4080-b29b-5540cc05aab6", "f874310e-b6b7-47dc-bc84-b9e6b38f5903", "645ff040-5081-101b-9f08-00aa002f954e", "f02c1a0d-be21-4350-88b0-7367fc96ef3c", "031e4825-7b94-4dc3-b131-e946b44c8dd5", "018d5c66-4533-4307-9b53-224de2ed1fe6", "59031a47-3f72-44a7-89c5-5595fe6b30ee", "e88865ea-0e1c-4e20-9aa6-edcd0212c87c", "9343812e-1c37-4a49-a12e-4b2d810d956b"].iter().any(|x| l.starts_with(&format!("::{{{x}}}")))
}
/// A folder with a path: "C:\x" or "\\server\share".
pub fn on_disk(place: &str) -> bool {
    let b = place.as_bytes();
    b.len() > 2 && b[0].is_ascii_alphabetic() && &b[1..3] == b":\\" || place.starts_with(r"\\") && !place.starts_with(r"\\?\") && !place.starts_with(r"\\.\")
}

/// Programs with cells.
pub fn sheets(id: &str) -> bool {
    ["excel", "soffice", "soffice.bin", "scalc", "et", "wps", "planmaker"].contains(&base(id).as_str())
}
/// Cells, in a program or in a web page.
pub fn sheety(id: &str, url: &str) -> bool {
    let u = url.to_lowercase();
    sheets(id) || ["/spreadsheets/", "excel", "officeapps", "sharepoint.com", "onedrive.live", "sheet"].iter().any(|x| u.contains(x))
}
/// Functions that stay in the sheet. Every other name, also one in another language, is asked about.
const CALC: &[&str] = &[
    "sum", "sumif", "sumifs", "average", "averageif", "averageifs", "min", "max", "minifs", "maxifs", "count", "counta", "countif", "countifs", "countblank", "round", "roundup", "rounddown", "int", "abs", "mod", "power", "sqrt", "product", "sumproduct", "median", "mode", "stdev", "var", "rank", "large", "small",
    "if", "ifs", "iferror", "ifna", "and", "or", "not", "xor", "switch", "vlookup", "hlookup", "xlookup", "lookup", "match", "xmatch", "index", "choose", "row", "rows", "column", "columns", "date", "datevalue", "day", "month", "year", "today", "now", "time", "hour", "minute", "second", "weekday", "weeknum", "workday", "networkdays", "edate", "eomonth", "datedif",
    "text", "value", "left", "right", "mid", "len", "find", "search", "substitute", "replace", "trim", "upper", "lower", "proper", "concat", "concatenate", "textjoin", "rept", "exact", "char", "code", "isblank", "iserror", "isnumber", "istext", "pi", "exp", "ln", "log", "log10", "sin", "cos", "tan", "pmt", "fv", "pv", "npv", "irr", "rate", "filter", "sort", "unique", "transpose", "sequence",
    "somme", "somme.si", "moyenne", "si", "nb", "nbval", "arrondi", "et", "ou", "recherchev", "recherchex", "aujourdhui", "suma", "promedio", "contar", "redondear", "si.error", "buscarv", "hoy", "summe", "summewenn", "mittelwert", "wenn", "anzahl", "runden", "und", "oder", "sverweis", "heute",
];
/// The plain sign for a full-width one, as the spreadsheet itself reads it.
fn narrow(t: &str) -> String {
    t.chars().map(|c| if ('\u{ff01}'..='\u{ff5e}').contains(&c) { char::from_u32(c as u32 - 0xfee0).unwrap_or(c) } else { c }).collect()
}
fn signed(t: &str) -> bool {
    t.trim_start_matches(|c: char| c.is_whitespace() || c.is_control() || clean(&c.to_string()).is_empty()).starts_with(['=', '+', '-', '@'])
}
/// A cell's text that is a formula and may reach out of the sheet: the web, other files, other programs. After a line break a new cell can begin.
pub fn reaches(t: &str) -> bool {
    let t = narrow(t);
    let l: Vec<&str> = t.split(['\n', '\r', '\t', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}']).collect();
    l.iter().position(|x| signed(x)).is_some_and(|i| out_of_sheet(&l[i..].join("\n")) || out_of_sheet(&l[i..].concat()))
}
fn out_of_sheet(x: &str) -> bool {
    let low = x.to_lowercase();
    if ["://", "\\\\", "[", "|", "'", ".xl"].iter().any(|s| low.contains(s)) {
        return true; // an address, another file, another program
    }
    let Ok(re) = fancy_regex::Regex::new(r"(!\s*)?([\p{L}_\\][\p{L}\p{N}_.\\?]*)\s*\(") else { return true };
    let found = re.captures_iter(&low).any(|c| c.map_or(true, |c| c.get(1).is_some() || c.get(2).is_none_or(|n| !CALC.contains(&n.as_str()))));
    found
}
/// A formula that the next key may complete instead of finishing: "=IMPORTX" and Tab.
pub fn unfinished(t: &str) -> bool {
    let t = narrow(t);
    let last = t.rsplit(['\n', '\r']).find(|x| !x.trim().is_empty()).unwrap_or("").trim_end().to_string();
    t.lines().any(signed) && last.ends_with(|c: char| c.is_alphabetic() || "(,;._".contains(c))
}
/// "B2" for column 2, row 2.
pub fn cell_name(mut col: u32, row: u32) -> String {
    let mut s = String::new();
    while col > 0 {
        s.insert(0, (b'A' + ((col - 1) % 26) as u8) as char);
        col = (col - 1) / 26;
    }
    format!("{s}{row}")
}

/// A web address that can be given to a browser as it is: http or https, nothing in it that Windows or the browser reads as something else.
pub fn web_address(u: &str) -> Option<String> {
    let (scheme, rest) = u.trim().split_once("://")?;
    let scheme = scheme.to_lowercase();
    if scheme != "http" && scheme != "https" || u.len() > 2000 {
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, tail) = rest.split_at(end);
    if host.is_empty() || host.starts_with(['-', '.']) || !host.chars().all(|c| c.is_ascii_alphanumeric() || "-._:[]".contains(c)) || !tail.chars().all(|c| c.is_ascii_graphic()) {
        return None;
    }
    Some(format!("{scheme}://{host}{}", tail.replace('\\', "%5C").replace('"', "%22")))
}
/// The same page? Without the scheme, a slash at the end and "www.", as browsers show addresses.
pub fn same_address(a: &str, b: &str) -> bool {
    let n = |s: &str| s.trim().split_once("://").map_or(s.trim(), |x| x.1).trim_start_matches("www.").trim_end_matches('/').to_string();
    !n(a).is_empty() && n(a) == n(b)
}
/// Started with a profile or a mode of its own: its program opens an address somewhere else then.
pub fn own_profile(command_line: &str) -> bool {
    let l = command_line.to_lowercase();
    ["--user-data-dir", "--profile-directory", "--app", "--headless", "--incognito", "--inprivate", "--guest", "--remote-debugging", "-profile", "-private", "-no-remote", "-p "].iter().any(|x| l.contains(x))
}
/// The switches that say which profile a browser was started with: the only ones that are ever passed on. None = started in a way where an address given to its program would go elsewhere.
pub fn profile_of(command_line: &str) -> Option<Vec<String>> {
    if command_line.contains("\\\"") {
        return None; // quotes inside quotes: not guessed at
    }
    let (mut l, mut one, mut quoted) = (vec![], String::new(), false);
    for c in command_line.chars().chain([' ']) {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => if !one.is_empty() { l.push(std::mem::take(&mut one)) },
            c => one.push(c),
        }
    }
    let folder = |p: &str| p.as_bytes().get(1..3) == Some(b":\\") && !p.ends_with('\\');
    let (mut keep, mut rest, mut i) = (vec![], vec![], 1);
    while i < l.len() {
        let (a, low) = (l[i].clone(), l[i].to_lowercase());
        if let Some(p) = low.strip_prefix("--user-data-dir=") {
            folder(p).then(|| keep.push(a))?;
        } else if let Some(p) = low.strip_prefix("--profile-directory=") {
            (!p.is_empty() && !p.contains(['\\', '/'])).then(|| keep.push(a))?;
        } else if low == "-profile" || low == "--profile" {
            i += 1;
            let p = l.get(i).filter(|p| folder(p))?;
            keep.extend(["-profile".to_string(), p.clone()]);
        } else {
            rest.push(a);
        }
        i += 1;
    }
    (!quoted && !own_profile(&format!("{} ", rest.join(" ")))).then_some(keep)
}
/// A text as Crew shows it: characters nobody can see become spaces, several spaces one. The words of a yes are compared letter by letter.
pub fn clean(s: &str) -> String {
    static RE: std::sync::OnceLock<fancy_regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new(r"[\p{C}\s]+").unwrap()).replace_all(s, " ").trim().to_string()
}
/// How long Crew counts it.
pub fn long(s: &str) -> usize {
    s.encode_utf16().count()
}
pub fn clip(s: &str, n: usize) -> String {
    let t = clean(s);
    if long(&t) <= n {
        return t;
    }
    let (mut out, mut k) = (String::new(), 0);
    for c in t.chars() {
        k += c.len_utf16();
        if k > n {
            break;
        }
        out.push(c);
    }
    out.trim_end().to_string() + "…"
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn own_window() {
        assert_eq!(new_window(r"C:\Program Files\Google\Chrome\Application\chrome.exe"), Some("--new-window"));
        assert_eq!(new_window(r"C:\Program Files\Mozilla Firefox\firefox.exe"), Some("-new-window"));
        assert!(new_window(r"C:\Windows\System32\cmd.exe").is_none() && new_window("Mozilla.Firefox_n80bbvh6b1yt2!App").is_none());
    }
    #[test]
    fn apps() {
        assert!(never(r"C:\Program Files\1Password\app\8\1Password.exe") && never(r"C:\Windows\regedit.exe") && never(r"C:\x\Valnivo Crew.exe") && never(""));
        assert!(!never(r"C:\Windows\System32\notepad.exe") && !never("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App") && !never(r"C:\Windows\explorer.exe"));
        assert!(strong("Microsoft.PowerShell_8wekyb3d8bbwe!App") && terminal("TheDebianProject.DebianGNULinux_76v4gfsz19hv4!debian"));
        assert!(strong(r"C:\Windows\System32\cmd.exe") && strong("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App") && strong(r"C:\Users\a\AppData\Local\Programs\Microsoft VS Code\Code.exe") && !strong(r"C:\Windows\explorer.exe"));
        assert!(same_app(r"C:\Users\a\AppData\Local\slack\app-4.1.0\slack.exe", r"c:\users\a\appdata\local\slack\slack.exe") && !same_app(r"C:\a\x.exe", r"C:\b\x.exe"));
    }
    #[test]
    fn pages_and_addresses() {
        for u in ["https://crew.valnivo.eu/x", "chrome://settings", "edge://wallet/passwords", "about:logins", "https://my.1password.com", "file:///C:/x", "", "https://a@crew.valnivo.eu:443/", "devtools://x"] { assert!(bad_page(u), "{u}"); }
        for u in ["https://example.org/a", "about:blank", "edge://newtab/", "http://localhost:8791/mail.html"] { assert!(!bad_page(u), "{u}"); }
        for a in ["javascript:alert(1)", "  JavaScript:x", "ms-settings:privacy", "mailto:a@b", "file:///c:/", "view-source:https://x", r"\\srv\share", "//srv/share", r" \/srv"] { assert!(bad_address(a), "{a}"); }
        for a in ["https://a.b", "localhost:8080/x", "weather paris", "example.org", "/r/rust", "a//b"] { assert!(!bad_address(a), "{a}"); }
    }
    #[test]
    fn all_apps_mode_keeps_its_limits() {
        for a in [r"C:\Program Files\Valnivo Crew\valnivo-crew.exe", r"C:\x\crew-hands.exe", r"C:\Windows\System32\Taskmgr.exe", r"C:\Windows\regedit.exe", r"C:\x\KeePassXC.exe", r"C:\x\Bitwarden.exe", r"C:\Windows\System32\SystemPropertiesAdvanced.exe", r"C:\Windows\System32\consent.exe"] { assert!(never(a), "{a}"); }
        for a in [r"C:\x\notepad++.exe", r"C:\x\TeamViewer.exe", r"C:\x\totalcmd64.exe", r"C:\x\powershell_ise.exe", r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"] { assert!(strong(a), "{a}"); }
        assert!(browser(r"C:\x\waterfox.exe") && !browser(r"C:\x\excel.exe") && sheets(r"C:\x\EXCEL.EXE"));
        assert_eq!(called("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"), "windowsnotepad");
        assert_eq!(called(r"C:\Windows\notepad.exe"), "notepad");
    }
    #[test]
    fn menus_and_keys() {
        assert_eq!(plain("&Save As...\tF12"), "save as");
        assert_eq!(plain("Save  as…"), "save as");
        assert_eq!(plain("Black && White"), "black & white");
        assert_eq!(plain("ファイル(&F)"), "ファイル");
        assert_eq!(chord("Strg+Umschalt+S").as_deref(), Some("ctrl+shift+s"));
        assert_eq!(chord("shift+ctrl+enter").as_deref(), Some("ctrl+shift+return"));
        assert_eq!(chord("Ctrl++").as_deref(), Some("ctrl++"));
        assert_eq!(chord("ctrl"), None);
        for c in ["&Copy\tCtrl+C", "Paste Special...", "Cut", "Einfügen", "Anything\tCtrl+V"] { assert!(clipboard(c), "{c}"); }
        for c in ["Copyright", "Save\tCtrl+S", "Shortcut"] { assert!(!clipboard(c), "{c}"); }
        for c in ["win+r", "ctrl+alt+t", "alt+tab", "ctrl+shift+escape", "ctrl+escape"] { assert!(system_keys(c), "{c}"); }
        assert!(moving_keys("ctrl+shift+left") && moving_keys("shift+tab") && !moving_keys("alt+left") && !moving_keys("alt+tab") && !moving_keys("ctrl+s") && !moving_keys("s") && !moving_keys("ctrl+escape"));
        assert!(clipboard_keys(&chord("Shift+Del").unwrap()) && !clipboard_keys(&chord("shift+backspace").unwrap()));
        assert!(closes("File > Exit") && closes("Close tab") && !closes("Enclosed"));
        assert!(opens("Run as administrator") && opens("Open in Terminal") && opens("Als Administrator ausführen") && !opens("Rename") && !opens("Properties"));
        assert!(devtools("Web Developer Tools") && devtools_keys("f12", false) && devtools_keys("ctrl+shift+i", false) && devtools_keys("ctrl+shift+c", false) && !devtools_keys("ctrl+shift+m", false) && devtools_keys("ctrl+shift+m", true));
        assert!(f_key("f1") && f_key("f12") && !f_key("f") && !f_key("find"));
        assert!(runs("Run Without Debugging") && macros("Tools > Macros > Edit") && !macros("Describe"));
    }
    #[test]
    fn files_and_places() {
        for n in ["a.txt", "Report.PDF", "x.y.docx"] { assert!(document(n), "{n}"); }
        for n in ["a.exe", "a", "a.txt.exe", "a.xlsm", "a.xls", "a.lnk", "a.url", "a.html", "a.svg", ".txt", "a.reg", "a.js", "a.bat"] { assert!(!document(n), "{n}"); }
        for n in ["a.txt", "x y", "ä (2).pdf", ".env"] { assert!(file_name(n), "{n}"); }
        for n in ["", "..", "a/b", r"a\b", "a:b", "CON", "nul.txt", "com1", "a.", "a ", "x.{ED7BA470-8E54-465E-825C-99712043E01C}", "exe\u{202e}txt.a", "a\"b"] { assert!(!file_name(n), "{n}"); }
        for p in [r"\\?\C:\Users\a\AppData\Roaming\x", r"C:\ProgramData\x", r"C:\Windows\System32", r"C:\Users\a\.ssh", r"C:\x", r"C:\Users\b", r"C:\Users\a\Documents\WindowsPowerShell", r"D:\Program Files\x"] { assert!(protected(p), "{p}"); }
        for p in [r"C:\Users\a\Documents\x", r"\\?\D:\work\y", r"\\srv\share\z", r"D:\work\windows"] { assert!(!protected(p), "{p}"); }
        assert!(folder_ok(r"C:\Users\a") && folder_ok("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}") && folder_ok(r"\\srv\share"));
        for p in ["::{26EE0668-A00A-44D7-9371-BEB064C98683}", r"::{26EE0668-A00A-44D7-9371-BEB064C98683}\0\::{BB06C0E4-D293-4F75-8A90-CB05B6477EEE}", r"::{20D04FE0-3AEA-1069-A2D8-08002B30309D}\::{21EC2020-3AEA-1069-A2DD-08002B30309D}", "", "::{00000000-0000-0000-0000-000000000000}"] { assert!(!folder_ok(p), "{p}"); }
        assert!(names_program("Open file setup.exe") && names_program("x.lnk") && !names_program("example.com") && !names_program("Node.js docs"));
    }
    #[test]
    fn cells_and_addresses() {
        for t in ["=WEBSERVICE(\"http://a\")", " =web service(1)", "@SUM(1)+cmd|'/c calc'!A0", "=HYPERLINK(\"x\")", "-IMPORTDATA(\"x\")", "＝WEBSERVICE(1)", "=DDE(1)", r"='\\srv\x[a]s'!A1", "+CALL(1)", "='[b.xlsx]s'!A1", "=IMPORTXML(1;2)"] { assert!(reaches(t), "{t}"); }
        for t in ["a\n=WEBSERVICE(1)", "x\t=RTD(1)", "=WEB\nSERVICE(1)", "=1+\nFOO(2)", "=_xlfn.WEBSERVICE(1)", "=BAHTTEXT(1)", "=\\sum(1)", "=Sheet1!sum(1)", "\u{200b}=RTD(1)", "=ＳＵＭ(1)+ＲＴＤ(1)", "=Book2.xlsx!A1", "=INDIRECT(\"A1\")", "=WEBDIENST(1)"] { assert!(reaches(t), "{t}"); }
        for t in ["=ＳＵＭ(1)", "=WENN(A1>2;1;0)", "=si.error(A1;0)", "a\n=SUM(1)", "Sum (of all)", "=SUM(A1:B2)", "-5", "+49 123", "a | b", "WEBSERVICE", "@ada", "", "1"] { assert!(!reaches(t), "{t}"); }
        assert!(unfinished("=IMPORTX") && unfinished("=SUM(") && !unfinished("=SUM(A1)") && !unfinished("=A1") && !unfinished("Ada"));
        assert_eq!((cell_name(1, 1), cell_name(27, 3), cell_name(702, 9), cell_name(703, 1)), ("A1".into(), "AA3".into(), "ZZ9".into(), "AAA1".into()));
        assert_eq!(web_address("https://a.b/x?y=\"\\").as_deref(), Some("https://a.b/x?y=%22%5C"));
        assert_eq!(web_address("http://127.0.0.1:8791/mail.html").as_deref(), Some("http://127.0.0.1:8791/mail.html"));
        for u in ["javascript:alert(1)", "file:///c:/x", "https://a@b.c/", r"https:\\a.b", r"https://a.b\c.d/", "https://a b/", "--x http://a", "https://", "https://%61.b", "https://a.b/ --flag", "ftp://a.b", "https://ｖalnivo.eu/"] { assert!(web_address(u).is_none(), "{u}"); }
        assert!(same_address("https://www.a.b/", "a.b") && !same_address("a.b/c", "a.b") && !same_address("", "https://"));
        let v = |l: &[&str]| Some(l.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        assert_eq!(profile_of(r#""C:\Program Files\Google\chrome.exe" --no-first-run http://a.example/"#), v(&[]));
        assert_eq!(profile_of(r#""C:\a b\chrome.exe" "--user-data-dir=C:\My Data" --profile-directory="Profile 1" --window-size=7,5"#), v(&[r"--user-data-dir=C:\My Data", "--profile-directory=Profile 1"]));
        assert_eq!(profile_of(r#"firefox.exe -profile "D:\ff x" -width 700"#), v(&["-profile", r"D:\ff x"]));
        for c in [r#"a.exe -no-remote -profile C:\x"#, "a.exe --incognito", "a.exe --app=http://x", r#"a.exe --user-data-dir=x"#, r#"a.exe --user-data-dir="C:\x\""#, r#"a.exe --user-data-dir=C:\x --remote-debugging-port=1"#, "a.exe -P", "a.exe --profile-directory=..\\x", "a.exe -profile"] { assert_eq!(profile_of(c), None, "{c}"); }
        assert!(own_profile(r#""chrome.exe" --user-data-dir=C:\x"#) && !own_profile(r#""C:\Program Files\Google\chrome.exe" --no-first-run"#));
    }
    #[test]
    fn commands_known_by_their_identity() {
        for t in ["Save\tCtrl+S", "Save", "&Undo", "Speichern\tStrg+S", "Save (Ctrl+S)", "Select All", "Find...\tCtrl+F", "Enregistrer"] { assert!(everyday(t), "{t}"); }
        for t in ["Save As...\tCtrl+Shift+S", "Run\tCtrl+S", "Open...", "Save and run", "Replace", "", "Save all"] { assert!(!everyday(t), "{t}"); }
        for t in ["Select all", "Large icons", "Details", "New window\tCtrl+N", "Back", "Zurück"] { assert!(browsing(t), "{t}"); }
        for t in ["Open", "Delete", "Properties", "Send to", "Open in new window", "7-Zip", "Rename", ""] { assert!(!browsing(t), "{t}"); }
        assert!(browsing_keys("alt+up") && browsing_keys("ctrl+shift+6") && !browsing_keys("ctrl+shift+9") && !browsing_keys("ctrl+shift+n") && !browsing_keys("alt+return"));
        assert!(goes_to(r#"Go to "cmd""#) && goes_to("Atteindre") && !goes_to("Google") && !goes_to("Refresh"));
        for t in ["Open file", "setup.exe", "report.pdf.exe", "x.js", "Keep", "invoice.html", "tool.run"] { assert!(opens_download(t), "{t}"); }
        for t in ["report.pdf", "Back", "Reload", "Downloads", "v1.2", "photo.png 3 MB", "Close."] { assert!(!opens_download(t), "{t}"); }
    }
    #[test]
    fn programs_that_run_anything() {
        for a in ["quickassist", "powertoys.settings", "ConEmu64", "cmder", "msrdcw", "mstsc", "7zFM", "WinRAR", "dopus", "TOTALCMD64", "Everything", "python", "pythonw", "python3.12", "idle", "Rgui", "matlab", "vmware-vmx", "qemu-system-x86_64", "vmplayer"] { assert!(strong(&format!(r"C:\x\{a}.exe")), "{a}"); }
        assert!(strong("MicrosoftCorporationII.QuickAssist_8wekyb3d8bbwe!App") && strong("PythonSoftwareFoundation.Python.3.12_qbz5n2kfra8p0!Python"));
        for a in [r"C:\Windows\System32\smartscreen.exe", r"C:\Windows\System32\CredentialUIBroker.exe", "Microsoft.CredDialogHost_cw5n1h2txyewy!App", "Microsoft.AAD.BrokerPlugin_cw5n1h2txyewy!App"] { assert!(never(a), "{a}"); }
        for a in [r"C:\x\winword.exe", r"C:\x\rnote.exe", r"C:\Windows\explorer.exe", r"C:\x\chrome.exe"] { assert!(!strong(a) && !never(a), "{a}"); }
        assert!(harmless(r"C:\x\winword.exe") && harmless("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App") && !harmless(r"C:\x\tool.exe"));
    }
    #[test]
    fn settings_of_windows() {
        let app = "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";
        assert!(settings(app) && strong(app) && !never(app) && strong(r"C:\Windows\ImmersiveControlPanel\SystemSettings.exe"));
        for a in [r"C:\Windows\System32\SystemSettingsAdminFlows.exe", r"C:\Windows\System32\SystemSettingsBroker.exe", r"C:\Windows\System32\control.exe", r"C:\Windows\System32\gpedit.exe", "Microsoft.SecHealthUI_8wekyb3d8bbwe!SecHealthUI"] { assert!(never(a) && !settings(a), "{a}"); }
        for (id, p) in [("SettingsPageDisplay", "display"), ("SettingsPagePCSystemBluetooth", "bluetooth"), ("SystemSettings_Display_BlueLight_ToggleSwitch", "display"), ("SystemSettings_Personalize_Color_ColorPrevalence_ToggleSwitch", "personalization"), ("SettingsPageStart", "start"), ("SettingsPageAppsDefaults", "default apps")] { assert_eq!(settings_place(id), Place::Page(p), "{id}"); }
        for id in ["SettingsPageAccountsSignInOptions", "SettingsPageGroupPrivacy", "SettingsGroupAccounts", "SystemSettings_Privacy_LocationEnabled_ToggleSwitch", "SettingsPageStartupApps", "SettingsPageRemoteDesktop", "SettingsPageDeveloperMode", "SettingsPageWindowsUpdate", "SettingsPageRecovery", "SettingsPageClipboard", "SettingsPageOptionalFeatures", "SettingsPageBackup", "SettingsPageFindMyDevice", "SystemSettings_Display_PrivacyScreen_ToggleSwitch", "SettingsPageBackgroundApps", "SystemSettings_BackgroundApps_X", "SystemSettings_PowerShell_X", "SettingsPagePowerShell"] { assert_eq!(settings_place(id), Place::Closed, "{id}"); }
        for id in ["SettingsPageStartNew", "SystemSettings_Displays_X", "SystemSettings_", "", "Display", "SettingsPageNew", "SettingsPageNetworkProxy", "SystemSettings_Something", "SettingsPageAppsFeatures"] { assert_eq!(settings_place(id), Place::Unknown, "{id}"); }
        let page = |c: &[&str], t: &[&str]| settings_page(&c.iter().map(|x| x.to_string()).collect::<Vec<_>>(), &t.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        assert_eq!(page(&["SettingsPageGroupSystem"], &["SystemSettings_Display_X", "Other"]), "settings:display");
        assert_eq!(page(&[], &["PermanentNavigationView", "SystemSettings_Display_ColorProfileSetting_EntityItem", "EntityItemButton", "SystemSettings_Display_Scaling_ItemSizeOverride_ComboBox", "SystemSettings_Display_Resolution_ComboBox", "SystemSettings_Display_AdvancedDisplaySettings_ButtonEntityItem", "SettingsPageGpuPreferenceView2_ButtonEntityItem", "BonusBarEntityGiveFeedbackGroup"]), "settings:display");
        assert_eq!(page(&["SettingsPageDisplay"], &["SystemSettings_Input_Mouse_Speed"]), "settings:mouse");
        assert_eq!(page(&["SettingsPageGroupSystem"], &["SettingsPageDisplay", "SettingsPageSound", "SettingsPageStorageSense", "SettingsPageRecovery"]), "settings:system");
        for (c, t) in [(&[][..], &["SystemSettings_Users_SignInOptionsForDeviceList_ListView", "SystemSettings_Users_EnrollmentPassword_EntityItem"][..]), (&[], &["settingPagesList"]), (&[], &["SystemSettings_PCSystem_RenamePC_HyperlinkButton", "settingPagesList"]), (&[], &["SystemSettings_Display_X", "SystemSettings_Input_Mouse_Speed"]), (&[], &["SystemSettings_Display_X", "SystemSettings_Users_X"]), (&[], &["SettingsPageDisplay", "SettingsPageSound", "SettingsPageStorageSense"]), (&[], &["SettingsPageGpuPreferenceView2_ButtonEntityItem"]), (&["SettingsPageDisplay", "SettingsPageSound"], &[]), (&["SettingsPageGroupAccounts"], &["SystemSettings_Display_X"]), (&["SettingsPageGroupSystem"], &[]), (&["SettingsPageGroupSystem"], &["SystemSettings_Display_X", "SystemSettings_Developer_Mode"]),
            (&["SettingsPageGroupSystem"], &["SystemSettings_Display_X", "SystemSettings_NotKnown"]), (&["SettingsPageHome"], &["SystemSettings_Display_X"]), (&["SettingsPageGroupSystem"], &["SettingsPageAbout"]), (&["SettingsPageDisplay"], &[]), (&["SettingsPageDisplay"], &["Other", "SettingsPageSound"])] { assert_eq!(page(c, t), SETTINGS_CLOSED, "{c:?} {t:?}"); }
        for n in ["a.ps1xml", "x.MSC", "x.cpl", "x.reg", "ms-settings:privacy", "x.settingcontent-ms"] { assert!(changes_computer(n), "{n}"); }
        assert!(!changes_computer("a.txt") && !changes_computer(r"C:\Windows\notepad.exe") && !changes_computer(app));
    }
    #[test]
    fn a_yes_is_for_one_step() {
        let v = |s: &str| serde_json::from_str::<serde_json::Value>(s).unwrap();
        let first = step_of(&v(r#"{"kind":"press","ref":3,"window":"w1","risk":"x"}"#));
        assert_eq!(first, step_of(&v(r#"{"kind":"press","ref":3,"yes":"Send","ask":true,"window":"w1","risk":"x"}"#)));
        for o in [r#"{"kind":"press","ref":4}"#, r#"{"kind":"press","ref":3,"pick":"Never"}"#, r#"{"kind":"press","ref":3,"button":"right"}"#, r#"{"kind":"press","ref":3,"double":true}"#, r#"{"kind":"key","ref":3,"key":"return"}"#] { assert_ne!(first, step_of(&v(o)), "{o}"); }
        assert_ne!(step_of(&v(r#"{"kind":"file","act":"bin","name":"a"}"#)), step_of(&v(r#"{"kind":"file","act":"bin","name":"b"}"#)));
    }
    #[test]
    fn what_was_typed() {
        assert_eq!(after_key("", "tab"), "");
        assert_eq!(after_key("", "up"), RECALLED);
        let t = after_key("rm x", "down");
        assert_eq!(t, "rm x [then Down] ");
        assert_eq!(after_key(&t, "down"), "rm x [then Down, more than once] ");
        assert_eq!(after_key(&after_key(&t, "down"), "down"), "rm x [then Down, more than once] ");
        assert_eq!(after_key("a", "ctrl+left"), "a [then Ctrl+Left] ");
        assert_eq!(run_words(RECALLED, "x"), "Return: runs a command that cannot be read here");
        assert_eq!(run_words("ls", "Return in x"), "run: ls | Return in x");
    }
    #[test]
    fn words_as_crew_shows_them() {
        assert_eq!(clean(" a\u{200b}\u{202e}b \r\n\t c\u{0}\u{feff}"), "a b c");
        assert_eq!(clean("\u{200b}\u{2060}\u{e000} \u{ad}"), "");
        assert_eq!((clip("abc", 3).as_str(), clip("abcd", 3).as_str()), ("abc", "abc…"));
        assert_eq!(clip("a😀b", 2), "a…"); // counted as Crew counts: that sign is two
        assert_eq!(long("a😀"), 3);
    }
}
