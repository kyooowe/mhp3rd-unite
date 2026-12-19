#![cfg(target_os = "android")]
include!("main.rs");
mod platform;

#[no_mangle]
fn android_main(app: android_activity::AndroidApp) {
    let Some(root) = app.internal_data_path() else {
        return;
    };
    if std::fs::create_dir_all(&root)
        .and_then(|_| std::env::set_current_dir(&root))
        .is_err()
    {
        return;
    }
    std::env::set_var("TMPDIR", &root);
    let options = eframe::NativeOptions {
        android_app: Some(app),
        run_and_return: false,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    if let Err(err) = eframe::run_native(
        "MHP3rd Unite",
        options,
        Box::new(|cc| Ok(Box::new(LauncherApp::new(cc)))),
    ) {
        eprintln!("Launcher failed: {err}");
    }
}
