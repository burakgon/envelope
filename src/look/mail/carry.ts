// A letter in the hand can go to the places on the left as well. Its face comes along, the place below it opens a little
// and draws it in, and what can't take it stands back. Several that were picked go together.
import * as app from '../app';
import { formatCount } from '../../lib/i18n';
import { after, calm, run } from '../kit/clock';
import { h } from '../kit/dom';
import { face } from '../kit/face';
import { fly, sky, type Spot } from '../kit/fly';
import { Spring, mix } from '../kit/spring';
import type { Place } from '../side';
import { ask, taken } from './later';
import type { Row } from './list';
import { folders, puts } from './more';
import * as pick from './pick';

const { side } = app;
type Does = (way: HTMLElement) => void;

/** Where these can go from here, and what is done there. */
function places(rows: Row[]) {
  const all = rows.map((r) => r.letter!);
  const map = new Map<Place, Does>();
  // What isn't sent yet lies where it lies.
  if (all.some((l) => l.outbox || l.row.id < 0 || l.box === 'drafts')) return map;
  const [r] = rows;
  const many = rows.length > 1;
  if (all.some((l) => l.box !== 'inbox')) map.set('inbox', () => (many ? pick.put({ key: 'inbox', name: '' }) : app.archive(r, 'inbox')));
  map.set('later', (way) => (many ? pick.later(way, 'start') : ask(way, r, undefined, 'start')));
  if (all.some((l) => !l.ear)) map.set('starred', () => rows.forEach((x) => x.letter!.ear || app.star(x)));
  for (const b of ['archive', 'spam', 'trash'] as const) if (side.row(b) === b && all.some((l) => l.box !== b)) map.set(b, () => (many ? pick.archive(b) : app.archive(r, b)));
  map.set('folder', (way) => (many ? pick.move(way) : void folders(way, (s) => puts(r, s), all)));
  if (!many) map.set('todo', () => void app.todo(r));
  return map;
}

class Carry {
  private el: HTMLElement | null = null;
  private rows: Row[] = [];
  private can = new Map<Place, Does>();
  /** Where the places are. They don't move while one carries something. */
  private lie: { place: Place; way: HTMLElement; top: number; low: number; goal: Spot }[] = [];
  private over_: (typeof this.lie)[number] | null = null;
  private x = new Spring(0, [44, 0.86]);
  private y = new Spring(0, [44, 0.86]);
  private s = new Spring(1, [30, 0.7]);
  private at = { x: 0, y: 0 };
  /** The hand is here. Whether something there takes it. */
  over(r: Row, x: number, y: number) {
    if (app.at.phone || app.at.alone || x < 0) return false;
    if (x > side.w + (this.el ? 12 : 0)) return this.away(), false;
    if (!this.el) this.begin(r);
    this.at = { x, y };
    const now = this.lie.find((w) => y >= w.top && y < w.low) ?? null;
    if (now !== this.over_) {
      this.over_?.way.classList.remove('takes-in');
      now?.way.classList.add('takes-in');
      if (this.over_) side.shut();
      if (now) side.gape(now.place);
      this.over_ = now;
    }
    run(this.step);
    return !!now;
  }
  private begin(r: Row) {
    const some = pick.picked();
    this.rows = some.length > 1 && some.includes(r) ? some : [r];
    this.can = places(this.rows);
    this.lie = [...this.can.keys()].map((place) => {
      const way = side.ways.get(place)!;
      const b = way.getBoundingClientRect();
      way.classList.add('can-take');
      // Beside its name, so that one can read it.
      const y = b.top + b.height / 2;
      return { place, way, top: b.top - 1, low: b.bottom + 1, goal: side.rail ? { x: b.left + b.width / 2 + 13, y: y + 9, s: 0.6 } : { x: b.right - 34, y, s: 0.75 } };
    });
    side.el.classList.add('takes');
    const from = app.faceAt(r);
    this.x.jump(from.x);
    this.y.jump(from.y);
    this.s.jump(from.s).go(1);
    this.el = h('div.in-hand', null, face(r.letter!.who, 32), this.rows.length > 1 ? h('small', null, formatCount(this.rows.length)) : null);
    if (r.face) r.face.style.visibility = 'hidden';
    sky.append(this.el);
  }
  private step = (dt: number) => {
    if (!this.el) return false;
    // What takes it draws it in a little.
    const to = this.over_?.goal;
    const k = to ? 0.8 : 0;
    this.x.go(mix(this.at.x, to?.x ?? 0, k));
    this.y.go(mix(this.at.y, to?.y ?? 0, k));
    this.s.go(to?.s ?? 1);
    for (const s of [this.x, this.y, this.s]) s.step(dt);
    this.el.style.transform = `translate3d(${this.x.x.toFixed(2)}px,${this.y.x.toFixed(2)}px,0) scale(${this.s.x.toFixed(3)})`;
    return true;
  };
  /** Let go of. Whether it was taken. */
  drop() {
    const [to, [r]] = [this.over_, this.rows];
    if (!to || !this.el) return this.away(), false;
    const does = this.can.get(to.place)!;
    const stays = to.place === 'later' || to.place === 'starred' || to.place === 'folder' || to.place === 'todo';
    // What flies off from here begins where the hand was.
    r.held = { x: this.x.x, y: this.y.x, s: this.s.x };
    this.ends();
    if (r.face) r.face.style.visibility = '';
    does(to.way);
    r.held = null;
    if (stays) side.gulp(to.place);
    return true;
  }
  /** Back to where it was. */
  away() {
    const [r] = this.rows;
    if (!this.el || !r) return;
    const from = { x: this.x.x, y: this.y.x, s: this.s.x };
    this.ends();
    const back = () => r.face && (r.face.style.visibility = '');
    if (r.gone || calm() || !r.face?.isConnected) return void back();
    fly(face(r.letter!.who, 32), from, () => app.faceAt(r), { bend: 0, feel: [24, 1], land: back });
    after(600, back);
  }
  private ends() {
    this.el?.remove();
    this.el = this.over_ = null;
    side.el.classList.remove('takes');
    for (const w of this.lie) w.way.classList.remove('can-take', 'takes-in');
  }
}
taken(new Carry());
