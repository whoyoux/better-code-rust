#!/usr/bin/env bash
# Ubuntu 24.04, GPUI Kit with Wayland and X11. No WebKit dependencies.
set -euo pipefail
sudo apt-get update
sudo apt-get install -y --no-install-recommends \
    build-essential clang pkg-config libfontconfig-dev libwayland-dev \
    libxkbcommon-x11-dev libx11-xcb-dev libssl-dev libzstd-dev \
    libasound2-dev libvulkan1
