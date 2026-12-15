#!/usr/bin/env bash
# DSK-03i: version N updates itself to N+1 and comes back after two failed
# starts. appimage-desktop.sh BUILDS RESULTS, with BUILDS from
# appimage-build.sh. Real AppImages mounted with FUSE, real clicks and keys
# on X11, a release server on 127.0.0.1 and the mock ACP adapter.
# Needs: xvfb openbox xdotool wmctrl imagemagick sqlite3 libfuse2t64 node.
set -euo pipefail
if [[ ${3:-} != nested ]]; then
  exec xvfb-run -a -s '-screen 0 1440x1000x24' bash "$0" "$1" "$2" nested
fi
builds=$(realpath "$1")
mkdir -p "$2"
results=$(realpath "$2")
scripts=$(realpath "$(dirname "$0")")
channel="$(uname -m)-unknown-linux-gnu"
old="$builds/v1.4.0/better-code-$channel.AppImage"
new="$builds/v1.4.1/better-code-$channel.AppImage"
work=$(mktemp -d)
server='' app='' step=setup
fail() { echo "FAILED ($step): $*" >&2; exit 1; }
cleanup() {
  code=$?
  import -window root "$results/last.png" 2>/dev/null || true
  [[ $code = 0 ]] || { echo "Stopped during: $step" >&2; ps -ef | grep -i 'better\|update' >&2 || true; }
  pkill -f "$work" || true
  [[ -z $server ]] || kill "$server" 2>/dev/null || true
  kill "$wm" 2>/dev/null || true
  sleep 1
  rm -rf -- "$work" || true
  exit "$code"
}
openbox --sm-disable & wm=$!
trap cleanup EXIT

until_ok() { # until_ok SECONDS COMMAND...
  local end=$((SECONDS + $1)); shift
  until "$@" >/dev/null 2>&1; do
    ((SECONDS < end)) || fail "timed out waiting for: $*"
    sleep 0.2
  done
}
shot() { import -window root "$results/$scenario-$1.png"; }
# Reads a copy: even a read-only connection leaves a WAL next to the database,
# and the first start after an update must refuse such a database.
sql() {
  rm -rf "$work/read"
  mkdir "$work/read"
  cp "$data"/state.db* "$work/read/"
  sqlite3 "$work/read/state.db" "$1"
}
attempt() { node -p "JSON.parse(require('fs').readFileSync('$data/recovery/attempt.json'))['$1']"; }
no_updater() { ! pgrep -f '(^|/)UpdateNix' ; }
no_window() { ! xdotool search --onlyvisible --name '^Better Code$'; }
gone() { [[ ! -e $1 ]]; }
pid_of_window() { xdotool getwindowpid "$(xdotool search --onlyvisible --name '^Better Code$' | head -1)"; }

start_server() {
  node "$scripts/mock-releases.cjs" "$builds" 47613 >"$results/$scenario-server$1.log" & server=$!
  until_ok 10 grep -q ready "$results/$scenario-server$1.log"
}
stop_server() { kill "$server"; wait "$server" || true; server=''; }
launch() {
  "$image" >>"$results/$scenario-app.log" 2>&1 & app=$!
}
# The window belongs to VERSION, running from its own FUSE mount.
expect_window() {
  until_ok 60 xdotool search --onlyvisible --name '^Better Code$'
  local pid mount
  pid=$(pid_of_window)
  mount=$(tr '\0' '\n' <"/proc/$pid/environ" | sed -n 's/^APPDIR=//p')
  [[ $(findmnt -n -o FSTYPE --mountpoint "$mount") == fuse* ]] || fail "$mount is not a FUSE mount"
  [[ $(readlink "/proc/$pid/exe") == "$mount/usr/bin/better-code" ]] || fail "unexpected program"
  grep -Fq "<version>$1</version>" "$mount/usr/bin/sq.version" || fail "expected version $1"
  echo "$scenario: window of $1, pid $pid, mounted at $mount"
  sleep 3
}
click() { # click X Y, from the bottom when Y is negative
  local window y=$2
  window=$(xdotool search --onlyvisible --name '^Better Code$' | head -1)
  ((y >= 0)) || y=$(($(xdotool getwindowgeometry --shell "$window" | sed -n 's/^HEIGHT=//p') + y))
  xdotool mousemove --window "$window" "$1" "$y"
  sleep 0.3
  xdotool click 1
  sleep 1
}
send() { xdotool type --delay 30 "$1"; xdotool key Return; }
runs() { [[ $(sql "SELECT count(*) FROM runs WHERE status = 'completed'") = "$1" ]]; }
check_db() {
  [[ $(sql 'PRAGMA integrity_check') = ok ]] || fail "integrity_check"
  [[ -z $(sql 'PRAGMA foreign_key_check') ]] || fail "foreign_key_check"
}
history() { sql "SELECT prompt, answer, status, finished_at FROM runs ORDER BY started_at"; }
close_window() { wmctrl -c 'Better Code'; until_ok 30 no_window; }

# A conversation in 1.4.0, the download, and the replacement after exit.
install_update() {
  step="$scenario: install 1.4.1 from 1.4.0"
  local home="$work/$scenario"
  export HOME="$home" XDG_CONFIG_HOME="$home/config" XDG_DATA_HOME="$home/share" XDG_CACHE_HOME="$home/cache"
  export BETTER_CODE_DATA_DIR="$home/data" BETTER_CODE_AGENTS_DIR="$home/agents" TMPDIR="$home/tmp"
  unset ANTHROPIC_API_KEY WAYLAND_DISPLAY
  data="$BETTER_CODE_DATA_DIR"
  image="$home/Applications/Better Code.AppImage"
  local adapter="$BETTER_CODE_AGENTS_DIR/v2/claude/node_modules/@agentclientprotocol/claude-agent-acp/dist"
  mkdir -p "$data" "$adapter" "$TMPDIR" "$home/Applications"
  cp "$scripts/mock-acp.cjs" "$adapter/index.js"
  cp "$old" "$image"
  chmod 755 "$image"
  start_server 1
  launch
  expect_window 1.4.0
  shot start
  send 'Remember the code word walnut-42'
  until_ok 60 runs 1
  # The last step of a download is the rename to the final name.
  until_ok 120 test -f "$data/updates/v1.4.1/better-code-1.4.1-$channel-full.nupkg"
  test -f "$data/recovery/packages/v1.4.0/better-code-1.4.0-$channel-full.nupkg"
  sleep 3
  shot ready
  before=$(history)
  cmp "$old" "$image" || fail "replaced while running"
  close_window
  wait "$app" || fail "1.4.0 exited with $?"
  stop_server
  until_ok 60 no_updater
  cmp "$new" "$image" || fail "1.4.1 was not installed"
  test -x "$image"
  [[ $(attempt from)-$(attempt to)-$(attempt starts) = 1.4.0-1.4.1-0 ]] || fail "unexpected attempt.json"
  gone "$data/state.db-wal" || fail "WAL left behind"
  [[ $(sha256sum <"$data/state.db") = "$(attempt sha256)  -" ]] || fail "database changed"
  [[ $(history) = "$before" ]] || fail "history changed"
  echo "$scenario: 1.4.0 installed 1.4.1 after exit"
}

scenario=update
install_update
step="first start of 1.4.1, offline"
launch
expect_window 1.4.1
until_ok 20 gone "$data/recovery/attempt.json"
gone "$data/update-trial.db" || fail "trial database left behind"
[[ $(history) = "$before" ]] || fail "history changed"
shot updated
step="the old conversation in 1.4.1"
click 120 199 # the saved chat, below the new one
click 600 -100
send 'Which word was it?'
until_ok 60 runs 2
shot resumed
[[ $(sql 'SELECT count(*) FROM threads') = 1 ]] || fail "the message went to another chat"
[[ $(sql "SELECT answer FROM runs WHERE prompt = 'Which word was it?'") = walnut-42 ]] || fail "session was not resumed"
close_window
wait "$app" || fail "1.4.1 exited with $?"
until_ok 10 no_updater
check_db
cmp "$new" "$image"
echo "update: 1.4.1 confirmed its first start, kept the history and resumed the chat"

scenario=rollback
install_update
step="two failed starts of 1.4.1"
hash=$(sha256sum <"$data/state.db")
message='uruchomienia$' # ASCII: the title does not match in a C locale
for start in 1 2; do
  if ((start == 1)); then
    # The trial database cannot be opened: fails before GPUI starts.
    mkdir "$data/update-trial.db"
    launch
  else
    # The original changes during the trial: fails after the first frame.
    rmdir "$data/update-trial.db"
    launch
    until [[ -f $data/update-trial.db ]]; do kill -0 "$app"; done
    touch "$data/state.db-journal"
  fi
  until_ok 60 xdotool search --onlyvisible --name "$message"
  sleep 1
  no_window || fail "the application is still open behind the message"
  shot "failed-$start"
  if ((start == 1)); then
    flock -n "$data/state.lock" true || fail "the database is still locked"
    xdotool key Return
  else
    wmctrl -c uruchomienia
  fi
  code=0
  timeout 20 tail --pid="$app" -f /dev/null || fail "the message did not close"
  wait "$app" || code=$?
  [[ $code = 1 ]] || fail "start $start exited with $code"
  [[ $(attempt starts) = "$start" ]] || fail "starts is $(attempt starts), expected $start"
  [[ $(sha256sum <"$data/state.db") = "$hash" ]] || fail "database changed"
  cmp "$new" "$image"
done
rm "$data/state.db-journal"
step="offline return to 1.4.0"
launch
wait "$app" || fail "the third start exited with $?"
expect_window 1.4.0
until_ok 20 no_updater
cmp "$old" "$image" || fail "1.4.0 was not restored"
test -f "$data/recovery/blocked-v1.4.1"
gone "$data/recovery/attempt.json" || fail "attempt.json left behind"
[[ $(history) = "$before" ]] || fail "history changed"
shot restored
close_window
until_ok 30 no_updater
check_db
echo "rollback: 1.4.0 is back with its history"
step="1.4.1 stays blocked"
start_server 2
launch
expect_window 1.4.0
until_ok 60 grep -q 'GET /releases/latest' "$results/$scenario-server2.log"
sleep 5
! grep -q '/files/' "$results/$scenario-server2.log" || fail "the blocked version was offered again"
shot blocked
close_window
wait "$app" || fail "1.4.0 exited with $?"
until_ok 10 no_updater
cmp "$old" "$image"
check_db
[[ $(history) = "$before" ]] || fail "history changed"
echo "rollback: the blocked 1.4.1 was not downloaded or installed again"
if findmnt -n -o TARGET | grep -F '.mount_'; then fail "an AppImage is still mounted"; fi
step="finished"
echo "All AppImage update checks passed."
