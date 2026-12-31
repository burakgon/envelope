//! What a phone does in its own way (crates/envelope-phone), by the names that
//! the systems of a computer have for it too. There is one window, which the
//! phone shows and puts away as it likes.

pub mod badge;
pub mod desktop;
#[cfg(target_os = "android")]
pub mod keep;
pub mod main_window;
pub mod notify;
pub mod signals;
pub mod windows;

use envelope_phone::{Said, Sort, phone};
use tauri::{AppHandle, Manager, RunEvent};

use crate::here::Paths;
use crate::state::AppState;
use crate::{badge as unread, protocol, strings};

/// Where a browser comes back to after a sign-in.
pub const BACK: &str = "io.github.burakgon.envelope:/signed-in";

#[tauri::mobile_entry_point]
pub fn run() {
    #[cfg(target_os = "ios")]
    tauri::log_stdout();
    tracing_subscriber::fmt()
        .with_env_filter("warn,envelope_client=info,envelope_app=info")
        .with_ansi(false)
        .init();
    tracing::info!("Envelope {}", env!("CARGO_PKG_VERSION"));

    let app = tauri::Builder::default()
        .plugin(envelope_phone::plugin())
        .register_asynchronous_uri_scheme_protocol("att", protocol::handle)
        .setup(|app| {
            let app = app.handle();
            Paths::here(app.path().app_data_dir()?, app.path().app_cache_dir()?);
            let state = tauri::async_runtime::block_on(async {
                let name = phone(app).name().await;
                AppState::start(app.clone(), name)
            })?;
            app.manage(state);
            strings::load();
            let heard = app.clone();
            phone(app).listen(move |said| hear(&heard, said));
            main_window::start(app)?;
            unread::refresh(app);
            Ok(())
        })
        .invoke_handler(crate::answer)
        .build(tauri::generate_context!())
        .expect("Envelope could not start");
    app.run(|app, event| match event {
        RunEvent::Opened { urls } => {
            for url in urls {
                desktop::opened(app, url);
            }
        }
        RunEvent::Exit => {
            if let Some(state) = app.try_state::<AppState>() {
                state.close();
            }
        }
        _ => {}
    });
}

/// Something that the phone says by itself.
fn hear(app: &AppHandle, said: Said) {
    match said {
        Said::Front { yes } => signals::front(app, yes),
        Said::Network { available } => crate::signals::network_changed(app, available),
        Said::Pressed { about, action } => notify::pressed(app, &about, &action),
        Said::Look { turn } => signals::look(app, turn),
        Said::Push { .. } => {}
    }
}

/// The interface of the mailbox has loaded, so somebody is signed in.
pub fn in_use(app: &AppHandle) {
    phone(app).ask_to_notify();
}

/// The page to sign in shows.
pub fn waits(_: &AppHandle) {}

/// The texts of the notifications are in another language now.
pub fn relabel(app: &AppHandle) {
    let named = [
        ("mail", "native.sort.mail", "Mail"),
        ("calendar", "native.sort.calendar", "Calendar"),
        ("tasks", "native.sort.tasks", "Tasks"),
        ("envelope", "native.sort.envelope", "Envelope itself"),
    ]
    .map(|(id, key, english)| (id, strings::get(key, english)));
    let sorts = named.each_ref().map(|(id, name)| Sort { id, name });
    phone(app).sorts(&sorts);
}
