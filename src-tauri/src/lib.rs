//! The Envelope desktop shell: wires the mailbox, on the server of an Envelope
//! account, to the web UI, and both to the desktop.

mod account;
mod appimage;
mod autostart;
mod badge;
mod cloud;
mod commands;
mod desktop;
#[cfg(target_os = "linux")]
mod drawing;
mod elsewhere;
mod here;
mod main_window;
mod notify;
mod protocol;
mod signals;
mod single_instance;
mod state;
mod strings;
mod tray;
mod updates;
mod windows;

use state::AppState;
use tauri::ipc::Invoke;
use tauri::{AppHandle, Manager};

/// Handles `mailto:` and `webcal:` links, `--compose` and message or calendar
/// files passed on the command line.
fn handle_args(app: &AppHandle, args: &[String], cwd: &std::path::Path) {
    for arg in args.iter().skip(1) {
        if arg.starts_with("mailto:") {
            main_window::deliver(app, "mailto", arg);
        } else if arg.starts_with("webcal:") || arg.starts_with("webcals:") {
            main_window::deliver(app, "webcal", arg);
        } else if arg == "--compose" {
            main_window::deliver(app, "mailto", "mailto:");
        } else if let Some(path) = file_arg(arg, cwd) {
            main_window::deliver(app, "open-file", path.to_string_lossy());
        }
    }
}

/// A file named on the command line, as a path or a `file:` URL.
fn file_arg(arg: &str, cwd: &std::path::Path) -> Option<std::path::PathBuf> {
    if arg.starts_with('-') {
        return None;
    }
    let path = if arg.starts_with("file:") {
        url::Url::parse(arg).ok()?.to_file_path().ok()?
    } else {
        std::path::PathBuf::from(arg)
    };
    let path = if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    };
    path.is_file().then_some(path)
}

/// The commands of the shell itself (those of the engine: [`commands::call`]).
fn shell_commands(invoke: Invoke) -> bool {
    let handler: fn(Invoke) -> bool = tauri::generate_handler![
        commands::app_ready,
        commands::main_restored,
        commands::main_release,
        commands::app_info,
        commands::newer_release,
        commands::release_install,
        commands::restart,
        commands::autostart_get,
        commands::autostart_set,
        commands::set_native_strings,
        commands::accounts_elsewhere,
        commands::account_add_oauth,
        commands::stash_file,
        commands::attachment_open,
        commands::file_part_open,
        commands::reveal_path,
        commands::open_url,
        commands::set_decorations,
        commands::window_open,
        commands::window_focus,
        commands::window_hand_over,
        commands::ai_run,
        commands::ai_cancel,
        account::account_state,
        account::account_sign_in,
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
    tracing::info!("Envelope {}", env!("CARGO_PKG_VERSION"));

    #[cfg(target_os = "linux")]
    {
        // The desktop finds the menu entry of a window, and with it the icon,
        // by this name.
        gtk::glib::set_prgname(Some(appimage::ID));
        gtk::glib::set_application_name("Envelope");
        drawing::choose(&here::Paths::standard());
    }

    // A second launch hands its arguments to the running Envelope and ends
    // here, before GTK starts.
    let instance = match tauri::async_runtime::block_on(single_instance::claim()) {
        Ok(single_instance::Instance::HandedOver) => return,
        Ok(instance) => instance,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    if updates::makes_place() {
        return;
    }

    let result = tauri::Builder::default()
        // Size and position of the main window are restored each time it is
        // made (main_window.rs), which shows it once its interface has loaded;
        // its title bar follows the setting. Windows of their own keep one
        // size per kind instead (windows.rs).
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::all()
                        - tauri_plugin_window_state::StateFlags::VISIBLE
                        - tauri_plugin_window_state::StateFlags::DECORATIONS,
                )
                .with_filter(|label| label == "main")
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol("att", protocol::handle)
        .setup(move |app| {
            let handle = app.handle().clone();
            let state = tauri::async_runtime::block_on(async { AppState::start(handle) })?;
            let in_tray = std::env::args().any(|a| a == "--minimized") && tray::available();
            app.manage(state);
            // The texts of the tray menu and notifications, from the last time.
            strings::load();
            main_window::start(app.handle(), in_tray)?;
            let args: Vec<String> = std::env::args().collect();
            handle_args(app.handle(), &args, &appimage::started_in());
            if let single_instance::Instance::First { bus, mut launches } = instance {
                badge::set_bus(bus.clone());
                let app = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    // Holds the name while Envelope runs.
                    let _bus = bus;
                    while let Some(launch) = launches.recv().await {
                        let handle = app.clone();
                        let _ = app.run_on_main_thread(move || {
                            main_window::show(&handle, launch.token);
                            handle_args(&handle, &launch.args, &launch.cwd);
                        });
                    }
                });
            }
            if let Err(e) = tray::create(app.handle()) {
                tracing::warn!("could not create the tray icon: {e}");
            }
            badge::start(app.handle());
            updates::keep_up(app.handle());
            tauri::async_runtime::spawn_blocking(|| {
                appimage::join_menu();
                autostart::refresh();
            });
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
        .invoke_handler(|invoke| {
            if invoke.message.command() == "call" {
                commands::call(invoke);
                return true;
            }
            shell_commands(invoke)
        })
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
                #[cfg(target_os = "linux")]
                drawing::works();
                updates::runs();
                updates::start_again();
            }
            _ => {}
        }),
        Err(e) => {
            eprintln!("Envelope failed to start: {e}");
            std::process::exit(1);
        }
    }
}

/// WebKitGTK ships with spell checking off; turn it on for the user's languages.
#[cfg(target_os = "linux")]
pub(crate) fn enable_spell_checking(window: &tauri::WebviewWindow) {
    let languages = spell_languages();
    let _ = window.with_webview(move |webview| {
        use webkit2gtk::{WebContextExt, WebViewExt};
        if let Some(context) = webview.inner().context() {
            context.set_spell_checking_enabled(true);
            let refs: Vec<&str> = languages.iter().map(String::as_str).collect();
            context.set_spell_checking_languages(&refs);
        }
    });
}

/// Dictionary names (`tr_TR`, `en_US`, …) from the locale environment, English last.
#[cfg(target_os = "linux")]
fn spell_languages() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |tag: &str| {
        let tag = tag.split(['.', '@']).next().unwrap_or("").trim();
        if !tag.is_empty() && tag != "C" && tag != "POSIX" && !out.iter().any(|t| t == tag) {
            out.push(tag.to_string());
        }
    };
    if let Ok(list) = std::env::var("LANGUAGE") {
        list.split(':').for_each(&mut push);
    }
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(v) = std::env::var(var) {
            push(&v);
        }
    }
    push("en_US");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn finds_files_named_on_the_command_line() {
        let dir = std::env::temp_dir().join(format!("envelope-args-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub dir")).unwrap();
        let file = dir.join("sub dir").join("invite.ics");
        std::fs::write(&file, "BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n").unwrap();

        assert_eq!(file_arg("sub dir/invite.ics", &dir), Some(file.clone()));
        assert_eq!(
            file_arg(file.to_str().unwrap(), Path::new("/")),
            Some(file.clone())
        );
        let url = url::Url::from_file_path(&file).unwrap().to_string();
        assert!(url.contains("sub%20dir"), "{url}");
        assert_eq!(file_arg(&url, Path::new("/")), Some(file.clone()));
        assert_eq!(file_arg("--minimized", &dir), None);
        assert_eq!(file_arg("missing.eml", &dir), None);
        assert_eq!(file_arg("sub dir", &dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
