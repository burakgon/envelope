import type { Api } from './index';

/** Runs an engine command (`envelope-api`) by name; rejects with `{ message, kind }`. */
export type Call = <T>(command: string, args?: Record<string, unknown>) => Promise<T>;

/** What a shell adds to the engine's commands: files, windows, links and events. */
type ShellKey =
  | 'isDemo' | 'platform' | 'windowed' | 'cloud' | 'ready' | 'info' | 'updates' | 'busy' | 'main' | 'autostart' | 'mailLinks'
  | 'accountsElsewhere' | 'addOAuthAccount' | 'pickFiles' | 'pickSavePath' | 'pickFolder' | 'pickFile' | 'stashFile'
  | 'attachmentOpen' | 'revealPath' | 'attachmentUrl' | 'inlineUrl' | 'sentUrl' | 'setSetting' | 'setDecorations' | 'setNativeStrings' | 'openUrl'
  | 'onEvent' | 'onMailto' | 'onWebcal' | 'onOpenFile' | 'onShare' | 'onOpenThread' | 'onOpenTask' | 'onOpenEvent' | 'onAsked'
  | 'window' | 'windows';

/** The part of `Api` that is the engine's own, the same wherever the engine runs. */
export type EngineApi = Omit<Api, ShellKey | 'files' | 'ai'> & {
  files: Omit<Api['files'], 'openPart'>;
  ai: Omit<Api['ai'], 'run'>;
};

/**
 * The engine's commands over `call`: on this computer (`tauri.ts`) or on a server (`web.ts`).
 * `openUrl` opens a page the person has to finish something on, as `Api.openUrl` does.
 */
export function createEngineApi(call: Call, openUrl: Api['openUrl']): EngineApi {
  return {
    accounts: () => call('accounts'),
    discover: (email) => call('discover', { email }),
    addPasswordAccount: (input) => call('account_add_password', { input }),
    addExchangeAccount: (input) =>
      call('account_add_exchange', {
        email: input.email,
        name: input.name,
        password: input.password,
        ewsUrl: input.ewsUrl || null,
        username: input.username || null,
        acceptInvalidCerts: input.acceptInvalidCerts ?? false,
        auth: input.auth ?? null,
      }),
    addSharedMailbox: (through, mailbox) => call('account_add_shared', { id: through, mailbox }),
    updateAccount: (id, patch) => call('account_update', { id, patch }),
    verifyAccount: (id, config, password, davPassword) => call('account_verify', { id, config, password, davPassword }),
    signInToCalendars: (id, username, password) => call('account_dav_sign_in', { id, username, password }),
    removeAccount: (id) => call('account_remove', { id }),
    reorderAccounts: (ids) => call('accounts_reorder', { ids }),
    syncNow: (accountId) => call('sync_now', { accountId: accountId ?? null }),

    folders: () => call('folders'),
    threads: (query) => call('threads', { query }),
    thread: (id) => call('thread', { id }),
    message: (id) => call('message', { id }),
    loadBodies: (ids) => call('load_bodies', { ids }),
    setFlags: (threadIds, messageIds, change) => call('set_flags', { threadIds, messageIds, change }),
    markRead: (mailbox, filter, search, messages) => call('mark_read', { mailbox, filter, search, messages: messages ?? false }),
    threadRefs: (mailbox, filter, search, messages) => call('thread_refs', { mailbox, filter, search, messages: messages ?? false }),
    passages: (search, ids, messages) => call('passages', { search, ids, messages: messages ?? false }),
    setFollowUp: (threadIds, change) => call('set_follow_up', { threadIds, change }),
    moveThreads: (threadIds, source, target) => call('move_threads', { threadIds, source, target }),
    moveMessages: (messageIds, source, target) => call('move_messages', { messageIds, source, target }),
    undo: (token) => call('undo', { token }),
    deleteForever: (threadIds) => call('delete_forever', { threadIds }),
    deleteMessagesForever: (messageIds) => call('delete_messages_forever', { messageIds }),
    snooze: (threadIds, until) => call('snooze', { threadIds, until }),
    muteThreads: (threadIds, muted) => call('mute_threads', { threadIds, muted }),
    setLabel: (threadIds, folderId, add) => call('set_label', { threadIds, folderId, add }),
    labelMessages: (messageIds, folderId, add) => call('label_messages', { messageIds, folderId, add }),
    folder: {
      create: (accountId, parentId, name, label, color) => call('folder_create', { accountId, parentId, name, label, color: color ?? null }),
      rename: (id, name) => call('folder_rename', { id, name }),
      move: (id, parentId) => call('folder_move', { id, parentId }),
      remove: (id) => call('folder_delete', { id }),
      setColor: (id, color) => call('folder_color', { id, color }),
      empty: (id) => call('folder_empty', { id }),
      import: (id, paths) => call('folder_import', { id, paths }),
      export: (id, path) => call('folder_export', { id, path }),
      cancelExport: (id) => call('folder_export_cancel', { id }),
    },
    rules: {
      matches: (rule, limit) => call('rule_matches', { rule, limit }),
      apply: (rule, threadIds) => call('rule_apply', { rule, threadIds }),
      undo: (undo) => call('rule_undo', { undo }),
      fromSender: (email, limit) => call('sender_threads', { email, limit }),
    },
    messageSource: (id) => call('message_source', { id }),
    messageSave: (id, path) => call('message_save', { id, path }),
    unsubscribe: async (messageId) => {
      const page = await call<string | null>('unsubscribe', { messageId });
      if (page) await openUrl(page);
      return !page;
    },
    subscriptions: () => call('subscriptions'),
    archiveFromInbox: (threadIds) => call('archive_from_inbox', { threadIds }),

    drafts: () => call('drafts'),
    draft: (id) => call('draft', { id }),
    draftForMessage: (messageId) => call('draft_for_message', { messageId }),
    saveDraft: (id, data, upload) => call('save_draft', { id, data, upload }),
    deleteDraft: (id) => call('delete_draft', { id }),
    composeReply: (messageId, mode, quote) => call('compose_reply', { messageId, mode, quote: quote ?? null }),
    send: (draftId, data, delayMs, sendAt, key) => call('send', { draftId, data, delayMs, sendAt, key }),
    cancelSend: (outboxId) => call('cancel_send', { outboxId }),
    retrySend: (outboxId) => call('retry_send', { outboxId }),
    outbox: () => call('outbox'),
    suggestContacts: (query) => call('suggest_contacts', { query }),
    suggestGroups: (query) => call('suggest_groups', { query }),
    identities: () => call('identities'),
    vips: () => call('vips'),
    setVip: (email, name, vip) => call('vip_set', { email, name, vip }),
    saveIdentity: (identity) => call('identity_save', { identity }),
    deleteIdentity: (id) => call('identity_delete', { id }),

    fileInfo: (paths) => call('file_info', { paths }),
    attachmentSave: (id, target) => call('attachment_save', { id, target }),
    attachmentsSaveAll: (ids, dir) => call('attachments_save_all', { ids, dir }),
    settings: () => call('settings_get'),
    autoReply: {
      get: (accountId) => call('auto_reply_get', { accountId }),
      set: (accountId, reply) => call('auto_reply_set', { accountId, reply }),
    },
    files: {
      open: (path) => call('file_open', { path }),
      importEvents: (path, calendarId, uids) => call('file_import_events', { path, calendarId, uids: uids ?? null }),
      importContacts: (path, bookId, indices) => call('file_import_contacts', { path, bookId, indices: indices ?? null }),
      savePart: (path, partId, target) => call('file_part_save', { path, partId, target }),
    },
    crypto: {
      settings: () => call('crypto_settings_get'),
      setSettings: (settings) => call('crypto_settings_set', { settings }),
      ownKeys: () => call('crypto_own_keys'),
      generateKey: (email, name, passphrase) => call('crypto_generate_key', { email, name, passphrase: passphrase || null }),
      importText: (text, passphrase, ownEmail) => call('crypto_import_text', { text, passphrase: passphrase || null, ownEmail: ownEmail ?? null }),
      importFile: (path, passphrase, ownEmail) => call('crypto_import_file', { path, passphrase: passphrase || null, ownEmail: ownEmail ?? null }),
      exportPublic: (fingerprint) => call('crypto_export_public', { fingerprint }),
      exportSecret: (fingerprint, passphrase) => call('crypto_export_secret', { fingerprint, passphrase: passphrase || null }),
      exportFile: (fingerprint, secret, passphrase, path) => call('crypto_export_file', { fingerprint, secret, passphrase: passphrase || null, path }),
      deleteKey: (fingerprint) => call('crypto_delete_key', { fingerprint }),
      keys: (query) => call('crypto_keys', { query }),
      setVerified: (fingerprint, verified) => call('crypto_set_verified', { fingerprint, verified }),
      setOwnKey: (email, fingerprint) => call('crypto_set_own_key', { email, fingerprint }),
      unlock: (fingerprint, passphrase) => call('crypto_unlock', { fingerprint, passphrase }),
      lock: () => call('crypto_lock'),
      composeStatus: (accountId, identityId, from, recipients, replyTo) =>
        call('crypto_compose_status', { accountId, identityId, from, recipients, replyTo: replyTo ?? null }),
      lookup: (emails, keyserver, explicit) => call('crypto_lookup', { emails, keyserver, explicit }),
      open: (messageId) => call('crypto_open', { messageId }),
      smime: {
        certificates: (query) => call('smime_certificates', { query }),
        importFile: (path, password, ownEmail) => call('smime_import_file', { path, password, ownEmail }),
        exportText: (fingerprint) => call('smime_export', { fingerprint }),
        exportFile: (fingerprint, path) => call('smime_export_file', { fingerprint, path }),
        remove: (fingerprint) => call('smime_delete', { fingerprint }),
      },
    },
    contacts: {
      books: () => call('contact_books'),
      list: (query, bookId, offset, limit) => call('contacts_list', { query, bookId, offset, limit }),
      get: (id) => call('contact_get', { id }),
      save: (contact) => call('contact_save', { contact }),
      remove: (id) => call('contact_delete', { id }),
      export: (bookId, path) => call('contacts_export', { bookId, path }),
      duplicates: () => call('contacts_duplicates'),
      merge: (ids) => call('contacts_merge', { ids }),
      groups: () => call('contact_groups'),
      createGroup: (bookId, name, contactIds) => call('contact_group_create', { bookId, name, contactIds }),
      renameGroup: (id, name) => call('contact_group_rename', { id, name }),
      deleteGroup: (id) => call('contact_group_delete', { id }),
      addToGroup: (id, contactIds, emails) => call('contact_group_add', { id, contactIds, emails: emails ?? [] }),
      removeFromGroup: (id, contactIds, emails) => call('contact_group_remove', { id, contactIds, emails }),
    },
    tasks: {
      lists: () => call('task_lists'),
      query: (view, includeCompleted) => call('tasks_query', { view, includeCompleted }),
      due: (from, to) => call('tasks_due', { from, to }),
      get: (id) => call('task_get', { id }),
      subtasks: (id) => call('task_subtasks', { id }),
      create: (input) => call('task_create', { input }),
      update: (id, input) => call('task_update', { id, input }),
      complete: (id, completed) => call('task_complete', { id, completed }),
      reorder: (id, beforeId) => call('task_reorder', { id, beforeId: beforeId ?? null }),
      remove: (id) => call('task_delete', { id }),
      restore: (id) => call('task_restore', { id }),
      createList: (accountId, name) => call('task_list_create', { accountId: accountId ?? null, name }),
      renameList: (id, name) => call('task_list_rename', { id, name }),
      removeList: (id) => call('task_list_delete', { id }),
      clearCompleted: (listId) => call('tasks_clear_completed', { listId }),
    },
    calendar: {
      list: () => call('calendars'),
      setVisible: (id, visible) => call('calendar_set_visible', { id, visible }),
      setColor: (id, color) => call('calendar_set_color', { id, color }),
      subscribe: (url) => call('calendar_subscribe', { url }),
      refresh: (id) => call('calendar_refresh', { id }),
      unsubscribe: (id) => call('calendar_unsubscribe', { id }),
      occurrences: (from, to) => call('occurrences', { from, to }),
      birthdays: () => call('birthdays'),
      detail: (eventId, recurrenceId) => call('event_detail', { eventId, recurrenceId }),
      create: (input) => call('event_create', { input }),
      update: (eventId, recurrenceId, scope, input) => call('event_update', { eventId, recurrenceId, scope, input }),
      move: (eventId, recurrenceId, scope, start, end) => call('event_move', { eventId, recurrenceId, scope, start, end }),
      remove: (eventId, recurrenceId, scope) => call('event_delete', { eventId, recurrenceId, scope }),
      respond: (eventId, status, comment) => call('event_respond', { eventId, status, comment: comment ?? null }),
      invite: (messageId) => call('invite_info', { messageId }),
      respondInvite: (messageId, status, comment) => call('invite_respond', { messageId, status, comment: comment ?? null }),
      proposeTime: (messageId, status, start, end, comment) => call('invite_propose', { messageId, status, start, end, comment: comment ?? null }),
      proposal: (messageId) => call('proposal_info', { messageId }),
      acceptProposal: (messageId) => call('proposal_accept', { messageId }),
      declineProposal: (messageId, comment) => call('proposal_decline', { messageId, comment: comment ?? null }),
      freeBusy: (calendarId, emails, from, to) => call('free_busy', { calendarId, emails, from, to }),
    },

    ai: {
      config: () => call('ai_config'),
      setConfig: (settings, apiKey) => call('ai_set_config', { settings, apiKey: apiKey ?? null }),
      presets: () => call('ai_presets'),
      models: (settings, apiKey) => call('ai_models', { settings: settings ?? null, apiKey: apiKey ?? null }),
      test: (settings, apiKey) => call('ai_test', { settings, apiKey: apiKey ?? null }),
    },
  };
}
