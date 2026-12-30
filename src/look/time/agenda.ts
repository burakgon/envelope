// The calendar without the hours in which there is nothing. They are folded away, and what is left lies one below the
// other, day after day. It is the same slips: each goes out of its hour into its line, and back again.
import { h } from '../kit/dom';
import { Spring, clamp, mix, smooth } from '../kit/spring';
import { DAY3, MONTHS, NOW, dateOf, weekday, type Id } from '../world';
import type { Book, Lay, Note } from './book';

/** How far one can look back in it, and how far ahead. */
const [FROM, TO] = [-21, 90];
const [ROW, CHIP, GAP, DAY, MONTH] = [52, 30, 4, 18, 46];
/** So much room a date needs. */
const DATE = 48;
export interface Line { key: Id; y: number; h: number; d: number; i: number; ev: Note; lay: Lay | null }
interface Block { d: number; y: number; h: number; lines: Line[]; name: string }

export class Agenda {
  blocks: Block[] = [];
  readonly at = new Map<Id, Line>();
  high = 0;
  /** How far down the line for now is. */
  now = 0;
  private dates = new Map<number, { el: HTMLElement; y: Spring }>();
  private names = new Map<number, HTMLElement>();
  constructor(readonly into: HTMLElement, private key: (e: Note, d: number) => Id) {}
  /** What lasts for days stands here once: on its first day, or in today as long as it lasts. */
  private here = (e: Note, d: number) => !e.tail && (e.until === undefined || (e.day < 0 && e.until >= 0 ? !d : d === Math.max(e.day, FROM)));
  plan(book: Book) {
    this.blocks = [];
    this.at.clear();
    let y = 10;
    let month = dateOf(FROM).getMonth();
    for (let d = FROM; d <= TO; d++) {
      const day = book.day(d);
      const { lay } = day;
      const all = day.all.filter((e) => this.here(e, d));
      if (!all.length && d) continue;
      const m = dateOf(d).getMonth();
      const b: Block = { d, y, h: 0, lines: [], name: '' };
      if (m !== month) (b.name = MONTHS[m]), (b.y = y += MONTH), (month = m);
      let x = y;
      let runs = false;
      let parted = !!d;
      const part = () => {
        parted = true;
        if (runs) return;
        // Now lies between what was and what comes, and has a little room there.
        this.now = x > y ? x + 5 : y + (all.length ? 0 : 10) + 1;
        if (x > y) x += 14;
        else if (all.length) x += 12;
      };
      all.forEach((ev, i) => {
        if (!parted && !ev.allDay && ev.from > NOW) part();
        const high = ev.allDay || ev.rest || ev.task ? CHIP : ROW;
        if (!d && !ev.allDay && ev.from <= NOW && ev.to > NOW) (runs = true), (this.now = x + (high * (NOW - ev.from)) / (ev.to - ev.from));
        const l: Line = { key: this.key(ev, d), y: x, h: high, d, i, ev, lay: ev.allDay ? null : lay.find((q) => q.ev === ev)! };
        b.lines.push(l);
        this.at.set(l.key, l);
        x += high + GAP;
      });
      if (!parted) part();
      b.h = Math.max(DATE, x - GAP - y);
      y += b.h + DAY;
      this.blocks.push(b);
    }
    this.high = y;
  }
  /** Where a day begins, or the next one on which there is something. */
  top = (d: number) => (this.blocks.find((b) => b.d >= d) ?? this.blocks.at(-1))?.y ?? 0;
  /** The day that is there. */
  day(y: number) {
    let at = this.blocks[0]?.d ?? 0;
    for (const b of this.blocks) {
      if (b.y - DAY > y) break;
      at = b.d;
    }
    return at;
  }
  /** Where an hour goes when what is free is folded away: into the crease between what was before it and what comes. */
  of(d: number, min: number) {
    const b = this.blocks.find((x) => x.d >= d);
    if (!b) return this.high;
    if (b.d > d) return b.y - DAY / 2;
    const some = b.lines.filter((l) => l.lay);
    let [m, y] = [0, some[0]?.y - 6 || b.y];
    for (const l of some) {
      if (min <= l.ev.from) return mix(y, l.y, clamp((min - m) / Math.max(1, l.ev.from - m)));
      if (min < l.ev.to) return mix(l.y, l.y + l.h, (min - l.ev.from) / (l.ev.to - l.ev.from));
      if (l.ev.to >= m) [m, y] = [l.ev.to, l.y + l.h];
    }
    return y + (8 * (min - m)) / Math.max(1, 1440 - m);
  }
  /** How far down today's date stands. */
  date(y: number) {
    const b = this.blocks.find((x) => !x.d)!;
    const at = b.y - y;
    return at >= 8 ? at : Math.min(8, at + b.h - DATE);
  }
  /** Which ones one sees. */
  *seen(from: number, to: number) {
    for (const b of this.blocks) {
      if (b.y + b.h < from) continue;
      if (b.y - MONTH > to) return;
      yield b;
    }
  }
  /** The dates beside it, and the names of the months between. A date stays in sight as long as its day does. */
  draw(y: number, view: number, left: number, gut: number, f: number) {
    const dates = new Set<number>();
    const names = new Set<number>();
    if (f > 0.01)
      for (const b of this.seen(y - 40, y + view + 40)) {
        dates.add(b.d);
        let t = this.dates.get(b.d);
        if (!t) {
          const el = h(`div.list-day${b.d === 0 ? '.today' : ''}${b.d < 0 ? '.past' : ''}`, null, h('small', null, DAY3[weekday(b.d)]), h('b', null, dateOf(b.d).getDate()));
          this.dates.set(b.d, (t = { el, y: new Spring(b.y, [26, 0.92]) }));
          this.into.append(el);
        }
        t.y.go(b.y);
        const at = t.y.x - y;
        const s = t.el.style;
        s.transform = `translate3d(${left.toFixed(1)}px,${((at >= 8 ? at : Math.min(8, at + b.h - DATE)) + (1 - f) * 18).toFixed(2)}px,0)`;
        s.width = `${gut.toFixed(1)}px`;
        s.opacity = f < 0.999 ? String(smooth(0.4, 1, f)) : '';
        const none = !b.lines.length;
        t.el.classList.toggle('none', none);
        if (!b.name) continue;
        names.add(b.d);
        let n = this.names.get(b.d);
        if (!n) this.names.set(b.d, (n = h('b.list-month', null, b.name))), this.into.append(n);
        n.style.transform = `translate3d(${(left + gut + 4).toFixed(1)}px,${(at - 34 + (1 - f) * 18).toFixed(2)}px,0)`;
        n.style.opacity = f < 0.999 ? String(smooth(0.4, 1, f)) : '';
      }
    for (const [d, t] of this.dates) if (!dates.has(d)) t.el.remove(), this.dates.delete(d);
    for (const [d, el] of this.names) if (!names.has(d)) el.remove(), this.names.delete(d);
  }
  /** What is above has grown. */
  shift(by: number) {
    for (const { y } of this.dates.values()) (y.x += by), (y.to += by);
  }
  /** Every day has another number now. */
  clear() {
    for (const t of this.dates.values()) t.el.remove();
    for (const el of this.names.values()) el.remove();
    this.dates.clear();
    this.names.clear();
  }
  step(dt: number) {
    let live = false;
    for (const t of this.dates.values()) {
      t.y.step(dt);
      if (!t.y.still(0.05)) live = true;
    }
    return live;
  }
}
