// What protects a letter, in words: who has signed it, whether it came locked, and how one gets into it. It says so in one
// quiet line. Only what is wrong with it is louder, and everything else about it lies behind that line.
import { api } from '../../lib/api';
import type { KeyInfo, KeySource, MessageView, OpenedMessage, SignatureView, SmimeSignature } from '../../lib/api';
import type { MessageKey } from '../../lib/i18n';
import { dialogs } from '../../lib/stores/dialogs.svelte';
import { closedReason, formatFingerprint, isEncrypted, keyName, lockedError, pgp } from '../../lib/stores/pgp.svelte';
import { errorMessage, toasts } from '../../lib/stores/toasts.svelte';
import { ui } from '../../lib/stores/ui.svelte';
import { composing, dateFormat, longDate } from '../../lib/utils/format';
import { Card, room, widest } from '../kit/card';
import { h, type Own } from '../kit/dom';
import { I } from '../kit/icons';
import { waits } from '../kit/question';
import { at } from '../app';
import { t } from '../world';

type Tone = 'good' | 'warn' | 'bad' | 'plain';
interface Says { label: string; tone: Tone; sure?: boolean }
const day = (ms: number) => dateFormat({ year: 'numeric', month: 'long', day: 'numeric' }).format(ms);

/** S/MIME: verified only if every check has passed, else the first one that hasn't. */
function certified(s: SmimeSignature): Says {
  const name = s.certificate?.name ?? '';
  const says: Record<SmimeSignature['verdict'], [MessageKey, Tone]> = {
    verified: ['crypto.status.smimeVerified', 'good'],
    bad: ['crypto.status.badSignature', 'bad'],
    noCertificate: ['crypto.status.smimeNoCertificate', 'plain'],
    unsupported: ['crypto.status.smimeUnsupported', 'plain'],
    expired: ['crypto.status.smimeExpired', 'warn'],
    notYetValid: ['crypto.status.smimeNotYetValid', 'warn'],
    notForEmail: ['crypto.status.smimeNotForEmail', 'warn'],
    untrusted: ['crypto.status.smimeUntrusted', 'warn'],
    mismatch: ['crypto.status.smimeMismatch', 'warn'],
  };
  const [key, tone] = says[s.verdict];
  return { label: t(key, { name }), tone, sure: s.verdict === 'verified' };
}
function signed(s: SignatureView): Says {
  if (s.smime) return certified(s.smime);
  const name = s.signer ? keyName(s.signer) : '';
  if (s.status === 'bad') return { label: t('crypto.status.badSignature'), tone: 'bad' };
  if (s.status === 'unknownKey') return { label: t('crypto.status.signedUnknownKey'), tone: 'plain' };
  if (!s.senderMatches) return { label: t('crypto.status.signedByNotSender', { name }), tone: 'warn' };
  if (s.signer?.revoked) return { label: t('crypto.status.signedByKeyRevoked', { name }), tone: 'warn' };
  if (s.signer?.expired) return { label: t('crypto.status.signedByKeyExpired', { name }), tone: 'warn' };
  return { label: t(s.signer?.verified ? 'crypto.status.signedByVerified' : 'crypto.status.signedBy', { name }), tone: 'good', sure: !!s.signer?.verified };
}
/** What that means, in a sentence. */
function meant(s: SmimeSignature, sender: string): string {
  const c = s.certificate;
  switch (s.verdict) {
    case 'verified': return t('crypto.status.smimeVerifiedExplain', { name: c?.name ?? '' });
    case 'bad': return t(s.reason === 'signature' ? 'crypto.status.smimeSignatureMismatch' : 'crypto.status.smimeContentChanged');
    case 'noCertificate': return t('crypto.status.smimeNoCertificateExplain');
    case 'unsupported': return t('crypto.status.smimeUnsupportedExplain');
    case 'expired': return t('crypto.status.smimeExpiredExplain', { date: day(c?.notAfter ?? 0) });
    case 'notYetValid': return t('crypto.status.smimeNotYetValidExplain', { date: day(c?.notBefore ?? 0) });
    case 'notForEmail': return t('crypto.status.smimeNotForEmailExplain');
    case 'untrusted':
      if (s.reason === 'issuerExpired') return t('crypto.status.smimeIssuerExpired', { issuer: s.detail ?? c?.issuer ?? '' });
      return s.reason === 'invalid' ? t('crypto.status.smimeChainInvalid') : t('crypto.status.smimeUnknownIssuer', { issuer: c?.issuer ?? '' });
    case 'mismatch': return t('crypto.status.smimeMismatchExplain', { emails: c?.emails.join(', ') ?? '', email: sender });
  }
}
const SOURCES: Record<KeySource, MessageKey> = {
  own: 'crypto.status.sourceOwn',
  autocrypt: 'crypto.status.sourceAutocrypt',
  gossip: 'crypto.status.sourceGossip',
  wkd: 'crypto.status.sourceWkd',
  keyserver: 'crypto.status.sourceKeyserver',
  manual: 'crypto.status.sourceManual',
};
const SIGNS: Record<Tone, Own> = { good: I.check, warn: I.shieldline, bad: I.shieldline, plain: I.shieldline };

// ---------- The line ----------

/** What one reads above the letter. `shut`: nothing of it can be read yet, and this stands in its place. */
export function lock(into: HTMLElement, m: MessageView, o: OpenedMessage | null, shut: boolean) {
  if (shut) return into.append(closed(m, o));
  const encrypted = isEncrypted(m);
  const s = o?.signatures[0];
  const unreadable = !encrypted && o?.status === 'error' && !s;
  const line = (icon: Own, label: string, tone: Tone, name: string) => {
    const el: HTMLElement = h(`button.lock-says.is-${tone}`, { type: 'button', title: name, 'aria-haspopup': 'dialog', onclick: () => o && about(el, m, o) }, h('i', { html: icon }), h('span', null, label));
    return el;
  };
  if (encrypted && o?.status === 'ok') into.append(line(I.lock, t('crypto.status.encrypted'), 'good', t('crypto.status.encryptionDetails')));
  if (s) {
    const { label, tone } = signed(s);
    into.append(line(SIGNS[tone], label, tone, t('crypto.status.signatureDetails')));
  } else if (unreadable) into.append(line(I.shieldline, t('crypto.status.signatureUnreadable'), 'plain', t('crypto.status.signatureDetails')));
  if (o?.partiallySigned) into.append(h('small', null, t('crypto.status.partlySigned')));
  if (o?.partiallyEncrypted) into.append(h('small', null, t('crypto.status.partlyEncrypted')));
}

// ---------- Behind it ----------

const facts = (...all: [MessageKey, string | HTMLElement | null | undefined | false][]) => h('dl.particulars', null, all.map(([name, x]) => (x ? h('div', null, h('dt', null, t(name)), h('dd', null, x)) : null)));
const code = (s: string) => h('code.selectable', null, s);
const text = (s: string) => h('span.selectable', null, s);

function about(from: HTMLElement, m: MessageView, o: OpenedMessage) {
  const sender = m.from?.email ?? '';
  const part = (icon: Own, tone: Tone, title: string, ...rest: (HTMLElement | string | null)[]) => h(`section.lock-part.is-${tone}`, null, h('b.asks-what', null, h('i', { html: icon }), h('span', null, title)), ...rest.map((x) => (typeof x === 'string' ? h('p', null, x) : x)));
  const content = h('div.note.lock-note', { 'aria-label': t(o.encrypted ? 'crypto.status.encryptionDetails' : 'crypto.status.signatureDetails') },
    o.encrypted ? part(I.lock, 'good', t('crypto.status.encrypted'), t('crypto.status.encryptedExplain')) : null,
    !o.encrypted && o.status === 'error' && !o.signatures.length ? part(I.shieldline, 'plain', t('crypto.status.signatureUnreadable'), o.error) : null,
    o.signatures.map((s) => {
      if (s.smime) {
        const v = s.smime;
        const c = v.certificate;
        const { label, tone } = certified(v);
        return part(SIGNS[tone], tone, label, meant(v, sender), v.detail && (v.verdict === 'unsupported' || v.reason === 'invalid') ? code(v.detail) : null, c ? facts(
          ['crypto.status.rowCertificate', h('b', null, c.name)],
          ['crypto.status.rowAddress', c.emails.length > 0 && text(c.emails.join(', '))],
          ['crypto.status.rowIssuer', v.chain.length ? v.chain.join(' › ') : c.issuer],
          ['crypto.status.rowValid', t('crypto.status.validFromTo', { from: day(c.notBefore), until: day(c.notAfter) })],
          ['crypto.status.rowSigned', !!s.created && longDate(s.created)],
          ['crypto.status.rowSerial', code(c.serial)],
          ['crypto.status.rowFingerprint', code(formatFingerprint(c.fingerprint))],
          ['crypto.status.rowAlgorithm', `${v.algorithm} · ${c.algorithm}`]) : null);
      }
      const k = s.signer;
      const name = keyName(k);
      const { tone } = signed(s);
      const key = k ? facts(
        ['crypto.status.rowKey', h('b.selectable', null, k.userIds[0] ?? k.emails[0] ?? '')],
        ['crypto.status.rowFingerprint', code(formatFingerprint(k.fingerprint))],
        ['crypto.status.rowFound', SOURCES[k.source] ? t(SOURCES[k.source]) : k.source],
        ['crypto.status.rowVerified', k.verified ? t('crypto.status.fingerprintCompared') : h('button.text', { type: 'button', onclick: () => (card.shut(), void compares(m, k)) }, t('crypto.status.notVerifiedYet'))]) : null;
      if (s.status === 'good') return part(SIGNS[tone], tone, t('crypto.status.goodSignature'),
        `${s.created ? t('crypto.status.madeByOn', { name, date: longDate(s.created) }) : t('crypto.status.madeBy', { name })}${s.senderMatches ? '' : ` ${t('crypto.status.notSendersKey', { email: sender })}`}`, key);
      if (s.status === 'bad') return part(I.shieldline, 'bad', t('crypto.status.badSignature'), t('crypto.status.badSignatureExplain'), key);
      const finds: HTMLElement = h('button.soft', { type: 'button', onclick: () => void looks(m, finds as HTMLButtonElement, () => card.shut()) }, h('i', { html: I.search }), t('crypto.status.lookUpSenderKey'));
      return part(I.shieldline, 'plain', t('crypto.status.unknownKey'), s.issuer ? t('crypto.status.unknownKeyExplainIssuer', { fingerprint: formatFingerprint(s.issuer) }) : t('crypto.status.unknownKeyExplain'), sender ? finds : null, key);
    }),
    o.partiallySigned ? h('small', null, t('crypto.status.partlySignedExplain')) : null,
    o.partiallyEncrypted ? h('small', null, t('crypto.status.partlyEncryptedExplain')) : null);
  const w = at.phone ? Math.min(widest(), 372) : 352;
  const card = new Card(from, content, { w, way: ['down', 'up'], r: Math.min(16, room.top + 16), align: 'start' });
}
async function compares(m: MessageView, key: KeyInfo) {
  const name = keyName(key);
  if (!(await dialogs.confirm({ title: t('crypto.status.verifyTitle', { name }), message: t('crypto.status.verifyConfirm', { name }), detail: formatFingerprint(key.fingerprint), confirmLabel: t('settings.encryption.itMatches') }))) return;
  try {
    await api.crypto.setVerified(key.fingerprint, true);
    pgp.forget();
    await pgp.open(m.id, true);
    toasts.show(t('crypto.keyVerified'), { kind: 'success' });
  } catch (e) {
    toasts.error(errorMessage(e));
  }
}
/** Asks the sender's domain and keys.openpgp.org for their key, only when somebody wants that. */
async function looks(m: MessageView, button: HTMLButtonElement, done: () => void) {
  const email = m.from?.email ?? '';
  button.disabled = true;
  try {
    const found = await api.crypto.lookup([email], true, true);
    if (!found.length) return toasts.show(t('crypto.noKeyFound', { email }));
    done();
    pgp.forget();
    await pgp.open(m.id, true);
    toasts.show(t('crypto.status.foundKeys', { count: found.length, email }), { kind: 'success' });
  } catch (e) {
    toasts.error(errorMessage(e));
  } finally {
    button.disabled = false;
  }
}

// ---------- Still locked ----------

/** A line to write a passphrase in. It says itself whether that was the right one. */
function passphrase(key: KeyInfo, wrong: string | null, enter: (s: string) => Promise<string | null>) {
  const input = h<HTMLInputElement>('input', { type: 'password', autocomplete: 'off', placeholder: t('crypto.passphrase.placeholder'), 'aria-label': `${t('crypto.passphrase.title')}: ${key.userIds[0] ?? key.emails[0] ?? ''}` });
  const go = h<HTMLButtonElement>('button.soft.push', { type: 'button', onclick: () => void tries() }, t('crypto.passphrase.unlock'));
  const says = h('small', { role: 'status' }, wrong ?? t('crypto.passphrase.hint'));
  says.classList.toggle('wrong', !!wrong);
  const tries = async () => {
    if (!input.value || go.disabled) return;
    go.disabled = true;
    const no = await enter(input.value);
    go.disabled = false;
    if (no === null) return;
    says.textContent = no;
    says.classList.add('wrong');
    input.value = '';
    input.focus();
    line.animate([0, -7, 6, -4, 2, 0].map((x) => ({ transform: `translateX(${x}px)` })), { duration: 340, easing: 'ease-out' });
  };
  input.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter' || composing(e)) return;
    e.preventDefault();
    e.stopPropagation();
    void tries();
  });
  const line = h('div.passes', null, h('label.city', null, input), go);
  return { input, el: [line, says] };
}
function closed(m: MessageView, o: OpenedMessage | null): HTMLElement {
  const failed = pgp.failed[m.id] ?? null;
  const smime = !!o?.kind.startsWith('smime-');
  const again = h('button.soft', { type: 'button', onclick: () => void pgp.open(m.id, true) }, t('crypto.notice.tryAgain'));
  const box = (icon: Own, words: string, ...rest: (HTMLElement | null)[]) => h('div.lock-shut', null, h('i', { html: icon }), h('div', null, h('p', null, words), ...rest));
  if (failed) return box(I.lock, failed, again);
  if (!o) return h('div.lock-shut.comes', null, h('i', { html: I.lock }), h('div', null, h('p', null, t('crypto.notice.decrypting'))));
  if (o.status === 'locked' && o.lockedKey) {
    const key = o.lockedKey;
    const { el } = passphrase(key, lockedError(o), (s) => pgp.enter(key, s).then(() => null, errorMessage));
    return box(I.key, t('crypto.notice.lockedKey', { key: key.userIds[0] ?? key.fingerprint }), ...el);
  }
  if (o.status === 'noKey') return box(I.lock, closedReason(o), h('button.soft', { type: 'button', onclick: () => ((ui.encryptionPart = smime ? 'smime' : 'openpgp'), ui.open('settings', 'encryption')) }, t(smime ? 'crypto.notice.importCertificate' : 'crypto.notice.importKey')));
  return box(I.lock, closedReason(o), o.status === 'error' ? again : null);
}

let asked: { key: string; stop: () => void } | null = null;
/** Something one has just asked for needs a passphrase first, such as signing what one sends. */
export function unlocks() {
  const a = pgp.ask;
  const key = a?.key.fingerprint ?? '';
  // It says by itself that it was wrong.
  if (asked?.key === key) return;
  asked?.stop();
  asked = null;
  if (!a) return;
  const { input, el } = passphrase(a.key, a.error, async (s) => (await pgp.submit(s), pgp.ask?.error ?? null));
  const content = h('div.note.question', { 'aria-label': t('crypto.passphrase.title') }, h('b.asks-what', null, t('crypto.passphrase.title')), h('p', null, a.key.userIds[0] ?? a.key.emails[0] ?? ''), code(formatFingerprint(a.key.fingerprint)), ...el);
  asked = { key, stop: waits(content, () => pgp.cancel()) };
  input.focus({ preventScroll: true });
}
