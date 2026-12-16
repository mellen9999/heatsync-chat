#!/bin/sh
# the scoop bucket (mellen9999/scoop-heatsync), brought to one github release.
#   sh packaging/scoop.sh [X.Y.Z]       write the manifest for that release (default: the version in Cargo.toml)
#                                       in a fresh clone and show the diff. publishes nothing
#   sh packaging/scoop.sh push [X.Y.Z]  the same, then commit and push if it changed. the only step that
#                                       leaves this machine
# the windows file is downloaded and checked against the release's own SHA256SUMS before a hash is written.
# the bucket's own CI installs what was pushed, so a bad bump shows red there.
# after the github release is out:  sh packaging/scoop.sh, read the diff, then sh packaging/scoop.sh push
set -eu
cd "$(git rev-parse --show-toplevel)"
repo=mellen9999/heatsync-chat
scoop_repo=mellen9999/scoop-heatsync
file=heatsync-chat-x86_64-windows.exe

fail() {
  echo "$1" >&2
  exit 1
}

push=
if [ "${1:-}" = push ]; then
  push=1
  shift
fi
[ "$#" -le 1 ] || fail "usage: sh packaging/scoop.sh [push] [X.Y.Z]"
ver=${1:-$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n1)}
case "$ver" in "" | v* | *[!0-9.]* | *..* | .* | *.) fail "that isn't a version (X.Y.Z, no v): $ver" ;; esac
tag=v$ver
base="https://github.com/$repo/releases/download/$tag"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -fsSL "$base/SHA256SUMS" -o "$tmp/SHA256SUMS" || fail "can't fetch $tag's SHA256SUMS: is the $tag release out on github?"
want=$(awk -v f="$file" '$2 == f { print $1 }' "$tmp/SHA256SUMS")
[ -n "$want" ] || fail "$tag has no $file"
curl -fsSL "$base/$file" -o "$tmp/$file" || fail "can't download $file from $tag"
got=$(sha256sum "$tmp/$file" | cut -d' ' -f1)
[ "$got" = "$want" ] || fail "$file doesn't match $tag's SHA256SUMS: not touching anything"

gh repo clone "$scoop_repo" "$tmp/scoop" -- --depth 1 -q || fail "can't clone $scoop_repo"
m="$tmp/scoop/bucket/heatsync-chat.json"
jq --indent 4 --arg v "$ver" --arg u "$base/$file#/heatsync-chat.exe" --arg h "$got" \
  '.version = $v | .architecture."64bit".url = $u | .architecture."64bit".hash = $h' "$m" > "$tmp/scoop.json" \
  || fail "can't read $scoop_repo's bucket/heatsync-chat.json"
mv "$tmp/scoop.json" "$m"

if [ -z "$(git -C "$tmp/scoop" status --porcelain)" ]; then
  echo "scoop: already at $ver"
  exit 0
fi
git -C "$tmp/scoop" --no-pager diff
if [ -n "$push" ]; then
  git -C "$tmp/scoop" commit -qam "heatsync-chat $ver"
  git -C "$tmp/scoop" push -q || fail "can't push the scoop bump"
  echo "done: scoop serves $ver. its CI installs it: gh run list -R $scoop_repo"
else
  echo "done: nothing published. read the diff above, then: sh packaging/scoop.sh push $ver"
fi
