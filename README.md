<div align="center">

<picture>
  <source media="(prefers-color-scheme: light)" srcset="packaging/icons/envelope-light.svg">
  <img src="packaging/icons/envelope.svg" width="128" height="128" alt="Envelope's icon: an envelope of glass with the Moon in it">
</picture>

# Envelope

**A fast, beautiful mail and calendar app for Linux, macOS, Android and the browser.**

Gmail, Microsoft 365, Outlook.com, Exchange, iCloud, Yahoo, Fastmail and any IMAP server — with your day right beside your mail,<br>
tasks, instant search, a key for everything and optional AI that runs on the provider *you* choose.<br>
One account, and the same mailbox on every device.

[![CI](https://github.com/burakgon/envelope/actions/workflows/ci.yml/badge.svg)](https://github.com/burakgon/envelope/actions/workflows/ci.yml)
[![License: GPL v3](https://img.shields.io/badge/license-GPL--3.0--or--later-6d5efc)](LICENSE)
[![Made with Rust](https://img.shields.io/badge/core-Rust-dea584)](crates)
[![Interface in TypeScript](https://img.shields.io/badge/ui-TypeScript-3178c6)](src)

[**Open Envelope**](https://envelope.bgnresearch.com) · [**Try the live demo**](https://burakgon.github.io/envelope/) · [Install](#install) · [Features](#features) · [Agents](#agents) · [Build from source](#build-from-source) · [Contributing](CONTRIBUTING.md)

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/inbox-dark.webp">
  <img src="docs/screenshots/inbox-light.webp" alt="Envelope with the inbox of all accounts, a letter open in the middle, and today's calendar beside it" width="100%">
</picture>

</div>

## Why Envelope?

Desktop mail has long meant choosing between powerful-but-dated and pretty-but-slow. Envelope is an attempt at both: a native Rust engine that keeps your mail in a SQLite database, and an interface designed around how things move on top of it. The engine runs on a server, which has the same mailbox ready for every device of yours, so none of them spends its battery on syncing. [What that means for your mail](#where-your-mail-is).

- **Mail and time in one place.** The day lies beside your mail. A letter about Thursday shows you Thursday, and an invitation you accept flows into its hour. Write “tomorrow at ten?” and Envelope says whether you are free then. Take a letter to an hour, and it comes back at that hour.
- **Instant.** What you opened before is on your device: it shows at once, online or offline, and is checked with the server behind it. The server answers from a database that is yours alone, with precomputed thread aggregates, so opening a folder and searching take it milliseconds. Every action is optimistic and queued, so the interface never waits for it.
- **Everything moves for a reason.** A letter unfolds from its row and folds back into it, a sent one becomes an envelope and flies off, the day grows into the week and the month. You see where things come from and where they went, and you never have to wait for it. If your system asks for less motion, there is less.
- **A key for everything.** Gmail-style shortcuts (`j`/`k`, `e`, `#`, `r`, `c`, `g i` …), Space to read on, and one field (`/` or `Ctrl K`) that finds letters, people, events and settings, and does what the mouse can.
- **A real calendar.** Three days, week, month and list, drag to create, move and make longer, recurring events with "this / following / all" edits, invitations with conflict detection, guests' free times, subscriptions and reminders — synced both ways with CalDAV, Google Calendar, Microsoft 365 and Exchange.
- **Tasks where your mail is.** Turn a letter into a task with one key, type "call Maya tomorrow 3pm !" and get a due time and a star, and see what's due in your calendar — synced with Google Tasks, Microsoft To Do, Exchange and CalDAV.
- **On every device.** You add your mail accounts and calendars once, and have them in the apps for Linux, macOS and Android, and in every browser. What you scheduled goes out while they are all off.
- **Private by design.** No telemetry and no advertising. The server keeps a copy of your mail, encrypted with a key of your own. It has to be able to open that copy to do its work, so this is not end-to-end encryption ([what that means](#where-your-mail-is)), and you can [run the server yourself](#running-the-server-yourself). Remote images and trackers are blocked until you allow them, what strangers write never becomes part of the app's own page, and OpenPGP encryption sets itself up with Autocrypt.
- **AI you control.** Summaries, suggested replies, writing help, translation and "ask your inbox" — using OpenRouter, OpenAI, Anthropic, Google Gemini, Groq, Mistral or any OpenAI-compatible endpoint. Off until you turn it on, and your API keys are kept encrypted.
- **Agents with the rights you give them.** Claude, ChatGPT and others can work with your mailbox: read, sort, write drafts, look after the calendar. You tick what each one may do, sending is off unless you turn it on, and you see what it did. [More about agents](#agents).

<p align="center">
  <img src="docs/screenshots/tour.webp" alt="A quick tour: an invitation is accepted and flows into its hour, a letter is taken to an hour to come back then, a message is written while the calendar says whether one is free, and the day grows into the week and the month" width="100%">
</p>

## Where your mail is

You sign in to one Envelope account, with a passkey, Google or Microsoft. New accounts are by invitation for now. The service at [envelope.bgnresearch.com](https://envelope.bgnresearch.com) is run by [BGN Research](https://bgnresearch.com); write to envelope@bgnresearch.com about anything that concerns your account.

**On the server.** It does the work for all your devices. For that it keeps a copy of your mail, calendars, contacts and tasks, and the passwords or tokens of the accounts you add. It is all in a database of your own, encrypted with a key of your own, and that key is kept wrapped by a key service (AWS KMS). The server unwraps it and opens your mailbox to sync, to search, to send, and to answer you and your agents. Attachments you opened lately and files you attach lie beside the database for a while, on a disk that is encrypted as a whole but not with your key. So **this is not end-to-end encryption**: the server can read your mail, and so could whoever runs it. The encryption is for when a disk or a copy gets into the wrong hands, and it keeps one person's mailbox apart from another's. If you would rather not have this, [run the server yourself](#running-the-server-yourself). [The privacy page](https://envelope.bgnresearch.com/privacy) says what is kept, for how long, and who else is involved.

**On your devices.** A device of your own keeps the lists and conversations you opened, so that Envelope starts at once. Without a connection you can read those, sort them and write drafts; searching, sending and changing the calendar have to wait. The apps for Linux and macOS always keep them. A browser does if you say when you sign in that the device is yours, and otherwise keeps nothing. Signing out deletes what was kept.

## Features

<table>
<tr>
<td width="50%"><img src="docs/screenshots/calendar-week.webp" alt="The calendar's week, with tasks above the hours"></td>
<td width="50%"><img src="docs/screenshots/calendar-month.webp" alt="The month, in the light theme"></td>
</tr>
<tr>
<td width="50%"><img src="docs/screenshots/scheduling.webp" alt="An event with two guests: one of them is busy then, and a button offers the next time that suits everybody"></td>
<td width="50%"><img src="docs/screenshots/invite.webp" alt="An invitation, with its hour in the day beside it and a word on whether you are free"></td>
</tr>
<tr>
<td width="50%"><img src="docs/screenshots/compose.webp" alt="A message being written, with free times offered in it that are held in the calendar"></td>
<td width="50%"><img src="docs/screenshots/tasks.webp" alt="What there is to do, with one task open: its steps and the letter it was made from"></td>
</tr>
<tr>
<td width="50%"><img src="docs/screenshots/contacts.webp" alt="People, with one of them open: what comes next with them and what they wrote last"></td>
<td width="50%"><img src="docs/screenshots/search.webp" alt="Everything somebody has written, found by typing from:maya"></td>
</tr>
<tr>
<td width="50%"><img src="docs/screenshots/ai-summary.webp" alt="A summary of a conversation, in the light theme"></td>
<td width="50%"><img src="docs/screenshots/accounts.webp" alt="An account with an icon and a pattern of its own"></td>
</tr>
</table>

### Mail
- **One inbox** for all accounts, or one account at a time. Every account has a name, an icon (over 300 to choose from, or a letter or picture of your own) and a pattern, so that you see at a glance where something belongs. Folders and Gmail labels as you know them: create, rename, nest and delete them (Outlook categories too), drag letters onto a place, and empty Trash and Spam.
- **Shared mailboxes** at Microsoft 365, such as `info@`, open with your own account and are read, sorted and answered like it. **Aliases** at Gmail and Microsoft 365 are there to write from by themselves.
- **Conversations** threaded the way you expect, with quoted text and signatures folded away — or every message on a row of its own, if you prefer. A long letter can be squeezed until only what somebody wants from you is left.
- **People first:** what newsletters and machines send lies in two bundles below what people write, *Newsletters* and *Notifications*, sorted by Envelope itself. Open them when you like, or turn them off.
- **Filters** for what is unread, starred, from people, from somebody, with a file or an invitation, and lists sorted newest first, oldest first or by sender (each keeping its own order). Letters, and messages being written, also open in windows of their own.
- **Later:** pull a letter to the right, and the further you pull, the later it comes back; the day beside it shows the hour. What you scheduled to be sent waits in the same place, to be sent now, edited or stopped.
- **Newsletters**: every one of them in one list — unsubscribe, archive what they left in the inbox, or delete it all, sender by sender.
- **VIPs**: the people who matter most have a place of their own and `is:vip` in search, and can be the only ones who notify you.
- **Instant full-text search** (SQLite FTS5) with operators — `from:`, `to:`, `subject:`, `has:attachment`, `is:unread`, `before:`, `after:` … — and, if you turned AI on, in words of your own. It completes people and operators as you type, finds events, tasks, settings and commands, too, and keeps the **searches** you star.
- **Writing** with rich text (colors, sizes, alignment, inline pictures), attachments (drag and drop or paste), spell checking, several identities and rich signatures, **templates**, **free times** offered out of your calendar, **undo send**, **send later**, forward as attachment, and drafts that sync to the server and go on on any device. It asks before sending to an address that looks wrong, or without the attachment the text mentions.
- Star, archive, **mute**, report spam and *not spam*, **block senders**, bulk actions and **undo** for everything.
- **Follow-up reminders**: get nudged when nobody replied to a message you sent — then mark it done or have it come back later.
- **Rules** that file, label, mark or silence new mail as it arrives, and run on the mail already there when you want — for every kind of account.
- **Import and export:** mbox files (Thunderbird's local folders, archives, Google Takeout) and saved messages go into a folder on the server, leaving out what is there already (Microsoft 365 takes no messages from apps); a folder comes out as an mbox file other mail apps read, and a message as an `.eml` file.
- **Automatic replies** (out of office) for Microsoft 365, Exchange, Gmail and IMAP servers with Sieve, with optional dates and a reminder while they are on.
- **Safe to open:** what people write is built anew in Envelope's own type, and a newsletter keeps its looks in a sandboxed frame. Remote content is blocked and tracking pixels are removed. Links show where they really go, and warn when their text names another site.
- **End-to-end encryption** with OpenPGP that sets itself up: keys are created and exchanged with Autocrypt and found in the recipient's Web Key Directory, a message is encrypted by itself when everyone has a key, and you see who signed what you get. Experts can import, export and verify keys. **S/MIME** for Outlook and company mail too: import your certificate (`.p12` or `.pfx`) to sign and decrypt, the certificates of people who send you signed mail are kept for encrypting to them, and signatures are checked up to a trusted authority — see [docs/ENCRYPTION.md](docs/ENCRYPTION.md).
- **Works offline**: without a connection you read what the device has loaded, sort it and write drafts; changes sync when you're back.
- **Push mail** via IMAP IDLE, CONDSTORE/QRESYNC for fast resyncs, Gmail extensions (labels, thread ids, `X-GM-RAW` search) when talking to Gmail.
- Desktop notifications with Archive and Mark as Read buttons and the desktop's new-mail sound — for all new mail, only mail from people, only VIPs, or nothing, per account — an unread badge, `mailto:` handling, **Save all** for attachments, and saved messages (`.eml`), calendar files (`.ics`) and contact cards (`.vcf`, `.csv`) open straight from your file manager.

### Calendar
- Today beside your mail, and three days, week, month and list over the whole window; a small month to jump with; every calendar shown or hidden, in its color; a second time zone beside the hours; weekends and week numbers if you want them.
- **Birthdays** from your address books in a calendar of their own, with the age each one turns.
- Drag to create, to move to another hour or day, and to make longer or shorter; a double click makes an event, too.
- Recurring events with editing scopes (*this event*, *this and following*, *all events*), and custom repeats: every so many days, weeks, months or years, several weekdays, "the second Tuesday" or "the last Friday", until a date or a number of times.
- Events in a time zone of their own, kept by every provider.
- Guests, Google Meet / Teams links and one-click **Join**, reminders, busy/free.
- **When it suits everybody**: see when guests are busy (Google, Microsoft 365 and Exchange) and take the next time everyone is free.
- **Invitations** in mail (iTIP) show their hour in your day, with **Accept / Maybe / Decline**, a word on what else you have then, and **Another time**. The organizer gets your answer. A time somebody proposes for your own meeting is accepted or declined from the mail.
- **From a letter:** dates in what people write can be pressed, and become an event with the people it concerns. Envelope finds them in ten languages.
- Two-way sync: **CalDAV** (iCloud, Fastmail, Nextcloud, Radicale, …), **Google Calendar**, **Microsoft 365 / Outlook.com** and **on-premises Exchange**.
- **Subscribe to published calendars** by URL (`webcal:` links included): holidays, sports, school or team calendars, refreshed by themselves.

### To do
- What is overdue, due today and coming up, in one list or by the lists of each account: due dates, with a time and an end if you like, notes, steps and importance; repeating tasks from CalDAV servers move on to their next date when you complete them.
- **Quick add** that understands dates and times in your language — "call Maya tomorrow 3pm !" — and shows what it understood before you press Enter.
- **From mail:** press `t` on a letter to make it a task that links back to it.
- Tasks with a due date appear **in the calendar**, those with a time at their hour. Drag one onto an hour to plan it, to another day to put it off, or pull at its end to give it longer. A notification tells you when one with a time is due.
- **Times of Google's tasks:** Google tells other apps the time of a task only when it has an end as well. Envelope shows such a task at its time, and moving it in Envelope moves it in Google Calendar. Any other time you give a task of Google, Microsoft To Do or Exchange stays in Envelope, on all your devices, as these services take only the day from other apps.
- Two-way sync with **Google Tasks**, **Microsoft To Do**, **Exchange** and **CalDAV** servers that keep tasks (Nextcloud, Radicale, …), plus a list that is in Envelope only. Keyboard shortcuts throughout (`g k` to get there).

### People
- Address books synced both ways with **CardDAV**, **Google Contacts**, **Microsoft 365** and **Exchange**, plus an address book that is in Envelope only.
- Search, edit, photos, birthdays, and for each of them what comes next with them and what you wrote to each other last; while you write, Envelope suggests people from your address books and those you write to.
- **Import** vCard files and the CSV exports of Gmail, Outlook and Thunderbird, **export** to vCard, and **merge duplicates**.

### AI (optional)
- Summarize a conversation, suggest replies, draft a reply from a one-line instruction, rewrite (shorter, friendlier, more formal …), translate.
- **Ask your inbox** — answers with citations to the messages they came from.
- Bring your own provider: OpenRouter, OpenAI, Anthropic, Google Gemini, Groq, Mistral, DeepSeek, Together, Fireworks, Cerebras, Perplexity, or with a [server of your own](#running-the-server-yourself) local models through Ollama, LM Studio, vLLM and LiteLLM. Responses stream token by token and can be cancelled.

### Design
- Dark and light, following the system or as you like it, with glass for what one takes hold of. Colors belong to people; Envelope itself stays grey.
- Two sizes of rows and zoom (`Ctrl +`, `Ctrl −`, `Ctrl 0`), and the widths of mail and calendar are yours.
- **Fits any window:** in half a screen the sidebar becomes a rail of icons, and beside an open letter the list makes itself narrow, down to the faces.
- **Accessible:** everything works from the keyboard, dialogs keep the focus, every control has a name for screen readers, and the animations give way to plain fades if your system asks for less motion.
- Window buttons of its own on Linux (or the desktop's, if you prefer), those of the system on a Mac, and lists that stay fluid in very large mailboxes.
- **In your language:** English, Deutsch, Español, Français, Italiano, Polski, Português (Brasil), Türkçe, 日本語 and 简体中文, with dates and times to match — more are welcome, see [CONTRIBUTING.md](CONTRIBUTING.md).

### On your phone and in the browser

<p align="center">
  <img src="docs/screenshots/phone.webp" alt="Envelope on four phones: the inbox, an invitation with its hour, the day pulled up over half the inbox, and the week" width="100%">
</p>

- The same app as on the desktop. On a phone what you need most lies at the bottom, where the thumb is. The strip in the middle is your day, folded up: pull it up as far as you want to see of it, all the way for the calendar.
- **With your fingers:** pull a letter to the right to have it back later, to the left to archive it, or hold it for everything else and to carry it into an hour. Pull an open letter down to go back, or past its end for the next one. Pinch the calendar from a day to a month.
- **On a phone that folds** there is room for two things: your mail on the left, and on the right what you open. When nothing is open, your day unfolds there together with the phone. Half open on the table, your mail is above the fold and your day below it. Where a phone has its clock at the side, what you press stands there as well.
- On a tablet it is the interface of the desktop, with all of that.
- **Envelope for Android** tells you of new mail while it is closed, takes what you share from other apps into a message, and opens addresses, invitations, contacts and saved messages.
- **From the browser to the Home Screen:** choose *Install Envelope* in the menu on a phone; on an iPhone or iPad it shows the two steps in the Share menu. On a computer, use your browser's own command, where it has one.
- **Notifications** for new mail, reminders and tasks that are due, also while Envelope is closed, with Archive and Mark as Read where the system shows buttons. iPhones and iPads allow them once Envelope is on the Home Screen.
- **On a device of your own** Envelope keeps the lists and conversations you opened, so that it starts at once and works offline: reading, sorting and drafts, which are sent to the server when you're back. On any other device it keeps nothing, and signs you out when the browser closes.
- **Your devices** are listed in Settings, and you can sign any of them out from there. What such a device kept is deleted when Envelope is next opened on it with a connection.
- Only the apps for Linux and macOS wait in the tray or menu bar and open files from the file manager, and only the one for Linux offers the accounts of other mail programs. Files can be up to 50 MB each everywhere, also those to import.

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

**Sending is a permission of its own, and off unless you tick it.** Mail is written by strangers, and what they write can mislead an agent. With drafts alone, you see what it wrote before anybody else does. If you do allow sending, each message waits a minute under *Later*, where you can stop it.

Settings → Assistant shows what each one did, and takes its access back. [docs/AGENTS.md](docs/AGENTS.md) has the steps for Claude, ChatGPT, Cursor, Hermes and others, tokens for scripts, and the list of tools.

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

- **In the browser**, on a computer or a phone: open [envelope.bgnresearch.com](https://envelope.bgnresearch.com). To create an account you need an invitation for now.
- **On Android** (10 or newer): open [Envelope-Android.apk](https://github.com/burakgon/envelope/releases/latest/download/Envelope-Android.apk) on the phone. It isn't from a shop, so Android asks whether your browser may install apps.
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
| `j` / `k` | Next / previous conversation | `c` | Write, in the calendar a new event |
| `Enter` / `Shift Enter` | Open / in a new window | `r` / `a` / `f` | Reply / reply all / forward |
| `e` | Archive | `Ctrl Enter` | Send |
| `#` | Delete | `h` | Later |
| `s` | Star | `v` / `l` | Move / label |
| `u` | Mark read / unread | `z` | Undo |
| `/` or `Ctrl K` | Search, and everything one can do | `t` | To do |
| `g` then `i` / `l` / `s` / `t` / `d` / `a` | Inbox / later / starred / sent / drafts / archive | `g` then `c` / `k` / `p` | Calendar / to do / people |
| `0` | Calendar and back | `1`, `2` … `9` | All accounts, each account |
| `t` (calendar) | Today | `x` / `w` / `m` / `a` (calendar) | Three days / week / month / list |
| `Space` / `Shift Space` | Read on (at the end: next unread) / back | `n` / `p`, `;` | Next / previous message, expand all |
| `x`, `Shift J` / `Shift K` | Select, and more of them | `+` / `-` | More / less of a long letter |

On a Mac, `⌘` takes the place of `Ctrl`. Press `?` in the app for the full list.

## How it works

A Rust engine runs on the server, one for each person, and a TypeScript interface on your devices: in the browser, or in a [Tauri 2](https://tauri.app) app on Linux and macOS. [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) walks through storage, sync, optimistic actions, how mail is shown safely, and how a server runs the engines of many people.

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
| [`src`](src) | The interface in TypeScript, with Svelte 5 for its state, for the desktop and the web |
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

The icons for accounts come from [Phosphor Icons](https://phosphoricons.com) (MIT), and the typeface is [Inter](https://rsms.me/inter/) (SIL Open Font License). [Their licenses](public/licenses.txt) come with the app.
