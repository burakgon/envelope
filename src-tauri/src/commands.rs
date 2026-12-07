//! IPC commands called by the UI.

use envelope_core::birthdays::Birthday;
use envelope_core::mail_api::FollowUpChange;
use envelope_core::mail_api::{MarkedRead, ThreadRef};
use envelope_core::model::*;
use envelope_core::oauth::{ClientConfig, Provider};
use envelope_core::rules::{MailRule, RuleMatches, RuleUndo};
use envelope_core::subscriptions::Subscription;
use envelope_core::vip::Vip;
use envelope_core::{AccountPatch, UndoToken};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::AppState;

/// Error returned to the UI.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CmdError {
    pub message: String,
    pub kind: &'static str,
}

impl From<envelope_core::Error> for CmdError {
    fn from(e: envelope_core::Error) -> Self {
        use envelope_core::Error as E;
        let kind = match &e {
            E::Auth(_) => "auth",
            E::NotFound(_) => "notFound",
            E::Invalid(_) => "invalid",
            E::Locked(_) => "locked",
            E::BadPassword => "badPassword",
            E::BadPassphrase => "badPassphrase",
            E::Network(_) => "network",
            E::Imap(i) if i.is_auth() => "auth",
            E::Imap(i) if i.is_transient() => "network",
            _ => "error",
        };
        CmdError {
            message: user_message(&e),
            kind,
        }
    }
}

/// The error as shown to people: sentences written for them as they are,
/// short technical details with a readable label.
fn user_message(e: &envelope_core::Error) -> String {
    use envelope_core::Error as E;
    match e {
        E::NotFound(m) | E::Network(m) if m.ends_with('.') && m.contains(' ') => m.clone(),
        E::NotFound(m) => format!("Not found: {m}"),
        E::Network(m) => format!("Network error: {m}"),
        other => other.to_string(),
    }
}

impl From<String> for CmdError {
    fn from(message: String) -> Self {
        CmdError {
            message,
            kind: "error",
        }
    }
}

type R<T> = Result<T, CmdError>;

/// The interface of a window has loaded. A window of its own (a conversation, a message being
/// written) shows; the main window shows when it was asked to, and its interface gets what was
/// asked of it meanwhile (see main_window.rs).
#[tauri::command]
pub fn app_ready(app: AppHandle, window: tauri::WebviewWindow) -> Vec<crate::main_window::Pending> {
    tracing::debug!("interface ready");
    if window.label() != "main" {
        let _ = window.show();
        let _ = window.set_focus();
        return Vec::new();
    }
    crate::main_window::ready(&app)
}

/// What the main window showed when the last one was let go of, for a new one to show again.
#[tauri::command]
pub fn main_restored() -> Option<serde_json::Value> {
    crate::main_window::restored()
}

/// The interface of the hidden main window answers `release`: it can go, and this is what it
/// showed. False when the window stays (shown again meanwhile).
#[tauri::command]
pub fn main_release(app: AppHandle, ask: u64, view: serde_json::Value) -> bool {
    crate::main_window::release(&app, ask, view)
}

#[tauri::command]
pub fn autostart_get() -> bool {
    crate::autostart::is_enabled()
}

#[tauri::command]
pub async fn autostart_set(enabled: bool) -> R<()> {
    crate::autostart::set(enabled).map_err(CmdError::from)
}

/// Translations for notifications and the tray menu, in the interface language.
#[tauri::command]
pub fn set_native_strings(app: AppHandle, strings: std::collections::HashMap<String, String>) {
    crate::strings::remember(strings);
    crate::tray::relabel(&app);
}

#[tauri::command]
pub fn app_info(state: State<'_, AppState>) -> serde_json::Value {
    serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "trayAvailable": crate::tray::available(),
        "dataDir": state.engine.paths.data,
        "googleConfigured": !state.engine.oauth_client(Provider::Google).map(|c| c.client_id).unwrap_or_default().is_empty(),
        "microsoftConfigured": !state.engine.oauth_client(Provider::Microsoft).map(|c| c.client_id).unwrap_or_default().is_empty(),
    })
}

/// How to answer for the latest release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Look {
    /// Ask GitHub now (the person asked).
    Now,
    /// What was found within the last half day, else ask: a main window made anew looks as it
    /// starts, which needs no new answer.
    Kept,
    /// Only what was found, without asking.
    Known,
}

/// The latest release when it is newer than this build.
#[tauri::command]
pub async fn newer_release(look: Look) -> R<Option<envelope_core::updates::Release>> {
    type Found = Option<(std::time::Instant, Option<envelope_core::updates::Release>)>;
    static FOUND: parking_lot::Mutex<Found> = parking_lot::Mutex::new(None);
    const KEPT: std::time::Duration = std::time::Duration::from_secs(12 * 60 * 60);
    match (&*FOUND.lock(), look) {
        (Some((_, release)), Look::Known) => return Ok(release.clone()),
        (None, Look::Known) => return Ok(None),
        (Some((at, release)), Look::Kept) if at.elapsed() < KEPT => return Ok(release.clone()),
        _ => {}
    }
    let release = envelope_core::updates::newer_release(env!("CARGO_PKG_VERSION")).await?;
    *FOUND.lock() = Some((std::time::Instant::now(), release.clone()));
    Ok(release)
}

// ----- accounts ---------------------------------------------------------------

#[tauri::command]
pub fn accounts(state: State<'_, AppState>) -> R<Vec<Account>> {
    Ok(state.engine.accounts()?)
}

#[tauri::command]
pub async fn discover(email: String) -> R<Discovery> {
    Ok(envelope_core::providers::discover(&email).await)
}

#[tauri::command]
pub async fn folder_import(
    state: State<'_, AppState>,
    id: i64,
    paths: Vec<String>,
) -> R<envelope_core::import::mailbox::MessagesImported> {
    let paths: Vec<std::path::PathBuf> = paths.into_iter().map(Into::into).collect();
    Ok(state.engine.import_messages(id, &paths).await?)
}

#[tauri::command]
pub async fn folder_export(
    state: State<'_, AppState>,
    id: i64,
    path: String,
) -> R<envelope_core::export::MessagesExported> {
    Ok(state
        .engine
        .export_messages(id, std::path::Path::new(&path))
        .await?)
}

#[tauri::command]
pub async fn folder_export_cancel(state: State<'_, AppState>, id: i64) -> R<()> {
    state.engine.cancel_export(id);
    Ok(())
}

#[tauri::command]
pub async fn message_save(state: State<'_, AppState>, id: i64, path: String) -> R<()> {
    Ok(state
        .engine
        .save_message(id, std::path::Path::new(&path))
        .await?)
}

#[tauri::command]
pub async fn contacts_duplicates(
    state: State<'_, AppState>,
) -> R<Vec<Vec<envelope_core::contacts::ContactSummary>>> {
    Ok(state.engine.contact_duplicates().await?)
}

#[tauri::command]
pub async fn contacts_merge(state: State<'_, AppState>, ids: Vec<i64>) -> R<usize> {
    Ok(state.engine.merge_contacts(ids).await?)
}

#[tauri::command]
pub async fn contacts_export(
    state: State<'_, AppState>,
    book_id: Option<i64>,
    path: String,
) -> R<usize> {
    Ok(state
        .engine
        .export_contacts(book_id, std::path::Path::new(&path))
        .await?)
}

#[tauri::command]
pub async fn account_verify(
    state: State<'_, AppState>,
    id: i64,
    config: envelope_core::model::AccountConfig,
    password: Option<String>,
) -> R<()> {
    Ok(state
        .engine
        .verify_account_settings(id, &config, password)
        .await?)
}

#[tauri::command]
pub async fn accounts_elsewhere(
    state: State<'_, AppState>,
) -> R<Vec<envelope_core::import::FoundAccount>> {
    Ok(state.engine.accounts_elsewhere()?)
}

#[tauri::command]
pub async fn account_add_password(state: State<'_, AppState>, input: NewAccount) -> R<Account> {
    Ok(state.engine.add_password_account(input).await?)
}

/// Adds an on-premises Exchange account (Autodiscover when `ews_url` is
/// empty).
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn account_add_exchange(
    state: State<'_, AppState>,
    email: String,
    name: String,
    password: String,
    ews_url: Option<String>,
    username: Option<String>,
    accept_invalid_certs: Option<bool>,
    auth: Option<ExchangeAuth>,
) -> R<Account> {
    let input = NewExchangeAccount {
        email,
        name,
        password,
        ews_url,
        username,
        accept_invalid_certs: accept_invalid_certs.unwrap_or(false),
        auth: auth.unwrap_or_default(),
    };
    Ok(state.engine.add_exchange_account(input).await?)
}

#[tauri::command]
pub async fn account_add_oauth(
    app: AppHandle,
    state: State<'_, AppState>,
    provider: Provider,
    login_hint: Option<String>,
) -> R<Account> {
    let opener = app.clone();
    let account = state
        .engine
        .add_oauth_account(provider, login_hint, move |url| {
            crate::desktop::open_link(&opener, &url).map_err(envelope_core::Error::Other)
        })
        .await?;
    // Bring Envelope back to the front after the browser round trip.
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_focus();
    }
    Ok(account)
}

#[tauri::command]
pub async fn account_update(
    state: State<'_, AppState>,
    id: i64,
    patch: AccountPatch,
) -> R<Account> {
    Ok(state.engine.update_account(id, patch).await?)
}

#[tauri::command]
pub async fn account_remove(state: State<'_, AppState>, id: i64) -> R<()> {
    Ok(state.engine.remove_account(id).await?)
}

#[tauri::command]
pub fn accounts_reorder(state: State<'_, AppState>, ids: Vec<i64>) -> R<()> {
    Ok(state.engine.reorder_accounts(&ids)?)
}

#[tauri::command]
pub fn oauth_client_get(state: State<'_, AppState>, provider: Provider) -> R<ClientConfig> {
    Ok(state.engine.oauth_client(provider)?)
}

#[tauri::command]
pub fn oauth_client_set(
    state: State<'_, AppState>,
    provider: Provider,
    client: ClientConfig,
) -> R<()> {
    Ok(state.engine.set_oauth_client(provider, client)?)
}

#[tauri::command]
pub fn sync_now(state: State<'_, AppState>, account_id: Option<i64>) {
    state.engine.sync_now(account_id);
}

// ----- mail ---------------------------------------------------------------------

#[tauri::command]
pub fn folders(state: State<'_, AppState>) -> R<Vec<Folder>> {
    Ok(state.engine.folders()?)
}

#[tauri::command]
pub fn threads(state: State<'_, AppState>, query: ThreadQuery) -> R<ThreadPage> {
    Ok(state.engine.threads(&query)?)
}

#[tauri::command]
pub fn thread(state: State<'_, AppState>, id: i64) -> R<ThreadDetail> {
    Ok(state.engine.thread(id)?)
}

#[tauri::command]
pub fn message(state: State<'_, AppState>, id: i64) -> R<ThreadDetail> {
    Ok(state.engine.message(id)?)
}

#[tauri::command]
pub async fn load_bodies(state: State<'_, AppState>, ids: Vec<i64>) -> R<Vec<MessageView>> {
    Ok(state.engine.load_bodies(ids).await?)
}

#[tauri::command]
pub fn set_flags(
    state: State<'_, AppState>,
    thread_ids: Vec<i64>,
    message_ids: Vec<i64>,
    change: FlagChange,
) -> R<()> {
    Ok(state.engine.set_flags(&thread_ids, &message_ids, &change)?)
}

/// `messages`: the list shows messages one by one, and its rows are them.
#[tauri::command]
pub fn thread_refs(
    state: State<'_, AppState>,
    mailbox: Mailbox,
    filter: ListFilter,
    search: Option<String>,
    messages: Option<bool>,
) -> R<Vec<ThreadRef>> {
    Ok(state.engine.thread_refs(
        &mailbox,
        &filter,
        search.as_deref(),
        messages.unwrap_or(false),
    )?)
}

#[tauri::command]
pub fn mark_read(
    state: State<'_, AppState>,
    mailbox: Mailbox,
    filter: ListFilter,
    search: Option<String>,
    messages: Option<bool>,
) -> R<MarkedRead> {
    Ok(state.engine.mark_read(
        &mailbox,
        &filter,
        search.as_deref(),
        messages.unwrap_or(false),
    )?)
}

#[tauri::command]
pub fn set_follow_up(
    state: State<'_, AppState>,
    thread_ids: Vec<i64>,
    change: FollowUpChange,
) -> R<()> {
    Ok(state.engine.set_follow_up(&thread_ids, &change)?)
}

// ----- folders ------------------------------------------------------------------

#[tauri::command]
pub async fn folder_create(
    state: State<'_, AppState>,
    account_id: i64,
    parent_id: Option<i64>,
    name: String,
    label: bool,
    color: Option<String>,
) -> R<Folder> {
    Ok(state
        .engine
        .create_folder(account_id, parent_id, &name, label, color)
        .await?)
}

#[tauri::command]
pub async fn folder_rename(state: State<'_, AppState>, id: i64, name: String) -> R<()> {
    Ok(state.engine.rename_folder(id, &name).await?)
}

#[tauri::command]
pub async fn folder_move(state: State<'_, AppState>, id: i64, parent_id: Option<i64>) -> R<()> {
    Ok(state.engine.move_folder(id, parent_id).await?)
}

#[tauri::command]
pub async fn folder_delete(state: State<'_, AppState>, id: i64) -> R<()> {
    Ok(state.engine.delete_folder(id).await?)
}

#[tauri::command]
pub async fn folder_color(state: State<'_, AppState>, id: i64, color: Option<String>) -> R<()> {
    Ok(state.engine.set_folder_color(id, color).await?)
}

#[tauri::command]
pub fn folder_empty(state: State<'_, AppState>, id: i64) -> R<i64> {
    Ok(state.engine.empty_folder(id)?)
}

// ----- rules on existing mail -----------------------------------------------------

#[tauri::command]
pub fn rule_matches(state: State<'_, AppState>, rule: MailRule, limit: i64) -> R<RuleMatches> {
    Ok(state.engine.rule_matches(&rule, limit)?)
}

#[tauri::command]
pub fn rule_apply(state: State<'_, AppState>, rule: MailRule, thread_ids: Vec<i64>) -> R<RuleUndo> {
    Ok(state.engine.apply_rule(&rule, &thread_ids)?)
}

#[tauri::command]
pub fn rule_undo(state: State<'_, AppState>, undo: RuleUndo) -> R<()> {
    Ok(state.engine.undo_rule(&undo)?)
}

#[tauri::command]
pub fn sender_threads(state: State<'_, AppState>, email: String, limit: i64) -> R<RuleMatches> {
    Ok(state.engine.sender_threads(&email, limit)?)
}

#[tauri::command]
pub fn move_threads(
    state: State<'_, AppState>,
    thread_ids: Vec<i64>,
    source: Option<i64>,
    target: MoveTarget,
) -> R<UndoToken> {
    Ok(state.engine.move_threads(&thread_ids, source, &target)?)
}

#[tauri::command]
pub fn move_messages(
    state: State<'_, AppState>,
    message_ids: Vec<i64>,
    source: Option<i64>,
    target: MoveTarget,
) -> R<UndoToken> {
    Ok(state.engine.move_messages(&message_ids, source, &target)?)
}

#[tauri::command]
pub fn undo(state: State<'_, AppState>, token: UndoToken) -> R<()> {
    Ok(state.engine.undo(&token)?)
}

#[tauri::command]
pub fn delete_forever(state: State<'_, AppState>, thread_ids: Vec<i64>) -> R<()> {
    Ok(state.engine.delete_forever(&thread_ids)?)
}

#[tauri::command]
pub fn delete_messages_forever(state: State<'_, AppState>, message_ids: Vec<i64>) -> R<()> {
    Ok(state.engine.delete_messages_forever(&message_ids)?)
}

#[tauri::command]
pub fn mute_threads(
    state: State<'_, AppState>,
    thread_ids: Vec<i64>,
    muted: bool,
) -> R<Vec<UndoToken>> {
    Ok(state.engine.mute_threads(&thread_ids, muted)?)
}

#[tauri::command]
pub fn snooze(state: State<'_, AppState>, thread_ids: Vec<i64>, until: Option<i64>) -> R<()> {
    Ok(state.engine.snooze(&thread_ids, until)?)
}

#[tauri::command]
pub fn set_label(
    state: State<'_, AppState>,
    thread_ids: Vec<i64>,
    folder_id: i64,
    add: bool,
) -> R<()> {
    Ok(state.engine.set_label(&thread_ids, folder_id, add)?)
}

#[tauri::command]
pub fn label_messages(
    state: State<'_, AppState>,
    message_ids: Vec<i64>,
    folder_id: i64,
    add: bool,
) -> R<()> {
    Ok(state.engine.label_messages(&message_ids, folder_id, add)?)
}

#[tauri::command]
pub async fn message_source(state: State<'_, AppState>, id: i64) -> R<String> {
    Ok(state.engine.message_source(id).await?)
}

#[tauri::command]
pub async fn unsubscribe(app: AppHandle, state: State<'_, AppState>, message_id: i64) -> R<bool> {
    match state.engine.unsubscribe(message_id).await? {
        Some(url) => {
            crate::desktop::open_link(&app, &url).map_err(CmdError::from)?;
            Ok(false)
        }
        None => Ok(true),
    }
}

// ----- compose ------------------------------------------------------------------

#[tauri::command]
pub fn drafts(state: State<'_, AppState>) -> R<Vec<Draft>> {
    Ok(state.engine.drafts()?)
}

#[tauri::command]
pub fn draft(state: State<'_, AppState>, id: i64) -> R<Draft> {
    Ok(state.engine.draft(id)?)
}

#[tauri::command]
pub fn save_draft(
    state: State<'_, AppState>,
    id: Option<i64>,
    data: DraftInput,
    upload: bool,
) -> R<i64> {
    Ok(state.engine.save_draft(id, &data, upload)?)
}

#[tauri::command]
pub fn delete_draft(state: State<'_, AppState>, id: i64) -> R<()> {
    Ok(state.engine.delete_draft(id)?)
}

/// The draft to edit for a draft message: its local draft, or one made from it.
#[tauri::command]
pub async fn draft_for_message(state: State<'_, AppState>, message_id: i64) -> R<Draft> {
    Ok(state.engine.draft_for_message(message_id).await?)
}

/// `quote`: the header above the quoted original, in the interface language.
#[tauri::command]
pub fn compose_reply(
    state: State<'_, AppState>,
    message_id: i64,
    mode: String,
    quote: Option<QuoteText>,
) -> R<DraftInput> {
    Ok(state
        .engine
        .compose_reply(message_id, &mode, &quote.unwrap_or_default())?)
}

#[tauri::command]
pub async fn send(
    state: State<'_, AppState>,
    draft_id: Option<i64>,
    data: DraftInput,
    delay_ms: i64,
    send_at: Option<i64>,
) -> R<i64> {
    Ok(state
        .engine
        .send(draft_id, &data, delay_ms, send_at)
        .await?)
}

#[tauri::command]
pub fn cancel_send(state: State<'_, AppState>, outbox_id: i64) -> R<Option<i64>> {
    Ok(state.engine.cancel_send(outbox_id)?)
}

#[tauri::command]
pub fn retry_send(state: State<'_, AppState>, outbox_id: i64) -> R<()> {
    Ok(state.engine.retry_send(outbox_id)?)
}

#[tauri::command]
pub fn outbox(state: State<'_, AppState>) -> R<Vec<OutboxItem>> {
    Ok(state.engine.outbox()?)
}

#[tauri::command]
pub fn suggest_contacts(state: State<'_, AppState>, query: String) -> R<Vec<ContactSuggestion>> {
    Ok(state.engine.suggest_contacts(&query, 8)?)
}

#[tauri::command]
pub fn identities(state: State<'_, AppState>) -> R<Vec<Identity>> {
    Ok(state.engine.identities()?)
}

#[tauri::command]
pub fn identity_save(state: State<'_, AppState>, identity: Identity) -> R<i64> {
    Ok(state.engine.save_identity(&identity)?)
}

#[tauri::command]
pub fn identity_delete(state: State<'_, AppState>, id: i64) -> R<()> {
    Ok(state.engine.delete_identity(id)?)
}

#[tauri::command]
pub fn birthdays(state: State<'_, AppState>) -> R<Vec<Birthday>> {
    Ok(state.engine.birthdays()?)
}

#[tauri::command]
pub async fn subscriptions(state: State<'_, AppState>) -> R<Vec<Subscription>> {
    Ok(state.engine.subscriptions().await?)
}

#[tauri::command]
pub fn archive_from_inbox(state: State<'_, AppState>, thread_ids: Vec<i64>) -> R<Vec<UndoToken>> {
    Ok(state.engine.archive_from_inbox(&thread_ids)?)
}

#[tauri::command]
pub fn vips(state: State<'_, AppState>) -> R<Vec<Vip>> {
    Ok(state.engine.vips()?)
}

#[tauri::command]
pub fn vip_set(
    state: State<'_, AppState>,
    email: String,
    name: Option<String>,
    vip: bool,
) -> R<()> {
    Ok(state.engine.set_vip(&email, name.as_deref(), vip)?)
}

/// Metadata about a local file the user picked to attach.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    pub path: String,
    pub filename: String,
    pub mime_type: String,
    pub size: u64,
}

#[tauri::command]
pub fn file_info(paths: Vec<String>) -> R<Vec<FileInfo>> {
    let mut out = Vec::new();
    for p in paths {
        let meta = std::fs::metadata(&p).map_err(|e| CmdError::from(format!("{p}: {e}")))?;
        if !meta.is_file() {
            continue;
        }
        let path = std::path::Path::new(&p);
        out.push(FileInfo {
            filename: path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "file".into()),
            mime_type: mime_for(path),
            size: meta.len(),
            path: p,
        });
    }
    Ok(out)
}

fn mime_for(path: &std::path::Path) -> String {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "txt" | "md" => "text/plain",
        "html" | "htm" => "text/html",
        "csv" => "text/csv",
        "ics" => "text/calendar",
        "zip" => "application/zip",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "json" => "application/json",
        "eml" => "message/rfc822",
        _ => "application/octet-stream",
    }
    .to_string()
}

/// Writes clipboard/drag image data to a temporary file so it can be attached.
#[tauri::command]
pub fn stash_file(state: State<'_, AppState>, filename: String, data: Vec<u8>) -> R<FileInfo> {
    let dir = state.engine.paths.cache.join("compose").join(uuid_like());
    std::fs::create_dir_all(&dir).map_err(|e| CmdError::from(e.to_string()))?;
    let safe: String = filename
        .chars()
        .map(|c| if c == '/' || c == '\\' { '_' } else { c })
        .collect();
    let path = dir.join(if safe.is_empty() {
        "pasted".to_string()
    } else {
        safe
    });
    std::fs::write(&path, &data).map_err(|e| CmdError::from(e.to_string()))?;
    Ok(FileInfo {
        filename: path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default(),
        mime_type: mime_for(&path),
        size: data.len() as u64,
        path: path.to_string_lossy().to_string(),
    })
}

fn uuid_like() -> String {
    format!(
        "{:x}{:x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default(),
        std::process::id()
    )
}

// ----- attachments -----------------------------------------------------------------

#[tauri::command]
pub async fn attachment_open(app: AppHandle, state: State<'_, AppState>, id: i64) -> R<()> {
    let path = state.engine.attachment_file(id).await?;
    crate::desktop::open_path(&app, &path).map_err(CmdError::from)
}

#[tauri::command]
pub async fn attachment_save(state: State<'_, AppState>, id: i64, target: String) -> R<()> {
    let path = state.engine.attachment_file(id).await?;
    tokio::fs::copy(&path, &target)
        .await
        .map_err(|e| CmdError::from(format!("could not save: {e}")))?;
    Ok(())
}

/// Saves attachments into a folder, numbering names that are taken ("plan (2).pdf").
/// Returns the files written.
#[tauri::command]
pub async fn attachments_save_all(
    state: State<'_, AppState>,
    ids: Vec<i64>,
    dir: String,
) -> R<Vec<String>> {
    let dir = std::path::PathBuf::from(dir);
    let mut written = Vec::with_capacity(ids.len());
    for id in ids {
        let source = state.engine.attachment_file(id).await?;
        let name = source
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "attachment".into());
        let target = free_path(&dir, &name);
        tokio::fs::copy(&source, &target)
            .await
            .map_err(|e| CmdError::from(format!("could not save {name}: {e}")))?;
        written.push(target.to_string_lossy().into_owned());
    }
    Ok(written)
}

/// `dir/name`, or `dir/name (2)` and so on when that is taken.
fn free_path(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let path = std::path::Path::new(name);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| name.to_string());
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// Shows a file in the file manager.
#[tauri::command]
pub async fn reveal_path(app: AppHandle, path: String) -> R<()> {
    crate::desktop::reveal(&app, std::path::Path::new(&path))
        .await
        .map_err(CmdError::from)
}

/// Opens a link from the interface (one in a message, an event, a release
/// note) with the desktop's app for it: only web, mail and phone links.
#[tauri::command]
pub async fn open_url(app: AppHandle, url: String) -> R<()> {
    crate::desktop::open_link(&app, &url).map_err(CmdError::from)
}

// ----- free/busy -------------------------------------------------------------------

#[tauri::command]
pub async fn free_busy(
    state: State<'_, AppState>,
    calendar_id: i64,
    emails: Vec<String>,
    from: i64,
    to: i64,
) -> R<Vec<envelope_core::free_busy::Availability>> {
    Ok(state
        .engine
        .free_busy(calendar_id, emails, from, to)
        .await?)
}

// ----- automatic replies -----------------------------------------------------------

#[tauri::command]
pub async fn auto_reply_get(
    state: State<'_, AppState>,
    account_id: i64,
) -> R<envelope_core::auto_reply::AutoReplyInfo> {
    Ok(state.engine.auto_reply(account_id).await?)
}

#[tauri::command]
pub async fn auto_reply_set(
    state: State<'_, AppState>,
    account_id: i64,
    reply: envelope_core::auto_reply::AutoReply,
) -> R<()> {
    Ok(state.engine.set_auto_reply(account_id, reply).await?)
}

// ----- opened files ----------------------------------------------------------------

#[tauri::command]
pub async fn file_open(
    state: State<'_, AppState>,
    path: String,
) -> R<envelope_core::files::OpenedFile> {
    Ok(state.engine.open_file(std::path::Path::new(&path)).await?)
}

#[tauri::command]
pub async fn file_import_events(
    state: State<'_, AppState>,
    path: String,
    calendar_id: i64,
    uids: Option<Vec<String>>,
) -> R<envelope_core::files::ImportResult> {
    Ok(state
        .engine
        .import_calendar_file(std::path::Path::new(&path), calendar_id, uids)
        .await?)
}

#[tauri::command]
pub async fn file_import_contacts(
    state: State<'_, AppState>,
    path: String,
    book_id: i64,
    indices: Option<Vec<usize>>,
) -> R<envelope_core::files::ImportResult> {
    Ok(state
        .engine
        .import_contacts_file(std::path::Path::new(&path), book_id, indices)
        .await?)
}

#[tauri::command]
pub async fn file_part_open(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    part_id: String,
) -> R<()> {
    let file = state
        .engine
        .file_part(std::path::Path::new(&path), &part_id)
        .await?;
    crate::desktop::open_path(&app, &file).map_err(CmdError::from)
}

#[tauri::command]
pub async fn file_part_save(
    state: State<'_, AppState>,
    path: String,
    part_id: String,
    target: String,
) -> R<()> {
    let file = state
        .engine
        .file_part(std::path::Path::new(&path), &part_id)
        .await?;
    tokio::fs::copy(&file, &target)
        .await
        .map_err(|e| CmdError::from(format!("could not save: {e}")))?;
    Ok(())
}

// ----- settings -------------------------------------------------------------------

#[tauri::command]
pub fn settings_get(state: State<'_, AppState>) -> R<serde_json::Map<String, serde_json::Value>> {
    Ok(state.engine.settings()?)
}

/// Saves a setting; the other windows hear of it (`setting`) and follow.
#[tauri::command]
pub fn settings_set(
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    value: serde_json::Value,
) -> R<()> {
    state.engine.set_setting(&key, &value)?;
    let _ = app.emit("setting", serde_json::json!({ "key": key, "value": value }));
    Ok(())
}

#[tauri::command]
pub fn set_decorations(app: AppHandle, native: bool) {
    for w in app.webview_windows().values() {
        let _ = w.set_decorations(native);
    }
}

// ----- windows of their own -------------------------------------------------------

/// Opens a conversation or a draft (none: a new message) in a window of its own.
#[tauri::command]
pub async fn window_open(
    app: AppHandle,
    kind: crate::windows::Kind,
    id: Option<i64>,
    title: String,
) -> R<()> {
    crate::windows::open(&app, kind, id, &title).map_err(|e| CmdError::from(e.to_string()))
}

/// Brings forward the window of its own of a conversation or a draft; false without one.
#[tauri::command]
pub fn window_focus(app: AppHandle, kind: crate::windows::Kind, id: i64) -> bool {
    crate::windows::focus(&app, kind, id)
}

/// Gives the main window a toast for something done in a window of its own
/// that is closing (with what its button does); false when the main window is
/// not on screen to show it.
#[tauri::command]
pub fn window_hand_over(app: AppHandle, toast: serde_json::Value) -> bool {
    crate::windows::main_shown(&app) && app.emit_to("main", "hand-over", toast).is_ok()
}

// ----- AI -------------------------------------------------------------------------

use envelope_core::ai::{AiConfigView, AiEvent, AiModel, AiPresetView, AiSettings, AiTask};
use tauri::ipc::Channel;

#[tauri::command]
pub async fn ai_config(state: State<'_, AppState>) -> R<AiConfigView> {
    Ok(state.engine.ai_config().await?)
}

#[tauri::command]
pub async fn ai_set_config(
    state: State<'_, AppState>,
    settings: AiSettings,
    api_key: Option<String>,
) -> R<()> {
    Ok(state.engine.set_ai_config(settings, api_key).await?)
}

#[tauri::command]
pub fn ai_presets() -> Vec<AiPresetView> {
    envelope_core::Engine::ai_presets()
}

#[tauri::command]
pub async fn ai_models(
    state: State<'_, AppState>,
    settings: Option<AiSettings>,
    api_key: Option<String>,
) -> R<Vec<AiModel>> {
    Ok(state.engine.ai_models(settings, api_key).await?)
}

#[tauri::command]
pub async fn ai_test(
    state: State<'_, AppState>,
    settings: AiSettings,
    api_key: Option<String>,
) -> R<String> {
    Ok(state.engine.ai_test(settings, api_key).await?)
}

#[tauri::command]
pub async fn ai_run(
    state: State<'_, AppState>,
    run_id: String,
    task: AiTask,
    on_event: Channel<AiEvent>,
) -> R<String> {
    let engine = state.engine.clone();
    let handle = tauri::async_runtime::spawn(async move {
        engine
            .ai_run(task, move |e| {
                let _ = on_event.send(e);
            })
            .await
    });
    state
        .ai_runs
        .lock()
        .insert(run_id.clone(), handle.inner().abort_handle());
    let result = handle.await;
    state.ai_runs.lock().remove(&run_id);
    match result {
        Ok(r) => Ok(r?),
        Err(_) => Err(CmdError {
            message: "Cancelled".into(),
            kind: "cancelled",
        }),
    }
}

#[tauri::command]
pub fn ai_cancel(state: State<'_, AppState>, run_id: String) {
    if let Some(h) = state.ai_runs.lock().remove(&run_id) {
        h.abort();
    }
}

// ----- calendar ----------------------------------------------------------------------

use envelope_core::calendar::{
    CalendarView, EditScope, EventDetail, EventInput, InviteInfo, Occurrence, ProposalInfo,
};
use envelope_core::envelope_ical::{EventTime, PartStat};

#[tauri::command]
pub fn calendars(state: State<'_, AppState>) -> R<Vec<CalendarView>> {
    Ok(state.engine.calendars()?)
}

#[tauri::command]
pub fn calendar_set_visible(state: State<'_, AppState>, id: i64, visible: bool) -> R<()> {
    Ok(state.engine.set_calendar_visible(id, visible)?)
}

#[tauri::command]
pub async fn calendar_subscribe(
    state: State<'_, AppState>,
    url: String,
) -> R<envelope_core::calendar::CalendarView> {
    Ok(state.engine.subscribe_calendar(&url).await?)
}

#[tauri::command]
pub async fn calendar_refresh(state: State<'_, AppState>, id: i64) -> R<()> {
    Ok(state.engine.refresh_subscription(id).await?)
}

#[tauri::command]
pub fn calendar_unsubscribe(state: State<'_, AppState>, id: i64) -> R<()> {
    Ok(state.engine.unsubscribe_calendar(id)?)
}

#[tauri::command]
pub fn calendar_set_color(state: State<'_, AppState>, id: i64, color: String) -> R<()> {
    Ok(state.engine.set_calendar_color(id, &color)?)
}

#[tauri::command]
pub fn occurrences(state: State<'_, AppState>, from: i64, to: i64) -> R<Vec<Occurrence>> {
    Ok(state.engine.occurrences(from, to)?)
}

#[tauri::command]
pub fn event_detail(
    state: State<'_, AppState>,
    event_id: i64,
    recurrence_id: Option<EventTime>,
) -> R<EventDetail> {
    Ok(state.engine.event_detail(event_id, recurrence_id)?)
}

#[tauri::command]
pub async fn event_create(state: State<'_, AppState>, input: EventInput) -> R<i64> {
    Ok(state.engine.create_event(input).await?)
}

#[tauri::command]
pub async fn event_update(
    state: State<'_, AppState>,
    event_id: i64,
    recurrence_id: Option<EventTime>,
    scope: EditScope,
    input: EventInput,
) -> R<()> {
    Ok(state
        .engine
        .update_event(event_id, recurrence_id, scope, input)
        .await?)
}

#[tauri::command]
pub async fn event_move(
    state: State<'_, AppState>,
    event_id: i64,
    recurrence_id: Option<EventTime>,
    scope: EditScope,
    start: i64,
    end: i64,
) -> R<()> {
    Ok(state
        .engine
        .move_event(event_id, recurrence_id, scope, start, end)
        .await?)
}

#[tauri::command]
pub async fn event_delete(
    state: State<'_, AppState>,
    event_id: i64,
    recurrence_id: Option<EventTime>,
    scope: EditScope,
) -> R<()> {
    Ok(state
        .engine
        .delete_event(event_id, recurrence_id, scope)
        .await?)
}

#[tauri::command]
pub async fn event_respond(
    state: State<'_, AppState>,
    event_id: i64,
    status: PartStat,
    comment: Option<String>,
) -> R<()> {
    Ok(state
        .engine
        .respond_event(event_id, status, comment)
        .await?)
}

#[tauri::command]
pub async fn invite_info(state: State<'_, AppState>, message_id: i64) -> R<InviteInfo> {
    Ok(state.engine.invite_info(message_id).await?)
}

#[tauri::command]
pub async fn invite_respond(
    state: State<'_, AppState>,
    message_id: i64,
    status: PartStat,
    comment: Option<String>,
) -> R<()> {
    Ok(state
        .engine
        .respond_invite(message_id, status, comment)
        .await?)
}

#[tauri::command]
pub async fn invite_propose(
    state: State<'_, AppState>,
    message_id: i64,
    status: PartStat,
    start: i64,
    end: i64,
    comment: Option<String>,
) -> R<PartStat> {
    Ok(state
        .engine
        .propose_invite_time(message_id, status, start, end, comment)
        .await?)
}

#[tauri::command]
pub async fn proposal_info(state: State<'_, AppState>, message_id: i64) -> R<ProposalInfo> {
    Ok(state.engine.proposal_info(message_id).await?)
}

#[tauri::command]
pub async fn proposal_accept(state: State<'_, AppState>, message_id: i64) -> R<()> {
    Ok(state.engine.accept_proposal(message_id).await?)
}

#[tauri::command]
pub async fn proposal_decline(
    state: State<'_, AppState>,
    message_id: i64,
    comment: Option<String>,
) -> R<()> {
    Ok(state.engine.decline_proposal(message_id, comment).await?)
}

// ----- contacts ----------------------------------------------------------------------

use envelope_core::contacts::{ContactBook, ContactInput, ContactPage, ContactView};

#[tauri::command]
pub async fn contact_books(state: State<'_, AppState>) -> R<Vec<ContactBook>> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.contact_books())
        .await
        .map_err(|e| CmdError::from(e.to_string()))?
        .map_err(Into::into)
}

#[tauri::command]
pub async fn contacts_list(
    state: State<'_, AppState>,
    query: String,
    book_id: Option<i64>,
    offset: i64,
    limit: i64,
) -> R<ContactPage> {
    Ok(state
        .engine
        .contacts_list(&query, book_id, offset, limit)
        .await?)
}

#[tauri::command]
pub async fn contact_get(state: State<'_, AppState>, id: i64) -> R<ContactView> {
    Ok(state.engine.contact(id).await?)
}

#[tauri::command]
pub async fn contact_save(state: State<'_, AppState>, contact: ContactInput) -> R<i64> {
    Ok(state.engine.save_contact(contact).await?)
}

#[tauri::command]
pub async fn contact_delete(state: State<'_, AppState>, id: i64) -> R<()> {
    Ok(state.engine.delete_contact(id).await?)
}

use envelope_core::contacts::groups::{ContactGroup, GroupSuggestion};

#[tauri::command]
pub async fn contact_groups(state: State<'_, AppState>) -> R<Vec<ContactGroup>> {
    Ok(state.engine.contact_groups().await?)
}

#[tauri::command]
pub async fn contact_group_create(
    state: State<'_, AppState>,
    book_id: i64,
    name: String,
    contact_ids: Vec<i64>,
) -> R<i64> {
    Ok(state
        .engine
        .create_group(book_id, &name, contact_ids)
        .await?)
}

#[tauri::command]
pub async fn contact_group_rename(state: State<'_, AppState>, id: i64, name: String) -> R<()> {
    Ok(state.engine.rename_group(id, &name).await?)
}

#[tauri::command]
pub async fn contact_group_delete(state: State<'_, AppState>, id: i64) -> R<()> {
    Ok(state.engine.delete_group(id).await?)
}

#[tauri::command]
pub async fn contact_group_add(
    state: State<'_, AppState>,
    id: i64,
    contact_ids: Vec<i64>,
    emails: Vec<String>,
) -> R<usize> {
    Ok(state.engine.add_to_group(id, contact_ids, emails).await?)
}

#[tauri::command]
pub async fn contact_group_remove(
    state: State<'_, AppState>,
    id: i64,
    contact_ids: Vec<i64>,
    emails: Vec<String>,
) -> R<usize> {
    Ok(state
        .engine
        .remove_from_group(id, contact_ids, emails)
        .await?)
}

#[tauri::command]
pub fn suggest_groups(state: State<'_, AppState>, query: String) -> R<Vec<GroupSuggestion>> {
    Ok(state.engine.suggest_groups(&query, 4)?)
}

// ----- tasks ---------------------------------------------------------------------------

use envelope_core::tasks::{Task, TaskInput, TaskList, TaskView};

#[tauri::command]
pub async fn task_lists(state: State<'_, AppState>) -> R<Vec<TaskList>> {
    let engine = state.engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.task_lists())
        .await
        .map_err(|e| CmdError::from(e.to_string()))?
        .map_err(Into::into)
}

#[tauri::command]
pub async fn tasks_query(
    state: State<'_, AppState>,
    view: TaskView,
    include_completed: bool,
) -> R<Vec<Task>> {
    Ok(state.engine.tasks_query(view, include_completed).await?)
}

#[tauri::command]
pub async fn tasks_due(state: State<'_, AppState>, from: i64, to: i64) -> R<Vec<Task>> {
    Ok(state.engine.tasks_due(from, to).await?)
}

#[tauri::command]
pub async fn task_get(state: State<'_, AppState>, id: i64) -> R<Task> {
    Ok(state.engine.task(id).await?)
}

#[tauri::command]
pub async fn task_subtasks(state: State<'_, AppState>, id: i64) -> R<Vec<Task>> {
    Ok(state.engine.task_subtasks(id).await?)
}

#[tauri::command]
pub async fn task_create(state: State<'_, AppState>, input: TaskInput) -> R<Task> {
    Ok(state.engine.create_task(input).await?)
}

#[tauri::command]
pub async fn task_update(state: State<'_, AppState>, id: i64, input: TaskInput) -> R<Task> {
    Ok(state.engine.update_task(id, input).await?)
}

#[tauri::command]
pub async fn task_complete(state: State<'_, AppState>, id: i64, completed: bool) -> R<Task> {
    Ok(state.engine.complete_task(id, completed).await?)
}

#[tauri::command]
pub async fn task_reorder(state: State<'_, AppState>, id: i64, before_id: Option<i64>) -> R<()> {
    Ok(state.engine.reorder_task(id, before_id).await?)
}

#[tauri::command]
pub async fn task_delete(state: State<'_, AppState>, id: i64) -> R<()> {
    Ok(state.engine.delete_task(id).await?)
}

#[tauri::command]
pub async fn task_restore(state: State<'_, AppState>, id: i64) -> R<Task> {
    Ok(state.engine.restore_task(id).await?)
}

#[tauri::command]
pub async fn task_list_create(
    state: State<'_, AppState>,
    account_id: Option<i64>,
    name: String,
) -> R<TaskList> {
    Ok(state.engine.create_task_list(account_id, &name).await?)
}

#[tauri::command]
pub async fn task_list_rename(state: State<'_, AppState>, id: i64, name: String) -> R<()> {
    Ok(state.engine.rename_task_list(id, &name).await?)
}

#[tauri::command]
pub async fn task_list_delete(state: State<'_, AppState>, id: i64) -> R<()> {
    Ok(state.engine.delete_task_list(id).await?)
}

#[tauri::command]
pub async fn tasks_clear_completed(state: State<'_, AppState>, list_id: i64) -> R<()> {
    Ok(state.engine.clear_completed_tasks(list_id).await?)
}
