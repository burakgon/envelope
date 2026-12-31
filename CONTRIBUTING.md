# Contributing to Envelope

Thanks for helping! Bug reports, design feedback, translations and code are all welcome. For anything bigger than a small fix, please open an issue first so we can agree on the approach.

## Getting set up

Requirements: Rust with [rustup](https://rustup.rs), which fetches the version named in `rust-toolchain.toml` by itself, [Bun](https://bun.sh) 1.4 or newer, and the WebKitGTK 4.1 / GTK 3 development packages (see the README for distribution-specific commands).

```sh
bun install
bun run tauri dev
```

`bun run tauri dev` starts Vite with hot reload for the interface and builds the Rust side in debug mode. The app has no mailbox of its own: it signs in to an Envelope account, at https://envelope.bgnresearch.com unless you name [a server of your own](#the-desktop-app).

### Working on the interface without a backend

```sh
bun run demo        # http://localhost:1420 — realistic demo data, mocked API
```

The demo implements the whole API in TypeScript (`src/lib/api/mock*.ts`), including AI streaming and the calendar, so most UI work never needs a mail server. `bun run build:demo` produces the static build used for the live demo.

### A local mail and calendar server

`scripts/devserver/run.sh` starts Dovecot (IMAP with TLS and STARTTLS), a tiny SMTP sink that delivers into the IMAP mailboxes and Radicale (CalDAV/CardDAV), all as your user with data in `.devserver/`. It seeds a mailbox and two calendars for `alex@envelope.test` (password `password`). You'll need `dovecot`, `python3` with `aiosmtpd`, and `radicale` installed.

The engine's `live_*` tests run against it, and an Envelope server on your computer can add its mailbox.

### The server and the web app

[Envelope Cloud](docs/CLOUD.md) runs on your computer as well, with a PostgreSQL of its own for the accounts, and a folder in place of cloud storage. You need PostgreSQL's programs (`initdb`, `postgres`, `psql`; they don't have to be running), and no account anywhere.

```sh
bun run build:web                # the web app, into dist-web/
scripts/devserver/run.sh &       # the mail server from above, to have something to add
scripts/devserver/cloud.sh       # builds and starts the server at http://localhost:8080
```

Open http://localhost:8080 and create an account with the invite code `dev`. The mail account to add is `alex@envelope.test` with the password `password`. Under *Server settings*, enter IMAP at `127.0.0.1`, port 1993 with SSL/TLS, SMTP at `127.0.0.1`, port 1587 without encryption, and `http://127.0.0.1:5232/` for the calendar, and tick *Accept self-signed certificates*. For AI agents the address is `http://localhost:8080/mcp`. To add Gmail and Microsoft accounts through their own sign-in, give the server clients of your own ([docs/OAUTH.md](docs/OAUTH.md)). Everything is in `.devserver/cloud/`; delete it to start fresh. `PORT` takes another port, and `ENVELOPE_LOG=debug` says more (also pieces of mail). The other settings are in [docs/CLOUD.md](docs/CLOUD.md#configuration).

To work on the web app with hot reload you need no real server. A stand-in answers with the demo's mailbox, keeps nothing and believes every passkey:

```sh
bun run web:server &             # at http://localhost:18600
bun run dev:web                  # http://localhost:1421
```

Choose *Sign in with Google* and then *Allow* (the stand-in plays Google too), and you are the demo's person. That takes you to port 18600, so open http://localhost:1421 again. *Create an account*, with the invite code `dev`, begins with an empty mailbox.

To see it on a phone's screen, make the browser's window narrow, or use its device mode: up to 700 pixels wide the phone's layout is used. `bun run demo` shows that too.

### The desktop app

The app signs in to a server, so start [one](#the-server-and-the-web-app) first, and tell the app where it is. With directories of its own it leaves the Envelope you use alone:

```sh
scripts/devserver/cloud.sh &
ENVELOPE_SERVER=http://localhost:8080 ENVELOPE_DATA_DIR=/tmp/envelope-dev/data \
  ENVELOPE_CACHE_DIR=/tmp/envelope-dev/cache ENVELOPE_SECRETS=file bun run tauri dev
```

| Variable | Effect |
| --- | --- |
| `ENVELOPE_SERVER` | The server to sign in to. Without `https` only one on this computer |
| `ENVELOPE_DATA_DIR`, `ENVELOPE_CACHE_DIR` | Use separate directories instead of the XDG defaults |
| `ENVELOPE_SECRETS=file` | Keep the sign-in in a file instead of the system keyring (development only) |
| `ENVELOPE_LOG` | Log filter, e.g. `info` or `envelope_client=debug` |

## Tests and checks

```sh
bun run check:all                   # everything below but the desktop app, at once: about a minute
bun run check:all rust types        # only what has one of these words in its name
```

It says how long each check took, and of one that failed, why. What is not installed here (PostgreSQL, a mail server, WebKit) it names and leaves out; GitHub runs the most of it again on every pull request. For the minute it takes a computer with many processors and [cargo-nextest](https://nexte.st), which runs the tests of all crates together where `cargo test` takes one program after the other (15 seconds instead of two minutes). While you work on something, one of these is quicker still:

```sh
cargo nextest run --workspace -E 'package(envelope-core) & test(outbox)'   # or: cargo test -p envelope-core outbox
cargo clippy --workspace --all-targets
cargo fmt --all
bun run check                       # svelte-check / TypeScript
bun run i18n:check                  # translation catalogs
bun run smooth:check                # nothing in the styles that makes what moves stutter
bun run build:demo && bun run e2e   # walks through the main screens of the demo in Chromium

# end-to-end tests against the local server (resets .devserver state)
ENVELOPE_TEST_IMAP=1 cargo test -p envelope-core --test live_imap --test live_calendar --test live_pgp
```

Name crates with `-E 'package(…)'` rather than with `-p`: with `-p` cargo builds what they need with other features, and that is a minute of building the same crates once more.

Of the tests of `envelope-accounts`, most need PostgreSQL's programs; without them they say `SKIPPED` and pass.

For the web app and for the whole of it there are more. Run those that your change is about:

```sh
bun run build:web && bun run e2e:web && bun run e2e:web:phone   # the web app against the stand-in server
bun run test:worker                 # the service worker: opening offline, updates, notifications (after build:web)
bun run e2e:phone                   # the demo on a phone, touched with a finger (after build:demo)
bun run test:hostile                # hostile mail against everything that keeps it from running

# everything together: the real server, a mail server, browsers, a second device and an agent
bun run build:web && cargo build -p envelope-server && bun scripts/cloud-e2e.mjs

# the desktop app itself with the same server: signing in, mail, files, starting offline, signing out
bun run tauri build --no-bundle && dbus-run-session -- bun scripts/desktop-e2e.mjs

# the same as people have it, drawn by the graphics card, and how smoothly it scrolls then (on a screen of KWin that nobody sees)
SIZE=3840x2160 SCALE=1.5 SCREEN=session scripts/hidden-kwin.sh /tmp/hidden bun scripts/desktop-e2e.mjs

# the AppImage: its place in the menu, that a newer version comes and takes over by itself, and that one that does not run makes place for the one before
bun tauri signer generate --ci -p test -w /tmp/test.key
ENVELOPE_UPDATE_KEY=$(base64 -d /tmp/test.key.pub | tail -1) bun run tauri build
KEY=/tmp/test.key dbus-run-session -- bun scripts/update-e2e.mjs      # needs mksquashfs

# a draft before it is published: whether the version that people have takes it (on Ubuntu 22.04, for its WebKitWebDriver)
gh release download v1.2.3 --dir /tmp/draft && gh release download v1.2.2 --dir /tmp/before
RELEASE=/tmp/draft EARLIER=/tmp/before dbus-run-session -- bun scripts/update-e2e.mjs

# the app on a Mac: signing in, menus, keys, windows, links and files, notifications, and its updates, in the same way
bunx tauri build --debug --bundles app && bun scripts/mac-e2e.mjs
ENVELOPE_UPDATE_KEY=$(base64 -d -i /tmp/test.key.pub | tail -1) bunx tauri build --debug --bundles app
KEY=/tmp/test.key bun scripts/mac-update-e2e.mjs
```

The two on a Mac take over its screen, pointer and keys, and the Envelope in its Applications folder: they are for one that nobody works at. GitHub runs them for every pull request, and keeps a picture of every scene with the run.

`cloud-e2e.mjs` and the ones of the app for Linux need what the two development servers need, and the latter WebKit's `WebKitWebDriver`, `Xvfb`, `xdotool`, `xwininfo`, `xwd`, ImageMagick and `dbus-monitor` besides. With `SCREEN=session` it is KWin, `kscreen-doctor` and Spectacle instead of those of X11. That one is worth it for whatever has to do with windows and drawing: without a graphics card everything is drawn in another way, and nobody notices what is wrong with this one. Everything it starts has directories, a screen and a session bus of its own, so it leaves your Envelope alone. The browser tests use Playwright's Chromium (`bunx playwright install chromium`, and `webkit` for `test:hostile`).

Please make sure that `bun run check:all` passes before opening a pull request, and for a change of the desktop app its own tests. New protocol code should come with tests — the crates use recorded server responses and `wiremock` so they run offline.

## Translations

Interface text lives in `src/lib/i18n/locales/`: `en.json` is the source, and every other language has one catalog with the same keys (`tr.json`, `de.json`, …), loaded on demand. Missing messages fall back to English.

- In code, show text with `t('area.key', { name })` from `src/lib/i18n` — never hard-code it. Messages take `{name}` placeholders and plurals such as `{count, plural, one {# message} other {# messages}}`. For dates and numbers pass `intlLocale()` to `Intl` and `toLocale…String`, or use the helpers in `src/lib/utils/format.ts`.
- When you add or change a message in `en.json`, update the other catalogs too. `bun run i18n:check` lists missing and extra keys, placeholders that don't match English and plural forms a language needs.
- Texts the desktop shell draws itself (notifications, the tray menu) are the `native.*` messages: the interface hands them to `src-tauri` whenever the language changes, and Rust only fills in `{name}` placeholders, so they take no plural forms. A new one needs its English text both in `en.json` and at the `strings::get` call.
- `cloud.*` is what the account has (signing in, devices, agents), `phone.*` what only a phone has.
- Notifications of the web app are written by its service worker, from the same `native.*` messages. One that it did not use before has to be added to `WORDS` in `vite.pwa.ts`.
- To add a language, copy `en.json` to `<code>.json` (a BCP 47 tag such as `nl` or `pt-BR`), translate it and add the language, named in its own language, to `languages` in `src/lib/i18n/state.svelte.ts`.

## Project layout

For how the pieces fit together, read [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) first.

- `crates/` — the Rust libraries: protocol clients, the engine, and the crates of the server ([docs/CLOUD.md](docs/CLOUD.md#crates) lists those). Each crate has its own docs. `ROUTES.md` in `envelope-accounts` and `envelope-rooms` describes the routes in detail.
- `src-tauri/` — the apps for Linux and macOS: windows, the tray, notifications, files, the `att://` protocol. It reaches the server with `crates/envelope-client`.
- `src/` — the interface in TypeScript. `src/lib/api` is the typed boundary to the backend: a server, reached from a browser (`web.ts`) or through the apps for Linux and macOS (`tauri.ts`), or the demo (`mock.ts`); `src/lib/stores` hold app state, with Svelte 5; `src/look` is what one sees and how it moves. `src/web` is what only the web app has.
- `packaging/` — icons, desktop entry, AppStream metadata and Arch packaging.
- `scripts/` — the development servers, the browser tests, screenshots for the README; `scripts/cloud` builds and deploys the server, and `bun scripts/icons.mjs` draws the icon into every file that shows it (`packaging/icons`, `src-tauri/icons`, `public`).
- `infra/` — the server on AWS and behind Cloudflare: [infra/README.md](infra/README.md).

## Guidelines

- **Fast paths stay fast.** Anything on the path from a keypress to pixels must not wait on the network. Update the UI optimistically and queue the change; the engine does the same towards the mail servers.
- **What moves moves at every picture.** Measure what a movement needs before it begins, not in between: a size asked for after a style was changed has the whole page laid out in the middle of a picture. No `:has()` and no `[style]` in a stylesheet, and no blur behind something that isn't seen; `bun run smooth:check` says why, and finds them.
- **No telemetry, no third-party services** beyond the user's own mail, calendar and (opt-in) AI providers. The server uses a few more to run and to send notifications to browsers; a new one is a decision to talk about first, and belongs on the privacy page.
- **On a server, everything typed or received is a stranger's.** Make connections with `envelope-net`, open files with `Engine::local_file`, and share nothing between people by a number that is only good in one database. Keep mail, addresses and names out of the logs.
- Match the style of the code around you; keep comments for the *why*.
- Interface text is plain, friendly English in sentence case, written to `en.json` and shown through `t()`. Keyboard shortcuts should work wherever a mouse action exists.
- Commit messages: a short imperative summary line, then the details if needed.

## Reporting security issues

Please don't open public issues for security problems — see [SECURITY.md](SECURITY.md).

By contributing you agree that your contributions are licensed under the GPL-3.0-or-later, like the rest of the project.
