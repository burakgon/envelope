# Called by name: from Rust, and by Tauri for the shell and the interface.
-keep class io.github.burakgon.envelope.phone.PhonePlugin { *; }
-keep class io.github.burakgon.envelope.phone.Trust { native <methods>; }
-keep @app.tauri.annotation.InvokeArg class io.github.burakgon.envelope.phone.** { *; }
-keep class org.rustls.platformverifier.** { *; }
