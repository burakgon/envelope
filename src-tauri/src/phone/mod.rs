//! What a phone does in its own way (crates/envelope-phone), by the names that
//! the systems of a computer have for it too. There is one window, which the
//! phone shows and puts away as it likes.

pub mod badge;
pub mod desktop;
pub mod files;
#[cfg(target_os = "android")]
pub mod keep;
pub mod main_window;
pub mod notify;
pub mod push;
pub mod signals;
#[cfg(target_os = "android")]
mod start;
#[cfg(target_os = "android")]
pub mod updates;
pub mod windows;

use std::time::Duration;

use envelope_phone::{Said, Sort, phone};
use tauri::{AppHandle, Manager, RunEvent};

use crate::here::Paths;
use crate::state::AppState;
use crate::{badge as unread, protocol, strings};

/// Where a browser comes back to after a sign-in.
pub const BACK: &str = "io.github.burakgon.envelope:/signed-in";

#[cfg_attr(target_os = "ios", tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "ios")]
    tauri::log_stdout();
    tracing_subscriber::fmt()
        .with_env_filter("warn,envelope_client=info,envelope_app=info")
        .with_ansi(false)
        .init();
    tracing::info!("Envelope {}", env!("CARGO_PKG_VERSION"));

    let app = tauri::Builder::default();
    // iOS ends the page of an app that is short of memory, and not the app.
    #[cfg(target_os = "ios")]
    let app = app.on_web_content_process_terminate(|page| main_window::reload(page.app_handle()));
    let app = app
        .plugin(envelope_phone::plugin())
        .register_asynchronous_uri_scheme_protocol("att", protocol::handle)
        .setup(|app| {
            let app = app.handle();
            Paths::here(app.path().app_data_dir()?, app.path().app_cache_dir()?);
            files::tidy(&Paths::standard());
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
            #[cfg(target_os = "android")]
            updates::keep_up(app);
            Ok(())
        })
        .invoke_handler(crate::answer)
        .build(tauri::generate_context!())
        .expect("Envelope could not start");
    app.run(|app, event| match event {
        // Android's come as a [`Said`]: here nothing tells a file to open from
        // one to send.
        #[cfg(target_os = "ios")]
        RunEvent::Opened { urls } => {
            for url in urls {
                desktop::opened(app, &url);
            }
        }
        RunEvent::Exit => {
            if let Some(state) = app.try_state::<AppState>() {
                state.close();
            }
            // Android calls it a crash when what is still at work in other
            // threads meets what a tidy end has taken down already.
            #[cfg(target_os = "android")]
            unsafe {
                libc::_exit(0)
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
        Said::Link { link } => desktop::link(app, &link),
        #[cfg(target_os = "android")]
        Said::File { file } => desktop::file(app, file),
        #[cfg(target_os = "android")]
        Said::Shared { letter, files } => desktop::shared(app, letter, files),
        // iOS gives a copy, not something to read (`RunEvent::Opened`).
        #[cfg(target_os = "ios")]
        Said::File { .. } | Said::Shared { .. } => {}
        Said::Push { to, why } => push::came(app, to, why),
    }
}

/// The interface of the mailbox has loaded, so somebody is signed in. Once
/// there is mail to be told of, and they have seen it, the phone asks them
/// whether Envelope may tell them.
pub fn in_use(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut wait = Duration::from_secs(3);
        while wait < Duration::from_secs(900) {
            tokio::time::sleep(wait).await;
            let state = app.state::<AppState>();
            if windows::in_front(&app) && state.cloud().has_mailbox().await {
                return push::begin(&app).await;
            }
            wait *= 2;
        }
    });
}

/// The page to sign in shows.
pub fn waits(app: &AppHandle) {
    push::end(app);
}

/// The texts of the notifications are in another language now.
pub fn relabel(app: &AppHandle) {
    // The words that the menus of a computer have for them.
    let named = [
        ("mail", "native.menu.mail", "Mail"),
        ("calendar", "native.menu.calendar", "Calendar"),
        ("tasks", "native.menu.tasks", "To Do"),
        ("envelope", "", "Envelope"),
    ]
    .map(|(id, key, english)| (id, strings::get(key, english)));
    let sorts = named.each_ref().map(|(id, name)| Sort { id, name });
    phone(app).sorts(&sorts);
    #[cfg(target_os = "ios")]
    phone(app).words(&strings::of_notifications());
}
