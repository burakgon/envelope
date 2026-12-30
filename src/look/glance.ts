// Whoever one rests the pointer on stands out in the calendar beside: one sees when one meets, without looking it up.
import { list, time } from './app';
import { people, type Id, type Person } from './world';

let seen: Id | null = null;
let wait = 0;
const at = (t: Element): Id | null => {
  const row = t.closest('.row.person');
  const id = row ? (list.rows.find((r) => r.el === row)?.item as Person | undefined)?.id : t.closest<HTMLElement>('[data-sees]')?.dataset.sees;
  return id && id !== 'you' && id !== 'us' && !people[id].machine ? id : null;
};
const look = (id: Id | null) => {
  if (id === seen) return;
  seen = id;
  clearTimeout(wait);
  // Who only passes by leaves the calendar alone. From one to the next it goes along at once.
  if (id && !time.el.classList.contains('looks')) wait = window.setTimeout(() => time.look(id), 140);
  else time.look(id);
};
document.addEventListener('pointerover', (e) => e.pointerType !== 'touch' && look(at(e.target as Element)));
document.documentElement.addEventListener('pointerleave', () => look(null));
addEventListener('pointerdown', () => look(null), true);
