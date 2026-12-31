// Through which account one looks. One button says it by name. Pressed, it grows right where it is: what lay there like a
// small pile of envelopes fans out, and every account has its line with its name, its address and what waits in it.
import { h } from './dom';
import { I } from './icons';
import { drawn } from './signs';
import { after, calm, run } from './clock';
import { menu, type Card } from './card';
import { Spring, clamp, mix, smooth } from './spring';
import { accounts, beside, t, type Account, type Id } from '../world';
import { formatCount } from '../../lib/i18n';
import { health } from '../../lib/stores/accountHealth.svelte';
import { net, noNet, onnet } from '../net';

export const sign = (id: Id, size = 10) => {
  const a = accounts.find((x) => x.id === id);
  return h('i.sign', { html: a ? drawn(a.sign) : I.logo, title: a?.name, 'data-of': a?.id, 'data-sign': a?.sign, style: { '--g': `${size}px` } });
};
/** An account: its sign on the inside of its envelopes. Without one it is all of them. */
export const badge = (a: Account | null) => h('span.badge', { 'data-of': a?.id }, h('i.swatch', { style: { '--l': `var(--lining-${a?.lining ?? 0})` } }), h('i', { html: a ? drawn(a.sign) : I.pile, 'data-sign': a?.sign }));
const find = (id: Id | null) => accounts.find((x) => x.id === id) ?? null;
/** What is the matter with it, or how far it is with fetching what it had before. */
const state = (a: Account): string => {
  const s = a.real.sync;
  const is = health.problem(a.real);
  if (is) return t(({ signIn: 'sidebar.syncSignInNeeded', error: 'look.lens.stuck', full: 'look.lens.full', waits: 'look.lens.pauses', unreachable: 'look.lens.away' } as const)[is]);
  if (health.lacks(a.real) === 'again') return t('look.lens.calendar');
  if (s.state === 'syncing' && s.total) return t('sidebar.syncPercent', { percent: Math.floor((100 * Math.min(s.fetched ?? 0, s.total)) / s.total) });
  return '';
};
/** One can do something about it. A server that wants a break only wants that. */
export const ails = (a: Account) => !['waits', null].includes(health.problem(a.real)) || (!health.problem(a.real) && health.lacks(a.real) === 'again');
const all_ = () => (accounts.length > 1 ? t('settings.rules.allAccounts') : (accounts[0]?.name ?? t('sidebar.addAccount')));
const says = (a: Account | null) => {
  const one = a ?? (accounts.length === 1 ? accounts[0] : null);
  const ill = one ? null : accounts.find(ails);
  const s = one ? state(one) : ill ? `${ill.name}: ${state(ill)}` : '';
  return h('span.says-who', null, h('b', null, a?.name ?? all_()), h(`small${(one && ails(one)) || ill ? '.ails' : ''}`, null, s || (one ? one.mail : beside(...accounts.map((x) => x.name)))));
};

export class Lens {
  private pile = h('span.pile');
  private words = h('span.said-who');
  readonly el = h('button.lens', { type: 'button', title: t('settings.tab.accounts'), 'aria-haspopup': 'menu', onclick: () => this.open() }, this.pile, this.words, h('i.both', { html: I.both }));
  on: Id | null = null;
  /** On a phone the place stands on it, and below it through which account one looks. */
  titled: HTMLElement | null = null;
  private counts = new Map<Id | null, number>();
  private card: Card | null = null;
  onpick = (_: Id | null) => {};
  onadd = () => {};
  /** One wants to know at once. `looked`: when it was done last. */
  oncheck = () => {};
  looked = () => '';
  onmanage = () => {};
  /** Its server wants one to sign in again. */
  onsignin = (_: Account) => {};
  constructor() {
    this.draw();
    // Without a connection it says so, and nothing else changes.
    onnet(() => {
      this.el.title = net.away ? noNet() : t('settings.tab.accounts');
      if (this.card) return;
      this.draw();
      if (!calm()) this.words.lastElementChild!.animate([{ transform: 'translateY(6px)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 260, easing: 'cubic-bezier(.2,.9,.25,1)' });
    });
  }
  private draw() {
    const a = find(this.on);
    this.pile.replaceChildren(badge(a));
    this.pile.classList.toggle('some', accounts.length > 1);
    const words = says(a);
    if (this.titled) {
      const off = net.away ? h('em', null, beside(' ', net.waits ? t('look.lens.changesToo', { count: net.waits }) : t('look.lens.offline')).slice(1)) : null;
      this.words.replaceChildren(this.titled, h('small.whose-is', null, h('span', null, a?.name ?? all_(), off), h('i', { html: I.down })));
      return off ? this.fits() : undefined;
    }
    if (net.away) words.lastElementChild!.replaceChildren(h('em', null, net.waits ? t('look.lens.changes', { count: net.waits }) : t('look.lens.noNet')));
    this.words.replaceChildren(words, h('small.short', null, net.away ? t('look.lens.noNet') : (a?.name ?? (accounts.length > 1 ? t('threadList.tabAll') : all_()))));
  }
  /** Where there isn't room for both, it only says what is the matter: whose mail it is shows the sign beside it. */
  private fits(again = true) {
    const line = this.words.querySelector('.whose-is > span');
    if (!line || !net.away) return;
    if (!line.clientWidth) return void (again && requestAnimationFrame(() => this.fits(false)));
    if (line.scrollWidth > line.clientWidth) line.replaceChildren(h('em', null, net.waits ? t('look.lens.changes', { count: net.waits }) : t('look.lens.noNet')));
  }
  /** On a phone the place stands on it, too. */
  dress(el: HTMLElement | null) {
    this.titled = el;
    this.draw();
  }
  private drawn = '';
  /** Another name, another sign, or something is the matter with one of them. */
  renew() {
    const now = JSON.stringify([accounts.map((a) => [a.id, a.name, a.mail, a.sign, a.lining, state(a)]), this.on]);
    if (now === this.drawn || this.card) return;
    this.drawn = now;
    this.draw();
  }
  size(rail: boolean) {
    this.el.classList.toggle('up', rail);
  }
  /** In some languages "All accounts" is longer than there is room for. The sidebar gets as much wider as that takes. */
  wants() {
    if (accounts.length < 2) return 0;
    const c = document.createElement('canvas').getContext('2d')!;
    c.font = "580 13.5px 'Inter Variable', system-ui, sans-serif";
    return Math.min(16, Math.max(0, Math.ceil(c.measureText(all_()).width) - 105));
  }
  go(id: Id | null, now = false) {
    const was = this.on;
    this.on = id;
    // While it is open, or when it was chosen in there, the line itself has come here.
    if (this.card) return;
    this.draw();
    if (now || was === id || calm() || this.quiet) return;
    this.pile.firstElementChild!.animate([{ transform: 'translateX(7px) scale(.8)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 260, easing: 'cubic-bezier(.2,1.3,.35,1)' });
    this.words.animate([{ transform: 'translateY(9px)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 240, easing: 'cubic-bezier(.2,.9,.25,1)' });
  }
  private quiet = false;
  count(id: Id | null, n: number) {
    this.counts.set(id, n);
  }
  /** Something has come for it. */
  nod(_: Id | null) {
    if (!calm()) this.pile.animate([{ transform: 'none' }, { transform: 'translateY(2px) scale(1.08, .9)', offset: 0.3 }, { transform: 'translateY(-1.5px) scale(.96, 1.05)', offset: 0.62 }, { transform: 'none' }], { duration: 360, easing: 'ease-out' });
  }
  at = (_: Id | null) => this.pile;

  open() {
    if (this.card) return this.card.shut();
    if (!accounts.length) return this.onadd();
    const all: (Account | null)[] = accounts.length > 1 ? [null, ...accounts] : [...accounts];
    const own = Math.max(0, all.findIndex((a) => (a?.id ?? null) === this.on));
    const from = [this.pile.getBoundingClientRect(), this.words.getBoundingClientRect()];
    const rail = this.el.classList.contains('up') || !!this.titled;
    // The line that is first comes to lie exactly on the button.
    const b = this.el.getBoundingClientRect();
    const at = this.titled ? 32 : 0;
    const shift: [number, number] = [(at || 27) - (from[0].left + from[0].width / 2 - b.left), (at || 30) - (from[0].top + from[0].height / 2 - b.top)];
    const lines = all.map((a, i) => h('span.account', null, badge(a), says(a), i === own ? h('i.is', { html: I.tick }) : null, h('small.n', null, formatCount(this.counts.get(a?.id ?? null) ?? 0).replace(/^\D*0$/, ''))));
    const c = menu(
      this.el,
      [
        ...all.map((a, i) => ({ label: a?.name ?? all_(), body: lines[i], does: () => ((this.quiet = true), this.onpick(a?.id ?? null), (this.quiet = false)) })),
        ...accounts.filter((a) => !health.problem(a.real) && ails(a)).map((a) => ({ label: t('accountAlert.signInButton'), hint: a.name, icon: I.lock, does: () => health.fill(a.real) })),
        ...accounts.filter((a) => health.problem(a.real)).map((a) => (health.problem(a.real) === 'signIn' ? { label: t('settings.accounts.signInAgain'), hint: a.name, icon: I.lock, does: () => this.onsignin(a) } : { label: t('accountAlert.details'), hint: a.name, icon: I.info, does: () => void health.details(a.real) })),
        net.on ? { label: t('look.lens.check'), hint: this.looked(), icon: I.fetch, line: true, does: () => this.oncheck() } : { label: t('look.lens.noNet'), says: noNet(), hint: t('outbox.tryAgain'), icon: I.offline, line: true, does: () => this.oncheck() },
        { label: t('sidebar.addAccount'), icon: I.plus, does: () => this.onadd() },
        { label: t('look.lens.manage'), icon: I.gear, does: () => this.onmanage() },
      ],
      { kind: '.of-accounts', w: Math.max(this.titled ? 316 : 296, this.el.offsetWidth), way: ['over'], pad: 0, r: rail ? 17 : 15, solid: true, shift, onshut: (taken, i) => end(taken && i < all.length ? i : own) },
    );
    this.card = c;
    this.el.classList.add('open');
    // Everybody begins in the pile and goes to their own line.
    const goals = lines.map((el) => [el.children[0].getBoundingClientRect(), el.children[1].getBoundingClientRect()]);
    const ks = lines.map((_, i) => new Spring(calm() ? 1 : 0, [27 - Math.min(5, i), 0.8]));
    const rest = [...c.content.querySelectorAll<HTMLElement>('.item, .item-says')].slice(lines.length);
    let front = own;
    let shuts = false;
    const draw = () => {
      lines.forEach((el, i) => {
        const k = ks[i].x;
        const [b, w] = el.children as unknown as HTMLElement[];
        const [gb, gw] = goals[i];
        const s = mix(from[0].width / gb.width, 1, k);
        b.style.transform = `translate3d(${((1 - k) * (from[0].left + from[0].width / 2 - gb.left - gb.width / 2)).toFixed(2)}px,${((1 - k) * (from[0].top + from[0].height / 2 - gb.top - gb.height / 2)).toFixed(2)}px,0) scale(${s.toFixed(4)})`;
        const is = i === front;
        (el.parentElement as HTMLElement).style.zIndex = is ? '2' : '1';
        b.style.opacity = is ? '1' : String(smooth(0, 0.25, k));
        // The words of the one that is in front go along with it. In the narrow bar there are none to begin with.
        const seen = is && !rail;
        w.style.transform = seen ? `translate3d(${((1 - k) * (from[1].left - gw.left)).toFixed(2)}px,${((1 - k) * (from[1].top + from[1].height / 2 - gw.top - gw.height / 2)).toFixed(2)}px,0)` : `translate3d(${(-14 * (1 - k)).toFixed(2)}px,0,0)`;
        w.style.opacity = seen ? '1' : String(smooth(0.4, 0.95, k));
        for (const x of [...el.children].slice(2) as HTMLElement[]) x.style.opacity = String(smooth(0.6, 1, k));
      });
      const last = clamp(ks.at(-1)!.x);
      for (const x of rest) (x.style.opacity = String(smooth(0.35, 0.95, last))), (x.style.transform = `translate3d(0,${(-10 * (1 - last)).toFixed(2)}px,0)`);
    };
    const step = (dt: number) => {
      for (const k of ks) k.step(dt);
      draw();
      return ks.some((k) => !k.still(0.002));
    };
    ks.forEach((k, i) => (i && !calm() ? after(i * 20, () => shuts || (k.go(1), run(step))) : k.go(1)));
    draw();
    run(step);
    const end = (i: number) => {
      shuts = true;
      front = i;
      for (const k of ks) k.go(0, [46, 1]);
      if (calm()) for (const k of ks) k.jump(0);
      run(step);
      after(calm() ? 0 : 150, () => {
        this.card = null;
        this.el.classList.remove('open');
        this.draw();
      });
    };
  }
}
