#!/usr/bin/env bun
// Tests what a letter says about days and hours ("Thursday at 3", "yarın saat 15:00"): the interface makes a button of
// each. What is no time must stay a word. Also how long something takes, and birthdays as somebody types them.
//
//   bun run test:times

process.env.TZ = 'Europe/Berlin';
const { times, lasts, born } = await import(new URL('../src/look/mail/tongue.ts', import.meta.url).href);

let failed = 0;
let checks = 0;
function check(name, got, want) {
  checks++;
  if (got === want) return;
  failed++;
  console.log(`FAIL ${name}\n     got  ${got}\n     want ${want}`);
}

// A Tuesday. "+2 15:00" is Thursday at three.
const written = new Date(2026, 11, 29, 9, 0);
const hour = (min) => `${Math.floor(min / 60)}:${String(min % 60).padStart(2, '0')}`;
const found = (text, locale) => times(text, locale, written).filter((f) => !f.loose).map((f) => `+${f.day} ${hour(f.from)}${f.to ? `-${hour(f.to)}` : ''} ${text.slice(f.at, f.end)}`).join(' | ');

const said = {
  en: [
    ['Would Thursday at 3 work for you?', '+2 15:00 Thursday at 3'],
    ['Lunch on Friday, 12:30? Or Saturday at noon.', '+3 12:30 Friday, 12:30 | +4 12:00 Saturday at noon'],
    ['The flight leaves on 14 January at 10:45 from gate 4.', '+16 10:45 14 January at 10:45'],
    ['Let us meet tomorrow from 10 to 11.', '+1 10:00-11:00 tomorrow from 10 to 11'],
    ['We could do January 14th, 3-4pm in the small room.', '+16 15:00-16:00 January 14th, 3-4pm'],
    ['Thursday, 14 January 2027, 10:30 - 11:15', '+16 10:30-11:15 Thursday, 14 January 2027, 10:30 - 11:15'],
    ['We moved it from 10:00 to 11:30 on Friday', '+3 10:00-11:30 from 10:00 to 11:30 on Friday'],
    ['Dinner tonight at 8?', '+0 20:00 tonight at 8'],
    ['next Thursday at 9 am', '+9 9:00 next Thursday at 9 am'],
    ['half past 4 on Wednesday', '+1 16:30 half past 4 on Wednesday'],
    ['10:30 on Thursday', '+2 10:30 10:30 on Thursday'],
    ['Thursday 3', '+2 15:00 Thursday 3'],
    ['Thursday at ten works for me.', '+2 10:00 Thursday at ten'],
    ['The train is on Thursday, 31 December at 18:04.', '+2 18:04 Thursday, 31 December at 18:04'],
    // None of these is a time.
    ['I paid $30 on Monday, 3 items, and the invoice is for 14 January.', ''],
    ['Version 2.10 is out on Thursday. 10 people came.', ''],
    ['It was 5 degrees on Sunday and 12 on Monday', ''],
    ['Your order 12345 will arrive between Thursday and Friday', ''],
    ['It costs 3.50 on Monday', ''],
    ['Tomorrow we are at two places', ''],
    ['Tomorrow we meet at one of the usual places', ''],
    ['Room 4, Thursday', ''],
    ['every Thursday', ''],
  ],
  tr: [
    ['Perşembe günü saat 15:00 uygun mu?', '+2 15:00 Perşembe günü saat 15:00'],
    ['Yarın saat 3’te görüşelim mi, yarım saat sürer', '+1 15:00 Yarın saat 3'],
    ["Yarın 3'te görüşelim", '+1 15:00 Yarın 3'],
    ['Yarın saat üçte görüşelim', '+1 15:00 Yarın saat üçte'],
    ['Cuma onda oradayım', '+3 10:00 Cuma onda'],
    ['Yarın saat 3 buçukta görüşelim', '+1 15:30 Yarın saat 3 buçukta'],
    ['14 Ocak Perşembe 10:30’da toplantı var', '+16 10:30 14 Ocak Perşembe 10:30'],
    ['Cuma 14.00 - 15.00 arası müsaidim', '+3 14:00-15:00 Cuma 14.00 - 15.00'],
    ['bu akşam 8’de yemek', '+0 20:00 bu akşam 8'],
    ['Yarın bir toplantı var', ''],
    ["See you on Thursday at 3", '+2 15:00 Thursday at 3'],
  ],
  de: [
    ['Passt dir Donnerstag um 15 Uhr?', '+2 15:00 Donnerstag um 15 Uhr'],
    ['Wir treffen uns am 14. Januar von 10 bis 11 Uhr.', '+16 10:00-11:00 14. Januar von 10 bis 11 Uhr'],
    ['Donnerstag, den 14. Januar, 15:00 bis 16:00 Uhr', '+16 15:00-16:00 Donnerstag, den 14. Januar, 15:00 bis 16:00 Uhr'],
    ['Morgen um halb zehn, oder übermorgen 9:30?', '+1 9:30 Morgen um halb zehn | +2 9:30 übermorgen 9:30'],
    ['Am 14.01.2027 um 10:30', '+16 10:30 14.01.2027 um 10:30'],
    ['10.30 Uhr am Donnerstag', '+2 10:30 10.30 Uhr am Donnerstag'],
    ['Donnerstag um ein Uhr', '+2 13:00 Donnerstag um ein Uhr'],
    ['Ich möchte dich morgen um ein Treffen bitten', ''],
  ],
  fr: [
    ['On se voit jeudi à 15h30 ?', '+2 15:30 jeudi à 15h30'],
    ['Rendez-vous le 14 janvier à 10 h', '+16 10:00 14 janvier à 10 h'],
    ['demain à 10 heures et demie', '+1 10:30 demain à 10 heures et demie'],
    ['demain à dix heures', '+1 10:00 demain à dix heures'],
    ['Je suis demain à une réunion', ''],
  ],
  es: [
    ['¿Quedamos mañana a las 10? por la mañana no puedo', '+1 10:00 mañana a las 10'],
    ['el 14 de enero a las 15:00', '+16 15:00 14 de enero a las 15:00'],
    ['mañana a las 10 y media', '+1 10:30 mañana a las 10 y media'],
    ['el jueves a las diez', '+2 10:00 jueves a las diez'],
  ],
  it: [['Ci vediamo domani alle 15', '+1 15:00 domani alle 15'], ['giovedì alle dieci in ufficio', '+2 10:00 giovedì alle dieci']],
  pl: [['Spotkajmy się w środę o 15:00', '+1 15:00 środę o 15:00'], ['w czwartek o 10', '+2 10:00 czwartek o 10'], ['w czwartek o dziesiątej w biurze', '+2 10:00 czwartek o dziesiątej']],
  'pt-BR': [['Pode ser quinta-feira às 15h?', '+2 15:00 quinta-feira às 15h'], ['amanhã às 10h30', '+1 10:30 amanhã às 10h30'], ['amanhã às dez', '+1 10:00 amanhã às dez']],
  ja: [['木曜日の15時はいかがですか？', '+2 15:00 木曜日の15時'], ['1月14日10時半から11時まで', '+16 10:30-11:00 1月14日10時半から11時']],
  'zh-CN': [['明天下午3点见面可以吗？', '+1 15:00 明天下午3点'], ['1月14日 10:30', '+16 10:30 1月14日 10:30'], ['明天下午三点半见', '+1 15:30 明天下午三点半'], ['后天十一点', '+2 11:00 后天十一点'], ['明天早一点来', '']],
};
for (const [locale, cases] of Object.entries(said)) for (const [text, want] of cases) check(`[${locale}] ${text}`, found(text, locale), want);

const long = (text) => lasts(text)?.min ?? null;
for (const [text, want] of [
  ['See you Thursday 3pm for half an hour', 30], ['for an hour', 60], ['45 minutes', 45], ['1,5 Stunden', 90], ['yarım saat sürer', 30], ['30分', 30], ['no idea how long', null],
  // The hour something begins at isn't how long it takes.
  ['demain à 10 heures et demie', null], ['Pode ser quinta-feira às 15h?', null], ['Rendez-vous le 14 janvier à 10 h', null],
]) check(`how long: ${text}`, long(text), want);

for (const [locale, text, want] of [
  ['en-US', '14 March 1990', '1990-03-14'], ['en-US', '3/14', '--03-14'], ['de', '14.3.', '--03-14'], ['de', '14. März 1990', '1990-03-14'], ['tr', "14 Mart", '--03-14'], ['en-US', '1990-03-14', '1990-03-14'], ['en-US', '31/12/1990', '1990-12-31'],
  ['en-US', '30 February', null], ['en-US', 'soon', null],
]) check(`born: ${text}`, born(text, locale), want);

// A long letter is read while it opens.
const letter = 'On Thursday we looked at 4 rooms and at 5 prices. '.repeat(400);
const began = performance.now();
times(letter, 'tr', written);
const took = performance.now() - began;
check('20 KB of text take no time', took < 120, true);

if (failed) {
  console.log(`\n${failed} of ${checks} check(s) failed`);
  process.exit(1);
}
console.log(`ok   ${checks} checks of days and hours in ten languages, 20 KB in ${took.toFixed(0)} ms`);
