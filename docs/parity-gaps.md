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

| # | gap | ext | desktop today | size |
|---|---|---|---|---|
| 1 | slash aliases `/u` `/lc` `/?` | `slash-registry.js` alias lists | `/user` `/lclear` `/help` only (`model/settings.rs` local table) | S |
| 2 | `personalEmotes` is a synced key | `settings-schema.js:personalEmotes` | the switch exists (`personal_emotes`) but `wire: None`, so it never follows the account | S |
| 3 | stream-event tab highlight switch (`streamEventTabHighlight`, synced) | `stream-tab-light.js` | the tab lights always, no switch, key not read (`app/stream.rs:say_line`) | S |
| 4 | visual mode: `v` then `j k g G` stretch a range; `y` copy rows, `a` permalinks, `q` quote, `b` bookmark, `m` mute authors | `row-vim.js` | `v` picks one line only (`app/select.rs`, keys.chat.08) | M |
| 5 | saved posts list (`/saved`, `space b`: `x` remove, `u` put back, `r` retry) | `saved-view.js`, `GET /api/bookmarks` cursor pages of 50 | bookmark toggle only, no list (`app/engage.rs`) | M |
| 6 | emote menu: open the emote's page, open on its provider | `emotes.js` emote menu | block / add / remove / pin / copy name (`app/emote.rs`) | S |
| 7 | hint mode `f` / `F`: letters over every link, name, emote, button | `row-vim.js:rowHintEnter` | none | M-L |
| 8 | user card letter keys (the underlined letter runs the action) | `profile-card.js` | j k enter list; only `c` is a letter (`app/card.rs:card_key`) | M |
| 9 | `z` collapse the bars (`\` hide chat has no meaning in a window) | `input.js` | none | S |
| 10 | a card for someone we know nothing about says "nothing here yet" (1.7.167) | `card-render.js` | unverified: `ui/card.rs` shows `none_seen` for the log only | S |
| 11 | dm typing indicator (receive side) | `whispers.js:handleDmTyping` | none (`D09`) | M |

## needs a platform login or a server change to test (skipped, named)

- `/vote` `/bet` (twitch channel-points polls / predictions as a viewer), `/highlight` `/hl` (spends bits), `/kickmod` and the kick halves of chat modes / blocked terms / mod suite (kick session), auto-claim channel points (V13), cross-platform follow mirroring + its prompt (P08, N09: needs twitch + kick logins), feedback board post (O10), `anonChat` toggle while signed in (C22), cheermote pictures (R38: needs a bits line + the cheermote art feed), other people's linked accounts joined across platforms (R48: server join), emote rename (needs your own emote), own-line-held-by-automod mark (C28: needs a live automod hold), age-verify prompt on adult categories (P24: server-held consent).

## not applicable on a native window (named so nobody re-audits them)

screen-reader announce (`srAnnounce`: no accessibility tree on a cpu-blitted surface; revisit with AccessKit if mellen wants it) · twitch VOD replay (the ext mirrors twitch's own page) · popout (the app is already a window) · `autoHideEmpty` / `startChatHidden` / `chatPosition` / `activeTab` / `liveChannel` / `ytChatOnNonLive` / `ytShowSuggestions` / `channelVolume*` / `scrollWheelVolume` / `wysiwygEnabled` / `subsystems` (page-embedded layout and player keys) · `mentionSoundName` (the app's `/pingfile` is a path on this device) · `fontSize` / `fontFamily` (the app has zoom + font pick, device-local on purpose) · omnibar (the ext has none either).

## landed (newest first)

(filled in as items land)
