<div align="center">

<img src="packaging/icons/envelope.svg" width="96" height="96" alt="Envelope logo">

# Envelope

**A fast, beautiful mail and calendar app for Linux, the browser and your phone.**

Gmail, Microsoft 365, Outlook.com, Exchange, iCloud, Yahoo, Fastmail and any IMAP server — with a real calendar, tasks,<br>
instant search, a keyboard-first workflow and optional AI that runs on the provider *you* choose.<br>
One account, and the same mailbox on every device.

[![CI](https://github.com/burakgon/envelope/actions/workflows/ci.yml/badge.svg)](https://github.com/burakgon/envelope/actions/workflows/ci.yml)
[![License: GPL v3](https://img.shields.io/badge/license-GPL--3.0--or--later-6d5efc)](LICENSE)
[![Made with Rust](https://img.shields.io/badge/core-Rust-dea584)](crates)
[![Svelte 5](https://img.shields.io/badge/ui-Svelte%205-ff3e00)](src)

[**Open Envelope**](https://envelope.bgnresearch.com) · [**Try the live demo**](https://burakgon.github.io/envelope/) · [Install](#install) · [Features](#features) · [Agents](#agents) · [Build from source](#build-from-source) · [Contributing](CONTRIBUTING.md)

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/inbox-dark.png">
  <img src="docs/screenshots/inbox-light.png" alt="Envelope showing a unified inbox with a conversation open" width="100%">
</picture>

</div>

## Why Envelope?

Desktop mail on Linux has long meant choosing between powerful-but-dated and pretty-but-slow. Envelope is an attempt at both: a native Rust engine that keeps your mail in a SQLite database, and a carefully designed interface on top of it. The engine runs on a server, which has the same mailbox ready for every device of yours, so none of them spends its battery on syncing. [What that means for your mail](#where-your-mail-is).

- **Instant.** What you opened before is on your device: it shows at once, online or offline, and is checked with the server behind it. The server answers from a database that is yours alone, with precomputed thread aggregates, so opening a folder, switching tabs and searching take it milliseconds. Every action is optimistic and queued, so the UI never waits for it.
- **Keyboard-first.** Gmail-style shortcuts (`j`/`k`, `e`, `#`, `r`, `c`, `g i` …), menus and dialogs that work from the keyboard, Space to read on, and a command palette (`Ctrl K`) that can do everything the mouse can.
- **A real calendar.** Day, work week, week, month and agenda views, drag to create, move and resize, recurring events with "this / following / all" edits, invitations with RSVP and conflict detection, a scheduling assistant, subscriptions and reminders — synced both ways with CalDAV, Google Calendar, Microsoft 365 and Exchange.
- **Tasks where your mail is.** Turn a message into a task with one key, type "call Maya tomorrow 3pm !" and get a due time and a star, and see what's due in your calendar — synced with Google Tasks, Microsoft To Do, Exchange and CalDAV.
- **On every device.** You add your mail accounts and calendars once, and have them in the app for Linux, in every browser and on your phone. What you scheduled goes out while they are all off.
- **Private by design.** No telemetry and no advertising. The server keeps a copy of your mail, encrypted with a key of your own. It has to be able to open that copy to do its work, so this is not end-to-end encryption ([what that means](#where-your-mail-is)), and you can [run the server yourself](#running-the-server-yourself). Remote images and trackers are blocked until you allow them, messages render in a locked-down sandbox, and OpenPGP encryption sets itself up with Autocrypt.
- **AI you control.** Summaries, smart replies, writing help, translation and "ask your inbox" — using OpenRouter, OpenAI, Anthropic, Google Gemini, Groq, Mistral or any OpenAI-compatible endpoint. Off until you turn it on, and your API keys are kept encrypted.
- **Agents with the rights you give them.** Claude, ChatGPT and others can work with your mailbox: read, sort, write drafts, look after the calendar. You tick what each one may do, sending is off unless you turn it on, and you see what it did. [More about agents](#agents).

<p align="center">
  <img src="docs/screenshots/tour.gif" alt="A quick tour: reading and archiving with the keyboard, the command palette, and planning a meeting around the guests' availability" width="100%">
</p>

## Where your mail is

You sign in to one Envelope account, with a passkey, Google or Microsoft. New accounts are by invitation for now. The service at [envelope.bgnresearch.com](https://envelope.bgnresearch.com) is run by [BGN Research](https://bgnresearch.com); write to envelope@bgnresearch.com about anything that concerns your account.

**On the server.** It does the work for all your devices. For that it keeps a copy of your mail, calendars, contacts and tasks, and the passwords or tokens of the accounts you add. It is all in a database of your own, encrypted with a key of your own, and that key is kept wrapped by a key service (AWS KMS). The server unwraps it and opens your mailbox to sync, to search, to send, and to answer you and your agents. Attachments you opened lately and files you attach lie beside the database for a while, on a disk that is encrypted as a whole but not with your key. So **this is not end-to-end encryption**: the server can read your mail, and so could whoever runs it. The encryption is for when a disk or a copy gets into the wrong hands, and it keeps one person's mailbox apart from another's. If you would rather not have this, [run the server yourself](#running-the-server-yourself). [The privacy page](https://envelope.bgnresearch.com/privacy) says what is kept, for how long, and who else is involved.

**On your devices.** A device of your own keeps the lists and conversations you opened, so that Envelope starts at once. Without a connection you can read those, sort them and write drafts; searching, sending and changing the calendar have to wait. The app for Linux always keeps them. A browser does if you say when you sign in that the device is yours, and otherwise keeps nothing. Signing out deletes what was kept.

## Features

<table>
<tr>
<td width="50%"><img src="docs/screenshots/calendar-week.png" alt="Week view of the calendar"></td>
<td width="50%"><img src="docs/screenshots/calendar-month.png" alt="Month view of the calendar in dark mode"></td>
</tr>
<tr>
<td width="50%"><img src="docs/screenshots/tasks.png" alt="Tasks due today, with one open beside them: its subtasks and the e-mail it was made from"></td>
<td width="50%"><img src="docs/screenshots/tasks-upcoming.png" alt="Upcoming tasks in dark mode, with quick add turning &quot;friday 10am !&quot; into a due time and a star"></td>
</tr>
<tr>
<td width="50%"><img src="docs/screenshots/scheduling.png" alt="The event editor showing when the guests are busy, with a button for the next time everyone is free"></td>
<td width="50%"><img src="docs/screenshots/encryption.png" alt="OpenPGP keys and encryption preferences in dark mode"></td>
</tr>
<tr>
<td width="50%"><img src="docs/screenshots/ai-summary.png" alt="AI summary with suggested replies"></td>
<td width="50%"><img src="docs/screenshots/ai-ask.png" alt="Asking a question about your mail with cited sources"></td>
</tr>
<tr>
<td width="50%"><img src="docs/screenshots/compose.png" alt="Composer with recipient autocomplete"></td>
<td width="50%"><img src="docs/screenshots/invite.png" alt="An invitation card with RSVP and conflict check"></td>
</tr>
<tr>
<td width="50%"><img src="docs/screenshots/contacts.png" alt="Contacts with a contact card and recent conversations"></td>
<td width="50%"><img src="docs/screenshots/palette.png" alt="The command palette in dark mode"></td>
</tr>
</table>

### Mail
- **Unified inbox** across all accounts, plus per-account folders and Gmail labels (with colors), drag and drop to move or label. Create, rename, nest, recolor and delete folders and labels (Outlook categories too), and empty Trash and Spam.
- **Shared mailboxes** at Microsoft 365, such as `info@`, open with your own account and are read, sorted and answered like it. **Aliases** at Gmail and Microsoft 365 are there to write from by themselves.
- **Conversations** threaded the way you expect, with quoted text and signatures folded away — or every message on a row of its own, if you prefer.
- **Your layout:** the reading pane on the right, below the list or off, lists sorted newest first, oldest first or by sender (each folder keeping its own order), and conversations and messages being written in windows of their own.
- **Split inbox**: *People*, *Newsletters* and *Notifications* tabs, computed by Envelope itself.
- **Subscriptions**: every newsletter and mailing list in one list — unsubscribe, archive what they left in the inbox, or delete it all, sender by sender.
- **VIPs**: the people who matter most get a mailbox of their own, a crown on their messages, `is:vip` in search, and can be the only mail that notifies.
- **Instant full-text search** (SQLite FTS5) with operators — `from:`, `to:`, `subject:`, `has:attachment`, `is:unread`, `before:`, `after:` … — and natural-language search through AI if enabled. Search options write the query for you, `from:` and `to:` suggest people, recent searches are a keystroke away, and **saved searches** sit in the sidebar.
- **Composer** with rich text (colors, sizes, alignment, inline pictures), attachments (drag and drop or paste), recipient autocomplete, spell checking, multiple identities and rich signatures, **templates**, **undo send**, **scheduled send** (with an outbox to review, send now or edit), forward as attachment, and drafts that sync to the server and open for editing on any device. It asks before sending to an address that looks wrong, or without the attachment the text mentions.
- **Snooze**, star, archive, **mute**, report spam and *not spam*, **block senders**, bulk actions and **undo** for everything.
- **Follow-up reminders**: get nudged when nobody replied to a message you sent — then mark it done or have it come back later.
- **Rules** that file, label, mark or silence new mail as it arrives, and run on the mail already there when you want — for every kind of account.
- **Import and export:** mbox files (Thunderbird's local folders, archives, Google Takeout) and saved messages go into a folder on the server, leaving out what is there already (Microsoft 365 takes no messages from apps); a folder comes out as an mbox file other mail apps read, and a message as an `.eml` file.
- **Automatic replies** (out of office) for Microsoft 365, Exchange, Gmail and IMAP servers with Sieve, with optional dates and a reminder while they are on.
- **Safe HTML rendering** in a sandboxed frame with remote content blocking, tracking-pixel removal, dark-mode adaptation for plain emails and `cid:` inline images. Links show where they really go, and warn when their text names another site.
- **End-to-end encryption** with OpenPGP that sets itself up: keys are created and exchanged with Autocrypt and found in the recipient's Web Key Directory, the lock in the composer turns on when everyone has a key, and messages show who signed them. Experts can import, export and verify keys. **S/MIME** for Outlook and company mail too: import your certificate (`.p12` or `.pfx`) to sign and decrypt, the certificates of people who send you signed mail are kept for encrypting to them, and signatures are checked up to a trusted authority — see [docs/ENCRYPTION.md](docs/ENCRYPTION.md).
- **Works offline**: without a connection you read what the device has loaded, sort it and write drafts; changes sync when you're back.
- **Push mail** via IMAP IDLE, CONDSTORE/QRESYNC for fast resyncs, Gmail extensions (labels, thread ids, `X-GM-RAW` search) when talking to Gmail.
- Desktop notifications with Archive and Mark as Read buttons and the desktop's new-mail sound — for all new mail, only mail from people, only VIPs, or nothing, per account — an unread badge, `mailto:` handling, **Save all** for attachments, and saved messages (`.eml`), calendar files (`.ics`) and contact cards (`.vcf`, `.csv`) open straight from your file manager.

### Calendar
- Day, work week, week, month and agenda views; mini month; per-calendar visibility and colors; a second time zone beside the hours; week numbers if you count in them.
- **Birthdays** from your address books in a calendar of their own, with the age each one turns.
- Drag to create, drag to move (across days), drag to resize; double-click in month view to add.
- Recurring events with editing scopes (*this event*, *this and following*, *all events*), and custom repeats: every so many days, weeks, months or years, several weekdays, "the second Tuesday" or "the last Friday", until a date or a number of times.
- Events in a time zone of their own, kept by every provider.
- Guests, RSVP, Google Meet / Teams links and one-click **Join**, reminders, busy/free.
- **Scheduling assistant**: see when guests are busy (Google, Microsoft 365 and Exchange) and jump to the next time everyone is free.
- Invitations in mail (iTIP) become cards with **Yes / Maybe / No**, a conflict check against your calendar, replies sent to the organizer and **Propose new time**; a time proposed for your own meeting is accepted or declined from the mail.
- Two-way sync: **CalDAV** (iCloud, Fastmail, Nextcloud, Radicale, …), **Google Calendar**, **Microsoft 365 / Outlook.com** and **on-premises Exchange**.
- **Subscribe to published calendars** by URL (`webcal:` links included): holidays, sports, school or team calendars, refreshed by themselves.

### Tasks
- A **Tasks** view with *Today*, *Upcoming*, *Important* and *All*, and the lists of each account: due dates, with a time and an end if you like, notes, subtasks and importance; repeating tasks from CalDAV servers move on to their next date when you complete them.
- **Quick add** that understands dates and times in your language — "call Maya tomorrow 3pm !" — and shows what it understood before you press Enter.
- **From mail:** press `t` on a conversation to make it a task that links back to it.
- Tasks with a due date appear **in the calendar**, those with a time at their hour. Drag one onto an hour to plan it, to another day to put it off, or pull at its end to give it longer. A notification tells you when one with a time is due.
- **Times of Google's tasks:** Google tells other apps the time of a task only when it has an end as well. Envelope shows such a task at its time, and moving it in Envelope moves it in Google Calendar. Any other time you give a task of Google, Microsoft To Do or Exchange stays in Envelope, on all your devices, as these services take only the day from other apps.
- Two-way sync with **Google Tasks**, **Microsoft To Do**, **Exchange** and **CalDAV** servers that keep tasks (Nextcloud, Radicale, …), plus a list that is in Envelope only. Keyboard shortcuts throughout (`g k` to get there).

### Contacts
- Address books synced both ways with **CardDAV**, **Google Contacts**, **Microsoft 365** and **Exchange**, plus an address book that is in Envelope only.
- Search, edit, photos, birthdays, and a contact card with your recent conversations; autocomplete in the composer draws on both your address books and the people you write to.
- **Import** vCard files and the CSV exports of Gmail, Outlook and Thunderbird, **export** to vCard, and **merge duplicates**.

### AI (optional)
- Summarize a conversation, suggest replies, draft a reply from a one-line instruction, rewrite (shorter, friendlier, more formal …), translate.
- **Ask your inbox** — answers with citations to the messages they came from.
- Bring your own provider: OpenRouter, OpenAI, Anthropic, Google Gemini, Groq, Mistral, DeepSeek, Together, Fireworks, Cerebras, Perplexity, or with a [server of your own](#running-the-server-yourself) local models through Ollama, LM Studio, vLLM and LiteLLM. Responses stream token by token and can be cancelled.

### Design
- Light and dark themes that follow the system, an accent color picker, compact/comfortable density and zoom (`Ctrl +`, `Ctrl −`, `Ctrl 0`).
- **Fits any window:** in half a screen the sidebar becomes a rail of icons, and below that the list and the conversation take turns.
- **Accessible:** dialogs keep the focus, every control has a name for screen readers, and text meets WCAG AA contrast.
- Custom title bar (or native, if you prefer), subtle animations and virtualized lists that stay fluid in very large mailboxes.
- **In your language:** English, Deutsch, Español, Français, Italiano, Polski, Português (Brasil), Türkçe, 日本語 and 简体中文, with dates and times to match — more are welcome, see [CONTRIBUTING.md](CONTRIBUTING.md).

### In the browser and on your phone
- The same interface as on Linux. On a phone it shows one screen at a time, with Mail, Calendar, Contacts and Tasks in a bar at the bottom, and a swipe archives a conversation or marks it read (or does what you choose instead).
- **As an app:** choose *Install Envelope* in the menu on a phone; on an iPhone or iPad it shows the two steps in the Share menu. On a computer, use your browser's own command, where it has one.
- **Notifications** for new mail, reminders and tasks that are due, also while Envelope is closed, with Archive and Mark as Read where the system shows buttons. iPhones and iPads allow them once Envelope is on the Home Screen.
- **On a device of your own** Envelope keeps the lists and conversations you opened, so that it starts at once and works offline: reading, sorting and drafts, which are sent to the server when you're back. On any other device it keeps nothing, and signs you out when the browser closes.
- **Your devices** are listed in Settings, and you can sign any of them out from there. What such a device kept is deleted when Envelope is next opened on it with a connection.
- Only the app for Linux can offer the accounts of other mail programs, wait in the tray and open files from the file manager. Files can be up to 50 MB each everywhere, also those to import.

## Agents

AI agents can work with your mailbox by [MCP](https://modelcontextprotocol.io). Give yours this address:

```
https://envelope.bgnresearch.com/mcp
```

For Claude Code, that is:

```sh
claude mcp add --transport http envelope --scope user https://envelope.bgnresearch.com/mcp
claude mcp login envelope
```

Your browser then opens a page of Envelope's where you tick what the agent may do: read mail and attachments (PDF, Word and Excel too), organize it, write drafts, send, and see or change your calendar, contacts and tasks. You can limit it to single mail accounts. No agent can delete mail for good.

**Sending is a permission of its own, and off unless you tick it.** Mail is written by strangers, and what they write can mislead an agent. With drafts alone, you see what it wrote before anybody else does. If you do allow sending, each message waits a minute in the Outbox, where you can stop it.

Settings → Agents shows what each one did, and takes its access back. [docs/AGENTS.md](docs/AGENTS.md) has the steps for Claude, ChatGPT, Cursor, Hermes and others, tokens for scripts, and the list of tools.

## Performance

Numbers from `cargo run --release -p envelope-core --example bench_sync` — a 50 000-message mailbox (16 600 conversations, generated by `scripts/devserver/seed_large.py`) served by a local Dovecot over TLS, on a 16-thread laptop:

| | |
| --- | --- |
| First screen of conversations after adding the account | 0.7 s |
| Complete initial sync of all 50 000 messages | 10 s |
| Open the inbox (first 100 conversations) | 1 ms |
| Page 100 conversations deep at position 10 000 | 2.4 ms |
| Full-text search | 1–3 ms |
| Open a conversation | 0.2 ms |

These are numbers of the engine by itself. Real mail servers add their latency to the sync, and for what a device does not have yet, the way to Envelope's server comes on top. [docs/CLOUD.md](docs/CLOUD.md#what-a-machine-carries) has what one server carries for a thousand people.

## Accounts

| Provider | Mail | Calendar | Sign-in |
| --- | --- | --- | --- |
| Gmail / Google Workspace | IMAP + Gmail extensions | Google Calendar API | Google sign-in (OAuth); mail alone also with an app password |
| Microsoft 365 / Outlook.com / Hotmail | Microsoft Graph | Microsoft Graph | Microsoft sign-in (OAuth) |
| Exchange 2013 – Subscription Edition (on-premises) | Exchange Web Services | Exchange Web Services | Windows password (NTLM or Basic) |
| iCloud Mail | IMAP | CalDAV | App-specific password |
| Yahoo Mail | IMAP | CalDAV | App password |
| Infomaniak, and domains with their mail there | IMAP | CalDAV | Device password, and the Infomaniak user name with an app password for the calendar |
| AOL | IMAP | — | App password |
| Fastmail | IMAP | CalDAV | App password |
| Any other provider | IMAP + SMTP (auto-detected) | CalDAV (optional) | Password |

Server settings are detected automatically from your address (provider presets, the Thunderbird ISP database, autoconfig, Exchange Autodiscover and DNS SRV records), and on Linux, accounts already set up in **Thunderbird, Evolution, Geary or GNOME Online Accounts** are offered when you add one. Everything can be changed later in the account's settings, with a connection test before it's saved.

Google has not reviewed envelope.bgnresearch.com yet: its page warns about that before it lets you add Gmail, and only so many people can. With an app password Gmail works without it (mail alone).

The server reaches your mail server over the internet, and only with encryption (TLS or STARTTLS). One that is only in your own network, or on your own computer as Proton Mail Bridge is, works with [a server you run yourself](#running-the-server-yourself).

A mailbox on the server can take up to 2 GB; attachments you only read don't count. When it is nearly full, new mail stays at your provider until you delete some. The text of mail older than a year is fetched when you open it, and can be searched from then on.

## Install

> Envelope is young — expect rough edges, and please [report them](https://github.com/burakgon/envelope/issues).

- **In the browser and on your phone:** open [envelope.bgnresearch.com](https://envelope.bgnresearch.com). To create an account you need an invite code for now.
- **On Linux:** the app is one file for every distribution (glibc 2.35 or newer, so from Ubuntu 22.04, Debian 12 and Fedora 36 on). Put it where it can stay:

  ```sh
  mkdir -p ~/Applications && cd ~/Applications
  curl -LO https://github.com/burakgon/envelope/releases/latest/download/Envelope-x86_64.AppImage
  chmod +x Envelope-x86_64.AppImage && ./Envelope-x86_64.AppImage
  ```

  From then on it is in your menu. To remove Envelope, delete the file.
- **Arch Linux:** or build a package from the [PKGBUILD](packaging/aur/PKGBUILD) (`makepkg -si`), or from [the development one](packaging/aur/envelope-mail-git/PKGBUILD) for the newest commit on `main`; an AUR package is planned.

- **On a Mac** (macOS 13.3 or newer, with Apple silicon or an Intel processor): open [Envelope-macOS.dmg](https://github.com/burakgon/envelope/releases/latest/download/Envelope-macOS.dmg) and drag Envelope to the Applications folder. To remove it, put it into the Trash.

The apps keep themselves up to date: newer versions come by themselves and take over while you are not using Envelope. They take only versions signed by this project, and you can turn that off in Settings → About.

Everywhere you sign in to the same account. The apps open your browser for it.

[What each version brought](https://envelope.bgnresearch.com/changelog) is also in the app, under **Settings → About → What’s new**.

## Build from source

You need a recent stable Rust toolchain and [Bun](https://bun.sh) 1.4 or newer, on Linux the WebKitGTK 4.1 development files besides, and on a Mac Xcode or its command line tools (`xcode-select --install`).

```sh
# Debian / Ubuntu
sudo apt install build-essential pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev \
  libayatana-appindicator3-dev librsvg2-dev libssl-dev
# Fedora
sudo dnf install webkit2gtk4.1-devel gtk3-devel libappindicator-gtk3-devel librsvg2-devel openssl-devel
# Arch
sudo pacman -S --needed webkit2gtk-4.1 gtk3 libappindicator-gtk3 librsvg base-devel bun

git clone https://github.com/burakgon/envelope && cd envelope
bun install
bun run tauri build      # an AppImage, in target/release/bundle/appimage/; the program alone is target/release/envelope
                         # on a Mac Envelope.app, in target/release/bundle/macos/, which opens on that Mac only
bun run tauri dev        # or run in development mode with hot reload
```

The app asks for an account at envelope.bgnresearch.com, or on [a server of your own](#running-the-server-yourself): *Use another server* on its first page.

## Running the server yourself

The server is in this repository too, under the same license, with everything that is needed to run it. [docs/CLOUD.md](docs/CLOUD.md) says how it is built and lists its settings. It takes a PostgreSQL database for the accounts, a place for the copies of the mailboxes (a folder, or an S3 bucket) and a key (a file, or AWS KMS). Sign-in with Google and Microsoft needs [clients of your own](docs/OAUTH.md). [infra/README.md](infra/README.md) sets it up the way ours is, on AWS and behind Cloudflare, with what it costs. To try it on your own computer, see [CONTRIBUTING.md](CONTRIBUTING.md#the-server-and-the-web-app).

It is new: expect rough edges here too.

## Keyboard shortcuts

| Keys | Action | Keys | Action |
| --- | --- | --- | --- |
| `j` / `k` | Next / previous conversation | `c` | Compose |
| `Enter` / `Shift Enter` | Open / in a new window | `r` / `a` / `f` | Reply / reply all / forward |
| `e` | Archive | `Ctrl Enter` | Send |
| `#` | Delete | `h` | Snooze |
| `s` | Star | `v` / `l` | Move / label |
| `u` | Mark read / unread | `z` | Undo |
| `/` | Search | `Ctrl K` | Command palette |
| `g` then `i` / `s` / `d` / `t` | Inbox / starred / drafts / sent | `g` then `c` | Calendar |
| `t` (calendar) | Today | `d` / `x` / `w` / `m` / `a` | Day / work week / week / month / agenda |
| `Space` / `Shift Space` | Read on (at the end: next unread) / back | `n` / `p`, `;` | Next / previous message, expand all |

On a Mac, `⌘` takes the place of `Ctrl`. Press `?` in the app for the full list.

## How it works

A Rust engine runs on the server, one for each person, and a Svelte 5 interface on your devices: in the browser, or on Linux in a [Tauri 2](https://tauri.app) app, rendered by WebKitGTK. [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) walks through storage, sync, optimistic actions, how mail is shown safely, and how a server runs the engines of many people.

| Crate | What it does |
| --- | --- |
| [`envelope-imap`](crates/envelope-imap) | Async IMAP client: TLS/STARTTLS, XOAUTH2, IDLE, CONDSTORE/QRESYNC, MOVE/UIDPLUS, Gmail extensions |
| [`envelope-core`](crates/envelope-core) | The engine: SQLite storage (WAL, FTS5, zstd-compressed bodies), threading, sync workers, offline operation queue, outbox, OAuth, autodiscovery |
| [`envelope-graph`](crates/envelope-graph) | Microsoft Graph client: mail, folders, delta queries, calendar, contacts, batching |
| [`envelope-ews`](crates/envelope-ews) | Exchange Web Services client for on-premises Exchange: NTLM/Basic, Autodiscover, item sync, calendar, streaming notifications |
| [`envelope-google`](crates/envelope-google) | Google Calendar and People API client |
| [`envelope-dav`](crates/envelope-dav) | CalDAV / CardDAV client with discovery, sync-collection and multiget |
| [`envelope-ical`](crates/envelope-ical) | iCalendar parsing and writing, recurrence expansion, time zones, iTIP |
| [`envelope-pgp`](crates/envelope-pgp) | OpenPGP on rPGP: keys, PGP/MIME and inline PGP with protected headers, Autocrypt, Web Key Directory |
| [`envelope-smime`](crates/envelope-smime) | S/MIME on the RustCrypto crates: certificates and chains, PKCS #12, CMS signatures and encryption (BER-tolerant), S/MIME messages |
| [`envelope-ai`](crates/envelope-ai) | Streaming client for OpenAI-compatible, Anthropic and Gemini APIs |
| [`envelope-api`](crates/envelope-api) | The engine's commands by name, as the interface calls them |

What runs on your devices:

| | What it does |
| --- | --- |
| [`src`](src) | The Svelte 5 + TypeScript interface, for the desktop and the web |
| [`src-tauri`](src-tauri) | The app for Linux and macOS: windows, the tray, files, notifications |
| [`envelope-client`](crates/envelope-client) | Its way to the server: sign-in through the browser, calls, events, attachments |
| [`envelope-model`](crates/envelope-model) | What the server and the app say to each other: mail, events, errors |

And the server around the engines:

| Crate | What it does |
| --- | --- |
| [`envelope-server`](crates/envelope-server) | The service: its settings, the web app and the routes of the crates below |
| [`envelope-accounts`](crates/envelope-accounts) | People, passkeys, sign-in with Google and Microsoft, devices, and the OAuth server that agents sign in with |
| [`envelope-rooms`](crates/envelope-rooms) | The mailboxes: one engine and one encrypted database per person, events, files, notifications |
| [`envelope-mcp`](crates/envelope-mcp) | The tools for AI agents, each behind its permission |
| [`envelope-reader`](crates/envelope-reader) | The text of attached PDF and office files for agents, read in a process of its own |
| [`envelope-replica`](crates/envelope-replica) | Copies the SQLite databases to object storage as they change, and restores them |
| [`envelope-net`](crates/envelope-net) | Outgoing connections, and the guard that keeps addresses people type in away from private networks |
| [`envelope-cloud`](crates/envelope-cloud) | What these agree on: who asks, what they may do, how a mailbox is reached |

## Development

```sh
bun run demo                  # the full UI in a browser with realistic demo data, no backend needed
scripts/devserver/run.sh      # local Dovecot IMAP + SMTP sink + Radicale CalDAV with seeded mail and events
scripts/devserver/cloud.sh    # the server and the web app on this computer (after `bun run build:web`)
cargo test --workspace        # unit and integration tests
ENVELOPE_TEST_IMAP=1 cargo test -p envelope-core --test live_imap --test live_calendar --test live_pgp   # against the dev server
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for the details.

## Roadmap

- An AUR package

## License

Envelope is free software, released under the [GNU General Public License v3.0 or later](LICENSE).
