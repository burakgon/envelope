#!/usr/bin/env bun
// A stand-in for Envelope's server: the routes of docs/CLOUD.md over the demo's mailbox, for working
// on the web app and for its tests. Nothing in it is safe or kept: it believes every passkey.
//
//   bun run build:web && bun run web:server          the built app at http://localhost:18600
//   bun run web:server & bun run dev:web             the app as it is being written
//
// PORT chooses the port. Pages under /stand-in/ are for the tests (scripts/web-e2e.mjs).

import { networkInterfaces } from 'node:os';
import { existsSync, readFileSync } from 'node:fs';
import { connect } from 'node:net';
import { createHash, randomBytes, randomUUID } from 'node:crypto';
import { extname, join } from 'node:path';
import { brotliCompressSync } from 'node:zlib';
import { i18nStandIn } from './stand-in.mjs';

const PORT = Number(process.env.PORT ?? 18600);
const INVITE = process.env.INVITE ?? 'dev';
const dist = new URL('../dist-web/', import.meta.url).pathname;
const src = new URL('../src/lib/', import.meta.url);
const root = process.env.DIST ? `${process.env.DIST}/` : dist;

// ----- the demo's engine, outside a browser ------------------------------------------

i18nStandIn('export const t = (key) => key; export const intlLocale = () => "en"; export const tParts = (key) => [key]; export const i18n = {};');
class Storage extends Map {
  getItem = (key) => this.get(key) ?? null;
  setItem = (key, value) => void this.set(key, String(value));
  removeItem = (key) => void this.delete(key);
}
Object.assign(globalThis, { window: globalThis, localStorage: new Storage(), sessionStorage: new Storage() });

const { createMockApi } = await import(new URL('api/mock.ts', src).href);
const { createEngineApi } = await import(new URL('api/engine.ts', src).href);
const data = await import(new URL('api/mockdata.ts', src).href);
const mock = createMockApi();

/** What each command is called in the demo, found out by calling the interface's own table with marked arguments. */
const commands = new Map();
{
  let path = [];
  const marks = Array.from({ length: 9 }, (_, i) => ({ mark: i }));
  const table = createEngineApi(
    async (command, args = {}) => {
      const places = Object.entries(args).filter(([, v]) => v && typeof v === 'object' && 'mark' in v).map(([name, v]) => [name, v.mark]);
      commands.set(command, { path, places });
      return null;
    },
    async () => {},
  );
  const walk = (object, at) => {
    for (const [name, value] of Object.entries(object)) {
      path = [...at, name];
      if (typeof value === 'function') Promise.resolve(value(...marks)).catch(() => {});
      else walk(value, path);
    }
  };
  walk(table, []);
}

/** Commands that answer other than the interface's functions do. */
const special = {
  unsubscribe: async () => null,
  // The same message sent again is the one that is there, until it is taken back.
  send: async ({ draftId, data, delayMs, sendAt, key }) => {
    if (key && sent.has(key)) return sent.get(key);
    const id = await mock.send(draftId, data, delayMs, sendAt);
    state.sent.push(data.subject);
    if (key) sent.set(key, id);
    return id;
  },
  cancel_send: async ({ outboxId }) => {
    const draft = await mock.cancelSend(outboxId);
    for (const [key, id] of sent) if (id === outboxId && draft != null) sent.delete(key);
    return draft;
  },
  account_add_exchange: (args) => mock.addExchangeAccount(args),
  settings_set: async ({ key, value }, who) => {
    await mock.setSetting(key, value);
    publish('setting', { key, value, from: who.device });
    return null;
  },
  file_info: async ({ paths }) => paths.map((path) => files.get(path.replace(/^upload:/, ''))?.info ?? fail('notFound', 'No such file')),
  file_open: async ({ path }) => inFile(path) ?? mock.files.open(path),
};
/** What a file says that somebody opens with an app: a little of what the server understands of them. */
function inFile(path) {
  const text = files.get(path.replace(/^upload:/, ''))?.bytes.toString() ?? '';
  const of = (name) => new RegExp(`^${name}(?:;[^:\\r\\n]*)?:[ ]?(.*?)\\r?$`, 'm').exec(text)?.[1] ?? null;
  const when = (name) => Date.parse((of(name) ?? '').replace(/^(....)(..)(..)T(..)(..)(..)Z$/, '$1-$2-$3T$4:$5:$6Z'));
  const who = (name) => [...(of(name) ?? '').matchAll(/(?:"?([^"<]*?)"?\s*<)?([^\s<>,]+@[^\s<>,]+)>?/g)].map(([, name, email]) => ({ name: name || null, email }));
  if (path.endsWith('.ics')) return { kind: 'calendar', path, name: of('X-WR-CALNAME'), events: [{ uid: of('UID'), summary: of('SUMMARY'), start: when('DTSTART'), end: when('DTEND'), allDay: false, location: of('LOCATION'), recurring: !!of('RRULE'), exists: false }] };
  if (path.endsWith('.eml')) return { kind: 'message', path, subject: of('Subject') ?? '', from: who('From')[0] ?? null, to: who('To'), cc: who('Cc'), replyTo: [], date: Date.parse(of('Date')), html: null, text: text.split(/\r?\n\r?\n/).slice(1).join('\n\n'), attachments: [], encrypted: false };
  if (path.endsWith('.vcf')) return { kind: 'contacts', path, contacts: [{ index: 0, name: of('FN'), email: of('EMAIL'), organization: of('ORG'), exists: false }] };
  return null;
}
/** What was sent, by its key. */
const sent = new Map();
/** What people have who connected no mailbox yet. */
const blank = { accounts: [], identities: [], folders: [], threads: { total: 0, offset: 0, items: [] }, drafts: [], outbox: [], vips: [] };

const fail = (kind, message) => {
  throw { kind, message };
};

async function run(command, args, who) {
  if (!who.user.mail && command in blank) return { ok: blank[command] };
  if (special[command]) return { ok: (await special[command](args, who)) ?? null };
  const known = commands.get(command);
  if (!known) fail('notFound', `No command ${command}`);
  const target = args.target ?? args.path;
  const owner = known.path.slice(0, -1).reduce((o, name) => o[name], mock);
  const list = [];
  for (const [name, i] of known.places) list[i] = args[name] ?? undefined;
  const ok = (await owner[known.path.at(-1)].apply(owner, list)) ?? null;
  if (typeof target !== 'string' || !target.startsWith('download:')) return { ok };
  const name = target.slice(9) || 'attachments.zip';
  const file = keep(name, Buffer.from(command === 'message_save' ? await mock.messageSource(args.id) : `made by ${command}\n`));
  return { ok, download: `${file.id}/${encodeURIComponent(name)}` };
}

// ----- files ------------------------------------------------------------------------------

const files = new Map();
function keep(name, bytes, mimeType = 'application/octet-stream') {
  const id = randomUUID();
  const file = { id, bytes, info: { path: `upload:${id}/${name}`, filename: name, mimeType, size: bytes.length } };
  files.set(`${id}/${name}`, file);
  return file;
}
const PIXEL = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');

// ----- events -------------------------------------------------------------------------------

let epoch = randomBytes(8).toString('hex');
let seq = 0;
let events = [];
const streams = new Set();
function publish(event, body) {
  const line = { seq: ++seq, text: `id: ${epoch}.${seq}\nevent: ${event}\ndata: ${JSON.stringify(body)}\n\n` };
  events = [...events, line].slice(-512);
  for (const s of streams) s.write(line.text);
}
mock.onEvent((event) => publish('engine', event));

// ----- people -----------------------------------------------------------------------------------

const users = new Map();
const passkeys = new Map();
const sessions = new Map();
const ceremonies = new Map();
const grants = new Map();
const log = [];
const newUser = (name, email = null) => {
  const user = { id: randomUUID(), name, email, createdAt: Date.now(), mail: false, recovery: null, identities: [] };
  users.set(user.id, user);
  return user;
};
/** The demo's own person, for `/stand-in/enter`. */
const alex = newUser('Alex Morgan', 'alex@example.com');
alex.mail = true;
alex.mayInvite = true;
/** Links for one person each, by their code. */
const invites = new Map();
const publicInvite = ({ id, createdAt, expiresAt, joined }) => ({ id, createdAt, expiresAt, joined: joined && { name: joined.user.name, at: joined.at } });
const isGood = (invite) => invite && !invite.joined && invite.expiresAt > Date.now();

const publicUser = ({ id, name, email, createdAt, mayInvite = false }) => ({ id, name, email, createdAt, mayInvite });
const sessionOf = (s) => ({
  user: publicUser(s.user),
  device: s.device,
  connect: { google: true, microsoft: state.microsoft },
  recoverable: !!s.user.recovery || s.user.identities.length > 0,
  version: '0.9.0',
});

function signedIn(user, req, remember = true) {
  const token = randomBytes(24).toString('base64url');
  const agent = req.headers.get('user-agent') ?? '';
  const s = { token, user, device: randomUUID(), name: /Firefox/.test(agent) ? 'Firefox on Linux' : 'Chrome on Linux', createdAt: Date.now(), lastSeenAt: Date.now() };
  sessions.set(token, s);
  return [s, { 'set-cookie': `__Host-envelope=${token}; Path=/; Secure; HttpOnly; SameSite=Lax${remember ? '; Max-Age=31536000' : ''}` }];
}

/** Whoever's session it is, also when another person is meant. */
const somebody = (req) => sessions.get(/(?:^|; )__Host-envelope=([^;]+)/.exec(req.headers.get('cookie') ?? '')?.[1]);
function who(req) {
  const s = somebody(req);
  const person = req.headers.get('x-envelope-person');
  if (!s || (person && person !== s.user.id)) return null;
  s.lastSeenAt = Date.now();
  return s;
}

const challenge = () => randomBytes(32).toString('base64url');
const code = () => Array.from({ length: 5 }, () => Array.from(randomBytes(5), (b) => '0123456789ABCDEFGHJKMNPQRSTVWXYZ'[b % 32]).join('')).join('-');

function creation(user) {
  const id = randomUUID();
  return [
    id,
    {
      publicKey: {
        rp: { id: 'localhost', name: 'Envelope' },
        user: { id: Buffer.from(user.id).toString('base64url'), name: user.name, displayName: user.name },
        challenge: challenge(),
        pubKeyCredParams: [{ type: 'public-key', alg: -7 }, { type: 'public-key', alg: -257 }],
        timeout: 300_000,
        excludeCredentials: [...passkeys.values()].filter((k) => k.user === user).map((k) => ({ type: 'public-key', id: k.credential })),
        authenticatorSelection: { residentKey: 'required', userVerification: 'preferred' },
        attestation: 'none',
      },
    },
  ];
}
function addPasskey(user, credential, name) {
  const key = { id: randomUUID(), user, credential: credential.id, name: name || 'Chrome on Linux', createdAt: Date.now(), lastUsedAt: null };
  passkeys.set(credential.id, key);
  return key;
}
const publicKey = ({ id, name, createdAt, lastUsedAt }) => ({ id, name, createdAt, lastUsedAt });

const SCOPES = ['mail.read', 'mail.modify', 'mail.draft', 'mail.send', 'calendar.read', 'calendar.write', 'contacts.read', 'contacts.write', 'tasks.read', 'tasks.write'];
const CLIENTS = {
  'https://notes.example/client': { name: 'Notes', uri: 'https://notes.example', host: 'notes.example', firstParty: false },
  'https://claude.example/client': { name: 'Claude', uri: 'https://claude.example', host: 'claude.example', firstParty: false },
  unknown: { name: 'Envelope Support', uri: null, host: null, firstParty: false },
  'envelope-desktop': { name: 'Envelope', uri: null, host: null, firstParty: true },
};

// ----- answers ------------------------------------------------------------------------------------

const json = (body, status = 200, headers = {}) => Response.json(body, { status, headers });
const none = (headers = {}) => new Response(null, { status: 204, headers });
const error = (status, kind, message) => json({ kind, message }, status);
const SIGNED_OUT = () => error(401, 'signedOut', 'Nobody is signed in.');

/** What the tests change: how slow it is, and whether it answers at all. */
const state = { microsoft: false, delay: 0, down: false, mute: false, deaf: null, stuck: null, refuse: null, lose: null, repeats: 0, pushKey: null, pushes: {}, sent: [], problems: [], requests: [], commands: [] };
/** What no client should do; the tests look at it. */
const problem = (what) => state.problems.push(what);
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

/** Lines sent as they come. */
function streamed(write, type = 'application/x-ndjson') {
  const { readable, writable } = new TransformStream();
  const writer = writable.getWriter();
  const text = new TextEncoder();
  // Whoever asked may be gone by now.
  write((line) => writer.write(text.encode(line)).catch(() => {})).finally(() => writer.close().catch(() => {}));
  return new Response(readable, { headers: { 'content-type': type, 'cache-control': 'no-store' } });
}

/** The engine tells of what it changed in the mail; the demo leaves that to the interface. */
const TELLS = /^(set_flags|mark_read|move_|undo$|delete_(forever|messages)|snooze$|mute_|set_label|label_|archive_|set_follow_up|save_draft|delete_draft)/;

/** Commands that change nothing, by the server's own table. */
const reads = new Set([...readFileSync(new URL('../crates/envelope-api/src/commands.rs', import.meta.url), 'utf8').matchAll(/^ {4}(\w+)\([^)]*\) read\b/gm)].map((m) => m[1]));

/** `state.stuck = { command, ms }`: the next request with that command (a pattern) is held up on its way, and those after it arrive first. */
async function stuck(req, path) {
  const { command, ms } = state.stuck;
  if (!(await asksFor(command, req, path))) return;
  state.stuck = null;
  await wait(ms);
}
/** `state.deaf = pattern`: a request with such a command never gets here, as long as this is set: it is not made, and nobody answers. */
async function asksFor(command, req, path) {
  const asked = path === '/api/call' ? (await req.clone().json()).calls.map((c) => c.command) : [path.split('/').pop()];
  return asked.some((name) => new RegExp(`^(${command})$`).test(name));
}

/** `state.refuse = { command, status, body, times }`: so many requests with that command are answered so; without a body it is a page of somebody else's. */
async function refused(req, path) {
  const { command, status, body } = state.refuse;
  if (!(await asksFor(command, req, path))) return null;
  if (!--state.refuse.times) state.refuse = null;
  return body ? json(body, status) : new Response('<h1>Blocked by your company</h1>', { status, headers: { 'content-type': 'text/html' } });
}

/** Answers by the key of a change: the same one sent again is answered again, not made again. */
const answered = new Map();
function once(key, command, args, me) {
  if (!key) return answer(command, args, me);
  const at = `${me.token}:${key}`;
  if (answered.has(at)) state.repeats++;
  else answered.set(at, answer(command, args, me));
  return answered.get(at);
}
/** `state.lose = pattern`: what such a command answers gets lost on its way, as long as this is set. */
const loses = (command) => !!state.lose && new RegExp(`^(${state.lose})$`).test(command);
const LOST = () => new Response('Bad gateway', { status: 502 });

const answer = async (command, args, me) => {
  state.commands.push(command);
  try {
    const done = await run(command, args ?? {}, me);
    if (TELLS.test(command)) for (const { id } of data.accounts) publish('engine', { type: 'mailChanged', accountId: id, folderIds: [], threadIds: args.threadIds ?? [] });
    return done;
  } catch (e) {
    return { err: { kind: e?.kind ?? 'error', message: String(e?.message ?? e) } };
  }
};

const routes = {
  'GET /api/session/methods': () => json({ passkey: true, google: true, microsoft: false, signUps: state.signUps ?? 'invite' }),
  'POST /api/session/sign-out': (req, me) => {
    if (!me && somebody(req)) return SIGNED_OUT();
    if (me) sessions.delete(me.token);
    return none({ 'set-cookie': '__Host-envelope=; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age=0', 'clear-site-data': '"cache"' });
  },
  'POST /api/passkeys/sign-up/start': async (req) => {
    const { name, invite } = await req.json();
    if (invite !== INVITE && !isGood(invites.get(invite))) return error(403, 'forbidden', 'This invite code is not valid.');
    const user = newUser(name);
    const [id, options] = creation(user);
    ceremonies.set(id, { user, invite: invites.get(invite) });
    return json({ id, options });
  },
  'POST /api/passkeys/sign-up/finish': async (req) => {
    const { id, credential, remember } = await req.json();
    const { user, invite } = ceremonies.get(id) ?? {};
    if (!user) return error(400, 'invalid', 'This took too long. Please try again.');
    if (invite && !isGood(invite)) return error(403, 'forbidden', 'This invite code is not valid.');
    if (invite) invite.joined = { user, at: Date.now() };
    addPasskey(user, credential);
    const [s, headers] = signedIn(user, req, remember);
    return json(sessionOf(s), 200, headers);
  },
  'POST /api/passkeys/sign-in/start': () => {
    const id = randomUUID();
    ceremonies.set(id, {});
    return json({ id, options: { publicKey: { challenge: challenge(), rpId: 'localhost', timeout: 300_000, userVerification: 'preferred', allowCredentials: [] } } });
  },
  'POST /api/passkeys/sign-in/finish': async (req) => {
    const { credential, remember } = await req.json();
    const key = passkeys.get(credential.id);
    if (!key) return error(403, 'forbidden', 'This passkey is not known here.');
    key.lastUsedAt = Date.now();
    const [s, headers] = signedIn(key.user, req, remember);
    return json(sessionOf(s), 200, headers);
  },
  'POST /api/recovery/sign-in': async (req) => {
    const { code, remember } = await req.json();
    const typed = code.replace(/[\s-]/g, '').toUpperCase();
    const user = [...users.values()].find((u) => u.recovery?.replaceAll('-', '') === typed);
    if (!user) return error(403, 'forbidden', 'This recovery code is not right.');
    const [s, headers] = signedIn(user, req, remember);
    return json(sessionOf(s), 200, headers);
  },
};

/** What makes a lasting way into the account, or ends it, needs a sign-in from the last minutes. `state.stale = time`: those from before are old. */
const isFresh = (me) => me.createdAt > (state.stale ?? 0);
const AGAIN = () => error(403, 'signInAgain', 'Sign in again in your browser to do this.');
const NEEDS_FRESH = /^(POST \/api\/(recovery|passkeys\/add\/start|agents\/tokens)|DELETE \/api\/(account|passkeys\/[^/]+|identities\/[^/]+))$/;

/** Those for the person who is signed in. */
const own = {
  'GET /api/session': (_, me) => json(sessionOf(me)),
  'GET /api/session/fresh': (_, me) => (isFresh(me) ? none() : AGAIN()),
  'POST /api/passkeys/add/start': async (req, me) => {
    const { name } = await req.json();
    const [id, options] = creation(me.user);
    ceremonies.set(id, { name });
    return json({ id, options });
  },
  'POST /api/passkeys/add/finish': async (req, me) => {
    const { id, credential } = await req.json();
    return json(publicKey(addPasskey(me.user, credential, ceremonies.get(id)?.name)));
  },
  'GET /api/passkeys': (_, me) => json([...passkeys.values()].filter((k) => k.user === me.user).map(publicKey)),
  'POST /api/recovery': (_, me) => json({ code: (me.user.recovery = code()) }),
  'GET /api/invites': (_, me) =>
    me.user.mayInvite ? json([...invites.values()].filter((i) => i.by === me.user && (i.joined || isGood(i))).reverse().sort((a, b) => !!a.joined - !!b.joined).map(publicInvite)) : error(403, 'forbidden', 'You cannot invite others here.'),
  'POST /api/invites': (req, me) => {
    if (!me.user.mayInvite) return error(403, 'forbidden', 'You cannot invite others here.');
    const code = Array.from({ length: 3 }, () => Array.from(randomBytes(4), (b) => '0123456789abcdefghjkmnpqrstvwxyz'[b % 32]).join('')).join('-');
    const invite = { id: randomUUID(), by: me.user, createdAt: Date.now(), expiresAt: Date.now() + 14 * 864e5, joined: null };
    invites.set(code, invite);
    return json({ invite: publicInvite(invite), link: `${new URL(req.url).origin}/?invite=${code}` });
  },
  'GET /api/identities': (_, me) => json(me.user.identities),
  'GET /api/devices': (_, me) =>
    json([...sessions.values()].filter((s) => s.user === me.user).map((s) => ({ id: s.device, name: s.name, kind: 'browser', current: s === me, createdAt: s.createdAt, lastSeenAt: s.lastSeenAt }))),
  'GET /api/agents': (_, me) => json([...grants.values()].filter((g) => g.user === me.user).map(({ user: _u, ...g }) => g).reverse()),
  'GET /api/agents/log': (req, me) => {
    const agent = new URL(req.url).searchParams.get('agent');
    return json(log.filter((e) => grants.get(e.grant)?.user === me.user && (!agent || e.grant === agent)));
  },
  'POST /api/agents/tokens': async (req, me) => {
    const { name, scopes, accounts, expiresInDays } = await req.json();
    if (!scopes.length) return error(400, 'invalid', 'Choose what it may do.');
    const agent = { id: randomUUID(), name, uri: null, kind: 'token', scopes, accounts, createdAt: Date.now(), lastUsedAt: null, expiresAt: expiresInDays ? Date.now() + expiresInDays * 864e5 : null };
    grants.set(agent.id, { ...agent, user: me.user });
    return json({ agent, token: `env_${randomBytes(24).toString('base64url')}` });
  },
  'PATCH /api/account': async (req, me) => {
    me.user.name = (await req.json()).name;
    return none();
  },
  'DELETE /api/account': async (req, me) => {
    if ((await req.json()).confirm !== 'delete') return error(400, 'invalid', 'Type "delete" to confirm.');
    // The mailbox goes first; for a moment the session is all there is.
    me.user.gone = true;
    for (const s of streams) s.end();
    await new Promise((r) => setTimeout(r, 600));
    if (req.signal.aborted) return none();
    for (const [token, s] of sessions) if (s.user === me.user) sessions.delete(token);
    for (const [id, k] of passkeys) if (k.user === me.user) passkeys.delete(id);
    users.delete(me.user.id);
    return none();
  },
  'POST /api/call': async (req, me) => {
    const { calls } = await req.json();
    const lost = calls.some((c) => loses(c.command));
    if (calls.some((c) => !reads.has(c.command) && !c.key)) problem('a change without a key');
    const run = async (write) => {
      const one = async ({ id, command, args, key }) => write(`${JSON.stringify({ id, ...(await once(key, command, args, me)) })}\n`);
      // A change waits for what was asked before it, and what was asked after it for the change.
      let together = [];
      for (const call of calls) {
        if (reads.has(call.command)) together.push(one(call));
        else {
          await Promise.all(together);
          together = [];
          await one(call);
        }
      }
      await Promise.all(together);
    };
    if (!lost) return streamed(run);
    await run(() => {});
    return LOST();
  },
  'POST /api/ai/run': async (req) => {
    const { task } = await req.json();
    return streamed(async (write) => {
      const run = mock.ai.run(task, (event) => write(`${JSON.stringify({ event })}\n`));
      req.signal.addEventListener('abort', () => run.cancel());
      await run.promise.then((ok) => write(`${JSON.stringify({ ok })}\n`), (e) => write(`${JSON.stringify({ err: { kind: e?.kind ?? 'error', message: String(e?.message ?? e) } })}\n`));
    });
  },
  'GET /api/events': (req) => {
    const last = /^(\w+)\.(\d+)$/.exec(req.headers.get('last-event-id') ?? '');
    const missed = last?.[1] === epoch ? events.filter((e) => e.seq > Number(last[2])) : null;
    const complete = !!missed && (missed[0]?.seq ?? seq + 1) === Number(last[2]) + 1;
    const stream = randomUUID();
    return streamed(async (write) => {
      const s = { write: (text) => write(text).catch(() => {}), stream };
      s.write(`id: ${epoch}.${complete ? last[2] : seq}\nevent: hello\ndata: ${JSON.stringify({ epoch, seq, version: '0.9.0', stream, resumed: complete })}\n\n`);
      if (last && !complete) s.write('event: reset\ndata: {}\n\n');
      if (complete) for (const e of missed) s.write(e.text);
      streams.add(s);
      const alive = setInterval(() => s.write(':\n'), 20_000);
      await new Promise((end) => {
        s.end = end;
        req.signal.addEventListener('abort', end);
      });
      clearInterval(alive);
      streams.delete(s);
    }, 'text/event-stream');
  },
  'POST /api/presence': async (req) => {
    const said = await req.json();
    state.presence = said;
    return [...streams].some((s) => s.stream === said.stream) ? none() : error(404, 'notFound', 'No such stream.');
  },
  'POST /api/files': async (req) => {
    const name = new URL(req.url).searchParams.get('name') || 'file';
    const bytes = Buffer.from(await req.arrayBuffer());
    return json(keep(name, bytes, Bun.file(name).type.split(';')[0]).info);
  },
  'GET /api/push/key': () => json({ key: state.pushKey }),
  'POST /api/push': async (req, me) => {
    const { endpoint, keys } = await req.json();
    if (!endpoint || !keys?.p256dh || !keys.auth) return error(400, 'invalid', 'Not a subscription.');
    state.pushes[endpoint] = me.device;
    return none();
  },
  'DELETE /api/push': async (req) => {
    delete state.pushes[(await req.json()).endpoint];
    return none();
  },
  'POST /api/oauth/decision': async (req, me) => {
    const { request, allow, scopes, accounts } = await req.json();
    const q = new URLSearchParams(request);
    const client = CLIENTS[q.get('client_id')];
    const back = new URL(q.get('redirect_uri'));
    if (allow && !isFresh(me)) return AGAIN();
    if (q.get('state')) back.searchParams.set('state', q.get('state'));
    if (!allow) back.searchParams.set('error', 'access_denied');
    else {
      if (!client.firstParty && !scopes.length) return error(400, 'invalid', 'Choose what it may do.');
      const grant = { id: randomUUID(), name: client.name, uri: client.uri, kind: 'oauth', scopes, accounts, createdAt: Date.now(), lastUsedAt: null, expiresAt: null, user: me.user };
      grants.set(grant.id, grant);
      log.unshift({ grant: grant.id, at: Date.now(), tool: 'search_mail', summary: 'Searched for "invoice"', ok: true });
      state.decision = { scopes, accounts };
      back.searchParams.set('code', randomBytes(12).toString('hex'));
    }
    return json({ redirect: back.href });
  },
};

const page = (body, headers = {}) => new Response(`<!doctype html><meta charset="utf-8"><title>Stand-in</title>${body}`, { headers: { 'content-type': 'text/html; charset=utf-8', ...headers } });

/** What people went to the provider for, by the `state` they come back with. */
const errands = new Map();
/** The provider is another site, and its pages cut themselves off from the window that opened them. */
function atProvider(back, errand) {
  const state = randomUUID();
  errands.set(state, errand);
  return { state, url: `http://127.0.0.1:${PORT}/stand-in/provider?${new URLSearchParams({ state, back })}` };
}
const errandOf = (url) => {
  const state = url.searchParams.get('state');
  const errand = errands.get(state);
  errands.delete(state);
  return errand;
};
function provider(url) {
  const back = `http://localhost:${PORT}${url.searchParams.get('back')}?state=${url.searchParams.get('state')}`;
  return page(`<h1>Provider</h1><a href="${back}">Allow</a> <a href="${back}&error=access_denied">Cancel</a>`, { 'cross-origin-opener-policy': 'same-origin' });
}

/** Addresses with something in them. */
async function other(req, url, me) {
  const path = url.pathname;
  let m;
  if ((m = /^\/auth\/(google|microsoft)\/start$/.exec(path))) {
    const next = url.searchParams.get('next') || '/';
    if (url.searchParams.has('add') && me && !isFresh(me)) return new Response(null, { status: 302, headers: { location: `/?${new URLSearchParams({ signInError: 'again', provider: m[1], next })}` } });
    const errand = { provider: m[1], next, add: url.searchParams.has('add'), remember: url.searchParams.get('remember') !== '0' };
    return Response.redirect(atProvider(`/auth/${m[1]}/callback`, errand).url, 302);
  }
  if (/^\/auth\/(google|microsoft)\/callback$/.test(path)) {
    const { provider, next, add, remember } = errandOf(url) ?? { provider: 'google', next: '/' };
    const why = url.searchParams.has('error') ? 'cancelled' : state.signInError;
    if (why) return new Response(null, { status: 302, headers: { location: `/?${new URLSearchParams({ signInError: why, provider, next })}` } });
    const known = [...users.values()].find((u) => u.identities.some((i) => i.provider === provider));
    if (add && me && !known) me.user.identities.push({ id: randomUUID(), provider, email: 'alex@gmail.example', createdAt: Date.now() });
    const [, headers] = me && add ? [me, {}] : signedIn(known ?? me?.user ?? alex, req, remember);
    return new Response(null, { status: 302, headers: { ...headers, location: next } });
  }
  if (path === '/api/oauth/request') {
    const client = CLIENTS[url.searchParams.get('client_id')];
    if (!client) return error(400, 'invalid', 'This app is not known.');
    const to = new URL(url.searchParams.get('redirect_uri'));
    const before = me && [...grants.values()].findLast((g) => g.user === me.user && g.uri && g.uri === client.uri);
    const kind = /^(localhost|127\.0\.0\.1)$/.test(to.hostname) ? 'computer' : /^https?:$/.test(to.protocol) ? 'web' : 'app';
    return json({
      client,
      redirect: { kind, host: kind === 'app' ? to.protocol.slice(0, -1) : to.host },
      scopes: client.firstParty ? ['app'] : (url.searchParams.get('scope')?.split(' ') ?? SCOPES.filter((s) => s.endsWith('.read'))),
      offered: client.firstParty ? [] : SCOPES,
      user: me ? publicUser(me.user) : null,
      before: before && { scopes: before.scopes, accounts: before.accounts },
    });
  }
  if (path === '/connect/callback') {
    const said = { type: 'envelope-connect', state: url.searchParams.get('state') };
    const errand = errandOf(url);
    if (!errand) said.err = { kind: 'invalid', message: 'This took too long.' };
    else if (url.searchParams.has('error')) said.err = { kind: 'cancelled', message: 'Cancelled' };
    else if (errand.mailbox) {
      const add = mock.addOAuthAccount(errand.provider, errand.hint, undefined, errand.mailbox);
      Object.assign(said, await add.then((ok) => ({ ok }), (err) => ({ err })));
    } else {
      errand.user.mail = true;
      said.ok = data.accounts[0];
      setTimeout(() => publish('engine', { type: 'accountsChanged' }), 0);
    }
    if (!state.mute) publish('connect', said);
    // As the server's page does it (crates/envelope-rooms/src/http/connect.rs).
    return page(`<p>Done.</p><script>
      const message = ${JSON.stringify(said)};
      ${state.mute ? '' : "window.opener?.postMessage(message, location.origin); new BroadcastChannel('envelope-connect').postMessage(message);"}
      let here = false;
      try {
        here = JSON.parse(sessionStorage.getItem('envelope.connect'))?.state === message.state;
        if (here) sessionStorage.setItem('envelope.connected', JSON.stringify(message));
      } catch {}
      if (here) location.replace('/');
      else setTimeout(() => window.close(), 250);
    </script>`);
  }
  if (path === '/stand-in/provider') return provider(url);
  if (path === '/privacy' || path === '/terms' || path === '/changelog') return page(`<h1>${path.slice(1)}</h1>`);
  if (!path.startsWith('/api/')) return null;
  if (!me || (me.user.gone && path.startsWith('/api/call'))) return SIGNED_OUT();
  if (NEEDS_FRESH.test(`${req.method} ${path}`) && !isFresh(me)) return AGAIN();
  if ((m = /^\/api\/call\/(\w+)$/.exec(path))) {
    const key = req.headers.get('idempotency-key');
    if (!key && !reads.has(m[1])) problem('a change without a key');
    const said = await once(key, m[1], await req.json().catch(() => ({})), me);
    return loses(m[1]) ? LOST() : json(said);
  }
  if ((m = /^\/api\/connect\/(google|microsoft)$/.exec(path))) {
    return json(atProvider('/connect/callback', { ...(await req.json()), provider: m[1], user: me.user }));
  }
  if ((m = /^\/api\/passkeys\/([\w-]+)$/.exec(path))) {
    const [credential, key] = [...passkeys].find(([, k]) => k.id === m[1] && k.user === me.user) ?? [];
    if (!key) return error(404, 'notFound', 'No such passkey.');
    if (req.method === 'PATCH') key.name = (await req.json()).name;
    else if ([...passkeys.values()].filter((k) => k.user === me.user).length === 1 && !me.user.identities.length) return error(400, 'invalid', 'This is the only way left to sign in.');
    else passkeys.delete(credential);
    return none();
  }
  if ((m = /^\/api\/invites\/([\w-]+)$/.exec(path)) && req.method === 'DELETE') {
    const [code] = [...invites].find(([, i]) => i.id === m[1] && i.by === me.user && !i.joined) ?? [];
    if (!code) return error(404, 'notFound', 'This invitation is no longer there.');
    invites.delete(code);
    return none();
  }
  if ((m = /^\/api\/identities\/([\w-]+)$/.exec(path)) && req.method === 'DELETE') {
    me.user.identities = me.user.identities.filter((i) => i.id !== m[1]);
    return none();
  }
  if ((m = /^\/api\/devices\/([\w-]+)$/.exec(path)) && req.method === 'DELETE') {
    for (const [token, s] of sessions) if (s.device === m[1] && s.user === me.user) sessions.delete(token);
    return none();
  }
  if ((m = /^\/api\/agents\/([\w-]+)$/.exec(path)) && req.method === 'DELETE') {
    grants.delete(m[1]);
    return none();
  }
  if (/^\/api\/inline\//.test(path)) return new Response(PIXEL, { headers: { 'content-type': 'image/png', 'cache-control': url.searchParams.has('v') ? 'private, max-age=31536000, immutable' : 'no-store' } });
  if ((m = /^\/api\/attachments\/(\d+)$/.exec(path))) {
    const a = data.messages.flatMap((x) => x.attachments).find((x) => x.id === Number(m[1]));
    const image = a?.mimeType.startsWith('image/');
    return new Response(image ? PIXEL : `attachment ${m[1]}\n`, {
      headers: { 'content-type': image ? 'image/png' : 'application/octet-stream', 'content-disposition': `${image && !url.searchParams.has('download') ? 'inline' : 'attachment'}; filename="${a?.filename ?? 'file'}"`, 'x-content-type-options': 'nosniff' },
    });
  }
  if ((m = /^\/api\/files\/(.+)$/.exec(path))) {
    const file = files.get(decodeURIComponent(m[1]));
    if (!file) return error(404, 'notFound', 'No such file.');
    return new Response(file.bytes, { headers: { 'content-type': 'application/octet-stream', 'content-disposition': `attachment; filename="${file.info.filename}"`, 'cache-control': 'no-store' } });
  }
  return error(404, 'notFound', 'No such route.');
}

/** What only the tests ask for. */
async function test(req, url) {
  const what = url.pathname.slice('/stand-in/'.length);
  const body = req.method === 'POST' ? await req.json().catch(() => ({})) : {};
  if (what === 'state') {
    Object.assign(state, body);
    // Down, it answers nobody, also those who listen.
    if (body.down) for (const s of streams) s.end();
    return json({ ...state, seq, streams: streams.size, people: users.size, requests: state.requests });
  }
  if (what === 'forget-requests') (state.requests = []), (state.commands = []);
  else if (what === 'enter') {
    // Signed in without a passkey, with a mailbox or without one.
    alex.mail = body.mail !== false;
    const [s, headers] = signedIn(alex, req);
    return json(sessionOf(s), 200, headers);
  } else if (what === 'comes') {
    // Somebody makes an account with the newest invitation; `days` later than it was made.
    const invite = [...invites.values()].findLast((i) => isGood(i));
    if (body.name) invite.joined = { user: newUser(body.name), at: Date.now() };
    if (body.days) (invite.createdAt -= body.days * 864e5), (invite.expiresAt -= body.days * 864e5);
  } else if (what === 'may-invite') for (const user of users.values()) user.mayInvite = body.yes !== false;
  else if (what === 'expire') sessions.clear();
  else if (what === 'no-mail') for (const user of users.values()) user.mail = false;
  else if (what === 'no-mailbox') {
    for (const user of users.values()) user.gone = true;
    for (const s of streams) s.end();
  }
  else if (what === 'restart') {
    epoch = randomBytes(8).toString('hex');
    seq = 0;
    events = [];
    for (const s of streams) s.end();
  } else if (what === 'event') publish('engine', body);
  else if (what === 'microsoft') {
    // From now on this server knows Microsoft, and the first account is one there.
    state.microsoft = true;
    Object.assign(data.accounts[0], { kind: 'microsoft', provider: 'outlook' });
    data.accounts[0].config.auth = 'oAuthMicrosoft';
  } else if (what === 'unclear') {
    // The mail server went away in the middle of a message.
    const item = (await mock.outbox()).at(-1);
    Object.assign(item, { state: 'unsure', error: null });
    publish('engine', { type: 'sendUnclear', outboxId: item.id, subject: item.subject });
    return json(item);
  }
  else if (what === 'call') return json(await answer(body.command, body.args, { user: alex, device: 'another device' }));
  else if (what === 'mail') {
    // Changes a message as mail from outside would: its HTML, by its id.
    const message = data.messages.find((x) => x.id === body.id);
    message.body = { ...message.body, html: body.html, text: null };
    publish('engine', { type: 'mailChanged', accountId: message.accountId, folderIds: message.folderIds, threadIds: [message.threadId] });
  } else return null;
  return none();
}

// ----- the app's files, with the headers of the real server ---------------------------------------------

const small = new Map();
function policy(html) {
  const hashes = [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)].map((m) => `'sha256-${createHash('sha256').update(m[1]).digest('base64')}'`);
  return (
    process.env.CSP?.replace('{hashes}', hashes.join(' ')) ??
    `default-src 'self'; script-src 'self' ${hashes.join(' ')}; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https: http:; media-src 'self' data: blob:; font-src 'self' data:; connect-src 'self'; frame-src 'none'; worker-src 'self'; manifest-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'; require-trusted-types-for 'script'; trusted-types envelope-frame default envelope-worker svelte-trusted-html dompurify ProseMirrorClipboard`
  );
}

function serve(req, path) {
  let file = join(root, path);
  if (path === '/' || !extname(path)) file = join(root, 'index.html');
  if (!file.startsWith(root) || !existsSync(file)) return new Response('Not found', { status: 404 });
  let body = readFileSync(file);
  const type = Bun.file(file).type;
  const headers = {
    'content-type': type,
    'cache-control': path.startsWith('/assets/') ? 'public, max-age=31536000, immutable' : 'no-cache',
    'x-content-type-options': 'nosniff',
    'referrer-policy': 'no-referrer',
  };
  if (file.endsWith('index.html')) {
    Object.assign(headers, { 'content-security-policy': policy(body.toString()), 'x-frame-options': 'DENY' });
    if (!path.startsWith('/oauth/')) headers['cross-origin-opener-policy'] = 'same-origin-allow-popups';
  }
  if (/text|javascript|json|svg/.test(type) && req.headers.get('accept-encoding')?.includes('br')) {
    if (!small.has(file)) small.set(file, brotliCompressSync(body));
    body = small.get(file);
    headers['content-encoding'] = 'br';
  }
  return new Response(body, { headers });
}

const server = {
  port: PORT,
  idleTimeout: 0,
  development: false,
  async fetch(req) {
    const url = new URL(req.url);
    if (url.pathname.startsWith('/stand-in/')) {
      const res = await test(req, url);
      if (res) return res;
    }
    if (state.down) return new Response('Bad gateway', { status: 502 });
    const me = who(req);
    if (url.pathname.startsWith('/api/')) {
      state.requests.push({ at: Date.now(), method: req.method, path: url.pathname, query: url.search, site: req.headers.get('sec-fetch-site'), me: !!me });
      if (state.delay) await wait(state.delay);
      if (req.method !== 'GET' && req.headers.get('sec-fetch-site') !== 'same-origin') return error(403, 'forbidden', 'This request came from another site.');
    }
    const route = `${req.method} ${url.pathname}`;
    // Also one of several calls in a request.
    if (url.pathname.startsWith('/api/call')) {
      const no = state.refuse && (await refused(req, url.pathname));
      if (no) return no;
      if (state.stuck) await stuck(req, url.pathname);
      if (state.deaf && (await asksFor(state.deaf, req, url.pathname))) return new Promise(() => {});
    }
    try {
      if (routes[route]) return await routes[route](req, me);
      if (own[route]) {
        if (!me || (me.user.gone && /call|events/.test(route))) return SIGNED_OUT();
        return NEEDS_FRESH.test(route) && !isFresh(me) ? AGAIN() : await own[route](req, me);
      }
      return (await other(req, url, me)) ?? serve(req, url.pathname);
    } catch (e) {
      console.error(route, e);
      return error(500, 'error', String(e?.message ?? e));
    }
  },
};
// `localhost` is one of the two, and the provider is at the other. Not open to the network.
const ours = Object.values(networkInterfaces()).flatMap((list) => list.map((a) => a.address));
const hosts = ['127.0.0.1', '::1'].filter((host) => ours.includes(host));
// Two of them can listen at one port, and then each gets some of the requests: that looks like anything but that.
for (const host of hosts) {
  const taken = await new Promise((done) => connect({ host, port: PORT }).on('connect', function () { done(true), this.destroy(); }).on('error', () => done(false)));
  if (taken) console.error(`somebody listens at port ${PORT} already`), process.exit(1);
}
for (const hostname of hosts) Bun.serve({ ...server, hostname });
// A test that is cut off cannot end it any more: it goes when the test has gone.
if (process.env.FOR) setInterval(() => {
  try {
    process.kill(Number(process.env.FOR), 0);
  } catch {
    process.exit();
  }
}, 1000);
console.log(`envelope stand-in at http://localhost:${PORT} (invite code: ${INVITE}), ${commands.size} commands`);
