//! The Envelope desktop shell: wires the engine to the web UI.

mod autostart;
mod badge;
mod commands;
mod crypto;
mod desktop;
mod main_window;
mod notify;
mod protocol;
mod single_instance;
mod strings;
mod tray;
mod windows;

use envelope_core::model::EngineEvent;
use envelope_core::{Engine, EventSink, Paths};
use tauri::{AppHandle, Emitter, Manager};

pub struct AppState {
    pub engine: Engine,
    pub ai_runs: parking_lot::Mutex<std::collections::HashMap<String, tokio::task::AbortHandle>>,
}

struct TauriSink {
    app: AppHandle,
}

impl EventSink for TauriSink {
    fn emit(&self, event: EngineEvent) {
        if let EngineEvent::NewMail {
            account_id,
            threads,
        } = &event
        {
            notify::new_mail(&self.app, *account_id, threads);
        }
        if let EngineEvent::Reminder {
            event_id,
            title,
            start,
            location,
        } = &event
        {
            notify::reminder(&self.app, *event_id, title, *start, location.as_deref());
        }
        if let EngineEvent::SendFailed {
            error,
            retrying: false,
            ..
        } = &event
        {
            notify::send_failed(&self.app, error);
        }
        if matches!(
            event,
            EngineEvent::FoldersChanged { .. }
                | EngineEvent::MailChanged { .. }
                | EngineEvent::AccountsChanged
        ) {
            badge::refresh(&self.app);
        }
        if let EngineEvent::FollowUpDue { thread_id, subject } = &event
            && !subject.is_empty()
        {
            notify::follow_up(&self.app, *thread_id, subject);
        }
        if let EngineEvent::TaskDue {
            task_id,
            title,
            due_at,
        } = &event
        {
            notify::task_due(&self.app, *task_id, title, *due_at);
        }
        let _ = self.app.emit("engine", &event);
    }
}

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

pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("ENVELOPE_LOG")
                .unwrap_or_else(|_| "warn,envelope_core=info,envelope=info".into()),
        )
        .init();

    // WebKitGTK's DMA-BUF renderer is broken on the NVIDIA proprietary driver.
    if std::path::Path::new("/proc/driver/nvidia/version").exists()
        && std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none()
    {
        // SAFETY: set before any other thread is started.
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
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
            let engine = tauri::async_runtime::block_on(async {
                Engine::start(
                    Paths::standard(),
                    TauriSink {
                        app: handle.clone(),
                    },
                )
            })?;
            let in_tray = std::env::args().any(|a| a == "--minimized") && tray::available();
            app.manage(AppState {
                engine,
                ai_runs: Default::default(),
            });
            // The texts of the tray menu and notifications, from the last time.
            strings::load();
            main_window::start(app.handle(), in_tray)?;
            let args: Vec<String> = std::env::args().collect();
            let cwd = std::env::current_dir().unwrap_or_default();
            handle_args(app.handle(), &args, &cwd);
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
            tauri::WindowEvent::Destroyed => {
                windows::closed(window);
                if window.label() == "main" {
                    main_window::destroyed(window.app_handle());
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_ready,
            commands::main_restored,
            commands::main_release,
            commands::app_info,
            commands::newer_release,
            commands::accounts,
            commands::discover,
            commands::accounts_elsewhere,
            commands::account_verify,
            commands::contacts_export,
            commands::contacts_duplicates,
            commands::folder_import,
            commands::folder_export,
            commands::folder_export_cancel,
            commands::message_save,
            commands::contacts_merge,
            commands::account_add_password,
            commands::account_add_exchange,
            commands::account_add_oauth,
            commands::account_update,
            commands::account_remove,
            commands::accounts_reorder,
            commands::oauth_client_get,
            commands::oauth_client_set,
            commands::sync_now,
            commands::folders,
            commands::threads,
            commands::thread,
            commands::message,
            commands::load_bodies,
            commands::set_flags,
            commands::thread_refs,
            commands::mark_read,
            commands::set_follow_up,
            commands::folder_create,
            commands::folder_rename,
            commands::folder_move,
            commands::folder_delete,
            commands::folder_color,
            commands::folder_empty,
            commands::rule_matches,
            commands::rule_apply,
            commands::rule_undo,
            commands::sender_threads,
            commands::move_threads,
            commands::move_messages,
            commands::undo,
            commands::delete_forever,
            commands::delete_messages_forever,
            commands::snooze,
            commands::mute_threads,
            commands::set_label,
            commands::label_messages,
            commands::message_source,
            commands::unsubscribe,
            commands::drafts,
            commands::draft,
            commands::save_draft,
            commands::delete_draft,
            commands::draft_for_message,
            commands::compose_reply,
            commands::send,
            commands::cancel_send,
            commands::retry_send,
            commands::outbox,
            commands::suggest_contacts,
            commands::identities,
            commands::identity_save,
            commands::identity_delete,
            commands::birthdays,
            commands::subscriptions,
            commands::archive_from_inbox,
            commands::vips,
            commands::vip_set,
            commands::file_info,
            commands::stash_file,
            commands::attachment_open,
            commands::attachment_save,
            commands::attachments_save_all,
            commands::reveal_path,
            commands::open_url,
            commands::free_busy,
            commands::auto_reply_get,
            commands::auto_reply_set,
            commands::file_open,
            commands::file_import_events,
            commands::file_import_contacts,
            commands::file_part_open,
            commands::file_part_save,
            commands::settings_get,
            commands::settings_set,
            commands::set_decorations,
            commands::ai_config,
            commands::ai_set_config,
            commands::ai_presets,
            commands::ai_models,
            commands::ai_test,
            commands::ai_run,
            commands::ai_cancel,
            commands::calendars,
            commands::calendar_set_visible,
            commands::calendar_set_color,
            commands::calendar_subscribe,
            commands::calendar_refresh,
            commands::calendar_unsubscribe,
            commands::occurrences,
            commands::event_detail,
            commands::event_create,
            commands::event_update,
            commands::event_move,
            commands::event_delete,
            commands::event_respond,
            commands::invite_info,
            commands::invite_respond,
            commands::invite_propose,
            commands::proposal_info,
            commands::proposal_accept,
            commands::proposal_decline,
            commands::contact_books,
            commands::contacts_list,
            commands::contact_get,
            commands::contact_save,
            commands::contact_delete,
            commands::contact_groups,
            commands::contact_group_create,
            commands::contact_group_rename,
            commands::contact_group_delete,
            commands::contact_group_add,
            commands::contact_group_remove,
            commands::suggest_groups,
            commands::task_lists,
            commands::tasks_query,
            commands::tasks_due,
            commands::task_get,
            commands::task_subtasks,
            commands::task_create,
            commands::task_update,
            commands::task_complete,
            commands::task_reorder,
            commands::task_delete,
            commands::task_restore,
            commands::task_list_create,
            commands::task_list_rename,
            commands::task_list_delete,
            commands::tasks_clear_completed,
            commands::autostart_get,
            commands::autostart_set,
            commands::set_native_strings,
            commands::window_open,
            commands::window_focus,
            commands::window_hand_over,
            crypto::crypto_settings_get,
            crypto::crypto_settings_set,
            crypto::crypto_own_keys,
            crypto::crypto_generate_key,
            crypto::crypto_import_text,
            crypto::crypto_import_file,
            crypto::crypto_export_public,
            crypto::crypto_export_secret,
            crypto::crypto_export_file,
            crypto::crypto_delete_key,
            crypto::crypto_keys,
            crypto::crypto_set_verified,
            crypto::crypto_set_own_key,
            crypto::crypto_unlock,
            crypto::crypto_lock,
            crypto::crypto_compose_status,
            crypto::crypto_lookup,
            crypto::crypto_open,
            crypto::smime_certificates,
            crypto::smime_import_file,
            crypto::smime_export,
            crypto::smime_export_file,
            crypto::smime_delete,
        ])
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
                    state.engine.shutdown();
                }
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
