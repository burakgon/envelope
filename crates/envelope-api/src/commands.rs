//! Every command of the engine, each in a line or a few.

use std::collections::HashMap;
use std::sync::LazyLock;

use envelope_core::ai::AiSettings;
use envelope_core::auto_reply::AutoReply;
use envelope_core::calendar::{EditScope, EventInput};
use envelope_core::contacts::ContactInput;
use envelope_core::crypto::CryptoSettings;
use envelope_core::envelope_ical::{EventTime, PartStat};
use envelope_core::mail_api::FollowUpChange;
use envelope_core::model::*;
use envelope_core::rules::{MailRule, RuleUndo};
use envelope_core::shared::SharedMailbox;
use envelope_core::tasks::{TaskInput, TaskView};
use envelope_core::{AccountPatch, Engine, UndoToken};
use serde_json::value::RawValue;

use crate::args::Given;
use crate::files::{self, Target};
use crate::{Answer, CallError, Reply, hosted};

pub(crate) struct Command {
    pub name: &'static str,
    /// Its arguments as they are called here (`thread_ids`).
    #[cfg_attr(not(test), expect(dead_code, reason = "held against engine.ts"))]
    pub args: &'static [&'static str],
    /// Changes nothing that has to be copied elsewhere at once.
    pub reads: bool,
    pub run: Run,
}

type Waiting = std::pin::Pin<Box<dyn Future<Output = Result<Reply, CallError>> + Send>>;

pub(crate) enum Run {
    /// Asks the storage and answers: for the blocking pool.
    Storage(fn(&Engine, &Given<'_>) -> Result<Reply, CallError>),
    /// Waits for servers or files. In a box of its own, so that a call is
    /// not as large as the largest command.
    Waits(fn(&Engine, &Given<'_>) -> Result<Waiting, CallError>),
}

pub(crate) fn find(name: &str) -> Option<&'static Command> {
    static BY_NAME: LazyLock<HashMap<&str, &Command>> =
        LazyLock::new(|| COMMANDS.iter().map(|c| (c.name, c)).collect());
    BY_NAME.get(name).copied()
}

/// The table of commands, from lines like
///
/// ```text
/// name(argument: Type, …) read|write [async] { what it answers }
/// ```
///
/// `read` commands change nothing worth copying at once; when unsure,
/// `write`. `async` is for those that wait (for a server, a file, another
/// task), the rest run on the blocking pool. In the braces `?` ends the
/// command with an error.
///
/// A server runs all of them for anybody who signs in. So a path always goes
/// through [`files`], and what a server should not do for a stranger is
/// refused by [`hosted`].
macro_rules! commands {
    ($engine:ident; $($name:ident($($arg:ident: $ty:ty),*) $($how:ident)+ $body:block)+) => {
        #[allow(unused_variables)]
        pub(crate) static COMMANDS: &[Command] = &[$(Command {
            name: stringify!($name),
            args: &[$(stringify!($arg)),*],
            reads: commands!(@reads $($how)+),
            run: commands!(@run $engine ($($arg: $ty),*) $body $($how)+),
        }),+];
    };
    (@reads read $($more:ident)*) => { true };
    (@reads write $($more:ident)*) => { false };
    (@run $engine:ident ($($arg:ident: $ty:ty),*) $body:block $reads:ident) => {
        Run::Storage(|$engine, given| {
            $(let $arg: $ty = given.arg(stringify!($arg))?;)*
            $body.reply()
        })
    };
    (@run $engine:ident ($($arg:ident: $ty:ty),*) $body:block $reads:ident async) => {
        Run::Waits(|$engine, given| {
            $(let $arg: $ty = given.arg(stringify!($arg))?;)*
            let $engine = $engine.clone();
            Ok(Box::pin(async move { $body.reply() }))
        })
    };
}

commands! { engine;
    // ----- accounts ---------------------------------------------------------------

    accounts() read { engine.accounts()? }
    discover(email: String) read async { envelope_core::providers::discover(&email).await }
    // Those set up in other mail programs on this computer.
    account_add_password(input: NewAccount) write async {
        hosted::check_new_account(&engine, None)?;
        hosted::check_account(&engine, &input.config)?;
        engine.add_password_account(input).await?
    }
    // An on-premises Exchange server (found by Autodiscover without `ews_url`).
    account_add_exchange(
        email: String,
        name: String,
        password: String,
        ews_url: Option<String>,
        username: Option<String>,
        accept_invalid_certs: Option<bool>,
        auth: Option<ExchangeAuth>
    ) write async {
        hosted::check_new_account(&engine, None)?;
        hosted::check_exchange(&engine, ews_url.as_deref())?;
        let input = NewExchangeAccount {
            email,
            name,
            password,
            ews_url,
            username,
            accept_invalid_certs: accept_invalid_certs.unwrap_or(false),
            auth: auth.unwrap_or_default(),
        };
        engine.add_exchange_account(input).await?
    }
    // A mailbox at Microsoft 365 that is shared with the person and opens with
    // their account `id`. `null`: Microsoft has to ask them first, which a
    // sign-in for the mailbox does.
    account_add_shared(id: i64, mailbox: SharedMailbox) write async {
        hosted::check_new_account(&engine, None)?;
        engine.add_shared_mailbox(id, &mailbox).await?
    }
    account_verify(
        id: i64,
        config: AccountConfig,
        password: Option<String>,
        dav_password: Option<String>
    ) read async {
        hosted::check_account(&engine, &config)?;
        engine.verify_account_settings(id, &config, password, dav_password).await?
    }
    // Calendars and contacts that want another user name and password than the mail.
    account_dav_sign_in(id: i64, username: String, password: String) write async {
        engine.sign_in_to_calendars(id, &username, password).await?
    }
    account_update(id: i64, patch: AccountPatch) write async {
        if let Some(config) = &patch.config {
            hosted::check_account(&engine, config)?;
        }
        engine.update_account(id, patch).await?
    }
    account_remove(id: i64) write async { engine.remove_account(id).await? }
    accounts_reorder(ids: Vec<i64>) write { engine.reorder_accounts(&ids)? }
    sync_now(account_id: Option<i64>) read async { engine.sync_now(account_id) }

    // ----- mail -------------------------------------------------------------------

    folders() read { engine.folders()? }
    threads(query: ThreadQuery) read { engine.threads(&query)? }
    thread(id: i64) read { engine.thread(id)? }
    message(id: i64) read { engine.message(id)? }
    load_bodies(ids: Vec<i64>) read async { engine.load_bodies(ids).await? }
    set_flags(thread_ids: Vec<i64>, message_ids: Vec<i64>, change: FlagChange) write {
        engine.set_flags(&thread_ids, &message_ids, &change)?
    }
    // `messages`: the list shows messages one by one, and its rows are them.
    thread_refs(mailbox: Mailbox, filter: ListFilter, search: Option<String>, messages: Option<bool>) read {
        engine.thread_refs(&mailbox, &filter, search.as_deref(), messages.unwrap_or(false))?
    }
    passages(search: String, ids: Vec<i64>, messages: Option<bool>) read {
        engine.passages(&search, &ids, messages.unwrap_or(false))?
    }
    mark_read(mailbox: Mailbox, filter: ListFilter, search: Option<String>, messages: Option<bool>) write {
        engine.mark_read(&mailbox, &filter, search.as_deref(), messages.unwrap_or(false))?
    }
    set_follow_up(thread_ids: Vec<i64>, change: FollowUpChange) write {
        engine.set_follow_up(&thread_ids, &change)?
    }
    move_threads(thread_ids: Vec<i64>, source: Option<i64>, target: MoveTarget) write {
        engine.move_threads(&thread_ids, source, &target)?
    }
    move_messages(message_ids: Vec<i64>, source: Option<i64>, target: MoveTarget) write {
        engine.move_messages(&message_ids, source, &target)?
    }
    undo(token: UndoToken) write { engine.undo(&token)? }
    delete_forever(thread_ids: Vec<i64>) write { engine.delete_forever(&thread_ids)? }
    delete_messages_forever(message_ids: Vec<i64>) write { engine.delete_messages_forever(&message_ids)? }
    snooze(thread_ids: Vec<i64>, until: Option<i64>) write { engine.snooze(&thread_ids, until)? }
    mute_threads(thread_ids: Vec<i64>, muted: bool) write { engine.mute_threads(&thread_ids, muted)? }
    set_label(thread_ids: Vec<i64>, folder_id: i64, add: bool) write {
        engine.set_label(&thread_ids, folder_id, add)?
    }
    label_messages(message_ids: Vec<i64>, folder_id: i64, add: bool) write {
        engine.label_messages(&message_ids, folder_id, add)?
    }
    archive_from_inbox(thread_ids: Vec<i64>) write { engine.archive_from_inbox(&thread_ids)? }
    message_source(id: i64) read async { engine.message_source(id).await? }
    message_save(id: i64, path: String) read async {
        let file = Target::new(&engine, &path).await?;
        engine.save_message(id, file.path()).await?;
        file.written(())?
    }
    // The address of a page to open when one is left to do there, else null: done.
    unsubscribe(message_id: i64) write async { engine.unsubscribe(message_id).await? }
    subscriptions() read async { engine.subscriptions().await? }

    // ----- folders and labels -----------------------------------------------------

    folder_create(account_id: i64, parent_id: Option<i64>, name: String, label: bool, color: Option<String>) write async {
        engine.create_folder(account_id, parent_id, &name, label, color).await?
    }
    folder_rename(id: i64, name: String) write async { engine.rename_folder(id, &name).await? }
    folder_move(id: i64, parent_id: Option<i64>) write async { engine.move_folder(id, parent_id).await? }
    folder_delete(id: i64) write async { engine.delete_folder(id).await? }
    folder_color(id: i64, color: Option<String>) write async { engine.set_folder_color(id, color).await? }
    folder_empty(id: i64) write { engine.empty_folder(id)? }
    folder_import(id: i64, paths: Vec<String>) write async {
        let files = files::readable_all(&engine, &paths).await?;
        engine.import_messages(id, &hosted::few(&engine, files, hosted::IMPORTED)?).await?
    }
    folder_export(id: i64, path: String) read async { files::export(&engine, id, &path).await? }
    folder_export_cancel(id: i64) read async { engine.cancel_export(id) }

    // ----- rules on existing mail -------------------------------------------------

    rule_matches(rule: MailRule, limit: i64) read { engine.rule_matches(&rule, limit)? }
    rule_apply(rule: MailRule, thread_ids: Vec<i64>) write { engine.apply_rule(&rule, &thread_ids)? }
    rule_undo(undo: RuleUndo) write { engine.undo_rule(&undo)? }
    sender_threads(email: String, limit: i64) read { engine.sender_threads(&email, limit)? }

    // ----- writing and sending ----------------------------------------------------

    drafts() read { engine.drafts()? }
    draft(id: i64) read { engine.draft(id)? }
    // The draft to edit for a draft message: its local draft, or one made from it.
    draft_for_message(message_id: i64) write async { engine.draft_for_message(message_id).await? }
    save_draft(id: Option<i64>, data: DraftInput, upload: bool) write {
        files::check_attached(engine, &data)?;
        engine.save_draft(id, &data, upload)?
    }
    delete_draft(id: i64) write { engine.delete_draft(id)? }
    // `quote`: the header above the quoted original, in the interface language.
    compose_reply(message_id: i64, mode: String, quote: Option<QuoteText>) read {
        engine.compose_reply(message_id, &mode, &quote.unwrap_or_default())?
    }
    // `key`: one for each message being written. Asked again with the same one, nothing is sent twice.
    send(draft_id: Option<i64>, data: DraftInput, delay_ms: i64, send_at: Option<i64>, key: Option<String>) write async {
        files::check_attached(&engine, &data)?;
        engine.send(draft_id, &data, delay_ms, send_at, key.as_deref()).await?
    }
    // Its draft, or null when it has gone out already.
    cancel_send(outbox_id: i64) write async {
        match engine.stop_send(outbox_id).await {
            Err(envelope_core::Error::NotFound(_)) => None,
            stopped => stopped?,
        }
    }
    retry_send(outbox_id: i64) write { engine.retry_send(outbox_id)? }
    outbox() read { engine.outbox()? }
    suggest_contacts(query: String) read { engine.suggest_contacts(&query, 8)? }
    suggest_groups(query: String) read { engine.suggest_groups(&query, 4)? }
    identities() read { engine.identities()? }
    identity_save(identity: Identity) write { engine.save_identity(&identity)? }
    identity_delete(id: i64) write { engine.delete_identity(id)? }
    vips() read { engine.vips()? }
    vip_set(email: String, name: Option<String>, vip: bool) write { engine.set_vip(&email, name.as_deref(), vip)? }

    // ----- files ------------------------------------------------------------------

    file_info(paths: Vec<String>) read { files::infos(engine, paths)? }
    attachment_save(id: i64, target: String) read async {
        let file = Target::new(&engine, &target).await?;
        files::copy(&engine.attachment_file(id).await?, &file).await?;
        file.written(())?
    }
    attachments_save_all(ids: Vec<i64>, dir: String) read async { files::save_all(&engine, ids, dir).await? }
    file_open(path: String) read async { files::open(&engine, path).await? }
    file_import_events(path: String, calendar_id: i64, uids: Option<Vec<String>>) write async {
        let file = files::readable(&engine, &path).await?;
        engine.import_calendar_file(&file, calendar_id, uids).await?
    }
    file_import_contacts(path: String, book_id: i64, indices: Option<Vec<usize>>) write async {
        let file = files::readable(&engine, &path).await?;
        engine.import_contacts_file(&file, book_id, indices).await?
    }
    file_part_save(path: String, part_id: String, target: String) read async {
        let message = files::readable(&engine, &path).await?;
        let file = Target::new(&engine, &target).await?;
        files::take(&engine, &engine.file_part(&message, &part_id).await?, &file).await?;
        file.written(())?
    }

    // ----- settings ---------------------------------------------------------------

    settings_get() read { engine.settings()? }
    // Whoever passes this on tells the other windows and devices (`setting`).
    settings_set(key: String, value: Box<RawValue>) write { engine.set_setting(&key, &value)? }
    auto_reply_get(account_id: i64) read async { engine.auto_reply(account_id).await? }
    auto_reply_set(account_id: i64, reply: AutoReply) write async { engine.set_auto_reply(account_id, reply).await? }

    // ----- encryption -------------------------------------------------------------

    crypto_settings_get() read { engine.crypto_settings()? }
    crypto_settings_set(settings: CryptoSettings) write { engine.set_crypto_settings(&settings)? }
    crypto_own_keys() read { engine.own_keys()? }
    crypto_generate_key(email: String, name: String, passphrase: Option<String>) write async {
        engine.generate_key(&email, &name, passphrase.as_deref()).await?
    }
    crypto_import_text(text: String, passphrase: Option<String>, own_email: Option<String>) write async {
        engine.import_keys(text.as_bytes(), passphrase.as_deref(), own_email.as_deref()).await?
    }
    crypto_import_file(path: String, passphrase: Option<String>, own_email: Option<String>) write async {
        let data = files::read_key(&engine, &path, "This file is too large to be a key.").await?;
        engine.import_keys(&data, passphrase.as_deref(), own_email.as_deref()).await?
    }
    crypto_export_public(fingerprint: String) read { engine.export_public_key(&fingerprint)? }
    crypto_export_secret(fingerprint: String, passphrase: Option<String>) read async {
        engine.export_secret_key(&fingerprint, passphrase.as_deref()).await?
    }
    crypto_export_file(fingerprint: String, secret: bool, passphrase: Option<String>, path: String) read async {
        let file = Target::new(&engine, &path).await?;
        let armored = if secret {
            engine.export_secret_key(&fingerprint, passphrase.as_deref()).await?
        } else {
            engine.export_public_key(&fingerprint)?
        };
        files::write(&file, armored.as_bytes(), secret).await?;
        file.written(())?
    }
    crypto_delete_key(fingerprint: String) write async { engine.delete_key(&fingerprint).await? }
    crypto_keys(query: String) read { engine.keys(&query)? }
    crypto_set_verified(fingerprint: String, verified: bool) write { engine.set_key_verified(&fingerprint, verified)? }
    crypto_set_own_key(email: String, fingerprint: String) write { engine.set_own_key(&email, &fingerprint)? }
    // Passphrases are kept in memory alone.
    crypto_unlock(fingerprint: String, passphrase: String) read async { engine.unlock_key(&fingerprint, &passphrase).await? }
    crypto_lock() read { engine.crypto_lock() }
    crypto_compose_status(
        account_id: i64,
        identity_id: Option<i64>,
        from: Option<Address>,
        recipients: Vec<String>,
        reply_to: Option<i64>
    ) read {
        engine.compose_crypto(account_id, identity_id, from, &recipients, reply_to)?
    }
    crypto_lookup(emails: Vec<String>, keyserver: bool, explicit: bool) write async {
        let emails = hosted::few(&engine, emails, hosted::PEOPLE)?;
        engine.lookup_keys(&emails, keyserver, explicit).await?
    }
    crypto_open(message_id: i64) write async { engine.open_message(message_id).await? }
    smime_certificates(query: String) read { engine.smime_certificates(&query)? }
    // A `.p12` or `.pfx` with its password (the person's own), or other people's certificates.
    smime_import_file(path: String, password: Option<String>, own_email: Option<String>) write async {
        let data = files::read_key(&engine, &path, "This file is too large to be a certificate.").await?;
        engine.import_smime(&data, password.as_deref(), own_email.as_deref()).await?
    }
    smime_export(fingerprint: String) read { engine.export_smime_certificate(&fingerprint)? }
    // DER for `.cer` and `.der` files (as Windows expects them), PEM otherwise.
    smime_export_file(fingerprint: String, path: String) read async {
        let file = Target::new(&engine, &path).await?;
        let lower = path.to_lowercase();
        let data = if lower.ends_with(".cer") || lower.ends_with(".der") {
            engine.smime_certificate_der(&fingerprint)?
        } else {
            engine.export_smime_certificate(&fingerprint)?.into_bytes()
        };
        files::write(&file, &data, false).await?;
        file.written(())?
    }
    smime_delete(fingerprint: String) write async { engine.delete_smime_certificate(&fingerprint).await? }

    // ----- contacts ---------------------------------------------------------------

    contact_books() read { engine.contact_books()? }
    contacts_list(query: String, book_id: Option<i64>, offset: i64, limit: i64) read async {
        engine.contacts_list(&query, book_id, offset, limit.min(hosted::CONTACTS as i64)).await?
    }
    contact_get(id: i64) read async { engine.contact(id).await? }
    contact_save(contact: ContactInput) write async { engine.save_contact(contact).await? }
    contact_delete(id: i64) write async { engine.delete_contact(id).await? }
    contacts_export(book_id: Option<i64>, path: String) read async {
        let file = Target::new(&engine, &path).await?;
        let count = engine.export_contacts(book_id, file.path()).await?;
        file.written(count)?
    }
    contacts_duplicates() read async { engine.contact_duplicates().await? }
    contacts_merge(ids: Vec<i64>) write async { engine.merge_contacts(ids).await? }
    contact_groups() read async { engine.contact_groups().await? }
    contact_group_create(book_id: i64, name: String, contact_ids: Vec<i64>) write async {
        let contact_ids = hosted::few(&engine, contact_ids, hosted::CONTACTS)?;
        engine.create_group(book_id, &name, contact_ids).await?
    }
    contact_group_rename(id: i64, name: String) write async { engine.rename_group(id, &name).await? }
    contact_group_delete(id: i64) write async { engine.delete_group(id).await? }
    contact_group_add(id: i64, contact_ids: Vec<i64>, emails: Vec<String>) write async {
        let contact_ids = hosted::few(&engine, contact_ids, hosted::CONTACTS)?;
        let emails = hosted::few(&engine, emails, hosted::CONTACTS)?;
        engine.add_to_group(id, contact_ids, emails).await?
    }
    contact_group_remove(id: i64, contact_ids: Vec<i64>, emails: Vec<String>) write async {
        engine.remove_from_group(id, contact_ids, emails).await?
    }

    // ----- tasks ------------------------------------------------------------------

    task_lists() read { engine.task_lists()? }
    tasks_query(view: TaskView, include_completed: bool) read async { engine.tasks_query(view, include_completed).await? }
    tasks_due(from: i64, to: i64) read async { engine.tasks_due(from, to).await? }
    task_get(id: i64) read async { engine.task(id).await? }
    task_subtasks(id: i64) read async { engine.task_subtasks(id).await? }
    task_create(input: TaskInput) write async { engine.create_task(input).await? }
    task_update(id: i64, input: TaskInput) write async { engine.update_task(id, input).await? }
    task_complete(id: i64, completed: bool) write async { engine.complete_task(id, completed).await? }
    task_reorder(id: i64, before_id: Option<i64>) write async { engine.reorder_task(id, before_id).await? }
    task_delete(id: i64) write async { engine.delete_task(id).await? }
    task_restore(id: i64) write async { engine.restore_task(id).await? }
    task_list_create(account_id: Option<i64>, name: String) write async {
        engine.create_task_list(account_id, &name).await?
    }
    task_list_rename(id: i64, name: String) write async { engine.rename_task_list(id, &name).await? }
    task_list_delete(id: i64) write async { engine.delete_task_list(id).await? }
    tasks_clear_completed(list_id: i64) write async { engine.clear_completed_tasks(list_id).await? }

    // ----- calendar ---------------------------------------------------------------

    calendars() read { engine.calendars()? }
    calendar_set_visible(id: i64, visible: bool) write { engine.set_calendar_visible(id, visible)? }
    calendar_set_color(id: i64, color: String) write { engine.set_calendar_color(id, &color)? }
    calendar_subscribe(url: String) write async {
        hosted::check_new_subscription(&engine)?;
        engine.subscribe_calendar(&url).await?
    }
    calendar_refresh(id: i64) write async { engine.refresh_subscription(id).await? }
    calendar_unsubscribe(id: i64) write { engine.unsubscribe_calendar(id)? }
    occurrences(from: i64, to: i64) read { engine.occurrences(from, to)? }
    birthdays() read { engine.birthdays()? }
    event_detail(event_id: i64, recurrence_id: Option<EventTime>) read {
        engine.event_detail(event_id, recurrence_id)?
    }
    event_create(input: EventInput) write async { engine.create_event(input).await? }
    event_update(event_id: i64, recurrence_id: Option<EventTime>, scope: EditScope, input: EventInput) write async {
        engine.update_event(event_id, recurrence_id, scope, input).await?
    }
    event_move(event_id: i64, recurrence_id: Option<EventTime>, scope: EditScope, start: i64, end: i64) write async {
        engine.move_event(event_id, recurrence_id, scope, start, end).await?
    }
    event_delete(event_id: i64, recurrence_id: Option<EventTime>, scope: EditScope) write async {
        engine.delete_event(event_id, recurrence_id, scope).await?
    }
    event_respond(event_id: i64, status: PartStat, comment: Option<String>) write async {
        engine.respond_event(event_id, status, comment).await?
    }
    invite_info(message_id: i64) read async { engine.invite_info(message_id).await? }
    invite_respond(message_id: i64, status: PartStat, comment: Option<String>) write async {
        engine.respond_invite(message_id, status, comment).await?
    }
    invite_propose(message_id: i64, status: PartStat, start: i64, end: i64, comment: Option<String>) write async {
        engine.propose_invite_time(message_id, status, start, end, comment).await?
    }
    proposal_info(message_id: i64) read async { engine.proposal_info(message_id).await? }
    proposal_accept(message_id: i64) write async { engine.accept_proposal(message_id).await? }
    proposal_decline(message_id: i64, comment: Option<String>) write async {
        engine.decline_proposal(message_id, comment).await?
    }
    free_busy(calendar_id: i64, emails: Vec<String>, from: i64, to: i64) read async {
        let emails = hosted::few(&engine, emails, hosted::PEOPLE)?;
        engine.free_busy(calendar_id, emails, from, to).await?
    }

    // ----- AI (a run streams, so it is `ai_run` beside `call`) --------------------

    ai_config() read async { engine.ai_config().await? }
    ai_set_config(settings: AiSettings, api_key: Option<String>) write async {
        // Turning AI off is always possible.
        if settings.enabled {
            hosted::check_ai(&engine, &settings)?;
        }
        engine.set_ai_config(settings, api_key).await?
    }
    ai_presets() read async { hosted::ai_presets(&engine) }
    ai_models(settings: Option<AiSettings>, api_key: Option<String>) read async {
        let settings = match settings {
            Some(settings) => settings,
            None => engine.ai_settings()?,
        };
        hosted::check_ai(&engine, &settings)?;
        engine.ai_models(Some(settings), api_key).await?
    }
    ai_test(settings: AiSettings, api_key: Option<String>) read async {
        hosted::check_ai(&engine, &settings)?;
        engine.ai_test(settings, api_key).await?
    }
}
