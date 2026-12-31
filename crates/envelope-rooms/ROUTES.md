# The routes of a mailbox

What `envelope-rooms` answers, exactly. The overview is in [docs/CLOUD.md](../../docs/CLOUD.md); arguments and results of
commands are those of `src/lib/api/engine.ts` and `types.ts`. JSON is camelCase, times are unix milliseconds.

## For all of them

- For the person only: a browser with the `__Host-envelope` cookie, or an app of Envelope's with
  `Authorization: Bearer`. Without a session **401** `signedOut`; for an agent **403** `forbidden`.
- `POST` and `DELETE` with the cookie must come from our own origin (`Sec-Fetch-Site: same-origin`, else `Origin`), or
  they are answered with **403**. So must `GET /api/events`, which sets the time zone.
- A body that stops coming for 30 seconds has broken off (400), also one that takes more than 5 minutes (all but
  `/api/files`). An answer that nobody takes anything of for 30 seconds breaks off too: ask again, for a file with `Range`.
- Errors of a route are `{"message":"…","kind":"…"}` with a 4xx or 5xx status:

  | Status | `kind` | |
  | --- | --- | --- |
  | 400 | `invalid` | |
  | 401 | `signedOut` | |
  | 403 | `forbidden` | |
  | 404 | `notFound` | Also for everything that is somebody else's |
  | 413 | `tooLarge` | Also JSON of very many values |
  | 429 | `tooMany` | With `Retry-After` |
  | 503 | `network` | The mailbox cannot be opened right now, the server is full, or it is stopping; with `Retry-After` in seconds. Try again |
  | 507 | `noRoom` | The disk of the server is nearly full: no files for now |

- A mailbox that is not open yet is opened by the first request, which then takes up to a few seconds. Requests that come
  meanwhile wait for the same opening.

## Commands

`POST /api/call/{command}`, body: the arguments as a JSON object (an empty body is `{}`). Status **200** when the command
ran, also when it failed:

```json
{"ok": …}
{"ok": …, "download": "<id>/<name>"}
{"err": {"message": "…", "kind": "auth|notFound|invalid|locked|badPassword|badPassphrase|network|cancelled|unknown|tooMany|noRoom|repeated|error"}}
```

- `download` is there when the command wrote a file (its target was `download:<name>`): fetch it from
  `/api/files/<download>` (it is already percent-encoded).
- After 10 seconds the headers go out, and a space every 15 seconds until the JSON. `JSON.parse` takes them.
- Bodies up to **1 MB**; up to **40 MB** for commands that carry pictures: `save_draft`, `send`, `identity_save`,
  `settings_set`. Files go through `/api/files`. Of the bodies over 1 MB a person sends one at a time; the next
  one waits for the end of the command before it.
- A command that changes something goes on when the connection is lost. One that only reads is dropped.
- **`Idempotency-Key: <text of up to 64 characters>`** on one that changes something, made anew for each thing the person
  does, with every try of the same: for 10 minutes the same key from the same sign-in (`device` of `/api/session`) is done
  once, and answered the same each time, errors and `download` too. One that comes while the first is at work waits for it.
  `repeated`: it was done, but its answer was too large to be kept (64 KB). The same key with another command or other
  arguments is `invalid`. Not remembered are `network` when the mailbox closed (nothing is known to be done), `tooMany`,
  and what only reads.
- `tooMany`: not done, and to be tried again a little later. Whole messages, large bodies and long lists (drafts,
  identities and the outbox, when they are over 4 MB) while the server has no memory left; and passwords can be tried at
  mail servers 20 times in 10 minutes (`account_add_password`, `account_add_exchange`, `account_verify`,
  `account_dav_sign_in`, `account_update` with a new server or password), addresses looked up 60 times (`discover`). `noRoom`: no file can be made right now.
- `err` with `network` can also mean that the mailbox closed meanwhile (the server stops, or it moved): ask again.

`POST /api/call`, up to 100 at once, 1 MB in all:

```json
{"calls": [{"id": 1, "command": "threads", "args": {"query": {…}}}, {"id": "f", "command": "folders"}]}
{"calls": [{"id": 2, "key": "3b1c…", "command": "set_flags", "args": {…}}]}
```

`key` is what `Idempotency-Key` is for one call, and the two know each other's.

A call that changes something waits for all before it, and all after it wait for the change, so they count in the order they
were sent. Those between two changes, which only read, run side by side. (Requests of their own have no order: send a change
after the answer to the one before.)

The answer is `application/x-ndjson`, one line per call as each one ends, each as above with the `id` as it was given (a
number, or a string of up to 64 characters). Lines may begin with spaces (they keep the connection alive):

```json
{"id":"f","ok":[…]}
{"id":1,"ok":{…}}
```

## Events

`GET /api/events?tz=Europe/Istanbul`, `text/event-stream`. `tz` (optional) becomes the time zone of the mailbox. The languages in `Accept-Language` become those of the person: mail that the server writes for them, such as invitations, is in the first one it knows when their settings say "System".

```
id: 6f1c9a20b7d3e455.41
event: hello
data: {"epoch":"6f1c9a20b7d3e455","seq":41,"version":"0.10.0","stream":"5d0c…","resumed":true}

id: 6f1c9a20b7d3e455.42
event: engine
data: {"type":"mailChanged","accountId":1,"folderIds":[3],"threadIds":[812]}

id: 6f1c9a20b7d3e455.43
event: setting
data: {"key":"theme","value":"dark","from":"<device id>"}

:
```

- `hello` comes first, always. What is asked for after it is current; what was asked for before may not be.
- To continue, send the last `id` as `Last-Event-ID` (an `EventSource` does by itself) or as `?last=<id>` (an app that
  starts again with what it kept). What was missed follows `hello` when `resumed` is `true`.
- `event: reset` (`data: {}`) follows `hello` instead when what was missed is gone (the server started again, or too much
  happened): everything held may be stale. Without a last id there is no `reset`, and `resumed` is `false`.
- `event: engine` is an `EngineEvent` of `types.ts`. Bursts are merged: `mailChanged` of one account within a tenth of a
  second come as one with all its folders and conversations; of `syncStatus` and progress only the newest comes. An empty
  `folderIds` or `threadIds` means that nobody can say which, so any may have changed: when one of the merged events had no
  folders, there are none in the result, and an event without conversations is not merged with those that name some (both
  come).
- `event: setting` goes to every device after `settings_set`. `from` is the session that set it (`device` of
  `/api/session`; for an app its grant, the same for every token of it): a device leaves out its own. A setting larger than
  16 KB comes without `value`: read it with `settings_get`.
- `event: connect` `{"state":"…","ok":Account}` or `{"state":"…","err":{message,kind}}`: a sign-in started with
  `/api/connect` ended (below).
- `event: bye` (`data: {}`): this sign-in answers no more. A browser is signed out and does not come back. An app renews
  its token and comes back at once with its last id; it is signed out only when renewing is refused. (An app's token ends
  after an hour, and its stream within 20 seconds after that, never before.) A device that was signed out from another one
  hears nothing from that moment on: `bye` comes instead of the next event, or within 20 seconds when nothing happens. Any
  other end: come back, soon and with the last id.
- A comment every 20 seconds. Nothing for 45 seconds means that the connection is gone.
- At most 20 streams per person; a new one ends the one that has been quiet longest.

`POST /api/presence` `{"focused": true, "stream": "<stream of hello>"}` → 204; 404 when that stream has ended. Says whether
this window is in front (visible and focused). Say it after each `hello`, whenever it changes (`fetch` with `keepalive` as
a page is hidden or closed), and **again every minute** while it is in front: it counts for 150 seconds, so that a computer
that was put to sleep does not keep the phone quiet. While any window of the person is in front, nothing is pushed; that
window shows it. A window whose stream ended without a word counts for 10 more seconds: it is most likely on its way back,
and is told then of what it missed.

## Files

`POST /api/files?name=<file name>`, body: the bytes, any `Content-Type`. Up to **50 MB** each (413), and 500 MB waiting per
person (413). 507 while the server has no room.

```json
{"path": "upload:<id>/<name>", "filename": "<name>", "mimeType": "image/png", "size": 1234}
```

`path` is what commands take for a file; it is kept a day, longer while a draft or the outbox uses it. The name is cleaned
(separators, control characters, length), so use the one answered.

`GET /api/files/{id}/{name}`: a file a command made, or one sent before, always as a download (`no-store`). A day.

`GET /api/attachments/{id}` · `GET /api/inline/{message}/{cid}` (the content id percent-encoded, with or without `<>`).

- Shown in place: PNG, JPEG, GIF, WebP, AVIF, BMP, PDF, plain text, and audio and video browsers play. Anything else, HTML
  and SVG included, is `application/octet-stream` as a download. `?download=1` makes a download of any.
- `Range` (one range) and `If-None-Match` work.
- **Add `?v=`** with something that names the person and the message, such as `<user id>-<message date>`. Such an answer is
  cached for good (`private, immutable`). Without it the browser asks again each time (`no-cache`, 304), because ids are
  used again, and another person may sign in in the same browser.
- **`?keep=0`** instead, when the computer is not the person's own: `no-store`, nothing is written to its disk. It wins over
  `?v=`.

## AI

`POST /api/ai/run` `{"task": AiTask}` → `application/x-ndjson`, status 200, as it is written:

```json
{"event":{"type":"delta","text":"Hel"}}
{"event":{"type":"done","text":"Hello"}}
{"ok":"Hello"}
```

The last line is `{"ok":"<the whole text>"}` or `{"err":{"message","kind"}}`. Empty lines or spaces in between keep it alive.
Closing the connection cancels the run. At most 4 at a time per person (429).

## Adding a Google or Microsoft account

`POST /api/connect/{google|microsoft}` `{"hint": "someone@example.com"}` (or `{}`) → `{"url":"https://…","state":"…"}`. Open
`url` in a window of its own (open the window in the click, before asking for the url). It works for ten minutes, once, and
in the browser that asked for it; for the desktop app, in a browser where the same person is signed in.

A mailbox at Microsoft 365 that is shared with the person opens with an account of theirs that is here: the command
`account_add_shared` `{"id": 1, "mailbox": {"email": "info@example.com", "name": "Example"}}` answers with the account, or with
`null` as long as Microsoft has not asked them whether Envelope may open such mailboxes. Then it is this route, with the same
`mailbox` and the address of their account as the `hint`.

A phone lets an app hear nothing while that page is in front of it. Envelope there begins with `"phone": true`, the page goes
back to it (`io.github.burakgon.envelope:/signed-in`), and it asks how it stands: `GET /api/connect/{state}` → what the event
says, or `{"state":"…","back":false}` as long as nothing came of it (`true`: the person is back from the provider, and the account
is being added). 404 when there is no such sign-in of theirs, or not any more.

The provider comes back to `GET /connect/callback`, a page that shows a check mark or a cross, says how it went, and closes
itself:

- `window.opener.postMessage(message, <our origin>)` when there is an opener, and
- `new BroadcastChannel('envelope-connect').postMessage(message)`, for when the browser dropped it.
- When the app went to the provider in its own tab (phones, installed apps, blocked pop-ups), it puts `{"state":"…"}` into
  `sessionStorage['envelope.connect']` before it leaves. If that is this `state`, the page puts the message into
  `sessionStorage['envelope.connected']` and goes to `/` instead of closing.

```json
{"type": "envelope-connect", "state": "…", "ok": Account}
{"type": "envelope-connect", "state": "…", "err": {"message": "…", "kind": "cancelled|invalid|auth|network|error"}}
```

Both may arrive, and `event: connect` too: go by `state`, take the first. `cancelled`: the person said no there. In a browser
that is not signed in, the page goes to `/?next=/connect/callback?…` (encoded): sign in, then go to `next`.

## Agents

`GET /api/agents/log?agent=<id>&limit=100` → `[AgentEntry]`, newest first, of one or of all; `limit` up to 1000.

## Web push

- `GET /api/push/key` → `{"key":"<applicationServerKey, base64url>","apple":false}`; `{"key":null}` when this server has
  none. `apple`: whether it reaches iPhones and iPads, too.
- `POST /api/push`, body: `subscription.toJSON()` (`{"endpoint","keys":{"p256dh","auth"}}`) → 204. Again is fine. 400
  when the endpoint is not `https` on the public internet, or the person has 30 browsers already. The app on an iPhone
  says `https://api.push.apple.com/3/device/<token>` (or `api.sandbox.push.apple.com`), and makes the keys itself.
- `DELETE /api/push` `{"endpoint":"…"}` → 204.
- `POST /api/push/act/{button}`, `Authorization: Slip <slip>`, no body → 204: what a button of a notification stands for
  (`archive`, `read`, `complete`), pressed where the app does not run and nobody is signed in. 401 when the slip is not
  ours, is older than 30 days, or its device gets no notifications any more; 400 for a button the notification does not
  have. A 5xx or 429 may be tried again.

Pushed when no window of the person is in front, under the same settings as on the desktop (`notifications`,
`calendarNotifications`, `taskNotifications`, and each account's own). The payload is JSON for the service worker, which has
the words (`native.*` of the catalogs):

```json
{"type":"newMail","accountId":1,"count":1,"unread":7,"threads":[{"id":812,"from":"Maya Chen","email":"maya@example.com","subject":"…","snippet":"…"}],"slip":"…","silent":false,"at":1766680000000}
{"type":"followUp","threadId":812,"subject":"…","silent":true,"at":…}
{"type":"taskDue","taskId":7,"title":"…","dueAt":…,"silent":false,"at":…}
{"type":"reminder","eventId":3,"title":"…","start":…,"location":"…","silent":false,"at":…}
{"type":"sendFailed","outboxId":4,"error":"…","silent":true,"at":…}
{"type":"sendUnclear","outboxId":4,"subject":"…","silent":true,"at":…}
{"type":"gone","gone":["{\"mail\":812}","{\"task\":7}"],"unread":5,"at":…}
```

- `newMail`: up to 4 threads of `count`; `snippet` only when the list shows them (`previewLines` is not 0);
  `"machine":true` when it is not from a person. `unread`: how many are unread in the inboxes, for the icon.
- `silent`: no sound (`notificationSound` is off, or it is not worth one).
- `slip`: with one message (`count` is 1) and with `taskDue`: lets the buttons do their one thing, and nothing else.
- Texts are cut to fit; `location` may be null.
- `gone`, with any of them: what nobody needs any more, because it was read on another device or is done. Each is what the
  notification was about, as the apps write it; `{"mail":null}` stands for several messages together. A device takes those
  back that it was told of at `at` or before, and shows the new one. It is said again for twelve hours, as not every device
  hears everything.
- A message of the type `gone` shows nothing. Only our own apps get it (browsers have to show something for each), a few
  seconds after somebody read or did something, and no more often than the service likes: Apple hands over two or three an
  hour. It has `Urgency: normal` and `Topic: gone`, so that a newer one takes the place of one still waiting.

Apple does not carry web push to an app. It gets this around the same sealed message, which it cannot read either; a part
of the app opens it on the device. `about` is what the notification is known by there, as the app writes it.

```json
{"aps":{"alert":{"title":"Envelope","loc-key":"Something new is waiting for you."},"mutable-content":1,"sound":"default"},"about":"{\"mail\":812}","sealed":"<base64url>"}
{"aps":{"content-available":1},"sealed":"<base64url>"}
```

The second is the one that shows nothing: iOS wakes the app for it.
