#!/usr/bin/env bash
# refresh the vendored brand tokens and vectors (the colour themes, the send fold, the brand tokens, the emote law, your emotes' list, the tile marks, the modifiers, big emote-only lines, the emote notices, the filter rules,
# the synced settings catalog, where a send goes, how long a line is against each cap, the emote ticket, the channels a tab
# holds, a guessed kick leg, the message box) from the site
# checkout, byte for byte. the files only ever change on the site side; never edit the copies here.
#   scripts/sync-emote-vectors.sh [path-to-site-checkout]
set -euo pipefail
site="${1:-$HOME/projects/heatsync}"
root="$(cd "$(dirname "$0")/.." && pwd)"
for pair in emote-law:src/law emote-mark:src/law emote-list:src/emotes emote-history:src/emotes emote-mods:src/emotes emote-only:src/emotes emote-notice:src/emotes filter-rules:src/model mention-match:src/model settings-sync:src/model send-fold:src/model send-targets:src/model send-limits:src/model box:src/app emote-ticket:src/net/dupe themes:src/ui tab-legs:src/model kick-leg:src/model; do
  src="$site/shared/${pair%%:*}.vectors.json"
  dst="$root/${pair##*:}/${pair%%:*}.vectors.json"
  [ -f "$src" ] || { echo "not found: $src" >&2; exit 1; }
  cp "$src" "$dst"
  sha256sum "$dst" | cut -d' ' -f1 > "${dst%.json}.sha256"
  echo "${pair%%:*} $(cat "${dst%.json}.sha256")"
done
# the brand tokens: same drift sidecar, different home on the site
src="$site/shared/brand/tokens.json"
dst="$root/src/ui/brand-tokens.json"
[ -f "$src" ] || { echo "not found: $src" >&2; exit 1; }
cp "$src" "$dst"
sha256sum "$dst" | cut -d' ' -f1 > "${dst%.json}.sha256"
echo "brand-tokens $(cat "${dst%.json}.sha256")"
echo "now run: cargo test --release ui::theme box_vectors law:: list:: mods:: only:: say:: rules:: sync:: sendfold ticket:: sendto tab_legs kick_leg"
