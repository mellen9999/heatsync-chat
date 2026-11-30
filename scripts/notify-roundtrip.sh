#!/usr/bin/env bash
# proves the popup click round trip without a desktop: the app's own ignored test against a fake notification
# daemon (scripts/fake-notify-daemon.py), one private session bus per case. needs dbus-run-session, python3 + gi
#   scripts/notify-roundtrip.sh
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BASH_BIN="$(command -v bash)"
TIMEOUT="$(command -v timeout)"
GREP="$(command -v grep)"
fail() { echo "notify-roundtrip: FAIL $*" >&2; exit 1; }

# one case, inside its own session bus: daemon up, test run, daemon killed by pid
if [ "${1:-}" = "--inner" ]; then
  mode="$2" expect="$3" bin="$4" tmp="$5"
  python3 "$HERE/fake-notify-daemon.py" "$mode" > "$tmp/$mode.out" 2> "$tmp/$mode.err" &
  daemon=$!
  for _ in $(seq 1 50); do "$GREP" -q READY "$tmp/$mode.out" 2>/dev/null && break; sleep 0.1; done
  rc=0
  HS_NOTIFY_EXPECT="$expect" "$TIMEOUT" 30 "$bin" --ignored real_notify_send --test-threads=1 --nocapture \
    > "$tmp/$mode.test" 2>&1 || rc=$?
  sleep 0.5
  kill "$daemon" 2>/dev/null || true
  wait "$daemon" 2>/dev/null || true
  echo "$rc" > "$tmp/$mode.rc"
  exit 0
fi

command -v dbus-run-session >/dev/null || fail "dbus-run-session is missing (paru -S dbus)"
command -v python3 >/dev/null || fail "python3 is missing"
python3 -c 'import gi' 2>/dev/null || fail "python-gobject is missing (paru -S python-gobject)"
command -v notify-send >/dev/null || fail "notify-send is missing (paru -S libnotify)"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

cd "$HERE/.."
bin="$(cargo test -j2 --release --no-run --message-format=json 2>/dev/null \
  | python3 -I -c 'import sys,json
for l in sys.stdin:
  try: m=json.loads(l)
  except ValueError: continue
  if m.get("reason")=="compiler-artifact" and m.get("executable") and m.get("profile",{}).get("test") and m["target"]["name"]=="heatsync-chat" and "bin" in m["target"]["kind"]: print(m["executable"])' | tail -1)"
[ -x "$bin" ] || fail "no test binary built"

daemon_case() { # mode expect
  dbus-run-session -- "$BASH_BIN" "$HERE/notify-roundtrip.sh" --inner "$1" "$2" "$bin" "$tmp"
  [ "$(cat "$tmp/$1.rc")" = 0 ] || fail "$1: the test failed ($(tail -3 "$tmp/$1.test" | tr '\n' ' '))"
  n="$("$GREP" -c '^NOTIFY' "$tmp/$1.err" || true)"
  [ "$n" = 1 ] || fail "$1: the daemon saw $n popups, not 1"
  echo "ok   $1 (expect=${2:-nothing}): the test passed, 1 popup"
}

daemon_case click click
daemon_case expire ""
daemon_case nocap ""
"$GREP" -q 'actions=\[\]' "$tmp/nocap.err" || fail "nocap: the popup carried actions"
echo "ok   nocap: no actions on the popup"
daemon_case other ""

# the check itself bites: a click that nobody expects must fail the test
dbus-run-session -- "$BASH_BIN" "$HERE/notify-roundtrip.sh" --inner click "" "$bin" "$tmp"
[ "$(cat "$tmp/click.rc")" != 0 ] || fail "negative control: a click with expect unset passed"
echo "ok   control: a click nobody expected fails the test"

# an old notify-send (help without --action): the popup goes out once, without -A
mkdir "$tmp/oldbin"
cat > "$tmp/oldbin/notify-send" <<S
#!$BASH_BIN
if [ "\$1" = "--help" ]; then printf 'Usage:\n  notify-send [OPTION...] <SUMMARY> [BODY]\n  -u, --urgency=LEVEL\n  -t, --expire-time=TIME\n'; exit 0; fi
printf '%s\n' "\$*" >> "$tmp/old.calls"
S
chmod +x "$tmp/oldbin/notify-send"
rc=0
HS_NOTIFY_EXPECT="" PATH="$tmp/oldbin:$PATH" "$TIMEOUT" 30 "$bin" --ignored real_notify_send --test-threads=1 > "$tmp/old.test" 2>&1 || rc=$?
sleep 0.5
[ "$rc" = 0 ] || fail "old: the test failed"
[ "$(wc -l < "$tmp/old.calls")" = 1 ] || fail "old: notify-send was called $(wc -l < "$tmp/old.calls") times, not once"
"$GREP" -q -e ' -A\| -A ' "$tmp/old.calls" && fail "old: -A went to a notify-send that does not know it"
echo "ok   old notify-send: called once, no -A"

# no notify-send at all: the hint is said once
mkdir "$tmp/empty"
rc=0
HS_NOTIFY_EXPECT="" PATH="$tmp/empty" "$TIMEOUT" 30 "$bin" --ignored real_notify_send --test-threads=1 --nocapture > "$tmp/none.test" 2>&1 || rc=$?
[ "$rc" = 0 ] || fail "none: the test failed"
[ "$("$GREP" -c 'need notify-send' "$tmp/none.test" || true)" = 1 ] || fail "none: the missing-notify-send line was not said exactly once"
echo "ok   no notify-send: one hint"
echo "notify-roundtrip: all cases pass"
