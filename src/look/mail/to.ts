// Whom a letter goes to, and which of one's own addresses it comes from.
import type { Address, DraftInput, Identity } from '../../lib/api/types';
import { mail } from '../../lib/stores/mail.svelte';
import { EMAIL, parseAddresses, sendable } from '../../lib/utils/compose';
import { composing } from '../../lib/utils/format';
import { menu, type Item } from '../kit/card';
import { after, calm } from '../kit/clock';
import { h, takes } from '../kit/dom';
import { face, faces } from '../kit/face';
import { sign } from '../kit/lens';
import { drawn } from '../kit/signs';
import { clamp } from '../kit/spring';
import { I } from '../kit/icons';
import { account, accounts, people, person, t, type Id } from '../world';
import { means, seeker, still, type Found } from './whom';

const key = (a: Address) => a.email.trim().toLowerCase();
/** A few letters of a name are enough, or an address nobody has written to yet, or the name of a group. */
export class To {
  all: Address[] = [];
  readonly input: HTMLInputElement;
  readonly el: HTMLElement;
  private found = h('div.guess', { role: 'listbox' });
  private some: Found[] = [];
  /** What they were found for. */
  private asked = '';
  private cur = 0;
  private marked = false;
  /** Who stands in another line already. */
  not = (): Address[] => [];
  /** Where else somebody could stand. */
  others = (): To[] => [];
  private seek = seeker(() => [], (f, q) => this.offers(f, q), 6);
  /** `lines`: it may take one line more or less now. */
  constructor(private change: () => void, private next: () => void, readonly name = t('composer.to'), private lines: (f: () => void) => void = (f) => f()) {
    this.input = h<HTMLInputElement>('input', { spellcheck: false, autocomplete: 'off', autocapitalize: 'off', inputMode: 'email', 'aria-label': name });
    this.el = h('div.to.at-rest', { onclick: (e: Event) => (e.target as Element).closest('.chip') || this.input.focus() }, h('small', null, name), this.input, this.found);
    this.input.addEventListener('input', () => this.typed());
    this.input.addEventListener('focus', () => this.rests(false));
    this.input.addEventListener('blur', () => after(130, () => {
      if (document.activeElement === this.input) return;
      this.takes();
      this.offers([]);
      this.mark(false);
      // What one has just touched stays below the finger until that is up again.
      after(260, () => document.activeElement === this.input || this.rests(true));
    }));
    this.input.addEventListener('paste', (e) => {
      const s = e.clipboardData?.getData('text') ?? '';
      const all = parseAddresses(s);
      if (all.length < 2 && !(all.length && s.includes('<'))) return;
      e.preventDefault();
      this.add(all);
    });
    this.input.addEventListener('keydown', (e) => {
      if (composing(e)) return;
      const s = this.input.value.trim();
      if (e.key !== 'Backspace') this.mark(false);
      if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && this.some.length) (e.preventDefault(), (this.cur = clamp(this.cur + (e.key === 'ArrowDown' ? 1 : -1), 0, this.some.length - 1)), this.points());
      else if (['Enter', 'Tab', ',', ';'].includes(e.key) && s && !e.shiftKey) {
        e.preventDefault();
        const f = this.some[this.cur];
        // Whoever types faster than the answers come has typed on since these were found. A whole address is what it says.
        const whole = this.asked !== s && parseAddresses(s).every((a) => EMAIL.test(a.email)) && this.takes();
        if (!whole) f && (this.asked === s || still(f, s)) ? this.add(f.of) : this.waits();
        if (e.key === 'Tab') this.next();
      } else if (e.key === ' ' && EMAIL.test(s)) (e.preventDefault(), this.takes());
      else if ((e.key === 'Enter' && this.all.length) || (e.key === 'Tab' && !e.shiftKey)) (e.preventDefault(), this.next());
      else if (e.key === 'Escape' && this.some.length) (e.preventDefault(), e.stopPropagation(), this.offers([]));
      else if (e.key === 'Backspace' && !this.input.value && this.all.length) (e.preventDefault(), this.marked ? this.drop(this.all.at(-1)!) : this.mark(true));
    });
  }
  /** Something else is written in, and it needs no line for one more name now. */
  private rests(on: boolean) {
    if (on === this.el.classList.contains('at-rest')) return;
    const f = () => this.el.classList.toggle('at-rest', on);
    this.lines(f);
  }
  private get chips() {
    return [...this.el.querySelectorAll<HTMLElement>(':scope > .chip')];
  }
  /** The last one is about to go. */
  private mark(on: boolean) {
    if (on === this.marked) return;
    this.marked = on;
    this.chips.at(-1)?.classList.toggle('on', on);
  }
  private typed() {
    const s = this.input.value;
    this.mark(false);
    if (/[,;]$/.test(s) && this.takes()) return;
    if (!s.trim()) return this.seek.stop(), this.offers([]);
    this.seek.type(s);
  }
  private taken = () => new Set([...this.all, ...this.not()].map(key));
  private offers(all: Found[], q = '') {
    const taken = this.taken();
    this.asked = q;
    this.some = all.map((f) => ({ ...f, of: f.of.filter((a) => !taken.has(key(a))) })).filter((f) => f.of.length);
    this.cur = 0;
    if (document.activeElement !== this.input) this.some = [];
    this.found.replaceChildren(...this.some.map((f) => {
      const take = takes(() => this.add(f.of));
      return f.name
        ? h('button', { type: 'button', tabIndex: -1, role: 'option', ...take }, faces(f.ids, 24, 3), h('b', null, f.name), h('small', null, t('look.whom.many', { count: f.of.length })))
        : h('button', { type: 'button', tabIndex: -1, role: 'option', ...take }, face(f.ids[0], 24), h('b', null, f.ids[0] === 'you' ? f.of[0].name || f.of[0].email : people[f.ids[0]].name), h('small', null, f.of[0].email));
    }));
    this.points();
  }
  private points() {
    [...this.found.children].forEach((x, i) => (x.classList.toggle('cur', i === this.cur), x.setAttribute('aria-selected', String(i === this.cur))));
  }
  /** An address that is typed is meant, also when nobody has pressed anything. */
  private takes() {
    const all = parseAddresses(this.input.value);
    if (!all.length || all.some((a) => !sendable(a.email))) return false;
    this.add(all);
    return true;
  }
  /** Before it goes out: whatever still stands there belongs to it, right or wrong. */
  flush() {
    const s = this.input.value.trim();
    if (s && !this.takes()) this.add([{ name: null, email: s }]);
  }
  /** Whom one means isn't known yet. What is typed until then is the next one. */
  private waits() {
    const was = this.input.value;
    void this.seek.first().then((f) => {
      const now = this.input.value;
      if (!now.startsWith(was)) return;
      if (!f) return now === was ? this.wrong() : undefined;
      this.add(f.of);
      if (now === was) return;
      this.input.value = now.slice(was.length);
      this.typed();
    });
  }
  private wrong() {
    if (!calm()) this.input.animate([{ transform: 'none' }, { transform: 'translateX(-5px)' }, { transform: 'translateX(4px)' }, { transform: 'translateX(-2px)' }, { transform: 'none' }], { duration: 300, easing: 'ease-out' });
  }
  /** `tell`: it is one's own doing, and not how it was before. */
  add(all: Address[], tell = true) {
    const taken = this.taken();
    const fresh = all.filter((a) => a.email && !taken.has(key(a)) && taken.add(key(a)));
    const here = document.activeElement === this.input;
    for (const a of fresh) {
      const id = person(a);
      means([id]);
      this.all = [...this.all, a];
      const chip = this.chip(a, id);
      this.el.insertBefore(chip, this.input);
      if (tell && here && !calm()) chip.animate([{ transform: 'scale(.7)', opacity: 0 }, { transform: 'scale(1.06)', opacity: 1, offset: 0.55 }, { transform: 'none' }], { duration: 260, easing: 'ease-out' });
    }
    if (!tell) return;
    this.input.value = '';
    this.seek.stop();
    this.offers([]);
    if (here) this.input.focus({ preventScroll: true });
    if (fresh.length) this.change();
  }
  private chip(a: Address, id: Id) {
    const ok = EMAIL.test(a.email.trim());
    const name = id === 'you' ? a.name || a.email : people[id].name;
    const chip = h(`button.chip${ok ? '' : '.wrong'}`, { type: 'button', title: ok ? a.email : t('look.whom.wrong', { address: a.email }), onclick: (e: Event) => (e.stopPropagation(), this.asks(chip, a)) }, ok ? face(id, 20) : h('i', { html: I.info }), h('span', null, name));
    return chip;
  }
  /** What one can do with one of them. */
  private asks(chip: HTMLElement, a: Address) {
    const to = this.others().map((o): Item => ({ label: t('look.whom.into', { line: o.name }), icon: I.forward, does: () => (this.drop(a, false), o.add([a])) }));
    menu(chip, [
      { label: a.email, head: h('i', { html: I.at }) },
      { label: t('look.whom.edit'), icon: I.pen, does: () => {
        this.drop(a);
        this.input.value = a.name && a.name !== a.email ? `${a.name} <${a.email}>` : a.email;
        this.input.focus({ preventScroll: true });
        this.input.setSelectionRange(this.input.value.length, this.input.value.length);
      } },
      ...to,
      { label: t('common.remove'), icon: I.close, line: true, does: () => (this.drop(a), this.input.focus({ preventScroll: true })) },
    ], { w: 260, align: 'start' });
  }
  drop(a: Address, tell = true) {
    const i = this.all.findIndex((x) => key(x) === key(a));
    if (i < 0) return;
    this.chips[i]?.remove();
    this.all = this.all.filter((_, n) => n !== i);
    this.marked = false;
    if (tell) this.change();
  }
  /** As it is with this letter. */
  set(all: Address[]) {
    for (const c of this.chips) c.remove();
    this.all = [];
    this.input.value = '';
    this.marked = false;
    this.offers([]);
    this.add(all, false);
  }
}

/** The identity a letter goes out with, if it is one of those there are. */
export const identityOf = (d: Pick<DraftInput, 'identityId' | 'accountId'>) => mail.identities.find((i) => i.id === d.identityId) ?? mail.identities.find((i) => i.accountId === d.accountId && i.isDefault) ?? mail.identities.find((i) => i.accountId === d.accountId);
/** An address of a draft that was written elsewhere, and that is none of those here. */
const kept = (d: DraftInput) => (d.from?.email && !mail.identities.some((i) => i.email.toLowerCase() === d.from!.email.toLowerCase()) ? d.from : null);
/** What Microsoft does with it that one wouldn't expect. */
export function remarks(d: DraftInput): string[] {
  const i = identityOf(d);
  const a = i && mail.accountById.get(i.accountId);
  if (!a) return [];
  const alias = !kept(d) && a.kind === 'microsoft' && !a.keepsAliases && i.email.toLowerCase() !== a.email.toLowerCase();
  const opener = mail.accountById.get(a.config.sharedThrough ?? 0);
  return [
    alias ? t(a.keepsAliases === false ? 'composer.aliasReplaced' : 'composer.aliasUnsure', { email: a.email }) : '',
    opener && d.attachments.some((f) => f.size >= 3 * 1024 * 1024) ? t('composer.filedElsewhere', { email: opener.email, sent: t('mailbox.sent') }) : '',
  ].filter(Boolean);
}
const FREE = /@(gmail|googlemail|outlook|hotmail|live|msn|icloud|me|mac|yahoo|ymail|aol|gmx|web|proton|protonmail|pm|yandex|mail|fastmail|t-online|hey)\./i;
export const atHome = (mail: string) => FREE.test(mail);

/** It goes by whom one writes to, until one says something else. */
export class From {
  readonly el = h('button.from', { type: 'button', tabIndex: -1, onclick: () => this.ask() });
  private was = '';
  private own = false;
  constructor(private of: () => DraftInput | null, private takes: (i: Identity) => void) {}
  /** Another letter: nobody has said anything about this one yet. */
  begin(own: boolean) {
    this.own = own;
    this.was = '';
    this.draw(false);
  }
  draw(moves = true) {
    const d = this.of();
    if (!d) return;
    const i = identityOf(d);
    const strange = kept(d);
    const a = account(String(d.accountId));
    const says = strange?.email ?? (i && i.email.toLowerCase() !== a.mail.toLowerCase() ? i.email : a.name);
    this.el.hidden = mail.identities.length < 2 && !strange;
    this.el.title = `${t('composer.from')}: ${strange?.email ?? i?.email ?? a.mail}`;
    if (this.was === `${a.id} ${says}`) return;
    this.was = `${a.id} ${says}`;
    this.el.replaceChildren(h('small', null, t('look.write.from')), sign(a.id, 13), h('b', null, says));
    if (moves && !calm()) [...this.el.children].slice(1).forEach((c, n) => c.animate([{ transform: 'translateY(9px)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 260, delay: n * 30, easing: 'cubic-bezier(.2,1.2,.35,1)', fill: 'backwards' }));
  }
  /** Somebody from home gets it from home: from the account in which one has met them. */
  guess(to: Address[]) {
    const d = this.of();
    if (this.own || !d || !to.length || accounts.length < 2) return;
    const n = new Map<Id, number>();
    for (const x of to) { const by = people[person(x)].by; if (by) n.set(by, (n.get(by) ?? 0) + 1); }
    const most = [...n].sort((a, b) => b[1] - a[1])[0]?.[0];
    if (!most || most === String(d.accountId) || !accounts.some((a) => a.id === most)) return;
    const i = mail.identities.find((x) => String(x.accountId) === most && x.isDefault);
    if (i) this.takes(i), this.draw();
  }
  private ask() {
    const d = this.of();
    if (!d) return;
    const now = kept(d) ? null : identityOf(d);
    const strange = kept(d);
    const take = (i: Identity) => ((this.own = true), this.takes(i), this.draw());
    menu(this.el, [
      ...(strange ? [{ label: strange.email, icon: I.at, on: true, does: () => {} }] : []),
      ...accounts.flatMap((a) => mail.identities.filter((i) => String(i.accountId) === a.id).sort((x, y) => +y.isDefault - +x.isDefault).map((i): Item => {
        const main = i.email.toLowerCase() === a.mail.toLowerCase();
        return { label: main ? a.name : i.email, hint: main && a.name !== i.email ? i.email : main ? undefined : i.name || undefined, icon: drawn(a.sign), on: i === now, does: () => take(i) };
      })),
    ], { w: 300, align: 'end' });
  }
}
