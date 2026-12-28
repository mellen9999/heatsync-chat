# privacy

every host heatsync-chat talks to, what it gets, and why. no analytics, no telemetry, no trackers, no crash reports sent anywhere. this list is read off the code; if you find a host that isn't here, that's a bug.

## the short version

- twitch chat goes straight from your machine to twitch. kick and youtube chat come through heatsync, except a kick line sent with a sign-in made only to send (below): that goes straight to kick.
- your heatsync login token goes to `heatsync.org` and nowhere else. the other tokens in play are the twitch chat token heatsync hands you at login, which goes to twitch's chat server so you can send, and the twitch or kick sign-in you can make only to send, with no heatsync account: it goes to that platform to send and to check it, and its refresh token goes to heatsync only to be renewed (and a kick one to be ended at sign-out) (see [sign in only to send](#sign-in-only-to-send)).
- tokens are never written to a log or drawn on screen.
- every request says `heatsync-chat/<version>` as its user agent and, like any website visit, the other side sees your ip.
- chat lines are never saved to disk, bar the lines that pinged you (the mentions tab, see the bottom) and, only if you turn on `save chat logs` (`/chatlogs`, off by default), every line of your open channels. what is saved is listed at the bottom.

## every host

| host | what for | what leaves your machine | when |
|---|---|---|---|
| `irc-ws.chat.twitch.tv` (wss) | twitch chat | the channels you open. logged out: a random guest name (`justinfan…`). logged in (with heatsync, or with a sign-in made only to send): your twitch name, the twitch chat token, and the lines you type | while the app runs |
| `gql.twitch.tv` | twitch's public web api, with twitch's own public web client id. no cookies, no login | badge lists (global, and each channel you open: its name); a person's name color + picture (their name, when you open their card); prediction banner (the channel's name, every 15s while one runs, slowly otherwise); the stream half of `/status` (channel name); whether a channel is live and since when, once as its history loads, so a stream already under way gets its went-live line in the history (channel name; `/online` off stops it); pfps (names on screen, off by default) | as listed. `/predbanner` off stops the banner checks, `/avatars` is off until you turn it on. if twitch breaks it, see [when twitch's public web api breaks](#when-twitchs-public-web-api-breaks) |
| `static-cdn.jtvnw.net` | twitch emote, badge and picture files | the file request | when a line shows one |
| `heatsync.org` (https + wss) | the heatsync side of everything, see below | see below | while the app runs |
| `cdn.heatsync.org` | heatsync emote and upload pictures | the file request | when a line shows one |
| `7tv.io` | 7tv emote data | the global set; for each channel you open, that channel's twitch id; the sets again after a dropped connection; **your own twitch id, each time the app starts logged in or you log in, but only while `7tv paints + badges` is on** (`/paints`; off sends nothing), to find your 7tv user id (so a paint or badge you change on 7tv shows on your own lines right away). with `7tv personal emotes` on (`/personalemotes`), also the id of a 7tv emote set (never a person's id) each time a chatter's personal set is first met | when you open a channel, at login, and when a chatter with a personal set speaks |
| `events.7tv.io` (wss) | live emote changes and paint/badge changes | one connection that subscribes by 7tv id to each open channel's emote set and broadcaster, and to you (only while `7tv paints + badges` is on). with `7tv personal emotes` on it also subscribes to each open twitch channel's twitch id (to hear which chatters there have a personal set) and to each such set's id. nothing about you goes with it: your own twitch id is not in any of these. 7tv can tell from all of this which channels you have open | only while a channel with a 7tv set is open, or `7tv personal emotes` is on with a twitch channel open |
| `cdn.7tv.app` | emote, paint and badge pictures | the file request | when a line shows one |
| `api.betterttv.net`, `cdn.betterttv.net` | bttv emotes and badges | the global set; each open channel's twitch id; the badge list (nothing about you); the file requests | when you open a channel. `/bttvbadges` off hides the badges (the list is still read once at start) |
| `api.frankerfacez.com`, `cdn.frankerfacez.com` | ffz emotes and badges | the global set; each open channel's twitch id (its emotes, its mod/vip badge art); the badge list; the file requests | when you open a channel |
| `fourtf.com` | chatterino badge art | the file request | when a line shows one |
| `d3aqoihi2n8ty8.cloudfront.net` | twitch cheermote art (the pictures of a cheer word like `Cheer100`) | the file request | when a cheer line shows one |
| `kick.com` | a kick channel's subscriber badge art; a kick chatter's profile picture | the channel's name (`/api/v2/channels/<name>`), the same call for both. kick *chat* does not go here, it comes through heatsync | when you open a kick channel (badges); with pfps on (pictures, off by default) |
| `api.kick.com` | sending a kick line with a sign-in made only to send | the channel's name (once per channel, to find its id), then your line (and the id of the line you reply to) with your kick token. nothing of the line goes through heatsync, which sees it come back like everyone's | when you send a kick line with that sign-in; never with a heatsync login |
| `id.twitch.tv` | twitch's own check and sign-out for a sign-in made only to send | your twitch token, to ask twitch whether it still works (twitch asks every app that holds a token to do this); at sign-out, the token and heatsync's twitch app id, to end it | when you sign in, then every hour while the app runs, and when you sign out |
| `files.kick.com` | kick emote pictures | the file request | when a line shows one |
| `yt3.ggpht.com`, `*.googleusercontent.com` | youtube emoji and picture files a relayed line carries | the file request | when a line shows one |
| `api.github.com`, `github.com`, `*.githubusercontent.com` | new versions | asking for the latest release (github sees your ip and which version you run); the download only if you press update (github sends it from its own file host, `*.githubusercontent.com`) | 20s after start, then every 6 hours. off with `/updates` |

images are only ever fetched from the hosts above (an allowlist; anything else, or a link that sneaks credentials into the address, is refused). pictures from any other site that show under a chat line go through heatsync's picture proxy, so that site never sees you.

clicking a link or a video ▶ hands it to your own browser or `mpv`. those talk to that site themselves, outside this app.

## when twitch's public web api breaks

`gql.twitch.tv` is twitch's own website api, not a published one: twitch can change it, rotate its client id or put a check in front of it any time. the app reads it anonymously, in one place (`src/badges/gql.rs`), and treats every answer as untrusted: a 401/403, an `errors` body on a 200, an integrity check, a missing field or no answer in time all count as a failure.

- 3 failures in a row shut that door for 5 minutes, then 10, 20, 40, 60 at most, with one probe each time. while it is shut nothing is sent to twitch. one good answer opens it.
- you get one plain line in the chat the first time, and nothing after.
- what pauses: a person's name color and picture on their card, chatter pictures (`/avatars`), the prediction banner, shared-chat channel names (the chip keeps its number).
- what falls back to heatsync's server (the same data, asked of twitch's published api there): a channel's badges, and the live/viewers/title/game rows of `/status` (no start time, shown as `?`, and no language).
- what never depends on it: chat, sending, emotes, whispers, moderation, the feed. nothing is lost or retried later from a queue.

## what heatsync sees

`heatsync.org` is first-party: same people as the app. it sees:

- **always:** your ip and the app version. the channels you have open (twitch, kick, youtube): the app joins each on heatsync's live connection and sends a heartbeat every 25s, and asks for each channel's recent lines, pin and linked accounts, and for a twitch channel heatsync's flags on its 7tv, bttv and ffz emotes (so one heatsync's scanner flagged stays a word unless you show that category). every 90s (and just after you open a tab) it asks which of your open twitch and kick channels are live, for the red dot on a live tab (their names, no login). the ids of the chatters whose lines are on your screen (to fetch their emote sets, paints and badges, and their sub flair; the emote sets ask with the flagged-content categories you show, so a flagged emote of theirs comes with its picture only if you switched that category on), and the names of the twitch chatters on screen (to fetch their heat for the heat bar; `/heatbars` off stops it, `/subflair` off stops the flair asks). a name you open a card or hover popup for, and the channel you were in. a `#tag` you hover.
- **cheermotes:** the channel's name, once, the first time a cheer line (a line twitch tagged with bits) shows up in a room you have open, to ask for that channel's cheer art. anonymous; an empty answer is asked again after a minute, then two, up to half an hour
- **personal emotes** (`/personalemotes` on, the default): the ids of the emotes in a chatter's 7tv personal set, one ask per set, each time a set is first met (emote ids only, never a person's id or a set's owner), so heatsync's scanner flags can hide the ones it flagged. if heatsync cannot answer, that set stays words.
- **pronouns** (`/pronouns` on, the default): the twitch id of a person when you open their card or name popup, once a day per person. heatsync looks it up on pronoundb.org itself, so pronoundb never sees you or the id.
- **links and pictures in chat** (`/media` on, which is the default): the link of a line that previews (to resolve it) and the address of pictures from other sites (to proxy them). turn `/media` off, or just the preview cards with `/linkpreviews`, and the link is not sent.
- **things you search:** gif search words, chat-log searches, and which person's chat logs you open. emote search too: the word you tab-complete, or the one in the picker's filter box a moment after you stop typing (2 to 50 letters, digits and `_-:.`, lowercased, nothing else is sent), goes to heatsync's emote search with no login and no token, with the providers asked (the picker's `7tv`, `ffz` and `hs` chips). heatsync asks 7tv and ffz itself, so they never see you. what comes back are candidates in the box and thumbnails in the picker, nothing more, each saying what it is flagged as: one your content switches hide is never offered.
- **when you log in:** all of the above is tied to your account, and your token is sent with requests that need it: your synced settings (only the switches that sync, see `docs/contract.md`), follows, mutes and blocks, notes, whispers and dms, feed posts, uploads, sending to kick and youtube, twitch and kick moderation actions, pinning a line and `/nuke` (they run through heatsync, not from your machine), a twitch clip you ask for from a card (the channel's name), your saved emotes and the changes you make to them, your favorite emotes (the account's list, read at login and sent back whole when you pin or unpin one), your notifications, who you follow that's live (asked every 2 minutes while you're logged in, so a kick or youtube go-live gets its went-live line), your twitch follow list when you open `/import` (heatsync asks twitch for it with your link; heatsync sees that you asked, and the live check that sorts it sends the names of those channels, 20 at a time, to heatsync without your token), your list of tabs (synced so your other heatsync windows open the same ones), and which tabs you have looked at.
- **uploads:** the file you pick. jpeg, png, webp and gif are stripped of gps, camera and phone model, timestamps, comments, xmp and thumbnails first (a phone photo keeps its rotation). avif, tiff and video (mp4, mov, webm) are cleaned the same way or refused; only bmp goes as it is, and it can't carry that data.

it does **not** get your twitch chat lines from this app (they go straight to twitch), and a switch that is off sends nothing: `/media` for links and pictures (`/linkpreviews` for just the preview cards), `/pronouns`, `/avatars`, `/updates`, `/predbanner` (opening the prediction view still asks), `/paints` + `/hspaints` for name paints and badges, `/personalemotes` for 7tv personal emotes, `/heatbars` and `/subflair` for heat and flair.

a heatsync emote only draws on a line if that sender's own saved heatsync emotes include it, and never from a search or a catalog (the picker's catalog tiles are previews that vanish when it closes; a picked one joins your saved emotes only when you send a line with it). that holds for live lines, kick and youtube lines, and archived chat logs.

a 7tv personal emote (the set a 7tv subscriber picked, which 7tv shows in any chat) draws only on lines that same chatter sent, and only when 7tv itself says that chatter's twitch id owns the set: never from a search, a catalog or a guess, never on a kick or youtube line, and never offered to you in tab-complete or the picker unless it is your own set. your own set is found from the same 7tv reply that finds your 7tv user, so it needs `7tv paints + badges` on too; `7tv personal emotes` adds nothing about you to what goes to 7tv. at most 1000 chatters' sets are held, about 4000 emotes in all, in memory only: nothing is written to disk.

## sign in only to send

the account screen (`/account`, or `ctrl-l` while logged out) can sign you in with twitch or kick just to send chat, with no heatsync account. youtube has no such sign-in.

- **sign-in:** the app opens `heatsync.org`'s sign-in address in your browser with a one-time challenge and a port on `127.0.0.1` where it waits up to 5 minutes for the browser to come back. you sign in at the platform; heatsync gets the platform's token for you and hands it to this app once, through `/api/auth/native-exchange` (the one-time code and the verifier go there), and keeps nothing: no account, no copy.
- **one login, everything:** the sign-in asks the platform for everything it can do in one step: twitch for chat, your follows list, whispers, mod tools and the ten channel tools (polls, predictions, vips, mods, blocked terms, shoutouts, raids, announcements, chat modes, shield mode), kick for chat and its mod tools. nothing is asked later per tool. a sign-in made before this never opens the browser by itself: when twitch says it holds less, one quiet line says so (once a run) and `ctrl-l` carries the one combined ask. it replaces only the same person's sign-in: another person's is ended at the platform and yours is left alone.
- **renewal:** shortly before the token ends (at most once a minute) the app sends the platform's name and the refresh token to `heatsync.org/api/cli/platform/refresh`, which passes it to the platform and hands the new tokens straight back. it stores none of it. a platform that gives no refresh token just signs in again when it ends.
- **sending:** twitch lines go to `irc-ws.chat.twitch.tv` as your twitch name with that token; kick lines go to `api.kick.com`. a failed send says so; the token is never logged or shown.
- **sign-out:** the file is deleted, and the sign-in is ended at the platform: the app asks twitch itself (both tokens); for kick it sends the refresh token once to `heatsync.org/api/cli/platform/revoke`, which asks kick and keeps nothing (kick only takes this from the app's secret holder). if the platform can't be reached, the chat says so and where to end it by hand.
- **the emote ticket:** with no heatsync login, a line you send files its picks with heatsync first, so other heatsync apps draw them: `POST /api/emote-tickets` with each picked emote's word, provider and id (at most 40), no login, no token. the line then ends in an invisible ticket number. a line with no pick says hello once a day per name instead (no emotes, just that you send through heatsync). if heatsync doesn't answer in 1.5 seconds the line goes out plain. to show the heatsync mark on your name for other heatsync users, heatsync keeps your platform user id, your chat name and when you last sent a line this way, until 30 days after your last line, or until you erase your archive or your account.
- **turning the ticket off:** the setting `tell heatsync the emotes you send` (`/shareemotes`, on by default, kept on this computer) stops all of it: no picks and no hello are filed, and the line leaves exactly as you typed it, with nothing on its end.
- **reading tickets:** for each ticketed line you see, the app asks `GET /api/emote-tickets/<id>` (the ticket number, no login) to draw that sender's picks.

with a heatsync login none of this applies: sends go through heatsync as described above.

## what stays on your machine

in `~/.config/heatsync-chat` (the folder is private to you, `0700`, and so is every file, `0600`; older installs are tightened at start):

- `settings`, `tabs`, `notes`, `filters`, `blocked` (emotes you hid), `hidden_paints`, `emote-frecency`, `recent`, `recent-gifs`, `tabsync` (your heatsync account's tab list as of the last sync, with your heatsync name, so tabs can be matched back after a restart; used only for that account), `presets` (only from older versions, which had settings presets; nothing reads it now and it is safe to delete), `picker-search` (which picker chips are on; never synced)
- `mentions`: the last 500 lines that pinged you, with who sent them and which channel, tagged with your heatsync name so only you get them back. the mentions tab uses it to survive a restart; a file over a day old is dropped, and logging out (or another account logging in) deletes it
- `emotelist`: the emotes you saved on this device, as plain text (each one's word and where its picture lives, never the picture), so signed out you keep them with no account. nothing sends it anywhere: it moves only when you copy its code, or answer yes to the one question at your first sign-in. `emotelistasked`: which accounts that question was answered for
- `token`: your heatsync login
- `grant-twitch`, `grant-kick`: a sign-in made only to send: the access and refresh tokens, when they end, and the platform's name and id for you. deleted at sign-out
- `hello`: the day each name (up to 12) last said hello to heatsync, so it does it once a day
- `own-trace.log`: only when you start the app with `HSC_TRACE_OWN=1` (off otherwise): a line per decision about a line of yours (its id, the room, the road it came by and what became of it) and one per history fetch and room join. no chat text, no token. it stays here; nothing sends it anywhere
- `crash.log`: a line per crash, with anything secret cut out. it stays here; nothing sends it anywhere
- `<name>.bak`: a file the app couldn't read gets moved here and the chat says so, so nothing is lost silently

in `~/.local/share/heatsync-chat/logs` (`$XDG_DATA_HOME` if you set it; private, `0700`/`0600`), **only with `save chat logs` on, which is off until you turn it on**: `<platform>/<channel>/<yyyy-mm-dd>.log`, one plain-text line per message (`[hh:mm:ss] name: text`), plus timeouts, bans, subs and other notices. it covers the lines that arrive while the app runs and the channels you have open; history that loads when you open a tab is not saved. whispers and dms are never saved. it never leaves your machine, and the app never reads, trims or deletes it: the disk space is yours to manage. turning the switch off stops writing; the files stay until you delete them. if a write fails (disk full, no permission) the chat says so once and logging stops until you flip the switch off and on.

in `~/.cache/heatsync-chat/img` (also private): the pictures it downloaded, named by a sha256 of their address, capped at 256MB with the oldest dropped. safe to delete any time.

one window runs at a time (a lock in your runtime folder, `heatsync-chat.lock`); it holds nothing about you.
