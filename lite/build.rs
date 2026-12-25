fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    // Tauri's own manifest plus "made for Windows 10 and 11": without that
    // Windows refuses the see-through wallpaper under the desktop icons.
    let windows = tauri_build::WindowsAttributes::new().app_manifest(include_str!("app.manifest"));
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        .expect("tauri build");
}
