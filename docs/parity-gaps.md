# desktop vs ext: the parity gaps

the ext is the spec. this is what the ext does that the desktop does not, ranked by value × effort.
sources: `docs/FEATURES.md` in the site repo (rows where desktop is ✗ / ≠, read 11-28 and re-checked
against this tree 2026-12-07), the ext's slash registry, `shared/settings-sync.vectors.json`
(the 68 synced keys), and the ext changelog 1.7.159 → 1.7.186. a row names the code it was checked in.

settled calls that are NOT gaps (don't reopen): flame default / badge opt-in · tab menu = edit · watch ·
remove · row actions in the row menu, hover reply + copy behind `hoverReply` · multisend off until
chosen · a typed word in a room = the room's emote · no extra row spacing (so no `messageDensity`) ·
no italic (a vt320 has none: `model/markup.rs`).

## doable now (no login, no server change), in build order

nothing left: every gap that needs no login and no server change has landed (below). what remains is named in the next two sections.

## needs a platform login or a server change to test (skipped, named)

- checked 12-07 and already matching: the `dot` prose link rule, the picker's off-chip hides held tiles, all 11 shared vector files byte-identical to the site. the ext has no per-person dm threads either: its whispers tab is one flat timeline, same as the desktop's
- `/vote` `/bet` (twitch channel-points polls / predictions as a viewer), `/highlight` `/hl` (spends bits), `/kickmod` and the kick halves of chat modes / blocked terms / mod suite (kick session), auto-claim channel points (V13), cross-platform follow mirroring + its prompt (P08, N09: needs twitch + kick logins), feedback board post (O10), `anonChat` toggle while signed in (C22), cheermote pictures (R38: needs a bits line + the cheermote art feed), other people's linked accounts joined across platforms (R48: server join), emote rename (needs your own emote), own-line-held-by-automod mark (C28: needs a live automod hold), age-verify prompt on adult categories (P24: server-held consent).

## not applicable on a native window (named so nobody re-audits them)

`z` collapse bars (FEATURES K08: the ext has none either, it is a site key; the desktop has no bars to hide) · card "nothing here yet" (the desktop's `not_registered` / `none_seen` lines are the same states) · `F` open in a new tab.
screen-reader announce (`srAnnounce`: no accessibility tree on a cpu-blitted surface; revisit with AccessKit if mellen wants it) · twitch VOD replay (the ext mirrors twitch's own page) · popout (the app is already a window) · `autoHideEmpty` / `startChatHidden` / `chatPosition` / `activeTab` / `liveChannel` / `ytChatOnNonLive` / `ytShowSuggestions` / `channelVolume*` / `scrollWheelVolume` / `wysiwygEnabled` / `subsystems` (page-embedded layout and player keys) · `mentionSoundName` (the app's `/pingfile` is a path on this device) · `fontSize` / `fontFamily` (the app has zoom + font pick, device-local on purpose) · omnibar (the ext has none either).

## landed (newest first)

- dm typing (`dmtyping.rs`, `dm:typing`): a dim `name …` row at the foot of the whispers tab for 6s, keyed by the user id alone (a person not yet in the list is ignored, as is your own id and any other tab); the next whisper or dm to land takes every such row away, like the ext's
- user card keys (`tests_cardclip.rs`): the card's own letters, underlined in the row's words, run the row: `f` follow, `w` whisper, `m` mute, `b` block, `c` clip (the shared card model's hotkeys); a letter only answers while its row shows it. **left out: `@` mention, `d` dm, `r` report, `e` note edit, the platform cells `t k y h`, `g` gift** (rows the desktop card does not have, or words with no such letter)
- `space $` opens the channel's subscribe page (twitch sub page, kick channel, youtube prompt; the channel you send to on a merged tab) · `ctrl+/` opens the key screen like f1. **left out: the tab-bar `$` button** (tab bar stays as it is; the key + `?` screen teach it)
- share a post's link (`tests_share.rs`): `s` on a picked feed post and `copy link` in its row menu copy `heatsync.org/thread/<id>` (storage zeros off), the same link the visual `a` gives posts
- hint mode (`tests_hints.rs`): `f` on a picked line puts a letter over every name, @person, link and emote on screen (home-row alphabet, 2 letters past 26); type one to press it like a click, anything else leaves. **left out: `F`** (open in a new tab: a window has none) · other buttons (they are pressed by their own keys here)
- visual mode (`tests_visual.rs`): `v` on a picked line, `j k g G` + counts stretch it, `o` swaps ends, `y` copy, `a` permalinks, `m` mute authors, `b` bookmark posts, esc / `v` leave. **left out on purpose: `q` quote** (the ext's quote starts a feed quote post from a log permalink; the desktop's `op to feed` row is its nearest, not the same thing)
- emote menu: open on 7tv / bttv / ffz (read off the picture's cdn url), view image (biggest file), copy image url. rename stays in the inventory screen (needs your own emote)
- saved posts screen (`/saved`, `space b`: enter opens the thread, x unsave, u undo, r retry, the last row pages in)
- `streamEventTabHighlight` switch (`/tablight`, synced) · `personalEmotes` synced · `/u` `/lc` `/?` aliases
