# Routes of `envelope-accounts`

Everything here is about people: sign-in, devices, agents and the authorization server. Types without a definition are
those of `src/lib/api/types.ts`. JSON is camelCase, times are unix milliseconds.

**Requests from the web app** need nothing special: the session is a cookie no script sees, and the browser sends
`Sec-Fetch-Site: same-origin` by itself. Bodies are JSON with `content-type: application/json`.

**Errors** have a 4xx or 5xx status and `{"message": string, "kind": string}`:

| Status | `kind` | |
| --- | --- | --- |
| 400 | `invalid` | Something in the request is wrong; the message says what |
| 401 | `signedOut` | Nobody is signed in, or no longer |
| 403 | `forbidden` | Not allowed: a wrong invite or recovery code, a refused passkey, another site's request, an agent's token |
| 403 | `signInAgain` | The person has to sign in again first, see below |
| 404 | `notFound` | |
| 429 | `tooMany` | Wait a little |
| 503 | `network` | The database or a provider does not answer; try again |
| 500 | `error` | |

One session or app may change something 120 times at once and once a second after that (429 `tooMany`); sign-ins, recovery
codes and consent pages are counted by address.

Unless it says otherwise, a route is for the person (the web app's cookie, or `Authorization: Bearer` of Envelope's own
app); an agent's token gets 403. `204` has no body. Fields of a body that are not known are ignored.

**`x-envelope-person: <CloudSession.user.id>`** may be sent with any request that belongs to a person. When somebody else is
signed in to this browser by now the answer is 401 `signedOut`, also from the other crates' routes and from sign-out (which
then leaves the other person's session alone).

**`signInAgain`.** What outlives a session, or can keep the owner of an account out of it, needs a browser that signed in
less than 15 minutes ago. Envelope's own app always gets this answer; it has to open the web app instead. These are

- `POST /api/recovery`, `POST /api/agents/tokens`
- `POST /api/passkeys/add/start`, `DELETE /api/passkeys/{id}`, `DELETE /api/identities/{id}`
- `POST /api/oauth/decision` with `allow: true`
- `DELETE /api/account`
- `/auth/{google|microsoft}/start?add=1`, which goes back with `signInError=again`

The web app asks the person to sign in again, by any way there is, and sends the same request once more. It leaves
`remember` out: the new session then lasts as long as the one before, and the notifications of this browser go on. It
compares `user.id` before it repeats anything: somebody else may have signed in. `CloudSession.device` is a new one.

## Session

| Route | Answer |
| --- | --- |
| `GET /api/session` | `CloudSession`, or 401 `signedOut` when nobody is signed in |
| `GET /api/session/methods` (anybody) | `SignInMethods` |
| `GET /api/session/fresh` | 204 when what needs a new sign-in would go now, else 403 `signInAgain` |
| `POST /api/session/sign-out` (anybody) | 204, also when nobody was signed in; with `Clear-Site-Data: "cache"` |

`CloudSession.device` is the `id` of the entry in `GET /api/devices` that has `current: true`.
`CloudSession.recoveryCodeAt` (`number | null`) is when the recovery code was made; null without one.

## Google and Microsoft

These are pages to go to (`location.href = …`), not to fetch.

`GET /auth/google/start?next=&invite=&remember=` · `GET /auth/microsoft/start?next=&invite=&remember=`

- `next`: where to go afterwards, a path of this origin with its query (`/oauth/authorize?…`); `/` without it.
- `invite`: the invite code; only new people need one.
- `remember=0`: not the person's own device, see below.
- `add=1`: adds this Google or Microsoft account as another way to sign in for the person who is signed in. The link has
  to be followed from the app itself (same origin).

The provider sends the browser to `GET /auth/{google|microsoft}/callback`, which signs in and redirects to `next`. When it
did not work it redirects to `/?signInError=<why>&provider=<google|microsoft>&next=<next>`, and so does `start` when it
cannot begin (too many attempts):

| `signInError` | |
| --- | --- |
| `invite` | New here, and sign-ups need an invite code: none was given, or it is wrong. Ask for one and start again with it |
| `closed` | New here, and there are no sign-ups |
| `cancelled` | The person said no at the provider |
| `expired` | It took too long (ten minutes), or was started in another browser |
| `taken` | With `add=1`: that account signs in somebody else |
| `again` | With `add=1`: the person has to sign in again first (`signInAgain`). Ask `GET /api/session/fresh` before |
| `failed` | Everything else |

**`remember`** (here, with passkeys and with the recovery code): when it is false the session's cookie ends with the
browser, and the session 12 hours after it was last used. When it is true both last a year from their last use. Without it
they do, too, except when the same person was signed in here already: then the new session lasts as long as that one.

## Passkeys

Every ceremony is two requests. `start` answers

```ts
{ id: string; options: { publicKey: PublicKeyCredentialCreationOptionsJSON | PublicKeyCredentialRequestOptionsJSON } }
```

and `finish` takes `{ id: string, credential: PublicKeyCredentialJSON }`: what `credential.toJSON()` gives, with
`PublicKeyCredential.parseCreationOptionsFromJSON(options.publicKey)` or `parseRequestOptionsFromJSON` before
`navigator.credentials.create({ publicKey })` or `get({ publicKey })`. An `id` works once, for ten minutes.

| Route | Body | Answer |
| --- | --- | --- |
| `POST /api/passkeys/sign-up/start` (anybody) | `{ name: string, invite?: string \| null }`: the person's name | as above; 403 with a wrong invite or without sign-ups |
| `POST /api/passkeys/sign-up/finish` (anybody) | `{ id, credential, remember?: boolean }` | `CloudSession`; signed in |
| `POST /api/passkeys/sign-in/start` (anybody) | nothing, or `{}` | as above, for any passkey of this site (`allowCredentials` is empty). For autofill add `mediation: 'conditional'` |
| `POST /api/passkeys/sign-in/finish` (anybody) | `{ id, credential, remember?: boolean }` | `CloudSession`; signed in |
| `POST /api/passkeys/add/start` | `{ name?: string \| null }`: the passkey's name, else "Firefox on Linux" | as above |
| `POST /api/passkeys/add/finish` | `{ id, credential }` | `Passkey` |
| `GET /api/passkeys` | | `Passkey[]`, oldest first |
| `PATCH /api/passkeys/{id}` | `{ name: string }` | 204 |
| `DELETE /api/passkeys/{id}` | | 204; 400 when it is the only way left to sign in |

## Recovery code

| Route | Body | Answer |
| --- | --- | --- |
| `POST /api/recovery` | | `{ code: string }`, like `7K3QF-9XH2M-0VWYT-B4C8D-ZN5RJ`. The earlier one stops working |
| `POST /api/recovery/sign-in` (anybody) | `{ code: string, remember?: boolean }`, however it is typed (case, spaces, dashes) | `CloudSession`; signed in. 403 when it is wrong |

## Other ways to sign in (new, not in `types.ts` yet)

| Route | Answer |
| --- | --- |
| `GET /api/identities` | `{ id: string, provider: 'google' \| 'microsoft', email: string \| null, createdAt: number }[]` |
| `DELETE /api/identities/{id}` | 204; 400 when it is the only way left to sign in |

## The person

| Route | Body | Answer |
| --- | --- | --- |
| `PATCH /api/account` | `{ name: string }` | 204 |

`DELETE /api/account` is the server's own: `Accounts::leave` ends the account, then the mailbox is erased, then
`Accounts::delete` forgets the person. It answers as sign-out does.

Whoever runs the server can do the same beside it, with its environment: `envelope-server people` lists the accounts and
`envelope-server remove <id>` ends one. There is no route for that.

## Invitations

For whoever may invite others: `CloudSession.user.mayInvite` says so, and everybody else gets 403. Whoever runs the server
gives that and takes it away again, with `envelope-server may-invite <id> yes|no`. It only counts where people come in by
invitation (`ENVELOPE_SIGN_UPS=invite`).

| Route | Answer |
| --- | --- |
| `GET /api/invites` | `CloudInvite[]`: those that wait for somebody, then those that somebody came with, each with the newest first |
| `POST /api/invites` | `{ invite: CloudInvite, link: string }`; the link is not shown again. 400 while fifty of them wait |
| `DELETE /api/invites/{id}` | 204: its link lets nobody in any more. 404 once somebody has come with it |

The link carries an invite code (`/?invite=7k3q-9xh2-m0vw`), which goes where any other invite code goes. It lets one person
in, within 14 days. The last one, `CloudInvite.expiresAt`, counts in full: the link works for a day longer.

## Devices

| Route | Answer |
| --- | --- |
| `GET /api/devices` | `CloudDevice[]`, the last used first |
| `DELETE /api/devices/{id}` | 204. The current one: the same as signing out |

## Agents

| Route | Body | Answer |
| --- | --- | --- |
| `GET /api/agents` | | `Agent[]`, newest first |
| `DELETE /api/agents/{id}` | | 204; its tokens stop working at once. The server's own route, see below |
| `POST /api/agents/tokens` | `NewAgentToken`; `expiresInDays` 1 to 3650, null for no end | `{ agent: Agent, token: string }`; the token (`env_…`) is not shown again. 400 with no scope, or more than 200 tokens |

`Agent.expiresAt` is null for agents that signed in with OAuth: they renew themselves, and end when unused for 90 days.
`GET /api/agents/log` belongs to `envelope-rooms`.

## The consent page

An agent sends the person's browser to `/oauth/authorize?<query>`. The server checks the request; a good one gets the web
app, which shows the consent page at that path. One that names no known client or a wrong redirect gets a plain page with
status 400, and so does any other bad one of a client on the web, with a link to go back to it: a link to Envelope must not
end on another site by itself. To programs on the person's computer and to apps the error goes at once.

`GET /api/oauth/request?<the same query>` (anybody; it says who is signed in) answers

```ts
{
  client: {
    /** What it calls itself. */
    name: string;
    /** Its website, as it says. */
    uri: string | null;
    /** The site that says so: its description is published there. Null when the name is only its own word. */
    host: string | null;
    /** Envelope's own app: ask shortly ("Sign in to Envelope on this device?"), no scopes, no accounts. */
    firstParty: boolean;
  };
  /** Where the answer goes. Always show it. `computer`: a program on this computer; `app`: an app by its link (`cursor`). */
  redirect: { kind: 'web' | 'computer' | 'app'; host: string };
  /** What it asks for; the read scopes when it did not say. `["app"]` for `firstParty`. Never tick `mail.send` for the person. */
  scopes: (AgentScope | 'app')[];
  /** What the person may allow, also when it was not asked for. Empty for `firstParty`. */
  offered: AgentScope[];
  /** Null: sign in first, then come back here (`next` = this path and query). */
  user: CloudSession['user'] | null;
  /**
   * What the person let this client do the last time, if that is still good. Start from its `accounts`, not from "all":
   * clients come back for one permission more. If none of these accounts is there any more, start with none.
   */
  before: { scopes: AgentScope[]; accounts: number[] | null } | null;
}
```

or 400 `invalid` with a message to show.

`POST /api/oauth/decision` (a browser that is signed in; with `allow: true` one that has just signed in, see `signInAgain`)

```ts
{ request: string /* the query, without "?" */, allow: boolean, scopes: AgentScope[], accounts: number[] | null }
```

answers `{ redirect: string }`; go there with `location.href`, also when `allow` is false. `scopes` may be fewer or others
than were asked for, not none (400); they and `accounts` do not matter for `firstParty` or without `allow`.

## The authorization server (agents and the apps)

| Route | |
| --- | --- |
| `GET /.well-known/oauth-authorization-server` | RFC 8414 |
| `GET /.well-known/oauth-protected-resource` · `…/mcp` | RFC 9728, `resource` is `<public url>/mcp` |
| `POST /oauth/token` | Form. `authorization_code` (with `code`, `client_id`, `code_verifier`, `redirect_uri`, and `device_name?` from Envelope's own apps) and `refresh_token` (`refresh_token`, `client_id`, `scope?`); `resource` optional in both. Answers `{access_token, token_type: "Bearer", expires_in: 3600, refresh_token, scope}` or `{error, error_description}` |
| `POST /oauth/register` | RFC 7591, public clients only; 201 |
| `POST /oauth/revoke` | RFC 7009: `token`, `client_id?`; ends the whole grant, 200 |

`scopes_supported` has the four that read, for programs that ask for everything listed, and in the authorization server's
document `offline_access` too: some programs ask for a refresh token only when they see it. It is no permission and shown
nowhere; everybody gets a refresh token, whether they ask or not.

These answer other origins (CORS) without credentials. Envelope's own apps are two clients with the scope `app`, and PKCE as
everybody: `envelope-desktop`, with the redirect `http://127.0.0.1:<port>/…` (or `localhost`, `[::1]`), and `envelope-phone`,
with `io.github.burakgon.envelope:/signed-in` and no other. Their access token is used as `Authorization: Bearer` on every
route above; signing out is `POST /api/session/sign-out` or `/oauth/revoke`.

**`device_name`** in the `authorization_code` request of these two, and of no other client: the name of the computer or phone,
any letters, cut after 64. The list of devices then shows "Envelope on <name>"; without it "Envelope on Linux" and so on, by the
`User-Agent` of that same request.

**A refresh token** can be sent again for as long as nothing that came of it was used, however late: a lost answer costs
nothing. Each time there is a new pair of tokens; earlier ones that nobody used are dropped when they are a minute old. The
first use of a new access or refresh token replaces the refresh token it came from. That one still gives new pairs for a
minute, for processes that share one stored token; after that it counts as stolen, and the whole grant ends. So store a new
pair before you use it, and never go back to an older one. `invalid_grant` is final (sign in again);
`temporarily_unavailable` (429, 503) is not. An app that refreshes more often than once a minute gets 429 before long.

## For the server

- `Accounts::router()` has every route above except the page `GET /oauth/authorize`: mount that with
  `accounts.authorize(query).await`: `Ok(())` serves the web app, `Err(response)` is the answer. It can make the server
  fetch a client's description, so call `accounts.may_ask(&headers, peer)?` before it (429 when an address asks too much;
  `peer` is the connection's `IpAddr`).
- `SameOrigin::new(&public_url)` is a layer for every router whose requests come with the cookie: unsafe methods, and
  requests that open a WebSocket, need `Sec-Fetch-Site: same-origin`, or the right `Origin` when that is absent. Requests
  with an `Authorization` header pass, because `who` then looks at nothing else.
- `Directory::who` answers from memory for up to 5 minutes. What is revoked in this process ends at once; a second process
  would notice within those 5 minutes. Whoever holds a connection open (an event stream, a WebSocket) has to ask `who` again
  now and then, as `envelope-rooms` does with every heartbeat, or the connection outlives its session.
- `Accounts::ready()` asks the database once a minute at most.
- `Accounts::just_signed_in(&headers)` is for routes of others that need a new sign-in; its error is an answer
  (`signInAgain`, or as from `who`). `Accounts::signed_out()` is the answer to signing out: 204, no cookie, no cache.
- `Accounts::remove_agent(&headers, id)` is the first half of `DELETE /api/agents/{id}`: the checks, the end of the agent's
  access, and `Who` it was for. The server then stops the mail it left in the outbox, and calls `stopped(id)`, or
  `stop_soon()` when that failed. That route needs the layer `to_the_end` (`axum::middleware::from_fn`), as every route in
  `Accounts::router()` has it: a handler is dropped when the browser goes away, and what it has revoked in the database
  would not end here.
- `Accounts::stop_ended(stop)` runs as long as the server does, and calls `stop(user, agent)` for every agent that loses
  its access early in another way: a code or refresh token that came twice, `/oauth/revoke`, signing itself out, or the
  201st agent. Each in a task of its own, and again until it has worked. The database notes them (`ended_agents`) in one
  step with their end, those of `remove_agent` too, so that the next server goes on where one was stopped or died. Not
  those whose time ran out: what they planned while they were allowed to still goes out.
- `Directory::mailbox_key` has `stop_ended` look at once when agents of that person are noted, and so has
  `Directory::agents_to_stop`, which says whether there are any. The key is asked for before a mailbox opens.
  `envelope-rooms` holds back mail of agents that is due by then, for half a minute and while the answer is yes, so that it
  is stopped even after the server was away for long.
- `Accounts::leave(user)` is the deletion, in one step with the key of the mailbox: nobody is this person any more when it
  returns. After an error it may have happened or not, so call it again. Then erase the mailbox and call `delete(user)`;
  `leaving()` lists those for whom that has not been done yet, for after a crash or after `envelope-server remove`; from
  then on they are not known in this process, either.
- `Config::cloudflare`: requests come through Cloudflare, so `CF-Connecting-IP` is the client's address (rate limits).
  Otherwise the address is the connection's: serve with `into_make_service_with_connect_info::<SocketAddr>()`.
