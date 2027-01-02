//! The Envelope shell: wires the mailbox, on the server of an Envelope
//! account, to the web UI, and both to the computer or the phone.

mod account;
mod badge;
mod cloud;
mod commands;
mod desktop;
mod here;
mod notify;
mod protocol;
#[cfg(any(desktop, target_os = "android"))]
mod release;
mod signals;
mod state;
mod strings;

// What only a computer has.
#[cfg(desktop)]
mod desk;
#[cfg(desktop)]
mod elsewhere;
#[cfg(desktop)]
mod launch;
#[cfg(desktop)]
mod main_window;
#[cfg(desktop)]
mod tray;
#[cfg(desktop)]
mod updates;
#[cfg(desktop)]
mod windows;

/// What each system does in its own way, by the same names.
#[cfg(target_os = "linux")]
#[path = "linux/mod.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "mac/mod.rs"]
mod system;
#[cfg(mobile)]
#[path = "phone/mod.rs"]
mod system;
#[cfg(target_os = "android")]
use system::updates;
/// A phone has one window, of its own kind.
#[cfg(mobile)]
use system::{main_window, windows};

#[cfg(desktop)]
use launch::Instance;
#[cfg(desktop)]
use state::AppState;
#[cfg(desktop)]
use tauri::Manager;
use tauri::ipc::Invoke;

/// The commands of the shell itself (those of the engine: [`commands::call`]).
fn shell_commands(invoke: Invoke) -> bool {
    let handler: fn(Invoke) -> bool = tauri::generate_handler![
        commands::app_ready,
        #[cfg(desktop)]
        desk::main_restored,
        #[cfg(desktop)]
        desk::main_release,
        commands::app_info,
        #[cfg(any(desktop, target_os = "android"))]
        commands::newer_release,
        #[cfg(any(desktop, target_os = "android"))]
        commands::release_install,
        #[cfg(desktop)]
        desk::restart,
        #[cfg(target_os = "android")]
        commands::restart,
        #[cfg(desktop)]
        desk::autostart_get,
        #[cfg(desktop)]
        desk::autostart_set,
        #[cfg(target_os = "macos")]
        system::desktop::mail_links_get,
        #[cfg(target_os = "macos")]
        system::desktop::mail_links_take,
        commands::set_native_strings,
        #[cfg(desktop)]
        desk::accounts_elsewhere,
        commands::account_add_oauth,
        #[cfg(desktop)]
        commands::stash_file,
        #[cfg(mobile)]
        system::files::file_begin,
        #[cfg(mobile)]
        system::files::file_piece,
        #[cfg(mobile)]
        system::files::file_place,
        #[cfg(mobile)]
        system::files::file_keep,
        #[cfg(mobile)]
        system::push::push_state,
        #[cfg(mobile)]
        system::push::push_enable,
        #[cfg(mobile)]
        system::push::push_disable,
        commands::attachment_open,
        commands::file_part_open,
        #[cfg(desktop)]
        desk::reveal_path,
        commands::open_url,
        #[cfg(desktop)]
        desk::set_decorations,
        #[cfg(desktop)]
        desk::window_open,
        #[cfg(desktop)]
        desk::window_focus,
        #[cfg(desktop)]
        desk::window_hand_over,
        commands::ai_run,
        commands::ai_cancel,
        account::account_state,
        account::account_sign_in,
        #[cfg(target_os = "android")]
        account::account_came_back,
        account::account_sign_in_cancel,
        account::account_sign_out,
        account::account_request,
        account::setting_here,
        account::upload_cancel,
        account::page_shown,
        account::page_reload,
    ];
    handler(invoke)
}

/// What the interface asks: of the engine, or of the shell.
fn answer(invoke: Invoke) -> bool {
    if invoke.message.command() == "call" {
        commands::call(invoke);
        return true;
    }
    shell_commands(invoke)
}

/// A phone begins with `system::run`.
#[cfg(desktop)]
pub fn run() {
    // For people, and for the Envelope that is about to make place for this
    // one (updates.rs).
    if std::env::args()
        .nth(1)
        .is_some_and(|arg| arg == "--version")
    {
        println!("Envelope {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("ENVELOPE_LOG")
                .unwrap_or_else(|_| "warn,envelope_client=info,envelope=info".into()),
        )
        .init();
    #[cfg(target_os = "macos")]
    if updates::watcher::is_it() {
        return;
    }
    tracing::info!("Envelope {}", env!("CARGO_PKG_VERSION"));

    system::begin();

    // A second launch hands its arguments to the running Envelope and ends
    // here, before anything of it is on screen.
    let instance = match tauri::async_runtime::block_on(system::instance::claim()) {
        Ok(Instance::HandedOver) => return,
        Ok(instance) => instance,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    if updates::makes_place() {
        return;
    }

    let result = system::build(tauri::Builder::default())
        // Size and position of the main window are restored each time it is
        // made (main_window.rs), which shows it once its interface has loaded.
        // Windows of their own keep one size per kind instead (windows.rs).
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(system::kept_of_the_window())
                .with_filter(|label| label == "main")
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol("att", protocol::handle)
        .setup(move |app| {
            let handle = app.handle().clone();
            let state = tauri::async_runtime::block_on(async { AppState::start(handle, None) })?;
            app.manage(state);
            // The texts of the menus and notifications, from the last time.
            strings::load();
            let app = app.handle();
            system::starting(app);
            let in_tray = system::starts_hidden() && tray::available();
            main_window::start(app, in_tray)?;
            let args: Vec<String> = std::env::args().collect();
            launch::take(app, &args, &system::started_in());
            if let Instance::First(mut launches) = instance {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    while let Some(launch) = launches.recv().await {
                        let handle = app.clone();
                        let _ = app.run_on_main_thread(move || {
                            main_window::show(&handle, launch.token);
                            launch::take(&handle, &launch.args, &launch.cwd);
                        });
                    }
                });
            }
            if let Err(e) = tray::create(app) {
                tracing::warn!("could not create the tray icon: {e}");
            }
            badge::start(app);
            updates::keep_up(app);
            system::started(app);
            Ok(())
        })
        .on_window_event(|window, event| match event {
            // With "keep running in the background", closing only hides the window.
            tauri::WindowEvent::CloseRequested { api, .. }
                if window.label() == "main" && tray::close_to_tray(window.app_handle()) =>
            {
                api.prevent_close();
                let _ = window.hide();
                main_window::hidden(window.app_handle());
            }
            tauri::WindowEvent::Resized(size) => windows::resized(window, *size),
            tauri::WindowEvent::Focused(focused) => {
                signals::focus_changed(window.app_handle());
                updates::focus_changed(*focused);
            }
            tauri::WindowEvent::Destroyed => {
                windows::closed(window);
                signals::focus_changed(window.app_handle());
                if window.label() == "main" {
                    main_window::destroyed(window.app_handle());
                }
            }
            _ => {}
        })
        .invoke_handler(answer)
        .build(tauri::generate_context!());
    match result {
        Ok(app) => app.run(|app, event| match event {
            // In the tray without a main window, Envelope runs on as the last
            // window of its own closes.
            tauri::RunEvent::ExitRequested { code, api, .. }
                if main_window::keeps_running(code) =>
            {
                api.prevent_exit();
            }
            tauri::RunEvent::Exit => {
                if let Some(state) = app.try_state::<AppState>() {
                    state.close();
                }
                system::ended();
                updates::runs();
                updates::start_again();
            }
            event => system::heard(app, &event),
        }),
        Err(e) => {
            eprintln!("Envelope failed to start: {e}");
            std::process::exit(1);
        }
    }
}
