// How much of a letter one sees. Two fingers push it together: first what matters stays, then only what somebody wants
// to know. Nothing is written anew, these are the sentences of whoever wrote it. Pulled apart it becomes large print.
import { intlLocale, t } from '../../lib/i18n';
import { h } from '../kit/dom';
import { calm, now, run } from '../kit/clock';
import { Seg } from '../kit/seg';
import { Spring, clamp, mix, smooth } from '../kit/spring';
import { win } from '../kit/win';
import { today } from '../world';
import { times } from './tongue';
import { pattern } from '../../lib/utils/pattern';

/** Large, everything, in short, what is asked. */
const LEVELS = [-1, 0, 1, 2];
const LARGE = 1.4;
interface At { x: number; y: number; w: number; on: boolean }
interface Bit { el: HTMLElement; word: boolean; at: At[]; order: number }
interface Part { text: HTMLElement; bits: Bit[]; high: number[] }

/** What people say when they want something, in the languages of the interface. A question mark says it in all of them. */
const ASKS = [
  /[?？؟;]["”’»)\s]*$/,
  pattern(String.raw`(?<!\p{L})(?:please|could you|can you|would you|let (?:me|us) know|what do you think|(?:tell|send|write to|call|remind) me|(?:like|love|need|want) (?:your|you to)|have to|need to|if nobody|unless)(?!\p{L})`, 'iu'),
  pattern(String.raw`(?<!\p{L})(?:lütfen|rica ed\p{L}+|haber ver\p{L}*|\p{L}+(?:bilir|r|er|ar|ır|ir) m[ıiuü]s[ıiuü]n\p{L}*|gerek(?:iyor|li|ir)|lazım|bekliyor(?:um|uz))(?!\p{L})`, 'iu'),
  pattern(String.raw`(?<!\p{L})(?:bitte|kannst du|können sie|könnt(?:e|en|est|et)|würde(?:st|n|t)|(?:sag|gib|schick|ruf|schreib)t? (?:mir|uns|mich)|brauchen?|müss(?:en|t)|s[’']il (?:te|vous) pla[iî]t|merci de|(?:peux|pourrais|veux)-tu|(?:pouvez|pourriez|voulez)-vous|(?:dis|dites|envoie|envoyez)-moi|il faut|avons besoin)(?!\p{L})`, 'iu'),
  pattern(String.raw`(?<!\p{L})(?:por favor|puedes?|podrías?|podéis|necesit(?:o|amos)|hay que|(?:dime|avísame|mándame)|per favore|per piacere|potrest[ei]|puoi|potete|bisogna|fammi sapere|dimmi|poderias?|precis(?:o|amos)|(?:me|nos) (?:avise|diga|mande|envie)|proszę|(?:możesz|mógłbyś|mogłabyś)|potrzebuj\p{L}+|trzeba|daj znać)(?!\p{L})`, 'iu'),
  /ください|お願い|いただけ|でしょうか|请|請|麻烦|麻煩|能否|能不能|可以吗|需要/,
  /^(?:be|bring|call|send|write|check|remember|don[’']t|do not)\s/i,
];
const FACT = /[\d€$£₺¥]|zł/i;
/** Together with a time: until then something is wanted. */
const DUE = pattern(String.raw`(?<!\p{L})(?:by|before|until|no later than|bis|spätestens|vor|avant|jusqu[’'](?:à|au)|antes d[eo]l?|hasta|entro|fino a|até|do|przed|kadar|önce)(?!\p{L})|まで|之前`, 'iu');
const HELLO = /^(?:hi|hello|hey|dear|love|best|thanks|thank you|regards|cheers|kind regards|selam|merhaba|sevgiler|saygılar|teşekkürler|iyi günler|günaydın|hallo|liebe|viele grüße|mit freundlichen|danke|vielen dank|bonjour|salut|cher|merci|cordialement|bien à|hola|gracias|saludos|un abrazo|ciao|gentile|grazie|cordiali|un saluto|olá|oi|obrigad[oa]|abraços|atenciosamente|cześć|dzień dobry|dziękuję|pozdrawiam)(?!\p{L})|^(?:こんにちは|お世話に|よろしく|ありがとう|你好|您好|谢谢|此致)/iu;
const CJK = /[\u3040-\u30ff\u3400-\u9fff]/;
/** 0: only politeness. 1: nice to know. 2: something one has to know. 3: somebody wants something. */
const weigh = (s: string, last: boolean) => {
  const n = CJK.test(s) ? s.length / 3 : s.trim().split(/\s+/).length;
  if ((HELLO.test(s.trim()) && n < 6) || (last && n < 4)) return 0;
  if (ASKS.some((r) => r.test(s))) return 3;
  const when = times(s.slice(0, 600), intlLocale(), today).length > 0;
  return when && DUE.test(s) ? 3 : when || FACT.test(s) ? 2 : 1;
};
const ENDS = /[.!?…。！？]["”’»)]*$/;
/** A dot behind a number or a short word ends nothing: "14. Januar", "Dr. Okafor", "z. B." */
const over = (w: string) => ENDS.test(w) && !/^(?:\d+|\p{L}|\p{Lu}\p{Ll}{1,2}|z\.b|d\.h|e\.g|i\.e|etc|vs|bkz|vb|örn|nr|no|st|usw|bzw|p\.ex|sr|sra|sig|prof|ing)\.$/iu.test(w);
const cuts = (s: string): string[] => {
  if (!CJK.test(s)) return s.split(/(\s+)/);
  const out: string[] = [];
  for (const { segment } of new Intl.Segmenter(intlLocale(), { granularity: 'word' }).segment(s)) /^[\p{P}]+$/u.test(segment) && out.length && !/^\s*$/.test(out.at(-1)!) ? (out[out.length - 1] += segment) : out.push(segment);
  return out;
};
/** The sentences of a text, without touching it. */
const sentences = (s: string) => {
  const out: string[] = [''];
  for (const w of cuts(s)) (out[out.length - 1] += w), over(w) && out.push('');
  return out.filter((x) => x.trim());
};

/** Takes a text apart into sentences and words, without changing how it looks. */
function cut(text: HTMLElement): Bit[] {
  const bits: Bit[] = [];
  const add = (el: HTMLElement, word: boolean) => (bits.push({ el, word, at: [], order: 0 }), el);
  /** Bold words in a sentence are still words. */
  const words = (el: HTMLElement) => {
    if (el.matches('.when, img, br, .unseen, code') || !/\s/.test(el.textContent?.trim() ?? '')) return void add(el, true).classList.add('wd');
    for (const node of [...el.childNodes]) node.nodeType === 3 ? node.replaceWith(...parts((node as Text).data)) : words(node as HTMLElement);
  };
  const parts = (s: string) => cuts(s).filter(Boolean).map((w) => (w.trim() ? add(h('span.wd', null, w), true) : document.createTextNode(w)));
  const blocks = [...text.children].filter((b) => !b.classList.contains('before')) as HTMLElement[];
  const end = blocks.filter((b) => b.tagName === 'P' && !b.classList.contains('signature')).at(-1);
  for (const b of blocks) {
    if (b.tagName !== 'P') {
      b.dataset.n = '2';
      add(b, false);
      continue;
    }
    const some: HTMLElement[] = [h('span.sn')];
    let done = false;
    const next = () => done && (some.push(h('span.sn')), (done = false));
    for (const node of [...b.childNodes]) {
      if (node.nodeType !== 3) {
        next();
        const el = node as HTMLElement;
        some.at(-1)!.append(el);
        if (el.tagName !== 'BR') words(el);
        done = over((el.textContent ?? '').trim().split(/\s+/).at(-1) ?? '');
        continue;
      }
      for (const w of cuts((node as Text).data)) {
        if (!w) continue;
        if (!w.trim()) some.at(-1)!.append(w), next();
        else next(), some.at(-1)!.append(add(h('span.wd', null, w), true)), (done = over(w));
      }
    }
    b.replaceChildren(...some);
    let most = 0;
    for (const s of some) {
      const n = b.classList.contains('signature') ? 0 : weigh(s.textContent ?? '', b === end);
      s.dataset.n = String(n);
      most = Math.max(most, n);
    }
    b.dataset.n = String(most);
  }
  // What it is about is mostly said at the beginning. Where little else would be left, that stays, too.
  const said = [...text.querySelectorAll<HTMLElement>('.sn')];
  const lead = said.find((s) => +s.dataset.n! > 0);
  if (lead && said.filter((s) => +s.dataset.n! > 1).length < 3 && +lead.dataset.n! < 2) {
    lead.dataset.n = '2';
    lead.parentElement!.dataset.n = String(Math.max(2, +lead.parentElement!.dataset.n!));
  }
  // Everybody has said something. Their best sentence always stays.
  for (const least of [2, 3]) {
    const all = [...text.querySelectorAll<HTMLElement>('.sn')];
    if (!all.length || all.some((s) => +s.dataset.n! >= least)) continue;
    const best = all.reduce((a, s) => (+s.dataset.n! > +a.dataset.n! ? s : a));
    if (+best.dataset.n! > 0 || all.length === 1) best.dataset.n = best.parentElement!.dataset.n = String(least);
  }
  return bits;
}

export class Squeeze {
  private k = new Spring(0, [21, 0.84]);
  private parts: Part[] = [];
  private wide = 0;
  private open = false;
  private hand = 0;
  /** What the fingers are on stays below them. */
  private pin: { bit: Bit; part: Part; at: number } | null = null;
  private seg = new Seg([t('look.short.all'), t('look.short.brief'), t('look.short.asks')], (i) => this.go(i));
  readonly el = h('div.how-much', null, this.seg.el);
  constructor(
    private body: HTMLElement,
    private inner: HTMLElement,
  ) {
    body.addEventListener('wheel', (e) => {
      if (!e.ctrlKey) return;
      e.preventDefault();
      if (!this.ready(e.clientY)) return;
      const to = this.k.to + clamp(e.deltaY, -60, 60) * 0.0125;
      const [a, b] = [-1, this.most];
      // Beyond the end it still gives a little.
      this.k.go(to < a ? a - (1 - 1 / (1 + (a - to))) * 0.3 : to > b ? b + (1 - 1 / (1 + (to - b))) * 0.3 : to, [46, 1]);
      this.hand = now();
      run(this.step);
    }, { passive: false });
  }
  /** Where nobody asks for anything there is no last step. */
  private most = 2;
  /** Another letter, or (`more`) more of the same one. It is taken apart only when somebody wants to push it together. */
  take(more = false) {
    if (more && (this.open || this.k.to)) return;
    this.k.jump(0);
    this.parts = [];
    this.pin = null;
    this.open = false;
    this.inner.classList.remove('folding');
    delete this.inner.dataset.level;
    const all = this.texts();
    const says = all.map((x) => x.textContent ?? '');
    const long = says.reduce((n, s) => n + (CJK.test(s) ? s.length / 2.5 : s.split(/\s+/).length), 0);
    this.el.hidden = long < 110;
    this.seg.go(0, true);
    if (this.el.hidden) return;
    this.most = says.some((s) => sentences(s.slice(0, 20_000)).some((x, i, xs) => weigh(x, i === xs.length - 1) === 3)) ? 2 : 1;
    this.seg.button(2).hidden = this.most < 2;
  }
  private texts = () => [...this.inner.querySelectorAll<HTMLElement>('.said .text')];
  private cut() {
    this.parts = this.texts().map((text) => ({ text, bits: cut(text), high: [] }));
    this.wide = 0;
    this.most = this.inner.querySelector('.sn[data-n="3"]') ? 2 : 1;
    this.seg.button(2).hidden = this.most < 2;
  }
  /** Where everything is at every level. The lines are broken by the browser, so they are real lines. */
  private measure() {
    const wide = this.inner.offsetWidth;
    if (this.wide === wide && this.parts.every((p) => p.high.length)) return;
    this.wide = wide;
    for (const p of this.parts) {
      LEVELS.forEach((l, i) => {
        p.text.dataset.level = String(l);
        const o = p.text.getBoundingClientRect();
        p.high[i] = o.height;
        for (const b of p.bits) {
          const r = b.el.getBoundingClientRect();
          b.at[i] = { x: r.left - o.left, y: r.top - o.top, w: r.width, on: r.width > 0 || r.height > 0 };
        }
      });
      delete p.text.dataset.level;
      // What isn't there goes into the fold between what stays.
      LEVELS.forEach((_, i) => {
        let seam: At | null = null;
        for (const b of p.bits) {
          const a = b.at[i];
          if (a.on) seam = a;
          else b.at[i] = { x: b.at[i - 1].x, y: seam ? seam.y + 22 : 0, w: 0, on: false };
        }
      });
    }
  }
  private ready(y = win.h * 0.36) {
    if (this.open) return true;
    if (!this.parts.length) this.cut();
    if (!this.parts.length) return false;
    const level = Math.round(this.k.x);
    this.measure();
    // The line that is nearest to the hand, of those that are there now.
    let best = Infinity;
    const at = level + 1;
    for (const part of this.parts) {
      const top = part.text.getBoundingClientRect().top;
      for (const bit of part.bits) if (bit.at[at].on) {
        const d = Math.abs(top + bit.at[at].y + 12 - y);
        if (d < best) (best = d), (this.pin = { bit, part, at: top + bit.at[at].y });
      }
    }
    for (const p of this.parts) {
      const far = Math.max(1, p.high[1]);
      const from = this.pin?.part === p ? this.pin.bit.at[1].y : 0;
      for (const b of p.bits) b.order = Math.min(1, Math.abs(b.at[1].y - from) / far);
    }
    this.open = true;
    delete this.inner.dataset.level;
    this.inner.classList.add('folding');
    this.draw();
    return true;
  }
  /** 0: everything. */
  go(level: number) {
    const to = clamp(level, -1, this.most);
    if (to === this.k.to && !this.open) return;
    if (!this.ready()) return;
    this.hand = 0;
    this.k.go(to, [14, 0.88]);
    if (calm()) this.k.jump(to);
    run(this.step);
  }
  by = (n: number) => this.go(Math.round(this.k.to) + n);
  private step = (dt: number) => {
    if (!this.open) return false;
    // Let go, it falls to the nearest one.
    if (this.hand && now() - this.hand > 130) (this.hand = 0), this.k.go(clamp(Math.round(this.k.to), -1, this.most), [19, 0.72]);
    this.k.step(dt);
    if (!this.hand && this.k.still(0.0015)) return this.rest(), false;
    this.draw();
    return true;
  };
  private draw() {
    const s = this.k.x;
    const lo = clamp(Math.floor(s), -1, 1);
    const [a, b] = [lo + 1, lo + 2];
    const f = s - lo;
    for (const p of this.parts) {
      p.text.style.height = `${mix(p.high[a], p.high[b], f < 0 || f > 1 ? f : smooth(0, 1, f)).toFixed(1)}px`;
      for (const t of p.bits) {
        const [u, v, o] = [t.at[a], t.at[b], t.at[1]];
        // It begins below the hand and goes on from there.
        const e = f <= 0 || f >= 1 ? f : smooth(0, 1, f * 1.35 - 0.35 * t.order);
        const q = u.on && v.on ? 1 : u.on ? 1 - e : v.on ? e : 0;
        const big = t.word && a === 0 ? mix(LARGE, 1, e) : 1;
        const st = t.el.style;
        // Whoever goes to another line is hardly there on the way, so that nobody runs over anybody.
        const over = q === 1 && f > 0 && f < 1 && Math.abs(u.x - v.x) > 36 ? 1 - 0.82 * Math.sin(Math.PI * clamp(e)) ** 0.7 : 1;
        st.opacity = q < 0.999 ? String(smooth(0.25, 0.9, q)) : over < 1 ? over.toFixed(3) : '';
        const x = mix(u.x, v.x, e) - o.x;
        const y = mix(u.y, v.y, e) - o.y;
        st.transform = t.word || q < 1 || Math.abs(y) > 0.05 ? `translate3d(${x.toFixed(2)}px,${y.toFixed(2)}px,0) scale(${big.toFixed(3)},${(big * clamp(q, 0.02, 1)).toFixed(3)})` : '';
      }
    }
    if (this.pin) {
      const { bit, part, at } = this.pin;
      const e = f <= 0 || f >= 1 ? f : smooth(0, 1, f * 1.35 - 0.35 * bit.order);
      const y = part.text.offsetTop + mix(bit.at[a].y, bit.at[b].y, e);
      this.body.scrollTop = y - (at - this.body.getBoundingClientRect().top);
    }
    if (!this.el.hidden && this.seg.known) {
      const m = clamp(s, 0, this.most);
      const i = Math.min(this.most - 1, Math.floor(m));
      this.seg.between(m - i, i);
    }
  }
  /** Then it is a text again, with lines of its own. */
  private rest() {
    const l = this.k.to;
    this.open = false;
    this.pin = null;
    this.inner.classList.remove('folding');
    if (l) this.inner.dataset.level = String(l);
    for (const p of this.parts) {
      p.text.style.height = '';
      for (const b of p.bits) (b.el.style.transform = ''), (b.el.style.opacity = '');
    }
  }
}
