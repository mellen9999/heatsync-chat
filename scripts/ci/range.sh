#!/usr/bin/env bash
# the night's range: the last night that went green, up to the commit under test, and the commits + files between.
# usage: range.sh <sha under test>     env: GH_TOKEN, GITHUB_OUTPUT, GITHUB_STEP_SUMMARY (all optional off ci)
# needs a full-history checkout. prints last_green= to $GITHUB_OUTPUT (empty when there is none yet)
set -euo pipefail
this=$1
out=${GITHUB_OUTPUT:-/dev/null}
sum=${GITHUB_STEP_SUMMARY:-/dev/stdout}

# nightly runs are titled "nightly <full sha>" (run-name in nightly.yml). the newest green one whose commit is behind
# this one is the last good night: a green run on some side branch is not a baseline for main
last=""
titles=$(gh run list --workflow nightly.yml --status success --limit 40 --json displayTitle --jq '.[].displayTitle') ||
  { echo "range: could not list earlier nights (gh failed); going on without a baseline" >&2; titles=""; }
while read -r title; do
  s=${title#nightly }
  [[ $s =~ ^[0-9a-f]{40}$ ]] || continue
  [ "$s" = "$this" ] && continue
  git cat-file -e "$s^{commit}" 2>/dev/null || continue
  git merge-base --is-ancestor "$s" "$this" || continue
  last=$s
  break
done <<< "$titles"
echo "last_green=$last" >> "$out"

{
  echo "### range"
  echo "under test: \`${this:0:10}\`"
  if [ -n "$last" ]; then
    echo "last green night: \`${last:0:10}\`"
    range=("$last..$this")
  else
    echo "no earlier green night found: showing the last 30 commits"
    range=(-30 "$this")
  fi
  echo
  echo "commits ($(git rev-list --count "${range[@]}"))"
  echo '```'
  git log --oneline "${range[@]}" | sed -n 1,60p
  echo '```'
  echo "files changed"
  echo '```'
  if [ -n "$last" ]; then git diff --name-only "$last" "$this" | sed -n 1,80p; else git log --name-only --pretty=format: -30 "$this" | sed '/^$/d' | sort -u | sed -n 1,80p; fi
  echo '```'
} >> "$sum"
