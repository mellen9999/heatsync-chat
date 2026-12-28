#!/bin/sh
# the release gate: a release is cut only from a commit that is on main, with main's ci green on it AND a green
# nightly (windows full test + advisory check) run on exactly that commit.
#   sh packaging/check-gates.sh [sha]      (default: HEAD)         needs: gh, logged in
# release.sh runs this first. rust gates on linux miss windows, so a windows pass is not optional.
set -eu
cd "$(git rev-parse --show-toplevel)"
command -v gh >/dev/null || { echo "needs the github cli, logged in: paru -S github-cli, then gh auth login"; exit 1; }
sha=$(git rev-parse "${1:-HEAD}^{commit}")
short=$(printf %.10s "$sha")
git fetch -q origin main
git merge-base --is-ancestor "$sha" origin/main || { echo "$short is not on main yet: land it (git push origin HEAD:main), then release"; exit 1; }

# main ci: any green run of ci.yml on this commit. a push to main starts one
runs=$(gh run list --workflow ci.yml --branch main --event push --commit "$sha" --limit 20 --json status,conclusion --jq '.[] | "\(.status) \(.conclusion)"') ||
  { echo "could not read the ci runs from github: nothing was checked, run it again"; exit 1; }
if ! printf '%s\n' "$runs" | grep -q '^completed success$'; then
  if printf '%s\n' "$runs" | grep -Eq '^(queued|in_progress|waiting|pending)'; then
    echo "main ci is still running on $short: wait for it (gh run watch), then release again"
  elif [ -n "$runs" ]; then
    echo "main ci is not green on $short: fix it first (gh run list --workflow ci.yml --branch main)"
  else
    echo "main ci never ran on $short (only the commit a push ends on gets a run): push a newer commit and release from that"
  fi
  exit 1
fi

# the nightly on this exact commit. its runs are named "nightly <sha>", whoever started them
nights=$(gh run list --workflow nightly.yml --limit 100 --json displayTitle,status,conclusion --jq ".[] | select(.displayTitle == \"nightly $sha\") | \"\\(.status) \\(.conclusion)\"") ||
  { echo "could not read the nightly runs from github: nothing was checked, run it again"; exit 1; }
if ! printf '%s\n' "$nights" | grep -q '^completed success$'; then
  if printf '%s\n' "$nights" | grep -Eq '^(queued|in_progress|waiting|pending)'; then
    echo "the nightly on $short is still running: wait for it (gh run watch), then release again"
  elif [ -n "$nights" ]; then
    echo "the nightly on $short is red: read its summary for whose fault it is (gh run list --workflow nightly.yml), fix, then release from the fixed commit"
  else
    echo "no nightly run on $short yet. windows and the advisory check must pass on it. start one, wait about 10 minutes, then release again:"
    echo "  gh workflow run nightly.yml --ref main -f sha=$sha"
  fi
  exit 1
fi
echo "release gate: main ci and the nightly are green on $short"
