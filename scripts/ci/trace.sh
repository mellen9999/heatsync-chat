#!/usr/bin/env bash
# a night went red: say whose fault it is. three questions, in order, each answered in the job summary:
#   1. does the failing command fail again on this commit?          no  -> flaky, nobody's fault
#   2. does it fail on the last green night's commit, today?        yes -> the world moved (advisory, runner, network)
#   3. otherwise bisect the commits in between for the first bad one.
# usage: trace.sh <last-green-sha, or empty> <fail-cmd-file> [pathspec...]     (a pathspec narrows the bisect to commits touching it)
# needs a full-history checkout. always exits 0: the red step before it already made the night red
set -uo pipefail
last=${1:-}
cmd=$(cat "$2")
shift 2
this=$(git rev-parse HEAD)
sum=${GITHUB_STEP_SUMMARY:-/dev/stdout}
say() { echo "$*"; [ "$sum" = /dev/stdout ] || echo "$*" >> "$sum"; }
try() { bash -c "$cmd" > "$tmp" 2>&1; }
tmp=$(mktemp)
tail_of() { { echo '```'; tail -n 25 "$tmp"; echo '```'; } >> "$sum"; }

{ echo "### red night: whose fault"; echo "failing command: \`$cmd\`"; } >> "$sum"

if try; then
  say "verdict: **no fault**. it passed when run again on \`${this:0:10}\`: flaky, or a service blip."
  exit 0
fi
tail_of
if [ -z "$last" ]; then
  say "verdict: **red, cause unknown**. it fails again, and there is no earlier green night to compare against."
  exit 0
fi

git checkout -q --detach "$last"
try; lastrc=$?
git checkout -q --detach "$this"
if [ "$lastrc" -ne 0 ]; then
  tail_of
  say "verdict: **no fault**. it fails on the last green night's commit \`${last:0:10}\` too, run today: something outside the repo moved (a new advisory, the runner image, the network). no bisect."
  exit 0
fi

say "verdict: **real**. green on \`${last:0:10}\` today, red on \`${this:0:10}\`. bisecting $(git rev-list --count "$last..$this" -- "$@") commit(s)."
git bisect start "$this" "$last" -- "$@" > /dev/null
git bisect run bash -c "$cmd" > "$tmp" 2>&1
first=$(sed -n 's/^\([0-9a-f]\{40\}\) is the first .bad. commit.*/\1/p' "$tmp" | head -1)
git bisect reset > /dev/null 2>&1
if [ -n "$first" ]; then
  # shellcheck disable=SC2016 # the backticks are markdown, not a substitution
  say "first bad commit: **$(git show -s --format='`%h` %s (%an)' "$first")**"
  { echo '```'; git show --stat --format= "$first" | tail -n 15; echo '```'; } >> "$sum"
else
  say "bisect could not name a commit (the range may not build). log tail:"
  tail_of
fi
exit 0
