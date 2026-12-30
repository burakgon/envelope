# How Envelope works

A tour of the moving parts, for anyone who wants to change them. The [README](../README.md#how-it-works) lists the crates; this document follows a message from the server to the screen and back.

## One engine, one interface

Envelope has two halves. The Rust half, the engine, owns everything that talks to mail servers and keeps the mailbox; the Svelte half owns the screen. The engine runs [on a server](#on-a-server), one for each person, and the interface on their devices: in a browser, or on Linux in a [Tauri 2](https://tauri.app) app, rendered by WebKitGTK. AI agents ask that same engine.

```
  Svelte 5 interface ──── call("threads", …) ────▶ envelope-api ────▶ envelope-core::Engine
         ▲              HTTP, on Linux by the app                              │
         └───────────────────── events (EngineEvent) ◀─────────────────────────┘
```

- **Commands** have names, and `envelope-api` has the list (`commands.rs`): it unpacks the arguments the interface sent, calls the engine, and turns errors into messages people can read (`CallError`). The app for Linux passes `call` on to the server without looking into it, and has commands of its own only for what needs a desktop: windows, the tray, files (`src-tauri/src/commands.rs`).
- **Events** flow the other way. When sync stores mail, the engine emits `MailChanged`, `NewMail`, `CalendarChanged`, `ContactsChanged` and friends; the interface reloads only what changed.
- `src/lib/api` is the typed boundary. `engine.ts` has the engine's commands. `web.ts` brings them from a browser to the server, `tauri.ts` through the app for Linux; `shell.ts` has what only that app can do. `mock.ts` is a complete stand-in with demo data, which is how [the live demo](https://burakgon.github.io/envelope/) and `bun run demo` run without a backend. A new command goes into `envelope-api`, `engine.ts` and `mock.ts`; the tests of `envelope-api` hold its list against `engine.ts`.

## Storage

Everything the interface shows comes from one SQLite database per person (`envelope.db` in their directory on the server), opened in WAL mode with one writer and a small pool of readers, so reads never wait for sync.

- **Mail:** `accounts`, `folders`, `messages`, `message_folders` (a message can sit in several folders, as with Gmail labels), `threads` and `thread_folders`. Thread rows keep precomputed aggregates (unread count, participants, last date, category), so a message list is one indexed query, even with hundreds of thousands of messages.
- **Bodies** are compressed with zstd and indexed for full-text search with FTS5.
- **Calendars, contacts and tasks** have their own tables (`calendars`, `events`, `address_books`, `contacts`, `task_lists`, `tasks`); OpenPGP keys and per-message encryption state live in `crypto.sql`, S/MIME certificates in `smime.sql`, VIP senders in `vips.sql`.
- **Schema changes** go in `db/mod.rs`: a list of migrations by version, and a list of columns added to existing tables (checked before they are added).

Attachments and inline pictures are fetched on demand, cached on disk, and served to the interface under `/api/attachments` and `/api/inline`. In the app for Linux the pages ask `att://` (`src-tauri/src/protocol.rs`), which gets them there and keeps a copy for a while.

## Sync

Each account runs its own worker (`sync::run_account`), chosen by kind:

| Kind | Mail | Notes |
| --- | --- | --- |
| IMAP (including Gmail) | `sync/imap.rs` over `envelope-imap` | IDLE for push, CONDSTORE/QRESYNC for cheap resyncs, Gmail labels and thread ids when available. A server that lets nobody stay (Yahoo ends every connection after five minutes) is visited every quarter of an hour, and at once when the person looks at Envelope or changes something |
| Microsoft 365 / Outlook.com | `sync/graph.rs` over `envelope-graph` | Delta queries per folder |
| Exchange (on-premises) | `sync/ews.rs` over `envelope-ews` | `SyncFolderItems`, with streaming notifications for push |

Calendars (`sync/calendar.rs`: CalDAV, Google, Graph, EWS), contacts (`sync/contacts.rs`: CardDAV, Google People, Graph, EWS), tasks (`sync/tasks/`: one `TaskService` per kind of server — CalDAV, Google Tasks, Microsoft To Do, EWS; `db/blocks.rs` has the times of tasks whose service keeps only the day, and gives Google's tasks the time of their event in Google Calendar) and subscribed calendars (`sync/subscriptions.rs`) sync alongside. CalDAV and CardDAV servers are signed in to with the user name and password of the mail or, where they have others (Infomaniak), with their own; one that refuses is asked less and less often while the interface asks for a new password (`sync/dav.rs`). The outbox (`sync/outbox.rs`) sends queued mail when its undo delay or scheduled time has passed. A housekeeping loop brings snoozed conversations back and raises follow-up reminders.

New mail runs through the user's rules (`rules.rs`) before anything is notified; replies in muted conversations skip the inbox there too. Each account then decides what notifies — all new mail, people only, VIPs only (`vip.rs`) or nothing — before the shell shows it.

A few views are queries over what is already stored rather than synced data of their own: the VIPs mailbox and `is:vip` (`vip.rs`), the senders of list mail under Newsletters (`subscriptions.rs`), and the birthdays of the address books for the calendar (`birthdays.rs`). The app for Linux talks to the server of the account, and besides that only asks GitHub once a day whether there is a newer release ([below](#the-app-for-linux)), which can be turned off.

## Nothing waits

Every action — archive, move, flag, delete, snooze — changes the database at once and records a **pending operation** for the account's worker to carry out at the mail server. Contacts and tasks work the same way with a per-row `local_state` (created, changed, deleted), keeping the server's copy so that fields Envelope does not edit survive the round trip. The interface does the same one step earlier: it shows the change at once, and sends it to the engine behind that ([Events](#on-a-server)).

Actions return an **undo token** with the previous state. Undoing within a few seconds simply cancels the operation before it reaches the mail server; later, it is reverted with a new operation.

Changes to the folder tree — creating, renaming, moving and deleting folders, labels and Outlook categories (`folders.rs`) — are the exception: they go to the mail server at once and are applied in the database when it agrees. Queued operations name folders by their server path or id, Microsoft and Exchange choose the ids of new folders, and a refusal (a name already taken, a folder that cannot hold others) must reach the person who asked. While the change runs, the account's folder listing waits (a per-account lock), and the worker lists the folders again afterwards. Emptying Trash or Spam, colors and marking a folder read don't wait.

## Showing mail safely

Mail is hostile input, and the page that shows it can read all of a person's mail and send as them. Four things keep a message from running a script there, each of them by itself (`src/lib/utils/html.ts`):

1. DOMPurify, held to short lists of the elements and attributes mail may consist of.
2. A second pass over the parsed message by rules of our own, which also settles where links go and what is loaded. From then on the message is a tree of elements that is never written out and read again.
3. The Content Security Policy of the frame it is shown in (`default-src 'none'`). The frame starts as an empty page of ours, and the message is put into it when that policy already holds.
4. The frame's sandbox, which allows no scripts where Envelope's own listeners work without. In WebKit they don't, so there, and on the desktop, it is the other three.

In a browser the server's policy also demands Trusted Types (`src/lib/utils/trusted.ts`): text that reaches the app's own page as HTML by mistake is cleaned first, and the address of a script is refused.

Remote content is blocked until the user allows it, and tracking pixels are removed. The styles of a message are read by the browser and gone over before they apply (`src/lib/utils/mailcss.ts`): once pictures are on, none may be loaded depending on what the message says, on what is quoted in it, or on what the reader does. Links open in the browser; `mailto:` and `webcal:` links stay in Envelope.

`bun run test:hostile` shows some hundreds of hostile messages with the real components in Chromium and WebKit, and again with each of the four taken away and with each of them alone.

## Secrets

Passwords, OAuth tokens, AI API keys, OpenPGP secret keys and S/MIME private keys are in the person's own database, each sealed with a key made from the person's (`secrets/sealed.rs`). The desktop app has one secret, its sign-in at the server. It goes to the system keyring, on Linux through [oo7](https://github.com/bilelmoussaoui/oo7), and only when there is none there to a file readable by the user alone. On a Mac it goes to the keychain, and nowhere else. Decrypted OpenPGP and S/MIME messages stay in memory unless the user asks for them to be kept for search (see [ENCRYPTION.md](ENCRYPTION.md)).

## The app for Linux

`src-tauri` has the windows, the tray, files, links and notifications, and `envelope-client` its way to the server: the sign-in, calls, events and what is kept for the times without a connection. With the engine they share only `envelope-model`, the words both sides use, so nothing of the engine is compiled for the app.

It is released as one file, an AppImage, that nobody installs. What a package would do, it does itself:

- **The menu** (`linux/appimage.rs`): at each start it makes sure that its entry and icons are in the person's own data folder and point to where the file is now. Unless a package or another program has put Envelope there already.
- **Newer versions** (`updates.rs`): soon after the start and then every hour it reads `latest.json` of the latest release on GitHub, downloads the new file beside itself, checks it, has it say its version and renames it into its own place. A release is signed with [minisign](https://jedisct1.github.io/minisign/), and the version is part of what is signed, so neither a stranger's program nor an older Envelope is taken. In a folder it may not write to, Envelope only says that there is a newer version, and over a connection that is paid by what goes over it, it waits for a click.
- **Changing over**: the new version starts by itself where nobody would notice: with Envelope in the tray, or in front of a person who has left (no key and no pointer for half an hour, or the screen is locked, `linux/away.rs`). With another window in front it waits, because on Wayland a window that comes takes the focus, and what the person types would go to it. A click changes over at once. What the window showed and what was being written goes to the next Envelope in `again.json`.
- **A version that does not run** (`updates/trial.rs`): the file of the one before stays beside the new one until that has been there for ten seconds with its interface. The process that starts it waits for this. If the new one ends before, it is started once more, and then the one before is back in its place. It does not take that version by itself again, only the next one, or this one when the person asks for it.

`.github/workflows/release.yml` builds, signs and drafts a release, and `scripts/update-e2e.mjs` has an AppImage go through all of this.

## The app for macOS

It is the same program. What a system does in its own way is in `src-tauri/src/mac` and `src-tauri/src/linux`, and the rest calls either of them `system`. On a Mac:

- **The sign-in** is in the keychain, where only an Envelope signed by the same people gets it without asking (`envelope-client`, `keyring/keychain.rs`).
- **The window** has the three lights of the system over the interface, whose strip at the top leaves them their place (`window.rs`, `src/look/roof.ts`), and what can be done stands in the menu at the top as well, in the language of the interface (`menu.rs`). A key goes to the page first and only then to the menu.
- **Files from mail** are marked as having come from outside, so that macOS looks at a program among them before it lets anybody open it (`envelope-client`, `origin.rs`).
- **Its place**: opened in the disk image it came in, or from Downloads, where macOS runs a copy of it that nobody can replace, it offers to move to the Applications folder and goes on from there (`moving.rs`, `place.rs`).
- **Newer versions** come as on Linux, by the same rules and signed with the same key. `latest.json` names the archive of the app under `macos`; at its top are size and signature of the AppImage, where Envelopes up to 0.10 look for them. The new `Envelope.app` and the one that runs change places at once, and the one before waits beside it, hidden, until the new one has shown that it runs. Whether it does is seen by the program of the one before, in a process that is no app (`updates.rs`, `watcher`): with an app, its icons would stay for as long, and a click in the Dock would go to it. In a folder that somebody else owns, Envelope only says that there is a newer version.

The oldest macOS is 13.3 (`tauri.macos.conf.json`): the views of an app have the WebKit of the system, and an older one does not understand the regular expressions of the interface.

A release is one app for both kinds of processors, signed with a Developer ID and looked at by Apple (`scripts/release-mac.sh`). `scripts/mac-e2e.mjs` and `scripts/mac-update-e2e.mjs` use the app as a person does. macOS has no WebDriver for the views of an app, so a debug build answers what its page looks like (`driver.rs`), and `scripts/mac/hand.swift` has the pointer and the keys.

## On a server

[CLOUD.md](CLOUD.md) is the contract of Envelope Cloud: its routes, events, permissions and settings, and why it is built as it is. What to know before changing the engine or the interface:

- **One engine per person.** `Engine::start_with(Options)` runs one for somebody elsewhere: `hosted`, with an encrypted database (SQLCipher), sealed secrets, the person's time zone, and no way to files outside its own folder. Many of them share a process, so a hosted engine sleeps until something is due instead of looking every few seconds, and nothing in the process may be kept by account id: ids start at 1 in every database.
- **Rooms** (`envelope-rooms`). A room is an engine with what devices need around it: the events they may have missed, files, limits, push notifications. The server keeps the mailboxes of everybody who was there within the last month open, so that mail keeps coming in and scheduled mail goes out with no device on.
- **Commands** come to `POST /api/call/{command}`. AI servers in private networks and mail servers without encryption are refused there (`hosted.rs`). A path in an argument is never a path there: files are named `upload:…` and `download:…`.
- **Events** go to each device as a stream, numbered, so that one that was away for a moment gets what it missed. `src/lib/api/cache.ts` builds on that: while the stream is connected and said nothing about a list, what the device holds of it is current. So lists and conversations show at once and without a network, and are asked for again when they may have changed. Changes to mail lie over the answers until the server has made them; without a network they wait on the device, in their order.
- **Copies** (`envelope-replica`). What is written to a database is copied to object storage: what a person did within seconds, what syncing would bring again within two minutes. The store is the truth and the server's disk a cache, so any machine can go on with a mailbox. Files are not copied, only those a draft needs, which are in the database: attachments that were fetched are plain files on the disk, up to 512 MB of them for a person, and nothing but the disk's own encryption covers them. The replicator reads SQLite's write-ahead log, which is why nothing else may checkpoint a hosted database (`Checkpoint::Replicator`).
- **Accounts** (`envelope-accounts`). People, passkeys, sessions, and what agents were allowed, in PostgreSQL. It answers who a request is from (`Who`) and remembers that for some minutes, so reading mail does not wait for it. It also keeps each person's key, wrapped by a key service; `envelope-rooms` makes one key for the database and one for the secrets of it (`keys.rs`).
- **Agents** (`envelope-mcp`). Tools instead of commands, over the same engine: mail as text, with what its sender hid left out where that is recognized, few calls for one job, each tool behind its permission and held to the accounts the person chose. Calling one that is not allowed yet asks the person. Mail an agent sends waits a minute in the outbox, and becomes a draft again when the agent is removed meanwhile. Files don't go through the tools, which a model reads and writes: they give out addresses for them (`links.rs`), each a key to one thing for some minutes. [AGENTS.md](AGENTS.md) is for the people who use it.
- **Documents** (`envelope-reader`). An agent gets the text of attached PDF and office files. Strangers made them, so the server starts itself again for each (`read-document`): that process gets the one file, none of the server's settings or keys, 640 MB of memory and 12 seconds of processor time, and can write no file. The parsers are in Rust, without C. Words a person would not see are left out and counted.
- **The guard for connections** (`envelope-net`). Addresses of mail servers, calendars and pictures are typed by people or come in mail. A server connects to public addresses only, judged by the address a name leads to at the moment of connecting, redirects included. Every connection of the workspace is made by this crate, and `clippy.toml` refuses the others.

## Around the interface

`src-tauri` is windows around the same interface, with what a browser cannot do: the tray, notifications with buttons, files, `mailto:` links, starting with the computer. It has no engine and no mailbox. `envelope-client` signs it in through the browser (it is an OAuth client of the server, `envelope-desktop`), makes the interface's calls to the server and hears the events, also while no window is open (`cloud.rs`). What the interface keeps of the lists and conversations that were opened lies in the web view's storage, as in a browser, and goes when the person signs out.

`state.rs` holds what runs, `account.rs` signs in and out, and `here.rs` has what belongs to this computer rather than to the person: which server the account is on, the zoom, the widths of the panes. A mailbox that Envelope 0.6.1 or older left in the data directory is neither used nor deleted.

## The interface

State lives in Svelte 5 stores with runes under `src/lib/stores` (`mail`, `ui`, `calendar`, `contacts`, `compose`, …), which know nothing about how anything looks. What one sees is `src/look`: plain TypeScript that builds its own elements, because nearly all of it moves.

- **One clock.** Everything that moves is a spring (`kit/spring.ts`) that goes by one clock (`kit/clock.ts`). The clock stands still as long as nothing moves, and a movement that is interrupted goes on from where it is. With `?film` in the address the clock is led by hand, picture by picture: `scripts/tour.mjs` films the README's tour that way.
- **The surfaces** are drawn by the graphics card, on one canvas below the words and one above (`kit/liquid.ts`): a page, its flap and the row it belongs to are one shape that flows. Without a graphics card plain boxes take their place. Words are always elements of the page, for screen readers, search and selection.
- **What is real** (`real/`) turns what the stores hold into what is shown: letters, people, events, tasks. The same conversation is always the same object, so its row can go on moving while the server answers.
- **Two layouts.** `app.ts` has the window: places, list, page, day. On a phone `phone/` lays out the same list, page and calendar in its own way; `ui.phone` says which of them it is.
- **Speed.** Measured in WebKit, and worth keeping to: what has children doesn't change its size (a frame moves over a bed that keeps its own, `kit/bed.ts`), no listeners for the pointer are added while one works (`kit/ears.ts`), and a row has elements only while it is seen.
- **Strangers' words** never become part of the page as HTML. What people write is built anew out of elements of our own (`mail/plain.ts`), and a message with a layout of its own stays in a frame (`mail/MailFrame.svelte`, see [Showing mail safely](#showing-mail-safely)).

`keys.ts` has the keyboard shortcuts, and the search (`mail/find.ts`, `mail/leads.ts`) reaches every action.

It is built three times from the same source: for the desktop, for the web (`vite --mode web`) and as the demo; `__TARGET__` says which. `src/lib/cloud` has how a server is reached and what is kept on the device. Only the apps for Linux and macOS have `src/desktop` (the first page and signing in), and only the web app `src/web` (signing in, and the page that asks about an agent) and `src/service-worker.ts` (the app's own files without a network, and notifications).

## Testing

- `cargo nextest run --workspace` (or `cargo test --workspace`) runs unit tests and integration tests against mock servers (wiremock) and temporary databases. `bun run check:all` runs them with every other check there is, at once.
- `scripts/devserver/run.sh` starts a local Dovecot (IMAP, ManageSieve), an SMTP sink and Radicale (CalDAV/CardDAV) with seeded data; the `live_*` tests in `crates/envelope-core/tests` run against it with `ENVELOPE_TEST_IMAP=1`.
- `bun run check` type-checks the interface.
- `scripts/devserver/cloud.sh` runs the server on this computer, and `scripts/cloud-e2e.mjs` goes through it as a person and an agent would. [CONTRIBUTING.md](../CONTRIBUTING.md#the-server-and-the-web-app) lists the other tests of the server and the web app.
