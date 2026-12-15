#!/usr/bin/env bash
# Run the actual updater on a private AppImage. No FUSE or desktop required.
set -euo pipefail
channel=x86_64-unknown-linux-gnu
dist="$PWD/dist"
trial=$(mktemp -d)
trap 'rm -rf -- "$trial"' EXIT
mkdir "$trial/bin" "$trial/packages"
cp /bin/sleep "$trial/bin/better-code"
"${VPK:-vpk}" --skip-updates pack --packId better-code --packVersion 0.0.1 \
    --mainExe better-code --channel "$channel" --delta None \
    --packDir "$trial/bin" --outputDir "$trial/old"
cp "$dist"/better-code-*-"$channel"-full.nupkg "$trial/packages/"
cd "$trial"
export TMPDIR="$trial"
export APPIMAGE="$trial/Better Code.AppImage" APPDIR="$trial/squashfs-root"
cp "old/better-code-$channel.AppImage" "$APPIMAGE"
chmod +x "$APPIMAGE"
"$APPIMAGE" --appimage-extract >/dev/null
"$APPDIR/usr/bin/better-code" 4 &
parent=$!
timeout 60 "$APPDIR/usr/bin/UpdateNix" apply --waitPid "$parent" --silent --norestart \
    --root "$APPIMAGE" --packageDir "$trial/packages" --package "$trial/packages/"*-full.nupkg &
updater=$!
sleep 1
kill -0 "$updater" "$parent"
cmp "old/better-code-$channel.AppImage" "$APPIMAGE"
wait "$parent"
wait "$updater"
test -x "$APPIMAGE"
cmp "$dist/better-code-$channel.AppImage" "$APPIMAGE"
mkdir verify
cd verify
"$APPIMAGE" --appimage-extract >/dev/null
test -x squashfs-root/usr/bin/better-code
test -x squashfs-root/usr/bin/UpdateNix
grep -Fq "<channel>$channel</channel>" squashfs-root/usr/bin/sq.version
echo "UpdateNix waited for exit and installed the exact published AppImage."
