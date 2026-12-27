# Security policy

Envelope handles mail, calendars and account credentials, so we take security reports seriously.

## Reporting a vulnerability

Please **do not open a public issue**. Use GitHub's [private vulnerability reporting](https://github.com/burakgon/envelope/security/advisories/new) instead, or write to envelope@bgnresearch.com, with:

- a description of the problem and its impact,
- steps to reproduce (a sample message that triggers it is ideal),
- the Envelope version and your distribution, or for the web app the browser, the day and the time.

You'll get an acknowledgement within a few days. Once a fix is available we publish an advisory and credit you, unless you prefer otherwise.

## Scope

Particularly interesting areas:

- escaping the HTML mail sandbox, running script from a message, or loading remote content without consent;
- leaking credentials, OAuth tokens or message content to anyone other than the user's own providers and, with an Envelope account, our server;
- TLS or certificate validation problems in the IMAP, SMTP, DAV or HTTP clients;
- parsing bugs (MIME, iCalendar, vCard, IMAP responses) that crash the app or the server, or corrupt data.

### The hosted service

[envelope.bgnresearch.com](https://envelope.bgnresearch.com) is in scope: the web app, its API and the address for AI agents. Above all:

- reaching the mailbox, files, events or notifications of another person;
- getting into somebody's account, by way of passkeys, recovery codes, sessions, sign-in with Google or Microsoft, or the page that asks about an agent;
- an agent that does more than it was allowed: that reaches a mail account it was not given, or sends without the permission to send;
- making the server connect to private networks;
- passwords, tokens or mail in the server's answers to others or in its logs.

**Test only with your own accounts**, in Envelope and at the mail provider. Two accounts of yours are enough to show that one can reach the other. New accounts are by invitation for now, and you don't need one: the same server runs on [your own computer](CONTRIBUTING.md#the-server-and-the-web-app), which is the better place for anything that could break something.

Please don't:

- open, change or keep other people's data. If you come across some, stop there, delete what you have and tell us;
- run load tests, denial of service, or scanners and guessing that send many requests;
- send mail to people who did not agree to it, or try to deceive people, us included;
- test what isn't ours: Google, Microsoft, Cloudflare, AWS and mail providers have rules of their own.

Two things are known and [said plainly](README.md#where-your-mail-is), so they are not vulnerabilities by themselves: the server can open the mailboxes it keeps, and a message can mislead an agent into something the person allowed it to do.

## Supported versions

Only the latest release receives security fixes. The hosted service is updated by us; if you run the server yourself, keep it at the latest release.
