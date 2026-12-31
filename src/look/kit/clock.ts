// One clock for everything that moves. It stands still as long as nothing does, and it can be led by hand, picture by
// picture (`?film`), so that every movement can be looked at the way an animator does.

type Step = (dt: number, now: number) => boolean | void;
export const FILM = new URLSearchParams(location.search).has('film');
/** Whoever asks for less motion gets light and fades, and no folding. */
export const calm = () => matchMedia('(prefers-reduced-motion: reduce)').matches;

const live = new Set<Step>();
/** Who was asked to go on while they were just being called. That must not get lost because they themselves are done. */
const asked = new Set<Step>();
const waits: { at: number; f: () => void }[] = [];
let t = FILM ? 0 : performance.now();
let last = t;
let frame = 0;
/** How long a picture lasts here, as a rule. A single late one changes little about it, slow ones soon do. */
let usual = 1000 / 60;
let begins = true;

/** In a film only the last of many small steps is painted. `ends` paint it. */
export const film = { last: true, ends: [] as (() => void)[] };
/** Milliseconds, the same for everybody within one picture. */
export const now = () => t;

const looks: (() => void)[] = [];
/** What has to be measured for a picture is measured here, before anything moves for it. Between two things that move the
    whole page would be laid out once more. */
export const first = (f: () => void) => void looks.push(f);

function pass(dt: number) {
  for (const f of looks) f();
  for (const f of [...live]) {
    asked.delete(f);
    if (f(dt, t) === false && !asked.has(f)) live.delete(f);
  }
}
function loop(ts: number) {
  const gap = ts - last;
  if (!begins) usual += (Math.min(gap, 40) - usual) * 0.12;
  begins = false;
  // After a hiccup nothing jumps: it goes on from where it was. As a rule there is one as something sets off, when all
  // that is new gets painted. Then it sets off a little later, and one doesn't see it.
  const dt = Math.min(1 / 30, (usual * 1.4) / 1000, Math.max(0.0005, gap / 1000));
  t = ts;
  last = ts;
  pass(dt);
  frame = live.size ? requestAnimationFrame(loop) : 0;
}
/** Calls `f` for each picture until it says `false`. Asking twice is asking once. */
export function run(f: Step) {
  live.add(f);
  asked.add(f);
  if (FILM || frame) return;
  last = performance.now();
  t = last;
  begins = true;
  frame = requestAnimationFrame(loop);
}
export const stop = (f: Step) => void (live.delete(f), asked.delete(f));
/** Everything is at once where it is on its way to. */
export function settle() {
  film.last = false;
  for (let i = 0; i < 90 && live.size; i++) (t += 1000 / 30), pass(1 / 30);
  film.last = true;
  t = last = FILM ? t : performance.now();
  for (const f of film.ends) f();
  for (const a of document.getAnimations()) if (Number.isFinite(Number(a.effect?.getComputedTiming().endTime))) a.finish();
}

export function after(ms: number, f: () => void): () => void {
  if (!FILM) {
    const id = setTimeout(f, ms);
    return () => clearTimeout(id);
  }
  const w = { at: t + ms, f };
  waits.push(w);
  return () => void waits.splice(waits.indexOf(w), waits.includes(w) ? 1 : 0);
}

if (FILM)
  Object.assign(window, {
    /** Goes on by `ms`, in steps as small as those of a 240 Hz screen. */
    __go(ms: number) {
      const end = t + ms;
      film.last = false;
      while (t < end - 1e-6) {
        const dt = Math.min(1000 / 240, end - t);
        t += dt;
        for (const w of waits.filter((x) => x.at <= t)) {
          waits.splice(waits.indexOf(w), 1);
          w.f();
        }
        pass(dt / 1000);
      }
      film.last = true;
      for (const f of film.ends) f();
      // What the stylesheet moves goes by the same clock.
      for (const a of document.getAnimations()) {
        a.pause();
        const at = Number(a.currentTime ?? 0) + ms;
        const all = Number(a.effect?.getComputedTiming().endTime ?? 0);
        if (at >= all && Number.isFinite(all)) a.finish();
        else a.currentTime = at;
      }
      return live.size;
    },
  });
