#!/usr/bin/env bash
# Nix's WebKit needs an EGL driver even when headless. Use the development
# shell's Mesa on Linux hosts without /run/opengl-driver, including Ubuntu CI.
# Usage: ./with-mesa-egl.sh node rich.mjs webkit
set -euo pipefail
if [[ ! -d /run/opengl-driver/share/glvnd && ( -n ${PLAYWRIGHT_MESA:-} || -e /etc/NIXOS ) ]]; then
  # Fall back to nixpkgs only on NixOS outside the development shell.
  mesa=${PLAYWRIGHT_MESA:-$(nix build --no-link --print-out-paths nixpkgs#mesa)}
  export __EGL_VENDOR_LIBRARY_FILENAMES="$mesa/share/glvnd/egl_vendor.d/50_mesa.json"
  export LIBGL_DRIVERS_PATH="$mesa/lib/dri" GBM_BACKENDS_PATH="$mesa/lib/gbm"
fi
exec "$@"
