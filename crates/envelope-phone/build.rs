/// What the interface asks of the phone itself. All else goes through the
/// shell.
const ASKED: &[&str] = &["touch", "dress", "shaped", "back", "shown"];

fn main() {
    let phone = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "ios" || os == "android");
    if phone {
        tauri_plugin::Builder::new(ASKED)
            .ios_path("ios")
            .android_path("android")
            .build();
    }
}
