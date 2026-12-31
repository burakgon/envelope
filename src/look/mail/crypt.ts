// Whether only those can read a letter whom it goes to, and whether they can see that it is from oneself. That takes a key of
// each of them, OpenPGP or S/MIME. What it is by default follows from the settings and from the letter one answers.
import { api } from '../../lib/api';
import type { ComposeCrypto, DraftInput } from '../../lib/api/types';
import { keyName, pgp } from '../../lib/stores/pgp.svelte';
import { errorMessage, toasts } from '../../lib/stores/toasts.svelte';
import { ui } from '../../lib/stores/ui.svelte';
import { Card } from '../kit/card';
import { h } from '../kit/dom';
import { Folds } from '../kit/folds';
import { I } from '../kit/icons';
import { Seg } from '../kit/seg';
import { toggle } from '../kit/sheet';
import { t } from '../world';

const emails = (d: DraftInput) => [...d.to, ...d.cc, ...d.bcc].map((a) => a.email.trim().toLowerCase()).filter((e) => e.includes('@'));
export class Crypt {
  private s: ComposeCrypto | null = null;
  /** Until one has said something oneself, it goes by the settings. */
  private auto = { encrypt: true, sign: true };
  private looked = new Set<string>();
  private wait: ReturnType<typeof setTimeout> | undefined;
  private key = '';
  /** What is shown of it right now. */
  private shows = () => {};
  /** `change`: the letter is another one now. `told`: one knows more about it. */
  constructor(private of: () => DraftInput | null, private change: () => void, private told: () => void) {}
  /** Another letter. */
  begin() {
    const d = this.of();
    clearTimeout(this.wait);
    this.s = null;
    this.key = '';
    this.auto = { encrypt: d?.encrypt == null, sign: d?.sign == null };
    if (d) this.whom();
  }
  private smime(d = this.of()!) {
    return d.smime ?? this.s?.standard === 'smime';
  }
  private can() {
    const s = this.s;
    if (!s) return { encrypt: false, sign: false };
    return this.smime() ? { encrypt: s.smime.canEncrypt, sign: s.smime.canSign } : { encrypt: s.canEncrypt, sign: s.canSign };
  }
  /** What there is to say about the letter in a word or two, if anything. */
  get says(): { text: string; wrong?: boolean } | null {
    const d = this.of();
    if (d?.encrypt) return this.s && !this.can().encrypt ? { text: t(this.smime() ? 'crypto.composer.notEveryRecipientHasCertificate' : 'crypto.composer.notEveryRecipientHasKey'), wrong: true } : { text: t('crypto.composer.lockEncrypted') };
    return d?.sign ? { text: t('look.write.signed') } : null;
  }
  /** Somebody else gets it, or it comes from another address. */
  whom() {
    const d = this.of();
    if (!d) return;
    const key = `${d.accountId}|${d.identityId ?? ''}|${d.from?.email ?? ''}|${emails(d).join(',')}`;
    if (key === this.key) return;
    this.key = key;
    clearTimeout(this.wait);
    this.wait = setTimeout(async () => {
      const s = await this.asks();
      // Keys may be published where the addresses are at home.
      if (!s?.settings.wkdLookup) return;
      const fresh = s.missing.filter((e) => !this.looked.has(e));
      if (!fresh.length) return;
      fresh.forEach((e) => this.looked.add(e));
      if ((await api.crypto.lookup(fresh, false, false).catch(() => [])).length) await this.asks();
    }, 300);
  }
  private async asks(): Promise<ComposeCrypto | null> {
    const d = this.of();
    if (!d) return null;
    try {
      const s = await api.crypto.composeStatus(d.accountId, d.identityId ?? null, d.from ? { name: d.from.name, email: d.from.email } : null, emails(d), d.replyToMessageId ?? null);
      if (this.of() !== d) return null;
      this.s = s;
      this.decide();
      this.told();
      this.shows();
      return s;
    } catch {
      return null;
    }
  }
  /** What goes by itself is `true` or not said at all, so that a draft one opens again goes on deciding. */
  private decide() {
    const d = this.of()!;
    const s = this.s!;
    const can = this.can();
    let other = false;
    const put = (k: 'encrypt' | 'sign', on: boolean) => {
      const v = on ? true : null;
      if ((d[k] ?? null) !== v) (d[k] = v), (other = true);
    };
    if (this.auto.encrypt) put('encrypt', can.encrypt && s.settings.encryptWhenPossible);
    if (this.auto.sign) put('sign', can.sign && (s.settings.signByDefault || !!d.encrypt));
    if (other) this.change();
  }
  private set(k: 'encrypt' | 'sign', on: boolean) {
    const d = this.of()!;
    this.auto[k] = false;
    d[k] = on;
    if (k === 'encrypt' && this.auto.sign && this.s) d.sign = this.can().sign && (this.s.settings.signByDefault || on) ? true : null;
    this.change();
    this.told();
    this.shows();
  }
  /** Neither of it. */
  off() {
    this.set('encrypt', false);
    this.set('sign', false);
  }
  /** Before it goes out: whoever wants it locked doesn't want it to go out open. */
  prepare = async (): Promise<boolean> => {
    const d = this.of();
    if (!d) return false;
    const s = this.s ?? (await this.asks());
    if (!s) return !d.encrypt && !d.sign;
    const says = (...x: Parameters<typeof t>) => (toasts.error(t(...x)), false);
    if (this.smime()) {
      if (d.encrypt && !s.smime.canEncrypt) return s.smime.own?.canEncrypt ? says('crypto.composer.cantEncryptMissingCertificates', { addresses: s.smime.missing.join(', ') }) : says('crypto.composer.importCertificateToEncrypt', { email: s.from });
      if (d.sign && !s.smime.canSign) return says('crypto.composer.importCertificateToSign', { email: s.from });
      return true;
    }
    if (d.encrypt && !s.canEncrypt) return s.ownKey ? says('crypto.composer.cantEncryptMissingKeys', { addresses: s.missing.join(', ') }) : says('crypto.composer.createKeyToEncrypt', { email: s.from });
    if (d.sign && !s.ownKey) return says('crypto.composer.createKeyToSign', { email: s.from });
    if (d.sign && s.ownLocked && s.ownKey) {
      if (!(await pgp.unlock(s.ownKey))) return false;
      await this.asks();
    }
    return true;
  };
  private busy = false;
  private async does(f: () => Promise<unknown>) {
    if (this.busy) return;
    this.busy = true;
    this.shows();
    await f().catch((e) => toasts.error(errorMessage(e)));
    this.busy = false;
    this.shows();
  }
  private create = () => this.does(async () => {
    const { from } = this.s!;
    const me = (await api.identities()).find((i) => i.email.toLowerCase() === from);
    await api.crypto.generateKey(from, me?.name ?? '', null);
    await this.asks();
    toasts.show(t('crypto.keyCreated', { email: from }), { kind: 'success' });
  });
  private find = (server: boolean) => this.does(async () => {
    const found = await api.crypto.lookup(this.s!.missing, server, true);
    const s = await this.asks();
    if (!found.length) toasts.show(t(server ? 'crypto.composer.noKeysOnKeyserver' : 'crypto.composer.noKeysFromDomains'));
    else if (s?.missing.length === 0) toasts.show(t('crypto.composer.foundKeysForEveryone'), { kind: 'success' });
  });
  /** Everything there is to it, and who has what it takes. */
  card(from: HTMLElement) {
    const box = h('div.note.crypt', { 'data-parts': '' });
    const c = new Card(from, box, { w: 330, way: ['up', 'down'] });
    const folds = new Folds(box, () => c.fit());
    const fill = () => {
      const d = this.of();
      if (!d) return c.shut();
      const s = this.s;
      const smime = this.smime();
      const can = this.can();
      const why = !s ? t('crypto.composer.checkingKeys') : smime && !s.smime.own ? t('crypto.composer.needOwnCertificate', { email: s.from }) : !smime && !s.ownKey ? t('crypto.composer.needOwnKey', { email: s.from }) : !emails(d).length ? t('crypto.composer.addRecipientsFirst') : can.encrypt ? t('crypto.composer.onlyRecipientsCanRead') : t(smime ? 'crypto.composer.notEveryRecipientHasCertificate' : 'crypto.composer.notEveryRecipientHasKey');
      const line = (k: 'encrypt' | 'sign', name: string, says: string) => h('div.opt.by-switch', { 'data-id': k }, h('div', null, h('b', null, name), h('small', null, says)), toggle(!!d[k], (on) => this.set(k, on), name));
      const who = (mail: string, ok: boolean, says: string, title: string) => h(`div.fact${ok ? '' : '.wrong'}`, { title, 'data-id': mail }, h('i', { html: ok ? I.tick : I.info }), h('span', null, mail), h('small', null, says));
      const soft = (name: string, does: () => void, title = '') => h('button.soft', { type: 'button', disabled: this.busy, title, onclick: does }, name);
      const two = s && (s.smime.own || d.smime || s.standard === 'smime');
      const seg = two ? new Seg(['OpenPGP', 'S/MIME'], (i) => ((d.smime = i === 1), this.decide(), this.change(), this.told(), this.shows()), smime ? 1 : 0) : null;
      box.replaceChildren(...[
        seg?.el,
        line('encrypt', t('crypto.composer.encrypt'), why),
        line('sign', t('crypto.composer.sign'), smime ? t(s?.smime.canSign ? 'crypto.composer.signHint' : 'crypto.composer.signNeedsCertificate') : t(s?.ownKey ? 'crypto.composer.signHint' : 'crypto.composer.signNeedsKey')),
        s && (smime ? s.smime.recipients.length > 0 : s.recipients.length > 0) ? h('div.facts', { 'data-id': 'who' }, ...(smime
          ? s.smime.recipients.map((r) => who(r.email, !!r.certificate, t(r.certificate ? 'crypto.composer.recipientHasCertificate' : 'crypto.composer.recipientNoCertificate'), r.certificate ? `${r.certificate.name} · ${r.certificate.issuer}` : ''))
          : s.recipients.map((r) => who(r.email, !!r.key, t(r.key ? (r.key.verified ? 'crypto.composer.recipientVerifiedKey' : 'crypto.composer.recipientHasKey') : 'crypto.composer.recipientNoKey'), r.key ? keyName(r.key) : '')))) : null,
        s && smime && s.smime.missing.length ? h('p', { 'data-id': 'from' }, t('crypto.composer.certificatesFromMail')) : null,
        s && smime && d.encrypt && d.bcc.length ? h('p', { 'data-id': 'bcc' }, t('crypto.composer.smimeBccVisible')) : null,
        s && smime && !s.smime.own ? soft(t('crypto.composer.importCertificate'), () => (c.shut(), ui.open('settings', 'encryption'))) : null,
        s && !smime && !s.ownKey ? soft(t('crypto.composer.createKeyFor', { email: s.from }), () => void this.create()) : null,
        s && !smime && s.missing.length ? h('div.two', { 'data-id': 'find' }, soft(t('crypto.composer.lookUpKeys'), () => void this.find(false)), soft(t('crypto.composer.searchKeyserver'), () => void this.find(true), t('crypto.composer.searchKeyserverHint'))) : null,
      ].filter((x): x is HTMLElement => !!x));
    };
    fill();
    c.fit();
    const now = (this.shows = () => folds.change(fill));
    c.onshut = () => this.shows === now && (this.shows = () => {});
    void this.asks();
  }
}
