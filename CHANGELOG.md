# changelog

one section per tag, newest first, from the commit subjects. a release needs its entry here before `packaging/release.sh` will cut it.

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
