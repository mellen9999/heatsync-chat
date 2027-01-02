# changelog

one section per tag, newest first, from the commit subjects. a release needs its entry here before `packaging/release.sh` will cut it.

## 0.4.91 · 2027-01-01

- feat(emotes): your own emote set follows the server's set counter: emotes:ver decides the reconnect read (an older server gets one read after four seconds), the counter comes back with the users batch, and a frame with another number reads once
- fix(emotes): a season copy picked in the box stops being a pick when its season ends, what a send saves does not care that the season ended, and the room is told a season copy only while its season is on
- fix(chat): an emote smaller than the row draws at its own 1x height, centred, never stretched up (site rule, 32px cap)
- fix(marks): a youtube went-live, switched, offline and hot-chat notice names its own channel, so youtube's logo stands where [Y] did in a tab with no youtube channel; a twitch row a youtube channel joined links that channel
- fix(stream): a channel hidden on the account draws no went-live, switched, offline, spike or raid line, by any door

## 0.4.90 · 2027-01-01

- fix(complete): tab reaches every name the tab has seen, not only the last 10 minutes: older names follow a bare word's emotes, and @ reaches up to 2000
- fix(emote): right-click remove on an emote you saved works for any size or format the room draws it in, so a saved 7tv picture no longer shows only block and save
- fix(marks): the gray "not live right now" youtube line and every gray notice wear the platform logo, and a saved tab learns its youtube channel at startup
- fix(deps): the screen-reader bridge's d-bus library is patched (zbus 5.19.3, RUSTSEC-2026-0752)

## 0.4.89 · 2026-12-31

- feat(chat): a hot chatter wears one heat emoji before the name in place of the heat bar: ⚡ from 10, 🌡️ from 100, 🌶️ from 500, 🌋 from 2000, on 7-day heat. the setting keeps its key and reads heat badges
- feat(stream): a switch reads "switched — game", like a go-live. went live and switched wear the darker yellow with a white dot, and the same badges on both rows
- feat(favorites): a pin never says full. past the limit the one used longest ago quietly drops; the account keeps its 32 newest, this machine keeps up to 300 with when each was last used
- feat(newperson): the first-run form lists who is live and tab walks field to field, a refusal that needs a sign-in stays pinned above the box, the tour is three cards that each teach something
- feat(send): a struck chip says why on hover: youtube not live right now, or the platform isn't linked
- feat(feed): a reply to a locked thread says "this thread is locked" in the user's language
- feat(norefresh): a room's bttv, ffz and kick/youtube emote sets are read again every ~5 min while its tab is open, the globals daily, and a changed set is read at once. only a changed set replaces what is drawn, a failed read keeps it
- fix(stream): a go-live and the switch into its game are one line, live, replay and history alike (a real switch still shows). the venalis double, a live line and its replay, is one
- fix(box): an emoji in the message box is a chip as tall as an emote, centred in its slot, so the box does not grow; the suggest list's emoji rows match the emote picture beside them
- fix(box): an animated emote in the message box holds its first frame when animate emotes is never, as chat rows do
- fix(input): the twitch, kick and youtube chips in the box are one width, and an empty box draws no caret until the first character, a paste or a restored draft
- fix(send): a line sent to twitch and another chat draws its twitch-room emote from the first frame, not as text until the twitch copy folds in
- fix(feed): a picture held for its scan fills in when the scan approves, signed out too; a flag on a held post clears its being-checked state; the new room is joined signed out, so reply counts and heat of posts arrive there
- fix(images): a just-uploaded emote is drawn at once from the original on our own server when the cdn copy is missing, and asked for again at 2s, 5s, 15s, 45s then slower for 15 minutes
- fix(paint): an animated 7tv picture paint plays its own frames on a name, as the extension does. a name repaints only when its frame changed, at most 30 a second, only while on screen, and not at all with animate paints off
- fix(marks): the youtube logo draws on every youtube line: the frame's video goes to its lines, else the tab's live video, else the channel page; only a line with neither keeps [Y]
- fix(chat): a link ending in a #fragment stays one whole link in lines and went-live titles, a title's links are clickable, and a filled row spaces logo, badge and name as a chat line
- fix(tests): no test takes an instant back from boot, so the windows clock cannot fail one: the image clock and the kick renew clock move forward instead
- test(marks): heatsync has no mark text anywhere, the [H] guard: the mark type, a heatsync-only post, the dm label and prompt

## 0.4.88 · 2026-12-30

- feat(marks): twitch, kick and youtube draw as their own logos in place of [T] [K] [Y], a send to several chats wears each chat's logo, and [H] is gone. youtube's icon shows only on a line with a valid video, and a click on it opens the video
- feat(marks): a line wears the logo of each chat the server names, the message box's twitch and kick chips and the tab card wear theirs, and a hover on a logo names the platform
- feat(send): a click on a channel chip sends to that channel alone; ctrl, shift or cmd + click adds or takes one out; resting on a chip says so, in every language
- feat(follows): channels you follow by name only (twitch and kick, no heatsync account) get went-live and switched-to lines with no login, in a list kept on this device that a login never takes off. /follow on a channel heatsync has no account for keeps it there
- feat(follows): paste a /kickfollows line to add those kick channels to the follow list kept here: never sent to a room, never removes a follow. a kick name heatsync has no account for is kept by name for its live lines and counted as watched, not missed
- feat(whispers): with no heatsync login, a saved twitch login hears your whispers straight from twitch and sends them the same way, one call from this machine, nothing through heatsync. a failed send is the red row with its retry. a login made before whispers were asked for says to press ctrl-l once; nothing opens by itself and nobody is signed out
- feat(tabs): resting on a channel tab shows a card: the stream's preview picture, title, category, viewers and uptime for each live channel the tab reads, the rest as one offline line
- feat(card): follow on twitch, follow on kick and subscribe on youtube on a person's card: plain links to their own page, nothing sent anywhere. a followers-only refusal names the page to follow on
- feat(chat): a went-live title draws its emotes at chat size, the streamer's own room and the globals. the open room's own emotes load their pictures at idle, so tab on a channel emote draws the picture, not a square
- feat(settings): the screen runs page by page like the extension: language under system, gift subs and channel point redeems named as everywhere else. the clock row reads timestamps
- fix(emotes): a file that flips every 20ms is repainted every 20ms, not every 33
- fix(rows): one stream start is one row: a go-live or switch another platform tells inside ten minutes adds its mark to the row already drawn, no second row and no second popup. two go-lives found by one poll come in the order the streams started
- fix(rows): a twitch login with no heatsync login reads twitch's live list every 30s, not 90s, and a category set before a channel goes live is a switched-to row, told ahead of the go-live. a stream title keeps twitch's 140 characters
- fix(kick): a followers-only refusal says how long to have followed ("followers-only mode: you need to have followed for 6 minutes"), in the row and the box
- fix(send): a youtube send that did not land is a red row every time with the typed words and the reason, shown at once, and a repeated send says it is already going out
- fix(login): ctrl-l leads with the no-account send row of the open tab, and the log in popup says what a heatsync login really adds. the whisper toast switch is gone, a whisper is always a row; an old settings file that still holds it loads clean
- fix(chat): a chatter with no colour wears heatsync's palette colour in every chat, a run of spaces shows as one, a sub or first message row starts with its time, a whisper name with no colour wears the palette one, a go-live title's #tags are plated magenta, the time lifts to #bcbcbc on a stripe
- fix(feed): a picture whose scan has not answered is held, never drawn, until the scan's clean answer lifts the hold
- fix(card): the card's labels, pronouns, headings, age, followers and seen counts are white like the extension's

## 0.4.87 · 2026-12-29

- feat(tabs): the edit panel matches the ext: show, send to, move, mute and sub-link rows under the fields, the ext's placeholders and words in every language, and a + under each platform adds a channel. the streamer tools leave the panel (they stay as /status /predictions /summary /announce /poll /prediction and alt-o); the bell is the go-live toast row
- fix(net): heatsync's socket sends one frame per 80ms: sign-in first, then your rooms (the tab on screen first), then youtube and the feeds, so a long tab list no longer loses its tail. a room past the 50 cap says so in its tab, and a lost youtube subscribe is asked again
- fix(chat): a bare name in a line keeps its colour and paint: a busy session forgets the names heard longest ago, not an arbitrary quarter
- fix(chat): an @name in a for-you or event row keeps its colour and paint, on a black plate
- feat(input): the [y] chip is struck through when that line cannot go there, an account that cannot send on its platform or a youtube channel that is not live; the not-live line draws in its dim gray
- feat(card): the person card draws the name's paint like the rows do, follow rows in their tones, and a failed lookup in red
- fix(tabs): a tab label draws in lowercase, a youtube channel id too
- fix(rows): a signed-in account hears a followed channel's switch from its live list too, once, by its own channel and game choices
- fix(i18n): the hindi move label says move, it said remove
- fix(help): the tabs help lines describe the tab menu and edit panel as they are, in every language

## 0.4.86 · 2026-12-29

- feat(rows): went-live and switched-to rows for the channels you follow now show with no heatsync login, read from your twitch sign-in. went live is green, switched to is cyan, both on the olive row; a switched-to row carries no stream title
- feat(login): no browser opens by itself. one login now asks for everything once (twitch: follows, mod, whispers, all tools; kick: mod). an older twitch sign-in keeps working, gets one quiet line a run, and ctrl-l offers "allow everything" when you want it
- feat(menu): a line's menu hides what cannot work for you, in the shared order; right-click on an emote always opens its menu
- feat(tabs): resting the pointer on a tab of several chats lists them all
- feat(input): the + button is the same size in every app (23px ink); emotes are 32px in chat and the box; the box is never shorter than a line holding one; the whisper hint's missing space is back, in every language
- feat(complete): the : list leads with emoji by default and tab takes its first row; a picked "emotes first" is kept
- fix(chat): a #hashtag is found by the site's one rule: an accent after it no longer voids it, and there is no cap of 8 a line
- fix(emotes): a very wide emote is fitted inside the 3:1 box, never stretched, so a 96x1 line no longer draws a 512x32 bar
- fix(chat): a line the catch-up or the archive already holds is not drawn twice when the socket hands it over after, and a line of yours from another device in a merged tab no longer holds for good (a busy core on the desktop)
- fix(chat): after a restart the history of a tab's second channel is drawn, not only the first's
- fix(chat): a timeout reads "bob timed out for 10m", highlighted rows say "highlighted message", a 7tv picture paint draws like 7tv
- fix(net): a machine that slept drops its sockets at the next look and catches up the whole gap; a catch-up that failed is asked again, never faster than once a minute
- fix(chat): no yellow edge on a person's first line of the session; twitch's purple first-message row stays
- fix(settings): reset to defaults is the first row
- feat(trace): HS_TRACE_FOLLOW=1 and HSC_TRACE_OWN=1 write a words-free trace file for a bug report; off by default

## 0.4.85 · 2026-12-27

- fix(youtube): a youtube tab whose channel is not live (not yet, ended, chat off, relay full) is asked again every 90s, then every 5 min, so it connects when the next stream starts, not only after a restart
- fix(tabs): a chat taken out of a tab stays out on every device: it is read, kept and written with the tab list, a streamer's linked chats never fill it in, and naming it again clears it
- fix(send): signed out with only a kick or twitch sign-in, an untouched tab sends to the feed that can send, not the first one, and youtube (account-only) never takes the default
- fix(chat): [h] only for a send folded from two or more chats, one chat's line wears its own letter
- fix(app): a feed the tab hides draws no copy, so your line from another device no longer folds into one nobody can see
- fix(app): a line of yours another device sent to two feeds is drawn in each tab, the send fold only folds a copy drawn in the same tab
- fix(chat): a reply no longer draws its leading @parent twice, the reply line already names them
- fix(badges): drawn from the file made for the drawn size at any zoom, not stretched and soft: twitch, ffz, 7tv, chatterino, sub badge, youtube member art
- fix(net): a dead twitch socket is noticed after ~50s, not ~4 min
- fix(net): kick emotes are asked once per channel, and one failed try that the retry fixes says nothing
- perf(input): one text layout per key for the input bar, reused by height and draw

## 0.4.84 · 2026-12-26

- feat(tab): tab is instant: the globals, your own emotes and the ones you send most load their pictures in the background soon after start, so a first tab on kappa draws the picture at once. nothing is searched or loaded while you type, and a picture that failed to load in the background never stops a line from drawing it
- feat(ui): a scrollbar on the chat, settings screens, picker and long menus, so a long list can be dragged and paged, not only wheeled
- fix(privacy): whispers and dms you type are no longer written to the sent file, and the old sent file is emptied once, so your up-arrow history starts empty once after this update
- fix(privacy): channel names stay out of the log
- fix(whispers): a reply typed in the whispers tab is never recalled into another tab
- fix(emotes): a season copy picked with tab is only that line's pick; the plain emote beside it is what gets saved, and a /w /dm /r line reads no room
- refactor(settings): fewer rows, same saved settings

## 0.4.83 · 2026-12-25

- feat(marks): heatsync plus members wear heatsync's sub badge before their name, its own art for each step from the first month to 10 years, moving from 5 years. the flame, the + mark and the flame switch are gone
- feat(settings): the chat filter box is hidden until you ask for it: ctrl+f or / brings it up, and a filter you keep keeps it showing. "show the chat filter box" keeps it there as before, and the switch follows your account
- feat(feed): signed out, an empty follows feed brings your twitch follows onto this device's list
- feat(feed): anonymous posts wear their per-thread id
- feat: /vod replays a twitch vod's chat over the channel's tab, in time
- feat(pred): × on the prediction banner closes it, space x too
- fix(emotes): the hover card names what the picture really is: heatsync only when heatsync hosts it, and an emote nothing names has no chip
- fix(vi): one esc leaves typing after a tab completion or with a suggestion list open
- fix(auth): signing out of kick ends the sign-in again

## 0.4.82 · 2026-12-24

- feat(mod): the mod panel works with no heatsync account. this device's twitch login runs chat modes, shield, announce, polls, predictions, vip, mod, blocked terms, shoutout and raid, and asks for each permission the first time it is used
- feat(emotes): undo, redo, removed pictures and named sets work with no account: /emotes undo, redo, removed, restore <word>, sets and set save|use|rm <name>. a restore never replaces a picture, and the trail moves to the account at sign in
- fix(whispers): the arrow on a whisper or dm you sent is white in a chat tab, as in the whispers tab. one you got keeps the cyan arrow

## 0.4.81 · 2026-12-24

- feat(follow): a new heatsync follow also gives the same streamer's kick or twitch page, when they linked one, as a line you can open
- fix(whispers): a whisper or dm never draws a channel's emotes, in the whispers tab or copied into a channel tab, so a plain "hey" stays text
- fix(whispers): a whisper or dm's words are cyan in the whispers tab too, yours and theirs
- fix(emotes): the hover popup plays an animation's whole loop, in step with the same emote in chat

## 0.4.80 · 2026-12-23

- fix(feed): following shows only people you follow, never hot posts filling it in. an empty one says nobody you follow has posted yet and offers hot, and a live post from someone you follow joins the list
- feat(emotes): signed out, your emotes are kept on this device: save, rename, remove, and move them with a code. the signed-in emotes screen is the same plain list, with no slot numbers
- feat(search): ctrl+k (cmd+k on a mac) opens heatsync search for people, channels, posts, emotes and chat logs, on heatsync.org. works signed out. esc clears the words first, then closes
- feat(window): a tab pops out into its own window (alt+o, or popout in the edit panel), and a screen reader hears new lines
- feat(tags): /tag, /untag and /tags work with no account. the list is kept on this device and moves to the account when you sign in
- feat(tab): the emote list is asked once you pause typing, and the next five pictures load before you press tab
- fix(emotes): an emote someone picked for their line is on it the first time it draws
- fix(whispers): a whisper or dm row reads name ► you: words, and you ► name: words when you send, with the big solid arrow, in the whispers tab too
- fix(adult): a signed-in account that is under 18, or that the site cannot verify, keeps the adult switches off and says why. if the account's answer can't be read, its last known answer stands

## 0.4.79 · 2026-12-22

- feat(feed): a post made signed out can be edited and deleted from the device that made it. its key is kept in a file on this machine, and a wrong key says so in plain words
- feat(stream): a hype train's level and percent re-word its one line in place, and a twitch shoutout is an olive line. a hype train switch and a raids switch turn them off
- feat(adult): the adult switch asks are you 18 or older first. a yes is kept on the device (signed in, the account records it too), a no keeps it off, and nothing adult shows before a yes
- feat(mod): mod tools work with only the device twitch or kick login. the first mod action asks for the mod permission once, then bans, timeouts, unbans, deletes and /nuke go straight to the platform
- feat(import): a twitch sign-in made only to send can import its follows. it asks only when you press it, for one extra permission, and nothing is kept on heatsync
- feat(whispers): a whisper or dm that comes in is a real chat row in the chat on screen, never a popup. reply in private and copy are in the row menu, and the whisper toast is gone
- feat(saved): saved posts work signed out, kept on the device and moved to the account at login
- feat(report): report a feed post signed out too, every reason, queue only
- feat(browse): /top, /cats, /trending, /search and /searchposts list the hottest streams, what is live by category, the people with the most heat, and the chat archive and feed posts, no login for the lists
- feat(tags): /tag, /untag and /tags follow, unfollow and list feed tags on your account
- feat(dms): the other side sees you typing a dm, and /readall marks every dm and whisper read
- feat(kick): a kick unban, a room mode change and a raid in are drawn as lines
- feat(alerts): t on an alert tries a typed line on it and says whether it would alert
- feat(tip): an emote's source chip says where the emote really comes from (twitch global, 7tv channel), heatsync only for real uploads
- feat(inventory): s on a saved set stars it or takes the star off
- feat(feedback): /feedback opens the site's feedback board in the browser
- feat(feed): opening a post's thread counts one heat click for it, signed in only and never your own post

## 0.4.78 · 2026-12-21

- feat(feed): posts from people you follow, and your own, show as [OP] / [RE] rows in every chat tab, with three new switches (feed_op, feed_mop, feed_re) that sync with your account. a reply on one of those rows starts /re on that post's thread
- feat(feed): /feedoldest puts the latest post at the bottom of the list, and /hideanon takes anonymous posts off it. both stay on this computer
- feat(settings): animate paints is its own switch again, /animatepaints, always or never. never holds every name paint on its first frame
- feat(tabs): a channel tab's read time follows your account — open a tab on one app and its dot clears on your other apps
- feat(inbox): a your name list, in settings under your name — the lines heatsync read in chat that said your name while you were away (twitch, kick, youtube). enter opens a line on the site, and looking at it resets the count on every app. a login that finds lines waiting says how many, once
- fix(deps): image-webp 0.2.5 — an animated emote could draw wrong frames

## 0.4.77 · 2026-12-20

- feat(events): a twitch room's hype train is a line when it starts and one when it ends, in its own tab, on by default, with a plain hype trains switch beside the other stream event switches
- feat(modlog): a twitch ban, timeout or delete names the moderator who did it, and an unban or a lifted timeout is a row of its own. once the modlog permission is granted the app keeps the mod log watch alive for each room you moderate, so a moderator is named without the site or the extension open
- feat(chat): community mutes, off by default — each twitch and kick channel a tab holds is asked of heatsync for the names enough people muted there (every ten minutes, only the channel's name leaves the machine), and their lines stay out of that tab; your own never do
- feat(twitch): a connected streamer's poll and prediction draw as lines in their room's tab, on the prediction switch
- feat(kick): the day's subs, gifts and kicks draw when a kick room opens
- fix(kick): a redeem's typed words follow its cost, like the site's redeem line
- fix(youtube): a giving donation by nobody, a poll and a room mode change draw as rows instead of being dropped
- feat(rules): a regex rule runs by the site's engine — what it refuses matches nothing and never its own text
- feat(emotes): hidden emotes draw as a category stub, and your own picks re-hide when you flip the switch
- fix(emotes): global 7tv, bttv and ffz emotes wait for heatsync's catalog flags before they draw — they came bare from the providers, so a scanner-flagged global drew for viewers who had that category off
- feat(account): two settings rows open the site's erase page (remove your messages from the public archive) and its settings page (export your data, delete the account)

## 0.4.76 · 2026-12-18

- fix(emotes): a twitch login with no heatsync account has its sub emotes — your sub emotes came only from the heatsync account, so a login made with twitch alone (the device sign-in) had none: "krippbird" + tab offered only the room's 7tv krippBirdge, never your krippBird. the emote sets twitch names at login (GLOBALUSERSTATE emote-sets) are now read with helix's get emote sets, which needs no permission past chat, and join the account's list (its copy of a name wins). a read-only connect clears them
- fix(menu): a line's open-link and copy-link rows wear the open and copy colours — the link rows had no colour id, so they drew plain while the other apps colour them; and the net file's ceiling takes the three feed pushes picked today
- fix(feed): a post an admin restores comes back in the feed without a restart — the list is read again
- fix(feed): the pinned tab follows pins as they happen — an unpinned post leaves it at once and a new pin reads the list again, instead of waiting out the minute
- fix(feed): a vote you make on the site or another app turns the arrow here at once, and taking it back turns it off
- fix(chat): a drop no longer loses what happened in a twitch or youtube room — every room's last heard number goes back to the server on reconnect (kick only before), and a frame that comes back twice is drawn once
- feat(links): a line's menu opens or copies each address in it — an open row and a copy row for each of the first five different links, named by the site they reach (no scheme, no user@, no www), before the copy → input row; o still opens the first. a link in a line was open-by-click or first-by-key only, and a line with two had no way to copy the second
- fix(settings): the account's animate emotes: hover is kept and shown as hover, never written over
- feat(input): the words the other apps have: /mentions /feed /whispers /modlog, /j /leave /close, /nopings /pings, and /set takes the extension's key names
- feat(feed): the feed has its views — following, hot and new, like the website's feed row. the top line of the list names them with the one shown in brackets, enter on it goes to the next and reads that list again (hot is the month's posts by heat, new is every post newest first, both without a login). new posts join the new view live, none join hot. the more line at the bottom could not be picked by key or click, so a feed past its first page could not be read on: it can now
- feat(emotes): a blocked emote can be unblocked after it stops showing — settings has a blocked emotes row that lists every block by name, x lets one draw again (the account is told, a refusal puts it back). a block made on another device has no name on the account's list, so it shows by the start of its key. before, the only way to unblock was the menu on the emote itself, which is gone once the emote stops drawing
- feat(emotes): the : list finds emotes nobody in the room has — type a word of 3+ letters and, after a short rest, the catalog's matches (7tv, bttv, ffz, heatsync) join the end of the list when it has room, the way the site's does; a catalog row is only a candidate until you pick it
- feat(picker): a picker tile has the emote menu, and the menu has keys — right-click on a tile (or alt-m on the picked one) opens the same menu an emote in a line has: the pin first, then block, add to my emotes, copy name, its page on 7tv / bttv / ffz, view image, copy link. in hint mode, a label letter typed with shift opens that place's menu instead of pressing it
- fix(menu): the dm and open rows have a colour id — the line menu's dm row and a card's open row had no id in the shared colour table, so the colour test failed on them. net/mod.rs ceiling to 1454 for the away event
- feat(dm): a dm or a whisper from a row or a card, for a kick or youtube chatter too — the row menu and the card offer whisper and dm to anyone when you are signed in (a card key: d). a person heatsync has not looked up yet is asked once (the card's own ask) and the line is begun when it answers: dm uses their heatsync name, a kick or youtube chatter's whisper goes to the twitch account linked to them; with none, it says so plainly (not on heatsync / no twitch linked: try a dm)
- feat(mentions): what you missed while the app was closed shows in the mentions tab — unread replies and mentions as one line, a plus notice that went out, and what your alerts caught, each once, lit only if newer than your last look
- fix(emotes): the catalog is asked for one page and no second — the search route has one page and the app's own answer for any other page was 'nothing', but the picker and tab still asked page 2 whenever a provider said it had more, which ended that provider as failed with no message. every side now agrees on one page (one number, catalog::PAGES) and a provider's 'more' no longer makes a second ask
- feat(emotes): bttv emotes are found by name — tab's whole-catalog search and the picker's search asked 7tv and ffz only, so a bttv-only emote could not be found by typing part of its name, though the site, the extension and the terminal all find them. tab asks bttv beside the others, and the picker has a bttv chip (alt-2, between 7tv and ffz, as in the extension; exact is alt-5, here stays alt-h). a bttv hit comes after the same name from ffz or 7tv, as the emote law orders them. a chip file from before keeps bttv on, as it was never hidden
- fix(emotes): a picture that failed to load comes back in seconds, not minutes — one bad answer from 7tv, bttv or ffz left the emote as its name for two minutes or more. now a failure that may pass is tried again after 1s, 2s and 4s, then once more through heatsync's own copy (the site's fallback), and a picture the provider says is gone goes straight to the copy. five requests a picture at most, one at a time per picture, still through the six-wide gate; the long wait follows if all five fail
- feat(privacy): the account screen holds your five privacy switches — public cross-platform identity, hide chat wrapped stats, hide my messages from public chat logs, delist my channel's chat logs, and keep lines that say my name, the same account switches the website has. signed out the screen says they need an account and sends nothing; a switch shows no on or off until the account has been read, a flip shows at once and is written one at a time, and a refused write puts the switch back and says so
- fix(follow): /follow and /dm take the names of the tab's platform, kick names with - and youtube names included
- fix(input): a lone /me says how to use it instead of sending the text "/me"
- fix(dms): a dm read on another device clears the dot here, and opening the whispers tab no longer marks every conversation read on your account — inbox:read and dm:read were unheard, and the history read went through GET /api/dm/:id, which marks the whole conversation read for every device. conversations are read through their thread (which marks nothing), and only the one you are looking at is marked: a line of theirs landing while the whispers tab is up, or a dm you send from it
- fix(youtube): closing a youtube tab lets go of its video on the server — the app sent channel:leave for a youtube room, which the server's leave ignores (twitch and kick only), and never youtube:unsubscribe, so a closed tab's video kept feeding the socket. the video id comes from the feed's own status answer and is sent once the last feed on that video is closed; a handle typed in capitals is found again by the lowercase name the answers use. the room itself is still joined until the server's leave takes youtube
- fix(blocks): a block made in the app reaches your heatsync account — /block and /unblock now do what the site and the extension do (their heatsync account, looked up from the card; a kick person by name), so your other devices stop showing them and their dms stop arriving; the blocks this device made before you signed in go up once per login. a person with no heatsync account stays blocked on this device only, signed out nothing leaves
- feat(card): the user card opens their pages — heatsync profile, chatter page, and their twitch, kick and youtube pages (the rows the site and extension cards end with). each row has a key (h p t i y) and the address is built from names that passed their platform's rule, never from a server string; the chatter page and their own platform's page show at once, signed out too, the profile and the other platforms once heatsync has said who they are
- fix(input): a command with a stray word is no longer lost: switches take on/off, /status /part /help take their word
- fix(dms): 'typing…' shows only in the conversation it belongs to — someone typing in a group you share with them lit the one-to-one with them, because the frame's thread was never read; it counts now only in the one-to-one thread with that person, and a thread not listed yet asks for the thread list and shows nothing
- fix(dms): a dm written to you from the site's dm page, or any thread you are in, shows live — the site's page sends through the thread routes, whose only frame is dm:message, and the app heard only the older dm:new and dm:sent, so those lines waited for the next history read. a one-to-one line is drawn once (one stored id), your own line from another device is yours, and a group's line is dropped rather than filed under the person who wrote it
- feat(youtube): a super sticker shows its picture — the frame carries the sticker's address and the app only read the amount, so a sticker was words. it is drawn now as a one-word line under the event's words, from google's image hosts the app already allows (the site's check, minus two hosts the app does not load); any other address leaves today's words
- fix(kick): a timeout with no length reads as a timeout, not a ban, and a removal names its moderator — the frame's action decides the words (a timeout the server sent without a length said 'permanently banned' in red and the folded run counted a ban); when the frame names a moderator the row ends '(by name)', cleaned and cut to 40 bytes
- fix(input): a /word nothing takes is no longer sent as a line, and //x says /x
- feat(menu): copy is green — a bold gray word read as a row that cannot be used. the map every heatsync app holds says copy green now (re-synced), and the line menu and the user card draw their copy rows in the theme's green; the drawn-frame test looks for it
- feat(card): the user card's actions wear the line menu's colours — logs cyan, mention magenta, block red, a moderator's rows yellow, the rest white, the name inside a row dim; the map gains clip
- feat(menu): each action word of the line menu is bold in its own colour — reply blue, mention purple, copy gray, open cyan, mod yellow, delete and ban red, the rest white; a name inside a row stays dim, the picked row is the usual plate. the map is the one every heatsync app holds (src/ui/menu-actions.vectors.json, the site's copy); a test fails on a menu row with no action id, and a drawn frame is read pixel by pixel

## 0.4.75 · 2026-12-17

- fix(ui): one cursor, and never on a letter — the first screen of a new install drew the form's caret on the c of "channel name" and a second caret in the message box under it. the layout of an empty string is one cell wide, so a caret at the start of any small text box stood one letter in, ctrl-a's block started one letter in (its first letter black on black) and the settings search caret sat a cell to the right: Text::width is the one way to measure, and nothing is 0 wide. the emote picker's caret stands clear of its hint like the rest. while the tour card, a form or a screen has the keys the message box draws no caret
- ci(audit): the lock is checked against the advisory database on every push, once a week and before a release is cut — scripts/audit.sh asks osv.dev about each crate, fails on a vulnerability, prints unmaintained notices, and proves itself each run with one crate known to be vulnerable
- fix(input): over a hint the caret stands clear of the first letter — at the text's own origin it filled that letter's left edge, so a new profile's "no channels" read "ho channels" and a form's "channel name" lost half its c; the composer, the find bar and the form move it into the padding while the box is empty

## 0.4.74 · 2026-12-16

- feat(settings): a switch for telling heatsync the emotes you send (/shareemotes) — off, a line sent with only a twitch or kick sign-in files nothing with heatsync and leaves exactly as typed; on, the default, is what the app always did. the sign-in tip no longer says heatsync keeps nothing, in all 34 languages
- chore(vectors): the synced-settings contract as the site holds it now — the extension's device-local list gains hs_share_emotes (its own switch for telling heatsync the emotes you send); nothing the app reads changed

## 0.4.73 · 2026-12-16

- fix(emotes): your own twitch line keeps its sub emotes after a logout — they are placed on the row when it is made, not looked up each redraw; a row made before your list landed takes them when it does

## 0.4.72 · 2026-12-16

- fix(i18n): a lit switch reads on in 17 languages, not the "on" of "on twitch.tv" (sur, en, على); the pin label and the allow / deny buttons keep their gaps in 17; the stream events section no longer names twitch alone in 22
- fix(i18n): the subscribe help, "nothing here to press" and the picker help read in your language in 33 — they were english everywhere; the first-message glow says yellow in 17 languages that said orange, "import follows" no longer names twitch alone in 26, greek stream events lose the capital-T twitch; a test keeps both from coming back
- fix(aur): the arch package depends on a font (ttf-font) — a bare arch box with none drew no text
- fix(i18n): auto follows the computer's language only into a reviewed one (english alone today), a picked language always wins — the app showed unread translations to anyone whose computer spoke one
- feat(licenses): the open-source licenses the app is built from ship with it — THIRD-PARTY-NOTICES.txt (every locked package, its texts and copyright lines), printed by --licenses, in the tarball and the deb, rpm and arch packages; a test fails when Cargo.lock moves and the file did not
- fix(licenses): --licenses ends quietly when the reader stops early (| head, a pager quit) — it panicked 'failed printing to stdout'; any other write error is one plain line and a failure
- fix(licenses): the gemoji copyright line reads as its licence writes it (Copyright (c) 2019 GitHub, Inc.)
- chore(deps): the lockfile leaves five yanked versions (serde, serde_core, serde_derive, pin-project-lite, owned_ttf_parser)

## 0.4.71 · 2026-12-16

- feat(paint): a jumpy fill steps in the desktop as it does on the site: same jumps, the 3 a second cap, a bounce as two halves
- fix(chat): a name or words left open on a direction override end with themselves, not the row: the words no longer run backwards or land left of the name
- fix(chat): a word with a direction override in it is text, not a link: it read as another address than the one it opened
- fix(chat): a break in a kick or youtube line is a space, not a second row with no name
- fix(card): an account or follow 725 days old read `1y 12mo` and now reads `1y 11mo`
- fix(start): started with no display (a bare terminal, ssh) it ends with one plain line saying so, not the window library's error and a path on the build machine
- fix(packaging): the x11 libraries and ca-certificates are dependencies of the deb, rpm and arch packages, not recommends: on opensuse an x11 session ended at start without them; the tarball installer names a library the system lacks

## 0.4.70 · 2026-12-15

- fix(input): `🔥 🌐0` draws stacked in the box the moment the 0 is typed, no space needed; tab on a typed emote overlay (`LULE0`) finishes it like a space does
- fix(input): a lone `🌐0` shows in the box as the emoji without its 0, and `pic w! 🌐0` joins the stack, as the chat line draws them

## 0.4.69 · 2026-12-14

- feat(settings): the `:` list can show emoji only, the third choice beside emotes first and emoji first; synced with your account, so the site and the extension follow it (`/colonlist emoji_only`)

## 0.4.68 · 2026-12-14

- feat(emotes): the emote menu has an emote page row, as the site's does: who uses the emote
- fix(live): what you change elsewhere shows up with no restart: blocked emotes cleared on the site, your own emote adds, removals, renames and swaps, a whisper or dm you sent from the site or another device (drawn once, never under a made-up name), a mod's warning with its reason, and when the connection comes back your follows, blocks, mutes, mention rules, read marks, emotes and whispers are read again
- fix(live): an open mod screen (automod, unban requests, blocked terms) and an open user card (your note on its person) read again when another copy of your account changes them
- fix(tests): each test holds its own ui language, so a random input run no longer turns other tests into arabic or czech

## 0.4.67 · 2026-12-13

- fix(keys): shift, ctrl, alt or super down on its own is not a key, so shift-tab steps back through the tab cycle instead of ending it
- fix(feed): a failed post puts its words back only in the tab it left from, never into another tab's box
- fix(box): a delete on a recalled line ends the recall, so down no longer brings back a draft you cleared

## 0.4.66 · 2026-12-13

- feat(send): sign in with twitch or kick just to send, no heatsync account: the token stays on this computer, a heatsync login wins when you have both, and youtube sending needs the account
- feat(send): a line sent with no heatsync account carries an emote ticket, so other heatsync apps draw your picks and the [h] mark; a slow answer sends the line plain
- feat(following): signed out, who of the follows kept on this device is live
- feat(follow-events): signed out, hide a channel's event lines on this device and undo it in the same settings screen; it moves to your account at login
- feat(emotes): favorites work signed out, kept on this device and added to your account's list at login as far as it has room; what does not fit says so and stays
- feat(import): a send-only twitch sign-in is told it cannot read follows, and where to log in
- feat: hover popup previews the emote under its modifiers (flip, wide, turn, tint) and names them like the ext
- fix(send): a platform that gives no refresh token still signs in, until it ends
- fix(send): with only a sign-in made to send, the name you send as is you: your line's echo confirms the send (it was told "never confirmed" with the line in chat), draws as yours and never pings you
- fix(update): a flatpak counts as package-managed, the package manager updates it
- feat(wayland): inside a flatpak the window's app id is the flatpak id
- feat(packaging): 128, 256 and 512 px icons
- fix(send): signing out of kick ends the login at kick too, both tokens; if kick would not take it, it says plainly that it was only removed here
- fix(send): signing out of twitch asks twitch for its own app id and ends both tokens; if twitch would not take it, it says so
- fix(send): the refresh token, sign-in code and verifier are never re-sent after a redirect: a redirect is an error
- fix(send): a working sign-in is only dropped when the platform refuses the renewal; a kick 401, a 429, a 5xx or a timeout keeps it and says nothing was sent
- fix(send): a renewed sign-in that will not save is tried again once, then you are told
- fix(send): a token's end is counted from when the answer arrived, and a sign-in is renewed once a minute at most, so a wrong clock can't spend a refresh token a minute
- fix(send): a tab with more than one channel always shows a chip for each, on the left of the box (`[T] [K] [Y]`, `[T1] [T2]`): white behind black where the line goes, dim where not; click one to switch it, as alt-shift-1..6 does. replaces the one-letter tag and the yellow count, so the text never moves
- fix(emotes): an emoji with a 0 after it (`🌐0`) sits on top of the emote or emoji before it, in chat and in the box; alone it is just the emoji
- fix(emotes): an emote only its owner can send (a twitch collectible, a kick or youtube emote you cannot use) clicked on someone's line goes out as its word: it is no longer told to the room, saved to your emotes, or drawn on your own row
- feat(dm): a heatsync dm ships the emotes its words are (your own, a pick from search, the globals), so the other side sees them, and draws the ones that come with a dm, both ways; a pick you send in a dm or whisper joins your emotes once it went through, as in chat; twitch whispers stay text on the wire
- fix(whispers): your own emotes draw on your own whisper lines, also after a restart

## 0.4.65 · 2026-12-11

- fix(emotes): a twitch emote you don't own stays text on your own line instead of drawing as a pick
- docs(readme): a shorter readme with the one install shape and no facts that go stale

## 0.4.64 · 2026-12-11

- feat(tabs): a tab can read several channels of one platform: numbered rows, a chip per channel, a reply stays in its channel, and the extras are saved and synced with your account
- feat(tabs): a kick channel guessed from a twitch name is kept only when it is a real streamer
- feat(follow): follow, post and reply work signed out; your follows stay on this device, show in the feed, and move to your account when you log in
- feat(follow-events): hide follow events from one channel in the row menu, and a settings screen to manage every followed channel and the games, as the site does
- feat(chat): twitch cheer words on a bits line draw as their art with the amount after
- feat(inbox): a plus notice (payment failed, ending, ended) is an inbox row that opens heatsync.org/plus
- feat(settings): the mention sound, its file name and message density (compact or cozy) come over from your account and are honoured
- feat(settings): the paint settings link out to heatsync.org/settings/plus
- fix(deps): security updates to serde_json, url and form_urlencoded

## 0.4.63 · 2026-12-10

- fix(settings): the mouse wheel scrolls the list and moving the pointer never scrolls it back; only keys move the view to the selection (settings, keys, blocked, following, fonts and every other list)
- fix(tabs): a tab reads as its bare name (`drdisrespect`, not `yt:@drdisrespect`); saved tabs and `/join yt:@x` keep working

## 0.4.62 · 2026-12-10

- feat(theme): themes. eight presets (heatsync, soft, gruvbox, nord, dracula, solarized, tokyonight, catppuccin) or your own eight colours, in settings › theme, `/theme` and `/themecode`. the window recolours live, a light pick is darkened so text stays readable and says so, and enter on the code row copies a code you can share. it follows your account
- fix(theme): text on the alternate-row stripe stays readable in every theme (solarized's stripe was too light for its text)
- fix(theme): feed, inbox, whisper and prediction rows made before a theme change recolour with it
- fix(youtube): a scheduled stream is connected but not live: no live dot until it starts, and `/watch` plays a live channel
- fix(settings): the picker's here chip (alt-h) is the one control for only-this-room emotes; the duplicate settings row is gone
- feat(picker): the here chip says what it does, on the ? keys screen and in the picker's footer when the pointer rests on it

## 0.4.61 · 2026-12-09

- feat(pings): no pings from a person: their lines show, but never ping you, synced with your account
- feat(whispers): the arrow on a whisper row is drawn 1.5x — at the text size it was a hairline; the row keeps its height

## 0.4.60 · 2026-12-09

- fix(input): an overlay two spaces after its emote stacks in the box too, as the sent line and the extension draw it

## 0.4.59 · 2026-12-09

- feat(marks): kick and youtube lines wear the flame for a heatsync user, asked by their own account id
- fix(send): a reply to a feed you can't send on goes out where you can, as a plain line with the @name, and says so

## 0.4.58 · 2026-12-09

- feat(irc): a twitch gif line's gifs tag draws the gif, no waiting on heatsync
- feat(emotes): twitch follower emotes are yours in their own room: tab, picker, box and your lines there, plain text everywhere else
- fix(emotes): a chatter's personal 7tv set is checked against heatsync's flags before it draws; unreadable flags keep it as words
- fix(emotes): a room's third-party emotes wait for heatsync's flags, an unread category hides, the flag fetch retries until the tab closes
- fix(kick): composer counts kick lines in graphemes and 2048 bytes, like kick does
- fix(kick): a refused send says kick's own words in the row, links off in plain words, and a rule of the room is never tried again
- fix(youtube): permission failures point at the account menu, google consent never opens by itself
- fix(copy): copy thread and quote to box come out clean like copy message: joiners kept, hidden marks dropped
- fix(window): the first window is never taller than the screen it opens on, so the box you type in stays above the taskbar at 125% and 150% scale
- fix(keys): ctrl shortcuts work on a cyrillic, greek or hebrew layout: ctrl-v pastes, ctrl-f finds
- fix(keys): vi normal-mode letters work on a cyrillic, greek or hebrew layout, read from the physical key
- fix(settings): the weapons switch and /weapons are gone, heatsync never flags weapons so they did nothing; a saved value stays
- fix(logs): a channel named for a windows device (con, nul, com1) gets a folder there, so one such room no longer stops every chat log

## 0.4.57 · 2026-12-08

- fix(auth): signing into a second platform links it to your account instead of replacing the first login, so twitch and youtube stay signed in together

## 0.4.56 · 2026-12-08

- feat(first run): the first card is your look: stripes and text size switch the real settings with the chat showing behind the card, in every language
- fix(chat): stripes show again when switched on; 0.4.55 broke turning them on
- fix(copy): copy message copies the words alone, no name
- fix(emotes): nsfw and content-warning emotes stay hidden everywhere: twitch rooms, search and the tab; search goes through heatsync's search and drops what you hide; a category is on only when both its halves are
- feat(marks): a sender heatsync says is present, or whose emote ticket answers with no refs, wears the flame for the session, signed out too
- feat(picker): reopening the picker lands where you left it (tab, text, pick, scroll)
- fix(window): the compositor's socket is read while the ui thread stalls, and a dropped window restarts itself (three a minute at most) with a crash.log line; no more crashes with fast gaming mice
- perf(ui): a layout with a locale set no longer asks fontconfig every time, hover and button strip stop laying out per turn; an 8000hz pointer over 6 live tabs went from 75-100% of a core to 8%
- fix(net): requests share one http/2 connection per host (12 tabs held 240 sockets), a 429's retry-after is waited out, and the rationed youtube resolve is asked in a line
- feat(settings): the mention sound is silent by default, like twitch, 7tv and ffz; a file from before holds a seeded 30, cleared once (mention_off marker)

## 0.4.55 · 2026-12-08

- feat(settings): the stripe is off by default, like twitch, 7tv and ffz; a file from before holds a seeded true, cleared once (zebra_off marker)
- fix(emote): a click on a drawn stack puts the whole stack in the box (base, then each overlay word, in order); copy takes the same words
- test(emotes): a base word with a pick draws beside an overlay that has none
- feat(picker): a here chip shows only emotes that work in this room, no catalog search (pickerRoomOnly, alt+h), synced with the site and extension
- fix(tip): the emote popup opens the frame the pointer lands, on the chat copy, and sharpens when the big rung arrives

## 0.4.54 · 2026-12-08

- fix(input): a drag ends when the window loses focus (its release may never come), and hint letters leave with the tab they were made on
- fix(box): a click off a stale paint lands between letters; a tab cycle ends when another line is put in the box
- fix(first run): the tour card and the add form wrap long lines instead of cutting them at the edge (most languages ran past it); the tour says a tab is edited or removed with a right-click; a pasted youtube video link is told it is one
- test(input): the input storm also runs the saved, font, vi, settings, emotes and status commands
- fix(gql): a probe dropped mid-flight frees the door; timeouts shut it only after 6 in a row (a slow line is not twitch saying no, so twice the 3 bad answers; any answer breaks the run)
- feat(whispers): someone typing a dm to you shows as a dim "name …" row at the foot of the whispers tab for 6s, like the ext
- feat(font): the picker lists only families that draw letters (a-z in their character map): no emoji, music or symbol fonts, 589 families on this box become 113
- feat(first run): the login chooser says what logging in gives; 'twitch connected (read-only)' becomes 'twitch: reading only · log in to send', in every language
- fix(slash): a command's words that don't fit beside it go on the line under its name instead of ending in …, at any width
- feat(fields): ctrl-a picks all of any small text field (add form, filter bar, screen search and add boxes) like the message box, drawn reversed; typing or backspace replaces it
- fix(form): a key, paste or ime commit with a button focused in the tab form no longer indexes past the three fields
- test(fake): the flood scene's picture is capped at 1024px so a zoomed viewer can't ask for gigabytes
- test(app): random keys, clicks, scrolls and resizes at random sizes, and hostile irc lines, never panic
- fix(fonts): a font filter that matches nothing says 'no fonts match' instead of a blank list, in every language

## 0.4.53 · 2026-12-08

- fix(test): the brand-token parity check fails when the site checkout is missing, unless HSC_PARITY_SKIP_OK=1
- fix(ui): rover, pace and tip handle a missing state instead of panicking the ui thread
- feat(bench): --bench exits 1 over a pinned idle rss, rss, append, worst frame and redraw budget
- docs: a changelog per tag back to 0.4.45, and release.sh refuses a version with no entry
- fix(chat): /vi typed whole leads the list, so enter runs it instead of filling in /vip
- feat(keys): visual mode on a picked line: v then j k g G (counts) stretch it, o swaps ends, y copies, a permalinks, m mutes authors, b bookmarks posts, like the ext's row-vim
- fix(chat): reading the oldest lines while the ring trims them keeps the view on the oldest held line, not blank space; the new count never passes the lines held
- feat(saved): /saved and space b list the posts you saved, newest first: enter opens the thread, x unsaves (u undoes), the last row pages in
- feat(emotes): the emote menu opens the emote on 7tv / bttv / ffz, views the biggest picture and copies its address, like the ext's
- fix(gql): one door for twitch's public web gql: bad answers (401/403, errors on a 200, integrity, moved fields, timeouts) shut it after 3 with a 5-60 min bounded pause and one plain notice; channel badges and /status fall back to heatsync's server, the rest pause; chat is untouched
- docs(privacy): what the twitch web api is for and what happens when it breaks
- fix(chat): the trimmed-place clamp moves to the frame's paint, so a moved place repaints whole (animated emotes no longer paint over the wrong rows)
- feat(keys): hint mode: f on a picked line puts a letter over every name, link and emote on screen; type one to press it, any other key leaves, like the ext's row-vim
- feat(feed): s on a picked post and copy link in its menu copy the post's own page, like the ext's feed-share
- feat(keys): space $ opens the channel's subscribe page, ctrl+/ opens the key screen, like the ext's
- feat(card): the card's own letters run its rows, underlined in the words: f follow, w whisper, m mute, b block, c clip, like the ext's
- fix(chat): jumping to a last-read line near the top of the scrollback stops at the oldest line, not blank space above it
- docs: parity gaps: the doable list is empty; the dm typing row moves to the skipped list with its reason
- fix(keys): a hint letter goes with its place in the line, so chat sliding under the letters never presses what moved in
- fix(text): eliding a label whose last char alone does not fit no longer indexes past the string (a window resized to that width crashed)
- test(line): 16000 random edits over emoji, joined, combining, rtl and wide text keep the caret and the pick on char boundaries
- test(text): elide at every width over latin, wide, rtl and mixed labels never panics and always fits

## 0.4.52 · 2026-12-07

- feat(whispers): a whisper sent from another tab comes back there as a cyan row with its words, not just 'sent to name'
- feat(font): the settings font row opens a picker of the installed families (keys, wheel, click, / filter), on linux and windows; /font stays
- feat(select): drag-select text in chat and the box, double and triple click, ctrl+c/x/a, shift+arrows, box right-click menu, primary selection
- fix(select): app.rs back under its ceiling after the merge (pointer_to moves to pointer.rs, the scroll tick checks its own time)
- fix(whispers): one whisper the server holds twice (an eventsub copy and one with no or a numeric id) is one row
- fix(links): 'the red dot is' is a sentence, not a link to red.is: the word dot between plain words links only a curated tld
- fix(tabs): a read tab is white on black, not grey on black
- test(input): the box grows to four lines as you type and shrinks back, the idle box stays one line
- feat(keys): the ? screen lists picking text (ctrl-a, shift-arrows, drag, ctrl-c/x, the box's right-click); ctrl-e is the line end alone
- feat(i18n): the font row tip says enter picks from the installed fonts, in every language
- fix(tabs): a read tab is #808080 on black again (the palette rule); the bar draws no grey fill, tested
- docs: the desktop vs ext parity gaps, ranked
- feat(slash): /u /lc /? mean /user /lclear /help, the ext's shorthands
- feat(sync): the 7tv personal emotes switch follows the account, like the ext's personalEmotes
- feat(settings): a stream event lights the tab only while 'tab highlight on events' is on, synced as streamEventTabHighlight
- fix(chat): home in a chat shows the oldest line at the top of the view, not a blank screen above it

## 0.4.51 · 2026-12-07

- fix(tabs): an open edit form holds its tab by uid, not list place: another tab leaving or moving never sends the save to the wrong tab, and a gone tab closes the form

## 0.4.50 · 2026-12-07

- feat(chat): a sender's pick told by the room (chat:refs) draws live, over the room's same-name emote
- feat(chat): a copy button beside reply on the hover strip, one switch for both (hoverReply); copies what copy message copies

## 0.4.49 · 2026-12-06

- chore(sync): send-targets vectors take live; settings-sync defaults (fontFamily, hoverReply)
- feat(sendto): an untouched tab sends to the first live feed it can send on; a choice ignores live (shared rule 812a180d1)
- feat(settings): the reply button on hover is on by default, as on the site and ext; the tour drops its switch and the first-reply nudge goes
- fix(picker): a search chip that is off hides its provider's tiles you already hold too (yours, the room's), not only the catalog results (hs off hid no H emote)

## 0.4.48 · 2026-12-06

- fix(brand): youtube's [Y] is drawn white, not youtube red, in the box and everywhere the mark is inked (as the site does)
- fix(emotes): the echo of a line you sent wears the pick you made in it from its first frame (off the send, not a round trip through the room); the room hears the pick before either leg goes, and a vouch sent before the socket is signed in is held, not lost
- fix(chat): a line of yours from another device waits up to 450ms for heatsync's word, so it draws once as [h] and not as two rows with one taken away
- feat(net): an emote ticket comes off every line at ingest (twitch, kick, youtube, reply quotes) and rides the row; shared vectors vendored
- feat(sendto): multisends are off until you switch them on: nothing chosen sends to the first feed you can send on, a reply also goes where its line came from (one rule, shared vectors)
- feat(emotes): a line's emote ticket is looked up at heatsync once (no login) and its pictures join the line's picks, drawn once after up to 400ms, a late answer repaints; history and kick/youtube rows too
- feat(about): the version says beta

## 0.4.47 · 2026-12-06

- fix(send): the origin tag leaves before the lines and waits for a signed-in socket; a refused tag is sent again, so the first send after a launch folds into one row

## 0.4.46 · 2026-12-06

- fix(send): your twitch echo is filed under its send id by the app itself, so the extension and every other device fold it with its kick leg instead of drawing a second [T] row

## 0.4.45 · 2026-12-06

- fix(emotes): a held copy of the picture the season fetched is the season's copy, so a santa pick saved to your inventory no longer leaves the plain copy first
