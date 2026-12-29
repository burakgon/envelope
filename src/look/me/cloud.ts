// The account that holds all the others: how one gets into it, and where one is in it right now.
import { api } from '../../lib/api';
import type { CloudDevice, CloudIdentity, CloudSession, OAuthProvider, Passkey, SignInMethods } from '../../lib/api/types';
import { deviceName } from '../../lib/cloud/devices';
import { dialogs } from '../../lib/stores/dialogs.svelte';
import { dateFormat, relative } from '../../lib/utils/format';
import * as app from '../app';
import { menu } from '../kit/card';
import { h } from '../kit/dom';
import { I } from '../kit/icons';
import { t } from '../world';
import { code, comes, folds, given, lead, link, part, press, row, small, title, waits, words, type Piece } from './kit';

/** What the server asks for, in every language: typed, not clicked. */
const WORD = 'delete';
const PROVIDERS: Record<OAuthProvider, string> = { google: 'Google', microsoft: 'Microsoft' };
const date = (ms: number) => dateFormat({ dateStyle: 'medium' }).format(ms);
const plain = (icon: (typeof I)['key'], says: string, more: string, ...does: Piece[]) => {
  const el = row(says, more, ...does);
  el.prepend(h('i.leads', { html: icon }));
  return el;
};

export function cloud() {
  const c = api.cloud!;
  const holder = h('div', { 'data-parts': '' });
  const load = (fresh = false) => comes(holder, async () => {
    const [session, methods, passkeys, signIns, devices] = await Promise.all([c.session(), c.methods(), c.passkeys(), c.signIns(), c.devices()]);
    return inside(session, methods, passkeys, signIns, devices);
  }, fresh);
  setTimeout(() => void load(true));

  function inside(session: CloudSession | null, methods: SignInMethods, passkeys: Passkey[], signIns: CloudIdentity[], devices: CloudDevice[]) {
    const user = session?.user;
    // ----- How one gets in -----
    const passkey = (k: Passkey) => {
      const more: HTMLElement = small(I.more, t('common.more'), () => menu(more, [
        { label: t('cloud.account.rename'), icon: I.pen, does: () => void dialogs.prompt({ title: t('cloud.account.renamePasskey'), value: deviceName(k.name), confirmLabel: t('common.save') }).then((s) => {
          if (s?.trim() && s.trim() !== deviceName(k.name)) void waits(more, () => c.renamePasskey(k.id, s.trim())).then(() => load());
        }) },
        ...(c.inBrowser ? [] : [{ label: t('common.remove'), icon: I.trash, does: () => void dialogs.confirm({ title: t('cloud.account.removePasskeyTitle', { name: deviceName(k.name) }), message: t('cloud.account.removePasskeyText'), confirmLabel: t('common.remove'), danger: true }).then((yes) => {
          if (yes) void waits(more, () => c.removePasskey(k.id)).then(() => load());
        }) }]),
      ], { w: 200, align: 'end' }));
      return plain(I.key, deviceName(k.name), k.lastUsedAt ? t('cloud.account.passkeyUsed', { date: date(k.createdAt), used: relative(k.lastUsedAt) }) : t('cloud.account.passkeyMade', { date: date(k.createdAt) }), more);
    };
    const signIn = (s: CloudIdentity) => plain(I.at, PROVIDERS[s.provider], s.email ?? '', c.inBrowser ? null : press(t('common.remove'), (el) => void dialogs.confirm({ title: t('cloud.account.removeSignInTitle', { provider: PROVIDERS[s.provider] }), message: t('cloud.account.removeSignInText'), confirmLabel: t('common.remove'), danger: true }).then((yes) => {
      if (yes) void waits(el, () => c.removeSignIn(s.id)).then(() => load());
    })));
    const more = c.inBrowser
      ? [row(t('desktop.account.more'), t('desktop.account.moreText'), press(t('desktop.account.open'), (el) => void waits(el, () => c.inBrowser!('account'))))]
      : [h('div.adds', null,
          c.canAddPasskey() && methods.passkey ? link(I.plus, t('cloud.account.addPasskey'), (el) => void waits(el, () => c.addPasskey('')).then((k) => k && (app.toast.say('passkey', () => t('cloud.account.passkeyAdded'), false, 2600), load()))) : null,
          (['google', 'microsoft'] as const).filter((p) => methods[p] && !signIns.some((s) => s.provider === p)).map((p) => {
            // Its page is somewhere else, and one may come back without having said yes.
            let stop: AbortController | null = null;
            const el = link(I.plus, t('cloud.account.addSignIn', { provider: PROVIDERS[p] }), () => {
              if (stop) return stop.abort();
              stop = new AbortController();
              el.lastElementChild!.textContent = `${t('cloud.connect.waiting', { provider: PROVIDERS[p] })} ${t('common.cancel')}`;
              void waits(el, () => c.addSignIn(p, stop!.signal)).then(() => ((stop = null), load()));
            });
            return el;
          }))];
    // ----- The way back in -----
    const shown = h('div');
    const recovery = c.inBrowser ? null : part(t('cloud.recovery.code'),
      row(t('cloud.recovery.settings'), [session?.recoverable === false ? t('cloud.recovery.none') : t('cloud.recovery.settingsText'), session?.recoveryCodeAt ? t('cloud.recovery.madeAt', { date: date(session.recoveryCodeAt) }) : ''].filter(Boolean).join(' '), press(t('cloud.recovery.make'), (el) => void (async () => {
        if (session?.recoverable && !(await dialogs.confirm({ title: t('cloud.recovery.newTitle'), message: t('cloud.recovery.newText'), confirmLabel: t('cloud.recovery.make') }))) return;
        const s = await waits(el, () => c.newRecoveryCode());
        if (s) folds.change(() => shown.replaceChildren(h('div.once', null, code(s, true), h('p.hint', null, t('cloud.recovery.once')))));
      })())),
      shown);
    // ----- Where one is -----
    const out = async (el: HTMLElement, which: CloudDevice[]) => {
      const yes = await dialogs.confirm({
        title: which.length === 1 ? t('cloud.devices.signOutTitle', { name: deviceName(which[0].name) }) : t('cloud.devices.signOutOthers'),
        message: t('cloud.devices.signOutText'), confirmLabel: t('cloud.account.signOut'), danger: true,
      });
      if (!yes) return;
      await waits(el, async () => { for (const d of which) await c.signOutDevice(d.id); });
      void load();
    };
    const others = devices.filter((d) => !d.current);
    const device = (d: CloudDevice) => plain(d.kind === 'app' ? I.letter : I.globe, deviceName(d.name), d.current ? t('cloud.devices.current') : t('cloud.devices.lastSeen', { when: relative(d.lastSeenAt) }),
      d.current ? press(t('cloud.account.signOut'), (el) => void waits(el, () => c.signOut())) : press(t('cloud.account.signOut'), (el) => void out(el, [d])));
    // ----- The end of it -----
    let sure = false;
    const typed = h<HTMLInputElement>('input', { type: 'text', autocomplete: 'off', autocapitalize: 'off', spellcheck: false, 'aria-label': t('cloud.account.deleteType', { word: WORD }), 'data-esc': '' });
    const now = press(t('cloud.account.deleteNow'), (el) => typed.value.trim().toLowerCase() === WORD && void waits(el, () => c.removeAccount(WORD)));
    const says = () => (now.disabled = typed.value.trim().toLowerCase() !== WORD);
    typed.addEventListener('input', says);
    typed.addEventListener('keydown', (e) => {
      e.stopPropagation();
      if (e.key === 'Enter') now.click();
      if (e.key === 'Escape') folds.change(() => ((sure = false), (typed.value = ''), end.tell()));
    });
    says();
    const end = given(() => sure, row('', t('cloud.account.deleteType', { word: WORD }), typed, now));
    return [
      row(t('cloud.account.name'), user?.email ?? '', words(t('cloud.account.name'), user?.name ?? '', '', (s) => void c.rename(s).then(() => app.toast.say('name', () => t('common.saved'), false, 1800)), { fill: 'name' })),
      part(t('cloud.account.signIn'), passkeys.map(passkey), signIns.map(signIn), more),
      recovery,
      part(t('cloud.devices.title'), devices.filter((d) => d.current).map(device), others.map(device), others.length > 1 ? h('div.adds', null, link(I.close, t('cloud.devices.signOutOthers'), (el) => void out(el, others))) : null),
      c.inBrowser ? null : part(t('cloud.account.delete'), row(t('cloud.account.delete'), t('cloud.account.deleteText'), press(t('cloud.account.deleteOpen'), () => folds.change(() => ((sure = !sure), end.tell(), sure && typed.focus({ preventScroll: true }))))), end),
    ];
  }
  // Changed in the browser, it shows here once one is back.
  const back = () => (holder.isConnected ? void load() : removeEventListener('focus', back));
  if (c.inBrowser) addEventListener('focus', back);
  return [title(t('cloud.account.title')), lead(t('cloud.account.desc')), holder];
}
