import { MediaQuery } from 'svelte/reactivity';
import { api } from '../api';
import type { SortOrder } from '../api';
import { setLanguage, t, type LanguageSetting } from '../i18n';
import { toasts } from './toasts.svelte';
import { zoomPercent, zoomStep } from '../utils/zoom';

export type Theme = 'system' | 'light' | 'dark';
export type Density = 'comfortable' | 'compact';
/** Where an open conversation goes: beside the list, below it, or in its place. */
export type ReadingPane = 'right' | 'bottom' | 'off';

/** A reusable message body (with an optional subject). */
export interface Template {
  id: string;
  name: string;
  subject: string;
  html: string;
}

/** What a rule looks at. */
export type RuleField = 'from' | 'to' | 'subject' | 'any';
export type RuleOp = 'contains' | 'notContains' | 'is' | 'endsWith';
export interface RuleCondition {
  field: RuleField;
  op: RuleOp;
  value: string;
}
export type RuleAction =
  | { kind: 'move'; folderId: number }
  | { kind: 'label'; folderId: number }
  | { kind: 'archive' }
  | { kind: 'trash' }
  | { kind: 'spam' }
  | { kind: 'read' }
  | { kind: 'star' }
  | { kind: 'mute' };
/** A filter applied by the sync engine to newly arrived mail (stored as `ui.rules`). */
export interface MailRule {
  id: string;
  name: string;
  enabled: boolean;
  /** Only for this account; null = all accounts. */
  accountId: number | null;
  match: 'all' | 'any';
  conditions: RuleCondition[];
  actions: RuleAction[];
  /** Don't run later rules on a message this one matched. */
  stop: boolean;
}

/** A search kept in the sidebar. */
export interface SavedSearch {
  id: string;
  name: string;
  query: string;
}

/** What a swipe over a conversation of the list does (on a touch screen). */
export type SwipeAction = 'archive' | 'read' | 'trash' | 'star' | 'snooze' | 'move' | 'none';

/** User preferences persisted through the backend settings store. */
export interface Settings {
  /** Interface language; 'system' follows the desktop's preferred languages. */
  language: LanguageSetting;
  theme: Theme;
  accentHue: number;
  density: Density;
  /** How large every window draws everything (1 = 100%). */
  zoom: number;
  splitInbox: boolean;
  /** Replies are listed with what they answer; off, the list shows messages one by one. */
  conversationView: boolean;
  readingPane: ReadingPane;
  /** The order of each list not newest first, by `listKey`. */
  sortOrders: Record<string, SortOrder>;
  markReadDelayMs: number; // -1 = never automatically
  undoSendSeconds: number;
  loadRemoteImages: 'ask' | 'always' | 'never';
  trustedSenders: string[];
  defaultReply: 'reply' | 'replyAll';
  notifications: boolean;
  calendarNotifications: boolean;
  /** Notify when a task due at a time of day comes due. */
  taskNotifications: boolean;
  nativeTitlebar: boolean;
  showAvatars: boolean;
  previewLines: number;
  sendAndArchive: boolean;
  darkEmails: boolean;
  weekStart: number; // 0 = Sunday, 1 = Monday, 6 = Saturday
  defaultCalendarId: number | null;
  defaultEventMinutes: number;
  defaultAlarm: number; // minutes before; -1 = none
  showDeclined: boolean;
  /** Open tasks with a due date appear in the calendar. */
  calendarTasks: boolean;
  /** The calendar says why tasks of Google have no time, until that is dismissed. */
  taskTimeTip: boolean;
  /** The day and week views show the hours of `secondTimeZone` too. */
  showSecondTimeZone: boolean;
  /** An IANA zone ("America/New_York"). */
  secondTimeZone: string;
  /** Where quick add puts tasks outside a list (the last list chosen there). */
  defaultTaskListId: number | null;
  templates: Template[];
  rules: MailRule[];
  /** New-mail notifications play the desktop's new-mail sound. */
  notificationSound: boolean;
  /** Envelope looks for newer versions on GitHub, and keeps itself up to date where it can. */
  checkUpdates: boolean;
  /** The newer version whose notice was put away. */
  dismissedUpdate: string;
  /** The version that ran here last, for the next one to say that it is another. */
  lastVersion: string;
  /** The calendar shows the birthdays from the address books. */
  calendarBirthdays: boolean;
  /** The calendar shows week numbers (ISO 8601). */
  calendarWeekNumbers: boolean;
  /** Senders unsubscribed from in Subscriptions, by address, with when. */
  unsubscribed: Record<string, number>;
  /** Searches kept in the sidebar. */
  savedSearches: SavedSearch[];
  /** Gmail accounts whose owner wants only their mail here: the hint at Google's sign-in is put away. */
  mailOnlyAccounts: number[];
  /** The last searches made, newest first. */
  recentSearches: string[];
  /** Closing the window keeps Envelope running in the tray. */
  closeToTray: boolean;
  sidebarWidth: number;
  listWidth: number;
  /** The list's height with the reading pane below it. */
  listHeight: number;
  aiEnabled: boolean;
  /** Swiping a conversation of the list to the left, and to the right. */
  swipeLeft: SwipeAction;
  swipeRight: SwipeAction;
}

export const defaultSettings: Settings = {
  language: 'system',
  theme: 'system',
  accentHue: 250,
  density: 'comfortable',
  zoom: 1,
  splitInbox: true,
  conversationView: true,
  readingPane: 'right',
  sortOrders: {},
  markReadDelayMs: 600,
  undoSendSeconds: 5,
  loadRemoteImages: 'ask',
  trustedSenders: [],
  defaultReply: 'reply',
  notifications: true,
  calendarNotifications: true,
  taskNotifications: true,
  nativeTitlebar: false,
  showAvatars: true,
  previewLines: 1,
  sendAndArchive: false,
  darkEmails: false,
  weekStart: 1,
  defaultCalendarId: null,
  defaultEventMinutes: 60,
  defaultAlarm: 10,
  showDeclined: true,
  calendarTasks: true,
  taskTimeTip: true,
  showSecondTimeZone: false,
  secondTimeZone: 'UTC',
  defaultTaskListId: null,
  templates: [],
  notificationSound: true,
  unsubscribed: {},
  checkUpdates: true,
  dismissedUpdate: '',
  lastVersion: '',
  calendarBirthdays: true,
  calendarWeekNumbers: false,
  savedSearches: [],
  mailOnlyAccounts: [],
  recentSearches: [],
  rules: [],
  closeToTray: false,
  sidebarWidth: 236,
  listWidth: 392,
  listHeight: 420,
  aiEnabled: true,
  swipeLeft: 'archive',
  swipeRight: 'read',
};

export type View = 'mail' | 'calendar' | 'contacts' | 'tasks';
export type Overlay = null | 'settings' | 'palette' | 'shortcuts' | 'onboarding' | 'addAccount' | 'ask' | 'subscriptions' | 'news';
/** A window: the main one, or one of its own for a conversation or a message being written. */
export type WindowKind = 'main' | 'thread' | 'compose';

/** Which window this is, from its address (`?window=thread&id=12`, see src-tauri/src/windows.rs). */
function windowOf(): { kind: WindowKind; id: number | null } {
  const params = new URLSearchParams(typeof location === 'undefined' ? '' : location.search);
  const kind = params.get('window');
  const id = Number(params.get('id'));
  return { kind: kind === 'thread' || kind === 'compose' ? kind : 'main', id: Number.isInteger(id) && id > 0 ? id : null };
}

/**
 * A phone, or a window as small as one: narrow, or a touch screen as low as a phone held sideways.
 * The desktop app never is one, however small its window or large its zoom.
 */
const PHONE = '(max-width: 700px), (pointer: coarse) and (max-height: 500px)';
const small = () => __TARGET__ !== 'desktop' && typeof matchMedia !== 'undefined' && matchMedia(PHONE).matches;

class Ui {
  /** This window, and the conversation or draft it is for. */
  readonly window: WindowKind;
  readonly windowId: number | null;
  view = $state<View>('mail');
  overlay = $state<Overlay>(null);
  /** While `overlay` is `addAccount`: it is about a shared mailbox, which this account opens. */
  sharedThrough = $state<number | null>(null);
  settingsTab = $state('general');
  /** On a phone: a section of the settings has the screen (else the list of them). */
  settingsInside = $state(false);
  /** The part of the Encryption tab to show (from a message encrypted to a key or certificate not here). */
  encryptionPart = $state<'openpgp' | 'smime' | null>(null);
  /** A rule to open in the rules editor (from "Create rule…" on a message). */
  rulesDraft = $state<MailRule | null>(null);
  sidebarCollapsed = $state(false);
  /** In a narrow window (half a screen): the sidebar is a rail of icons, and opens over the rest on demand. */
  private wide = new MediaQuery('min-width: 1200px', true);
  /** Narrower still: the conversation list and the open conversation take turns instead of sharing the window. */
  private roomy = new MediaQuery('min-width: 1000px', true);
  private narrow = new MediaQuery(PHONE, small());
  private coarse = new MediaQuery('(pointer: coarse)', false);
  /** The rail's full sidebar is open over the window. */
  railOpen = $state(false);
  /** On a phone: the search has the screen. */
  searchOpen = $state(false);
  settings = $state<Settings>({ ...defaultSettings });
  systemDark = $state(typeof matchMedia !== 'undefined' && matchMedia('(prefers-color-scheme: dark)').matches);
  maximized = $state(false);
  focusSearch = $state(0);
  askAi = $state('');

  isDark = $derived(this.settings.theme === 'dark' || (this.settings.theme === 'system' && this.systemDark));
  /** Told of settings another window changed. */
  private listeners = new Set<(key: keyof Settings) => void>();
  /** The toast saying how far the window is zoomed, while it shows. */
  private zoomToast = 0;

  constructor() {
    // A phone has one window: what asks for one of its own opens in it (utils/launch.ts).
    const w = small() ? { kind: 'main' as const, id: null } : windowOf();
    this.window = w.kind;
    this.windowId = w.id;
    if (__TARGET__ !== 'desktop' && typeof matchMedia !== 'undefined') {
      // What phone.css goes by, also before there is a component on screen.
      const root = document.documentElement;
      const mark = () => {
        if (small()) root.dataset.layout = 'phone';
        else delete root.dataset.layout;
        root.toggleAttribute('data-touch', small() || matchMedia('(pointer: coarse)').matches);
      };
      mark();
      for (const query of [PHONE, '(pointer: coarse)']) matchMedia(query).addEventListener('change', mark);
    }
  }

  /** One screen at a time, with a bar of tabs below (components/phone, phone.css). */
  get phone(): boolean {
    return __TARGET__ !== 'desktop' && this.narrow.current;
  }

  /** Used with a finger: targets are large, and nothing waits for a pointer to hover. */
  get touch(): boolean {
    return this.phone || (__TARGET__ !== 'desktop' && this.coarse.current);
  }

  get rail(): boolean {
    return !this.wide.current;
  }

  /** One pane at a time: the list, or the conversation opened from it (with no reading pane, or a narrow window). */
  get single(): boolean {
    return this.phone || !this.roomy.current || this.settings.readingPane === 'off';
  }

  /** The open conversation is below the list (of the main window). */
  get paneBelow(): boolean {
    return this.window === 'main' && !this.single && this.settings.readingPane === 'bottom';
  }

  /** Hidden by the person, so the views offer to show it again (the rail always shows); a phone never has it beside them. */
  get sidebarHidden(): boolean {
    return this.phone || (this.sidebarCollapsed && !this.rail);
  }

  /** Shows the sidebar again: beside the view, or over it on a phone. */
  showSidebar() {
    if (this.phone) this.railOpen = true;
    else this.sidebarCollapsed = false;
  }

  async load() {
    try {
      const stored = await api.settings();
      this.settings = { ...defaultSettings, ...(stored as Partial<Settings>) };
    } catch {
      /* first run */
    }
    await setLanguage(this.settings.language);
    if (typeof matchMedia !== 'undefined') {
      matchMedia('(prefers-color-scheme: dark)').addEventListener('change', (e) => (this.systemDark = e.matches));
    }
  }

  set<K extends keyof Settings>(key: K, value: Settings[K]) {
    this.settings[key] = value;
    api.setSetting(key, value).catch(() => {});
    if (key === 'theme') localStorage.setItem('envelope.theme', String(value));
    if (key === 'accentHue') localStorage.setItem('envelope.accent', String(value));
    if (key === 'nativeTitlebar') api.setDecorations(Boolean(value));
    if (key === 'language') setLanguage(value as LanguageSetting);
  }

  /**
   * Zooms every window a step in (+1) or out (−1), or back to 100% (0), and says how far in a toast
   * (one, kept up to date while the keys are pressed), with a way back to 100%.
   */
  zoom(step: 1 | -1 | 0) {
    const level = step === 0 ? 1 : zoomStep(this.settings.zoom, step);
    if (level !== this.settings.zoom) this.set('zoom', level);
    const message = t('zoom.level', { percent: zoomPercent(level) });
    const action = level === 1 ? undefined : { label: t('zoom.reset'), run: () => this.zoom(0) };
    if (toasts.items.some((x) => x.id === this.zoomToast)) toasts.update(this.zoomToast, { message, action });
    else this.zoomToast = toasts.show(message, { action, duration: 2500 });
  }

  /** A setting changed in another window: this one follows. */
  changedElsewhere(key: string, value: unknown) {
    if (!(key in defaultSettings) || JSON.stringify(this.settings[key as keyof Settings]) === JSON.stringify(value)) return;
    (this.settings as unknown as Record<string, unknown>)[key] = value;
    if (key === 'language') setLanguage(value as LanguageSetting);
    for (const listener of this.listeners) listener(key as keyof Settings);
  }

  /** Hears of settings changed in another window; returns how to stop. */
  onChangedElsewhere(listener: (key: keyof Settings) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  open(overlay: Overlay, tab?: string) {
    if (tab) this.settingsTab = tab;
    this.settingsInside = !!tab;
    this.sharedThrough = null;
    this.overlay = overlay;
  }

  /** Adds a mailbox that is shared with the person, and opens with the account `through`. */
  addShared(through: number) {
    this.open('addAccount');
    this.sharedThrough = through;
  }

  close() {
    this.overlay = null;
  }
}

export const ui = new Ui();
