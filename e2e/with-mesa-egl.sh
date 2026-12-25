#!/usr/bin/env bash
# Playwright's WebKit aborts on hosts without a system EGL driver (NixOS without
# hardware.graphics: no /run/opengl-driver) with "Could not create EGL display: no supported
# platform available". Point glvnd at nixpkgs' Mesa for this process only.
# Usage: ./with-mesa-egl.sh node rich.mjs webkit
set -euo pipefail
if [ -e /etc/NIXOS ] && [ ! -d /run/opengl-driver/share/glvnd ]; then
  # The development shell provides the pinned path, including when offline.
  mesa=${PLAYWRIGHT_MESA:-$(nix build --no-link --print-out-paths nixpkgs#mesa)}
  export __EGL_VENDOR_LIBRARY_FILENAMES="$mesa/share/glvnd/egl_vendor.d/50_mesa.json"
  export LIBGL_DRIVERS_PATH="$mesa/lib/dri" GBM_BACKENDS_PATH="$mesa/lib/gbm"
fi
exec "$@"
