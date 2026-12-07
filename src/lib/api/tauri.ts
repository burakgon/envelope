import { Channel, invoke as call } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { open as openDialog, save as saveDialog } from '@tauri-apps/plugin-dialog';
import type { Api } from './index';
import type * as T from './types';
import { t } from '../i18n';

/** Calls not answered yet: the main window is not let go of while one is under way. */
let calls = 0;

function invoke<T>(...args: Parameters<typeof call>): Promise<T> {
  calls++;
  return call<T>(...args).finally(() => calls--);
}

function subscribe<P>(event: string, cb: (payload: P) => void): () => void {
  let unlisten: (() => void) | null = null;
  let cancelled = false;
  listen<P>(event, (e) => cb(e.payload)).then((u) => {
    if (cancelled) u();
    else unlisten = u;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

export function createTauriApi(): Api {
  const win = getCurrentWindow();
  return {
    isDemo: false,
    ready: () => invoke('app_ready'),
    info: () => invoke('app_info'),
    newerRelease: (look = 'kept') => invoke('newer_release', { look }),
    busy: () => calls,
    main: {
      restored: () => invoke('main_restored'),
      onRelease: (cb) => subscribe<number>('release', cb),
      release: (ask, view) => invoke('main_release', { ask, view }),
    },
    autostart: {
      get: () => invoke('autostart_get'),
      set: (enabled) => invoke('autostart_set', { enabled }),
    },

    accounts: () => invoke('accounts'),
    discover: (email) => invoke('discover', { email }),
    accountsElsewhere: () => invoke('accounts_elsewhere'),
    addPasswordAccount: (input) => invoke('account_add_password', { input }),
    addExchangeAccount: (input) =>
      invoke('account_add_exchange', {
        email: input.email,
        name: input.name,
        password: input.password,
        ewsUrl: input.ewsUrl || null,
        username: input.username || null,
        acceptInvalidCerts: input.acceptInvalidCerts ?? false,
        auth: input.auth ?? null,
      }),
    addOAuthAccount: (provider, loginHint) => invoke('account_add_oauth', { provider, loginHint: loginHint ?? null }),
    updateAccount: (id, patch) => invoke('account_update', { id, patch }),
    verifyAccount: (id, config, password) => invoke('account_verify', { id, config, password }),
    removeAccount: (id) => invoke('account_remove', { id }),
    reorderAccounts: (ids) => invoke('accounts_reorder', { ids }),
    oauthClient: (provider) => invoke('oauth_client_get', { provider }),
    setOAuthClient: (provider, client) => invoke('oauth_client_set', { provider, client }),
    syncNow: (accountId) => invoke('sync_now', { accountId: accountId ?? null }),

    folders: () => invoke('folders'),
    threads: (query) => invoke('threads', { query }),
    thread: (id) => invoke('thread', { id }),
    message: (id) => invoke('message', { id }),
    loadBodies: (ids) => invoke('load_bodies', { ids }),
    setFlags: (threadIds, messageIds, change) => invoke('set_flags', { threadIds, messageIds, change }),
    markRead: (mailbox, filter, search, messages) => invoke('mark_read', { mailbox, filter, search, messages: messages ?? false }),
    threadRefs: (mailbox, filter, search, messages) => invoke('thread_refs', { mailbox, filter, search, messages: messages ?? false }),
    setFollowUp: (threadIds, change) => invoke('set_follow_up', { threadIds, change }),
    moveThreads: (threadIds, source, target) => invoke('move_threads', { threadIds, source, target }),
    moveMessages: (messageIds, source, target) => invoke('move_messages', { messageIds, source, target }),
    undo: (token) => invoke('undo', { token }),
    deleteForever: (threadIds) => invoke('delete_forever', { threadIds }),
    deleteMessagesForever: (messageIds) => invoke('delete_messages_forever', { messageIds }),
    snooze: (threadIds, until) => invoke('snooze', { threadIds, until }),
    muteThreads: (threadIds, muted) => invoke('mute_threads', { threadIds, muted }),
    setLabel: (threadIds, folderId, add) => invoke('set_label', { threadIds, folderId, add }),
    labelMessages: (messageIds, folderId, add) => invoke('label_messages', { messageIds, folderId, add }),
    folder: {
      create: (accountId, parentId, name, label, color) => invoke('folder_create', { accountId, parentId, name, label, color: color ?? null }),
      rename: (id, name) => invoke('folder_rename', { id, name }),
      move: (id, parentId) => invoke('folder_move', { id, parentId }),
      remove: (id) => invoke('folder_delete', { id }),
      setColor: (id, color) => invoke('folder_color', { id, color }),
      empty: (id) => invoke('folder_empty', { id }),
      import: (id, paths) => invoke('folder_import', { id, paths }),
      export: (id, path) => invoke('folder_export', { id, path }),
      cancelExport: (id) => invoke('folder_export_cancel', { id }),
    },
    rules: {
      matches: (rule, limit) => invoke('rule_matches', { rule, limit }),
      apply: (rule, threadIds) => invoke('rule_apply', { rule, threadIds }),
      undo: (undo) => invoke('rule_undo', { undo }),
      fromSender: (email, limit) => invoke('sender_threads', { email, limit }),
    },
    messageSource: (id) => invoke('message_source', { id }),
    messageSave: (id, path) => invoke('message_save', { id, path }),
    unsubscribe: (messageId) => invoke('unsubscribe', { messageId }),
    subscriptions: () => invoke('subscriptions'),
    archiveFromInbox: (threadIds) => invoke('archive_from_inbox', { threadIds }),

    drafts: () => invoke('drafts'),
    draft: (id) => invoke('draft', { id }),
    draftForMessage: (messageId) => invoke('draft_for_message', { messageId }),
    saveDraft: (id, data, upload) => invoke('save_draft', { id, data, upload }),
    deleteDraft: (id) => invoke('delete_draft', { id }),
    composeReply: (messageId, mode, quote) => invoke('compose_reply', { messageId, mode, quote: quote ?? null }),
    send: (draftId, data, delayMs, sendAt) => invoke('send', { draftId, data, delayMs, sendAt }),
    cancelSend: (outboxId) => invoke('cancel_send', { outboxId }),
    retrySend: (outboxId) => invoke('retry_send', { outboxId }),
    outbox: () => invoke('outbox'),
    suggestContacts: (query) => invoke('suggest_contacts', { query }),
    suggestGroups: (query) => invoke('suggest_groups', { query }),
    identities: () => invoke('identities'),
    vips: () => invoke('vips'),
    setVip: (email, name, vip) => invoke('vip_set', { email, name, vip }),
    saveIdentity: (identity) => invoke('identity_save', { identity }),
    deleteIdentity: (id) => invoke('identity_delete', { id }),

    fileInfo: (paths) => invoke('file_info', { paths }),
    stashFile: (filename, data) => invoke('stash_file', { filename, data: Array.from(data) }),
    pickFiles: async (title) => {
      const r = await openDialog({ multiple: true, directory: false, title: title ?? t('composer.attachFiles') });
      if (!r) return [];
      return Array.isArray(r) ? r : [r];
    },
    pickSavePath: async (filename) => (await saveDialog({ defaultPath: filename })) ?? null,
    pickFolder: async (title) => {
      const r = await openDialog({ directory: true, multiple: false, title });
      return typeof r === 'string' ? r : null;
    },
    pickFile: async (title, filters) => {
      const r = await openDialog({ directory: false, multiple: false, title, filters });
      return typeof r === 'string' ? r : null;
    },
    attachmentOpen: (id) => invoke('attachment_open', { id }),
    attachmentSave: (id, target) => invoke('attachment_save', { id, target }),
    attachmentsSaveAll: (ids, dir) => invoke('attachments_save_all', { ids, dir }),
    revealPath: (path) => invoke('reveal_path', { path }),
    attachmentUrl: (id) => `att://localhost/file/${id}`,
    inlineUrl: (messageId, cid) => `att://localhost/inline/${messageId}/${encodeURIComponent(cid)}`,

    settings: () => invoke('settings_get'),
    setSetting: (key, value) => invoke('settings_set', { key, value }),
    setDecorations: (native) => invoke('set_decorations', { native }),
    setNativeStrings: (strings) => invoke('set_native_strings', { strings }),
    openUrl: (url) => invoke('open_url', { url }),

    onEvent: (cb) => subscribe<T.EngineEvent>('engine', cb),
    onMailto: (cb) => subscribe<string>('mailto', cb),
    onWebcal: (cb) => subscribe<string>('webcal', cb),
    onOpenFile: (cb) => subscribe<string>('open-file', cb),
    onOpenThread: (cb) => subscribe<number | null>('open-thread', cb),
    onOpenTask: (cb) => subscribe<number>('open-task', cb),
    onOpenEvent: (cb) => subscribe<{ id: number; start: number }>('open-event', cb),

    autoReply: {
      get: (accountId) => invoke('auto_reply_get', { accountId }),
      set: (accountId, reply) => invoke('auto_reply_set', { accountId, reply }),
    },
    files: {
      open: (path) => invoke('file_open', { path }),
      importEvents: (path, calendarId, uids) => invoke('file_import_events', { path, calendarId, uids: uids ?? null }),
      importContacts: (path, bookId, indices) => invoke('file_import_contacts', { path, bookId, indices: indices ?? null }),
      openPart: (path, partId) => invoke('file_part_open', { path, partId }),
      savePart: (path, partId, target) => invoke('file_part_save', { path, partId, target }),
    },
    crypto: {
      settings: () => invoke('crypto_settings_get'),
      setSettings: (settings) => invoke('crypto_settings_set', { settings }),
      ownKeys: () => invoke('crypto_own_keys'),
      generateKey: (email, name, passphrase) => invoke('crypto_generate_key', { email, name, passphrase: passphrase || null }),
      importText: (text, passphrase, ownEmail) => invoke('crypto_import_text', { text, passphrase: passphrase || null, ownEmail: ownEmail ?? null }),
      importFile: (path, passphrase, ownEmail) => invoke('crypto_import_file', { path, passphrase: passphrase || null, ownEmail: ownEmail ?? null }),
      exportPublic: (fingerprint) => invoke('crypto_export_public', { fingerprint }),
      exportSecret: (fingerprint, passphrase) => invoke('crypto_export_secret', { fingerprint, passphrase: passphrase || null }),
      exportFile: (fingerprint, secret, passphrase, path) => invoke('crypto_export_file', { fingerprint, secret, passphrase: passphrase || null, path }),
      deleteKey: (fingerprint) => invoke('crypto_delete_key', { fingerprint }),
      keys: (query) => invoke('crypto_keys', { query }),
      setVerified: (fingerprint, verified) => invoke('crypto_set_verified', { fingerprint, verified }),
      setOwnKey: (email, fingerprint) => invoke('crypto_set_own_key', { email, fingerprint }),
      unlock: (fingerprint, passphrase) => invoke('crypto_unlock', { fingerprint, passphrase }),
      lock: () => invoke('crypto_lock'),
      composeStatus: (accountId, identityId, from, recipients, replyTo) =>
        invoke('crypto_compose_status', { accountId, identityId, from, recipients, replyTo: replyTo ?? null }),
      lookup: (emails, keyserver, explicit) => invoke('crypto_lookup', { emails, keyserver, explicit }),
      open: (messageId) => invoke('crypto_open', { messageId }),
      smime: {
        certificates: (query) => invoke('smime_certificates', { query }),
        importFile: (path, password, ownEmail) => invoke('smime_import_file', { path, password, ownEmail }),
        exportText: (fingerprint) => invoke('smime_export', { fingerprint }),
        exportFile: (fingerprint, path) => invoke('smime_export_file', { fingerprint, path }),
        remove: (fingerprint) => invoke('smime_delete', { fingerprint }),
      },
    },
    contacts: {
      books: () => invoke('contact_books'),
      list: (query, bookId, offset, limit) => invoke('contacts_list', { query, bookId, offset, limit }),
      get: (id) => invoke('contact_get', { id }),
      save: (contact) => invoke('contact_save', { contact }),
      remove: (id) => invoke('contact_delete', { id }),
      export: (bookId, path) => invoke('contacts_export', { bookId, path }),
      duplicates: () => invoke('contacts_duplicates'),
      merge: (ids) => invoke('contacts_merge', { ids }),
      groups: () => invoke('contact_groups'),
      createGroup: (bookId, name, contactIds) => invoke('contact_group_create', { bookId, name, contactIds }),
      renameGroup: (id, name) => invoke('contact_group_rename', { id, name }),
      deleteGroup: (id) => invoke('contact_group_delete', { id }),
      addToGroup: (id, contactIds, emails) => invoke('contact_group_add', { id, contactIds, emails: emails ?? [] }),
      removeFromGroup: (id, contactIds, emails) => invoke('contact_group_remove', { id, contactIds, emails }),
    },
    tasks: {
      lists: () => invoke('task_lists'),
      query: (view, includeCompleted) => invoke('tasks_query', { view, includeCompleted }),
      due: (from, to) => invoke('tasks_due', { from, to }),
      get: (id) => invoke('task_get', { id }),
      subtasks: (id) => invoke('task_subtasks', { id }),
      create: (input) => invoke('task_create', { input }),
      update: (id, input) => invoke('task_update', { id, input }),
      complete: (id, completed) => invoke('task_complete', { id, completed }),
      reorder: (id, beforeId) => invoke('task_reorder', { id, beforeId: beforeId ?? null }),
      remove: (id) => invoke('task_delete', { id }),
      restore: (id) => invoke('task_restore', { id }),
      createList: (accountId, name) => invoke('task_list_create', { accountId: accountId ?? null, name }),
      renameList: (id, name) => invoke('task_list_rename', { id, name }),
      removeList: (id) => invoke('task_list_delete', { id }),
      clearCompleted: (listId) => invoke('tasks_clear_completed', { listId }),
    },
    calendar: {
      list: () => invoke('calendars'),
      setVisible: (id, visible) => invoke('calendar_set_visible', { id, visible }),
      setColor: (id, color) => invoke('calendar_set_color', { id, color }),
      subscribe: (url) => invoke('calendar_subscribe', { url }),
      refresh: (id) => invoke('calendar_refresh', { id }),
      unsubscribe: (id) => invoke('calendar_unsubscribe', { id }),
      occurrences: (from, to) => invoke('occurrences', { from, to }),
      birthdays: () => invoke('birthdays'),
      detail: (eventId, recurrenceId) => invoke('event_detail', { eventId, recurrenceId }),
      create: (input) => invoke('event_create', { input }),
      update: (eventId, recurrenceId, scope, input) => invoke('event_update', { eventId, recurrenceId, scope, input }),
      move: (eventId, recurrenceId, scope, start, end) => invoke('event_move', { eventId, recurrenceId, scope, start, end }),
      remove: (eventId, recurrenceId, scope) => invoke('event_delete', { eventId, recurrenceId, scope }),
      respond: (eventId, status, comment) => invoke('event_respond', { eventId, status, comment: comment ?? null }),
      invite: (messageId) => invoke('invite_info', { messageId }),
      respondInvite: (messageId, status, comment) => invoke('invite_respond', { messageId, status, comment: comment ?? null }),
      proposeTime: (messageId, status, start, end, comment) => invoke('invite_propose', { messageId, status, start, end, comment: comment ?? null }),
      proposal: (messageId) => invoke('proposal_info', { messageId }),
      acceptProposal: (messageId) => invoke('proposal_accept', { messageId }),
      declineProposal: (messageId, comment) => invoke('proposal_decline', { messageId, comment: comment ?? null }),
      freeBusy: (calendarId, emails, from, to) => invoke('free_busy', { calendarId, emails, from, to }),
    },

    ai: {
      config: () => invoke('ai_config'),
      setConfig: (settings, apiKey) => invoke('ai_set_config', { settings, apiKey: apiKey ?? null }),
      presets: () => invoke('ai_presets'),
      models: (settings, apiKey) => invoke('ai_models', { settings: settings ?? null, apiKey: apiKey ?? null }),
      test: (settings, apiKey) => invoke('ai_test', { settings, apiKey: apiKey ?? null }),
      run: (task, onEvent) => {
        const runId = `run-${Date.now()}-${Math.random().toString(36).slice(2)}`;
        const channel = new Channel<T.AiEvent>();
        channel.onmessage = (e) => onEvent?.(e);
        const promise = invoke<string>('ai_run', { runId, task, onEvent: channel });
        return { promise, cancel: () => void invoke('ai_cancel', { runId }) };
      },
    },

    window: {
      minimize: () => win.minimize(),
      toggleMaximize: () => win.toggleMaximize(),
      close: () => win.close(),
      isMaximized: () => win.isMaximized(),
      onResized: (cb) => {
        let un: (() => void) | null = null;
        win.onResized(() => cb()).then((u) => (un = u));
        return () => un?.();
      },
      setTitle: (title) => win.setTitle(title),
      setZoom: (level) => getCurrentWebview().setZoom(level),
      onCloseRequested: (cb) => {
        let un: (() => void) | null = null;
        let cancelled = false;
        // The window closes once the promise is done (Tauri destroys it then).
        win.onCloseRequested(() => cb()).then((u) => (cancelled ? u() : (un = u)));
        return () => {
          cancelled = true;
          un?.();
        };
      },
    },

    windows: {
      open: (kind, id, title) => invoke('window_open', { kind, id, title }),
      focus: (kind, id) => invoke('window_focus', { kind, id }),
      handOver: (toast) => invoke('window_hand_over', { toast }),
      onHandOver: (cb) => subscribe<T.HandOver>('hand-over', cb),
      onSetting: (cb) => subscribe<{ key: string; value: unknown }>('setting', (p) => cb(p.key, p.value)),
    },
  };
}
