<img src="data/burrow-bubble.svg" width="96" alt="Burrow Bubble icon">

# Burrow Bubble

<!-- copy:lead -->
**Your own cloud, on your own server.** A server for the Rivet apps and your Rivets that you run yourself. Your data never reaches our servers, because we don't have any.
<!-- /copy:lead -->

It runs on a VPS, a box at home or a Coolify host. **Early alpha**: held back from release, and
built from source.

It sets up the server's owner, pairs your computers and phones with a short code, and keeps a
token for each device that you can forget at any time. Your Rivets can live on it: the server runs
their providers, so they keep working with your laptop shut. Riveting moves your Rivets there from
Preferences, Burrow Bubble, and shows them from the server; `riveting say --server` and the API reach
them too. In a browser, the server's own address opens Burrow Bubble's web app: your Rivets, board,
notes, calendar and bookmarks, with Preferences for the server. On your phone, the same app at
`/app/` installs to the home screen.

No Rivet app needs Burrow Bubble, and none connects to one unless you add a server. Rivetsoft
doesn't run Burrow Bubble for anyone; it's yours to run, free, with nothing held back.

## Coming from Rivet Cloud

Burrow Bubble was called Rivet Cloud until December 2026. A server and the computers paired with it
carry on as they were:

- **The image** is `ghcr.io/rivetsoft/burrow-bubble:edge`. For one release the same image is also
  published as `ghcr.io/rivetsoft/rivet-cloud:edge`, so switch the image name before then.
- **Settings** are `BURROW_BUBBLE_*` now. For one release each `RIVET_CLOUD_*` setting still
  works, and the server's log names the ones in use when it starts; rename them, keeping their
  values. The compose files read the old names too, so `BURROW_BUBBLE_SECRET_KEY` keeps the key
  you had.
- **Your data** stays where it is: keep the `rivet-cloud-data` volume, which the compose files
  still use. On its first start the server renames `rivet-cloud.db` to `burrow-bubble.db`.
  Without `--data`, an existing `~/.local/share/rivet-cloud` is still used.
- **Computers** move their pairing from `~/.config/rivet-cloud` to `~/.config/burrow-bubble`, and
  their token to the keyring entry for Burrow Bubble, the first time an app reaches the server.
  Browsers and phones stay signed in.

## What's here, and what isn't yet

Here now:

- **Setup.** On first start the server prints a setup code to its log: 24 letters in groups of
  four, like `abcd-efgh-ijkl-mnop-qrst-uvwx`. Open the server's address, paste the code and enter
  your name, and that browser becomes your first device. The code works for 30 minutes; a new one is
  printed after it expires or when the server restarts. A guide then walks you through pairing a
  computer and a phone. To choose the code yourself, set `BURROW_BUBBLE_SETUP_TOKEN` to at least 20
  letters and digits; it works until the server has an owner, and isn't printed. For the six-digit
  code earlier versions printed, set `BURROW_BUBBLE_SHORT_SETUP_CODE=1`: easier to type, and
  easier to guess.
- **Pairing.** On a paired computer, open Preferences, then Devices, and choose Pair a Device. You get a six-digit
  code and a link, good once for 2 minutes. Five wrong codes from one address within 15 minutes
  stop pairing from that address for 15 minutes, so a stranger at the pairing page can't lock you
  out. A hundred wrong codes from anywhere in 15 minutes stop typed codes for everyone, as a
  backstop; the link still works, as its secret is too long to guess. Invite codes work the same
  way, and so does the six-digit setup code. Each lockout is in the audit log with the address.
- **App passwords.** A calendar or contacts app signs in to `/dav` with your name and an app
  password. The right password always works; five wrong ones from one address stop that address
  for 15 minutes.
- **Devices.** Each device has its own token, and the server keeps only its digest. A phone can do
  less than a computer: it can't pair other devices or forget them. Forgetting a device ends its
  token at once. Your last computer can't be forgotten, because only a computer can pair others.
- **Locked out.** If you can't reach a paired computer, run `burrow-bubble reset-owner-pairing` where
  the server runs (`docker exec CONTAINER burrow-bubble reset-owner-pairing`, or `docker compose exec
  burrow-bubble burrow-bubble reset-owner-pairing`). It prints a code that pairs a new computer as
  yours for 10 minutes, and your other devices stay paired.
- **`/health`**, for Docker's health check and for you.
- **Rivets on the server.** The same Rivets, chats, rooms, hand-offs, board and memory as Riveting
  on your computer, run by the same code, with every change sent to your devices as it happens.
  See [Rivets on the server](#rivets-on-the-server).
- **Computers for Rivets (early).** A Linux computer of its own for each Rivet, with the Rivet apps,
  a screen you can watch and take over, on this server, at Boat or in your own Incus. Off until
  you set one of them up. See [Computers for Rivets](#computers-for-rivets).
- **The web app**, in a browser and on your phone. See [In a browser](#in-a-browser) and
  [On your phone](#on-your-phone).
- **Calendars and contacts.** See [Calendars and contacts](#calendars-and-contacts).
- **Bookmarks and a start page.** See [Bookmarks and the start page](#bookmarks-and-the-start-page).
- **Notes vaults.** See [Notes](#notes).
- **Settings sync.** See [Settings](#settings).
- **Rivet Shell profiles.** See [Rivet Shell profiles](#rivet-shell-profiles).
- **AI agents (MCP).** See [AI agents](#ai-agents).
- **Teammates.** See [Teammates](#teammates).
- **Shares.** See [Shares](#shares).

Not yet: calendars and contacts don't have free/busy or invitations between people.

## Calendars and contacts

Burrow Bubble is a CalDAV and CardDAV server at `/dav`, with `/.well-known/caldav` and
`/.well-known/carddav` leading there, so most apps find it from the server's address alone. It
starts you with one calendar (Personal) and one address book (Contacts); apps can add more.

- **Rivet Calendar** on a paired computer: Add a Burrow Bubble Account… in the Accounts menu. It
  signs in as that computer, so there's no password, and syncs both ways like any CalDAV account. A
  computer that isn't paired yet can be paired there with a code. Right-click a Google, Microsoft
  or CalDAV calendar and choose Move to Burrow Bubble to hand that account to the server. The server
  then syncs it itself, even when Rivet Calendar isn't open. The sign-in is sealed with
  `BURROW_BUBBLE_SECRET_KEY`, the same key as integration keys, so the server can't keep one until
  that is set. Rivet's own Google and Microsoft sign-in comes back to the computer, not to the
  server, so a sign-in started on the web page works only with your own client that lists the
  server's address. A server build without Rivet's client IDs can refresh an account that was
  signed in with your own client, and not one that used Rivet's. The server reaches a CalDAV
  account only at public addresses, so an account can't point it at itself or at anything else on
  its network, and it fetches events only from the calendar's own site. To sync a CalDAV server on
  your own network (a Radicale at home), set `BURROW_BUBBLE_CALDAV_PRIVATE=1`.
- **Phones and other apps** (iPhone's Calendar and Contacts, DAVx5, Thunderbird, GNOME Calendar,
  vdirsyncer): in Preferences, Calendars and contacts, in a computer's browser, Make an App Password, one for each app.
  Sign in with the server's address followed by `/dav`, your name as the user name, and that
  password. It's shown once, and it opens `/dav` and nothing else. Revoke it there when you stop
  using the app.
- **The web app's Calendar** shows the next two weeks, read only, with each calendar shared with
  you named with who shared it.
- **The web app's Contacts** lists your address books and those shared with you, marked with who
  shared them, with a search. Open a contact to call or email it, change it, or add one; an address
  book shared to read only has neither. It reads `GET /api/v1/contacts` and saves a whole card with
  `PUT /api/v1/contacts/BOOK/ITEM` on the version it was read at, under the same rules as `/dav`, so
  phones see the change at their next sync. Lines of a card it doesn't show, such as a photo, stay
  as they were.

Each calendar and address book is a plain folder in your instance (`instances/ID/calendars/NAME/`
and `contacts/NAME/`), one `.ics` or `.vcf` file for each event or contact, with `displayname` and
`color` beside them: the layout Rivet Calendar, khal, vdirsyncer and Radicale use. An item's ETag
is the hash of its file, so editing a file on the server by hand is a change apps pick up. A deleted
calendar or address book goes to `trash/` in the data folder for 30 days.

Apps sync with ETags (a change made over an old version is refused, and the app fetches the new
one) and sync tokens, so they fetch only what changed. A query for a time range answers with every
event of the kind asked for, and the app picks; phones and DAVx5 handle that.

## Bookmarks and the start page

- **Rivet Bookmarks** on a computer: in Preferences, pair the computer with a code (if it isn't
  yet) and turn on Sync bookmarks. It syncs every minute and soon after each change, while its
  window or its own start page runs. Turning it off leaves the bookmarks on the computer and the
  server's copy as they are.
- **The web app's Bookmarks**: groups, search, opening, adding, changing and removing. It keeps
  the last list it saw, and changes made with no connection wait on the phone until the server
  answers. On Android, sharing a page to the installed app adds it as a bookmark.
- **The start page** is at your server's address followed by `/start`, for any browser that's
  paired (the server's address pairs it). `?look=retro` draws it in Retro. For a browser that can't be
  paired, make a start page link in Preferences, Start page, from a computer: anyone with it sees your
  bookmarks and can't change them. It's shown once and revoked there.
- **Bookmark groups shared with you** show in the web app's Bookmarks and on your start page after
  your own, each marked with who shared it. See [Shares](#shares).

Each group and bookmark is a record with an id, and each of its fields (name, address, note, tags,
group, place) is kept with when and on which device it changed. A field changed on two devices
keeps the later change; different fields both stay; a removed bookmark leaves a marker so another
device removes it too. A device's clock more than a minute ahead of the server's is set back to the
server's, so a wrong clock can't keep winning. The server writes your bookmarks out in Rivet
Bookmarks' own file, `instances/ID/bookmarks/bookmarks`.

Each bookmark in the web app shows its site's icon, or its first letter when there's none. The
server fetches the icons itself, as Rivet Bookmarks does on a computer (the link's own icon address
if it has one, else the icons the site's page names, else its `/favicon.ico`), and the web app
loads them from the server, so your browser never asks another site for one. Rivet Bookmarks keeps
its icons on each computer and doesn't sync them, which is why the server finds its own. It fetches
from public addresses only: a bookmark on your own network gets its letter. Each request is http or
https, takes at most 8 seconds and 512 KiB (1 MiB for the page), and only a picture is kept. Icons
are kept in the data folder's `icons/` for 30 days; a site with none is asked again after a day.

## Notes

- **Rivet Notes** on a computer: on the Burrow Bubble page of Preferences, pair the computer with
  a code (if it isn't yet), turn on Sync vaults and tick each vault you want on the server. The
  server keeps it under the vault's folder name; another computer with a vault of the same name
  joins it. While the window is open, it syncs a few seconds after each save and every few
  seconds. Turning it off leaves every file here and on the server.
- **The web app's Notes**: vaults, including those shared with you, search, reading a note,
  ticking todos, quick edits and new notes. The vault's name heads the list of notes; choosing it
  opens a menu of your vaults and those shared with you, to switch. The notes are in their folders:
  a wide window shows a tree whose folders open and close in place (drag a note or a folder onto
  another folder to move it), and a phone shows one folder at a time with the folders above it as a
  trail. Each folder shows how many notes are in it, and each note its title and open todos, then
  its tags and first words. New notes and new folders go in the folder shown; a new folder stays
  on that device until a note is put in it, since a vault's folders are only where its files are.
  Rename, Move To and Delete are on each row's menu, and Delete and moves offer Undo (Delete brings
  the files back from the server's trash). The folder shown and the folders left open are kept on
  the device for each vault. Search still looks through the whole vault. In a wide window the open
  note sits beside the list; on a phone it opens on its own, with Back to the list. A browser paired as a computer can make a new vault (New Vault, in the vault menu); it's kept
  on the server, and Rivet Notes on a computer joins it once a vault of the same name there has
  Sync with Burrow Bubble on. It keeps the last lists and notes it saw, and a save made with no
  connection waits until the server answers.
- **The web app's note editor** (`src/app/editor.js`): one surface that styles the Markdown as you
  type, as Rivet Notes does, with each line's marks shown only on the line being edited. The text
  stays the file's text byte for byte (line endings and front matter included), since the server's
  three-way merge works on it. Todos tick with a tap, Enter carries on a list, Tab and Shift+Tab
  indent, the front matter shows as properties with tags as chips, and `[[` and `#` suggest the
  vault's notes and tags. Pictures pasted, dropped or picked are saved into the vault's attachments
  folder (Rivet Notes' `attachments_folder` setting, else `Attachments`) through the same file
  route as notes, so a read-only share refuses them and they count against the sharer's storage.
  Changes save 0.9 seconds after typing stops, on the version they were made on, and the header
  says how syncing is going in the words every Rivet app uses. When both devices changed the same
  lines, this device's text is kept beside the note as a conflict copy, and a banner opens it. On a
  phone a formatting bar sits above the keyboard. With a mouse, a note chosen from the list opens with
  the cursor at its end and the formatting bar over it, so typing works at once; with touch it opens
  to read, and Edit Note (the pencil in its header) or a tap in the text starts writing. A note
  shared to read says To read in its header. It's plain JavaScript with no editor library.
- **Blocks and commands, as in Rivet Notes** (`src/app/md.js`): typing `/` at the start of a line or
  after a space opens the slash menu, with the same blocks in the same order: headings 1 to 3,
  bulleted and numbered lists, a todo, a super todo (where the Todos app is on, with the vault's
  first todo tag), a quote, a code block, a divider, a link to a note and today's date. Typing
  narrows it, Up and Down choose, Enter or Tab adds, and Esc hides it. The keys are Rivet Notes'
  too: Ctrl+B, Ctrl+I, Shift+Ctrl+X, Ctrl+E and Ctrl+K, Ctrl+1 to Ctrl+3 for headings and Ctrl+0
  for plain text, Shift+Ctrl+8, 7 and 9 for the lists, Ctrl+Enter to tick a todo, Shift+Ctrl+Q for
  a quote, Shift+Ctrl+E for a code block and Shift+Ctrl+T to make the line a super todo. A browser
  keeps some of these for itself in a tab (Ctrl+1 to Ctrl+3 and Shift+Ctrl+T in Chromium), so every
  one is also in the slash menu or on the bar; the installed app gets them all. With a mouse, a
  handle in the margin beside the line under the pointer drags it up or down, with the items
  nested under a list item or the whole of a code block. With touch, the slash menu opens over
  the formatting bar on the keyboard, and the bar has Add Block (the same menu), Indent, Outdent,
  Move Up and Move Down. Each command writes the Markdown Rivet Notes writes:
  `tests/editor-vectors.json` in Rivet Notes holds what each one makes of a text and where it
  leaves the cursor, and both editors are tested on it (`src/vectors.rs` there, a test in
  `src/app.rs` here that runs `md.js` in Node, and `tests/web/notes.mjs`, which types them in a
  browser).
- **Todos**: an app of its own in the web app, beside Notes, and the Todos row at the top of a
  vault's notes opens it on that vault. It gathers the todos in one vault, or in all of them, as
  Rivet Notes' Todos page does: tasks tagged `#task` (or the todo tags Rivet Notes syncs), with
  their due date and priority written in the line and their notes in the lines indented under it
  (`- [ ] Send the invoice #task #work due:2026-12-01 priority:high`, then `  Ask for the PO`).
  Smart groups sort them: Today (with what's overdue and what was done today), Upcoming by day,
  Overdue, Anytime (no date) and Done, with their counts, and tags narrow any of them; a search
  looks through them all, and a board shows To do, In progress and Done. On a phone the groups
  are stickers over a card per todo; a swipe right ticks one and a swipe left offers Tomorrow,
  Move and Delete. A wide window has three panes: the groups and tags, the list (with Due
  Tomorrow, Open Note, Change and Delete on the row under the pointer), and the todo picked, whose
  changes save as they're made. The line to add, pinned over the tabs on a phone, reads a day
  (`today`, `tomorrow`, `fri`, `next fri`, `next week`, `in 3 days`, `dec 12`), `#tags` and
  `!high`, `!medium` or `!low` as they're typed and shows them as chips, each of which can be
  put back as words; a time such as `5pm` stays in the words, since a due date is a day. Each
  added todo goes in a note of its own, named after it, in the vault's todos folder (`todos`
  unless Preferences, Todos, names another, or the top of the vault), which is made with the
  first one. A sheet adds one with details or changes one: its words, notes, due date, priority,
  tags, progress and the note it's in, which moves it. Ticking, changing,
  moving and deleting are done by the server on the note as it has it, only while the line still
  reads as the device was shown, and each offers Undo, which writes the note back as it was. A
  vault shared to read shows its todos but changes none.

- **Rivet memories**: once your Rivets run on the server, Notes lists a vault called Rivet
  memories, with a note for each Rivet's and each room's memory (`rivets/ID.md`, `rooms/ID.md`).
  It is the Rivets' own memory folder (`instances/ID/riveting/memory/`), not a copy, so a Rivet
  reads a change on its next turn. A paired computer changes it, in the web app or by turning on
  Sync with Burrow Bubble for a vault named Rivet memories in Rivet Notes; a phone reads it. The
  server takes in what the Rivets wrote before every read, and makes each change on the thread
  the Rivets keep their memories on, so a Rivet adding a line while you edit another is merged
  like any note. A change past a memory's 4 KB is refused (keep it shorter and save again), and so
  is a file that isn't a Rivet's or a room's memory. It can't be shared, and AI agents don't see it.

Each vault is a plain folder in your instance, `instances/ID/notes/VAULT/`, so a backup is a copy
of files. Each file has a version, its SHA-256 and its size in the database. A device sends a
change with the version it last saw. If a note changed on the server since, the server merges the
two line by line from the version both started from (it keeps a note's last 20 versions, up to
1 MB each, in the database for this). When both changed the same lines, or the file isn't a note,
nothing is written and the device keeps both copies: the server's stays as the note, and the
device's goes beside it as `Note (conflict, Laptop, 2026-12-01).md`, which then syncs like any note. A delete leaves a
marker, and the file goes to `trash/` in the data folder for 30 days. An edit always wins over a
delete. Everything starting with a dot (`.rivet`, `.git`, `.obsidian`) stays on the device.
So two devices that change different lines of one note both keep their changes: the server saves
the merged note, and the device that sent its change reads it back, as every other device does on
its next sync.

## Settings

Rivet Notes, Rivet Edit and Rivet Terminal each have a Sync settings switch on the Burrow Bubble
page of their Preferences, with pairing beside it when the computer isn't
paired yet. Each app lists the settings that make sense on another computer (its look, fonts,
color scheme, keys and editor choices) and only those are sent. Window sizes, vaults, folders,
recent files and the shell to run stay on each computer. Each setting is kept with the time it
changed, and the later change wins everywhere. Turning the switch on takes the settings already
on the server, then sends the ones the server doesn't have.

The server keeps each app's synced settings as a plain `key=value` file,
`instances/ID/settings/APP`, the same lines as the app's own settings file. Phones don't take
part, except in the web app's own settings (`rivet-cloud-web`): which apps it shows, and whether
its first-run guide was seen. Those follow you to every device, phones included.

### Rivet Shell profiles

A profile is a named snapshot of Rivet Shell's setup: its panels, dock, widgets, launcher, look,
wallpaper and plugins. In Rivet Shell's Settings, Import / Export, Save to Burrow Bubble keeps the
setup under the name you give, and the list there shows every profile on the server with the
computer and the day it came from. Preview pulls one down and shows what it would change; Apply
uses it, and Undo puts back what it replaced. Nothing changes on a computer until you apply a
profile there, so this is apart from settings sync. [Shell profiles](https://github.com/rivetsoft/apps/blob/main/docs/shell-profiles.md)
lists what a profile holds and what stays on each computer.

The server keeps each profile as the file Rivet Shell exports, in
`instances/ID/shell-profiles/`, with a small record beside it for the list. Up to 30 profiles of
40 MB each, which count toward a teammate's storage. Only a computer saves one; the web app lists
them in Preferences, Shell profiles, where any of your devices can delete one.

## Teammates

A household or a small team can share one server, each with a Burrow Bubble of their own: Rivets,
chats, notes, calendars, bookmarks, settings and devices, kept apart. In Preferences, People, the
owner, or an admin, chooses Invite a Teammate, sets limits and sends the link (or reads out its
eight-letter code, entered at `/join`). The invite works once, for 1 to 7 days, and the device the
teammate joins on becomes their first computer.

- **What the owner sees.** Everyone's name, role, devices, when they were last seen and how much
  they keep, never what's in it. The machine's owner can still read every instance's files on
  disk, as with any server you host.
- **Limits.** Storage (writes stop when it's full; reading and deleting don't), devices, Rivets
  that aren't archived, and which providers they may sign in to. Each is a number or no limit.
- **Providers.** A teammate's Rivets answer only on the teammate's own sign-ins. The owner and
  admins install providers for the whole server.
- **Roles.** An admin can do what the owner does, except remove the owner or hand the server on.
  The owner can make an admin the owner.
- **Removing and leaving.** Removing someone signs their devices out at once. What they kept stays
  for 30 days, to export for them as a .tar.gz or delete sooner, then it's deleted. A teammate can
  export their things and leave the same way.
- **Activity.** Who did what in the last 90 days (devices, invites, people, access), never what
  anyone wrote. A teammate sees their own.

Restoring an export on another Burrow Bubble isn't built yet; the file holds the plain folders the
desktop apps read.

## Shares

Share a Notes vault, a room of Rivets, a calendar, an address book or a bookmark group with one
person, to read or to read and change (for a room, to write in it), without giving them a Rivet
Cloud of their own. In Preferences, Shares, choose Share a Vault, Share a Room, Share a Calendar,
Share an Address Book or Share a Bookmark Group, then someone already
on the server or Someone new, with an invite. An invite works like a teammate's (a link or an
eight-letter code, once, for 1 to 7 days), and whoever joins with it is a **guest**: their devices,
what's shared with them and their own activity, nothing else.

- **Where it lives.** The vault stays in the sharer's instance and counts toward the sharer's
  storage. A share is a row (the vault, the person, read or edit) checked on every request, so
  stopping a share ends the access at once and nothing is copied anywhere.
- **In Rivet Notes.** The vault shows under Shared with me on the Vaults page of Preferences; Add
  to Notes keeps a copy that syncs. Shared to read, Notes sends nothing: a note changed there keeps
  the server's copy and saves the change beside it on that computer only. When the share ends,
  sync stops and the copy stays.
- **A room.** The guest reads it live in Rivets, under Shared with me, with the sharer's lines
  under the sharer's name. Shared to write, their messages go in under their own name and the
  room's Rivets answer them. Those answers run on the sharer's provider sign-ins, so they use the
  sharer's subscription and count against the sharer's limits; the Share a Room form says so before
  anything is shared, and a room shared to read costs nothing. Its attachments show to both, and
  shared to write, the guest can attach files too: they're kept in the room's folder, count toward
  the sharer's storage and take the server's attachment limit. A guest downloads only files a line
  of the room names. The sharer chooses, per share, whether the guest also sees the room's memory
  (to read, whatever the access) and the room's cards on the board (shared to write, the guest can
  add a card for one of the room's Rivets). It's never a Rivet's own memory, the memory the Rivets
  share, or Rivet memories. The sharer can also cap the room at a number of messages a day from
  everyone it's shared with together; past it, a guest's message is refused until the next day (UTC).
- **A calendar or an address book.** It's in the other person's calendar or contacts apps beside
  their own, at `/dav/calendars/@SHARE/` or `/dav/contacts/@SHARE/` (SHARE is the share's id),
  named with who shared it ("Work (Aaron)"). A guest signs in to `/dav` like anyone else: Rivet
  Calendar on a paired computer, or an app password of their own for other apps. Shared to read,
  the server refuses every change and tells the app the calendar is read only; Rivet Calendar keeps
  it read only. Shared to change, events and contacts go into the sharer's folder and count toward
  the sharer's storage; renaming, recoloring or deleting it stays with the sharer. Both sync from
  the same journal, so sync tokens carry on as usual. The web app's Calendar shows a shared
  calendar's events, with who shared it.
- **A bookmark group.** It shows in the web app's Bookmarks and on the start page after the
  person's own groups, marked with who shared it, and comes from `GET /api/v1/bookmarks` under
  `shared`. Shared to change, its links can be added, changed and removed there; the changes go
  to `/api/v1/shared-bookmarks/SHARE/changes`, land in the sharer's bookmarks and file, and count
  toward the sharer's storage. Renaming or removing the group, and moving a link in or out of it,
  stay with the sharer. Shared to read, every change is refused. Rivet Bookmarks on a computer
  doesn't list shared groups yet.
- **What a share never gives.** Anything outside what's shared: the sharer's other rooms, chats
  with Rivets, side conversations, a Rivet's own memory, Rivet settings, other vaults, other
  calendars and address books, other bookmark groups or provider sign-ins.
- **Ending it.** The sharer can change read or edit, or stop sharing; the guest can leave a share.
  A room's live stream through the share closes the moment the share ends, and a shared calendar,
  address book or bookmark group is gone on the next request.
  Removing someone ends what they shared and what was shared with them. A guest keeps nothing on
  the server, so removing one, or one leaving, is immediate.
- **Activity** says who shared with whom, never what.

The web app's Notes lists shared vaults under Shared with me in its vault menu, to read or change as shared.

## Notes shared by link

A note in one of your own vaults can have a link anyone can open to read it, with no Burrow Bubble
of their own. Share Note in the note's header (the web app) or Share… on its right-click menu
(Rivet Notes, for a vault that syncs) turns it on; the panel copies the link, sets when it expires
(never, or in 1, 7 or 30 days), makes a new link so the old one stops working, and turns it off.
Notes shared by link are marked Shared in the notes list, and Preferences, Shares lists them with
Stop Sharing.

- **The page** is `/s/TOKEN`, where TOKEN is 32 random bytes as hex, kept in the database as it is
  so the owner can copy the link again. It shows the note's title, when it was last saved and its
  text, drawn on the server from the Markdown with Rivet Notes' parser (`rivet-md`), in the web
  app's Modern look, light or dark as the reader's device prefers, with "Shared from Burrow Bubble"
  under it. Nothing else of the owner's is on it: no name, no vault, no other notes. Its content
  policy lets it load only its stylesheet and the note's pictures, and every text is escaped.
- **What it shows** is the note as it's saved now, read on each visit. Pictures the note embeds
  from its vault are served through the link (`/s/TOKEN/file?path=…`), and only those. A link to
  another note opens that note's page when it's shared by link too, and is plain text when it
  isn't. Pictures from other sites are left out, so opening the page tells no one else.
- **Kept private.** Pages and pictures say `noindex, nofollow, noarchive` (header and meta tag),
  send no Referer, are never cached and can't be framed. Each address may make 120 requests a
  minute to shared pages, and the whole server answers 3000. A link that was turned off, expired,
  or whose note was deleted answers 404 with a page saying so.
- **Who.** Only a paired computer of the person whose vault it is makes a link, changes when it
  expires or makes a new one; their phone lists links and turns them off. A guest, whose vaults are
  all someone else's, can't share by link, and Rivet memories can't be shared. Moving a note in the
  web app takes its link along; renaming it in Rivet Notes deletes the old file, so its link stops.
- **The address.** The link uses the address the device reached the server at, so use https: over
  plain http the note can be read on its way to whoever opens it, and a private or Tailscale
  address (or a `.local` name) only reaches devices on that network. At `localhost` or a loopback
  address, only the server's own computer could open the link, so the Share panel's switch is off.
  Anyone with the link can read the note; passwords on links are a later change.
- **API.** `GET /api/v1/note-links` (the person's links, `address.outside`: whether anyone but the
  server's own computer can open them, and `may_share`), `POST /api/v1/note-links` (`vault`, `path`, `days`: 0, 1, 7 or 30),
  `PATCH /api/v1/note-links/ID` (`days`, or `regenerate: true`) and `DELETE /api/v1/note-links/ID`.

## AI agents

The server is an MCP server at `/mcp` (MCP's Streamable HTTP transport), so an AI agent such as
Claude, ChatGPT, Claude Code or Codex can read and change your notes, in the vaults you let AI
read (see [AI access](#ai-access)).

- **Connecting an agent.** Add `https://your-server/mcp` as a connector in the agent. It signs in
  with OAuth: the server sends you to an approval page in a browser paired as a computer, showing
  the agent's name and a Read and a Change box for Notes, both unticked. Approve gives that agent a
  token with only what you ticked. Signing in uses PKCE, and the server lets any agent register
  for a sign-in, but nothing is granted until you approve it.
- **A token by hand**, for a script or an agent that can't sign in: Make an Agent Token, with the
  same boxes. It's shown once. Send it as `Authorization: Bearer TOKEN`.
- **Notes tools.** Reading: list vaults, list notes, read a note, search (words and a tag), open
  tasks, backlinks. Changing: create a note, edit it (whole, or the part under one heading), move or
  rename it, add a todo, tick a todo. A change goes through the same code as a device's sync, so
  Rivet Notes takes it like another device's edit, with the same merge and conflict copies. A note
  moved away goes to the trash.
- **Limits.** An agent's token opens `/mcp` and nothing else, and reaches only the vaults AI may
  read. Forgetting an agent ends its token. Each agent may make 120 calls a minute.

## AI access

Nothing you sync is open to AI until you say so. Each vault, calendar, address book and bookmark
group has a switch for whether AI may read it, and each app has one, **Allow AI providers to access
my data**, that every item without its own follows, items synced later included. Turning an app's
switch on or off sets every item of that app to match; then one item can be turned the other way.
Both are in Preferences, AI access, from a computer, and in Rivet Notes, Rivet Calendar and Rivet
Bookmarks once they sync. The web app's Contacts marks an address book of yours that AI can't read
with Hidden from AI.

- **What it covers.** Every way AI reaches your data on the server: agents at `/mcp`, and Rivets,
  on the server or on a computer, that use Your Burrow integration. An item AI can't read isn't
  listed, and a tool that names it is refused with a sentence saying where to turn it on, which the
  Rivet or agent passes on to you. Each refusal is in Activity.
- **Rivet memories** is the exception: your Rivets always read it, since it's how they remember, and
  AI agents never do.
- **Where it's kept.** A vault's switch is in the server's records with the vault, a calendar's or an
  address book's in a file named `ai` in its folder (`on` or `off`), and a bookmark group's as one of
  its synced fields. Over CalDAV and CardDAV a collection's `ai-access` property (in
  `https://rivetsoft.github.io/ns/sync/`) says `on` or `off`; it's changed through the API, not PROPPATCH.

## In a browser

Open your server's address in a browser. Until the browser is paired it shows setup (the first
time) or a pairing code to enter; `/pair`, `/join` and `/approve` open the same app at pairing, joining
with an invite, and approving an AI agent. A browser paired as a computer can do what a computer
can; one paired as a phone, what a phone can. It's an early alpha.

In a window 900 pixels wide or more, a ribbon down the left edge holds Home, then the apps (Rivets,
Notes, Todos, Calendar, Contacts and Bookmarks) and, at its foot, a cog that opens Preferences. Rivets
shows your Rivets and rooms beside the open chat; Notes shows the notes beside the open note.
A narrower window gets the phone's bar. The board is part of Rivets: one of its views in a wide
window, and on a phone the Board button in the Rivets screen's header.

**Home** is the view the app opens on. Under a greeting with the date it shows the day in up to
four numbers, then a tile for each app that's on and has something to show: what's waiting on you
(a Rivet's ask to make or change a Rivet, a routine or an integration), todos overdue and due
today, which tick in place and take a new one for today, today's events and the next few, Rivets
with a new reply and their routines, the note you had open last and the notes changed last, your
bookmarks, and what's newly shared with you. A tile's header opens its app. Each tile shows up to
5 items, or 3 or 8 from the ⋯ button beside the greeting (Home Options); the choice is kept with
your look, so it follows you to your other devices unless one keeps its own look. In a wide window
the tiles sit in rows of three, all the same height, which comes from that count and not from
what they hold: a tile shows the rows that fit whole, Todos keeps its add line at the foot, and
Bookmarks shows 1, 2 or 4 rows of tiles. On a phone each tile is as tall as its items. The owner gets one
line at the foot about the server (in sync or not, how much it stores, the providers signed in,
with Not walled off when they aren't, and its version), which opens Preferences. A guest sees
only what's shared with them. The todos, notes and shares come from one request,
`GET /api/v1/home?today=YYYY-MM-DD` (`src/home.rs`); the rest is what the apps already read, and
none of it goes to a provider. `tests/web/home.mjs` checks Home and the bar in a browser.

**The phone's bar** holds Home, up to four pinned views, and Menu in its last place. Menu opens a
drawer that lists every view that's on, and Preferences; a row opens its view, and the pin beside
it puts the view on the bar or takes it off. Home is always on the bar. With four pinned, the
drawer says the bar is full. Pins are kept with your settings on the server, so they're the same
on every device; a guest's stay on the device. Until you pin anything, the bar holds the first
four views in Menu's order. The ribbon in a wide window always shows every view.

**Rivets** in a wide window is laid out like Riveting's window. On the left is a row of icons for
the views (Chat, Board and Memory, each named when you point at it), then your Rivets and rooms, each with a + to add one, and your archived Rivets
in a list that folds open. Right-click a Rivet, or press and hold it on a touch screen, for its menu:
Pin, Move to section, Lead Every Team and Archive. Restore and Delete sit at the foot while an
archived Rivet's chat is open.
The chat shows each Rivet's face and name, how long it thought (click to read its reasoning), the
messages two Rivets sent each other folded under one line, attachments, reactions (add one from
the smile beside a message), Undo on a line a Rivet noted, the Needs you card, where a computer
can give a provider its key, and Stop. Attach files with the paper clip, by pasting or by dropping
them on the chat; they wait under the message field until you send, and pictures in a chat show
in it. In a room, typing @ offers the Rivets in it. Search in the
header finds messages in the open chat. From 1240 pixels wide, the open Rivet's details sit on the
right: its color, name, title, provider, replies and soul, each saved as you change it, and
Destroy this Rivet, which archives it; the button in the header shows or hides them. Memory reads and changes the open Rivet's
or room's memory (pin, forget, change or add a line), and Board shows the cards, from one
conversation or all of them, with the columns side by side. Add a Rivet, New Room and Room Settings open as dialogs. A phone's
browser changes a Rivet's details (name, title, face, provider, replies, computer on or off, soul)
and its routines, and answers a Rivet's cards, Make Rivet included; adding Rivets and rooms, Room Settings, memories, webhooks, a computer's internet
and tools, and Advanced need a browser paired as a computer. Riveting's Files
view isn't here yet (the server offers the files in a Rivet's computer, and only Riveting shows them so far), and cards move only as the
Rivets move them, as in Riveting.

**Preferences** has a page for each part of the server: Look, Devices, Apps, Todos, Calendars and
contacts, Start page, Shares, Providers, Integrations, AI access, People, Computers (the owner
only), Activity and About. The owner and admins see
everyone on People with their limits; a teammate sees their own Burrow Bubble. A guest sees only
Devices, People, Shares, Activity, Look and About, and only Notes among the apps, with Rivets too
once a room is shared with them.

**Apps** has a switch for each app. One turned off leaves the ribbon and the tabs on every device
you use, since the switch is kept with your settings on the server.

**Look** sets the colors, with a preview at the top of the page: the four surfaces with text on
each, and a button in each of the three colors. From Your Computer takes light or dark, the accent
and the style your paired computers sync, so the web app looks like your Rivet apps; it's the choice
until you make another, whenever one of your computers syncs its look. A Palette offers the color
schemes every Rivet app has (One Dark, Nord, Gruvbox and the rest), each light or dark of its own,
and colors the whole web app as it colors Rivet Shell. An Accent is light, dark or your device's
setting with an accent: one of Rivet's or any color. Its secondary and tertiary colors are made from
the accent unless you choose them, the surface runs from Black to Soft in dark and White to Gray in
light, and Tint the surface with the accent gives it a little of the accent. Modern or Retro goes
with any of them. The palettes, accents and surfaces come from rivet-look's own lists, read when the
server is built, and the colors are worked out with rivet-look's numbers, so the same choices give
the same colors here as on the desktop (`tests/web/look-math.mjs` holds the web app to what
rivet-look makes).

**Follow NAME's Desktop** wears a paired computer's desktop colors, and changes with its wallpaper.
It's listed once that computer has sent its colors, which a Rivet app that shows the sync icon
(Notes, Edit, Terminal, Bookmarks, Calendar, Riveting) does while it's open and the computer is
paired: the desktop's palette as every Rivet app reads it, from `~/.config/rivet/colors.css` or the
GTK color files a theme generator writes, so it works under any shell or compositor that has them.
Only the colors are sent, when they change, and only your own devices can read them. With several
computers, each is listed and you pick one.

Text is kept readable whatever the colors: on every surface it meets WCAG AA (4.5 to 1), so a
palette's faint text is strengthened where it has to be, and an accent too pale or too deep to read
is adjusted where it's used as text, and never refused.

Your look is yours on every device: it's kept with your settings on the server, and a change on one
device shows on the others at once. Keep this device's look to itself, in Look, gives one device a
look of its own. A guest's look is their device's.

Under Colors, Look has four more groups, and the preview shows each change as it's made. Nothing
changes until you choose something:

- **Text**: the text size (Small, Default, Large or Larger), Rivet's font or this device's, and a
  mono or serif face for notes' text.
- **Layout**: Comfortable or Compact rows in lists, chat, Todos and Notes; how wide notes and a
  chat run in a wide window (Narrow, Medium or Full); and corners from square to round.
- **Style**: Modern or Retro; Retro Calm or Loud, where Loud is Retro with ink outlines, hard
  shadows and tilted stickers everywhere; chat as bubbles or as flat lines like a transcript;
  Rivets' faces as their pictures or as initials on their colors; and rays, dots or a picture of
  your own behind Home. Choose a PNG, JPEG or WebP file up to 16 MB: the server turns it upright,
  makes it at most 2560 pixels on its longer side and keeps it as a JPEG of at most 1 MB, without
  the camera's details, in your own storage (`src/picture.rs`). Only your own devices are sent it:
  a teammate has their own and a guest has none. Dim the picture lays more or less of the page's
  color over it. The sections keep their own surfaces and the greeting sits on a frosted panel, so
  no words are drawn on the picture itself, and it stays still while Home scrolls. The app keeps
  the last picture for when the connection drops, and drops it when someone else signs in on the
  same browser. `tests/web/picture.mjs` checks all of this, and reads every piece of Home's text
  against the pixels behind it over a bright, a dark and a busy picture.
- **Motion**: Reduce motion turns sliding and fading off here, whatever the device's own setting.

Light or dark has a Schedule beside Auto, Light and Dark: light from one time and dark from
another. These options travel with the look, so they reach your other devices too.

**The first-run guide** opens after setup, or after joining as a teammate. It walks through
pairing a computer (Riveting, Rivet Notes, Rivet Calendar or Rivet Bookmarks, each with what to turn
on) and a phone (pairing, adding it to the home screen, notifications), with a code made right
there, and lists each device as it pairs. Preferences, About, opens it again.

## On your phone

Open your server's address followed by `/app/` on your phone, and pair it with a code from a paired
computer (Preferences, Devices, Pair a Device, then Phone), or scan the code's QR code. Then choose Add to Home Screen in your browser: it opens full
screen with its own icon. It's an early alpha.

It shows your Rivets and rooms with their last line, each chat as it happens, and the board.
You can write in a chat or a room and stop a Rivet that's answering. When a Rivet needs you, for
example because its provider isn't signed in, the chat says so; you answer it in Riveting on a
computer, because a phone can't sign in to providers or give them keys. The Preferences tab has the
same pages as in a browser, so far as a phone may use them: Look picks your computer's look, a
computer's desktop to follow, a palette or an accent, and Devices can forget this phone.

When the server can't be reached, the app still opens and shows what it last loaded, with sending
off. It never keeps a message to send later, and it keeps none of your chats on the phone: only the
app's own files are kept, so it opens without a connection.

**Notifications.** Turn them on in Preferences, Devices. Your phone then shows one when a Rivet answers
you or needs you, even with the app closed, except for the chat you have open. A notification names
the Rivet and says what happened ("Answered you.", "Needs you: …"), never what it wrote. Tapping it
opens that chat. Devices shows which devices get notifications, turns any of them off from a
computer, and turns them on for the browser you're using.

They use the Web Push standard. The server makes its own key the first time (`push-key` in the data
folder), so there's no account to set up anywhere. Each notification is encrypted for the one phone
it's for, and goes through that phone's browser's push service (Apple's, Google's or Mozilla's),
which can see that a notification was sent, but not what it says. Forgetting a device stops its
notifications.

On iPhone, notifications work only for the app added to the home screen, and only when the server
is on HTTPS.

## Running it in Coolify

1. In your project, add a new resource: **Docker Compose Empty**.
2. Paste in [`deploy/compose.yaml`](deploy/compose.yaml) and save.
3. Give the `burrow-bubble` service a domain. Coolify's proxy adds HTTPS.
4. Deploy. Coolify pulls the image, `ghcr.io/rivetsoft/burrow-bubble:edge`, which GitHub builds
   from `main`; nothing is compiled on your server.
5. Open the service's **Logs**, find the line with the setup code, then open your domain and
   paste it.

Behind Coolify's proxy, the server reads each client's address from `X-Forwarded-For`, because
`compose.yaml` sets `BURROW_BUBBLE_TRUSTED_PROXIES=1`. With a second proxy in front, such as
Cloudflare, set it to 2 under Environment Variables.

Your data lives in the `rivet-cloud-data` volume. The server is held to 2 GB of memory and two
processors, so it can't crowd out what else runs on the host; Memory, below, says what it uses and
how to change that.

> **Never build Burrow Bubble on a server that runs anything else.** Building it compiles Rust: it
> needs about 4 GB of RAM and takes many minutes, and on a busy server it can take down every site
> and service there until it ends. `compose.yaml` only pulls the image; `compose.build.yaml` builds
> from source, and belongs on a computer of your own.

## Running it with Docker Compose

From a checkout of this repository:

```sh
cd deploy
docker compose -f compose.yaml -f compose.local.yaml up -d
docker compose logs burrow-bubble    # the setup code
```

Then open http://127.0.0.1:8080 on that machine. To reach it from other devices, put HTTPS in front
of port 8080: `tailscale serve --bg 8080` for a box at home, or Caddy for a server with a domain.

To run your own checkout instead of the published image, add `compose.build.yaml`, on a computer of
your own, never on a production host:

```sh
BURROW_BUBBLE_SOURCE=.. docker compose -f compose.yaml -f compose.build.yaml -f compose.local.yaml up -d --build
```

## Running it without Docker

```sh
cargo build --release
target/release/burrow-bubble serve --data ~/burrow-bubble --listen 127.0.0.1:8080
```

The build has the same needs (about 4 GB of RAM, many minutes), so build it somewhere other than
the server, then copy the program over. `burrow-bubble --help` lists the commands. `BURROW_BUBBLE_DATA`
and `BURROW_BUBBLE_LISTEN` do what `--data` and `--listen` do. `BURROW_BUBBLE_ATTACHMENT_MB` sets the
biggest file a message to a Rivet may carry (25 MB unless you set it; in Coolify, under
Environment Variables). `BURROW_BUBBLE_SECRET_KEY`, at least 16 characters, is the key the server
encrypts integration keys with; without it, integrations that need a key can't be added. Keep it
out of the data folder, and keep it the same: a new one can't open the keys already kept.
Rivets' providers are walled off from the rest of the server's data with Landlock (Linux 5.13 or
later; in a container, a seccomp profile that allows it). Where the server can't do that, providers
start only while it holds one person's data. `BURROW_BUBBLE_REQUIRE_CONFINEMENT=1` keeps them from
ever starting unwalled, and `0` lets them start anyway.
An integration's MCP server must be at an `https://` address on the internet; one on this machine
or your own network by address (`localhost`, `192.168.1.5`) needs
`BURROW_BUBBLE_INTEGRATIONS_PRIVATE=1`.

Behind Caddy or another proxy, add `--trusted-proxies 1` (or `BURROW_BUBBLE_TRUSTED_PROXIES=1`) so a
wrong pairing code locks out the client's address and not the proxy's, which is everyone's. Leave
it out when nothing stands in front, or a client could claim any address.

## Activepieces

[Activepieces](https://www.activepieces.com) Community, which is MIT-licensed, can run beside the
server and give your Rivets its hundreds of apps through its MCP server. It's optional, and it
runs on your server: Rivetsoft runs nothing for it.

1. Use [`deploy/compose.activepieces.yaml`](deploy/compose.activepieces.yaml) in place of
   `compose.yaml`. It's the same Burrow Bubble with an `activepieces` service added. In Coolify,
   paste it in and give the `activepieces` service a domain of its own. Without Coolify, set
   `ACTIVEPIECES_URL` to the https address Activepieces is reached at, and add
   `compose.activepieces.local.yaml` to publish both on this machine behind your proxy.
2. Open Activepieces at its address and make its account.
3. In Burrow Bubble, under Preferences, Integrations, add Activepieces and sign in to it; or do the
   same in Riveting on a computer paired with the server. The sign-in asks which Activepieces
   project your Rivets use.
4. Connect apps in Activepieces. Your Rivets use those connections, and ask you before a change.

**Its own OAuth apps are off.** By default Activepieces signs in to apps such as Gmail or Slack
through OAuth apps of Activepieces' own, which sends each sign-in and every token refresh after
it through Activepieces' cloud. The compose file turns that off (`AP_CLOUD_AUTH_ENABLED=false`),
so connections and their tokens stay on your server. An app that signs in then needs an OAuth app
you make at that service: Activepieces' connection form asks for its client ID and secret, and
shows the redirect URL to give it. Apps that take a key, and apps with no sign-in, need nothing
more. Telemetry is off too.

**What it needs.** One container, with its database and queue inside it, kept in the
`activepieces-data` volume, including the key it encrypts connections with. The compose file
allows it 2 GB and one processor; set `ACTIVEPIECES_MEMORY` and `ACTIVEPIECES_CPUS` to change
that. The server learns its address from `BURROW_BUBBLE_ACTIVEPIECES_URL`, which the compose file
sets, and says in its log at start where Activepieces is. On the Integrations page it says when
Activepieces doesn't answer.

**How Rivets reach it.** The server signs in to Activepieces' MCP server the way MCP's
authorization spec asks, and keeps the sign-in encrypted like a key, so it needs
`BURROW_BUBBLE_SECRET_KEY` set. It renews the sign-in itself; a Rivet's tool server only ever gets
the current access token. Riveting on a computer signs in to the same Activepieces in your browser
and keeps its sign-in in your keyring.

## Rivets on the server

The server runs each Rivet's provider, the `claude`, `codex`, `grok` or `opencode` command, the way Riveting
does on your computer: each Rivet in a folder of its own, with none of your other MCP servers,
plugins, hooks or memory, and every request to run something refused. A Rivet has no computer
on the server unless the owner sets computers up, as "Computers for Rivets" below says.

**Providers.** None is in the image. The owner installs them from a paired computer, under
Preferences, Providers, in a computer's browser or on Riveting's Burrow Bubble page, and the
server fetches each one's Linux build from its maker's own package on the npm registry, checks
it against the registry's SHA-512 and keeps it in `/data/tools`. Installing again updates it. All
three take about 1 GB of the volume.

**OpenCode and OpenRouter.** OpenCode is the provider for models the other three don't offer,
through OpenRouter with each person's own key. The server installs it from OpenCode's own
release on GitHub, pinned to version 2.4.4 and checked against the SHA-256 written into the
server for x86-64 and for ARM, because its npm package is still an older line with a different
command line. The download is about 130 MB and it takes about 255 MB of the volume; a newer
OpenCode comes with a newer server. It has no sign-in. From a paired computer, each person
pastes their OpenRouter key under Preferences, Providers, and turns on the models they want from
OpenRouter's list; all are off until then. The server seals the key with
`BURROW_BUBBLE_SECRET_KEY`, as it seals integration keys, in the person's own folder where no
Rivet's provider can read it, and never sends it back to a device. It opens the key only to start
that person's Rivets' OpenCode and for Test, which asks OpenRouter whether the key works. Each
person pays OpenRouter for what their Rivets use; nothing goes through Rivetsoft. OpenCode
starts a helper of its own that listens inside the container only (127.0.0.1), behind a random
password it makes for each run and gives to that Rivet's OpenCode alone; a picture
attached to a message is named to the model and not sent, and a model that can't call tools is
marked in the list and refused for a Rivet with a computer or integrations.

**Signing in.** The server has no browser, so it runs each command's own sign-in and passes it
to you, in Preferences, Providers, and in Riveting: `claude auth login` gives a link to open and then waits for the code the page shows you,
which you send back; `codex` and `grok` give a link and a code to confirm there. Sign in with your
own Claude, ChatGPT or xAI account on any device. The command writes its sign-in file into your
`signins` folder, every Rivet of yours uses it, and the server never reads it.

**Memory.** Each open provider takes a few hundred MB. The compose file allows the server 2 GB and
two processors, which fits a few Rivets answering at once. Set `BURROW_BUBBLE_MEMORY` (such as `4G`)
and `BURROW_BUBBLE_CPUS` to change that; in Coolify they're under Environment Variables.

The server itself is small. Measured on the published `:edge` image (December 2026, amd64, in a
container held to 2 GB and two processors, with no provider running): 11 MB of memory with no
Rivets, 13 MB with one or three Rivets idle, and under 0.1% of one processor in each case. The
image is 198 MB, and a new data volume with an owner and three Rivets is under 1 MB. Memory is
the server process's resident size (`VmRSS` in `/proc/1/status`) 20 seconds after each change;
the processor share is the container's `cpu.stat` over 60 seconds.

**From a terminal.** Pair a computer to get a token (`POST /api/v1/pairings` from a paired one,
then `POST /api/v1/pair`), then:

```sh
export BURROW_BUBBLE_TOKEN=…   # the token /api/v1/pair answered with
riveting say --server https://cloud.example.com --to Nova "Where should we go in May?"
```

The same with curl:

```sh
S=https://cloud.example.com; A="Authorization: Bearer $BURROW_BUBBLE_TOKEN"
curl -H "$A" -X POST $S/api/v1/riveting/engines/claude/install
curl -H "$A" -X POST $S/api/v1/riveting/engines/claude/sign-in
curl -H "$A" -N $S/api/v1/events        # the link to open; then send the code back:
curl -H "$A" -H 'Content-Type: application/json' -d '{"code":"…"}' $S/api/v1/riveting/engines/claude/sign-in/code
curl -H "$A" -H 'Content-Type: application/json' -d '{"name":"Nova","model":"claude"}' $S/api/v1/riveting/rivets
curl -H "$A" -H 'Content-Type: application/json' -d '{"text":"Hello"}' $S/api/v1/riveting/chats/chat:nova/messages
curl -H "$A" "$S/api/v1/riveting/chats/chat:nova/lines?from=0"
```

### App events

A routine can start when something happens in an app a person connected through Composio, such as
a new mail in Gmail, instead of on a schedule. It works only on a server Composio can reach:

- The server needs a public https address. Behind a home router, give it one with a tunnel of your
  choice (Cloudflare Tunnel, Tailscale Funnel) and open the web app at that address.
- `BURROW_BUBBLE_SECRET_KEY` must be set, as for the Composio key.
- The owner turns on App events in Preferences, Integrations, under the Composio key, from a paired
  computer. That adds one webhook to the Composio project, pointed at
  `https://ADDRESS/composio/events`. A project that already has a webhook is left as it is, and app
  events stay off; Burrow Bubble never changes or takes over a webhook it didn't add. Turning App
  events off, or removing the key, deletes that webhook and every app event the server made, and
  nothing else.
- Whether Composio counts app events against your plan isn't in its docs. Check your Composio plan
  before turning them on.

Each delivery is checked against the webhook's signing secret, which is kept sealed on the server
and never reaches a person's Rivets, and runs at most once however often Composio sends it. What the
event carried goes to the Rivet as data between markers, never as instructions, and a tool that
changes something still asks first. A routine runs 6 times a minute and 30 an hour at most, and
pauses itself at that; one person's routines run 100 times a day. Routines that start with an app
event are made, changed and deleted from a paired computer, and paused or resumed from any device.
They stay on the server when the Rivets go back to a computer.

## Computers for Rivets

Off unless you set it up. A server without it runs exactly as before, and no Rivet has a computer.

A Rivet's computer runs in one of three places, which the owner chooses in Preferences, under
Computers: **This server**, in a rootless Podman beside Burrow Bubble; **Incus**, a container in a
project of your own Incus, on this machine or another (early); or **Boat**, a virtual machine in
your own Boat account. Boat is the one we recommend, because a computer there takes none of the
server's memory or processors; This server is the default when its Podman is set up, then Incus
when the server is joined to one. The Incus row shows only on a server joined to one.
Computers made in one place stay there when you switch, and new ones are made in the other.

Set up on this server, each Rivet whose Computer you turn on gets a Linux computer of its own beside the
server: a container with its own home folder, capped memory, processors and processes, and the
internet unless you turn that off. It holds none of your files, shares no folder with the server,
and can't reach programs on the server's own address. It stops after 10 minutes with nothing to do
and starts on the next use; a stopped computer takes only disk.

**What runs them.** A rootless Podman on the machine Burrow Bubble runs on, reached over its
socket. Never give Burrow Bubble a Docker socket, or the socket of a Podman that runs as root:
whoever reaches either is root on the machine. Burrow Bubble asks the Podman on the socket whether
it runs as root, and gives Rivets no computers if it does.

1. On the machine, install Podman and make a user for computers and nothing else, with the id the
   server runs as in its image:

   ```sh
   sudo useradd --uid 10001 --create-home --shell /usr/sbin/nologin rivet-computers
   sudo loginctl enable-linger rivet-computers
   sudo -u rivet-computers XDG_RUNTIME_DIR=/run/user/10001 systemctl --user enable --now podman.socket
   ```

   The socket is now `/run/user/10001/podman/podman.sock`, and only that user can open it.
   Podman is all the machine needs: the computer images bring their own init program (tini), so
   it doesn't matter whether the machine's Podman came with one (catatonit).
2. Close the private network to that user. This step is required. Podman without root gives a
   computer its network through pasta, which connects out from the machine's own network as that
   user, so without a firewall rule a computer reaches whatever the machine reaches: your local
   network and router, other containers (Coolify's databases among them), this machine's own
   addresses and a cloud's metadata address with its credentials. This nftables rule turns that
   user away from private, link-local and local addresses and lets it reach DNS and the internet:

   ```sh
   sudo tee /etc/nftables.d/rivet-computers.nft >/dev/null <<'EOF'
   table inet rivet_computers {
     chain output {
       type filter hook output priority 0; policy accept;
       meta skuid 10001 ct state established,related accept
       meta skuid 10001 meta l4proto { tcp, udp } th dport 53 accept
       meta skuid 10001 ip daddr { 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 100.64.0.0/10, 169.254.0.0/16, 127.0.0.0/8 } reject
       meta skuid 10001 ip6 daddr { fc00::/7, fe80::/10, ::1 } reject
       meta skuid 10001 fib daddr type local reject
     }
   }
   EOF
   sudo nft -f /etc/nftables.d/rivet-computers.nft
   ```

   Load the file at boot too (on most systems, include it from `/etc/nftables.conf` and enable
   `nftables.service`). When it starts, the server checks from a throwaway computer whether a
   computer reaches a cloud's metadata address, its gateway or the server itself. If one does, it
   gives out no computers on this server, says so in the log and on the Computers page, and checks
   again only when it starts again. `BURROW_BUBBLE_COMPUTERS_OPEN_NETWORK=1` gives them out anyway,
   for a machine whose network holds nothing to protect. Run without Docker, the server itself is
   that user, so the rule keeps it off private addresses too; run it in Docker if the server itself needs to reach a private address.
3. Start the server with `compose.computers.yaml` added and `RIVET_COMPUTERS_RUN` set to the
   socket's folder:

   ```sh
   RIVET_COMPUTERS_RUN=/run/user/10001/podman docker compose -f compose.yaml -f compose.computers.yaml up -d
   ```

   In Coolify, paste both files' services as one and set `RIVET_COMPUTERS_RUN` under Environment
   Variables. Without Docker, run the server as that user and set
   `BURROW_BUBBLE_COMPUTERS_SOCKET=/run/user/10001/podman/podman.sock`.
4. The log says "Rivets can have computers on this server", then "computers on this server can't
   reach its private network. They're on.", or why they can't. Then, on a paired
   computer, open a Rivet's details and turn Computer on.

**Limits.** `BURROW_BUBBLE_COMPUTERS_RUNNING` is how many run at once (2 by default). When that many
are in use, the one unused the longest is stopped to make room, and a call waits up to 90 seconds
when all are busy. `BURROW_BUBBLE_COMPUTER_MEMORY_MB` and `BURROW_BUBBLE_COMPUTER_CPUS` are the most
one computer gets (2048 and 2). Computers run beside Burrow Bubble, outside its own memory and
processor limits, so count them against the machine. A teammate's limits can include computer hours
a month; the owner has none.

`BURROW_BUBBLE_COMPUTER_DISK_GB` is the biggest home folder one computer keeps (20 by default). A
Rivet's own size can be smaller, never bigger; set it to 4096 to let each Rivet's own size stand, as
before. Podman can't hold a volume to a size without root, so the server measures each home folder
while a tool call runs and every minute while the computer is awake, and stops a computer that's
over it. Its files stay, and the Rivet is told to delete some. Its `/tmp`, `/var/tmp` and
`/run/rivet-computer` are kept in memory, each up to half the computer's, so what a Rivet leaves
there counts toward its memory, not the disk.

**Give Podman's storage a disk of its own.** Measuring finds a full home folder after the fact, so a
Rivet that writes fast can still fill the disk before its computer stops. Keep the storage of the
socket's user (`~/.local/share/containers`, or `graphroot` in its
`~/.config/containers/storage.conf`) on a filesystem apart from the one the server's data folder is
on: a partition or disk of its own, or one with a quota for that user. Then a full computer fills
only that, and the server's database keeps working. In Incus, a storage pool that can hold a volume
to a size (ZFS, Btrfs or LVM) caps each computer's disk itself.

**Memory on a small machine.** When it starts, the server compares the two settings with the
memory the machine has free (`MemAvailable` in `/proc/meminfo`). If you set neither and 2 computers
with 2048 MB each don't fit, it runs 1 computer at a time instead, with up to 2048 MB or, on less,
what's free less 256 MB, in steps of 256 MB; the log says what it chose. With under 1280 MB free it
gives Rivets no computers and the log says why. What you set yourself always stands, and the log
warns when it's more than the machine has free. `compose.computers.yaml` passes both through
empty unless you set them, so a server under compose or Coolify sizes itself too. To choose for a
machine with about 1.6 GB free, set both where the server runs (in Coolify, under Environment
Variables):

```sh
BURROW_BUBBLE_COMPUTERS_RUNNING=1
BURROW_BUBBLE_COMPUTER_MEMORY_MB=1024
```

A limit is a ceiling, not a reservation: a computer takes what its programs use, and a stopped one
takes only disk.

**When a computer can't start.** The Rivet is told that its computer couldn't start and that the
server's owner needs to look, with what Podman said after it. The same line is in the server's log
and under Computer in the Rivet's details, which says "Couldn't start" until a start works.

**What's in one.** Computers are made from `ghcr.io/rivetsoft/rivet-computer` at the version this
server was built with: Debian with Rivet Notes, Files, Edit, Calendar, Bookmarks and Terminal and
rivetctl, which a Rivet uses from the command line, and no provider or sign-in. The server fetches it
when it starts. If it can't, computers are made from a plain Debian image built on the machine,
without the apps, and the log says why. `BURROW_BUBBLE_COMPUTER_IMAGE` names another image; one that
doesn't start through an init program of its own (tini, catatonit or dumb-init as its entrypoint)
is given Podman's, which then has to be installed on the machine (catatonit). Before a
Rivet's first tool call after its computer starts, the server reads the computer's version
(`/etc/rivet-computer-version`), and a computer from another version, or with none, is made again
from the right image, keeping its home folder; what was installed outside it is gone.

**Who a Rivet is in its computer.** Its programs run as a plain user, `rivet`, with the home
folder `/home/rivet`: commands from `run`, the apps, the screen and the browser. That user holds
no capability, there is no `sudo`, and nothing in the computer lets it become root. So a Rivet
installs into its home folder, which is on its path: `pip install` (which goes to `~/.local`), a
Python venv, `npm install -g` where there's Node, `cargo install`, or a program put in
`~/.local/bin`. System packages come with the image: `apt-get install` and `sudo` answer with a
sentence saying so and what to do instead, and a Rivet that needs one tells you. To add system
packages for every computer, build an image from `rivet-computer`'s with them in it and name it
in `BURROW_BUBBLE_COMPUTER_IMAGE`. Before version 6 of the image a Rivet was root in its computer
and could run `apt-get install` itself; what it installed that way was already lost whenever the
computer was made again.

A computer made before this is made again on its next use, and its home folder is handed to
`rivet`. With a rootless Podman (4.3 or later) that takes no time at all: the user in the computer
is the user that runs Podman, so the files are already its own. With Docker, a Podman that runs as
root, or Incus, root in the computer changes the owner of what isn't `rivet`'s yet when the
computer starts, the folder itself last, so a start that was cut short carries on from where it
stopped; a shared folder is never touched. Only that step and installing the Rivet apps run as
root, and neither is something a Rivet can ask for.

**A screen (early).** Each computer from that image also has a screen: a desktop inside it,
Softcore with Rivet Shell at 1280×800, drawn in software with no graphics card. A Rivet's first
screen tool starts it, in a few seconds, and it stops after 5 minutes unused or when the computer
stops, so a Rivet that only uses the apps' own tools never runs it. The tools are `screen`,
`list_windows`, `focus_window`, `open_app`, `click`, `type`, `key`, `scroll` and `drag`,
and `run_in_terminal`, which runs a command in a Rivet Terminal window on that screen where a
person watching sees it. A Rivet is told to use the apps' own tools first. Clicks and keys go in
through the compositor inside the computer, and nothing in it listens on a port.

**Debian's fixes, each week.** GitHub builds the image again once a week with Debian's current
packages and browser, and publishes it under the same version. The server fetches that image
again once a day. A computer that's asleep and was made from an older build is made again from
the newer one the next time it wakes: its home folder stays, and nothing else a Rivet made is lost: outside its home, a Rivet's programs
can write only to `/tmp` and the like, which are kept in memory and emptied each time it sleeps
anyway. A computer
that's awake is left alone until it has slept. The first wake after a newer build is slower by a
few seconds, and the server fetches about 190 MB a week for it, the browser's layer; the Rivet
apps' layer is fetched only when the apps change. In Incus and at Boat the browser is Debian's
package, installed when the computer is made: in Incus each start looks for Debian's newer one,
at most once a day and without the start waiting for it; at Boat it's renewed when the computer
is made again.

**A web browser (early).** Each computer from that image has Chromium, Debian's own package. A Rivet uses it through ten
tools: `browser_open` opens a page and gives its title, address and text, with a number after each
link and on each button and field; `browser_read` reads on; `browser_click` and `browser_fill` use
those numbers; `browser_back`, `browser_tabs`, `browser_switch_tab` and `browser_close_tab` move
between pages; `browser_picture` takes a picture of a page; and `browser_download` saves a file
in the home folder, in Downloads unless the Rivet names another place inside it. The browser
starts on the first of these, not with the computer. Without the screen it runs with no window,
and stops after 5 minutes unused. While the screen runs it's a window there, pinned in the dock, so
Watch Screen shows what the Rivet does in it and Take Over makes these tools wait along with the
rest; when the screen starts or stops, the browser starts again the other way with the
same pages. A program in the computer starts Chromium and talks to it over a pipe, so the browser
listens on no port.

What it may reach is what the computer may: with a Rivet's Internet switch off the computer has no
network at all, so the browser opens only pages inside it, and Chromium's own name lookups over
HTTPS are off besides. Policies in the image turn off sign-in to Google, sync, usage and crash
reports, field trials, component updates, Safe Browsing lookups, translation, search suggestions,
autofill and the offer to save passwords, and make DuckDuckGo the search. Cookies and the rest of
the profile are in the computer's home folder, so a site a Rivet signed in to stays signed in
after the computer sleeps, and none of it leaves the computer. No sign-in of yours is put there:
a Rivet is signed in only where it was given an account and signed in itself.

Chromium always runs inside its own sandbox, and is never started with it off. Each page's
process is in namespaces of its own, with no network of its own, behind a filter on what it may
ask the kernel. So a page that breaks Chromium's page process is still shut in there, and one that
got out of that would be where the Rivet's own commands already run, with the Rivet's files and
cookies and the same network, no nearer to the server or to your files than `run` is. On a
computer where the sandbox can't start, there is no browser: the browser tools answer "The web
browser can't run safely on this computer: its sandbox couldn't start here, and it never runs
without one. Tell the person." That happens where programs still run as root, and on a machine
that forbids user namespaces to plain users.

That sandbox is why a computer keeps one capability in its allowed set that it used to drop,
SYS_CHROOT. Chromium shuts a page in by making a user namespace and calling `chroot` inside it,
and a container refuses that call to everything in it unless the capability is in its set. No
program in the computer holds it: a Rivet's programs run as `rivet` with no capability and no way
to gain one, so `chroot` fails for them as before, except inside a namespace the user made
itself, where it reaches nothing the user couldn't already. The computer's root, which only
starting the computer and installing the apps use, could chroot inside the computer, which gets
it nowhere new. NET_RAW, MKNOD and AUDIT_WRITE stay dropped.

A page costs memory: about 420 MB for the browser with one plain page, and 560 to 770 MB with one
heavy page, beside about 150 MB for the screen. A computer with the default 2048 MB has room for a
few tabs. In one with 1280 MB, one or two ordinary pages work and a heavy one can run out, and
then the tool says the page crashed for memory and to close tabs. Drawing is in software, so
scrolling an ordinary page takes most of two processors while it moves. Rough edges: pages inside
frames aren't read, a field that picks a file to send can't be filled, and a computer in a
virtual machine whose system has no `chromium` package (Ubuntu ships it only as a snap) has no
browser, and its browser tools say so.

**Watching the screen, and Take Over (early).** In the web app, a Rivet's details have Watch Screen
while its computer is on. It shows the screen live, at its own shape, in a desktop window or on a
phone. The pictures come through this server: it runs a small program in the computer through
Podman, which sends a PNG of what changed at most 8 times a second and nothing while the screen is
still, and the page gets them in an event stream. The computer opens no port for it. Watching an
asleep computer shows that it's asleep, with a button to wake it; it isn't woken otherwise. A
computer without the Rivet apps says it has no screen. On a paired computer, Take Over sends your
clicks, keys, typing and scrolling to the screen while all of the Rivet's tools wait, and the bar
always says who has the screen. What you type goes into the Rivet's computer, where a program
the Rivet started before can still see it, so type only what you'd be fine with the Rivet knowing,
and no password of yours. Hand Back gives it back, and so does closing the view, or 20
seconds with no sign of the page that took it, so a closed tab never leaves a Rivet waiting. A
phone watches; taking over needs a paired computer, as changing a Rivet does. On a touch screen a
tap clicks, a long press is a right click, a drag scrolls and Keyboard types; dragging with a
finger and pinching to zoom aren't there yet. While someone watches, the screen and the computer
stay up, and that time counts toward the person's computer hours; when the view closes, both stop
when idle as before. One program runs per computer however many views are open. Rough edges: the
picture is a little behind the screen (an eighth of a second at least), and pointer moves are
sent at most 10 times a second, so hovering feels slower than on a desktop.

**Blocking a computer's tools.** On a paired computer, the Integrations page lists each Rivet's
computer, its tools grouped by app, each with a switch, and one switch for all of an app's tools.
A tool switched off isn't offered to that Rivet, and a call to it is refused. Every tool starts on.
The list is the one the computer gave the last time it was asked, kept on the server, so it shows
without starting the computer, and is empty until the Rivet first answers with its computer on.

**What a Rivet's provider can reach.** Not Podman. The provider gets one tool server, which only
passes its requests to Burrow Bubble with a token kept in that Rivet's own folder, and Burrow Bubble
decides whose computer that means. The Podman socket is walled off from providers with the rest of
the server's data. On Linux 7.1 or later that includes connecting to it; on an older kernel the
wall covers files but not sockets, and the log says so at start. That's why the socket's user
should own nothing else on the machine.

**Cleaning up.** Each computer is tagged with this server and its Rivet. Deleting a Rivet removes
its computer, and at start and every hour the server removes any computer carrying its tag whose
Rivet is gone, and stops any left running by a server that stopped. If the data folder isn't
there, it removes nothing.

Check a setup end to end with `tests/computers-live.sh`, which makes a scratch
server, a Rivet and its computer, runs its tools, and confirms nothing is left behind.

### At Boat

Rivetsoft doesn't host computers. [Boat](https://boat.dev) runs them in your own account and bills
you for them directly, by the second while one runs. Each is a virtual machine with Rivet's apps
installed on first start, as `rivet-computer`'s `image/bootstrap.sh` says, with no provider or
sign-in in it.

1. Set `BURROW_BUBBLE_SECRET_KEY` (Coolify makes one). The Boat key is encrypted with it on the
   server and never shown again, so without it the form can't keep a key.
2. Make a key with Boat's command. The `network.write` action lets the server close each computer
   to incoming connections as it makes it; without it, Boat leaves them open and the server
   removes each one again:

   ```sh
   boat api-key create burrow-bubble --ttl never --actions sandbox.create,sandbox.read,sandbox.update,sandbox.stop,sandbox.resume,sandbox.delete-own,exec,network.write
   ```
3. On a paired computer, open Preferences, then Computers, choose Add Key and paste it. The server
   checks it with Boat before keeping it. Then choose Use Boat.

Only the owner sees the page, and only from a browser paired as a computer. The key never goes to
a Rivet, its provider or a computer, and isn't in any log or answer.

**Limits.** `BURROW_BUBBLE_BOAT_RUNNING` is how many run at Boat at once (4), and
`BURROW_BUBBLE_BOAT_SIZE` their size, `small`, `default` or `large` as Boat names them (`small`). A
computer at Boat stops after an hour unused, and Boat's own timer stops it two hours after the
server last heard from it, so one is never left running if the server goes away.

**A terminal and the files, from Riveting (early).** For a Rivet on this server, Riveting's
Computer section has Open Terminal and Show Files beside Watch Screen. Both come through this
server as the screen does, so the computer still opens no port, and both use the `python3` every
computer already has, so no computer is made again for them.

Open Terminal is a login shell as the computer's plain user `rivet`, never root, in a
pseudo-terminal inside the computer. It's for a paired computer only: a phone, a guest and an
agent's token are refused, and Riveting on a device paired as a phone doesn't show the button.
Each open is written to the activity log. A computer has one terminal per Rivet; it ends when its
window closes, 20 seconds after that window stops answering, and after 15 minutes with nothing
typed. While it's open the computer stays awake and its time counts toward the person's hours.
The Rivet keeps using its computer meanwhile: a terminal is beside the Rivet, not instead of it.

Show Files lists the computer's home folder, a folder at a time, and reads one file up to the
attachment size. Any of the person's devices may; writing a file takes a paired computer and room
in the person's space. Paths are resolved inside the computer and held to the home folder, links
followed and checked, so nothing outside it is listed, read or written. There is no delete, move
or folder download yet. An asleep computer says it's asleep and is never woken by looking.

At Boat the same requests are carried over Boat's command call, where every minute awake is
billed. That part was written from Boat's documentation and has not been run at Boat. The web app
has neither yet. `tests/terminal-live.py SOCKET IMAGE` checks both on a scratch server with a real
Podman socket, through Riveting's own client code.

**Watching the screen and Take Over at Boat (early).** Watch Screen and Take Over work for a
computer at Boat as they do for one on this server, and the computer still opens no port: the
pictures come out through Boat's own command call, and your clicks and keys go in the same way.
This part has been checked against Boat's documentation and a stand-in for its API, not yet at
Boat itself; `boat-live.sh` below checks it with your key. What to expect: Boat lets one command
run 10 minutes, so the view starts over about that often, which shows as the whole screen being
sent again. Input takes one request to Boat for each batch, so it's slower than on this server.
What you type is never kept at Boat, and for a computer made with monitoring off (below) neither
are the screen's pictures.
Watching never starts a stopped computer, which would count as a start at Boat: you wake it with
Wake Computer. While someone watches, the computer isn't stopped for being unused, and Boat bills
for that time as for any other.

**Nothing kept at Boat.** Burrow Bubble makes each computer with Boat's monitoring off, so Boat keeps
no command history, process list or CPU, memory and disk graphs for it, and its dashboard shows
none: what a Rivet's commands print, and its screen while someone watches, pass through Boat
without being kept. Running commands, the live view, stopping and waking don't need monitoring.
Computers made before this keep Boat's history, 7 days of every command's output and of the
screen's pictures while watched, until they're made again. The Computers page says how many
there are, and Make Again copies each one at Boat with monitoring off and removes the old one:
one at a time, only once it's stopped and nobody is using it, with everything on its disk kept.
Each copy counts as a start at Boat and takes a few minutes, during which its Rivet waits. Like
the rest of this section, it's written from Boat's documentation and checked against a stand-in
for its API, not yet at Boat itself.

**Boat's 14 days.** Boat may remove a computer unused for 14 days, with its files. With Keep unused
computers on (the default), the server wakes each one for about a minute every 10 days, which Boat
bills for; a Rivet's details say when it was last kept alive. It never wakes a computer whose Rivet
is gone, is archived or has its Computer off. If Boat removed one anyway, the Rivet's next tool call
says so and makes it again from scratch.

**Removing the key.** Remove asks first: Remove Key Only stops your Rivets' computers and leaves them
in your Boat account, where Boat removes them after 14 days unused; Remove Key and Computers removes
them at Boat too.

Check a key end to end with `crates/rivet-computer/tests/boat-live.sh KEYFILE` in a checkout of
[rivetsoft/apps](https://github.com/rivetsoft/apps) (or `BOAT_API_KEY` set),
which makes a computer at Boat, runs commands and writes a file in it, follows a program live as
the screen is watched, stops and starts it, confirms it's closed to incoming connections, and
removes it. It spends a little of the account's time: a few minutes of a small computer, under a
cent, and two starts.

### In Incus

Early: the Incus place is new, and what's rough is listed at the end of this section. If you run
[Incus](https://linuxcontainers.org/incus/) on this machine or another, Rivets' computers can be
containers there, each in a project of their own, so they take none of Burrow Bubble's memory or
processors and none of your Incus's other instances or settings. Rivetsoft hosts nothing here
either: it's your machine.

**How the server reaches Incus.** Over Incus's HTTPS API, with a client certificate that Incus
trusts for one restricted project and nothing else. That's the least power that works from a
container, on the same machine or another, and it's what the server needs: making, starting,
stopping and removing instances in that one project. The other ways in give more:

- The `incus-admin` group and the Incus socket, or a certificate trusted without `--restricted`,
  are as good as root on the machine. The server refuses them: it asks Incus which projects it can
  see, and gives Rivets no computers there if the default project is one of them.
- `incus-user` (the `incus` group's socket) gives each user a restricted project, but one that
  allows nesting, GPUs and the user's own home folder in an instance, and its network has no rule
  keeping instances off the machine's own addresses. The server checks the project it's given and
  refuses one that allows any of these.

The project is restricted, so Incus itself refuses privileged or nested containers, folders and
devices of the machine, and low-level settings, whatever the server asks for. Its network device
carries a network ACL that turns away private addresses, so a computer can reach the internet but
not this machine, your network or another Rivet's computer. The server refuses a project whose
network device has no ACL.

1. On the Incus machine (Incus 6.0 or later, with a storage pool and the `incusbr0` bridge from
   `incus admin init`), as an Incus admin, make the project, its network rule and its profile:

   ```sh
   incus project create rivet-computers \
     -c features.images=true -c features.profiles=true -c features.storage.volumes=true \
     -c features.networks=false -c restricted=true -c restricted.networks.access=incusbr0
   incus network acl create rivet-computers
   incus network acl rule add rivet-computers egress action=reject \
     destination=10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,100.64.0.0/10,169.254.0.0/16,127.0.0.0/8,0.0.0.0/8,224.0.0.0/4,fc00::/7,fe80::/10,::1/128,ff00::/8,64:ff9b::/96,2002::/16
   incus network acl rule add rivet-computers egress action=allow
   incus profile device add default root disk path=/ pool=default --project rivet-computers
   incus profile device add default eth0 nic network=incusbr0 security.acls=rivet-computers --project rivet-computers
   ```

   The last two are IPv6 addresses that carry IPv4 ones (NAT64 and 6to4), which could lead back to
   a private address. If the machine has public addresses of its own, IPv4 or IPv6, add each to
   the reject rule too (`destination=203.0.113.7/32,2001:db8::7/128`), so computers can't reach
   programs listening on them.
   On a machine with ufw, let the bridge through: `ufw allow in on incusbr0`,
   `ufw route allow in on incusbr0` and `ufw route allow out on incusbr0`.
2. Let Incus listen on the network, if it doesn't yet, and make a trust token for the server,
   restricted to the project:

   ```sh
   incus config set core.https_address :8443
   incus config trust add burrow-bubble --projects rivet-computers --restricted
   ```

   The token holds the machine's addresses and its certificate's fingerprint, and works once.
3. Start Burrow Bubble with `BURROW_BUBBLE_INCUS_TOKEN` set to it (in Coolify, under Environment
   Variables). The first time, the server joins Incus with it, which keeps a client certificate in
   `/data/incus`; the token isn't used again. The image has the `incus` command for this. The
   log says "Rivets can have computers in Incus", or why they can't.
4. On a paired computer, open Preferences, then Computers, and choose Use Incus.

To take the server's access away, remove its certificate on the Incus machine
(`incus config trust list`, then `incus config trust remove`); unset `BURROW_BUBBLE_INCUS_TOKEN` and
the server stops using Incus. A server whose data folder is new needs a new token.

**Limits.** `BURROW_BUBBLE_INCUS_RUNNING` is how many run at once (2). Each gets the memory and
processors `BURROW_BUBBLE_COMPUTER_MEMORY_MB` and `BURROW_BUBBLE_COMPUTER_CPUS` say (2048 and 2), 1024
processes, and a disk and home folder of the Rivet's size where the storage pool can cap them
(btrfs, ZFS, LVM, Ceph; on a `dir` pool the home folder's size is checked after each tool call
instead). The project can also carry limits of its own (`limits.instances`, `limits.memory`,
`limits.disk`), which Incus enforces for all of them together. A restricted project can't turn swap
off, so a computer may swap. A computer in Incus stops after 10 minutes with nothing to do, as one on
this server does, and its home folder is a volume of its own that outlives the stop.

**What's in one.** A computer is made from `images:debian/12` (`BURROW_BUBBLE_INCUS_IMAGE` names
another, such as `images:ubuntu/24.04`), and the first time it wakes, `rivet-computer`'s
`image/bootstrap.sh` installs the Rivet apps in it, at the version this server was built with. On
a machine with a fast connection that took under a minute, and the computer reaches the internet
for it even when its Rivet's internet is off. Each time it wakes the server reads its version, and a
computer from another version gets the apps again (about 15 seconds), keeping its files. A Rivet's
programs run as the plain user `rivet` inside it. Setting it up runs as the container's root,
which Incus maps to an unprivileged user on the machine.

**Virtual machines.** Set `BURROW_BUBBLE_INCUS_VM=1` and new computers are virtual machines instead,
on a machine with KVM. Each starts in about 30 seconds, gets a disk of at least 10 GB, and has no
process limit. Computers already made stay what they are.

**Cleaning up.** Each instance carries `user.rivet.server` and `user.rivet.rivet`, and the
hourly pass and deleting a Rivet remove them as they do here. Instances are named `rivet-` and a
hash of the server and the Rivet.

**Rough edges.** It's new: it has been checked against Incus 7.7 with a btrfs pool, containers and
virtual machines, but not yet with a cluster, OVN networks, ZFS or LVM pools, or Burrow Bubble running
in Docker on another machine. Turning a running computer's internet back on restarts it. The live
check is `crates/rivet-computer/tests/incus_live.rs` in rivetsoft/apps; its comment says how to run it.

## What it keeps

Everything is in one folder, `/data` in the container:

- `burrow-bubble.db`: the server's own records, in SQLite. That's people, devices with their token
  digests, pairings that are waiting, and a log of who set up, paired and forgot what. Never a
  person's notes, chats or calendars.
- `instances/<id>/`: one folder per person's instance, for their data in plain files, the way the
  desktop apps keep it. `riveting/` has the same files as Riveting on a computer (`rivets.conf`,
  `chats/`, `rooms/`, `memory/`, each Rivet's provider folder), and `signins/` each provider's sign-in.
- `tools/`: the providers the owner installed, one version each, and `tools/bin` linking to them.
- `backups/`: a copy of the database from before each upgrade.

To back up Burrow Bubble, stop it and copy that folder. A newer Burrow Bubble upgrades the database
when it starts, after saving a copy in `backups/`. An older one refuses to start on a newer
database instead of guessing.

## The API, so far

All JSON. A device sends its token as `Authorization: Bearer TOKEN`; the web app uses a cookie
that its own script can't read.

| Request | What it does |
| --- | --- |
| `GET /health` | `{"status": "ok", "version": …, "set_up": true}` |
| `POST /api/v1/setup` | `{"code", "name", "device"}`: makes the owner and their first device; answers with its token |
| `POST /api/v1/pairings` | `{"kind": "computer" or "phone"}`, from a computer: a code and a link for a new device |
| `POST /api/v1/pair` | `{"code", "device"}`, with the code or the link's secret: answers with the new device's token |
| `GET /api/v1/me` | Who this device is, and whose |
| `GET /api/v1/devices` | Your devices |
| `GET /api/v1/people` | Everyone on the server with their role, devices, size and limits, and the invites still open, for the owner and admins; anyone else gets only themselves. `owner` is the owner's name |
| `POST /api/v1/invites` | `{"name", "hours", "limits"}`, owner or admin, from a computer: an invite's `code` and `path` (`/join#SECRET`), shown once. `limits` is `{"storage" (bytes), "devices", "rivets", "providers", "computer_hours" (a month)}`, each `null` for no limit |
| `DELETE /api/v1/invites/ID` | Cancels an invite: the owner or an admin any, anyone else their own |
| `POST /api/v1/join/look` | `{"code"}`, the code or the link's secret: who made the invite, and for a share (`role: "guest"`) what it shares |
| `POST /api/v1/join` | `{"code", "name", "device"}`: makes the teammate and their instance, or the guest and their share, and this device, a computer; answers with its token |
| `PATCH /api/v1/people/ID` | Owner or admin: `{"role": "admin" or "teammate"}` and `{"limits"}`. No one changes their own limits |
| `POST /api/v1/people/ID/owner` | The owner: makes an admin the owner, and becomes an admin |
| `DELETE /api/v1/people/ID` | Owner or admin: removes someone. Their devices stop at once; what they kept is deleted after 30 days |
| `GET /api/v1/people/ID/export` | Owner or admin: what someone removed kept, as a .tar.gz |
| `DELETE /api/v1/people/ID/instance` | Owner or admin: deletes what someone removed kept, now |
| `GET /api/v1/me/export` | From a computer: your own things, as a .tar.gz |
| `POST /api/v1/me/leave` | Leaves the server (not the owner). `{"now": true}` deletes what you kept at once |
| `GET /api/v1/shares` | `mine` (what you share, with whom), `with_me` (what's shared with you, and by whom), your open `invites` to shares, the `people` you can share with, `can_share`, and the `calendars`, `address_books` and `bookmark_groups` you can share (`id`, `name`) |
| `POST /api/v1/shares` | `{"kind": "vault", "room", "calendar", "contacts" or "bookmarks", "thing" (a vault's name, a room's id, a calendar's or address book's folder, or a bookmark group's id), "access": "read" or "edit"}` from a computer, for a room with `"memory"` and `"board"` (true to show them), with `"person"` (someone on the server) or `"name"` and `"hours"` for an invite, whose `code` and `path` are shown once |
| `PATCH /api/v1/shares/ID` | The sharer: `{"access": "read" or "edit"}`, and for a room `"memory"` and `"board"` (true or false) to show or hide them; what's left out stays |
| `DELETE /api/v1/shares/ID` | The sharer stops sharing, or the person it's shared with leaves it |
| `GET /api/v1/shared-notes/ID/changes`, `/notes`, `/file`, `/todos`, `/move`, `/remove`, `/restore` | A vault shared with you, through its share: the same calls as `/api/v1/notes/VAULT/…`. Shared to read, `PUT` and `DELETE` answer 403 |
| `GET /api/v1/shared-rooms` | `attachment_max`, the biggest attachment the server takes, and the rooms shared with you: each one's `share`, `conv` (`share:ID`), name, `by`, `access`, its Rivets' names and faces, last line, whether it's `busy`, and the `event` to follow from |
| `GET /api/v1/shared-rooms/ID/lines` | A shared room's lines, as `/api/v1/riveting/chats/CONV/lines` gives them, with the sharer's lines under the sharer's name |
| `POST /api/v1/shared-rooms/ID/messages` | `{"text", "files"}` under your name, shared to write only (403 otherwise); the room's Rivets answer on the sharer's sign-ins. `files` names attachments already sent |
| `GET /api/v1/shared-rooms/ID/memory` | The room's memory (`items` with `text` and `pinned`, `used`, `max`), when the share shows it (404 otherwise) |
| `GET /api/v1/shared-rooms/ID/board` | The room's cards as their faces show them (`id`, `title`, `rivet`, `state`, `column`, `priority`, `due`, `waiting`, `moved`), when the share shows the board (404 otherwise). Never a card's notes, its history or who made it |
| `POST /api/v1/shared-rooms/ID/board` | `{"title", "rivet"}`: a card in To do for one of the room's Rivets or none, shared to write and showing the board only. The owner's board says which guest made it |
| `PUT /api/v1/room-limits/ROOM` | `{"per_day": N}` or `{"per_day": null}`: the most messages a day everyone one of your rooms is shared with may write in it, from a computer. Past it, their messages get 429 |
| `POST /api/v1/shared-rooms/ID/files` | The file's bytes as the body, `?name=NAME`: keeps an attachment in the shared room, shared to write only (403 otherwise), up to `attachment_max` from `GET /api/v1/shared-rooms`, and answers the name it's kept under |
| `GET /api/v1/shared-rooms/ID/files/NAME` | An attachment a line of the shared room names, as `/api/v1/riveting/chats/CONV/files/NAME` gives it |
| `GET /api/v1/shared-rooms/ID/events` | The sharer's event stream with only that room's `line`, `ended`, `count`, `busy` and `idle` events, under `share:ID`. It ends when the share does |
| `GET /api/v1/audit` | The activity log, newest first: everyone's for the owner and admins, your own otherwise |
| `DELETE /api/v1/devices/ID` | Forgets a device; a phone may forget only itself |
| `PATCH /api/v1/devices/ID` | From a computer: renames a device (`name`), or makes a computer a phone (`kind: "phone"`), which narrows its token at once. A phone can't become a computer; pair it again instead. Your last computer can't become a phone |
| `GET /api/v1/events` | Server-Sent Events: every change to your Rivets as it happens, each with an id. Send `Last-Event-ID` (or `?last=ID`) to get what you missed; `reload` means read everything again. A `board` event carries the cards that changed (`cards`, each whole) and the ones taken off (`gone`, each `id` and `conv`), whoever changed them: a Rivet, you on any device, or a guest of a shared room. A shared room's stream says only that its cards changed (`{"type": "board", "conv"}`), and the guest reads its board again. Each request still waiting on you (`ask`, `missing`) comes first, with no id; `answered` closes one |
| `GET /api/v1/riveting` | Your Rivets and rooms with each one's last line (and each Rivet's face), the providers (`engines`), and the newest event's id. `me` is the name on your own lines; `asks` holds each request still waiting on you |
| `POST /api/v1/riveting/rivets` | `{"name", "title", "soul", "model"}`, from a computer: adds a Rivet. `model` is `claude`, `codex`, `grok`, `claude:MODEL` or empty for the first installed |
| `POST /api/v1/riveting/rooms` | `{"name", "members", "lead"}` by Rivet name, from a computer: makes a room |
| `GET /api/v1/riveting/chats/CONV/lines` | A conversation's lines, `?from=N&limit=N`. `CONV` is `chat:ID`, `room:ID` or `side:ID` |
| `POST /api/v1/riveting/chats/CONV/messages` | `{"text", "files"}`: writes in a chat or a room; the answers come as events. `files` names attachments already sent |
| `POST /api/v1/riveting/chats/CONV/files` | The file's bytes as the body, `?name=NAME`: keeps an attachment with the conversation, up to the server's limit (`attachment_max` in `GET /api/v1/riveting`), and answers the name it's kept under |
| `GET /api/v1/riveting/chats/CONV/files/NAME` | An attachment: a picture as itself, anything else as a download |
| `POST /api/v1/riveting/chats/CONV/stop` | Stops every turn that conversation started |
| `POST /api/v1/riveting/rivets/ID/token` | `{"token"}`, from a computer: answers a Rivet's `ask` event; empty to close it |
| `GET /api/v1/riveting/board` | The board's cards |
| `POST /api/v1/riveting/board/cards` | New Card: `{"title", "rivet"}` (a Rivet's id or name) and, when it has them, `priority` (`low`, `high`, `urgent`), `due` (`2026-12-10` or `2026-12-10 14:00`, on your clock) and `notes`. The card goes in To do and its Rivet is told in its chat, which starts its turn. 201 with `{"id", "card"}`. Any of your devices |
| `PATCH /api/v1/riveting/board/cards/ID` | Changes a card: any of `title`, `notes`, `priority`, `due` (null takes it off), `rivet` (gives it to that Rivet, who is told in its chat) and `state` (`todo`, `working`, `needs`, `done`: moves it). Each change is a step in the card's history. 200 with `{"card"}`; 400 with a sentence, and nothing changed, when any part can't be read. Any of your devices |
| `DELETE /api/v1/riveting/board/cards/ID` | Takes a card off the board for good. A paired computer only |
| `PUT /api/v1/riveting/zone` | `{"zone": "America/New_York"}`: your time zone, as the web app and Riveting send it, so a Rivet's "due tomorrow" is your tomorrow and not the server's. The overview's `zone` is the one kept, null until a device sends one |
| `GET /api/v1/riveting/memory/WHOSE` | A Rivet's (`rivet:ID`) or a room's (`room:ID`) memory: its lines with which are pinned, and how much of the 4 KB file it uses. `PUT` with `{"text"}`, from a computer, writes it |
| `GET /api/v1/riveting/engines` | Each provider: installed, version, and whether you're signed in |
| `POST /api/v1/riveting/engines/NAME/install` | The owner, from a computer: installs or updates `claude`, `codex`, `grok` or `opencode` |
| `POST /api/v1/riveting/engines/NAME/sign-in` | From a computer: starts that provider's sign-in; `sign-in` events carry its link and code |
| `POST /api/v1/riveting/engines/NAME/sign-in/code` | `{"code"}`: the code the sign-in page showed |
| `DELETE /api/v1/riveting/engines/NAME/sign-in` | Signs you out of that provider |
| `PUT /api/v1/riveting/services/openrouter/key` | `{"key"}`, from a computer: saves your OpenRouter key for OpenCode, sealed. `DELETE` removes it. It is never sent back |
| `POST /api/v1/riveting/services/openrouter/key/test` | From a computer: asks OpenRouter whether the saved key works; `{"ok", "sentence"}` |
| `GET /api/v1/riveting/services/openrouter/models` | OpenRouter's models, each with its `price`, whether it can call `tools`, and whether you have it `on`; `?fresh=1` asks OpenRouter again |
| `PUT /api/v1/riveting/services/openrouter/models` | `{"id", "on"}`, from a computer: turns one of those models on or off for your Rivets |
| `GET /api/v1/push` | This device's notifications: `on`, and the server's public `key` to subscribe with |
| `PUT /api/v1/push` | A browser's push subscription (`endpoint`, `keys.p256dh`, `keys.auth`): this device's notifications go there |
| `DELETE /api/v1/push` | Turns this device's notifications off |
| `DELETE /api/v1/devices/ID/push` | Turns a device's notifications off; a phone may turn off only its own |
| `POST /api/v1/push/looking` | `{"conv"}`: the conversation on this device's screen, so none of its notifications arrive there; `null` when none is |
| `GET /api/v1/app-passwords` | Your app passwords: name, when made and last used, never the password |
| `POST /api/v1/app-passwords` | `{"name"}`, from a computer: makes an app password for /dav; the reply has it, its `user` name, once |
| `DELETE /api/v1/app-passwords/ID` | From a computer: revokes one at once |
| `GET /api/v1/calendar` | `?from=YYYY-MM-DD&days=N` (up to 62): your calendars, then those shared with you (with `shared_by`), and their events in those days. Timed events are UTC instants; all-day ones are dates |
| `/dav/` | CalDAV and CardDAV: `Authorization: Bearer` with a device's token, or Basic with your name and an app password. The page's cookie isn't taken. What's shared with you is at `/dav/calendars/@SHARE/` and `/dav/contacts/@SHARE/` |
| `/.well-known/caldav`, `/.well-known/carddav` | Lead to `/dav/` |
| `GET /api/v1/bookmarks` | Your groups and bookmarks with their ids, the version and the newest clock, and `shared`: each group shared with you, with its `share`, `by`, `access` and newest `clock`. A guest's own `groups` are empty |
| `POST /api/v1/shared-bookmarks/SHARE/changes` | As `/api/v1/bookmarks/changes`, for a group shared with you: only its links change, on a share to edit, and the answer holds only that group's fields |
| `GET /api/v1/bookmarks/icons/ID` | A bookmark's site icon, fetched and kept by the server; 404 when it has none |
| `POST /api/v1/bookmarks/changes` | `{"since", "changes": [{"record", "field", "value", "clock"}]}`: takes a device's changed fields and answers with every field changed since that version, and the new version |
| `GET /api/v1/start-links` | Your start page links: name, when made and last used, never the link |
| `POST /api/v1/start-links` | `{"name"}`, from a computer: makes a read-only start page link; the reply has its `path`, once |
| `DELETE /api/v1/start-links/ID` | From a computer: revokes one at once |
| `GET /api/v1/notes` | Your vaults on the server, each with how many notes and its version, Rivet memories once Riveting has run (`memories`, and `read_only` on a phone), and the vaults shared with you (`shared`) |
| `POST /api/v1/notes` | `{"name"}`, from a computer: adds a vault, or answers 200 if it's there |
| `GET /api/v1/notes/VAULT/changes` | `?since=VERSION`: every file changed since, with its version, hash, size and whether it's deleted |
| `GET /api/v1/notes/VAULT/notes` | For the phone: the notes with their titles, first lines, tags and open todos; `?q=` keeps those with every word; `?tasks=1` adds each note's todo lines (`tasks`, each with its line in the file) and the todo tags (`todo_tags`) |
| `POST /api/v1/notes/VAULT/move` | `{"from", "to"}`: moves or renames a note or a folder, with every file in it, each written at its new place and deleted from the old one. 409 when something is there already; a folder can't go inside itself. Rivet memories answer 403 |
| `POST /api/v1/notes/VAULT/remove` | `{"path"}`: deletes a note or a folder, every file in it, into the trash; `undo` lists each with its version before and after |
| `POST /api/v1/notes/VAULT/restore` | `{"items"}`: `remove`'s `undo`, to bring those files back from the trash |
| `GET /api/v1/notes/VAULT/todos` | The vault's todos: each with its note's path, title and version, its line, the line as written (`raw`), its words, box, tags, due date, priority (0 to 3) and notes, with the todo tags and whether the vault is read only |
| `POST /api/v1/notes/VAULT/todos` | `{"title", "notes", "due", "priority", "tags", "path", "folder"}`: adds a todo at the end of the note `path`, else in a note of its own in `folder` (`todos` when left out, `""` for the top) |
| `PUT /api/v1/notes/VAULT/todos` | `{"path", "line", "raw", …}`: changes a todo if its line still reads `raw`; only `mark` (`" "`, `"/"` or `"x"`) sets its box, the fields set the rest, and `to` moves it to another note (`""`: a note of its own). 409 when the line changed. `undo` has each note as it was, with its version, to write back |
| `DELETE /api/v1/notes/VAULT/todos` | `?path=&line=&raw=&folder=`: deletes a todo and its notes; a note of the todos folder left empty goes to the trash. `undo` as above |
| `GET /api/v1/notes/VAULT/file` | `?path=`: a file's bytes, with its version in `X-Rivet-Version`. A note comes as plain text, anything else as a download |
| `PUT /api/v1/notes/VAULT/file` | `?path=&base=`: writes a file made (base 0) or changed on the version `base`. A note changed since is merged (`merged: true`, read it again); otherwise 409 with the server's version |
| `DELETE /api/v1/notes/VAULT/file` | `?path=&base=`: deletes a file into the trash; 409 when it changed since |
| `POST /mcp` | MCP (JSON-RPC) for an agent's token: `initialize`, `tools/list`, `tools/call`, `ping` |
| `GET /.well-known/oauth-protected-resource`, `GET /.well-known/oauth-authorization-server` | Where an agent signs in (RFC 9728, RFC 8414) |
| `POST /oauth/register`, `GET /oauth/authorize`, `POST /oauth/token` | An agent's sign-in: registration, the approval page, and its code exchanged with PKCE |
| `GET /api/v1/agents`, `POST /api/v1/agents`, `DELETE /api/v1/agents/ID` | The switch and the agents let in; a token made by hand (shown once); forgetting one |
| `GET /api/v1/ai` | Whether AI may read each app's and each item's data: `{"apps": {APP: {"on", "set"}}, "items": {APP: [{"id", "name", "ai", "set"}]}}`, APP being notes, calendar, contacts or bookmarks |
| `PUT /api/v1/ai/APP` | From a computer, `{"on"}`: the app's switch, which every item of the app then follows |
| `PUT /api/v1/ai/APP/ID` | From a computer, `{"on": true, false or null}`: one item's switch, or null to follow the app's |
| `GET /api/v1/settings` | From a computer: the apps whose settings sync, with how many settings each has |
| `GET /api/v1/settings/look` | For any device: the look a computer synced last (`theme`, `accent`, `style`, and the `app` that synced it), or `{}` when none has |
| `PUT /api/v1/look/desktop` | From a computer, `{"colors": {NAME: "#rrggbb"}}`: its desktop's colors now, NAME being accent, accent_fg, window_bg, window_fg, view_bg, view_fg, headerbar_bg, sidebar_bg, popover_bg, secondary or tertiary. Answers `{"changed"}`; a change is sent to the person's devices as a `desktop-look` event |
| `GET /api/v1/look/desktops` | For any device: the person's computers that have sent colors, `{"desktops": [{"device", "name", "colors", "at", "this_device"}]}` |
| `POST /api/v1/settings/APP/changes` | `{"since", "changes": [{"key", "value", "clock"}]}`: takes the newer changes and answers with every setting changed since, and the value kept for each one sent. From a computer, or for `rivet-cloud-web` (the web app's own) from a phone too |
| `GET /api/v1/shell-profiles` | For any of the person's devices: their Rivet Shell profiles, newest first, `{"profiles": [{"id", "name", "computer", "made", "size"}]}` |
| `POST /api/v1/shell-profiles` | From a computer: a profile file as Rivet Shell exports it (up to 40 MB). Kept under its name, replacing one with the same name; answers with its record. The computer is the device that sent it |
| `GET /api/v1/shell-profiles/ID` | For any of the person's devices: one profile, as it was kept |
| `DELETE /api/v1/shell-profiles/ID` | For any of the person's devices: deletes one profile |
| `GET /start` | The start page, for a paired browser; `/start/LINK` through a start page link |
| `GET /`, `/pair`, `/join`, `/approve` | The web app, for a browser |
| `GET /app/` | The web app where a phone installs it, with its manifest, icons and service worker |
| `GET /app/bots/RRGGBB.svg` | A Rivet's face in its color, the drawn Rivet Riveting shows |

## Building on it

Burrow Bubble shares its Rivet crates (`rivet-team`, `rivet-engine`, `rivet-computer` and the
rest) with the apps in [rivetsoft/apps](https://github.com/rivetsoft/apps), and builds them from
there at the commit `Cargo.toml` pins. `cargo build` and `cargo test` at the top of this repository
build and check it; [AGENTS.md](AGENTS.md) says how to move the pin.

Each feature to come is a module beside `auth` and `store`, with its routes in `http.rs` and a
new migration at the end of `store::MIGRATIONS` when it needs records of its own. Its data goes
under the person's instance folder.

## License

MIT OR Apache-2.0, like the Rivet apps: [LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE).
