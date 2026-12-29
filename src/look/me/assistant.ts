// The one that helps, if one wants one: with a provider and a key of one's own. And the programs one has let in, with what
// each of them may do and what it has done.
import { api } from '../../lib/api';
import type { Agent, AgentScope, AiConfig, AiModel, AiPreset, AiSettings } from '../../lib/api/types';
import { ALL_SCOPES, AREAS, READ_SCOPES, SCOPE_TEXT, withScope } from '../../lib/cloud/scopes';
import { intlLocale } from '../../lib/i18n';
import { ai } from '../../lib/stores/ai.svelte';
import { dialogs } from '../../lib/stores/dialogs.svelte';
import { mail } from '../../lib/stores/mail.svelte';
import { errorMessage, toasts } from '../../lib/stores/toasts.svelte';
import { ui } from '../../lib/stores/ui.svelte';
import { dateFormat, relative } from '../../lib/utils/format';
import { h } from '../kit/dom';
import { I } from '../kit/icons';
import { sign } from '../kit/lens';
import { field, fill } from '../mail/text';
import { accounts, t } from '../world';
import { bool, code, comes, folds, given, hint, lead, link, one, opens, part, picks, press, row, title, waits, words, type Piece } from './kit';

const LANGUAGES = ['English', 'Türkçe', 'Deutsch', 'Español', 'Français', 'Italiano', 'Português', 'Nederlands', 'Polski', '日本語', '中文', '한국어', 'Русский'];

// ---------- The provider ----------

function provider(presets: AiPreset[], first: AiConfig): (Piece | Piece[])[] {
  let { hasKey, local: _, ...s } = first;
  const usd = new Intl.NumberFormat(intlLocale(), { style: 'currency', currency: 'USD', currencyDisplay: 'narrowSymbol', minimumFractionDigits: 2, maximumFractionDigits: 2 });
  const preset = () => presets.find((p) => p.id === s.provider);
  /** Whether there is all it needs. */
  const ready = () => !!s.model.trim() && (hasKey || preset()?.requiresKey === false);
  let last: Promise<unknown> = Promise.resolve();
  /** Every change is kept at once. A key goes along only when there is a new one. */
  const put = (to: Partial<AiSettings>, key: string | null = null) => {
    s = { ...s, ...to };
    const now = s;
    return (last = last.then(async () => {
      try {
        await api.ai.setConfig(now, key);
        await ai.load();
        ui.set('aiEnabled', now.enabled);
      } catch (e) {
        toasts.error(errorMessage(e));
      }
    }));
  };
  const status = h('p.hint', { role: 'status' });
  const test = link(I.again, t('settings.ai.test'), (el) => void waits(el, async () => {
    try {
      await last;
      const says = await api.ai.test(s, null);
      folds.change(() => status.replaceChildren(says));
    } catch (e) {
      folds.change(() => status.replaceChildren(errorMessage(e)));
    }
  }));

  // What it can be: typed, or taken from the list the provider has.
  let models: AiModel[] | null = null;
  const list = h('div.models', { role: 'listbox', 'data-parts': '' });
  const model = h<HTMLInputElement>('input', { value: s.model, placeholder: t('settings.ai.modelPlaceholder'), 'aria-label': t('settings.ai.model'), spellcheck: false, autocomplete: 'off', autocapitalize: 'off', 'data-esc': '' });
  const price = (m: AiModel) => (m.inputPrice != null && m.inputPrice >= 0 ? t('settings.ai.price', { input: usd.format(m.inputPrice), output: usd.format(m.outputPrice ?? 0) }) : '');
  const offers = () => {
    const q = model.value.trim().toLowerCase();
    const some = document.activeElement !== model || !models ? [] : models.filter((m) => m.id.toLowerCase() === s.model.toLowerCase() || !q || q === s.model.toLowerCase() || `${m.id} ${m.name}`.toLowerCase().includes(q)).slice(0, 40);
    folds.change(() => list.replaceChildren(...some.map((m) => h(`button.model${m.id === s.model ? '.on' : ''}`, { type: 'button', role: 'option', onpointerdown: (e: Event) => {
      e.preventDefault();
      model.value = m.id;
      model.blur();
    } }, h('span', null, m.name), h('small', null, price(m))))));
  };
  model.addEventListener('focus', () => {
    offers();
    if (!models && (hasKey || preset()?.requiresKey === false)) void api.ai.models(s, null).then((all) => ((models = all), offers()), () => {});
  });
  model.addEventListener('input', offers);
  model.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') model.value = s.model;
    else if (e.key !== 'Enter') return void (e.ctrlKey || e.metaKey || e.stopPropagation());
    e.preventDefault(), e.stopPropagation(), model.blur();
  });
  model.addEventListener('blur', () => {
    offers();
    if (model.value.trim() !== s.model) void put({ model: model.value.trim() }), tell();
  });

  const style = field('of-style', t('settings.ai.stylePlaceholder'), () => {});
  style.dataset.esc = style.dataset.kept = '';
  fill(style, s.customInstructions);
  style.addEventListener('keydown', (e) => (e.stopPropagation(), e.key === 'Escape' && (e.preventDefault(), style.blur())));
  style.addEventListener('blur', () => style.innerText.trim() !== s.customInstructions && void put({ customInstructions: style.innerText.trim() }));

  /** What this provider wants to know. */
  const needs = h('div', { 'data-parts': '' });
  const key = () => {
    const p = preset();
    const input = words(t('settings.ai.apiKey'), '', hasKey ? '••••••••••••••••' : t('settings.ai.apiKeyPlaceholder'), (v) => {
      input.value = '';
      input.placeholder = '••••••••••••••••';
      models = null;
      void put({}, v).then(() => ((hasKey = true), tell()));
    }, { type: 'password', empty: true, fill: 'off' });
    return row(t('settings.ai.apiKey'), hasKey ? t('settings.ai.keySaved') : '', h('div.of-key', null, input, p?.keyUrl ? press(t('settings.ai.getKey'), () => void api.openUrl(p.keyUrl!)) : null));
  };
  const fillNeeds = () => {
    const p = preset();
    needs.replaceChildren(...[
      p?.local || s.provider === 'custom' || !p ? row(t('settings.ai.baseUrl'), p?.local ? t('settings.ai.local') : '', words(t('settings.ai.baseUrl'), s.baseUrl, p?.baseUrl || 'https://example.com/v1', (v) => void put({ baseUrl: v }), { mode: 'url', empty: true })) : null,
      p?.requiresKey !== false ? key() : null,
    ].filter((x): x is HTMLElement => !!x));
  };
  fillNeeds();
  const rest = given(ready, h('div.acc-ends', null, test), status);
  const tell = () => folds.change(() => (fillNeeds(), rest.tell()));
  const all = given(() => s.enabled,
    row(t('settings.ai.provider'), '', picks(t('settings.ai.provider'), presets.map((p) => [p.id, p.name] as const), s.provider, (id) => {
      const p = presets.find((x) => x.id === id);
      models = null;
      status.replaceChildren();
      model.value = p?.defaultModel ?? '';
      void put({ provider: id, baseUrl: p?.baseUrl ?? '', model: model.value }).then(async () => {
        // Each has a key of its own, and one may have given it before.
        hasKey = (await api.ai.config().catch(() => null))?.hasKey ?? false;
        tell();
      });
    })),
    needs,
    row(t('settings.ai.model'), '', model), list,
    one<string | null>(t('settings.ai.language'), '', [[null, t('settings.ai.languageSame')], ...LANGUAGES.map((l) => [l, l] as const)], s.language, (language) => void put({ language })),
    h('div.opt.of-words', null, h('div', null, h('b', null, t('look.set.style')), h('small', null, t('look.set.styleText'))), style),
    rest, hint(t('settings.ai.privacy')));
  return [
    bool(t('settings.ai.enable'), t('look.set.helperText'), s.enabled, (enabled) => folds.change(() => (void put({ enabled }), all.tell()))),
    all,
  ];
}

// ---------- The programs one has let in ----------

function programs(): (Piece | Piece[])[] {
  const c = api.cloud!;
  const address = c.agentsUrl();
  const holder = h('div', { 'data-parts': '' });
  const once = h('div', { 'data-parts': '' });
  const load = (fresh = false) => comes(holder, async () => {
    const all = await c.agents();
    return all.length ? all.map(program) : [hint(t('cloud.agents.none'))];
  }, fresh);
  setTimeout(() => void load(true));
  const boxes = (a: Agent) => (a.accounts === null ? t('cloud.scope.allAccounts') : a.accounts.map((id) => accounts.find((x) => x.real.id === id)?.name).filter(Boolean).join(', ') || t('cloud.agents.noAccounts'));
  const program = (a: Agent) => opens(I.spark, a.name, [a.lastUsedAt ? t('cloud.agents.used', { when: relative(a.lastUsedAt) }) : t('cloud.agents.unused'), a.expiresAt ? t('cloud.agents.expires', { date: dateFormat({ dateStyle: 'medium' }).format(a.expiresAt) }) : ''].filter(Boolean).join(', '), () => {
    const log = h('div.of-log', { 'data-parts': '' });
    setTimeout(() => void comes(log, async () => {
      const all = await c.agentLog(a.id, 100);
      return all.length ? all.map((e) => h(`p${e.ok ? '' : '.bad'}`, null, h('small', null, dateFormat({ dateStyle: 'short', timeStyle: 'short' }).format(e.at)), h('span', null, e.summary || e.tool))) : [hint(t('cloud.agents.logEmpty'))];
    }));
    return [
      h('ul.may', null, ALL_SCOPES.filter((s) => a.scopes.includes(s)).map((s) => h(`li${s === 'mail.send' ? '.sends' : ''}`, null, t(SCOPE_TEXT[s].name)))),
      h('p.hint', null, boxes(a)),
      h('small.of-part', null, t('cloud.agents.log')), log,
      h('div.acc-ends', null, link(I.trash, t('common.remove'), (el) => void dialogs.confirm({ title: t('cloud.agents.removeTitle', { name: a.name }), message: t('cloud.agents.removeText'), confirmLabel: t('common.remove'), danger: true }).then((yes) => {
        if (yes) void waits(el, () => c.removeAgent(a.id)).then(() => load());
      }))),
    ];
  });
  // How each of them gets in.
  const guides: [string, string, string?][] = [
    ['Claude', t('cloud.agents.claude')],
    ['ChatGPT', t('cloud.agents.chatgpt')],
    ['Claude Code', t('cloud.agents.claudeCode'), `claude mcp add --transport http envelope ${address}`],
    ['Cursor', t('cloud.agents.cursor'), JSON.stringify({ mcpServers: { envelope: { url: address } } }, null, 2)],
    ['Hermes', t('cloud.agents.hermes'), `hermes mcp add envelope --url ${address} --auth oauth`],
    [t('cloud.agents.other'), t('cloud.agents.otherText'), 'Authorization: Bearer env_…'],
  ];
  const how = h('div', { 'data-parts': '' });
  const guide = picks<number>(t('look.set.letIn'), [[-1, t('look.set.which')], ...guides.map(([name], i) => [i, name] as const)], -1, (i) => {
    const [, text, does] = guides[i] ?? [];
    folds.change(() => how.replaceChildren(...(text ? [h('p.hint', null, text), does ? code(does) : null] : []).filter((x): x is HTMLElement => !!x)));
  });

  // ----- For what can't open a page -----
  function token() {
    let scopes: AgentScope[] = [...READ_SCOPES];
    let only: number[] | null = null;
    let days = 90;
    const name = h<HTMLInputElement>('input', { placeholder: t('cloud.agents.tokenNameHint'), 'aria-label': t('cloud.agents.tokenName'), maxLength: 100, spellcheck: false, autocomplete: 'off', 'data-esc': '' });
    const may = h('div', { 'data-parts': '' });
    const make = press(t('cloud.agents.tokenMake'), (el) => void waits(el, async () => {
      const made = await c.createToken({ name: name.value.trim(), scopes, accounts: only, expiresInDays: days || null });
      folds.change(() => (form.remove(), once.replaceChildren(h('div.once', null, h('b', null, t('cloud.agents.tokenOnce')), code(made.token, true)))));
      void load();
    }), '.push');
    const tell = () => (make.disabled = !name.value.trim() || !scopes.length || only?.length === 0);
    const fillMay = () => may.replaceChildren(...AREAS.flatMap((a) => [
      h('small.of-part', null, t(a.title)),
      ...[a.read, ...a.more].flatMap((s) => [
        bool(t(SCOPE_TEXT[s].name), t(SCOPE_TEXT[s].about), scopes.includes(s), (on) => ((scopes = withScope(scopes, s, on)), folds.change(fillMay), tell())),
        ...(s === 'mail.send' && scopes.includes(s) ? [h('p.hint.says-care', { role: 'alert' }, t('cloud.scope.sendWarning'))] : []),
      ]),
    ]), ...(mail.accounts.length > 1 ? [
      h('small.of-part', null, t('cloud.scope.accounts')),
      bool(t('cloud.scope.allAccounts'), t('cloud.scope.allAccountsAbout'), only === null, (on) => ((only = on ? null : [mail.accounts[0].id]), folds.change(fillMay), tell())),
      ...(only === null ? [] : accounts.map((a) => {
        const el = bool(a.name, a.mail, only!.includes(a.real.id), (on) => ((only = on ? [...only!, a.real.id] : only!.filter((x) => x !== a.real.id)), tell()));
        el.prepend(h('i.leads', null, sign(a.id, 16)));
        return el;
      })),
    ] : []));
    fillMay();
    tell();
    const form = h('div.of-token', { 'data-parts': '' },
      row(t('cloud.agents.tokenName'), '', name),
      one(t('cloud.agents.tokenEnds'), '', [...[7, 30, 90, 365].map((n) => [n, t('cloud.agents.tokenDays', { count: n })] as const), [0, t('cloud.agents.tokenForever')]], days, (n) => (days = n)),
      may, h('div.two', null, press(t('common.cancel'), () => folds.change(() => form.remove())), make));
    form.addEventListener('keydown', (e) => (e.stopPropagation(), e.key === 'Escape' && folds.change(() => form.remove())));
    name.addEventListener('input', tell);
    return form;
  }
  const more = h('div', { 'data-parts': '' }, c.inBrowser
    ? row(t('cloud.agents.token'), `${t('cloud.agents.tokenDesc')} ${t('desktop.account.moreText')}`, press(t('desktop.account.open'), (el) => void waits(el, () => c.inBrowser!('agents'))))
    : row(t('cloud.agents.token'), t('cloud.agents.tokenDesc'), press(t('cloud.agents.tokenMake'), () => {
        if (more.querySelector('.of-token')) return;
        const form = token();
        folds.change(() => more.append(form));
        form.querySelector('input')!.focus({ preventScroll: true });
      })));
  // Whoever comes back from there may have let one in.
  const back = () => (holder.isConnected ? void load() : removeEventListener('focus', back));
  addEventListener('focus', back);
  return [
    part(t('look.set.letInAll'), h('p.hint.of-part', null, t('cloud.agents.desc')), holder,
      row(t('look.set.letIn'), t('cloud.agents.address'), guide), code(address), how, once, more),
  ];
}
export function assistant() {
  const holder = h('div', { 'data-parts': '' });
  setTimeout(() => void comes(holder, async () => {
    const [presets, config] = await Promise.all([api.ai.presets(), api.ai.config()]);
    return provider(presets, config);
  }));
  return [title(t('look.set.assistant')), lead(t('look.set.assistantText')), holder, ...(api.cloud ? programs() : [])];
}
