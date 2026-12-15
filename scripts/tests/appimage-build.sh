#!/usr/bin/env bash
# Build two complete versions of Better Code as AppImages for
# appimage-desktop.sh: appimage-build.sh OUT. Needs vpk (VPK or PATH).
# Works on a copy of HEAD. Only the copy trusts a throwaway signing key and
# the release server on 127.0.0.1; nothing here can update a real installation.
set -euo pipefail
out=$(realpath -m "${1:?output directory}")
port=47613
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
mkdir -p "$out" "$work/source"
git archive HEAD | tar -x -C "$work/source"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
# Built before the copy changes. The key never leaves $work.
cargo build --locked -p xtask
xtask="$work/xtask"
cp "$CARGO_TARGET_DIR/debug/xtask" "$xtask"
PIN=$("$xtask" update-keygen --out "$work/key" | sed -n 's/^Pin it in the client as //p')
export PIN PORT="$port"
cd "$work/source"
git init -q
node <<'JS'
const { readFileSync, writeFileSync } = require("node:fs");
const edit = (path, changes) => {
  let text = readFileSync(path, "utf8");
  for (const [from, to] of changes) {
    const parts = text.split(from);
    if (parts.length !== 2) throw Error(`${path}: expected one ${from}`);
    text = parts.join(to);
  }
  writeFileSync(path, text);
};
if (!/^\[(0x[0-9a-f]{2}(, )?){32}\]$/.test(process.env.PIN)) throw Error("Unexpected public key");
edit("crates/bc-platform/src/updates/mod.rs", [
  ['"https://api.github.com/repos/whoyoux/better-code-rust/releases/latest"',
   `"http://127.0.0.1:${process.env.PORT}/releases/latest"`],
  ["pub const PRODUCTION_KEYS: &[[u8; 32]] = &[",
   `pub const PRODUCTION_KEYS: &[[u8; 32]] = &[${process.env.PIN}];\n#[allow(dead_code)]\nconst REAL_KEYS: &[[u8; 32]] = &[`],
  ["allow_loopback_http: false", "allow_loopback_http: true"],
  // Unit tests skip the copy for recovery. The trial needs it.
  ["\n                && !self.config.allow_loopback_http", ""],
]);
// The workspace tests pin the production values changed above. CI runs them
// on the unchanged source.
edit("xtask/src/main.rs", [['.arg("test")\n            .args(flags)', '.args(["test", "--no-run"])\n            .args(["-p", "bc-core", "--locked"])']]);
JS
for version in 1.4.0 1.4.1; do
  sed -i "s/^version = \".*\"/version = \"$version\"/" Cargo.toml
  grep -qx "version = \"$version\"" Cargo.toml
  cargo update --workspace
  cargo xtask release --velopack
  BC_UPDATE_SIGNING_KEY=$(cat "$work/key") "$xtask" update-manifest --tag "v$version" --dist dist
  mkdir "$out/v$version"
  mv dist/* "$out/v$version/"
done
ls -l "$out"/*
