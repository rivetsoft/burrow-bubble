# Changelog

## Unreleased

- **Pinned Rivets and sections.** Rivets shows the pins and sections you make in Riveting, on a
  phone as well as in a wide window. Right-click a Rivet, or long-press it on a phone, to pin it or
  move it to a section. In a wide window you can also drag Rivets between groups. Clicking the
  Rivet's name above the chat shows or hides its details.
- **Site icons in Bookmarks.** Each bookmark shows its site's icon, or its first letter when
  there's none. The server fetches and keeps the icons, so your browser never asks another site
  for one.
- **Rivet memories in Notes.** Once your Rivets run on the server, Notes has a vault called Rivet
  memories with a note for each Rivet's and each room's memory. A Rivet reads what you change on
  its next turn, and a line it adds while you edit another is merged with your change. Change it
  from a paired computer, in the web app or in Rivet Notes; a phone reads it.
- **Your computer's colors, or any Rivet palette.** Preferences, Look can match the look your
  paired computers sync, which it does by default once one has synced, or use one of the color
  schemes every Rivet app offers, such as Nord or Gruvbox, or an accent in light or dark. Modern or
  Retro goes with the palette or the accent.
- **Add to home screen on every phone.** Preferences, Devices now shows how to add Rivet Cloud to
  your home screen on an iPhone or iPad (Share, then Add to Home Screen), keeps the Install button
  where the browser offers one, and otherwise points to the browser's menu. On a server reached
  without https, it says to open its https address instead, since phones only install from there.
- **Riveting in the browser.** In a wide window, Rivets is laid out like Riveting: a row of icons
  for the views, your Rivets and rooms, and your archived Rivets on the left, the chat in the middle, and the open
  Rivet's details on the right, saved as you change them. Chats show reasoning, messages between
  Rivets, attachments and reactions; rooms offer @names; search finds messages in a chat. Add
  Rivets, make and change rooms, archive and restore Rivets, and read and change a Rivet's or a
  room's memory, from a browser paired as a computer.
- **A web app in your browser.** Your server's address opens Rivet Cloud as an app: in a wide
  window, a ribbon down the left edge holds Rivets, Notes, Calendar and Bookmarks, and each
  uses the width. Rivets shows your chats beside the open one, and Notes shows the notes beside
  the open note. A narrow window and the phone keep the tabs. The board
  is part of Rivets: one of its views in a wide window, and the Board button in the Rivets
  screen's header on a phone.
- **Preferences behind a cog.** Everything the server's page had is in Preferences now, a page
  each: Apps, Devices, People, Shares, Providers, Calendars and contacts, Start page, AI agents,
  Activity, Look and About. On the phone, the Server tab is the Preferences tab, with the same pages.
- **Turn apps off.** Preferences, Apps has a switch for each app. One turned off leaves the ribbon
  and the tabs on every device you use.
- **A guide for pairing your devices.** After setup, a guide walks you through pairing a computer
  (with what to turn on in Riveting, Rivet Notes, Rivet Calendar and Rivet Bookmarks) and your
  phone, and shows each device as it pairs. Open it again from Preferences, About.
- **More than one vault in Notes.** The vault's name above your notes opens a menu to switch
  vaults, with those shared with you under Shared with me, and a computer's browser can make a new
  vault from it. The notes are one row each, as in Rivet Notes, so long titles and first lines are
  cut short instead of pushing the list out of line.
- **Fixed:** a bookmark changed in the phone app was turned down by the server, because the change
  carried a broken clock.
- **Share a vault.** Under Shares on the server's page, share a Notes vault with someone on your
  server, or with anyone through an invite, to read or to read and change. Someone who joins
  through a share is a guest: they see only what's shared with them and get no Rivet Cloud of
  their own. The vault stays in your Rivet Cloud and counts toward your storage. Change what they
  may do or stop sharing at any time, and their access ends at once; they can leave a share too.
  Rooms, calendars, address books and bookmarks groups can't be shared yet.
- **Teammates.** Invite someone with a link, a QR code or an eight-letter code, and they get a
  Rivet Cloud of their own on your server: their own Rivets, notes, calendars and bookmarks, kept
  apart from yours, with their own provider sign-ins. The server's page lists everyone with how
  much they keep (never what's in it) and the invites still open. Set each teammate's storage,
  devices, Rivets and providers, make one an admin, or hand the server to an admin. Removing
  someone signs out their devices at once and keeps what they had for 30 days, for you to export
  for them or delete. A teammate can export their things and leave. An Activity list shows who
  did what on the server, never what anyone wrote.
- **Providers on the server's page.** A paired computer's browser lists Claude, Codex and Grok
  under Providers, with whether each is installed and signed in. The owner installs and updates
  them there, and you sign in with the link and code the server passes on, or sign out.
- **AI agents can use your notes.** Turn on Let AI agents use my data on the server's page, then
  add the server's `/mcp` address to Claude, ChatGPT or another agent as a connector. The agent
  asks you on the server's page first, and gets only what you tick (read, change). It can list,
  read and search your notes, find open tasks and backlinks, create and edit notes, move them, and
  add and tick tasks. Its changes reach Rivet Notes like another device's. For a script, make an
  agent token by hand. Forget an agent on the same page.
- **Settings sync.** Rivet Notes, Rivet Edit and Rivet Terminal can keep their look, fonts and
  keys the same on every paired computer, once their Sync settings switch is on. Each setting keeps
  the later change, and the server keeps each app's synced settings as a plain file. Window sizes,
  folders and paths are never sent.
- **Notes vault sync.** Rivet Notes syncs each vault whose switch is on, as plain files in a folder
  per vault on the server. A note changed on two devices before they synced is merged when they
  changed different lines, from the version both started from. When they changed the same lines,
  nothing is lost: the first change stays as the note, and the other device saves its copy beside
  it as a conflict copy. A deleted note goes to the server's trash for 30 days.
- **A Notes tab in the phone app**: your vaults, search, reading a note, ticking its tasks, quick
  edits and new notes. It keeps the last lists and notes it saw, and a save made with no
  connection waits and syncs when the server answers.
- **Bookmarks sync and a start page.** Rivet Bookmarks syncs your bookmarks through the server once
  its Sync bookmarks switch is on, keeping each change to a bookmark's name, address, note, group
  or place with when it was made, so changes from two devices both stay unless they change the
  same thing. The server keeps a copy in Rivet Bookmarks' own file, and shows your bookmarks at
  /start as a home page with a search box, in Modern or Retro, light or dark. A paired browser
  opens it as it is; for any other, make a read-only start page link on the server's page, and
  revoke it there.
- **A Bookmarks tab in the phone app**: your groups, search, opening a link, and adding, changing
  and removing bookmarks. It keeps the last list it saw, and changes made with no connection wait
  and sync when the server answers. On Android, sharing a page to the installed app adds it as a
  bookmark.
- **Your calendars and contacts on your server.** Rivet Cloud is now a calendar and contacts server
  (CalDAV and CardDAV) at your server's address followed by /dav. Rivet Calendar adds it as a
  Rivet Cloud account with no password. Phones' calendar and contacts apps, DAVx5 and Thunderbird
  sign in with your name and an app password made on the server's page, one for each app, shown
  once and revocable. Calendars are kept as plain .ics folders that khal and vdirsyncer can read,
  and a deleted one is kept in the server's trash for 30 days. Free/busy and invitations between
  people aren't there yet.
- **A Calendar tab in the phone app** shows the next two weeks of your calendars on the server.
- **Notifications on your phone.** Turn them on in the app's Server tab, and your phone shows one
  when a Rivet answers you or needs you, even with the app closed. A notification names the Rivet
  and says what happened, never what it wrote. None arrives for the chat you have open. The
  server's page turns any device's notifications off, and this browser's on. The server makes its
  own notification key, so no account anywhere is needed. On iPhone, add the app to your home screen
  first; it needs the server on HTTPS.
- **A Rivet that needs you stays asking.** A request a Rivet made while no device was open is shown
  on every device that connects, until someone answers it.
- **The Rivet app for phones.** Open the server's address followed by /app/ on your phone and pair
  it with a code. It shows your Rivets and rooms, each chat as it happens and the board; you can
  write to them, stop an answer, and see when a Rivet needs you. Add it to your home screen to open
  it full screen. It comes in Modern and Retro, light and dark. When the server can't be reached it
  shows what it last loaded and sending is off. A phone that opens the server's page goes to the app.
- **Move your Rivets to the server and back.** Riveting's Move My Rivets sends a computer's Rivets,
  chats, rooms, tasks and memories to the server, and Bring Them Back returns them. A move never
  leaves two copies running: the server refuses one when it already has Rivets, and the copy left
  behind is kept aside, never deleted.
- **Change your Rivets from a computer.** Rename, archive, restore and delete Rivets, change and
  delete rooms, edit memories and react to lines; every device sees the change.
- **Rename a device, or make a computer a phone.** Rename… in the device list changes a device's
  name. A device paired as a computer by mistake can be made a phone there, and it loses the right
  to pair and forget devices at once. A phone can't become a computer in place: pair it again as a
  computer instead. Your last computer can't become a phone.
- **The server's page has Rivet's Modern and Retro looks,** following your system's light or dark,
  with a switch at the top to pick one. Setup asks for the code first, then your name. Pairing a
  device shows a QR code the phone's camera can open, with a countdown to when the code stops
  working, and the new device shows up in your list as soon as it's paired.
- **First version, held back from release.** Rivet Cloud runs as a Docker image, with a compose
  file that works pasted into Coolify, or as a plain program. On first start it prints a setup code
  to its log: enter it on the server's page to become its owner. From a paired computer you pair
  other computers and phones with a six-digit code or a link, see your devices and forget any of
  them.
- **Your Rivets can live on the server.** The server runs their providers, so they keep working with
  your laptop shut: the same Rivets, chats, rooms, hand-offs, board and memory as Riveting, with
  every change sent to your devices as it happens. Talk to them with curl or
  `riveting say --server` for now; the Riveting window comes next.
- **Providers installed and signed in from your computer.** The owner installs Claude, Codex or Grok
  on the server, and you sign in with your own account through a link and code the server passes
  on, since the server has no browser.
- **Nothing is compiled on your server.** The compose file pulls a ready-made image instead of
  building one, and holds the server to 2 GB of memory and two processors by default, so it can't
  crowd out other sites on the same host. Change them with `RIVET_CLOUD_MEMORY` and
  `RIVET_CLOUD_CPUS`. Building from source moved to its own file, meant for a computer
  of your own.
- **You can't lock yourself out.** Your last paired computer can't be forgotten. If you lose every
  computer anyway, `rivet-cloud reset-owner-pairing` on the server prints a code that pairs a new
  one.
