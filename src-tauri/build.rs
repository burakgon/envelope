fn main() {
    // What is loaded into Envelope sleeps in ours: src/linux/frames.rs.
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "linux") {
        println!("cargo:rustc-link-arg-bins=-Wl,--export-dynamic-symbol=nanosleep");
    }
    tauri_build::build()
}
