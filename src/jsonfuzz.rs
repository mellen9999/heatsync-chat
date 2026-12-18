// every parser that reads a server's json, handed json of every shape: the right field names holding the
// wrong kinds of value, deep and wide, huge and negative numbers, hostile and endless strings. each may answer
// nothing; none may panic (an index, a slice, an unwrap, a divide). a fixed seed, so a failure replays.
// the field names are the ones the parsers read (`.get("..")`), so the walk gets past the first check
use serde_json::{Map, Value, json};
use std::hint::black_box;

struct Rng(u64);

impl Rng {
  fn next(&mut self) -> u64 {
    self.0 ^= self.0 << 13;
    self.0 ^= self.0 >> 7;
    self.0 ^= self.0 << 17;
    self.0
  }

  fn below(&mut self, n: usize) -> usize {
    (self.next() % n as u64) as usize
  }
}

const KEYS: &[&str] = &[
  "id",
  "error",
  "color",
  "channel",
  "name",
  "url",
  "platform",
  "username",
  "user",
  "type",
  "emotes",
  "room",
  "title",
  "messages",
  "data",
  "badges",
  "text",
  "content",
  "message",
  "relink_required",
  "sound",
  "kind",
  "who",
  "message_id",
  "action",
  "userId",
  "zeroWidth",
  "native",
  "sender",
  "fold",
  "messageId",
  "status",
  "displayName",
  "notify",
  "soundVolume",
  "1",
  "value",
  "code",
  "provider",
  "owner",
  "world",
  "refs",
  "success",
  "ts",
  "display_name",
  "base36_id",
  "user_id",
  "match",
  "hasMore",
  "replyTo",
  "channelId",
  "is_active",
  "0000a1",
  "users",
  "stops",
  "flags",
  "sets",
  "heat",
  "season",
  "third",
  "inventory",
  "personal",
  "stored",
  "limit",
  "degraded",
  "state",
  "channels",
  "slot_number",
  "created_at",
  "emote_refs",
  "caseSensitive",
  "token",
  "settings",
  "streams",
  "hsEmotes",
  "error_code",
  "pin",
  "systemMsg",
  "nl_kripp",
  "00004a",
  "version",
  "broadcastBadges",
  "urls",
  "badge",
  "count",
  "shape",
  "repeat",
  "tile",
  "host",
  "files",
  "object",
  "emote_set",
  "hash",
  "loaded",
  "variants",
  "tokens",
  "textRepeat",
  "picks",
  "legs",
  "from",
  "typed",
  "terms",
  "truncated",
  "profile",
  "relationship",
  "results",
  "cw_cats",
  "gifs",
  "reason",
  "msgId",
  "ids",
  "p",
  "a",
  "thumbnail_url",
  "user_vote",
  "createdAt",
  "outcomes",
  "/data/user",
  "timestamp",
  "emote_id",
  "nextCursor",
  "sendTargets",
  "following",
  "plus",
  "emoteFavorites",
  "emoteName",
  "origin",
  "senderKeys",
  "amount",
  "d",
  "replies",
  "conversations",
  "scope_pack",
  "bob",
  "zqPogAway",
  "waga",
  "KW",
  "zzonlyKek",
  "zqW",
  "0000a2",
  "sid",
  "gg",
  "imageURL",
  "setID",
  "2",
  "moderator_badge",
  "providerId",
  "svg",
  "image1",
  "subscriber_badges",
  "months",
  "/badge_image/src",
  "legacy",
  "center",
  "unit",
  "motion",
  "reverse",
  "loop",
  "layers",
  "paint",
  "function",
  "image_url",
  "shadows",
  "base",
  "pos",
  "glow",
  "ref_id",
  "connections",
  "emote_sets",
  "/data/flags",
  "key",
  "actor",
  "old_value",
  "emote_set_id",
  "channelEmotes",
  "sharedEmotes",
  "emoticons",
  "modifier",
  "animated",
  "subscribers_only",
  "default_sets",
  "flair_type",
  "badge_url",
  "flairs",
  "updates",
  "userHeat",
  "zw",
  "pop",
  "pic",
  "blocked",
  "suggestOwn",
  "emojiFirst",
  "emojiOnly",
  "emojiExact",
  "wireIsText",
  "recents",
  "tier",
  "is_anonymous",
  "twitch_created_at",
  "kick_created_at",
  "followage",
  "twitch_is_live",
  "/live_status/twitch",
  "/data/user/chatColor",
  "bookmarked",
  "platformUsernames",
  "startedAt",
  "label",
  "library",
  "indexed",
  "resetAt",
  "level",
  "heldAt",
  "pending",
  "login",
  "live",
  "from_username",
  "parent_is_op",
  "usage_count",
  "own_upload",
  "zero_width",
  "emote_count",
  "starred",
  "deleted_at",
  "backfill_pending",
  "v",
  "col",
  "fl",
  "o",
  "t",
  "x",
  "requests",
  "chatters",
  "total",
  "rule_type",
  "pattern",
  "platforms",
  "rules",
  "exact",
  "samples",
  "pinned_at",
  "cw",
  "media",
  "media_url",
  "media_type",
  "media_held",
  "moderation_result",
  "flaggedCategories",
  "media_count",
  "has_media",
  "is_thread_op",
  "is_op",
  "edited_at",
  "reactions",
  "moderation_pending",
  "totalPoints",
  "totalUsers",
  "/winningOutcome/id",
  "predictionWindowSeconds",
  "endedAt",
  "errors",
  "/resolvedPredictionEvents/edges/0/node",
  "flagged",
  "pronouns",
  "emote_name",
  "nsfw",
  "emote_url",
  "reacted",
  "enabled",
  "scope",
  "bookmarks",
  "stream",
  "viewersCount",
  "broadcastSettings",
  "/game/name",
  "language",
  "exists",
  "isLive",
  "viewerCount",
  "gameName",
  "colors",
  "events",
  "time",
  "cost",
  "rev",
  "last_used_at",
  "from_twitch_id",
  "to_twitch_id",
  "external_message_id",
  "from_user_id",
  "soundName",
  "isAction",
  "isFirstMsg",
  "bits",
  "sync",
  "ticket",
  "authenticated",
  "twitch_id",
  "twitch_scope_packs",
  "youtube_can_post",
  "/user/profile_pic",
  "term",
  "missing",
  "polls",
  "predictions",
  "poll",
  "prediction",
  "cosmetics",
  "paints",
  "threads",
  "is_group",
  "members",
  "blocked_emotes",
  "slot",
  "subscriptionEmotes",
  "followCount",
  "_ch",
  "reconnectSpreadMs",
  "_seq",
  "durationSec",
  "replay",
  "surface",
  "at",
  "patches",
  "threadId",
  "shortId",
  "/status/message",
  "expires_at",
  "mutes",
  "blocked_users",
  "sendId",
  "origins",
  "send_id",
  "usernames",
  "reply_count",
  "categories",
  "on",
  "unread",
  "plus_expires_at",
  "gone",
  "z",
  "senderId",
  "giftName",
  "authorChannelId",
  "_sendId",
  "alt",
  "avatar",
  "/data/user/login",
  "present",
  "ver",
  "op",
  "subscription_limit",
  "heartbeat_interval",
  "body",
  "/pagination/hasMore",
  "fallback",
  "original",
  "added",
  "other_twitch_id",
  "other_twitch_login",
  "other_twitch_display",
  "other_color",
  "other_user_id",
  "user_color",
  "dm",
  "tag_name",
  "assets",
  "browser_download_url",
  "messageIds",
  "authorChannelIds",
  "emoteData",
  "phash",
  "/moderationResult/flaggedCategories",
];

const WORDS: &[&str] = &[
  "",
  " ",
  "0",
  "-1",
  "1e999",
  "NaN",
  "99999999999999999999",
  "#ff00ff",
  "#zzz",
  "ff00ff",
  "rgb(1,2,3)",
  "https://cdn.7tv.app/emote/01ABC/2x.webp",
  "//cdn.7tv.app/emote/x/1x.webp",
  "https://files.kick.com/emotes/1/fullsize",
  "https://yt3.ggpht.com/x=s24",
  "http://evil.example/x.png",
  "javascript:alert(1)",
  "twitch:123",
  "kick:abc",
  "ytc:UCxxxxxxxxxxxxxxxxxxxxxx",
  "KEKW",
  "a b",
  "\u{200b}\u{200d}\u{202e}rtl\u{202c}",
  "👨\u{200d}👩\u{200d}👧",
  "e\u{301}\u{301}\u{301}",
  "日本語",
  "שלום",
  "\u{0}\u{1}\u{1b}[31m",
  "\u{e0000}\u{e0100}",
  "2026-12-08T12:00:00Z",
  "1796000000000",
  "true",
  "null",
];

fn text(r: &mut Rng) -> String {
  match r.below(12) {
    0 => "x".repeat([1, 100, 5_000, 70_000][r.below(4)]),
    1 => WORDS[r.below(WORDS.len())].repeat(1 + r.below(300)),
    2 => format!("{}{}", WORDS[r.below(WORDS.len())], WORDS[r.below(WORDS.len())]),
    _ => WORDS[r.below(WORDS.len())].to_owned(),
  }
}

fn number(r: &mut Rng) -> Value {
  match r.below(9) {
    0 => json!(0),
    1 => json!(-1),
    2 => json!(u64::MAX),
    3 => json!(i64::MIN),
    4 => json!(1.5),
    5 => json!(-0.0),
    6 => json!(1e300),
    7 => json!(r.next() % 1000),
    _ => json!((r.next() % 4_000_000_000) as i64 - 2_000_000_000),
  }
}

fn value(r: &mut Rng, depth: usize) -> Value {
  let pick = if depth >= 6 { r.below(5) } else { r.below(9) };
  match pick {
    0 => Value::Null,
    1 => Value::Bool(r.below(2) == 0),
    2 | 3 => number(r),
    4 => Value::String(text(r)),
    5 | 6 => Value::Array((0..[0, 1, 2, 5, 40][r.below(5)]).map(|_| value(r, depth + 1)).collect()),
    _ => {
      let mut m = Map::new();
      for _ in 0..r.below(12) {
        let k = if r.below(8) == 0 { text(r) } else { KEYS[r.below(KEYS.len())].to_owned() };
        m.insert(k, value(r, depth + 1));
      }
      Value::Object(m)
    }
  }
}

// an object that mostly has the right field names, so a parser walks past its first look
fn shaped(r: &mut Rng) -> Value {
  let mut m = Map::new();
  for _ in 0..1 + r.below(10) {
    let k = KEYS[r.below(KEYS.len())].to_owned();
    m.insert(k, value(r, 2));
  }
  if r.below(3) == 0 {
    let k = KEYS[r.below(KEYS.len())].to_owned();
    m.insert(k, Value::Array((0..1 + r.below(4)).map(|_| shaped_inner(r)).collect()));
  }
  Value::Object(m)
}

fn shaped_inner(r: &mut Rng) -> Value {
  let mut m = Map::new();
  for _ in 0..1 + r.below(8) {
    m.insert(KEYS[r.below(KEYS.len())].to_owned(), value(r, 3));
  }
  Value::Object(m)
}

fn every_parser(v: &Value) {
  black_box(crate::badges::fetch::ffz_room(v));
  black_box(crate::badges::fetch::ffz(v));
  black_box(crate::badges::fetch::bttv(v));
  black_box(crate::badges::fetch::chatterino(v));
  black_box(crate::badges::fetch::kick_subs(v));
  black_box(crate::emotes::entitle::own_sets(v));
  black_box(crate::emotes::favorites::parse(v));
  black_box(crate::emotes::live::parse(v));
  black_box(crate::emotes::providers::seventv(v));
  black_box(crate::emotes::providers::seventv_set_id(v));
  black_box(crate::emotes::providers::seventv_user_id(v));
  black_box(crate::emotes::providers::seventv_user(v));
  black_box(crate::emotes::providers::bttv_global(v));
  black_box(crate::emotes::providers::bttv_channel(v));
  black_box(crate::emotes::providers::twitch_global(v));
  black_box(crate::emotes::providers::kick(v));
  black_box(crate::emotes::providers::ffz_global(v));
  black_box(crate::emotes::providers::flags(v));
  black_box(crate::heatsync::heat::parse_push(v));
  black_box(crate::model::blocked::term(v));
  black_box(crate::model::blocked::list(v));
  black_box(crate::model::card::twitch_avatar(v));
  black_box(crate::model::card::chat_color(v));
  black_box(crate::model::catalog::parse_7tv(v));
  black_box(crate::model::catalog::parse_ffz(v));
  black_box(crate::model::catalog::parse_bttv(v));
  black_box(crate::model::catalog::parse_hs(v));
  black_box(crate::model::chatgif::frame(v));
  black_box(crate::model::engage::parse_edit(v));
  black_box(crate::model::gifs::gif(v));
  black_box(crate::model::gifs::parse(v));
  black_box(crate::model::held::update(v));
  black_box(crate::model::import::parse(v));
  black_box(crate::model::import::live_in(v));
  black_box(crate::model::inventory::slots(v));
  black_box(crate::model::inventory::gone(v));
  black_box(crate::model::inventory::saved(v));
  black_box(crate::model::live_dots::parse(v));
  black_box(crate::model::logs::parse_removal(v));
  black_box(crate::model::modtools::unbans(v));
  black_box(crate::model::modtools::levels(v));
  black_box(crate::model::modtools::chatters(v));
  black_box(crate::model::mrules::list(v));
  black_box(crate::model::mrules::hit(v));
  black_box(crate::model::mrules::peek(v));
  black_box(crate::model::mrules::said(v));
  black_box(crate::model::pin::parse(v));
  black_box(crate::model::post::media_of(v));
  black_box(crate::model::post::parse(v));
  black_box(crate::model::saved::parse(v));
  black_box(crate::model::status::parse(v));
  black_box(crate::model::status::parse_server(v));
  black_box(crate::model::sync::pluck(v));
  black_box(crate::model::tabsync::frame(v));
  black_box(crate::model::tabsync::valid(v));
  black_box(crate::model::whisper::cursor_of(v));
  black_box(crate::net::chantools::active_poll(v));
  black_box(crate::net::livepicks::frame(v));
  black_box(crate::net::mutes::mutes_of(v));
  black_box(crate::net::mutes::blocks_of(v));
  black_box(crate::net::pushed::profile_color(v));
  black_box(crate::net::pushed::hidden(v));
  black_box(crate::net::pushed::deleted(v));
  black_box(crate::net::pushed::edited(v));
  black_box(crate::net::pushed::updated(v));
  black_box(crate::net::pushed::bookmark(v));
  black_box(crate::net::pushed::unread(v));
  black_box(crate::net::pushed::content_prefs(v));
  black_box(crate::net::pushed::plus_moved(v));
  black_box(crate::net::relay::kick(v));
  black_box(crate::net::relay::youtube(v));
  black_box(crate::net::update::parse(v));
  black_box(crate::net::ytdel::parse(v));
  black_box(crate::net::upload::emote::kept(v));
}

#[test]
fn no_shape_of_json_panics_a_parser() {
  let rounds = std::env::var("HSC_FUZZ").ok().and_then(|v| v.parse().ok()).unwrap_or(1u64);
  for seed in 1..=rounds {
    let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for _ in 0..1500 {
      let v = match r.below(3) {
        0 => value(&mut r, 0),
        _ => shaped(&mut r),
      };
      every_parser(&v);
    }
  }
}
