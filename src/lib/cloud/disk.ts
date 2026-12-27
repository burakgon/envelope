// What the cache keeps on this device between visits, in IndexedDB: one database per person, and
// none at all on a computer that is not theirs.

import type { Change, Disk, Kept, Saving } from '../api/cache';

const PREFIX = 'envelope-cloud-';
/** Drafts being saved are noted outside it: a page that ends has no time left for a database. */
const SAVING = 'envelope-saving-';
/** There is room for 5 MB of them. */
const LONGEST = 1_000_000;

function done<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

function finished(tx: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onabort = () => reject(tx.error);
    tx.onerror = () => reject(tx.error);
  });
}

/**
 * Opens what is kept for a person. `version` names the shape of the answers: those of another
 * version of Envelope are dropped, changes that wait for the server stay.
 */
export async function openDisk(person: string, version: string): Promise<Disk> {
  const db = await openDatabase(person);
  // Another window deletes the database (signed out there): let go of it.
  db.onversionchange = () => db.close();

  const tx = db.transaction(['about', 'index', 'values'], 'readwrite');
  const about = tx.objectStore('about');
  if ((await done(about.get('version'))) !== version) {
    tx.objectStore('index').clear();
    tx.objectStore('values').clear();
    about.put(version, 'version');
  }
  await finished(tx);

  const channel = new BroadcastChannel(PREFIX + person);

  return {
    async load() {
      const tx = db.transaction(['index', 'changes']);
      const [index, changes] = await Promise.all([
        done(tx.objectStore('index').getAll() as IDBRequest<Kept[]>),
        done(tx.objectStore('changes').getAll() as IDBRequest<Change[]>),
      ]);
      return { index, changes };
    },
    read: (key) => done(db.transaction('values').objectStore('values').get(key)),
    async write(entries, gone) {
      const tx = db.transaction(['index', 'values'], 'readwrite');
      const index = tx.objectStore('index');
      const values = tx.objectStore('values');
      for (const key of gone) {
        index.delete(key);
        values.delete(key);
      }
      for (const { value, ...kept } of entries) {
        index.put(kept);
        values.put(value, kept.key);
      }
      await finished(tx);
    },
    async keep(change) {
      const tx = db.transaction('changes', 'readwrite');
      tx.objectStore('changes').put(change);
      await finished(tx);
      channel.postMessage('changes');
    },
    async forget(ids) {
      const tx = db.transaction('changes', 'readwrite');
      for (const id of ids) tx.objectStore('changes').delete(id);
      await finished(tx);
      channel.postMessage('changes');
    },
    async clear(changesToo) {
      const stores = ['index', 'values', ...(changesToo ? ['changes'] : [])];
      const tx = db.transaction(stores, 'readwrite');
      for (const store of stores) tx.objectStore(store).clear();
      if (changesToo) for (const name of noted(`${person}:`)) localStorage.removeItem(name);
      await finished(tx);
    },
    note(saving) {
      const name = `${SAVING}${person}:${saving.key}`;
      const text = JSON.stringify(saving);
      try {
        if (text.length < LONGEST) localStorage.setItem(name, text);
      } catch {
        /* no room left: then only the request itself can save it */
      }
      return () => localStorage.removeItem(name);
    },
    noted: () =>
      noted(`${person}:`).flatMap((name) => {
        const text = localStorage.getItem(name);
        return text ? [[JSON.parse(text) as Saving, () => localStorage.removeItem(name)] as [Saving, () => void]] : [];
      }),
    alone: (run) => navigator.locks.request(`${PREFIX}${person}-changes`, run),
    onChanges: (cb) => channel.addEventListener('message', cb),
  };
}

const noted = (of: string) => Object.keys(localStorage).filter((name) => name.startsWith(SAVING + of));

function openDatabase(person: string): Promise<IDBDatabase> {
  const request = indexedDB.open(PREFIX + person, 1);
  request.onupgradeneeded = () => {
    const db = request.result;
    db.createObjectStore('index', { keyPath: 'key' });
    db.createObjectStore('values');
    db.createObjectStore('changes', { keyPath: 'id' });
    db.createObjectStore('about');
  };
  return done(request);
}

/** Drops what is kept for a person, except the changes of theirs that still wait. */
export async function emptyDisk(person: string): Promise<void> {
  const db = await openDatabase(person);
  const tx = db.transaction(['index', 'values', 'changes'], 'readwrite');
  tx.objectStore('index').clear();
  tx.objectStore('values').clear();
  const changes = tx.objectStore('changes');
  changes.openCursor().onsuccess = ({ target }) => {
    const at = (target as IDBRequest<IDBCursorWithValue | null>).result;
    if (!at) return;
    if ((at.value as Change).end !== null) at.delete();
    at.continue();
  };
  await finished(tx);
  db.close();
}

/** Deletes what is kept for everybody but `person` (null: for everybody). */
export async function forgetPeople(person: string | null): Promise<void> {
  // Firefox before 126 cannot list them; the one known by name goes all the same.
  const all = (await indexedDB.databases?.().catch(() => [])) ?? [];
  const names = all.map((db) => db.name ?? '').filter((name) => name.startsWith(PREFIX) && name !== PREFIX + person);
  for (const name of noted('')) if (!person || !name.startsWith(`${SAVING}${person}:`)) localStorage.removeItem(name);
  await Promise.all(names.map(forgetDatabase));
}

export async function forgetPerson(person: string): Promise<void> {
  for (const name of noted(`${person}:`)) localStorage.removeItem(name);
  return forgetDatabase(PREFIX + person);
}

function forgetDatabase(name: string): Promise<void> {
  return new Promise((resolve) => {
    const request = indexedDB.deleteDatabase(name);
    request.onsuccess = () => resolve();
    request.onerror = () => resolve();
    // Another window still has it open; it goes when that one lets go.
    request.onblocked = () => resolve();
  });
}
