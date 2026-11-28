fn main() {
    // the app's own commands (main.rs helper, open_meeting) get a permission each (allow-helper, allow-open-meeting), which capabilities/default.json gives the app's site
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&["helper", "open_meeting"])))
        .expect("tauri build");
}
