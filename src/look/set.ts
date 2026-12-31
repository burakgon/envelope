// What one has set. Most of it goes along with one from device to device (the settings of the app); what depends on how
// large a window is stays with this one.
import { ui, type Settings } from '../lib/stores/ui.svelte';

/** What belongs to this window. */
interface Here {
  /** How many days there are beside the mail. 0: as many as fit well, -1: none. */ days: number;
  /** And how many when the calendar has the window. */ views: 1 | 3 | 7;
  /** On a phone. */ few: 1 | 3 | 7;
  /** Whether a week has its weekend. */ ends: boolean;
  /** Without the hours in which there is nothing. */ list: boolean;
}
const first: Here = { days: 0, views: 7, few: 1, ends: true, list: false };
const NAME = 'envelope.look.window';
const read = (): Partial<Here> => {
  try {
    return JSON.parse(localStorage.getItem(NAME) ?? '{}');
  } catch {
    return {};
  }
};
const here: Here = { ...first, ...read() };
export const keep = () => {
  try {
    localStorage.setItem(NAME, JSON.stringify(here));
  } catch {
    /* without storage it is forgotten with the window */
  }
};

const all = () => ui.settings;
const put = <K extends keyof Settings>(k: K, v: Settings[K]) => ui.set(k, v);
export const set = {
  get days() { return here.days; }, set days(v) { here.days = v; },
  get views() { return here.views; }, set views(v) { here.views = v; },
  get few() { return here.few; }, set few(v) { here.few = v; },
  get ends() { return here.ends; }, set ends(v) { here.ends = v; },
  get list() { return here.list; }, set list(v) { here.list = v; },

  get theme() { return all().theme; }, set theme(v) { put('theme', v); },
  get dark() { return ui.isDark; },
  get dense() { return all().density === 'compact'; }, set dense(v) { put('density', v ? 'compact' : 'comfortable'); },
  get lining() { return all().lining; }, set lining(v) { put('lining', v); },
  get bundles() { return all().splitInbox; }, set bundles(v) { put('splitInbox', v); },
  get after() { return all().afterMove; }, set after(v) { put('afterMove', v); },
  /** What becomes of a letter one pulls to the left. */
  get left() { return all().swipeLeft === 'trash' ? 'trash' : 'archive'; }, set left(v) { put('swipeLeft', v); },
  get weeks() { return all().calendarWeekNumbers; }, set weeks(v) { put('calendarWeekNumbers', v); },
  /** With which day a week begins, Monday is 0. */
  get starts() { return (all().weekStart + 6) % 7; }, set starts(v) { put('weekStart', (v + 1) % 7); },
  /** What it is somewhere else. */
  get zone() { return all().showSecondTimeZone ? all().secondTimeZone : ''; }, set zone(v) { if (v) put('secondTimeZone', v); put('showSecondTimeZone', !!v); },
  /** What is to be done lies in the calendar, too. */
  get jobs() { return all().calendarTasks; }, set jobs(v) { put('calendarTasks', v); },
  /** How long before something begins one is told, in minutes. */
  get before() { return all().defaultAlarm; }, set before(v) { put('defaultAlarm', v); },
  /** How long something lasts, unless one says so. */
  /** How long something lasts if nobody says it. */
  get long() { return all().defaultEventMinutes || 60; }, set long(v) { put('defaultEventMinutes', v); },
  get undo() { return all().undoSendSeconds; }, set undo(v) { put('undoSendSeconds', v); },
  /** Answers go to everybody. */
  get all() { return all().defaultReply === 'replyAll'; }, set all(v) { put('defaultReply', v ? 'replyAll' : 'reply'); },
  /** What was answered is put away. */
  get auto() { return all().sendAndArchive; }, set auto(v) { put('sendAndArchive', v); },
  get helper() { return all().aiEnabled; }, set helper(v) { put('aiEnabled', v); },
  get lately() { return all().recentSearches; }, set lately(v) { put('recentSearches', v); },
};
/** The hour a day begins at which one works. */
export const DAWN = 9;
