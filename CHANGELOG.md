# changelog

one section per tag, newest first, from the commit subjects. a release needs its entry here before `packaging/release.sh` will cut it.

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
