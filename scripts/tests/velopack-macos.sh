#!/usr/bin/env bash
# Install the actual update into a disposable bundle, without opening GPUI.
set -euo pipefail
channel="$(rustc -vV | sed -n 's/^host: //p')"
trial=$(mktemp -d)
trap 'rm -rf -- "$trial"' EXIT
mkdir "$trial/packages" "$trial/home"
ditto -x -k dist/better-code-*-"$channel".zip "$trial/reference"
cp dist/better-code-*-"$channel"-full.nupkg "$trial/packages/"
cd "$trial"
export HOME="$trial/home" TMPDIR="$trial"
refs=(reference/*/"Better Code.app")
[[ ${#refs[@]} == 1 ]]
reference=${refs[0]}
app="$trial/Better Code.app"
bin="$app/Contents/MacOS"
mkdir -p "$bin" "$app/Contents/Resources"
cp "$reference/Contents/MacOS/UpdateMac" "$bin/"
cp "$reference/Contents/Info.plist" "$app/Contents/"
for key in CFBundleVersion CFBundleShortVersionString; do
    plutil -replace "$key" -string 0.0.1 "$app/Contents/Info.plist"
done
sed 's|<version>.*</version>|<version>0.0.1</version>|' \
    "$reference/Contents/Resources/sq.version" > "$app/Contents/Resources/sq.version"
ln -s ../Resources/sq.version "$bin/sq.version"
printf '#include <unistd.h>\nint main(void) { sleep(4); return 0; }\n' |
    clang -x c - -o "$bin/better-code"
codesign --force --sign - "$app"
"$bin/better-code" &
parent=$!
"$bin/UpdateMac" apply --waitPid "$parent" --silent --norestart \
    --root "$app" --packageDir "$trial/packages" --package "$trial/packages/"*-full.nupkg &
updater=$!
sleep 1
kill -0 "$updater" "$parent"
grep -q '<version>0.0.1</version>' "$bin/sq.version"
wait "$parent"
wait "$updater"
test -x "$bin/better-code"
test -x "$bin/UpdateMac"
test "$(readlink "$bin/sq.version")" = ../Resources/sq.version
codesign --verify --strict "$app"
codesign --verify --strict "$bin/UpdateMac"
diff -r "$reference" "$app"
echo "UpdateMac waited for exit and installed the exact app from the ZIP."
