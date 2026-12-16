#!/usr/bin/env bash
set -euo pipefail
for target in aarch64-apple-darwin x86_64-pc-windows-msvc; do
  stem="better-code-${TAG#v}-$target"
  case "$target" in
    *linux*) files=("$stem.tar.gz" "better-code-$target.AppImage") ;;
    *windows*) files=("$stem.zip" "better-code-$target-Setup.exe") ;;
    *darwin) files=("$stem.zip") ;;
  esac
  for file in "${files[@]}" "$stem-full.nupkg" "releases.$target.json"; do
    test -s "$file"
    sha256sum "$file" | cmp - "$file.sha256"
  done
done
