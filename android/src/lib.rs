#![cfg(target_os = "android")]

use winit::platform::android::activity::AndroidApp;

/// Android looks this name up when the app starts.
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    let home = app.internal_data_path().unwrap_or_default();
    // the folder that shows up over USB
    let drop = app.external_data_path().unwrap_or_else(|| home.clone());
    let _ = std::fs::create_dir_all(&drop);
    let mut options = blitzkit_rust::options();
    options.android_app = Some(app);
    options.persistence_path = Some(home.join("settings.ron"));
    let _ = blitzkit_rust::run(options, Some(blitzkit_rust::Phone { drop, home }));
}
