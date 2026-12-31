// The calendar as one wants it, and who may interrupt.
import { api } from '../../lib/api';
import type { NotifyMode } from '../../lib/api/types';
import { intlLocale } from '../../lib/i18n';
import { mail } from '../../lib/stores/mail.svelte';
import { errorMessage, toasts } from '../../lib/stores/toasts.svelte';
import { ui } from '../../lib/stores/ui.svelte';
import { vips } from '../../lib/stores/vips.svelte';
import { composing } from '../../lib/utils/format';
import { mac } from '../../lib/utils/keys';
import * as app from '../app';
import { after, calm } from '../kit/clock';
import { h } from '../kit/dom';
import { face } from '../kit/face';
import { I } from '../kit/icons';
import { sign } from '../kit/lens';
import { toggle } from '../kit/sheet';
import { person as about } from '../mail/more';
import { keep, set } from '../set';
import { calendars, calendarFor } from '../time/book';
import { cities } from '../time/city';
import { dye, show, tends } from '../time/which';
import { accounts, people, person, t } from '../world';
import { bool, folds, given, hint, link, one, opt, part, picks, press, row, small, title, words } from './kit';

/** A day of the week as one calls it. `n`: 0 is Sunday. */
const weekday = (n: number) => new Intl.DateTimeFormat(intlLocale(), { weekday: 'long' }).format(new Date(2024, 8, 1 + n));
const before = (m: number) => (m < 0 ? t('common.none') : !m ? t('settings.calendar.reminderAtStart') : m % 1440 === 0 ? t('settings.calendar.reminderDays', { count: m / 1440 }) : m % 60 === 0 ? t('settings.calendar.reminderHours', { count: m / 60 }) : t('settings.calendar.reminderMinutes', { count: m }));
const long = (m: number) => (m % 60 ? t('settings.calendar.lengthMinutes', { count: m }) : t('settings.calendar.lengthHours', { count: m / 60 }));

/** One more calendar, which somebody publishes at an address: holidays, a sports club, a school. The line unfolds where it stands. */
function subscribes(url: string | null, added: () => void) {
  const holder = h('div.subscribes');
  const line = () => link(I.plus, t('calendar.sidebar.subscribe'), () => folds.change(() => field('')));
  const field = (value: string) => {
    const says = h('p.hint', { role: 'status' }, t('calendar.subscribe.description'));
    const input = h<HTMLInputElement>('input', { type: 'url', inputMode: 'url', value, placeholder: t('calendar.subscribe.urlPlaceholder'), 'aria-label': t('calendar.subscribe.title'), autocomplete: 'off', autocapitalize: 'off', spellcheck: false, 'data-esc': '' });
    const go = h<HTMLButtonElement>('button.soft.push', { type: 'button', onclick: () => void ask() }, t('calendar.subscribe.subscribe'));
    const ask = async () => {
      const at = input.value.trim();
      if (!at || go.disabled) return;
      go.disabled = true;
      holder.classList.add('busy');
      try {
        const c = await api.calendar.subscribe(at);
        await app.time.book.calendars();
        app.toast.say('cal', () => t('calendar.subscribe.subscribed', { name: c.name }), false, 2800);
        added();
      } catch (e) {
        folds.change(() => (says.textContent = errorMessage(e)));
        says.classList.add('wrong');
        go.disabled = false;
        input.focus();
      }
      holder.classList.remove('busy');
    };
    input.addEventListener('keydown', (e) => {
      if (composing(e)) return;
      if (e.key === 'Escape' && !input.value) return e.stopPropagation(), folds.change(() => holder.replaceChildren(line()));
      if (e.key !== 'Enter') return;
      e.preventDefault();
      e.stopPropagation();
      void ask();
    });
    holder.replaceChildren(h('b', null, t('calendar.subscribe.title')), h('div.one-line', null, input, go), says);
    const goes = () => input.focus({ preventScroll: true });
    goes();
    // It may only come into the page with everything else.
    if (document.activeElement !== input) after(calm() ? 0 : 60, goes);
  };
  url === null ? holder.append(line()) : field(url);
  return holder;
}
/** `url`: somebody has pressed on the address of a calendar somewhere. */
export function calendar(url: string | null = null) {
  const s = ui.settings;
  const mine = calendars.filter((c) => c.real && !c.real.readOnly && c.real.kind !== 'subscription');
  const called = (id: string) => { const c = calendars.find((x) => x.id === id)!; const a = accounts.find((x) => x.id === c.to); return a && accounts.length > 1 && a.name !== c.name ? `${c.name} (${a.name})` : c.name; };
  const zone = given(() => ui.settings.showSecondTimeZone, cities(() => ui.settings.secondTimeZone, '', (z) => (set.zone = z)).el);
  const second = bool(t('settings.calendar.secondTimeZone'), t('settings.calendar.secondTimeZoneDesc'), s.showSecondTimeZone, (v) => folds.change(() => (ui.set('showSecondTimeZone', v), zone.tell())));
  return [
    title(t('settings.tab.calendar')),
    one(t('settings.calendar.weekStart'), '', ([6, 0, 1] as const).map((n) => [n, weekday(n)] as const), s.weekStart, (v) => ui.set('weekStart', v)),
    bool(t('look.cal.weekends'), t('look.set.weekendsText'), set.ends, (v) => ((set.ends = v), keep(), app.time.weekly())),
    bool(t('settings.calendar.weekNumbers'), t('settings.calendar.weekNumbersDesc'), s.calendarWeekNumbers, (v) => (set.weeks = v)),
    mine.length > 1 ? row(t('settings.calendar.defaultCalendar'), t('settings.calendar.defaultCalendarDesc'), picks(t('settings.calendar.defaultCalendar'), mine.map((c) => [c.id, called(c.id)] as const), String(s.defaultCalendarId ?? calendarFor() ?? ''), (v) => ui.set('defaultCalendarId', +v))) : null,
    one(t('settings.calendar.eventLength'), '', [15, 30, 45, 60, 90, 120].map((m) => [m, long(m)] as const), s.defaultEventMinutes, (v) => (set.long = v)),
    one(t('settings.calendar.reminder'), t('settings.calendar.reminderDesc'), [-1, 0, 5, 10, 15, 30, 60, 1440].map((m) => [m, before(m)] as const), s.defaultAlarm, (v) => (set.before = v)),
    bool(t('look.set.jobs'), t('look.set.jobsText'), s.calendarTasks, (v) => ((set.jobs = v), app.time.book.stale())),
    bool(t('settings.calendar.showDeclined'), '', s.showDeclined, (v) => ui.set('showDeclined', v)),
    second,
    zone,
    ((all = h('div')), fill(url), all),
  ];
}
let all: HTMLElement;
function fill(url: string | null = null) {
  const again = () => all.isConnected && folds.change(() => fill());
  all.replaceChildren(
    part(t('calendar.sidebar.calendars'), calendars.length ? calendars.map((c) => {
      const a = accounts.find((x) => x.id === c.to);
      const knob = toggle(!app.time.book.hidden.has(c.id), (on) => show(c.id, on), c.name);
      const more = c.real && small(I.more, t('common.more'), (from) => tends(c, from, again));
      return opt('.whole', { onclick: (e: Event) => !(e.target as Element).closest('button') && knob.click() }, h('div.with-dot', null, h('i.cal-dot', { style: { '--c': dye(c) } }), h('div', null, h('b', null, c.name), a && a.name !== c.name ? h('small', null, a.name) : null)), h('div.ends-with', null, more, knob));
    }) : hint(t('calendar.sidebar.empty')), subscribes(url, again)));
}

// ---------- Notifications ----------

/** Here, in this browser or on this phone: it has to be asked whether it may. */
function here() {
  const { push } = api.cloud!;
  const phone = api.platform === 'phone';
  const holder = h('div');
  const look = async () => {
    const now = await push.state().catch(() => 'unsupported' as const);
    const says = t(now === 'denied' ? (phone ? 'cloud.push.deniedHere' : 'cloud.push.denied') : now === 'unsupported' ? (phone ? 'cloud.push.nobody' : 'cloud.push.unsupported') : now === 'shared' ? 'cloud.push.shared' : 'cloud.push.desc');
    // Only the phone itself can say yes again. Back from there, it is looked at once more.
    const goes = phone && now === 'denied' ? press(t('cloud.push.toSettings'), () => {
      void push.enable();
      document.addEventListener('visibilitychange', function back() {
        if (document.hidden) return;
        document.removeEventListener('visibilitychange', back);
        void look();
      });
    }) : undefined;
    if (now !== 'on' && now !== 'off') return holder.replaceChildren(row(t('cloud.push.title'), says, goes));
    const el = bool(t('cloud.push.title'), says, now === 'on', (on) => {
      el.classList.add('busy');
      // The browser's own words are English, and meant for whoever writes pages.
      (on ? push.enable() : push.disable()).catch((e) => toasts.error(e instanceof DOMException ? t('cloud.push.failed') : errorMessage(e))).then(look);
    });
    holder.replaceChildren(el);
  };
  void look();
  return holder;
}
/** Whose letters may ring in an account. */
const LOUD: [NotifyMode, 'accountSettings.notifyAll' | 'accountSettings.notifyPeople' | 'accountSettings.notifyVips' | 'accountSettings.notifyNone'][] = [['all', 'accountSettings.notifyAll'], ['people', 'accountSettings.notifyPeople'], ['vips', 'accountSettings.notifyVips'], ['none', 'accountSettings.notifyNone']];
/** The ones one never wants to miss. */
export function important() {
  const el = h('div.vips');
  const fill = () => {
    const add = words(t('vip.add'), '', t('look.set.somebody'), (s) => {
      const m = /[^\s<>,;]+@[^\s<>,;]+\.[^\s<>,;]+/.exec(s)?.[0];
      const id = m ? person({ email: m, name: s.replace(m, '').replace(/[<>"]/g, '').trim() || null }) : Object.keys(people).find((k) => people[k].name.toLowerCase() === s.toLowerCase());
      if (!id || !people[id]?.mail) return void fill();
      void vips.set({ name: people[id].name === people[id].mail ? null : people[id].name, email: people[id].mail }, true).then(fill);
    });
    el.replaceChildren(...vips.list.map((v) => {
      const id = person({ email: v.email, name: v.name });
      const one: HTMLElement = h('button.vip', { type: 'button', title: v.email, onclick: () => about(id, one, null) }, face(id, 24), people[id].name);
      return one;
    }), h('label.vip.add', null, h('i', { html: I.plus }), add));
  };
  fill();
  return el;
}
export function notices() {
  const s = ui.settings;
  // A phone only ever has it as a page.
  const web = api.platform === 'web' || app.at.phone;
  const start = h('div');
  // What the computer it runs on can do.
  if (!web) void Promise.all([api.info(), api.autostart.get().catch(() => false)]).then(([info, auto]) => {
    const tray = info.trayAvailable ? bool(t('settings.general.closeToTray'), t(mac ? 'settings.general.closeToMenuBarDesc' : 'settings.general.closeToTrayDesc'), ui.settings.closeToTray, (v) => ui.set('closeToTray', v)) : null;
    folds.change(() => start.replaceChildren(...[tray, bool(t('settings.general.autostart'), t(mac ? 'settings.general.autostartMenuBarDesc' : info.trayAvailable ? 'settings.general.autostartTrayDesc' : 'settings.general.autostartDesc'), auto, (v) => {
      api.autostart.set(v).then(() => {
        // Whoever wants it to be there from the beginning doesn't want it to end with its window.
        if (v && tray && !ui.settings.closeToTray) tray.querySelector<HTMLElement>('.switch')!.click();
      }, (e) => toasts.error(errorMessage(e)));
    })].filter((x): x is HTMLElement => !!x)));
  });
  return [
    title(t('settings.tab.notifications')),
    web && api.cloud ? here() : null,
    bool(t('settings.notifications.newMail'), t('look.set.newMailText'), s.notifications, (v) => folds.change(() => (ui.set('notifications', v), whose.tell()))),
    bool(t('settings.calendar.eventReminders'), t('settings.calendar.eventRemindersDesc'), s.calendarNotifications, (v) => ui.set('calendarNotifications', v)),
    bool(t('look.set.dueJobs'), t('look.set.dueJobsText'), s.taskNotifications, (v) => ui.set('taskNotifications', v)),
    web ? null : bool(t('settings.notifications.sound'), t('settings.notifications.soundDesc'), s.notificationSound, (v) => ui.set('notificationSound', v)),
    start,
    ((whose = given(() => ui.settings.notifications,
      part(t('look.set.whose'), accounts.map((a) => {
        const el = row(a.name, app.at.phone ? '' : a.mail, picks(a.name, LOUD.map(([v, k]) => [v, t(k)] as const), a.real.config.notify ?? 'all', (notify) => {
          api.updateAccount(a.real.id, { config: { ...a.real.config, notify } }).then(() => mail.loadAccounts(), (e) => toasts.error(errorMessage(e))).then(() => again());
        }));
        el.firstElementChild!.classList.add('with-dot');
        el.firstElementChild!.replaceChildren(sign(a.id, 17), h('div', null, ...el.firstElementChild!.childNodes));
        return el;
      }), hint(t('accountSettings.notifyDesc'))),
      // Who they are only matters where they are what counts.
      mail.accounts.some((a) => a.config.notify === 'vips') ? part(t('vip.settingsTitle'), important()) : null))),
  ];
}
let whose: ReturnType<typeof given>;
/** Below the accounts it says who is important to one, as soon as that is what counts. */
function again() {
  const el = whose.querySelector('.vips')?.closest('.part') ?? null;
  const on = mail.accounts.some((a) => a.config.notify === 'vips');
  if (!!el === on || !whose.isConnected) return;
  folds.change(() => (on ? whose.firstElementChild!.append(part(t('vip.settingsTitle'), important())) : el!.remove()));
}
