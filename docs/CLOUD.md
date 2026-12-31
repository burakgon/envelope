# Envelope Cloud

Envelope with an account: the engine that syncs mail, calendars, contacts and tasks runs on a server, and every
device shows the same mailbox without doing the work itself. One sign-in brings every mail account to every device,
and AI agents reach the same mailbox through MCP.

There is no other way to use Envelope: no app holds a mailbox of its own, the one for Linux neither. (Up to 0.6.1 it
did, with the engine in its own process.) [ARCHITECTURE.md](ARCHITECTURE.md) goes through the engine
(`envelope-core`) and the interface.

```
 web app ───────┐                       ┌──────────────── one cell (Graviton5, arm64) ───────────────┐
 desktop app ───┤ HTTPS   Cloudflare    │ cloudflared ─▶ envelope-server                             │
 phone (PWA) ───┼────────▶  edge  ──────┼▶                 ├─ accounts: sign-in, devices, OAuth      │
 AI agents ─────┘ (HTTP/3)   (tunnel)   │                  ├─ rooms: one engine per person ──▶ IMAP, │
   (MCP)                                │                  │         own encrypted SQLite     Graph… │
                                        │                  └─ replica: WAL frames every few seconds  │
                                        └──────┬───────────────────────┬──────────────────┬──────────┘
                                               ▼                       ▼                  ▼
                                      Aurora DSQL (accounts)   S3 (mailboxes)      KMS (wraps keys)
```

## Why it is built this way

- **One engine and one SQLite database per person.** Reads are answered from a local file in well under a
  millisecond, people are isolated from each other by construction, and the engine is the one the desktop app has
  always used. A shared relational database would put a network round trip and other people's rows between a key
  press and its answer.
- **Object storage is the source of truth, the disk is a cache.** Each database's write-ahead log is shipped to S3,
  what a person did within seconds and what syncing would bring again within two minutes, so a server can be thrown
  away: the next one restores each mailbox when it is needed. There is no volume to move. For more people take a larger
  machine: the server does not send anybody to the cell that has their mailbox yet, so there can be only one.
- **Accounts live in Aurora DSQL**: serverless, in three zones, PostgreSQL on the wire (a self-hosted Envelope uses
  plain PostgreSQL). It is asked at sign-in and when a mailbox opens, never on the path of reading mail.
- **Every mailbox has a key of its own**, made by KMS and bound to the person's id. The database (SQLCipher), its
  replica and the credentials in it are unreadable without it; deleting the wrapped key deletes every copy.
- **Rust from the socket to the disk** on Graviton: no garbage collector, a few megabytes for a mailbox at rest.
- **No open ports.** The server dials out to Cloudflare; its security group lets nothing in.

## Crates

| Crate | What it does |
| --- | --- |
| `envelope-cloud` | What the crates below agree on: who a request is from and what it may do (`Who`, `Grant`, `Scopes`), the people (`Directory`), and how a mailbox is reached (`Mailboxes`). Also how files come in and go out |
| `envelope-net` | Outgoing connections: shared HTTP clients and TLS, and on a server the guard that keeps mail, calendar and feed addresses people type in away from private networks |
| `envelope-core` | The engine. `Engine::start_with(Options, sink)` runs one for somebody elsewhere: keyed database, sealed secrets, their time zone, no access to files outside its own |
| `envelope-api` | The engine's commands by name (`call(engine, "threads", args)`), as the interface calls them on every device |
| `envelope-model` | What the server and its apps say to each other: accounts, mail, events, errors, and which commands only read. The app for Linux needs no more of the engine than this |
| `envelope-replica` | Continuous replication of SQLite databases to object storage, and restore |
| `envelope-accounts` | People, sign-in, passkeys, devices, OAuth clients, grants and tokens, in PostgreSQL or Aurora DSQL |
| `envelope-rooms` | The mailboxes: one engine per person, its events, files, push and replica |
| `envelope-mcp` | The MCP server: tools over an engine, by scope |
| `envelope-reader` | The text of PDF, Word, Excel, PowerPoint and OpenDocument files for agents, read in a process of its own with little memory and time |
| `envelope-server` | The service: configuration, the web app, and the routes of the crates above |
| `envelope-client` | The desktop app's side: sign-in through the browser, calls, events, files |

## The engine on a server

```rust
pub struct Options {
    pub paths: Paths,                 // data: the person's directory; cache: theirs too
    pub db: DbOptions,                // key, cache size, readers, who checkpoints
    pub secrets: SecretsAt,           // Keyring | Sealed([u8; 32])
    pub hosted: bool,
    pub time_zone: Option<Tz>,        // None: the computer's
}
pub struct DbOptions {
    pub key: Option<DbKey>,           // 32 bytes, SQLCipher raw key
    pub cache_kib: u32,               // per connection (desktop 32768, server 2048)
    pub mmap_bytes: u64,              // desktop 256 MiB, server 0
    pub max_readers: usize,           // desktop 6, server 3
    pub checkpoint: Checkpoint,       // Auto | Replicator (never by itself, not on close either)
}
impl Engine {
    pub fn start(paths: Paths, events: impl EventSink) -> Result<Engine>;        // for tests and examples: files readable, any address
    pub fn start_with(options: Options, events: impl EventSink) -> Result<Engine>;
    pub fn is_hosted(&self) -> bool;
    pub fn time_zone(&self) -> Tz;
    pub fn set_time_zone(&self, tz: Tz) -> Result<()>;                            // kept in the database
    /// The file behind a path the interface sent. Hosted: only `upload:<id>/<name>`, inside `files_dir()`.
    pub fn local_file(&self, path: &str) -> Result<PathBuf>;
    pub fn files_dir(&self) -> PathBuf;                                           // cache/files
    /// Google or Microsoft sign-in with somebody else receiving the answer (a web page).
    pub fn begin_sign_in(&self, provider: Provider, redirect_uri: &str, hint: Option<&str>) -> Result<SignIn>;
    pub async fn finish_sign_in(&self, sign_in: SignIn, code: &str) -> Result<Account>;
    pub fn log_agent(&self, entry: &AgentEntry) -> Result<()>;
    pub fn agent_log(&self, grant: Option<&str>, limit: i64) -> Result<Vec<AgentEntry>>;
    pub async fn close(&self);                                                    // shutdown, and waits for its tasks
}
```

Nothing in a process may be shared between engines by account id: ids start at 1 in every database.

## HTTP

Everything is under one origin. JSON is camelCase. The web app authenticates with the `__Host-envelope` cookie
(HttpOnly, Secure, SameSite=Lax) and every unsafe request must be same-origin (`Sec-Fetch-Site`, else `Origin`);
apps send `Authorization: Bearer`. Errors at this level are `{"message","kind"}` with a 4xx or 5xx status.

| Route | |
| --- | --- |
| `GET /api/session` | `CloudSession` of `src/lib/api/types.ts`, or 401 |
| `GET /api/session/methods` | `SignInMethods`: how to sign in here |
| `GET /api/session/fresh` | 204 for whoever signed in a moment ago, else 403 ("Signing in again", below): asked before going to a page that needs it |
| `POST /api/session/sign-out` | |
| `GET /auth/{google\|microsoft}/start?next=&invite=` · `GET /auth/{…}/callback` | Signs in to Envelope with OpenID Connect |
| `POST /api/passkeys/{sign-up\|sign-in\|add}/{start\|finish}` | start → `{id, options}`; finish `{id, credential}` |
| `POST /api/recovery` → `{code}` · `POST /api/recovery/sign-in` `{code}` | A code to write down, for when every passkey is lost; a new one replaces it |
| `GET /api/passkeys` · `DELETE /api/passkeys/{id}` · `PATCH` `{name}` | |
| `GET /api/identities` · `DELETE /api/identities/{id}` | The Google and Microsoft accounts a person signs in to Envelope with |
| `GET /api/devices` · `DELETE /api/devices/{id}` | Browsers and apps signed in |
| `GET /api/agents` · `DELETE /api/agents/{id}` · `GET /api/agents/log?agent=&limit=` | Agents connected, and what they did |
| `POST /api/agents/tokens` `{name,scopes,accounts,expiresInDays}` | A token for agents without OAuth, shown once |
| `POST /api/connect/{google\|microsoft}` `{hint, mailbox?}` → `{url}` · `GET /connect/callback` | Adds a mail account; the page closes itself |
| `PATCH /api/account` `{name}` · `DELETE /api/account` `{confirm}` | |
| `GET /api/invites` · `POST /api/invites` → `{invite, link}` · `DELETE /api/invites/{id}` | Links that let one person in each, for whoever may invite others |
| `POST /api/call/{command}` body: arguments | `{"ok":…}` or `{"err":{"message","kind"}}`, status 200; `"download"` beside `ok` when a file was made. Spaces precede the JSON while a slow command runs |
| `POST /api/call` `{"calls":[{"id","command","args","key"?}]}` | One line of JSON each, `{"id","ok"\|"err"}`, as they finish. What changes something waits for the calls before it, and those after it wait for it |
| `POST /api/ai/run` `{task}` | Lines of JSON: `{"event":AiEvent}`…, then `{"ok"\|"err"}`; closing it cancels |
| `GET /api/events?tz=Europe/Istanbul` | Server-sent events, below |
| `POST /api/presence` `{stream,focused}` | That a window is in front, which keeps notifications back: said again every minute, and when it no longer is. 404 when its stream has ended |
| `POST /api/files?name=` body: bytes | `{path:"upload:<id>/<name>", filename, mimeType, size}`, kept a day |
| `GET /api/files/{id}/{name}` | A file a command made |
| `GET /api/attachments/{id}?download=1` · `GET /api/inline/{message}/{cid}` | |
| `GET /api/push/key` · `POST /api/push` (PushSubscription) · `DELETE /api/push` `{endpoint}` | Web push |
| `/oauth/authorize` (page) · `GET /api/oauth/request?…` · `POST /api/oauth/decision` · `POST /oauth/token` · `/oauth/register` · `/oauth/revoke` | The authorization server for agents and Envelope's own apps |
| `/.well-known/oauth-authorization-server` · `/.well-known/oauth-protected-resource[/mcp]` | |
| `/mcp` | MCP, Streamable HTTP |
| `GET /mcp/files/{key}/{name}` · `PUT\|POST /mcp/files/{key}/{name}` body: bytes | A file for an agent's computer · one from it into a draft: `{result,bytes,draft,version,attachments}`. The key is the only credential: tools give it out for one attachment, message or draft, it is good for 15 minutes, and its grant is asked each time. Errors are `{"error"}` |
| `/healthz` · `/readyz` · `/privacy` · `/terms` · `/changelog` | |

Types are those of `src/lib/api/types.ts` (`CloudDevice`, `Agent`, `Passkey`…); times are unix milliseconds.

Commands are those of the desktop app with the same names and arguments. Paths in arguments are `upload:<id>/<name>`
for files sent before, and `download:<name>` where a command writes one.

### Asked twice

A browser sends a request again by itself when a connection ends before the answer, and nobody can tell from outside
whether the first one was carried out. So every call that changes something carries an id of its own, made anew for each
thing the person does: the header `Idempotency-Key` on `POST /api/call/{command}`, `"key"` beside `"id"` in a batch. For
ten minutes a room answers the same key of the same sign-in with the first answer, waiting for it when it is still at
work, and runs nothing twice. Whoever has not heard an answer may therefore ask again with the same key. `send` keeps the
key with the message in the outbox, in the same transaction: it holds across a restart too. Calls without a key run each
time they arrive.

### Written in two places

`save_draft` and `send` say in the draft which device writes it (`writer`, a name it made up for itself) and which
version it started from (`seen`, the draft's `updatedAt`). When somebody else wrote in the draft since then, that stays
as it is, and what was sent becomes a draft of its own: the answer has another id. Whoever saves somebody else's words
unchanged leaves them theirs. Without the two, a draft is written over. Where it is open meanwhile, `draftChanged` says
so, and the new words show, unless there are some that are not saved yet.

### Events

`GET /api/events` starts with `event: hello` `{"epoch","seq","stream","resumed","version"}`, then `event: engine` for
each `EngineEvent` and `event: setting` `{"key","value","from"}`, each with `id: <epoch>.<seq>`. A client that comes
back with `Last-Event-ID` gets what it missed, or `event: reset` when that is gone: everything it holds may be stale. A
comment every 20 seconds keeps the connection open. `event: bye` says that this sign-in answers no more: a browser is
signed out, an app renews its token and comes back, and is signed out only when that is refused.

While the stream is connected and nothing came for a list or conversation, what a client holds of it is current. That
is what lets the interface answer from its own cache, at once and offline, and still never show something stale for long.

### Tokens

Agents and Envelope's own apps get an access token for an hour and a refresh token that changes with every use. A
replaced refresh token stays good until one of the two tokens that replaced it was used for the first time: a laptop
whose lid closed before the answer came asks again hours later and is still signed in. After that first use there is
a minute for programs that share one token and race; whoever comes later with it has stolen it or was stolen from, and
the grant ends. An app keeps a new pair before it uses it, and being offline never signs it out: only `invalid_grant`
does. Envelope's app names its computer once, as `device_name` beside the authorization code, not in every request.

Who a token or cookie belongs to is remembered for some minutes in the process that answers, and forgotten there at
once when it is taken back.

### Signing in again

What outlives a session needs a browser that signed in less than fifteen minutes ago: a new recovery code, another
passkey or taking one away, connecting or removing Google or Microsoft, a token made by hand, letting an agent in, and
deleting the account. Anything else than such a browser gets 403 with `"kind": "signInAgain"`, and the app asks for the
passkey and sends the request once more. A computer left open for a moment gives nobody a way in that stays.

## Scopes

`mail.read`, `mail.modify` (flags, labels, moves, snooze; never deletes for good), `mail.draft`, `mail.send`,
`calendar.read`, `calendar.write`, `contacts.read`, `contacts.write`, `tasks.read`, `tasks.write`; `app` for Envelope's
own apps, which only the first-party client `envelope-desktop` can be given. `offline_access` is listed, too, because
some programs want to see it before they ask to stay signed in; it allows nothing, and every client can stay.

`mail.send` is needed for everything that reaches somebody else: mail, invitations with their updates and
cancellations, and answers to invitations. What an agent sends waits a minute in the outbox, where it can be stopped, and
counts against a limit per hour. Google, Microsoft and Exchange send the invitations of their calendars themselves, at
once.

A client is told to ask for reading first. The tools of the other scopes are listed all the same, with a word about it:
calling one opens the page again on which the person allows it, and what they had chosen before, also the mail accounts,
is chosen there again. A token made by hand can't be given more, and lists only what it may do.

Removing an agent ends its tokens at once, and what it wrote that still waits to be sent becomes a draft again. So it
does when an agent gives its access back, when a code or a refresh token of it is used twice, and when it has to make room
for a newer one (200 at most). The database keeps in mind whose mail is still to be stopped (`ended_agents`), through a
crash or a new version of the server. What an agent planned still goes out after its access has run out by time: it was
allowed to, and it stands in the outbox.

A grant may be limited to some mail accounts. They are named by number, so a number that has left an engine (a mail
account, a message in the outbox) is never given to something else later.

Mail is written by strangers, and an agent reading it may be told things by it. So sending is a scope of its own that no
client gets without the person choosing it, drafting and sending are separate tools, a send names its recipients, and
everything an agent did is listed in Settings.

## One person's share

Everybody on a machine shares its memory, processor and disk, and a mail or a server somebody connects can be made to
use them up. So nothing a person, a sender or a server hands in is taken whole without a limit: how large a mailbox's
database gets, how much one request asks for or brings, how many days of a repeating event are counted out, how far
something unpacks, how long an answer may run. Where a limit is met, that one request fails with a sentence for the
person; nobody else notices. A limit counts bytes, not things, wherever things differ in size.

## What a machine carries

Measured with `scripts/load` on 25 December 2026, with the release that went live at 23:30, on two Graviton5 cores and
with 3,350 MiB of memory, as on a `t9g.medium`. The rush and the crashes below were repeated with the release of
23:46. Mail servers, S3 (answering as slowly as the real one) and PostgreSQL in place of DSQL were stand-ins on the
same computer, whose disk others kept busy, so the times are rather too long than too short. What the internet takes
comes on top.

| | |
| --- | --- |
| Memory of a mailbox at rest | 0.6 MiB, whatever its size (2,000 open: 1,265 MiB); 0.8 MiB with a device connected |
| … on a normal morning: 1,000 people connected, 200 of them clicking every ten seconds | 1.8 MiB (1,820 MiB) |
| Processor on that morning | 0.05 of one core |
| Listing, reading, archiving | median 1 to 7 ms, 95 of 100 within 0.08 s |
| Searching | median 12 ms, 95 of 100 within 0.11 s |
| New mail until the device has it | median 0.3 s, 95 of 100 within 0.4 s |
| First mail after an account was added | median 0.3 s; 3 s while 100 people do so within a minute |
| A sleeping mailbox opens (measured with a build of 22:58) | from the disk in 0.1 to 0.2 s; from S3 in 0.3 s with 500 messages, 1.9 s with 20,000, 2.8 s with 50,000 |
| Stopping with 1,000 mailboxes open, with 2,000 | 8 s, 12 to 30 s; what S3 does not take in time stays on the disk and follows after the start |

**Memory runs out first**, long before the processor. One `t9g.medium` is right for 1,000 people, counting everybody
who was there in the last 30 days, because their mail keeps arriving; by the numbers above 1,300 would fit on a normal
morning. From 70 % of its memory on the server lets mailboxes rest, from 75 % on it closes those without a device, and
from 85 % on whoever is not in yet is asked to come back in half a minute. 2,000 people who all opened the app within
the same seconds took it to 3,030 MiB at most in four tries; it stayed up each time and turned nobody away, but half
of them waited longer than 5 s for their mail. That needs `MIMALLOC_ALLOW_THP=0`
(`infra/machine/units/envelope-server.service`): with huge pages the same rush ended the server.

**A person costs about $0.09 a month** with 1,000 people on a machine, 45 minutes of use with a click every ten
seconds, 40 new mails a day and 10,000 messages: $0.035 for the machine, $0.03 for writing to S3 (some 170 requests a
day), $0.02 for traffic (the first 100 GB a month are free) and $0.004 for the space. A mailbox at rest sends nothing
to S3: none of 500 did in five minutes, in which each had synced once. The accounts' database adds $0.001 for somebody
who is connected day and night, and the first 800 of those are free.

**Nothing is lost.** `load crash` killed the server 46 times in the middle of work, in turn with its disk and with an
empty one in its place. Every change that was confirmed to a device was there again, with an empty disk all but those
of the last second before the end. Of 2,630 mails none went out twice, of 2,184 that were cancelled none went out at
all, and where the server could not know whether a mail had gone out, its sender was told so. No database was damaged,
and nobody was signed out.

## Files of a hosted engine

Paths from a client never reach the file system as they are. `Engine::local_file` turns `upload:<id>/<name>` into a file
of that person's `files_dir()` and refuses everything else. Files that drafts or the outbox refer to are kept in the
database too (`uploads`), so that they move with the mailbox; the rest is deleted after a day.

## Leaving

`DELETE /api/account` ends the person first: in one transaction their sessions, tokens, passkeys and the wrapped key of
their mailbox are gone, and without that key nobody can read a copy of it. Only the backups of the accounts still hold
the wrapped key, for 30 days at most, as `/privacy` says. Then the mailbox is erased from the disk and the store and the
last row from the database. Whatever a crash leaves of that is done at the next start, or within a few minutes.
Whoever runs the server can do the same for somebody, beside it: `envelope-server people` lists the accounts, and
`envelope-server remove <id>` deletes one.

## Inviting others

`ENVELOPE_INVITES` has codes that anybody may use, any number of times. Beside that, whoever runs the server can let
somebody invite others: `envelope-server may-invite <id> yes`. They find "Invite someone" in their settings, make links
there that let one person in each within 14 days, and see who has come with them. `no` takes that back, together with the
links that nobody has used yet. Of a link the database has only the hash of its code.

## Configuration

| Variable | |
| --- | --- |
| `ENVELOPE_PUBLIC_URL` | `https://envelope.example.com` |
| `ENVELOPE_LISTEN` | `127.0.0.1:8080`; systemd's socket when it hands one over |
| `ENVELOPE_DATA_DIR` | Mailboxes on this machine |
| `ENVELOPE_WEB_DIR` | The built web app |
| `ENVELOPE_DATABASE` | `dsql://<endpoint>` or `postgres://…` |
| `ENVELOPE_STORE` | `s3://bucket/prefix` or `file:///…` |
| `ENVELOPE_KEYS` | `kms:<key arn>` or `file:<path>`, a file with 32 random bytes in base64 |
| `ENVELOPE_CELL` | This machine's cell |
| `ENVELOPE_SIGN_UPS` | `open`, `invite` (the default) or `closed`; `ENVELOPE_INVITES`: codes for anybody, comma separated ("Inviting others", above) |
| `ENVELOPE_GOOGLE_CLIENT_ID`, `_SECRET` · `ENVELOPE_MICROSOFT_CLIENT_ID`, `_SECRET` | Web clients; sign-in with a provider shows once it has one |
| `ENVELOPE_VAPID_PRIVATE_KEY` | Web push |
| `ENVELOPE_APPLE_PUSH_KEY` | Notifications on iPhones and iPads: `team:name:key`, a key of Apple's for its push service. Only who signs the app can have one |
| `ENVELOPE_BEHIND_CLOUDFLARE` | `1`: requests come through Cloudflare, whose headers say who asks |
| `ENVELOPE_REACH_ANYWHERE` | `1`, for development and a server at home: mail servers in private networks may be reached, also without encryption, and an AI that runs there |
| `ENVELOPE_OPERATOR`, `ENVELOPE_CONTACT`, `ENVELOPE_PLACE` | Who runs the server, how to reach them and where it is, for `/privacy` and `/terms` |
| `ENVELOPE_LOG` | `info` (the default). At `debug`, pieces of mail can end up in the log |

Each can be given as a file, with `_FILE` after its name (systemd credentials).
