import { MediaQuery } from 'svelte/reactivity';
import { api } from '../api';
import type { SortOrder } from '../api';
import { setLanguage, t, type LanguageSetting } from '../i18n';
import { shape } from './shape.svelte';
import { toasts } from './toasts.svelte';
import { mac } from '../utils/keys';
import { zoomPercent, zoomStep } from '../utils/zoom';

export type Theme = 'system' | 'light' | 'dark';
export type Density = 'comfortable' | 'compact';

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

/** A search kept. */
export interface SavedSearch {
  id: string;
  name: string;
  query: string;
}

/** User preferences persisted through the backend settings store. */
export interface Settings {
  /** Interface language; 'system' follows the desktop's preferred languages. */
  language: LanguageSetting;
  theme: Theme;
  density: Density;
  /** How large every window draws everything (1 = 100%). */
  zoom: number;
  splitInbox: boolean;
  /** Replies are listed with what they answer; off, the list shows messages one by one. */
  conversationView: boolean;
  /** The order of each list that isn't the newest first (see look/mail/boxes.ts). */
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
  sendAndArchive: boolean;
  darkEmails: boolean;
  weekStart: number; // 0 = Sunday, 1 = Monday, 6 = Saturday
  defaultCalendarId: number | null;
  defaultEventMinutes: number;
  defaultAlarm: number; // minutes before; -1 = none
  showDeclined: boolean;
  /** Open tasks with a due date appear in the calendar. */
  calendarTasks: boolean;
  /** The day and week views show the hours of `secondTimeZone` too. */
  showSecondTimeZone: boolean;
  /** An IANA zone ("America/New_York"). */
  secondTimeZone: string;
  /** Where new tasks go outside a list (the last list chosen there). */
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
  /** Searches kept. */
  savedSearches: SavedSearch[];
  /** Gmail accounts whose owner wants only their mail here: the hint at Google's sign-in is put away. */
  mailOnlyAccounts: number[];
  /** The last searches made, newest first. */
  recentSearches: string[];
  /** Closing the window keeps Envelope running in the tray, or as every app does on a Mac. */
  closeToTray: boolean;
  aiEnabled: boolean;
  /** What one has chosen for how each account looks, by its address. */
  accountLooks: Record<string, AccountLook>;
  /** One's own pictures for accounts, as small `data:` addresses, the last one first. */
  accountPictures: string[];
  /** The pattern of the account one looks through lies on the window. */
  lining: boolean;
  /** After a conversation left the list: the next one, or the list. */
  afterMove: 'next' | 'list';
  /** What becomes of a conversation one pulls to the left: `trash`, or else the archive. */
  swipeLeft: string;
}

/** The icon of an account (see look/kit/signs.ts), and its pattern. */
export interface AccountLook {
  sign?: string;
  lining?: number;
}

export const defaultSettings: Settings = {
  language: 'system',
  theme: 'system',
  density: 'comfortable',
  zoom: 1,
  splitInbox: true,
  conversationView: true,
  sortOrders: {},
  markReadDelayMs: 600,
  undoSendSeconds: 5,
  loadRemoteImages: 'always',
  trustedSenders: [],
  defaultReply: 'reply',
  notifications: true,
  calendarNotifications: true,
  taskNotifications: true,
  nativeTitlebar: false,
  sendAndArchive: false,
  darkEmails: false,
  weekStart: 1,
  defaultCalendarId: null,
  defaultEventMinutes: 60,
  defaultAlarm: 10,
  showDeclined: true,
  calendarTasks: true,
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
  closeToTray: __TARGET__ === 'desktop' && mac,
  aiEnabled: true,
  accountLooks: {},
  accountPictures: [],
  lining: true,
  afterMove: 'next',
  swipeLeft: 'archive',
};

/** What another part of the app may want to have on screen. */
export type Shown = 'mail' | 'calendar' | 'contacts' | 'tasks' | 'settings' | 'addAccount' | 'news';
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
 * A phone, or a window as small as one: narrow, or a touch screen as low as a phone held sideways. (One that is wider
 * than any of them is a tablet whose keyboard is open.) One that unfolds is a phone in all its sizes; a computer whose
 * screen folds is larger than that. The desktop app never is one, however small its window or large its zoom.
 */
const PHONE = '(max-width: 700px), (pointer: coarse) and (max-height: 500px) and (max-width: 960px)';
const UNFOLDED = '(max-width: 900px), (max-height: 900px)';
const fits = (query: string) => typeof matchMedia !== 'undefined' && matchMedia(query).matches;
const small = () => __TARGET__ !== 'desktop' && (fits(PHONE) || (shape.bends && fits(UNFOLDED)));

class Ui {
  /** This window, and the conversation or draft it is for. */
  readonly window: WindowKind;
  readonly windowId: number | null;
  /** What was asked for with `open`; the window shows it, and takes it from here (look/Look.svelte). */
  asked = $state<{ what: Shown; tab?: string } | null>(null);
  /** The part of the Encryption tab to show (from a message encrypted to a key or certificate not here). */
  encryptionPart = $state<'openpgp' | 'smime' | null>(null);
  /** A rule to open in the rules editor (from "Create rule…" on a message). */
  rulesDraft = $state<MailRule | null>(null);
  private narrow = new MediaQuery(PHONE, small());
  private modest = new MediaQuery(UNFOLDED, fits(UNFOLDED));
  settings = $state<Settings>({ ...defaultSettings });
  systemDark = $state(typeof matchMedia !== 'undefined' && matchMedia('(prefers-color-scheme: dark)').matches);
  maximized = $state(false);

  isDark = $derived(this.settings.theme === 'dark' || (this.settings.theme === 'system' && this.systemDark));
  /** The toast saying how far the window is zoomed, while it shows. */
  private zoomToast = 0;

  constructor() {
    // A phone has one window: what asks for one of its own opens in it (utils/launch.ts).
    const w = small() ? { kind: 'main' as const, id: null } : windowOf();
    this.window = w.kind;
    this.windowId = w.id;
  }

  /** One thing at a time, and three drops to hold on to (look/phone). */
  get phone(): boolean {
    return __TARGET__ !== 'desktop' && (this.narrow.current || (shape.bends && this.modest.current));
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
  }

  /** `tab`: a page of the settings. */
  open(what: Shown, tab?: string) {
    this.asked = { what, tab };
  }
}

export const ui = new Ui();
