#!/usr/bin/env bash
# PRV-12, PNL-16: Claude, Kilo Code and the TypeScript hints of the editor on
# a computer without Node.js. Run from the repository root on macOS or Windows
# (Git Bash), after `cargo build -p bc-app --examples`. Downloads the pinned programs from their publishers into a
# temporary profile, starts them signed out, then talks to an offline test
# program in their place. No account is used and nothing is sent to a model.
set -euo pipefail
bin="${CARGO_TARGET_DIR:-target}/debug/examples"
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp" || true' EXIT
exe=""
path="/usr/bin:/bin:/usr/sbin:/sbin"
dir=$tmp
if [[ ${OS:-} == Windows_NT ]]; then
  exe=.exe
  path="$(cygpath -S):$(cygpath -W):/usr/bin"
  dir=$(cygpath -m "$tmp")
fi
mkdir -p "$tmp/home" "$tmp/data" "$tmp/tools"
if [[ -n $exe ]]; then
  USERPROFILE=$(cygpath -w "$tmp/home")
  export USERPROFILE APPDATA="$USERPROFILE\\AppData\\Roaming" LOCALAPPDATA="$USERPROFILE\\AppData\\Local"
  mkdir -p "$tmp/home/AppData/Roaming" "$tmp/home/AppData/Local"
fi
cp "$bin/acp_probe$exe" "$bin/mock_acp$exe" "$bin/language_probe$exe" "$tmp/tools/"
# Own folders for everything the providers' tools write.
export HOME="$dir/home" XDG_DATA_HOME="$dir/home/data" XDG_CONFIG_HOME="$dir/home/config" \
  XDG_STATE_HOME="$dir/home/state" XDG_CACHE_HOME="$dir/home/cache" \
  CLAUDE_CONFIG_DIR="$dir/home/claude" KILO_DISABLE_AUTOUPDATE=1 \
  BETTER_CODE_DATA_DIR="$dir/data" BETTER_CODE_AGENTS_DIR="$dir/agents"
unset ANTHROPIC_API_KEY KILO_API_KEY BETTER_CODE_KILO_MODEL BETTER_CODE_CLAUDE_MODEL
export PATH="$path"
if command -v node || command -v npm; then
  echo "FAILED: Node.js is still in PATH"
  exit 1
fi
probe="$tmp/tools/acp_probe$exe"
for provider in "Claude Code" "Kilo Code"; do
  "$probe" "$provider" --install
  # The real program starts and reports its version and sign-in without Node.js.
  "$probe" "$provider" --providers | tee "$tmp/status"
  grep -q 'Node.js - ' "$tmp/status"
  grep -q 'state: NotSignedIn' "$tmp/status"
done
test -z "$(find "$tmp/agents/v2" -maxdepth 1 \( -name '*.staging' -o -name '*.download' -o -name '*.old' \))"

cp "$tmp/tools/mock_acp$exe" "$tmp/agents/v2/kilo/kilo$exe"
"$probe" "Kilo Code" --live
"$probe" "Kilo Code" --resume
# The server of the editor: installed, asked about unsaved text and ended. It
# must not fetch type packages on its own.
"$tmp/tools/language_probe$exe"
test -z "$(find "$tmp/home" -type d -name typescript)"
echo "ok: installed, started and used without Node.js"
