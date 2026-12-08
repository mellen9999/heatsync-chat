#!/bin/bash
# the wayland disconnect, reproduced: a headless dwl, a virtual pointer at 8000hz over the window, the ui thread
# frozen for 3s and for 10s. the app must live through both (no restart, no crash.log line), and an 8000hz mouse
# just moving over an idle window must stay cheap. a compositor drops a client that stops reading its socket
# usage: scripts/wayland-stall.sh [path/to/heatsync-chat]   (default: a release build of this checkout)
# needs: dwl (wlroots, headless backend), cc, cargo
set -u
here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
bin=${1:-$root/target/release/heatsync-chat}
HZ=8000
# the most of a core the ui thread may use while an 8000hz pointer moves over an idle window (it measured 2%)
CPU_MAX=15
for tool in dwl cc cargo; do command -v "$tool" >/dev/null || { echo "skip: $tool is not installed"; exit 0; }; done
[ -x "$bin" ] || { echo "no binary at $bin (cargo build --release first)"; exit 2; }

work=$(mktemp -d)
cleanup() { kill "${app:-}" "${dwl:-}" 2>/dev/null; pkill -P $$ 2>/dev/null; rm -rf "$work"; }
trap cleanup EXIT

cargo build --release -q --manifest-path "$here/wayland-stall/vp/Cargo.toml" --target-dir "$work/vp" || exit 2
cc -shared -fPIC -o "$work/stall.so" "$here/wayland-stall/stall.c" -ldl || exit 2
vp=$work/vp/release/vp

# the compositor, with a runtime dir of its own
export XDG_RUNTIME_DIR=$work/run WAYLAND_DISPLAY=wayland-0 HOME=$work/home XDG_DATA_HOME=$work/data
mkdir -p "$XDG_RUNTIME_DIR" "$HOME" "$XDG_DATA_HOME"
chmod 700 "$XDG_RUNTIME_DIR"
WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 dwl -s 'sleep 3600' >"$work/dwl.log" 2>&1 &
dwl=$!
for _ in $(seq 50); do [ -S "$XDG_RUNTIME_DIR/wayland-0" ] && break; sleep 0.1; done
[ -S "$XDG_RUNTIME_DIR/wayland-0" ] || { echo "dwl did not start"; cat "$work/dwl.log"; exit 2; }

fail=0
# a fresh profile for each run
fresh() { export XDG_CONFIG_HOME=$work/cfg-$1 XDG_CACHE_HOME=$work/cache-$1; mkdir -p "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME"; crash=$XDG_CONFIG_HOME/heatsync-chat/crash.log; }
alive() { kill -0 "$app" 2>/dev/null; }
# cpu ticks (utime+stime) of the ui thread
ticks() { awk '{print $14+$15}' "/proc/$app/task/$app/stat"; }

# 1. idle vs an 8000hz mouse moving over the window: the ui thread's share of a core
fresh cpu
"$bin" >"$work/cpu.log" 2>&1 &
app=$!
sleep 4
a=$(ticks); sleep 5; b=$(ticks)
idle=$(( (b - a) * 100 / 500 ))
"$vp" 8 $HZ 2>/dev/null &
sleep 1
a=$(ticks); sleep 5; b=$(ticks)
moving=$(( (b - a) * 100 / 500 ))
wait $! 2>/dev/null
echo "cpu: idle ${idle}%, ${HZ}hz pointer ${moving}% of a core"
if ! alive; then echo "FAIL: the app died under the pointer"; fail=1
elif [ "$moving" -gt "$CPU_MAX" ]; then echo "FAIL: ${moving}% > ${CPU_MAX}%"; fail=1; fi
kill "$app" 2>/dev/null; wait "$app" 2>/dev/null

# 2. the ui thread frozen mid-turn while the pointer floods the socket
for secs in 3 10; do
  fresh "stall$secs"
  HSC_PROF=1 STALL_AFTER=3 STALL_SECS=$secs LD_PRELOAD=$work/stall.so "$bin" --flood 2>"$work/stall$secs.log" &
  app=$!
  sleep 3.2
  "$vp" "$secs" $HZ 2>/dev/null
  sleep 1.5
  if alive && [ ! -s "$crash" ] && grep -q "ui thread back" "$work/stall$secs.log"; then
    echo "stall ${secs}s @ ${HZ}hz: alive, no restart"
  else
    echo "FAIL: stall ${secs}s @ ${HZ}hz: $(alive && echo alive || echo dead); crash.log: $(cat "$crash" 2>/dev/null | tail -1)"
    grep -v '^frame' "$work/stall$secs.log" | tail -5
    fail=1
  fi
  kill "$app" 2>/dev/null; wait "$app" 2>/dev/null
done
[ $fail = 0 ] && echo "pass" || echo "FAILED"
exit $fail
