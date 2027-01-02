# Changelog

All notable changes to Envelope are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [semantic versioning](https://semver.org/).

## [Unreleased]

### Fixed
- On a phone, the page that Google and Microsoft lead back to has a button to Envelope, for browsers that do not go there by themselves.

## [0.17.2] — 2027-01-02

### Added
- On an Android phone, the page to sign in says as well when a newer version is there, and puts it in place.

### Fixed
- On an Android phone with Envelope's web app on the home screen, nobody could sign in to the app: the web app took the page, and the app went on as if nothing had happened. The page opens in your browser now, and Envelope takes its answer whichever way it comes.
- On an Android phone, signing in came to nothing if the phone had closed Envelope while the page was open.
- On an Android phone with that web app, the way back from Google or Microsoft ended nowhere: signing in with them failed, and the page for adding an account stayed open although the account was there.
- On Linux, two libraries that Envelope talks to the desktop with had flaws: another program of yours could have made it stand still or end ([RUSTSEC-2026-0752](https://rustsec.org/advisories/RUSTSEC-2026-0752.html), [RUSTSEC-2026-0751](https://rustsec.org/advisories/RUSTSEC-2026-0751.html)).

## [0.17.1] — 2027-01-01

### Fixed
- On an iPhone or iPad, Envelope closed when somebody pressed a notification, or *Archive* or *Mark as read* in it. Now the message opens.
- On Linux, the file of an earlier version stayed on the disk after every update, until the computer was turned off.
- On an Android phone with the light theme, the clock could not be read above the page to sign in.

## [0.17.0] — 2027-01-01

Whatever you do every day is a button you can see, on every screen.

### Added
- Below every message there are buttons to reply, to reply to all and to forward it. Above it, beside archiving, one deletes it, and where there is room another moves it to a folder.
- The settings have a button of their own: at the bottom of the side bar, and at the top of every page on a phone.
- Drafts, Spam and Trash stand in the side bar with the other places. On a phone, ☰ leads to all of them.
- What lies in Spam, in the trash or in the archive comes back with a button: *Not spam*, or *Move back to the inbox*. It is where the one for archiving is otherwise, and a message in Spam or in the trash also says below its subject where it is.
- A button beside the filter looks for new mail.
- *Select several*, in the menu of the filter and in that of a message, lets you choose messages one after the other, or all of them with one press.
- A new event opens at once with everything there is to say about it, and with a button that adds it to your calendar.
- *New contact* in People asks for a name and an address. On a phone it is the + at the bottom right.
- The large calendar can show a single day (D). Three days are now on X.
- Beside the mail, arrows lead to the week before and the one after.
- While you write, *Aa* opens everything for bold, lists and colours, and an answer below a message can be thrown away with a button, too.
- On a phone, an event and a task that lie open in the calendar have a button that closes them.
- On a Mac there is a menu *Message*, with the keys you know from Mail.

### Changed
- What an invitation asks you stands above its text, so that you can answer without looking for the buttons.
- Beside the clock of an iPhone Duo, the views of the calendar say what they are.
- Empty drafts and an empty trash say so.

### Fixed
- On a Mac the window could come back with its top behind the menu bar, where you could neither move nor close it, for example after you quit in full screen or worked with another display. It opens where you can take hold of it, and comes back into sight by itself.
- In a small window, the large calendar keeps all of its buttons in every language.
- A conversation opens only as far down as it has to, so that you still see what it is about.
- The button for archiving did nothing with a message that was in the archive already.
- Whatever you had chosen stays chosen when a new message arrives in the conversation.
- Screen readers no longer read out the key together with the name of a button, and say the names of places also where only their number is written.

## [0.16.0] — 2026-12-31

Everything moves more smoothly, on every system.

### Added
- On a phone, a button at the top left leads out of the settings, to the mailbox you came from. Pulling to the right and going back do it, too.

### Changed
- Whatever moves is drawn as often as the screen can show it, on Linux, on a Mac and on an iPhone. So far it was 60 times a second at the most, however fast the screen.
- A letter that opens, another account, the calendar and the settings take the processor much less than before, and are smoother on slower phones and computers, too.
- Pictures in messages load by themselves, unless you have chosen otherwise. In spam and in encrypted messages Envelope still asks first, and *Settings › Privacy* has it ask always.

### Fixed
- On a tablet, a tap on one of the tools of the page you write on could send the message.
- The menu of accounts opens exactly where its button is, and in every menu all signs and all words stand in one line. What stands at the edge of a phone's screen does so, too.
- What springs back after you pulled it goes on doing so when you touch it once more on the way.
- While nothing moves, nothing is drawn, which spares the battery. After the start that could go on for as long as Envelope was open, and the pictures in empty places were drawn all the time, seen or not.

## [0.15.1] — 2026-12-31

What you read on one device no longer waits for you on the others.

### Added
- A message you have read elsewhere takes its notification from your phones, and so does a task that is done, also while Envelope is closed there. iPhones and iPads are told only a few times an hour, so there it can take a while, or until the next notification.
- On an iPhone or iPad, Envelope is there when you share a photo or a file, which goes into a new message.

### Fixed
- The keys of a keyboard plugged into an Android phone or tablet work as soon as Envelope opens.
- A message saved as a file can be opened with Envelope on an iPhone without Apple's Mail, too.

## [0.15.0] — 2026-12-31

What you write stays in sight above the keyboard, on every phone and every tablet.

### Added
- A photo you attach shows what is on it, however it got there: chosen, dropped or shared from another app.
- The server can tell iPhones and iPads of new mail through Apple, for those who build the app for them, with a key of their own ([docs/CLOUD.md](docs/CLOUD.md)).

### Changed
- What you write in comes up together with the keyboard, on tablets and on the page to sign in as well, and the end of the message you answer stays in sight above it.
- Selecting messages on a phone puts the keyboard away.
- A menu or a question goes along when the button it belongs to moves.
- Your devices are listed in your language.

### Fixed
- Whoever goes to the search from the whole calendar, or from an open page in a narrow window, can type at once.
- On phones the field to search in has its right shape again.
- Subscribing to a calendar and looking for somebody’s key fit on the screen of a phone.
- The words at the top of a message’s menu fit in every language, and a menu low on the screen opens above its button.
- Where a phone has its clock at the side, the message no longer shows through behind it.
- A quick tap while a phone has much to do is not taken for a long one.
- Screen readers and voice control find rows, menus and switches where you see them, in Safari and in the apps for Apple’s devices.
- Signing out on a phone forgets where you were and what you had searched for, too.

## [0.14.0] — 2026-12-31

Envelope is an app for Android, too, and at home on phones that fold.

### Added
- Envelope for Android, from Android 10 on: open [Envelope-Android.apk](https://github.com/burakgon/envelope/releases/latest/download/Envelope-Android.apk) on your phone. New mail, reminders and tasks that are due reach you while it is closed, with Archive and Mark as Read. What you share from another app goes into a message, and addresses, invitations, contacts and saved messages open in Envelope. It keeps itself up to date: newer versions come by themselves and take over while nobody is looking.
- A phone that folds has room for two things, and Envelope uses it: your mail lies on the left, and on the right what you open. When nothing is open, it is your day that unfolds there, together with the phone. Stand it on the table half open, and your mail is above the fold and your day below it. In a browser, too, if it knows where the phone folds.
- On a phone with its clock at the side, as the iPhone Duo has it, and on every phone held sideways, what you press stands at the side as well, in the same order as at the bottom.

### Changed
- A notification of new mail shows how the message begins.
- Opening a notification of a conversation that has been deleted since says so.

### Fixed
- A notification never shows words of the message before the new one.
- A reminder ten minutes before an event says ten minutes, and not nine.
- Letters that are only written on a page of their own keep off its edge.
- After a look at another place, the inbox could begin with an empty row.
- Adding a Google or Microsoft account works out even if the connection breaks off while you are at their page.
- The picture for a day off can be seen again. It lay beside the window.
- On an iPhone the page no longer grows when you type the code from your mail.
- Screen readers read a letter in the list as what it is: who, about what and when.

## [0.13.0] — 2026-12-31

Envelope accounts are by invitation for now, and you can be the one who invites.

### Added
- Whoever runs the server can let people invite others. They find “Invite someone” in the settings: it makes a link that lets one person in within 14 days, and shows who has come with it. A link that nobody has used yet can be taken back.

### Changed
- A code that is not valid says that it may have been used already.
- On macOS before 26 the icon is the one by day everywhere.

### Fixed
- After a reload, or a restart for an update, the list is where it was. It had moved by a few rows, more so the further down one was.

## [0.12.0] — 2026-12-30

Envelope has a new icon: an envelope of glass with the Moon in it. By night the Moon is full, by day it is a new one.

### Changed
- The icon goes with the light and dark of what is around it: in the menu, the dock and the panel on Linux, in the tab of the browser, and on macOS 26 with the icon style chosen in System Settings.
- The icon in the panel and in the menu bar has the colour of the others next to it, and so has the one on a phone whose home screen gives all icons one colour.

## [0.11.4] — 2026-12-30

### Changed
- When nothing is left to do, you see a new picture of the two who live in Envelope. Tick off the last task of a list and watch where its box goes.

### Fixed
- A task you had ticked off and brought back with Undo still looked done.

## [0.11.3] — 2026-12-30

### Fixed
- A letter that is only just arriving while Envelope looks for new mail shows up a moment later. It could stay away until the connection to the mail server was made anew.

## [0.11.2] — 2026-12-30

### Fixed
- The hand that holds the Moon still, in the picture for when nothing is left to do, was a left hand on a right arm.

## [0.11.1] — 2026-12-30

Two new pictures, and a few repairs.

### Changed
- When nothing has a star and when nothing is left to do, you see new pictures of the two who live in Envelope. In one of them there is something to press.

### Fixed
- A press opens the letter you pressed, even if a new one comes in above it at that moment.
- The pictures in empty places are as large on an ordinary screen as on a sharp one, and smaller in a low window.
- On Linux, another program on the same computer could cut Envelope off from the desktop or use up its memory ([RUSTSEC-2026-0740](https://rustsec.org/advisories/RUSTSEC-2026-0740)). It no longer can.

## [0.11.0] — 2026-12-30

Envelope has a new interface, from the first page to the last setting, and it is an app for the Mac now, too.

### Added
- Your day lies beside your mail. A letter about Thursday shows you Thursday, with what else you have then. When you need more of the calendar, the day grows into three days, the week, the month or a list, and afterwards goes back beside the mail.
- An invitation shows its hour in your day, and when you accept, it flows into it. With “Another time” you propose one, or answer with times when you are free.
- While you write, Envelope looks for times: write “tomorrow at ten?”, and it says whether you are free then and offers to put it into your calendar. Dates in the letters you get can be pressed, too. It knows them in ten languages.
- Take a letter to an hour of the calendar, and it comes back at that hour. Or pull it to the right: the further you pull, the later it comes back, and the day beside it shows when.
- Everything moves from where it was to where it goes. A letter unfolds from its row and folds back into it, and one you send folds, becomes an envelope and flies off. You never have to wait for any of it, and if your system asks for less motion, there is less.
- Every account has a name, an icon out of more than 300, or a letter or picture of your own, and a pattern by which you recognize what belongs to it.
- On a phone, what you need most lies at the bottom, where the thumb is. The strip in the middle is your day, folded up: pull it up as far as you want to see of it. Pull a letter to the right to have it back later and to the left to archive it, pull an open one down to go back, hold one to carry it into an hour, and pinch the calendar from a day to a month.
- A tablet has the whole interface of a computer, made for fingers.
- One field finds letters, people, events, tasks and settings, and does what the mouse can: `/` or `Ctrl K`. It completes what you type, and the searches you star stay there.
- A long letter can be squeezed, until only what somebody wants from you is left.
- Without a connection, Envelope says so beside your accounts, and how many changes wait.
- Envelope is an app for the Mac, too, from macOS 13.3 on, with Apple silicon or an Intel processor: open [Envelope-macOS.dmg](https://github.com/burakgon/envelope/releases/latest/download/Envelope-macOS.dmg) and drag it to the Applications folder. It does there what it does on Linux, with an icon in the menu bar, and keeps itself up to date.

### Changed
- Some things have another name or place. What you snoozed and what waits to be sent both lie under Later. Tasks are under To do, contacts under People, subscriptions in Settings → Newsletters, and agents in Settings → Assistant.
- Newsletters and notifications lie in two bundles below what people write, instead of in tabs. Settings → Reading turns that off.
- Colors belong to people now. Envelope itself is dark or light, and no longer has an accent color.
- A letter opens beside the list, always. The reading pane below the list and the work week of the calendar are gone; weekends can be left out of every view instead.

### Fixed
- With every message you opened, some twenty others were fetched again. Now it is only what has changed, which saves data on a phone.
- What you did on a device whose sign-in had ended is sent once you are signed in again.
- A draft that the server refuses comes up again, with a word on why, and is no longer lost when you close it.
- A place says that there is nothing in it only once that is certain, and not while the first mail of an account is on its way.
- The clock in Envelope’s own words follows your language everywhere, with 24 hours or with AM and PM.
- A message that lies in two folders, such as one you sent to yourself, counts once in its conversation.

## [0.10.0] — 2026-12-27

Tasks stand at their time in the calendar, those of Google too, as far as Google tells it.

### Added
- A task with a time stands at its hour in the calendar, among the events, and takes as long as you give it. Drag a task onto an hour to plan it, to another day to put it off, or back above the hours to take its time away. Pull at its lower end to give it longer. In the month, too, tasks go to another day by dragging and keep their time.
- The day scrolls on when you hold something at its edge, so that an hour out of sight can be reached by dragging.
- A task that has a start and an end in Google Calendar is at that time in Envelope: once, and no longer as an event and as a task for the whole day. Move it in Envelope, and it moves in Google Calendar.
- Google does not tell other apps the time of a task that has no end; it says the day only. The calendar explains that once, and so does the task, with a link that opens it in Google Tasks.
- Every task can have a time and an end now, also those of Google, Microsoft To Do and Exchange, which take only the day from other apps. The time then stays in Envelope, on all your devices, and goes along when the day changes. The next one of a repeating task at Google gets the same time.
- Agents give tasks a time and a length in every list (`minutes`), and see which event is the time of a task (`task`).
- Agents see whether the size of an attachment is exact (`bytes_exact`). For most files it is now, without opening them first.
- Agents see how often Envelope looks at each account by itself (`expected_interval_seconds`), and an account counts as healthy only as long as it keeps to that. Yahoo is visited less often than the others: it locks out who comes too often.

### Fixed
- A task that has an end is late once that has passed, and not as soon as it begins.
- An event that goes over midnight no longer jumps a day ahead when it is dragged by the part on its second day.
- Messages with a file of 3 MB or more go out from shared mailboxes, too. Microsoft takes no file this large in one, so such a message goes through your own account, from the shared address all the same. Its copy is in Sent of your account, and the composer says so.
- A shared mailbox of which you may open only the inbox is no longer added, to stay without new mail afterwards. Envelope says what an administrator has to allow.

## [0.9.0] — 2026-12-27

Shared mailboxes and aliases of Microsoft 365, what’s new for everybody to read, and more that AI agents can do with your mailbox. They still have 24 tools.

### Added
- Shared mailboxes at Microsoft 365, such as `info@company.com`, open with your own account: Settings → Accounts → Add a shared mailbox. You read, search and sort their mail like your own and write from their address, and so can your agents. Their calendars and contacts are not shown. An administrator has to have given you access to the mailbox: “Read and manage” and “Send as” in the Microsoft 365 admin center.
- The aliases of a mailbox at Microsoft 365 are there to write from by themselves, as those of Gmail already were, and Envelope looks for new ones once a day. Microsoft puts the main address in the place of an alias unless your organization has turned on sending from aliases. The composer says so, Envelope looks at the first message you send from one, and it tells you when that has happened.
- What each version brought can be read in Envelope, under Settings → About → What’s new, and [on the web](https://envelope.bgnresearch.com/changelog), also without an account. In a browser and on a phone, too, Envelope now says once that it was updated.
- AI agents read PDF, Word, Excel, PowerPoint and OpenDocument attachments, page by page. What you would not see in a document, such as white words on a white page, is left out and counted. Each document is read in a process of its own that can take only little memory and time.
- They can fetch an attachment as the file it is, to work on it on their own computer, and put files from there into a draft. Both go by an address that is good for 15 minutes and for that one thing only. It ends with the agent’s access, and Activity lists each use.
- They get a message as it came: its original headers, and all of it as `.eml`, to archive it or as evidence.
- A search can list messages one by one instead of conversations, and says how many of both there are in all. “How many times has Ana written to me?” takes one call.
- They see whether each account is in step with its server: when it last was, how far behind it is, and what went wrong. While an account is still being imported, a search says that it doesn’t have everything yet.
- They can write from any of your addresses, aliases too, and change the sender of a draft. An alias you added in Gmail a moment ago is found.

### Fixed
- A search in one mailbox is about the message that was found. A conversation no longer counts because another message of it is in there, or unread, while the one found is in the trash.
- The size of an attachment is right before it is fetched, for Office files too.
- A draft with files too large for the Drafts folder at your provider is offered to it once, and no longer five times. It stays in Envelope.

### Security
- Another program running on your computer could cut the app for Linux off from the desktop with a single message, and its notifications and tray icon stopped working until the next start ([RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724), in the library zbus).

## [0.8.0] — 2026-12-27

### Added
- The app for Linux updates itself, without a click. It looks for a newer version every hour, downloads it while you work and changes over when you won’t notice: while Envelope is in the tray, or when it is in front and you have been away for half an hour or have locked the screen. To have the new version at once, one click is enough, and you see how far the download is. Afterwards the same conversation is open, and so is the message you were writing. Envelope then says once that it was updated, with a link to what’s new. As before, Settings → About turns all of this off.
- When a new version doesn’t run on your computer, the one before comes back by itself.

### Fixed
- The app for Linux scrolls smoothly on computers with NVIDIA’s own driver. Everything was drawn by the processor there: nine frames a second for a newsletter, in a window as large as a 4K screen. Now the graphics card draws, and the same newsletter keeps up with the screen. This takes Wayland and version 555 of the driver or newer; elsewhere nothing changes. Should it fail on a computer, the next start draws as before.
- The window has Envelope’s icon in the window switcher and the overview of Plasma, and no longer the one of Wayland. The icon also shows from the first start on, and not only after you log in again.
- Invitations, changes and cancellations that Envelope sends by mail for a CalDAV calendar are in your language, with the date as it is written there. Before, they were in English for everybody. By [@juanjoballesteros](https://github.com/juanjoballesteros), thank you! ([#9](https://github.com/burakgon/envelope/pull/9))
- Notifications of the web app and on phones: when two reports of new mail arrive at the same moment, all of the mail is counted, and no longer only that of one of them. Now and then a click on one of two such notifications did nothing.

## [0.7.1] — 2026-12-26

### Added
- The calendar, contacts and tasks of Infomaniak. They have another user name and password than the mail there, which you can enter when you add the account or later: the calendar, the contacts, the tasks and Settings → Accounts say what is missing and have a button for it. Any other calendar server that doesn’t accept the sign-in of the mail is offered in the same way, for example where each use has its own app password.
- When the server of a calendar or address book doesn’t accept the sign-in any more, Envelope says so and asks for a new one. Until then it is asked less and less often, so that it doesn’t lock you out.

### Changed
- AI agents: a search says which message of a conversation matches, who wrote it and when, and the newest match comes first. Ask for the last mail from Ana, and it is found at once, also where somebody else answered since.

### Fixed
- The reading pane no longer flickers. A newsletter shrunk to fit the pane, and about as tall as it, went back and forth between two sizes until you resized the window. Messages with other styles for a short and a tall page did the same. ([#7](https://github.com/burakgon/envelope/issues/7))
- A message made as tall as its window no longer grows when you open it, and has no empty space below it.
- A search finds a conversation of which you deleted a message. Before, the messages that were still there were hidden as well.
- “You’re all caught up” no longer shows for a moment while the first mail of a new account is on its way.
- A calendar server whose address you change in the settings of an account is used at once. Before, Envelope went on with the calendars of the old one. Those of a server you take out go away.

## [0.7.0] — 2026-12-26

Envelope becomes one account with the same mailbox on every device. The app for Linux needs one now too, and begins with an empty mailbox: add your mail accounts to it once more.

### Added
- An Envelope account, and with it the same mail on every device. Sign in at https://envelope.bgnresearch.com with a passkey, Google or Microsoft, and add your mail accounts and calendars once. A server then syncs, searches and sends, also while your devices are off, and the app for Linux and every browser show the same mailbox, as it is at that moment. The server keeps a copy of your mail for this, encrypted with a key of your own. It has to be able to open that copy to do its work: this is not end-to-end encryption. New accounts are by invitation for now.
- Envelope on phones, in the browser or installed from there as an app: one screen at a time, with Mail, Calendar, Contacts and Tasks at the bottom. A swipe archives a conversation or marks it read, or does what you choose in Settings, and notifications of new mail and reminders come also while Envelope is closed (on an iPhone or iPad once it is on the Home Screen).
- The app for Linux keeps the lists and conversations you opened, and so does the web app on devices you call your own. They show at once, also without a connection, and what you archive, move, label, snooze or write meanwhile reaches the server when you are back. On any other device nothing is kept, and you are signed out when the browser closes.
- Settings → Envelope account has your passkeys, a recovery code to write down for the day they are all lost, and a way to delete the account with everything kept for it. Settings → Devices lists where you are signed in, and signs you out there. Before you add a passkey, make a recovery code or a token, let an agent in or delete the account, Envelope asks you to confirm that it is you, if you signed in more than fifteen minutes ago.
- AI agents such as Claude, ChatGPT and Hermes can work with the mailbox of an Envelope account, over MCP. A page asks you what each one may do (read mail, organize it, write drafts, send, see or change the calendar, contacts and tasks) and with which of your mail accounts. Sending is off unless you tick it, and mail from an agent waits a minute in the Outbox, where you can stop it. Settings → Agents shows what each one did, takes its access back, and makes tokens for scripts. How to connect them is in [docs/AGENTS.md](docs/AGENTS.md).
- The server is in the repository, for those who would rather run it themselves: [docs/CLOUD.md](docs/CLOUD.md) and [infra/README.md](infra/README.md).
- A draft that is open on several devices, or that an AI agent changes, shows what was written last. Written on two at once, both versions are kept.
- While the history of a mailbox is fetched, a line above the list says how much of it is here, on phones too, and that it goes on when Envelope is closed. A list that is still empty says so as well, or what is in the way, and no longer that you are all caught up.
- A Gmail account that was added with an app password brings its mail only. The calendar, the contacts, the tasks and Settings → Accounts say so, and offer Google’s own sign-in, which brings the rest. The mail that is here stays.

### Changed
- The app for Linux is one file, an AppImage that runs on every distribution. The first time you start it, it puts itself into your menu, and from then on it keeps itself up to date: it fetches newer versions, takes only those signed by this project, and offers to restart. Settings → About turns that off. There are no `.deb` and `.rpm` packages any more. If you have one, remove it (`sudo apt remove envelope`, `sudo dnf remove envelope`) after downloading the file.
- The app for Linux signs in to an Envelope account, through your browser, and has no mailbox of its own any more. It no longer syncs on your computer, and uses no battery for that. A mailbox that an earlier version kept there is not moved: it stays where it is, in `~/.local/share/envelope`, and is not used. What was only in it (tasks and contacts that belong to no account, rules, templates, signatures) has to be made again.
- When the pictures of a message are shown, all of them load at once. Before, each loaded as you came to it, which told the sender how far you had read.
- Fonts and style sheets from the web are not loaded any more, also when pictures are shown. In a draft that was begun in another app, pictures from the web wait for a click.

### Removed
- Settings → Advanced, with OAuth clients of your own for Google and Microsoft: it is the server that signs in there. AI providers on your own computer, such as Ollama, can't be reached from a server; one you run yourself can be told to.

### Fixed
- Mail at Gmail shows in the inbox and under its labels. It was fetched, but Envelope did not understand how Gmail writes the labels, and no list had it.
- An account at Gmail that was added as any other mail server, with an app password, is treated as Gmail’s. What was archived, moved or labeled in Envelope did not reach Gmail.
- Gmail with “Show in IMAP” turned off for All Mail works: its labels are folders then, and Envelope says why archived mail is missing. No mail was fetched before.
- Mail that is moved, marked or deleted right after it was moved ends up where you put it, also with mail servers that do not say what became of the first move. The second one was lost.
- A draft or the copy of a sent message that waited for a connection reaches the server when it is back. It was dropped.
- Yahoo and AOL: the inbox is fetched to its end and new mail arrives. Yahoo refuses to say what changed since the last time, though it seems to offer that, and Envelope left the inbox alone from then on.
- A mail server that lets nobody sign in for a while, because there were too many sign-ins, gets the break it wants, and Envelope says so. It asked for the password again, and kept trying, which made the wait longer.
- Yahoo and AOL end every connection after five minutes, and let nobody in who comes back too often. Envelope comes back every quarter of an hour, and at once when you look at it or change something, without calling the server out of reach.
- What other apps mark as read or starred shows in old messages too, not only in the newest 2,000 of a folder, with mail servers that do not say what changed.
- An address at Infomaniak, or at a domain whose mail is there, finds its servers by itself. For other domains the search for servers takes less time.
- Which password a provider wants, as Yahoo, iCloud and Infomaniak want one of their own, is said in your language when you add an account. It was in English where the servers had been found by themselves.
- An inbox that the mail server does not let Envelope read is no longer shown as up to date.
- What you type right after R, A or F goes into the reply. While the reply was still opening, the first letters were lost or taken for shortcuts: E archived the conversation. And on a busy computer the cursor could jump to the start in the middle of a word.
- A message opens after a long pause without an error: the connection for that had been closed by the server meanwhile.
- A Microsoft 365 series that is kept in UTC, and moved to another day, no longer shifts by the hours between UTC and where you are.
- A message could arrive twice. When Envelope or the computer stopped in the middle of sending it, or the connection broke off before the mail server had confirmed it, Envelope sent it again. Now it looks for the message in Sent for a while, and if it isn't there, leaves it to you whether it should go again. A slow mail server is given as long as mail servers may take, rather than a minute.
- Deleting one day of a series on a Microsoft 365 calendar deletes that day only. The whole series was deleted there, for everybody invited to it.
- Changing all events of a series from one that is not the first keeps the earlier ones. The series began anew at the one that was open, even if only its title was changed, and all events before it were lost. Calendars at Microsoft 365 and Exchange were not affected.
- Moving one event of a series, or it and the following ones, to another calendar moves only those. The rest of the series was deleted.
- An event that repeats on a weekday or a day of the month repeats on the new day when all of them, or this and the following ones, are moved to another day. Only the first one went there, and the others stayed.
- Changing this and the following events of a series with a fixed number of events no longer makes it longer, and days that were taken out of it stay out.
- Guests hear once of an event on a CalDAV server that tells them itself, as Nextcloud can. Invitations, changes, cancellations and answers went out twice, from the server and from Envelope.
- An outgoing mail server that takes a message and then does not answer holds up the mail of its own account only. That of your other accounts waited with it, for up to 20 minutes.
- A message shows on the page its sender made for it. A background, text colour, font or direction set for the message as a whole was lost, and white text could end up on white.
- The plain text that goes along with a message you send reads as the message does: empty lines between paragraphs, marks and numbers for lists, `>` before what is quoted, and where links lead. It ran together before, and some mail programs show nothing else.

### Security
- Four things now keep a message from running a script, each of them enough by itself, and the tests show some hundreds of hostile messages to each one alone. A message's styles are gone over before they apply, so that which pictures load can't depend on what is written or quoted in it: that would tell its sender.
- Names, subjects and text in desktop notifications show as they were written. Many desktops take them for markup, with which a sender could put links and pictures into the pop-up.
- Calendars, contacts files, keys, certificates and encrypted messages made to keep Envelope busy, fill the memory or end it with a crash are read only up to limits that real ones don't reach.
- A reply or a forward keeps the look of the message it quotes, and leaves behind what the sender hid in it: tracking pixels, hidden text, forms and scripts. The same goes for what AI agents write.
- Envelope no longer follows a calendar or contacts server from an encrypted address to one that is not. Your password could have been read on the way.
- The library that sends mail (lettre) is at 0.11.26, which closes five published holes. One of them let a text of nothing but short lines keep a processor busy for seconds.

## [0.6.1] — 2026-12-08

### Changed
- Keeping on in the tray (Settings → General → Keep running in the background), Envelope lets go of its window once it has been hidden for five minutes and nothing in it would be lost: nothing being written, edited or asked, no Undo on screen, nothing typed and not yet added. Opened again from the tray, a notification or another launch, the window is made anew, as it was: the same view, mailbox, inbox tab and search, and the conversation that was open (new mail in it still unread). Started at login, Envelope makes no window until it is wanted. Measured in the tray: about 165 MiB once the window is let go of, instead of 290 MiB with it hidden, and 80 MiB started at login and not opened yet.
- Starting Envelope while it runs (from the menu, a `mailto:` link or a file) hands over to the running Envelope before GTK starts, and passes on the launcher's activation token, with which the desktop can bring its window to the front on Wayland. An Envelope from before this version, still running after an update, is reached the same way.
- Links (in a message, an event, a release note), attachments and folders open through the desktop's own launcher, as GTK apps do, with that activation token too. Only web, mail and phone links leave Envelope, checked in the program itself wherever the link comes from. Apps that the AppImage opens no longer inherit the folders it points to its own libraries, modules and data.
- 24 fewer libraries are built in: a second D-Bus library, and the async runtime that came with it, that only two helpers for the above needed.

### Fixed
- The number of unread messages shows on Envelope's icon in KDE Plasma's task manager, Dash to Dock and other docks that read it, and stays right while Envelope runs in the tray. It reached a dock only on the Unity desktop before.
- Clicking an event's reminder shows the event's day in the calendar, rather than only bringing the window up.
- A message that could not be sent says so in a desktop notification when Envelope's window is not on screen, where the toast saying so went unseen.
- After an attachment is saved, Show opens the folder it was saved to, with the file selected, instead of Envelope's own attachment cache.
- Reading HTML mail no longer keeps every message's pictures in memory until the web view happens to collect its garbage. After 240 newsletters with pictures, Envelope settled at about 220 MiB instead of 305.

## [0.6.0] — 2026-12-07

### Added
- Zoom: Ctrl + and Ctrl − make everything larger or smaller, in every window, and Ctrl 0 goes back to 100%; a toast says how far, with Reset. Settings → Appearance → Zoom and the command palette (Zoom in, Zoom out, Actual size) do the same, and the level is kept for the next start.
- Export messages… in a folder's menu writes its messages to an mbox file, oldest first, which Thunderbird, Apple Mail, mutt and Import messages… read; from an IMAP server all of them, mail older than what was downloaded too. The toast counts how far it got, and Cancel stops it without leaving a file behind.
- Save as… in a message's menu writes the message as it came to a file of its own (`.eml`), which mail apps open.
- A link in a message has a menu of its own on right-click: Open link (Write to, Call) and Copy link address (Copy address).
- Events added from a calendar file (`.ics`) and people from a contacts file (`.vcf`, `.csv`) can be gone to from the toast that says so: Show in calendar, on the day of the first of them, and Show in contacts, with one person opened.

### Changed
- A quieter look, everywhere. Neutral greys with one accent color, kept for what it means: the main button, what is selected, focus and links. Gradients, glows, colored tiles behind icons, pill-shaped badges, headings in capitals and buttons that shrink when pressed are gone; surfaces are flat and parted by hairlines, with shadows only under what floats (menus, dialogs, toasts); corners, type sizes and weights follow one scale. Conversations, the reading pane, the sidebars, the composer, menus, dialogs, the command palette, toasts, the calendar, tasks, contacts and Settings all follow it, light and dark.
- The default accent is blue instead of violet; an accent chosen in Settings → Appearance is kept. Every accent offered keeps white text on it and text beside it readable (4.5:1) in both themes.
- Accounts, calendars, task lists and subscribed calendars take a calmer set of colors, blue first. Those that still have a color Envelope chose by itself move to the calmer color of the same hue, once, when this version first starts: the violet of earlier versions becomes blue, and sky blue becomes teal so that two accounts stay easy to tell apart. Colors you picked yourself, and colors from a calendar or task server, stay as they are.
- Adding an account lists the providers by name instead of as tiles with home-made letter logos. The page in the browser after signing in with Google or Microsoft follows the browser's light or dark theme.
- The logo in the app is drawn in one ink, the color of the text around it, and the app icon is a flat blue tile with a white envelope instead of a violet gradient with a sparkle.
- Each part of the app and of the libraries it uses is compiled as one piece, which lets the compiler share and leave out more code: the program is a fifth smaller in the deb, rpm and AppImage (59 MiB instead of 74 MiB) and an eighth smaller in the Arch package (50 MiB instead of 57 MiB).
- Envelope is built and tested with Bun instead of Node.js and npm: building from source needs Bun 1.4 or newer (`bun` on Arch) and no Node.js, and installing the interface's packages takes under a second.

### Removed
- The Flatpak manifest, and what Envelope did differently inside Flatpak: starting at login through the Background portal, and leaving updates to Flathub. A Flatpak brings its own runtime and libraries, which costs disk, memory and start-up time a mail client does not need; Envelope comes as .deb, .rpm, AppImage and for Arch.

### Fixed
- An event planned in your own time zone, under another name for it (Asia/Kolkata and the older Asia/Calcutta, Europe/Kyiv and Europe/Kiev), showed its time a second time as if it were somewhere else. The web view keeps a zone's name as it is given, so the two names were taken for two zones; they are one now.
- An account's name in the mail and task sidebars, the month above the small calendar and every command in the command palette sat a few pixels above the dot, arrows, icon or shortcut beside them, and in the reading pane an account's name sat lower than the labels beside it.
- In a language other than English, a message encrypted to an OpenPGP key not on this computer was explained in English, and so was a wrong passphrase, when unlocking a key or importing one. Both are said in the interface's language now, and such a message offers Import key…, as S/MIME mail offers Import certificate….
- Import certificate… on S/MIME mail that could not be decrypted opened the OpenPGP part of Settings → Encryption; it opens the S/MIME part now.
- A message sent without a connection to the server waited in the Outbox, but said "Message not sent" in red with the technical reason at each of its tries for an hour, the Outbox called it scheduled, and it went only at its next try, up to a quarter of an hour after the connection was back. Now it says once that it waits, the Outbox says why and when it tries again, and it goes as soon as its account reaches the server again.
- A toast stayed up after its button was used (Show in folder, Open); it goes with it now, unless it has more to say (Reset in the zoom toast says 100%) or the work it reports goes on until Cancel has stopped it.
- A `mailto:` link from another app (or New message in the tray) while a dialog such as Settings was open put the new message behind it, out of sight. It opens in a window of its own then, and so does one followed in a message opened from a file.
- `mailto:` links lost part of what they asked for: a + in an address after `cc=` or `bcc=` became a space (alex news@example.com, and 1+1 in a subject 1 1), and `Subject=`, `Cc=` or `Body=` with capitals, as mailing list archives write them, were left out. `to=` is taken as well now, and a name written with the address.
- With one account, its Inbox, Drafts and Sent at the top of the sidebar had no menu, so Mark all as read, New subfolder and Import messages were out of reach for them, and the Inbox took no conversations dragged onto it. They act as those folders now; with more accounts, All Inboxes takes dragged conversations, each into its own account's inbox.
- Right-clicking where the interface has no menu of its own opened the web view's, with Back, Forward and Reload, which started the interface over. That menu now shows only in fields being typed in (spelling, cut, copy and paste) and on selected text (copy), in messages too.
- Files under a kilobyte were "672 byte" in English (and "672 o" in French): bytes are written out now, "672 bytes".
- Mail laid out for a fixed width, as many newsletters are, was cut off at the right in a reading pane narrower than it — on a laptop, a screen scaled up or beside a widened conversation list. It is shrunk to fit now, as phones do, down to half its size.

### Security
- OpenPGP is handled by rpgp 0.22. Before it, a message with several signatures could have one of them checked against the hash meant for another, armored and clear-signed text took far longer to read than its length called for, and encrypting to a malformed X25519 key that gives an all-zero shared secret went ahead; it is refused now.
- Sending mail uses lettre 0.11.25. With 0.11.23 a man in the middle could forge the server's replies around STARTTLS, a lone line break in a message could smuggle in SMTP commands, mail for an address with a quoted local part (`"john doe"@example.com`) went to another address, and a hostile server could exhaust memory or stop the sending with a crash.
- DOMPurify, which cleans mail's HTML, is at 3.5.1, past an advisory for a setting Envelope does not use (`SAFE_FOR_TEMPLATES`); cookie, url and serde_json are updated past their advisories too.

## [0.5.0] — 2026-10-30

### Added
- Search options under the search box (the sliders button beside it): from, to, subject, words, a period (the last week, month or year), the folder on screen (in its own account, with the new `account:` operator), and attachments, unread, starred or from a VIP. They write the query in the search language, so it can be read, changed and saved, and they open on the search in the box to change it.
- Saved searches: Save search beside a search keeps it in the sidebar under a name, where a click runs it again; right-click, Shift+F10 or the Menu key renames or deletes it (with Undo).
- Recent searches below the empty search box, and people from the address books and recent mail after `from:`, `to:` or `cc:`; the Down arrow goes into them.
- Search results show the folder each conversation is in.
- VIPs: Add to VIPs in a message's menu, a conversation's right-click menu, the command palette or on a contact's page. Their conversations are gathered under VIPs in the sidebar, a crown marks their messages, `is:vip` (and From a VIP in the search options) finds them, and Settings → Notifications lists them with Remove.
- Notifications for mail from VIPs only, per account; with "Mail from people only", a VIP's mail notifies even when it was sorted as a newsletter.
- Notifications play the desktop's sounds: the new-mail sound for mail, the alarm for event reminders and tasks that come due (Settings → Notifications → Sound).
- Birthdays from the address books appear in the calendar (Contacts → Birthdays in its sidebar, which can hide them), with the age turned and a way to the contact; February 29 falls on the 28th in other years.
- Week numbers (Settings → Calendar → Week numbers): ISO 8601 numbers in the month view, the mini month, and above the day and week views.
- Envelope says when a newer version is out: once a day it asks GitHub's public list of releases (nothing about you or your mail is sent), and a notice in the sidebar opens the release page or is put away until the next version. Settings → About turns it off and checks on request; Flatpak installs leave it to where they were installed from.
- Importance, as Outlook marks it: mail its sender marked important shows a red ! in the list and "High importance" (or "Low importance") on the message, from IMAP servers (`Importance`, `X-Priority` and friends), Microsoft 365 and Exchange alike; the composer marks a message important with the ! beside its buttons, or low or high in the Send menu. Mail that arrived before keeps no mark.
- Subscriptions (the newspaper button in the Newsletters tab, or Manage subscriptions in the command palette): every newsletter and mailing list that writes to you, the busiest first, with how many conversations and unread ones each has. Unsubscribe in one click where the list allows it, archive what a list left in the inbox, delete all of its mail (asking first), block it, or show its conversations.
- S/MIME, as Outlook and most companies use it: signed and encrypted messages (also opaque signed ones, AES-GCM and old 3DES mail) are opened, and their signatures checked. A signature shows as verified only when the message is unchanged and the certificate valid, meant for e-mail, vouched for by an authority this computer trusts and made out to the sender's address; otherwise it says which check failed, with the certificate on request. Mail encrypted to a certificate that isn't here says so and offers to import it.
- S/MIME certificates in Settings → Encryption: import yours from a `.p12` or `.pfx` file (its password is asked in the app), save and delete certificates, and import other people's. The certificates of people whose signed mail verifies are kept, so you can encrypt to them.
- The composer signs and encrypts with S/MIME: per message, OpenPGP or S/MIME, with S/MIME the default when you reply to S/MIME mail or have a certificate and no OpenPGP key. Encrypted mail is encrypted to your own certificate too, so Sent stays readable, and encrypted drafts are stored encrypted to it.
- Contact groups: each address book's groups are listed under it in Contacts with how many people are in them, and choosing one lists its people; a contact's page shows the groups they are in. Write to group starts a message to everyone in it, and typing a group's name in To, Cc or Bcc offers it next to people ("Design team · 5 people"), adding each member's address once. Groups on this computer and on CardDAV servers are made (New group…, or the + beside an address book), renamed and deleted, and people added (Add people…) or taken out, offline too; new groups are written the way the address book's groups already are (Apple's way on iCloud). Google's labels and Exchange's personal distribution lists are listed and can be written to, and are changed in Google Contacts and Outlook.
- A View menu in the list's header (also in the command palette and Settings → Appearance) for the reading pane: on the right, below the list (with a divider to drag), or off, where the list fills the window and a conversation opens in its place with Back. Below 1000 pixels the list and the conversation still take turns.
- Group into conversations can be turned off (View menu, command palette, Settings → Appearance): the list then has a row for each message, newest first, and archive, delete, move, label, read, star and select all take the messages chosen, leaving the rest of their conversations where they are. Snooze, mute and follow-up reminders still apply to the whole conversation. An open message says how many messages its conversation has.
- Lists sort newest first, oldest first or by sender (whom a conversation is with, without case or accents), from the View menu or the command palette. Each folder keeps its own order; paging stays fast in every order.
- Conversations open in a window of their own: double-click a row, press Shift+Enter, or choose Open in a new window in the reader's toolbar, a conversation's right-click menu or the command palette. Escape closes it. With conversations off, an open message links to its conversation, which opens in one.
- A message being written pops out into a window of its own (the button beside Minimize, and the one on a reply under a conversation). Closing that window, however it is closed, keeps the draft. Windows of their own open at the size the last one had, follow settings changed in another window, and hand what was done in them, with Undo, to the main window; notifications, `mailto:` links and files still open in the main window.
- Propose new time… on an invitation: a day, a start and an end (the end keeps the meeting's length as the start moves) and a note. The proposal goes to the organizer with Maybe as your answer, or No if you had declined, as Outlook does it — through Exchange (2013 SP1 and later) and Microsoft 365 for their meetings, as an iCalendar proposal otherwise. It is offered for single meetings and single occurrences, not for a whole repeating series or all-day events, nor when the organizer asked for no proposals.
- A time proposed for one of your meetings shows as a card in the message: who proposed it, the new time against the current one, their note and whether you are free then. Accept moves the event (or that occurrence) and sends the update to everyone invited; Decline tells them it stays. A proposal for an event that has changed since, or is gone, says so instead.

### Fixed
- Moving or changing one occurrence of a Microsoft 365 series kept its old time (the change went to the whole series, with only its title and notes); it now changes that occurrence, the whole series moves as far as the occurrence was moved, and "this and following" ends the series before it and starts a new one.
- A Microsoft 365 series ended before a day's occurrence kept that occurrence, because Microsoft's end date takes in the whole day.
- Enter in the command palette could run the row under a resting mouse pointer instead of the best match.
- Dragging the edge of the conversation list over an open message no longer stops resizing it halfway.
- Undoing a send with `z` after the message had already gone out says so, instead of opening it again as a new draft.
- A few German texts (blocked senders, account alerts) addressed the reader as "du" instead of "Sie" like the rest.
- Answering someone else's invitation on an account with a CalDAV calendar sent their meeting to the other guests again, as an invitation from you.
- Messages signed with S/MIME showed an `smime.p7s` attachment, and S/MIME encrypted or opaque signed ones looked empty with an `smime.p7m` attachment.

## [0.4.0] — 2026-10-29

### Added
- Drafts open in the composer: from Drafts, from a draft in a conversation (it opens under it), after a restart, and when they were written on another computer or phone, attachments included. Saving such a draft replaces its copy on the server, and sending or discarding it deletes that copy. Drafts kept only on this computer are listed in Drafts too, marked as such.
- Formatting in the composer: text color, highlight, size and alignment, clearing formatting, and inserting pictures. Pictures, pasted ones too, go along as inline parts that every mail program shows.
- Forward as attachment, in a message's menu and a conversation's context menu.
- Save all… for messages with several attachments: they are saved into a folder at once, and Show in folder opens it.
- Send asks first when an address doesn't look complete (Edit or Send anyway), and when the text mentions an attachment but nothing is attached (Attach or Send anyway), with the words for it in every interface language.
- Links in messages show where they go in a small pill while they are pointed at or focused, and warn when their text names another site than the one they open.
- Folder and label management for every kind of account: new folders and subfolders (labels in Gmail, categories in Outlook), rename, delete (asking first, with how many conversations), colors for labels, and nesting by dragging a folder onto another — from a menu on each folder in the sidebar (right-click, Shift+F10 or the Menu key) and a "+" beside each account's folders. The Move and Label menus offer "Create ‘name’" when no folder or label has the name typed.
- Empty Trash and Empty Spam, after a confirmation with the number of conversations.
- "Not spam" in Spam (reader toolbar, context menu, command palette, and `!`, which now toggles): the conversation goes back to the inbox, and the server learns it (`$NotJunk` on IMAP servers, the move itself for Gmail, Microsoft 365 and Exchange). Reporting spam on an IMAP server sets `$Junk`.
- Block sender (from a message's menu, a conversation's right-click menu or the command palette): a "Blocked senders" rule sends their new mail to Spam, and the conversations they wrote move there too. Settings → Privacy lists blocked senders with Unblock.
- Rules can run on the mail already here: "Also apply to existing messages" when saving one, and "Run now" beside each, with a count and Undo.
- Follow-up reminders can be marked Done or come back later ("Remind me again…").
- A banner above the message list when an account needs a new sign-in (with Sign in) or keeps failing to sync (with Retry and Details); the account's entry in Settings says the same.
- Exchange contacts keep postal addresses (work, home and other), a web site and notes, both ways; the contact editor shows these fields for Exchange address books too.
- Notifications per account (in its settings): all new mail in the inbox, mail from people only (no newsletters or automatic notifications), or none.
- Account settings after setup (the gear beside each account in Settings → Accounts): the sender name, how much mail is kept on this computer, whether a copy of sent mail is saved, and for IMAP and Exchange accounts the servers, user names, sign-in method, calendar and address book addresses, self-signed certificates and a new password. Test connection signs in with the changes; saving changed servers signs in first, so a typo can't replace working settings (Save anyway is offered).
- Contacts: Import contacts… and Export contacts… in the Contacts view's menu. Imports read vCard files and the CSV exports of Gmail, Outlook and Thunderbird (in UTF-8, UTF-16 or Windows-1252, with commas, semicolons or tabs), show who is in the file and leave out people already in an address book; exports write the address book shown, or all of them, as one vCard file with photos. Envelope also opens .csv contact lists from the file manager.
- Find duplicates… in the Contacts view's menu: people who are in an address book more than once (the same e-mail address, phone number however it's written, or full name) are listed with the fullest contact chosen to keep; merging adds what the others know to it — e-mail addresses, numbers, postal addresses, web sites, notes, a photo — and deletes them, on the server too.
- Import messages… in a folder's menu puts the mail of mbox files (Thunderbird's local folders, archives, Google Takeout) and saved messages (.eml) into that folder on the server, as read mail with its original date, leaving out messages the account has already; IMAP, Gmail and Exchange accounts (Microsoft 365 doesn't take messages from apps).
- Adding an account lists the accounts already set up on this computer in Thunderbird (also its Flatpak and Snap versions), Evolution, Geary and GNOME Online Accounts; choosing one fills in its address, name and servers, so only the password (or the Google or Microsoft sign-in) is left.
- Custom repeats in the event editor (Repeat → Custom…): every so many days, weeks, months or years; on several weekdays; monthly on a day of the month or on a weekday such as "the second Tuesday" or "the last Friday"; ending never, on a date or after a number of times. The rule reads in words as it is made, and in the event's popover, in every interface language. A calendar that cannot keep a rule says so instead of changing it (Exchange repeats yearly events only every year).
- A time zone for each event (Time zone, beside All day): times are typed in that zone, every kind of calendar keeps it, and the event's popover gives its times there when the zone is not this computer's.
- A second time zone in the day and week views (Settings → Calendar), with an hour column of its own.
- A work week view, Monday to Friday (`x`, or from the command palette).
- Select all (Ctrl+A, or the link in the selection bar) offers “Select all N conversations in this folder” — or of the search — when there are more than the list has loaded; archiving, deleting, moving, marking read and the other actions then take every one of them.
- Reading with the keyboard: Space and Page Down scroll the open conversation, and Space at its end opens the next unread one; Shift+Space and Page Up scroll back, Home and End go to its top and end; `n` and `p` go from message to message and `;` unfolds them all. In a reply under a conversation, Escape goes back to the conversation and a second Escape closes the reply, keeping the draft. The shortcuts sheet and the command palette list them.

### Changed
- Narrow windows: below 1200 pixels wide the sidebar is a rail of icons, and Show sidebar opens the whole of it over the window; below 1000 pixels (half of a 1920-pixel screen) the conversation list and the open conversation take turns, with a Back button, Escape or Backspace to return to the list. However wide the list is made, the conversation beside it keeps room to be read, and a toolbar short of room puts the rest of its buttons in a More menu instead of cutting them off. The calendar, tasks and contacts fit down to the smallest window, 780 pixels wide.
- The header above a quoted reply or forwarded message ("On …, … wrote:", "Forwarded message") and its date are written in the interface language.
- Choosing another From address swaps the signature for that address's and leaves what was written alone; clicking in an empty message writes above the signature, not after it.
- Deleting forever in Trash asks first, with the number of conversations; a draft thrown away with the composer's trash button comes back with Undo.
- Closing the event or contact editor with changes that weren't saved — Escape, Cancel, a click outside, or opening another contact — asks first (Discard or Keep editing) instead of throwing them away.
- The inline reply's pop-out button has a pop-out icon, and message frames start close to their size and fit their text as quotes are folded and unfolded.
- Repeating events with a rule of their own read in words in the event editor ("Weekly on Monday, Wednesday, Friday") instead of the raw rule, and say how often or until when they repeat.
- The agenda lists tasks due at a time of day among the events, in time order.
- Text that was too faint to read comfortably is darker: dates, previews and other secondary text, calendar events, labels, amber and red warnings, and the white text on buttons in the dark theme, which are a deeper shade of the accent color now. Each meets the WCAG AA contrast ratio for its size.
- A custom snooze, follow-up reminder or send-later time is picked with Envelope's own date and time pickers, written the way the interface language writes dates and times, instead of the browser's bare date field.
- Mark all as read acts on the list as shown (the inbox tab, filter or search), says how many conversations it marked, and can be undone.

### Fixed
- A short plain-text reply was hidden together with the quote below it.
- Messages Envelope saved into an Exchange folder from MIME could show as drafts.
- Old mail with 8-bit text and no declared character set showed replacement characters; it is read as Windows-1252, as in other mail programs.
- The address book on this computer was called "On this computer" in English in every interface language, and a contact in it said "In On this computer".
- An event's popover could run off the bottom of the window once its guests had loaded.
- An address still being typed when Send was pressed was left out.
- Account setup no longer keeps the password and servers of a provider you went back from: they are cleared, servers are detected again when the address moves to another domain, and Google or Microsoft sign-in is no longer offered an address of another provider.
- The `v` and `l` shortcuts no longer type their letter into the Move and Label menus.
- Events planned in a zone that is not the main one of its Windows zone (Rome, Toronto, Hong Kong, …) went to Exchange in UTC, so repeating ones moved by an hour when the clocks changed; a series ending on a date ended a day late west of UTC.
- Editing a Microsoft 365 event put it in the computer's time zone; it keeps its own now, and zones go to Microsoft 365 by their Windows names, which it knows for every zone.
- Menus — snooze, move, label, a message's More, templates, the context menus and the others — take the keyboard focus when they open, move with ↑, ↓, Home and End, choose with Enter, keep Tab inside, and close with Escape, putting the focus back where it was; keys pressed in them no longer reach the conversation list behind. Shift+F10 and the Menu key open the context menu of the selected conversation.
- Going to another folder or inbox tab closes the conversation that was open unless the new list has it, instead of leaving it beside an unrelated (even empty) list.
- The search box kept showing a search that going to another folder had ended; it now always shows the search the list is showing, also one started from the command palette or a contact.
- A message closed right after something was typed in it, before it was first saved, lost what was typed. Enter or Space on a focused button no longer also opens the selected conversation.
- `e` in Contacts no longer types an “e” into the first name it starts editing. Choosing a time in the snooze menu opened with `h` or a row's snooze button, and Edit or Discard in the menu of a draft kept only on this computer, no longer fail.
- Dialogs — account setup, Settings, the keyboard shortcuts, the command palette and the others — take the keyboard focus when they open, keep Tab inside, give the focus back when they close, and tell screen readers that they are modal and what they are called.
- Screen readers name every switch and dropdown in Settings, the fields of the rule and contact editors and of the server settings in account setup, and the composer's From and Subject, and hear which conversation is selected as J and K move through the list. The buttons on a row are reached with Tab on the selected row only, and show while they have the focus; whatever has the keyboard focus shows a ring.

## [0.3.0] — 2026-10-29

### Added
- Tasks: a Tasks view (`g k`) with Today, Upcoming, Important, All and the lists of each account; due dates and times, notes, subtasks and importance; quick add that understands dates, times and `!` in the interface language; tasks made from conversations (`t`, the reader toolbar or the command palette) that link back to them; tasks with a due date in the calendar (Settings → Calendar); a notification with Mark as Done when a task with a time comes due (Settings → Notifications). Synced both ways with CalDAV servers that keep tasks (Nextcloud, Radicale, …), Google Tasks, Microsoft To Do and Exchange, plus a list on this computer. Google and Microsoft accounts added before need to sign in again (Settings → Accounts) to show their tasks.

### Changed
- The calendar's all-day row shows "+N more" when a day has more items than fit.
- Questions — removing an account, sending without a subject, a link's address, a new password — are asked in Envelope's own dialogs instead of the system's bare ones, and passwords are no longer shown as they are typed.

### Fixed
- Ctrl+Enter in the message body could send a message twice.

## [0.2.0] — 2026-10-29

### Added
- Mute conversations (M, the reader toolbar or the command palette): they are archived, and later replies skip the inbox without a notification.
- Automatic replies (out of office) for Microsoft 365, Exchange, Gmail and IMAP servers that offer ManageSieve: a message, an optional subject and first and last day, and who gets it. A banner in the sidebar shows while they are on.
- Exchange contacts can be added, changed and deleted (names, e-mail addresses, phone numbers, company, job title and birthday); fields Envelope does not show are left as they are.
- Calendars subscribed to by URL (`webcal:` and `https:` feeds, also from links in mail and on the web): read-only, refreshed every few hours and only stored again when the feed changed, with Refresh now and Unsubscribe in the sidebar.
- A scheduling assistant in the event editor: when the guests are busy that day (through Google, Microsoft 365 or Exchange, and your own calendars), and a button that moves the meeting to the next time everyone is free.
- Saved messages (`.eml`, decrypted when they are encrypted to one of your keys), calendar files (`.ics`) and contact cards (`.vcf`) open from the file manager: messages with their pictures and attachments, calendar files with a choice of events to add (without inviting anyone), contact cards with a choice of people to add to an address book; whatever is already there is marked.
- End-to-end encryption and signing with OpenPGP: keys created automatically per address (or imported), exchanged with Autocrypt headers and found in the recipient's Web Key Directory; PGP/MIME with protected subjects, Bcc recipients kept anonymous and drafts encrypted to yourself; decryption with passphrase prompts, signature status and fingerprint verification; an Encryption settings tab. See `docs/ENCRYPTION.md`.
- The interface in Deutsch, Español, Français, Italiano, Polski, Português (Brasil), Türkçe, 日本語 and 简体中文 besides English. It follows the system language by default and can be changed under Settings → General; dates and times follow the chosen language, and so do notifications and the tray menu.

### Fixed
- Archive on a new-mail notification, and the Archive action of mail rules, also took the conversation out of folders it was filed in; they now take it out of the inbox only.

## [0.1.1] — 2026-10-29

### Added
- Archive and Mark as Read buttons on new-mail notifications.
- Gmail send-as addresses become identities, with their names, reply-to addresses and signatures.

### Fixed
- The window could stay hidden at startup: it waited for an animation frame that a hidden window never gets.
- Starting at login showed the window when it had been open at the last exit, instead of staying in the tray.
- New-mail notifications for IMAP accounts did not name the sender, and could be suppressed while the window was hidden in the tray.
- The undo send setting showed no choice on a fresh install (the default is now 5 seconds).
- Flatpak: starting at login goes through the Background portal, and the tray icon shows from inside the sandbox.

## [0.1.0] — 2026-10-29

### Mail
- Accounts: Gmail and Google Workspace (Google sign-in), Microsoft 365 and Outlook.com (Microsoft sign-in, Microsoft Graph), on-premises Exchange 2013–SE (Exchange Web Services with NTLM or Basic and Autodiscover), iCloud, Yahoo, AOL, Fastmail and any IMAP/SMTP server, with automatic server detection.
- Unified inbox, conversations, split inbox (People, Newsletters, Notifications), Gmail labels and Outlook categories.
- Offline-first local database with instant full-text search and search operators.
- Composer with rich text, inline images, attachments, recipient autocomplete, spell checking, identities, rich signatures, templates, undo send, scheduled send and an outbox.
- Snooze, star, archive, spam, bulk actions, drag and drop, undo for everything.
- Mail rules that file, label, mark or silence new mail as it arrives.
- Follow-up reminders for sent messages nobody answered.
- Safe HTML rendering with remote-content and tracker blocking, an image viewer and printing.
- Push mail through IMAP IDLE; CONDSTORE/QRESYNC; large messages from Microsoft accounts.

### Calendar
- Day, week, month and agenda views with drag to create, move and resize; recurring events with this/following/all edits.
- Two-way sync with CalDAV, Google Calendar, Microsoft 365 and Exchange; reminders.
- Invitations in mail with RSVP, conflict check and join links; "Add to calendar" from any message with AI.

### Contacts
- Address books from CardDAV, Google, Microsoft 365 and Exchange, plus a local book; contact cards with recent conversations.

### AI (optional, bring your own provider)
- Summaries, suggested replies, drafting, rewriting, translation and answers about your mail with citations.
- OpenRouter, OpenAI, Anthropic, Google Gemini, Groq, Mistral, DeepSeek, Together, Fireworks, Cerebras, Perplexity, Ollama, LM Studio, vLLM, LiteLLM or any OpenAI-compatible endpoint.

### Platform
- Light and dark themes, accent colors, density, keyboard shortcuts and a command palette.
- Tray icon with the unread count, running in the background and starting at login (through the Background portal in Flatpak).
- Packages: .deb, .rpm, AppImage, a Flatpak manifest and a PKGBUILD.

[Unreleased]: https://github.com/burakgon/envelope/compare/v0.17.2...HEAD
[0.17.2]: https://github.com/burakgon/envelope/compare/v0.17.1...v0.17.2
[0.17.1]: https://github.com/burakgon/envelope/compare/v0.17.0...v0.17.1
[0.17.0]: https://github.com/burakgon/envelope/compare/v0.16.0...v0.17.0
[0.16.0]: https://github.com/burakgon/envelope/compare/v0.15.1...v0.16.0
[0.15.1]: https://github.com/burakgon/envelope/compare/v0.15.0...v0.15.1
[0.15.0]: https://github.com/burakgon/envelope/compare/v0.14.0...v0.15.0
[0.14.0]: https://github.com/burakgon/envelope/compare/v0.13.0...v0.14.0
[0.13.0]: https://github.com/burakgon/envelope/compare/v0.12.0...v0.13.0
[0.12.0]: https://github.com/burakgon/envelope/compare/v0.11.4...v0.12.0
[0.11.4]: https://github.com/burakgon/envelope/compare/v0.11.3...v0.11.4
[0.11.3]: https://github.com/burakgon/envelope/compare/v0.11.2...v0.11.3
[0.11.2]: https://github.com/burakgon/envelope/compare/v0.11.1...v0.11.2
[0.11.1]: https://github.com/burakgon/envelope/compare/v0.11.0...v0.11.1
[0.11.0]: https://github.com/burakgon/envelope/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/burakgon/envelope/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/burakgon/envelope/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/burakgon/envelope/compare/v0.7.1...v0.8.0
[0.7.1]: https://github.com/burakgon/envelope/compare/v0.7.0...v0.7.1
[0.7.0]: https://github.com/burakgon/envelope/compare/v0.6.1...v0.7.0
[0.6.1]: https://github.com/burakgon/envelope/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/burakgon/envelope/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/burakgon/envelope/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/burakgon/envelope/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/burakgon/envelope/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/burakgon/envelope/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/burakgon/envelope/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/burakgon/envelope/releases/tag/v0.1.0
