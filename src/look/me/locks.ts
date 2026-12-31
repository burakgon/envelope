// Keys and certificates: what only the two who write to each other can read. Whoever never needs one never has to come here.
import { api } from '../../lib/api';
import type { ApiError, CertificateInfo, CertificateSource, CryptoSettings, KeyInfo, KeySource, OwnKey } from '../../lib/api/types';
import type { MessageKey } from '../../lib/i18n';
import { dialogs } from '../../lib/stores/dialogs.svelte';
import { formatFingerprint, keyName, pgp } from '../../lib/stores/pgp.svelte';
import { errorMessage, toasts } from '../../lib/stores/toasts.svelte';
import { ui } from '../../lib/stores/ui.svelte';
import { dateFormat, longDate } from '../../lib/utils/format';
import * as app from '../app';
import { menu } from '../kit/card';
import { h } from '../kit/dom';
import { I } from '../kit/icons';
import { Seg } from '../kit/seg';
import { t } from '../world';
import { bool, code, comes, folds, hint, lead, link, many, opens, opt, part, press, row, title, waits, type Piece } from './kit';

const says = (words: string) => app.toast.say('locks', () => words, false, 2600);
const day = (ms: number) => dateFormat({ year: 'numeric', month: 'long', day: 'numeric' }).format(ms);
const FROM: Partial<Record<KeySource, MessageKey>> = { own: 'settings.encryption.sourceOwn', autocrypt: 'settings.encryption.sourceAutocrypt', gossip: 'settings.encryption.sourceGossip', wkd: 'settings.encryption.sourceWkd', manual: 'settings.encryption.sourceManual' };
const CERTS: Record<CertificateSource, MessageKey> = { own: 'settings.encryption.sourceOwn', message: 'settings.encryption.sourceSignedMail', manual: 'settings.encryption.certificateSourceManual' };
const mark = (words: string, bad = false) => h(`small.is-mark${bad ? '.bad' : ''}`, null, words);
const fileOf = (path: string) => path.split(/[\\/]/).pop() ?? path;
const secret = (name: string, message: string, does: string, holder = '') => dialogs.prompt({ title: name, message, type: 'password', confirmLabel: does, placeholder: holder });

export function locks() {
  let smime = ui.encryptionPart === 'smime';
  let chosen = ui.encryptionPart !== null;
  ui.encryptionPart = null;
  const holder = h('div', { 'data-parts': '' });
  const tab = new Seg(['OpenPGP', 'S/MIME'], (i) => ((smime = !!i), void load()), +smime);
  const load = (fresh = false) => comes(holder, async () => {
    const [own, all, certs, settings] = await Promise.all([api.crypto.ownKeys(), api.crypto.keys(''), api.crypto.smime.certificates(''), api.crypto.settings()]);
    // Whoever only has a certificate means that.
    if (!chosen && !own.some((o) => o.key) && certs.some((c) => c.secret)) (smime = true), tab.go(1);
    chosen = true;
    return smime ? certificates(own, certs) : keys(own, all, settings);
  }, fresh);
  /** Something is another one now, and everything here is read again. */
  const run = async (el: HTMLElement, f: () => Promise<unknown>, done?: string) => {
    const ok = await waits(el, async () => (await f(), true));
    if (!ok) return;
    if (done) says(done);
    pgp.forget();
    await load();
  };

  // ---------- OpenPGP ----------

  function imports(el: HTMLElement, email: string | null) {
    const text = h<HTMLTextAreaElement>('textarea.keys-text', { rows: 5, spellcheck: false, placeholder: email ? '-----BEGIN PGP PRIVATE KEY BLOCK-----' : '-----BEGIN PGP PUBLIC KEY BLOCK-----', 'aria-label': t(email ? 'settings.encryption.secretKeyField' : 'settings.encryption.publicKeysField'), 'data-esc': '' });
    const pass = h<HTMLInputElement>('input', { type: 'password', placeholder: t('settings.encryption.importPassphrase'), 'aria-label': t('settings.encryption.importPassphrase'), autocomplete: 'off', 'data-esc': '' });
    const told = (some: KeyInfo[]) => says(t('settings.encryption.imported', { count: some.length, name: keyName(some[0]) }));
    const form = h('div.keys-form', null, h('small', null, t(email ? 'settings.encryption.secretKeyField' : 'settings.encryption.publicKeysField')), text, email ? pass : null, h('div.two', null,
      press(t('common.cancel'), () => folds.change(() => form.remove())),
      press(t('settings.encryption.chooseFile'), (b) => void run(b, async () => {
        const [path] = await api.pickFiles();
        if (!path) throw { kind: 'cancelled' };
        told(await api.crypto.importFile(path, pass.value || null, email));
      })),
      press(t('settings.encryption.import'), (b) => text.value.trim() && void run(b, async () => told(await api.crypto.importText(text.value, pass.value || null, email))), '.push')));
    form.addEventListener('keydown', (e) => (e.stopPropagation(), e.key === 'Escape' && folds.change(() => form.remove())));
    folds.change(() => el.after(form));
    text.focus({ preventScroll: true });
  }
  async function saveSecret(el: HTMLElement, k: KeyInfo) {
    const pass = k.protected
      ? (await dialogs.confirm({ title: t('settings.encryption.exportSecretKey'), message: t('settings.encryption.exportWarning'), confirmLabel: t('settings.encryption.saveSecretKey') })) ? '' : null
      : await secret(t('settings.encryption.exportSecretKey'), t('settings.encryption.exportWarning'), t('settings.encryption.saveSecretKey'), t('settings.encryption.exportPassphrase'));
    if (pass === null) return;
    const target = await api.pickSavePath(`${k.emails[0] ?? k.fingerprint.slice(-16)}-secret.asc`);
    if (target) void run(el, () => api.crypto.exportFile(k.fingerprint, true, pass || null, target), t('settings.encryption.secretKeySaved'));
  }
  const remove = (el: HTMLElement, k: KeyInfo) => void dialogs.confirm({
    ...(k.secret ? { title: t('settings.encryption.deleteOwnKeyTitle'), message: t('settings.encryption.deleteOwnKeyConfirm') } : { title: t('settings.encryption.deleteKeyConfirm', { name: keyName(k) }) }),
    detail: formatFingerprint(k.fingerprint), confirmLabel: t('settings.encryption.deleteKey'), danger: true,
  }).then((yes) => void (yes && run(el, () => api.crypto.deleteKey(k.fingerprint), t('settings.encryption.keyDeleted'))));
  const publics = (k: KeyInfo) => [
    link(I.copy, t('settings.encryption.copyPublicKey'), (el) => void waits(el, async () => (await navigator.clipboard.writeText(await api.crypto.exportPublic(k.fingerprint)), says(t('settings.encryption.publicKeyCopied'))))),
    link(I.save, t('settings.encryption.savePublicKey'), (el) => void (async () => {
      const target = await api.pickSavePath(`${k.emails[0] ?? k.fingerprint.slice(-16)}.asc`);
      if (target) void run(el, () => api.crypto.exportFile(k.fingerprint, false, null, target), t('settings.encryption.publicKeySaved'));
    })()),
  ];
  const state = (k: KeyInfo) => (k.revoked ? t('settings.encryption.revoked') : k.expired ? t('settings.encryption.expired') : !k.canEncrypt ? t('settings.encryption.cannotEncrypt') : '');
  const born = (k: KeyInfo) => (k.expiresAt ? t('settings.encryption.createdExpires', { created: longDate(k.createdAt), expires: longDate(k.expiresAt) }) : t('settings.encryption.created', { created: longDate(k.createdAt) }));
  const mine = (o: OwnKey) => opens(I.at, o.email, o.key ? [o.key.algorithm, o.key.protected ? t(o.unlocked ? 'settings.encryption.unlockedUntilQuit' : 'settings.encryption.needsPassphrase') : ''].filter(Boolean).join(', ') : t('settings.encryption.noKey'), () => {
    const does = h('div.acc-ends');
    if (o.key) {
      const k = o.key;
      does.append(...publics(k),
        link(I.key, t('settings.encryption.exportSecretKey'), (el) => void saveSecret(el, k)),
        link(I.again, t('settings.encryption.replaceKey'), () => does.nextElementSibling || imports(does, o.email)),
        link(I.trash, t('settings.encryption.deleteKey'), (el) => remove(el, k)));
      return [code(formatFingerprint(k.fingerprint)), h('p.hint', null, born(k)), does];
    }
    does.append(
      link(I.plus, t('settings.encryption.createKey'), (el) => void secret(t('settings.encryption.createKey'), t('settings.encryption.newKeyNote'), t('settings.encryption.createKey'), t('settings.encryption.newKeyPassphrase')).then((pass) => {
        if (pass !== null) void run(el, () => api.crypto.generateKey(o.email, o.name, pass || null), t('crypto.keyCreated', { email: o.email }));
      })),
      link(I.fetch, t('settings.encryption.importExistingKey'), () => does.nextElementSibling || imports(does, o.email)));
    return [does];
  }, o.key && state(o.key) ? mark(state(o.key), true) : null);

  function keys(own: OwnKey[], all: KeyInfo[], settings: CryptoSettings): (Piece | Piece[])[] {
    const spare = all.filter((k) => k.secret && !own.some((o) => o.key?.fingerprint === k.fingerprint));
    const other = (k: KeyInfo) => opens(I.key, keyName(k), k.emails.join(', '), () => [
      code(formatFingerprint(k.fingerprint)),
      h('p.hint', null, [k.source === 'keyserver' ? 'keys.openpgp.org' : FROM[k.source] ? t(FROM[k.source]!) : k.source, born(k)].join('. ')),
      h('div.acc-ends', null,
        k.verified
          ? link(I.tick, t('settings.encryption.unmarkVerified'), (el) => void run(el, () => api.crypto.setVerified(k.fingerprint, false)))
          : link(I.tick, t('settings.encryption.verify'), (el) => void dialogs.confirm({ title: t('settings.encryption.verify'), message: t('settings.encryption.verifyNote', { name: keyName(k) }), detail: formatFingerprint(k.fingerprint), confirmLabel: t('settings.encryption.itMatches') }).then((yes) => void (yes && run(el, () => api.crypto.setVerified(k.fingerprint, true), t('crypto.keyVerified'))))),
        publics(k), link(I.trash, t('settings.encryption.deleteKey'), (el) => remove(el, k))),
    ], k.verified ? mark(t('settings.encryption.verified')) : null, state(k) ? mark(state(k), true) : null);
    const put = (k: keyof CryptoSettings) => (v: boolean) => {
      const next = { ...settings, [k]: v };
      api.crypto.setSettings(next).then(() => (settings = next), (e) => (toasts.error(errorMessage(e)), void load()));
    };
    const line = (k: keyof CryptoSettings, then = put(k)) => bool(t(`settings.encryption.${k}`), t(`settings.encryption.${k}Desc`), settings[k], then);
    const ask = h<HTMLInputElement>('input', { type: 'text', inputMode: 'email', placeholder: t('settings.encryption.findPlaceholder'), 'aria-label': t('settings.encryption.findPlaceholder'), spellcheck: false, autocomplete: 'off', 'data-esc': '' });
    const looks = press(t('settings.encryption.find'), (el) => {
      const email = ask.value.trim();
      if (email.includes('@')) void run(el, async () => {
        if (!(await api.crypto.lookup([email], true, true)).length) throw { message: t('crypto.noKeyFound', { email }) };
      }, t('settings.encryption.keyFound', { email }));
    });
    ask.addEventListener('keydown', (e) => (e.stopPropagation(), e.key === 'Enter' ? looks.click() : e.key === 'Escape' && ask.blur()));
    const adds = h('div.acc-ends', null, link(I.fetch, t('settings.encryption.importOthersKeys'), () => adds.nextElementSibling?.matches('.keys-form') || imports(adds, null)));
    return [
      part(t('settings.encryption.yourKeys'), own.map(mine)),
      spare.length ? part(t('settings.encryption.otherOwnKeys'), hint(t('settings.encryption.otherOwnKeysDesc')), spare.map((k) => opens(I.key, keyName(k), k.emails.join(', '), () => [
        code(formatFingerprint(k.fingerprint)),
        h('div.acc-ends', null,
          link(I.at, t('settings.encryption.useFor'), (el) => menu(el, own.map((o) => ({ label: o.email, icon: I.at, does: () => void run(el, () => api.crypto.setOwnKey(o.email, k.fingerprint), t('settings.encryption.nowSendingFrom', { email: o.email })) })), { w: 250 })),
          link(I.key, t('settings.encryption.exportSecretKey'), (el) => void saveSecret(el, k)),
          link(I.trash, t('settings.encryption.deleteKey'), (el) => remove(el, k))),
      ], mark(k.algorithm)))) : null,
      part(t('settings.encryption.preferences'),
        line('encryptWhenPossible'), line('signByDefault'), line('sendAutocrypt'), line('protectSubject'), line('wkdLookup'),
        line('keepDecrypted', (v) => {
          if (v) return put('keepDecrypted')(v);
          void dialogs.confirm({ title: t('settings.encryption.forgetDecryptedTitle'), message: t('settings.encryption.forgetDecryptedConfirm'), confirmLabel: t('settings.encryption.forgetNow') }).then((yes) => (yes ? put('keepDecrypted')(false) : load()));
        }),
        row(t('settings.encryption.passphrases'), t('settings.encryption.passphrasesDesc'), press(t('settings.encryption.forgetNow'), (el) => void run(el, () => api.crypto.lock(), t('settings.encryption.passphrasesForgotten'))))),
      part(t('settings.encryption.othersKeys'),
        many(t('settings.encryption.searchPlaceholder'), async (q) => (await api.crypto.keys(q)).filter((k) => !k.secret), other, (q) => t(q ? 'settings.encryption.noMatchingKeys' : 'settings.encryption.noKeysYet')),
        opt('.by-city', null, h('div', null, h('label.city', null, h('i', { html: I.at }), ask), h('small', null, t('settings.encryption.findHint'))), looks),
        adds),
    ];
  }

  // ---------- S/MIME ----------

  /** A file with a certificate, and with a password if it has one. It is asked for again as long as it is wrong. */
  const brings = (el: HTMLElement, email: string | null) => void run(el, async () => {
    const [path] = await api.pickFiles(t('settings.encryption.chooseCertificate'));
    if (!path) throw { kind: 'cancelled' };
    const asks = async (wrong: boolean) => {
      const s = await secret(t('settings.encryption.certificatePassword'), wrong ? t('settings.encryption.wrongPassword') : t('settings.encryption.certificatePasswordMessage', { file: fileOf(path) }), t('settings.encryption.import'));
      if (s === null) throw { kind: 'cancelled' };
      return s;
    };
    let password = /\.(p12|pfx)$/i.test(path) ? await asks(false) : null;
    for (;;) {
      try {
        const all = await api.crypto.smime.importFile(path, password, email);
        return says(t('settings.encryption.certificateImported', { count: all.length, name: all[0]?.name ?? '' }));
      } catch (e) {
        if ((e as ApiError).kind !== 'badPassword') throw e;
        password = await asks(password !== null);
      }
    }
  });
  function certificates(own: OwnKey[], certs: CertificateInfo[]): (Piece | Piece[])[] {
    /** The one an address signs with: valid ones first, then the newest. */
    const of = (email: string) => certs.filter((c) => c.secret && c.emails.includes(email)).sort((a, b) => +a.expired - +b.expired || +b.canSign - +a.canSign || b.notAfter - a.notAfter)[0] ?? null;
    const inside = (c: CertificateInfo, email: string | null) => [
      code(formatFingerprint(c.fingerprint)),
      h('p.hint', null, t('settings.encryption.certificateIssued', { issuer: c.issuer, date: day(c.notAfter) })),
      h('div.acc-ends', null,
        link(I.save, t('settings.encryption.saveCertificate'), (el) => void (async () => {
          const target = await api.pickSavePath(`${c.emails[0] ?? c.name}.pem`);
          if (target) void run(el, () => api.crypto.smime.exportFile(c.fingerprint, target), t('settings.encryption.certificateSaved'));
        })()),
        email ? link(I.again, t('settings.encryption.replaceKey'), (el) => brings(el, email)) : null,
        link(I.trash, t('settings.encryption.deleteCertificate'), (el) => void dialogs.confirm({
          ...(c.secret ? { title: t('settings.encryption.deleteOwnCertificateTitle'), message: t('settings.encryption.deleteOwnCertificateConfirm') } : { title: t('settings.encryption.deleteCertificateConfirm', { name: c.name }) }),
          detail: formatFingerprint(c.fingerprint), confirmLabel: t('settings.encryption.deleteCertificate'), danger: true,
        }).then((yes) => void (yes && run(el, () => api.crypto.smime.remove(c.fingerprint), t('settings.encryption.certificateDeleted')))))),
    ];
    const bad = (c: CertificateInfo) => (c.expired ? mark(t('settings.encryption.certificateExpired'), true) : null);
    const spare = certs.filter((c) => c.secret && !own.some((o) => of(o.email)?.fingerprint === c.fingerprint));
    const others = (q: string) => {
      const s = q.toLowerCase();
      return certs.filter((c) => !c.secret && (!s || [c.name, c.issuer, ...c.emails].some((x) => x.toLowerCase().includes(s)) || c.fingerprint.toLowerCase().includes(s.replace(/[\s:]/g, ''))));
    };
    return [
      hint(t('settings.encryption.smimeDesc')),
      part(t('settings.encryption.yourCertificates'), own.map((o) => {
        const c = of(o.email);
        return c
          ? opens(I.at, o.email, c.name, () => inside(c, o.email), bad(c))
          : row(o.email, t('settings.encryption.noCertificate'), press(t('settings.encryption.importCertificate'), (el) => brings(el, o.email)));
      }), spare.map((c) => opens(I.key, c.name, c.emails.join(', '), () => inside(c, null), bad(c)))),
      part(t('settings.encryption.othersCertificates'),
        many(t('settings.encryption.searchCertificates'), others, (c) => opens(I.key, c.name, [c.emails.join(', '), t(CERTS[c.source])].filter(Boolean).join('. '), () => inside(c, null), bad(c)), (q) => t(q ? 'settings.encryption.noMatchingCertificates' : 'settings.encryption.noCertificatesYet')),
        h('div.acc-ends', null, link(I.fetch, t('settings.encryption.importCertificate'), (el) => brings(el, null)))),
    ];
  }
  setTimeout(() => void load(true));
  return [title(t('settings.tab.encryption')), lead(t('settings.encryption.desc')), h('div.standards', null, tab.el), holder];
}
