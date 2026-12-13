#!/usr/bin/env bash
# Run from the repository root, after building better-code with bc-ui/visual-test
# and the acp_probe example. This profile contains only the local test adapter.
set -euo pipefail
# Headless Weston has no wl_seat. Give the compositor an input seat via
# Xvfb, then hide DISPLAY from GPUI so the app must use native Wayland.
if [[ ${1:-} == Wayland && ${2:-} != nested ]]; then
  exec xvfb-run -a -s '-screen 0 1440x1024x24' bash "$0" Wayland nested
fi
tmp=$(mktemp -d)
cleanup() {
  if [[ -n ${weston_pid:-} ]]; then
    kill "$weston_pid" 2>/dev/null || true
    wait "$weston_pid" || true
  fi
  rm -rf -- "$tmp"
}
trap cleanup EXIT
export BETTER_CODE_DATA_DIR="$tmp/data" BETTER_CODE_AGENTS_DIR="$tmp/agents"
export XDG_RUNTIME_DIR="$tmp/runtime"
fixture="$BETTER_CODE_AGENTS_DIR/v2/kilo/node_modules/@kilocode/cli/bin"
mkdir -p "$fixture" "$BETTER_CODE_DATA_DIR"
mkdir -m 700 "$XDG_RUNTIME_DIR"
cp scripts/tests/mock-acp.cjs "$fixture/kilo"
unset WAYLAND_DISPLAY WAYLAND_SOCKET BETTER_CODE_KILO_MODEL
export BC_UI_AGENT="Kilo Code" BC_UI_PICK=deep BC_UI_EXISTING=1
export BC_UI_CAPTURE="$tmp/compositor" BC_UI_COMPOSITOR="${1:?expected X11 or Wayland}"
bin="${CARGO_TARGET_DIR:-target}/debug"
echo "Testing $BC_UI_COMPOSITOR with mock ACP"
uname -sm
node --version
case "$BC_UI_COMPOSITOR" in
  X11)
    xvfb-run -a -s '-screen 0 1280x900x24' "$bin/better-code"
    ;;
  Wayland)
    export WAYLAND_DISPLAY=wayland-test
    weston --backend=x11-backend.so --use-pixman --socket="$WAYLAND_DISPLAY" --idle-time=0 \
      --width=1280 --height=900 --no-config &
    weston_pid=$!
    unset DISPLAY
    for _ in {1..100}; do
      [[ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ]] && break
      kill -0 "$weston_pid"
      sleep 0.1
    done
    test -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY"
    "$bin/better-code"
    ;;
  *) exit 2 ;;
esac
test "$(cat "$BC_UI_CAPTURE")" = "$BC_UI_COMPOSITOR"
# --live runs a complete turn and interrupts the second one. The adapter path
# above is isolated, so a missing fixture cannot fall back to a real account.
"$bin/examples/acp_probe" "Kilo Code" --live
"$bin/examples/acp_probe" "Kilo Code" --resume
