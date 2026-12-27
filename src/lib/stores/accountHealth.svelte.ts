// Accounts that need attention: signed out (the server wants a new sign-in), failing to sync, or
// unable to reach their server while the network is up; or the mailbox on Envelope's server is
// full. Shown above the message list and in the
// account's entry in Settings.

import { api } from '../api';
import type { Account } from '../api';
import { mail } from './mail.svelte';
import { dialogs } from './dialogs.svelte';
import { errorMessage, MAILBOX_FULL, SERVER_WAITS, toasts } from './toasts.svelte';
import { ui } from './ui.svelte';
import { formatCount, t } from '../i18n';

/** Failed attempts in a row before an unreachable server is worth a banner (about 15 s of retries). */
const UNREACHABLE_AFTER = 3;

export type Problem = 'signIn' | 'error' | 'unreachable' | 'full' | 'waits';
type Lack = 'google' | 'signIn' | 'again';

/** What the interface calls an account. */
export const accountName = (a: Account) => a.label ?? a.email;

/** Mail domains of Microsoft for everybody. */
export const OUTLOOK = /^(outlook|hotmail|live|msn|passport)\.[a-z.]+$/;

/** Whether an account can open mailboxes that are shared with its owner: those are at Microsoft 365, for organizations. */
export const opensShared = (a: Account) => a.kind === 'microsoft' && !a.config.sharedThrough && !OUTLOOK.test(a.email.split('@')[1]?.toLowerCase() ?? '');

/** The server an account syncs with, for "can't reach …". */
export function serverOf(a: Account): string {
  if (a.kind === 'exchange') {
    try {
      return new URL(a.config.exchange?.ewsUrl ?? '').host;
    } catch {
      return a.config.exchange?.ewsUrl ?? '';
    }
  }
  if (a.kind === 'microsoft') return 'Microsoft 365';
  return a.config.imap?.host ?? (a.kind === 'gmail' ? 'imap.gmail.com' : a.email.split('@')[1] ?? '');
}

class AccountHealth {
  /** Problems the user put away: account id → which (shown again once it changes or comes back). */
  dismissed = $state<Record<number, Problem>>({});
  /** Whether the computer has a network: when it has none, every account is offline, which says enough. */
  online = $state(typeof navigator === 'undefined' || navigator.onLine);

  constructor() {
    if (typeof window === 'undefined') return;
    window.addEventListener('online', () => (this.online = true));
    window.addEventListener('offline', () => (this.online = false));
  }

  /** What is wrong with an account, when it is worth telling. */
  problem(a: Account): Problem | null {
    const s = a.sync;
    if (!a.enabled) return null;
    if (s.state === 'authError') return 'signIn';
    if (s.state === 'error') return s.message === MAILBOX_FULL ? 'full' : 'error';
    if (s.state === 'offline' && s.message === SERVER_WAITS) return 'waits';
    if (s.state === 'offline' && (s.failures ?? 0) >= UNREACHABLE_AFTER && this.online) return 'unreachable';
    return null;
  }

  /** Accounts whose problem is shown above the message list. */
  alerts = $derived(mail.accounts.filter((a) => {
    const p = this.problem(a);
    // All accounts share the room there is: that is said once.
    if (p === 'full' && a !== mail.accounts.find((x) => this.problem(x) === 'full')) return false;
    // One sign-in opens both.
    const opener = this.openerOf(a);
    if (p === 'signIn' && opener && this.problem(opener) === p) return false;
    return p != null && this.dismissed[a.id] !== p;
  }));

  /** The account that opens a mailbox which is shared with the person. */
  openerOf(a: Account): Account | undefined {
    return a.config.sharedThrough ? mail.accountById.get(a.config.sharedThrough) : undefined;
  }

  /** Whether Google's own sign-in is there to be offered; `null` before anybody asked. */
  private google = $state<boolean | null>(null);

  /** An app password opens mail and nothing else: calendar, contacts and tasks stay with Google. */
  isMailOnly = (a: Account) => a.enabled && a.kind === 'gmail' && a.config.auth === 'password';

  /** The account whose calendars and contacts somebody signs in to (`CalendarSignIn.svelte`). */
  calendarsOf = $state.raw<Account | null>(null);

  /** What its calendar, contacts and tasks wait for: Google's sign-in, one of their own, or that one again. */
  lacks(a: Account): Lack | null {
    if (!a.enabled) return null;
    if (a.davSignIn) return 'signIn';
    // Signed in with those of the mail, a new password for that brings them back.
    if (a.davRefused && (a.config.davUsername || a.sync.state !== 'authError')) return 'again';
    return this.google && this.isMailOnly(a) ? 'google' : null;
  }

  lackText(a: Account): string {
    const name = accountName(a);
    const lack = this.lacks(a);
    if (lack === 'google') return t('mailOnly.text', { name });
    return t(lack === 'again' ? 'calendarSignIn.refused' : 'calendarSignIn.missing', { name });
  }

  /** What the button beside it says. */
  lackButton(a: Account): string {
    const lack = this.lacks(a);
    if (lack === 'google') return t('onboarding.oauthTitle', { provider: 'Google' });
    return t(lack === 'again' ? 'accountAlert.signInButton' : 'calendarSignIn.connect');
  }

  fill(a: Account) {
    if (this.lacks(a) === 'google') this.toGoogle(a);
    else this.calendarsOf = a;
  }

  /** Refused sign-ins that were put away: said again in the next session. */
  private later = $state<number[]>([]);

  /** Accounts for whom the calendar, the contacts and the tasks say why they show nothing, or nothing new. */
  lacking = $derived(mail.accounts.filter((a) => {
    const lack = this.lacks(a);
    return lack && !(lack === 'again' ? this.later : ui.settings.mailOnlyAccounts).includes(a.id);
  }));

  /** Finds out what to offer, once it matters to someone. */
  look() {
    if (this.google != null || !mail.accounts.some(this.isMailOnly)) return;
    this.google = false;
    api.info().then(
      (info) => (this.google = info.googleConfigured),
      () => (this.google = null),
    );
  }

  /** The person wants only the mail of this account. */
  leaveMailOnly(a: Account) {
    if (this.lacks(a) === 'again') this.later = [...this.later, a.id];
    else ui.set('mailOnlyAccounts', [...ui.settings.mailOnlyAccounts.filter((id) => mail.accountById.has(id)), a.id]);
  }

  /** Google's own sign-in in place of the app password. The mail that is here stays. */
  async toGoogle(a: Account) {
    try {
      await api.addOAuthAccount('google', a.email);
      await mail.loadAccounts();
      const now = mail.accountById.get(a.id);
      if (now && !this.isMailOnly(now)) toasts.show(t('mailOnly.changed', { name: accountName(a) }), { kind: 'success' });
    } catch (e) {
      if ((e as { kind?: string })?.kind !== 'cancelled') toasts.error(errorMessage(e));
    }
  }

  /** Archived mail is only in Gmail's All Mail, which its owner hides from other apps. */
  hidesArchive(a: Account): boolean {
    return a.enabled && a.kind === 'gmail' && a.sync.state === 'idle' && !!mail.roleFolder(a.id, 'inbox') && !mail.byLabel(a);
  }

  /** What an account is doing, in a few words. */
  doing(a: Account): string {
    const s = a.sync;
    switch (s.state) {
      case 'connecting':
        return t('sidebar.syncConnecting');
      case 'syncing':
        if (s.total) return t('coming.older', { done: formatCount(Math.min(s.fetched ?? 0, s.total)), total: formatCount(s.total) });
        return s.progress != null ? t('sidebar.syncPercent', { percent: Math.round(s.progress * 100) }) : t('sidebar.syncRunning');
      case 'offline':
        return s.message === SERVER_WAITS ? t('accountAlert.serverWaits') : t('sidebar.syncOffline');
      case 'authError':
        return t('sidebar.syncSignInNeeded');
      case 'error':
        return errorMessage(s.message);
      default:
        return t('sidebar.syncUpToDate');
    }
  }

  /** The banner's sentence. */
  text(a: Account): string {
    const name = accountName(a);
    switch (this.problem(a)) {
      case 'signIn':
        return t('accountAlert.signIn', { name });
      case 'unreachable':
        return t('accountAlert.unreachable', { name, server: serverOf(a) || name });
      case 'full':
        return t('accountAlert.full');
      case 'waits':
        return t('accountAlert.waits', { name });
      default:
        return t('accountAlert.error', { name });
    }
  }

  dismiss(a: Account) {
    const p = this.problem(a);
    if (p) this.dismissed[a.id] = p;
  }

  /** Forgets dismissed problems of accounts that recovered, so they show if they come back. */
  forgetRecovered() {
    for (const a of mail.accounts) {
      if (this.dismissed[a.id] && this.problem(a) !== this.dismissed[a.id]) delete this.dismissed[a.id];
    }
  }

  /** Tries to sync the account again now. */
  retry(a: Account) {
    api.syncNow(a.id);
    toasts.show(t('accountAlert.retrying', { name: accountName(a) }));
  }

  /** The whole error message, with Retry. */
  async details(a: Account) {
    const message = a.sync.state === 'error' || a.sync.state === 'offline' || a.sync.state === 'authError' ? a.sync.message : '';
    const again = await dialogs.confirm({
      title: this.text(a),
      message: t(this.problem(a) === 'unreachable' ? 'accountAlert.unreachableHelp' : 'accountAlert.errorHelp'),
      detail: message || undefined,
      confirmLabel: t('accountAlert.retry'),
    });
    if (again) this.retry(a);
  }

  /** Signs an account in again: a new password, or Google's or Microsoft's sign-in in the browser. */
  async signIn(a: Account) {
    try {
      if (a.config.auth === 'password') {
        const pw = await dialogs.prompt({ title: t('settings.accounts.newPassword', { email: a.email }), type: 'password', confirmLabel: t('settings.accounts.signInAgain') });
        if (!pw) return;
        await api.updateAccount(a.id, { password: pw });
      } else {
        await api.addOAuthAccount(a.config.auth === 'oAuthGoogle' ? 'google' : 'microsoft', (this.openerOf(a) ?? a).email);
      }
      await mail.loadAccounts();
      toasts.show(t('settings.accounts.signedInAgain'), { kind: 'success' });
    } catch (e) {
      // Given up by the person: no error.
      const kind = (e as { kind?: string })?.kind;
      if (kind === 'auth' && a.config.auth === 'password' && a.kind !== 'exchange') toasts.error(t('onboarding.errorRefused'));
      else if (kind !== 'cancelled') toasts.error(errorMessage(e));
    }
  }
}

export const health = new AccountHealth();
