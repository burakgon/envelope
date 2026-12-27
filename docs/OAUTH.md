# Signing in with Google and Microsoft

Gmail and Microsoft accounts are added through the provider's own sign-in page (OAuth 2.0 with PKCE). For that, the provider has to know the app: Envelope needs an **OAuth client id** for Google and one for Microsoft.

It is the server that signs in to Google and Microsoft, for every app and browser that uses it. So this is for those who [run a server](CLOUD.md) of their own; at https://envelope.bgnresearch.com it is done. It takes about ten minutes for each of the two and costs nothing. Without it everything else works: people sign in to Envelope with a passkey, and add mail accounts with a password or an app password (iCloud, Yahoo, Fastmail, any IMAP server, and Gmail, of which that brings the mail only).

The server reads them from its environment when it starts:

| Variable | Used for |
| --- | --- |
| `ENVELOPE_GOOGLE_CLIENT_ID`, `ENVELOPE_GOOGLE_CLIENT_SECRET` | Google |
| `ENVELOPE_MICROSOFT_CLIENT_ID`, `ENVELOPE_MICROSOFT_CLIENT_SECRET` | Microsoft |

The secrets are secret: they stay on the server, and in no app. Both providers need two redirect addresses (replace `envelope.example.com` with your server's name). The first is for signing in to Envelope, the second for adding a mail account.

## Google

1. Open the [Google Cloud console](https://console.cloud.google.com/) and create a project (or pick an existing one).
2. **APIs & Services → Library**: enable the **Google Calendar API**, the **People API**, the **Google Tasks API** and the **Gmail API** (used only for the vacation responder; mail itself goes over IMAP and SMTP).
3. **APIs & Services → OAuth consent screen** (Google Auth Platform):
   - User type **External** (or **Internal** for a Workspace-only setup).
   - Add these scopes under **Data access**:
     - `https://mail.google.com/`
     - `https://www.googleapis.com/auth/calendar`
     - `https://www.googleapis.com/auth/contacts`
     - `https://www.googleapis.com/auth/contacts.other.readonly`
     - `https://www.googleapis.com/auth/gmail.settings.basic`
     - `https://www.googleapis.com/auth/tasks`
     - `openid`, `email`, `profile`
   - While the app is in *Testing*, add the Google accounts you want to use under **Audience → Test users**.
4. **Clients → Create client**, application type **Web application**, with these **Authorized redirect URIs**:
   - `https://envelope.example.com/auth/google/callback`
   - `https://envelope.example.com/connect/callback`
5. **Branding**: home page `https://envelope.example.com`, privacy policy `https://envelope.example.com/privacy`, terms of service `https://envelope.example.com/terms`, and your domain under **Authorized domains**.
6. Give the client id and secret to the server as `ENVELOPE_GOOGLE_CLIENT_ID` and `ENVELOPE_GOOGLE_CLIENT_SECRET`.

Signing in to Envelope with Google asks only for name and address and works for everybody. Adding a Gmail account asks for more, and Google limits that:

- While the app is in *Testing*, only the test users you list can add their Gmail account, [100 at most, and each connection ends after seven days](https://support.google.com/cloud/answer/15549945).
- Published and not verified, it works for 100 people altogether, who see a warning first: **Advanced → Go to …** goes on.
- To let everybody in, have it [verified](https://developers.google.com/identity/protocols/oauth2/production-readiness/restricted-scope-verification). Because a server keeps mail read with a restricted scope (`https://mail.google.com/`), that includes a security assessment by a lab Google approves, [repeated every year](https://support.google.com/cloud/answer/13463816) and paid by you.

## Microsoft (Outlook.com, Hotmail, Microsoft 365)

1. Open the [Microsoft Entra admin center](https://entra.microsoft.com/) → **App registrations → New registration**.
   - Name: anything, e.g. *Envelope*.
   - Supported account types: **Accounts in any organizational directory and personal Microsoft accounts**.
   - Redirect URI: platform **Web**, `https://envelope.example.com/auth/microsoft/callback`.
2. In the new registration, **Authentication**: add `https://envelope.example.com/connect/callback` to the redirect addresses of the same platform.
3. **API permissions → Add a permission → Microsoft Graph → Delegated permissions**, add:
   `offline_access`, `openid`, `email`, `profile`, `User.Read`, `Mail.ReadWrite`, `Mail.Send`, `MailboxSettings.ReadWrite`, `Calendars.ReadWrite`, `Contacts.ReadWrite`, `People.Read`, `Tasks.ReadWrite`.
   For work or school tenants that require it, an administrator can **Grant admin consent** here.
   Shared mailboxes need `Mail.ReadWrite.Shared` and `Mail.Send.Shared` as well. Envelope asks for the two when somebody adds the first one, whether they are in this list or not. Add them if an administrator is to consent for everybody.
4. **Certificates & secrets → New client secret**. It lasts two years at most: write down when it ends, because nobody can sign in or stay connected with Microsoft after that.
5. Give the **Application (client) id** from the overview page and the secret's value (not its id) to the server as `ENVELOPE_MICROSOFT_CLIENT_ID` and `ENVELOPE_MICROSOFT_CLIENT_SECRET`.

Personal accounts (Outlook.com, Hotmail) work at once. For work and school accounts, Microsoft's [default policy](https://learn.microsoft.com/en-us/entra/identity/enterprise-apps/manage-app-consent-policies) lets only an administrator approve an app that reads mail, and an app without a [verified publisher](https://learn.microsoft.com/en-us/entra/identity-platform/publisher-verification-overview) is refused in more organizations still.

### Shared mailboxes

A shared mailbox, such as `info@company.com`, has no sign-in of its own. Envelope opens it with the account of somebody who may: in the [Microsoft 365 admin center](https://admin.microsoft.com/), under **Teams & groups → Shared mailboxes**, an administrator adds that person under **Read and manage** and **Send as**. It can take an hour until this works. Then **Settings → Accounts → Add a shared mailbox** in Envelope takes its address. Microsoft has no list of the mailboxes somebody may open, so the address has to be typed.

Microsoft [takes no file of 3 MB or more](https://learn.microsoft.com/en-us/graph/known-issues) in a mailbox that is not the person's own. Such a message goes out through the account that opens the shared mailbox. It is from the shared address all the same, but its copy is in **Sent** of that account. For another one in the shared mailbox, an administrator turns that on in the admin center: the mailbox, then **Sent items → Edit**.

### Aliases

Envelope finds the aliases of a mailbox at Microsoft 365 by itself. When a message is sent from one, Microsoft puts the main address in its place, unless an administrator has turned on **Turn on sending from aliases** in the [Exchange admin center](https://admin.exchange.microsoft.com/), under **Settings → Mail flow**.

## Troubleshooting

- *Google or Microsoft is not offered* — the server was started without that client's id or secret.
- *Google: "Access blocked: app has not completed the Google verification process"* — the app is in *Testing*: add the account as a test user (step 3), or publish it.
- *Google: "Error 400: redirect_uri_mismatch"*, *Microsoft: "AADSTS50011"* — one of the two redirect addresses is missing at the client, or is not written exactly as the server's address is.
- *Microsoft: "Need admin approval"* — your organization restricts user consent; ask an administrator to grant consent for the permissions above.
- *The tasks of a Google or Microsoft account don't show up* — that permission was not granted (Google lets people untick it). Everything else keeps working without it; **Settings → Accounts → Sign in again** asks for it. Check too that the Google Tasks API is enabled (step 2). The same goes for the calendar and the contacts.
