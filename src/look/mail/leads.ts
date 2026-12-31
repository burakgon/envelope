// Where a word leads. Whoever looks for something doesn't always mean a letter: it may be somebody, a place, an
// appointment or something one wants to do or change. All of it is found with the same few letters.
import { api } from '../../lib/api';
import { intlLocale, type MessageKey } from '../../lib/i18n';
import { mail } from '../../lib/stores/mail.svelte';
import { compose } from '../../lib/stores/compose.svelte';
import { ui } from '../../lib/stores/ui.svelte';
import { vips } from '../../lib/stores/vips.svelte';
import { chord } from '../../lib/utils/keys';
import * as app from '../app';
import { h, type Own } from '../kit/dom';
import { I } from '../kit/icons';
import { after, calm } from '../kit/clock';
import { face } from '../kit/face';
import { badge, sign } from '../kit/lens';
import { theme } from '../me/looks';
import type { Place } from '../side';
import { NOW, account, accounts, beside, brief, dated, listed, people, span, t, timed, type Id, type Letter } from '../world';
import { show as open } from '../time/note';
import type { Note } from '../time/book';
import * as boxes from './boxes';
import { flat, LETTER, type Row } from './list';
import * as sieve from './sieve';
import type { Found } from './whom';

export interface Lead {
  id: string; name: string; sub: string; pre?: string; look: () => HTMLElement; key?: string; words: string;
  /** `row`: the one it stands in. */
  go: (row: Row) => void;
  /** It is what was asked for, and comes before anything else. */
  sure?: boolean;
}
const { time, list } = app;
export const glyph = (icon: Own) => () => h('span.face.what', { style: { '--s': '32px' }, html: icon });
/** Somewhere in the calendar, once it is there. */
const large = (f: () => void) => (app.at.place === 'calendar' || app.go('calendar'), after(calm() ? 0 : 60, f));
const place = (id: Place, name: string, icon: Own, key: string, words = ''): Lead => ({ id, name, sub: t('look.lead.place'), look: glyph(icon), key, words, go: () => app.go(id) });
const does = (id: string, name: string, sub: string, icon: Own, go: () => void, words = '', key?: string): Lead => ({ id, name, sub, look: glyph(icon), key, words, go });
/** Pages of the settings and whatever else says for itself where it is. */
export const others: (() => Lead[])[] = [];
/** Everything one can do or go to. Words of English find it in every language. */
const things = (): Lead[] => [
  does('write', t('palette.newMessage'), t('look.lead.write'), I.pen, () => void compose.new(), 'new compose mail write letter', 'C'),
  does('event', t('palette.newEvent'), t('look.lead.event'), I.plus, () => large(() => time.onnew()), `${t('palette.kw.newEvent')} appointment meeting schedule add`, 'C'),
  place('inbox', t('mailbox.inbox'), I.inbox, 'G I', 'inbox'),
  place('later', t('look.later'), I.clock, 'G L', `${t('mailbox.snoozed')} ${t('mailbox.outbox')} ${t('mailbox.scheduled')} later snoozed scheduled outbox`),
  place('starred', t('mailbox.starred'), I.stars, 'G S', 'starred favourites'),
  place('sent', t('mailbox.sent'), I.sent, 'G T', 'sent'),
  place('archive', t('mailbox.archive'), I.box, 'G A', 'archive done'),
  place('todo', t('look.todo'), I.todo, 'G K', `${t('tasks.palette.kwTasks')} to do tasks checklist`),
  place('people', t('search.people'), I.humans, 'G P', `${t('palette.kw.contacts')} contacts address book`),
  place('calendar', t('sidebar.modeCalendar'), I.days, '0', 'calendar'),
  ...(([['calendar.view.day', 'D'], ['look.cal.three', 'X'], ['calendar.view.week', 'W'], ['calendar.view.month', 'M'], ['look.cal.list', 'A']] as const).map(([name, key], i): Lead => does(`cal${i}`, t(name), t('look.lead.view'), i > 3 ? I.rows : I.days, () => large(() => (i > 3 ? time.list(true) : time.scale.pick(i))), `view ${['day', 'three days', 'week', 'month', 'agenda schedule upcoming'][i]} ${t('calendar.view.agenda')}`, key))),
  does('today', t('time.today'), t('look.lead.view'), I.calendar(new Date().getDate()), () => large(() => time.today()), 'today now', 'T'),
  ui.isDark
    ? does('light', t('palette.lightTheme'), t('look.lead.looks'), I.look, () => theme('light'), `${t('palette.kw.theme')} theme light day mode`)
    : does('dark', t('palette.darkTheme'), t('look.lead.looks'), I.look, () => theme('dark'), `${t('palette.kw.theme')} theme dark night mode`),
  does('filter', t('threadList.filter'), t('look.lead.filter'), I.sieve, () => (app.go(app.mailbox()), after(calm() ? 0 : 200, sieve.ask)), 'filter sort only', 'F'),
  does('read', t('palette.markAllRead'), app.nameOf(app.mailbox()), I.tick, () => (app.go(app.mailbox()), void app.quiet()), 'mark all read seen'),
  does('sync', t('palette.syncAll'), t('look.lens.check'), I.fetch, () => void api.syncNow(null), 'sync refresh fetch check mail'),
  does('account', t('sidebar.addAccount'), t('look.lead.account'), I.plus, () => app.side.lens.onadd(), 'add account new mailbox'),
  ...(!api.windowed ? [] : ([['palette.zoomIn', 1, '+'], ['palette.zoomOut', -1, '−'], ['palette.zoomReset', 0, '0']] as const).filter(([, by]) => by || ui.settings.zoom !== 1).map(([name, by, key]) => does(`zoom${by}`, t(name), '', I.grow, () => ui.zoom(by), `${t('palette.kw.zoom')} zoom bigger smaller text font size scale`, chord(`Ctrl ${key}`)))),
  ...(accounts.length > 1 ? accounts.map((a): Lead => ({ id: `only ${a.id}`, name: t('look.lead.only', { name: a.name }), sub: a.mail, look: () => h('span.face.what', { style: { '--s': '32px' } }, badge(a)), words: `account ${a.name}`, go: () => (app.go('inbox'), app.through(a.id)) })) : []),
  ...folders().map(({ shelf: s, icon, sub, words }): Lead => ({ id: `shelf ${s.key}`, name: s.name, sub, look: glyph(icon), words, go: () => app.goShelf(s) })),
  ...ui.settings.savedSearches.map((s): Lead => ({ id: `kept ${s.id}`, name: s.name, sub: s.name === s.query ? t('search.savedTitle') : s.query, look: glyph(I.search), words: `search ${s.query}`, go: () => app.seek(s.query) })),
  ...others.flatMap((f) => f()),
];
interface Shown { shelf: boxes.Shelf; icon: Own; sub: string; words: string; /** Where one looks if one looks in there. */ at: string }
/** Every folder, with those that are none. */
function folders(): Shown[] {
  const own = (key: string, name: string, icon: Own, words: string): Shown => ({ shelf: { key, name }, icon, sub: t('look.lead.place'), words, at: key === 'spam' ? 'junk' : key });
  return [
    own('drafts', t('mailbox.drafts'), I.drafts, 'drafts'),
    own('all', t('mailbox.all'), I.file, 'all mail everything'),
    ...(vips.list.length ? [own('vip', t('mailbox.vip'), I.stars16, 'vip important')] : []),
    own('spam', t('mailbox.junk'), I.junk, 'spam junk'),
    own('trash', t('mailbox.trash'), I.bin, 'trash bin deleted'),
    ...boxes.shelves().map((s): Shown => ({ shelf: s, icon: s.folder!.kind === 'label' ? I.tagged : I.folder, sub: accounts.length > 1 ? account(s.to!).name : t('sidebar.folders'), words: s.folder!.path, at: s.folder!.path })),
  ];
}

// ---------- What one can do with the letter one was at ----------

/** `l`: what lay open, or was marked, before one began to look for something. */
export function abouts(l: Letter | null): Lead[] {
  if (!l) return [];
  // The search shuts, and it is done where one sees it.
  const on = (f: (r: Row) => void) => () => {
    app.go(app.mailbox());
    after(calm() ? 0 : 160, () => f(list.rows.find((r) => r.letter === l && !r.gone) ?? app.lends(l)));
  };
  const about = (id: string, name: string, icon: Own, f: (r: Row) => void, words: string, key?: string) => does(`on ${id}`, name, l.subject, icon, on(f), words, key);
  const p = people[l.who];
  return [
    app.puts(l) === 'archive' ? about('archive', t('palette.archiveConversation'), I.box, (r) => app.archive(r, 'archive'), 'archive done', 'E') : about('inbox', t('look.lead.inbox'), I.inbox, (r) => app.archive(r, 'inbox'), 'inbox back unarchive restore', 'E'),
    about('trash', t('palette.deleteConversation'), I.trash, (r) => app.archive(r, 'trash'), 'delete remove bin', '#'),
    about('star', t('palette.toggleStar'), I.star, (r) => app.star(r), 'star flag favourite', 'S'),
    about('unread', t('look.lead.unread'), I.dot, (r) => app.unreadAgain(r), 'mark unread', 'U'),
    about('mute', t('palette.toggleMute'), I.mute, (r) => app.mute(r), 'mute quiet', 'M'),
    about('todo', t('tasks.palette.addToTasks'), I.todo, (r) => void app.todo(r), 'task to do add', 'T'),
    l.box === 'spam' ? about('ham', t('palette.notSpam'), I.shieldline, (r) => app.archive(r, 'inbox'), `${t('palette.kw.notSpam')} spam`, '!') : about('spam', t('palette.reportSpam'), I.shieldline, (r) => app.archive(r, 'spam'), `${t('palette.kw.reportSpam')} spam junk`, '!'),
    ...(p.machine || p.id === 'you' ? [] : [does('on vip', t(p.vip ? 'vip.removeNamed' : 'vip.addNamed', { name: p.name }), p.mail, I.stars16, () => void vips.set({ name: p.name, email: p.mail }, !p.vip), `${t('palette.kw.vip')} vip`)]),
    ...(!api.windowed ? [] : [about('window', t('view.openInWindow'), I.grow, () => void mail.openWindow(l.row), 'open window')]),
  ];
}

// ---------- Somebody, and something in the calendar ----------

const human = (id: Id): Lead => ({ id: `who ${id}`, name: people[id].name, sub: people[id].name === people[id].mail ? '' : people[id].mail, look: () => face(id, 32), words: people[id].mail, go: () => app.whom(id) });
const humans = (found: Found[]): Lead[] =>
  [...new Set([...Object.values(people).filter((p) => !p.machine && !p.fresh).map((p) => p.id), ...found.filter((f) => f.ids.length === 1 && !people[f.ids[0]].machine).map((f) => f.ids[0])])].filter((id) => id !== 'you' && id !== 'us').map(human);
const near = (e: Note) => {
  if (e.day === 0 && e.from <= NOW && e.to > NOW && !e.allDay) return t('look.lead.now');
  return new Intl.RelativeTimeFormat(intlLocale(), { numeric: 'auto' }).format(e.day, 'day');
};
/** An appointment, said in words. It is the answer to when. */
const answer = (e: Note): Lead => {
  const with_ = e.who.filter((x) => x !== 'you' && x !== 'us');
  const names = with_.slice(0, 3).map(brief);
  return {
    id: `at ${e.id}`, name: e.title, sub: e.allDay ? dated(e.day) : timed(dated(e.day), span(e.from, e.to)),
    pre: beside(e.place, names.length > 0 && !e.title.includes(names[0]) && t('look.ask.with', { names: listed(names) })),
    look: () => (with_.length ? face(with_[0], 32) : glyph(I.days)()), key: near(e), words: '',
    go: () => {
      const there = time.it === e.id && app.at.strip > 0;
      if (!app.at.strip) app.peek();
      time.point(e);
      after(calm() || there ? 0 : 260, () => { const s = time.slip(e.id); s && (s.nod(), open(e, s.el)); });
    },
  };
};
const ASKS = new Set('when when’s whens when\'s where what what’s who which how why is are was the my a an did do does i we have has at in with for from of to next last wann wo wer was welche welcher ist sind der die das mein meine ein eine ich habe hat mit für von ne nerede kim hangi nasıl neden zaman var mı mi mu mü benim bir ile için quand où qui quel quelle est le la les mon ma mes un une avec pour de cuándo dónde quién qué cuál es el los las mi mis con para del quando dove chi quale il lo gli mio mia di per'.split(' ').map(flat));
/** Whether somebody asks something, and doesn't only look for a word. */
export const isAsking = (words: string[]) => words.length > 1 && (words.at(-1)!.endsWith('?') || (ASKS.has(words[0]) && words.length > 2));
/** Only what a question is about. */
export const about = (words: string[]) => {
  if (!isAsking(words)) return words;
  const all = words.map((x) => x.replace(/[?!.,]+$/g, '').replace(/[’']s$/, '')).filter(Boolean);
  const rest = all.filter((x) => !ASKS.has(x));
  return rest.length ? rest : all;
};
/** Somewhere in it a word begins like that. */
export const starts = (s: string, w: string) => {
  for (let i = s.indexOf(w); i >= 0; i = s.indexOf(w, i + 1)) if (!i || !LETTER.test(s[i - 1])) return true;
  return false;
};
/** At most four of them, the nearest first. */
export function leads(words: string[], next: Note | null, found: Found[], on: Letter | null, extra: Lead[] = []): Lead[] {
  if (!words.length || words.join('').length < 2) return [];
  // Whose name begins like that is meant first.
  const said = words.join(' ');
  const rank = (name: string, also = '') => {
    const n = flat(name);
    if (words.every((w) => starts(n, w))) return n.startsWith(said) ? 3 : 2;
    const all = `${n} ${flat(also)}`;
    return words.every((w) => w.length > 2 && starts(all, w)) ? 1 : 0;
  };
  const by = (all: Lead[]) => all.map((l) => ({ l, n: rank(l.name, l.words) })).filter((x) => x.n).sort((a, b) => b.n - a.n);
  const some = by(humans(found)).slice(0, 2);
  const at = by(things()).slice(0, some.length ? 1 : 3);
  const mine = by(abouts(on)).slice(0, 1);
  // Whoever names a thing means it. That one can also ask about it comes after.
  return [...some, ...(next ? [{ l: answer(next), n: rank(next.title) + 0.5 }] : []), ...extra.map((l) => ({ l, n: l.sure ? 4 : 0.5 })), ...mine, ...at].sort((a, b) => Math.floor(b.n / 2) - Math.floor(a.n / 2)).map((x) => x.l).slice(0, 4);
}

// ---------- What a search can say about a letter ----------

const quoted = (s: string) => (/[\s"]/.test(s) ? `"${s.replace(/"/g, '')}"` : s);
/** Somebody is about to say who it is from, or where it lies: what it could be. `take` puts that into the search. */
export function completes(q: string, found: Found[], often: Id[], take: (q: string) => void): Lead[] | null {
  const m = /(^|\s)(-?)(from|to|cc|in|label|newer_than|has|is):(?:"([^"]*)|([^\s"]*))$/i.exec(q);
  if (!m) return null;
  const key = m[3].toLowerCase();
  const typed = flat(m[4] ?? m[5] ?? '');
  const one = (v: string, name: string, sub: string, look: () => HTMLElement, more = ''): Lead => ({ id: `says ${key}:${v}${more}`, name, sub, look, words: '', go: () => take(`${q.slice(0, m.index)}${m[1]}${m[2]}${key}:${quoted(v)}${more} `) });
  const fits = (l: Lead, also = '') => !typed || typed.split(/\s+/).every((w) => starts(flat(`${l.name} ${l.sub} ${also}`), w));
  if (key === 'from' || key === 'to' || key === 'cc') {
    const ids = typed ? [...new Set([...found.filter((f) => f.ids.length === 1).map((f) => f.ids[0]), ...often.filter((id) => fits(human(id)))])] : often;
    return ids.filter((id) => id !== 'you' && id !== 'us').slice(0, 6).map((id) => one(people[id].mail, people[id].name, people[id].name === people[id].mail ? '' : people[id].mail, () => face(id, 32)));
  }
  if (key === 'in' || key === 'label') {
    const all: Shown[] = [
      { shelf: { key: 'inbox', name: t('mailbox.inbox') }, icon: I.inbox, sub: '', words: 'inbox', at: 'inbox' }, { shelf: { key: 'sent', name: t('mailbox.sent') }, icon: I.send, sub: '', words: 'sent', at: 'sent' },
      { shelf: { key: 'archive', name: t('mailbox.archive') }, icon: I.box, sub: '', words: 'archive', at: 'archive' }, ...folders().filter((f) => !['all', 'vip', 'spam', 'trash'].includes(f.shelf.key)).map((f) => ({ ...f, sub: f.shelf.to ? f.sub : '' })),
    ];
    // The same name in two accounts: then it is also said which of them.
    const twice = (f: Shown) => !!f.shelf.to && all.filter((x) => x.at === f.at).length > 1;
    return all.map((f) => ({ f, l: one(f.at, f.shelf.name, f.sub, () => h('span.face.what', { style: { '--s': '32px' }, html: f.icon }, f.shelf.to && accounts.length > 1 ? sign(f.shelf.to, 10) : null), twice(f) ? ` account:${account(f.shelf.to!).mail}` : '') }))
      .filter(({ f, l }) => fits(l, f.words)).slice(0, 8).map(({ l }) => l);
  }
  const some: [string, MessageKey, Own][] =
    key === 'newer_than' ? [['7d', 'search.lastWeek', I.days], ['1m', 'search.lastMonth', I.days], ['1y', 'search.lastYear', I.days]]
    : key === 'has' ? [['attachment', 'search.hasAttachment', I.clip], ['invite', 'look.sieve.invites', I.days], ['unsubscribe', 'threadList.tabNewsletters', I.bells]]
    : [['unread', 'search.unread', I.dot], ['starred', 'search.starred', I.star], ['vip', 'search.vip', I.stars16]];
  return some.map(([v, name, icon]) => ({ ...one(v, t(name), '', glyph(icon)), words: v })).filter((l) => fits(l, l.words));
}
