// Finds days and hours in what somebody has written: "Thursday at 3", "am 14. Januar um 10 Uhr", "yarın saat 15:00". It
// knows the language of the interface, and English. All of it happens here, nothing of it leaves the computer. Nothing of
// the app is needed for it, so that it can be tested by itself (`bun run test:times`).
import { pattern } from '../../lib/utils/pattern';

/** A piece of the text: which day, and from when to when. `day` counts from the day it was written on. */
export interface Found { at: number; end: number; day: number | null; from: number | null; to: number | null; /** No day was said, or no hour. */ loose: boolean }

interface Words { today: string; tomorrow: string; after: string; /** Before an hour. */ at: string; next?: string; /** After a day. */ tail?: string; days?: string[][]; evening: string; to: string; /** The hours from one to twelve, as words. What stands behind a colon says by itself that it is an hour, and what ends with `!` only together with "o'clock". */ hours: string }
const L = '\\p{L}';
/** Beside what Intl says about weekdays and months: the small words, and other forms of those names. */
const TONGUES: Record<string, Words> = {
  en: { today: 'today|this (?:morning|afternoon|evening)|tonight', tomorrow: 'tomorrow', after: '(?:the )?day after tomorrow', at: 'at|from|around|by|before|after|until|@', next: 'next', evening: 'evening|tonight|afternoon|pm', to: 'to|till|until', days: [['mon'], ['tue', 'tues'], ['wed'], ['thu', 'thur', 'thurs'], ['fri'], ['sat'], ['sun']], hours: 'one two three four five six seven eight nine ten eleven twelve|noon|midday' },
  tr: { today: 'bugün|bu (?:sabah|akşam|öğlen?)', tomorrow: 'yarın', after: 'öbür gün|yarından sonra(?:ki gün)?', at: 'saat', next: 'gelecek|önümüzdeki|haftaya', tail: `(?:[’']?\\p{Ll}{1,5})?(?: günü)?`, evening: 'akşam|öğleden sonra|bu akşam', to: 'ile|ila', hours: 'bir:birde iki:ikide üç:üçte dört:dörtte beş:beşte altı:altıda yedi:yedide sekiz:sekizde dokuz:dokuzda on:onda on_bir:on_birde on_iki:on_ikide' },
  de: { today: 'heute', tomorrow: 'morgen', after: 'übermorgen', at: 'um|ab|gegen|von|vor|nach|bis', next: 'nächste[nrs]?|kommende[nrs]?', evening: 'abends?|nachmittags?', to: 'bis', hours: 'eins|ein! zwei drei vier fünf sechs sieben acht neun zehn elf zwölf|mittag' },
  es: { today: 'hoy', tomorrow: '(?<!la )mañana', after: 'pasado mañana', at: 'a las?|desde las?|sobre las?|antes de las?', next: 'próximo', evening: 'tarde|noche', to: 'a|hasta las?', hours: 'una dos tres cuatro cinco seis siete ocho nueve diez once doce' },
  fr: { today: 'aujourd[’\']hui|ce soir|ce matin|cet après-midi', tomorrow: 'demain', after: 'après[- ]demain', at: 'à|vers|dès|avant|de', next: 'prochain', evening: 'soir|après-midi', to: 'à|jusqu[’\']à', hours: 'une! deux! trois! quatre! cinq! six! sept! huit! neuf! dix! onze! douze!|midi' },
  it: { today: 'oggi|stasera|stamattina', tomorrow: 'domani', after: 'dopodomani', at: 'alle|dalle|verso le|entro le|ore', next: 'prossim[oa]', evening: 'sera|pomeriggio|stasera', to: 'alle', hours: 'una due tre quattro cinque sei sette otto nove dieci undici dodici' },
  ja: { today: '今日|本日|今晩|今夜', tomorrow: '明日', after: '明後日', at: '', next: '来週(?:の)?', evening: '午後|夜|夕方|今晩|今夜', to: 'から|〜|～', hours: '' },
  pl: { today: 'dziś|dzisiaj', tomorrow: 'jutro', after: 'pojutrze', at: 'o|od|około|przed|po', next: 'przyszł(?:y|ą)|następn(?:y|ą)', evening: 'wieczorem|po południu', to: 'do', days: [[], ['wtorku'], ['środę', 'środy'], ['czwartku'], ['piątku'], ['sobotę', 'soboty'], ['niedzielę', 'niedzieli']], hours: 'pierwszej drugiej trzeciej czwartej piątej szóstej siódmej ósmej dziewiątej dziesiątej jedenastej dwunastej' },
  pt: { today: 'hoje', tomorrow: 'amanhã', after: 'depois de amanhã', at: 'às|as|à|a partir das|por volta das', next: 'próxim[oa]', evening: 'tarde|noite', to: 'às|até as|a', days: [['segunda'], ['terça'], ['quarta'], ['quinta'], ['sexta'], [], []], hours: 'uma duas três quatro cinco seis sete oito nove dez onze doze' },
  zh: { today: '今天|今日|今晚', tomorrow: '明天|明日|明晚', after: '后天|後天', at: '', next: '下(?:个)?', evening: '下午|晚上|今晚|明晚|傍晚', to: '到|至|-', days: [['周一', '礼拜一'], ['周二', '礼拜二'], ['周三', '礼拜三'], ['周四', '礼拜四'], ['周五', '礼拜五'], ['周六', '礼拜六'], ['周日', '周天', '星期天', '礼拜天']], hours: '' },
};
const KANJI = '一二三四五六七八九十';

interface Tongue { /** Which hour a word is, whether it can be nothing else, or needs "o'clock". */ hours: Map<string, { at: number; sure?: boolean; bare?: boolean }>; day: RegExp; time: RegExp; days: Map<string, number>; months: Map<string, number>; evening: RegExp; /** What may stand between a day and its hour, and between an hour and its day. */ joins: RegExp; close: RegExp; cjk: boolean }
const made = new Map<string, Tongue>();
const quote = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const low = (s: string) => s.toLocaleLowerCase('en').normalize('NFC');
/** Longer names first: "June" is not "Jun" and an e. */
const either = (all: Iterable<string>) => [...new Set(all)].filter(Boolean).sort((a, b) => b.length - a.length).map(quote).join('|');
function tongue(locale: string): Tongue {
  const had = made.get(locale);
  if (had) return had;
  const lang = locale.split('-')[0];
  const langs = [...new Set([TONGUES[lang] ? lang : 'en', 'en'])];
  const cjk = lang === 'ja' || lang === 'zh';
  const days = new Map<string, number>();
  const months = new Map<string, number>();
  for (const l of langs) {
    const full = l === lang ? locale : l;
    const [d, m, m3] = [{ weekday: 'long' }, { day: 'numeric', month: 'long' }, { month: 'short' }].map((o) => new Intl.DateTimeFormat(full, o as Intl.DateTimeFormatOptions));
    const alone = new Intl.DateTimeFormat(full, { month: 'long' });
    for (let i = 0; i < 7; i++) {
      const name = low(d.format(new Date(2024, 0, 1 + i)));
      for (const s of [name, name.replace(/-feira$/, ''), ...(TONGUES[l].days?.[i] ?? [])]) days.set(s, i);
    }
    if (l === 'ja' || l === 'zh') continue;
    for (let i = 0; i < 12; i++) {
      const at = new Date(2024, i, 14);
      // In a date some languages say the name of a month in another form.
      const within = m.formatToParts(at).find((p) => p.type === 'month')?.value ?? '';
      const short = low(m3.format(at)).replace(/\.$/, '');
      for (const s of [low(within), low(alone.format(at)), short.length > 2 ? short : '']) if (s && !/^\d/.test(s)) months.set(s, i);
    }
  }
  const hours: Tongue['hours'] = new Map();
  for (const l of langs) TONGUES[l].hours.split(' ').forEach((w, i) => {
    const [plain, sure] = w.split(':');
    for (const x of plain.split('|')) if (x) hours.set(x.replace('_', ' ').replace('!', ''), { at: i + 1, bare: x.endsWith('!'), sure: /^(?:noon|midday|mittag|midi)$/.test(x) });
    if (sure) hours.set(sure.replace('_', ' '), { at: i + 1, sure: true });
  });
  const all = (k: 'today' | 'tomorrow' | 'after' | 'at' | 'next' | 'evening' | 'to') => langs.map((l) => TONGUES[l][k]).filter(Boolean).join('|');
  const [open, close] = cjk ? ['', ''] : ['(?<![\\p{L}\\p{N}])', '(?![\\p{L}\\p{N}])'];
  const tail = TONGUES[lang]?.tail ?? '';
  const mon = either(months.keys());
  const day = [
    `(?<after>${all('after')})${tail}`,
    `(?<tomorrow>${all('tomorrow')})${tail}`,
    `(?<today>${all('today')})${tail}`,
    `(?:(?<next>${all('next')}) ?)?(?<week>${either(days.keys())})(?:-feira)?${tail}(?: (?<nextAfter>prochain|próximo|prossim[oa]|que vem))?`,
    `(?<d1>\\d{1,2})(?:st|nd|rd|th|\\.|º|er)?(?: of| de)? (?<m1>${mon})${tail}\\.?(?:,? (?:de )?(?<y1>20\\d\\d))?`,
    `(?<m2>${mon})\\.? (?<d2>\\d{1,2})(?:st|nd|rd|th)?(?:,? (?<y2>20\\d\\d))?`,
    `(?<iso>20\\d\\d-\\d\\d-\\d\\d)`,
    `(?:(?<y3>20\\d\\d)年)?(?<m3>\\d{1,2})月(?<d3>\\d{1,2})[日号]`,
    ...(langs[0] === 'en' ? [] : [`(?<d4>\\d{1,2})[./](?<m4>0?[1-9]|1[0-2])[./](?<y4>20\\d\\d|\\d\\d)?`]),
  ];
  const half = '(?:am|pm|a\\.m\\.|p\\.m\\.)';
  const units = '(?:uhr|heures?|horas?|h|o[’\']?clock)';
  const num = `\\d{1,2}|${either(hours.keys())}`;
  /** "3 buçuk", "10 y media", "10 heures et demie" */
  const and = ' ?(?:buçuk|y media|e meia|e mezz[ao]|et demie)';
  const one = (n: string) => `(?:(?<at${n}>${all('at')}) ?)?(?:(?:half past|(?<hp${n}>halb)) (?<hh${n}>${num})|(?<h${n}>\\d{1,2})(?:[:.](?<m${n}>[0-5]\\d)(?![.:]?\\d)|h(?<mh${n}>[0-5]\\d))(?: ?(?<ap${n}>${half}))?(?: ?uhr)?|(?<x${n}>${num})(?: ?(?<xp${n}>${half})| ?(?<u${n}>${units}))?(?<and${n}>${and}${tail})?)`;
  const eastern = (n: string) => `(?<k${n}>\\d{1,2}|(?<!十)(?:十[一二]?|[二两兩三四五六七八九]|(?<=[午时時])一))(?:[時点點:：](?:(?<kh${n}>半)|(?<km${n}>\\d{1,2})分?)?)`;
  const time = cjk
    ? `(?:${eastern('A')})(?: ?(?:${all('to')}|[-–—]) ?(?:${eastern('B')}))?|${open}(?:${one('C')})${close}`
    : `${open}(?:${one('A')})(?:(?: ?[-–—] ?| (?:${all('to')}) )(?:${one('B')}))?${close}`;
  const t: Tongue = {
    hours,
    day: pattern(`${open}(?:${day.join('|')})${close}`, 'giu'),
    time: pattern(time, 'giu'),
    days, months, cjk,
    evening: pattern(all('evening'), 'iu'),
    joins: pattern(`^[\\s,.()·|–—-]*(?:${L}{1,12}[\\s,]+){0,3}$`, 'iu'),
    close: /^[\s,.()·|–—-]*(?:(?:the|on|this|am|den|dem|le|el|la|il|w|we|na|dia|de|em|no|günü|von|of)[\s,]+){0,2}$/iu,
  };
  made.set(locale, t);
  return t;
}

const number = (d: Date) => Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()) / 864e5;
type Groups = Record<string, string | undefined>;
function dayIn(g: Groups, t: Tongue, base: Date): number | null {
  if (g.today) return 0;
  if (g.tomorrow) return 1;
  if (g.after) return 2;
  const today = (base.getDay() + 6) % 7;
  if (g.week) {
    const i = t.days.get(low(g.week));
    if (i === undefined) return null;
    const d = (i - today + 7) % 7;
    return (g.next || g.nextAfter) && d < 7 - today ? d + 7 : d;
  }
  const d = +(g.d1 ?? g.d2 ?? g.d3 ?? g.d4 ?? 0);
  const m = g.m1 ? t.months.get(low(g.m1)) : g.m2 ? t.months.get(low(g.m2)) : g.m3 || g.m4 ? +(g.m3 ?? g.m4!) - 1 : undefined;
  const y = g.y1 ?? g.y2 ?? g.y3 ?? g.y4;
  let at: Date;
  if (g.iso) at = new Date(`${g.iso}T00:00`);
  else {
    if (m === undefined || d < 1 || d > 31) return null;
    at = new Date(y ? (+y < 100 ? 2000 + +y : +y) : base.getFullYear(), m, d);
    if (at.getMonth() !== m) return null;
    // Without a year it is the next time there is such a day, unless it has just been.
    if (!y && number(base) - number(at) > 60) at = new Date(base.getFullYear() + 1, m, d);
  }
  return Number.isNaN(at.getTime()) ? null : number(at) - number(base);
}
/** A birthday, as somebody writes it, with its year or without: "14 March 1990", "3/14", "14.3.". The way address books keep
 *  it, `YYYY-MM-DD` or `--MM-DD`, or null if it is none. */
export function born(s: string, locale: string): string | null {
  const two = (n: number) => String(n).padStart(2, '0');
  const made = (y: string | undefined, m: number, d: number) => {
    // A day there is at least every four years.
    const at = new Date(y ? +y : 2000, m - 1, d);
    return m < 1 || m > 12 || at.getMonth() !== m - 1 || at.getDate() !== d ? null : `${y ?? '-'}-${two(m)}-${two(d)}`;
  };
  const iso = s.trim().match(/^(\d{4}|-)-(\d{1,2})-(\d{1,2})$/);
  if (iso) return made(iso[1] === '-' ? undefined : iso[1], +iso[2], +iso[3]);
  const y = s.match(pattern(String.raw`(?<!\d)(?:1[89]|20)\d\d(?!\d)`))?.[0];
  const rest = low(y ? s.replace(y, ' ') : s);
  const t = tongue(locale);
  const d = +(rest.match(pattern(String.raw`(?<!\d)\d{1,2}(?!\d)`))?.[0] ?? 0);
  for (const w of rest.match(/[\p{L}\p{M}]+/gu) ?? []) {
    // "Ocak'ta", "marca": the longest name there is in it.
    const m = t.months.get(w) ?? [...t.months].filter(([k]) => w.startsWith(k)).sort((a, b) => b[0].length - a[0].length)[0]?.[1];
    if (m !== undefined && d) return made(y, m + 1, d);
  }
  const n = rest.match(/\d{1,2}/g)?.map(Number) ?? [];
  if (n.length !== 2 || /[\p{L}]{3,}/u.test(rest)) return null;
  const first = new Intl.DateTimeFormat(locale, { day: 'numeric', month: 'numeric' }).formatToParts(0).find((x) => x.type === 'day' || x.type === 'month')!.type;
  // Beyond twelve it can only be the day, whoever writes it first.
  const [m, day] = (first === 'month' ? n[0] <= 12 : n[1] > 12) ? n : [n[1], n[0]];
  return made(y, m, day);
}
interface Hour { min: number; /** It can only be an hour. */ sure: boolean; /** It is a word that counts other things as well. */ word?: boolean; half: string | undefined }
function hourIn(g: Groups, n: string, t: Tongue): Hour | null {
  const k = g[`k${n}`];
  if (k) {
    const h = /\d/.test(k) ? +k : k.length > 1 ? 11 + KANJI.indexOf(k[1]) : KANJI.indexOf(k.replace(/[两兩]/, '二')) + 1;
    return h > 24 ? null : { min: h * 60 + (g[`kh${n}`] ? 30 : +(g[`km${n}`] ?? 0)), sure: true, half: undefined };
  }
  const past = g[`hh${n}`];
  const x = g[`x${n}`];
  const raw = g[`h${n}`] ?? past ?? x;
  if (!raw) return null;
  const word = t.hours.get(low(raw));
  let h = word?.at ?? +raw;
  // "halb zehn" is half an hour before ten.
  if (g[`hp${n}`]) h = h === 1 ? 12 : h - 1;
  const mm = past || g[`and${n}`] ? 30 : +(g[`m${n}`] ?? g[`mh${n}`] ?? 0);
  const half = low(g[`ap${n}`] ?? g[`xp${n}`] ?? '').replace(/\./g, '') || undefined;
  if (h > 24 || (half && (h < 1 || h > 12))) return null;
  if (half === 'pm' && h < 12) h += 12;
  else if (half === 'am' && h === 12) h = 0;
  // Nobody means three at night by "at 3".
  else if (!half && h > 0 && h < 8 && (x !== undefined || past !== undefined || raw.length < 2)) h += 12;
  const said = !!half || !!g[`u${n}`] || !!g[`and${n}`] || past !== undefined;
  // "à une réunion", "um ein Treffen"
  if (word?.bare && !said) return null;
  return { min: Math.min(1440, h * 60 + mm), sure: !x || said || !!g[`at${n}`] || !!word?.sure, word: !!word && !said && !word.sure, half };
}

/**
 * Everything in a text that says when. `base`: the day it was written on. Only what has both a day and an hour is sure to be
 * a time somebody means; the rest comes along as `loose`, for whoever types in a field that is about times.
 */
export function times(s: string, locale: string, base: Date): Found[] {
  const t = tongue(locale);
  const days: { at: number; end: number; day: number; used?: boolean; late: boolean; name: boolean }[] = [];
  for (const m of s.matchAll(t.day)) {
    const day = dayIn(m.groups!, t, base);
    if (day === null) continue;
    const d = { at: m.index, end: m.index + m[0].length, day, late: t.evening.test(m[0]), name: !!m.groups!.week };
    // "Thursday, 14 January" is one day, and the date says which.
    const was = days.at(-1);
    if (was && was.name !== d.name && /^[\s,(]{0,3}(?:(?:the|den|le|el|il) )?$/i.test(s.slice(was.end, d.at))) Object.assign(was, { end: d.end, day: was.name ? d.day : was.day, name: false });
    else days.push(d);
  }
  const out: Found[] = [];
  for (const m of s.matchAll(t.time)) {
    const g = m.groups!;
    const a = hourIn(g, g.kA || g.hA || g.hhA || g.xA ? 'A' : 'C', t);
    if (!a) continue;
    let [at, end] = [m.index, m.index + m[0].length];
    // The day of a date is no hour: "14 January".
    if (days.some((d) => at < d.end && end > d.at)) continue;
    let b = hourIn(g, 'B', t);
    // Money, parts and versions are no hours either.
    if (/^\s?(?:%|€|\$|£|₺|zł|kg|km|cm|mm|gb|mb|tb|x\b)/i.test(s.slice(end)) || /[€$£₺#/]\s?$/.test(s.slice(0, at))) continue;
    if (b?.half && !a.half && a.min >= 12 * 60 && b.half === 'am') a.min -= 12 * 60;
    else if (b?.half === 'pm' && !a.half && a.min < 8 * 60) a.min += 12 * 60;
    if (b && b.min <= a.min) b = b.min + 720 <= 1440 && b.min + 720 > a.min ? { ...b, min: b.min + 720 } : null;
    const after = s.slice(end);
    // A dot is in many numbers: "2.10" is an hour only right behind its day, or if somebody says that it is one.
    const dotted = /\d\.\d/.test(m[0]) && !g.atA && !g.apA && !b && !/uhr/i.test(m[0]);
    let near: (typeof days)[number] | null = null;
    for (const d of days) {
      if (d.used || (dotted && d.at >= end)) continue;
      const gap = d.end <= at ? s.slice(d.end, at) : s.slice(end, d.at);
      if (gap.length > 26 || /[!?\n。！？]|\.\s+\p{Lu}/u.test(gap) || !(t.cjk || (d.end <= at && !dotted ? t.joins : t.close).test(gap))) continue;
      if (!near || Math.abs(d.at - at) < Math.abs(near.at - at)) near = d;
    }
    if (!near && !a.sure) continue;
    // "tomorrow we are at two places": what a word counts comes right behind it, unless the day is there.
    if (a.word && !b && !(near && Math.min(Math.abs(at - near.end), Math.abs(near.at - end)) < 3) && !/^\s*(?:$|[^\p{L}\p{N}\s]|(?!of(?!\p{L}))\p{L}{1,3}(?!\p{L}))/u.test(after)) continue;
    // "Room 4, Thursday" is no hour: without anything that makes it one it has to stand right behind the day.
    if (near && !a.sure && !b && !(near.end <= at && at - near.end < 3 && /^\s*(?:[.,;:!?)’']|$)/.test(after))) continue;
    let from = a.min;
    // "tonight at 8", "明晚8点"
    if (!a.half && from < 12 * 60 && from >= 60 && (near?.late || (t.cjk && t.evening.test(s.slice(Math.max(0, at - 4), at))))) (from += 720), b && b.min <= from && (b.min += 720);
    if (near) (near.used = true), (at = Math.min(at, near.at)), (end = Math.max(end, near.end));
    out.push({ at, end, day: near?.day ?? null, from, to: b ? b.min : null, loose: !near });
  }
  for (const d of days) if (!d.used) out.push({ at: d.at, end: d.end, day: d.day, from: null, to: null, loose: true });
  return out.sort((a, b) => a.at - b.at);
}
/** How long it takes, if somebody says so: "for an hour", "45 minutes", "1,5 Stunden". Minutes, and where that stands. */
export function lasts(s: string): { min: number; at: number; end: number } | null {
  // Behind "at" it is the hour it begins at: "à 10 heures", "às 15h".
  const m = pattern(String.raw`(?<![\p{L}\p{N}]|(?<![\p{L}\p{N}])(?:at|um|ab|gegen|von|bis|vor|nach|a|a las?|à|dès|vers|às|alle|ore|o|od|saat) )(?:(?:for|für|por|durante|pendant|pour|per|przez) )?(?:(?<half>half an hour|eine halbe stunde|media hora|une demi-heure|mezz[’']ora|pół godziny|meia hora|yarım saat|30分)|(?<one>an hour|eine stunde|una hora|une heure|un[’']ora|godzinę|uma hora|bir saat)|(?<n>\d+(?:[.,]\d+)?) ?(?:(?<h>h|hours?|hrs?|stunden?|std|horas?|heures?|ore|godzin[yę]?|saat|時間|小时|小時)|(?<m>m|min|mins|minutes?|minuten|minutos?|minuti|minut|dakika|dk|分鐘?|分钟)))(?![\p{L}\p{N}:])`, 'iu').exec(s);
  if (!m) return null;
  const g = m.groups!;
  const n = g.n ? parseFloat(g.n.replace(',', '.')) : 0;
  const min = g.half ? 30 : g.one ? 60 : g.h ? n * 60 : n;
  return min >= 5 && min <= 1440 ? { min: Math.round(min), at: m.index, end: m.index + m[0].length } : null;
}
