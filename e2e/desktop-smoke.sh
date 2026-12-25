#!/usr/bin/env bash
# Desktop smoke test: start the app on a virtual display, type into the editor, screenshot.
# Usage (repo root, inside devenv):
#   nix shell nixpkgs#xvfb-run nixpkgs#imagemagick -c \
#     xvfb-run -a -s "-screen 0 1400x900x24" e2e/with-mesa-egl.sh e2e/desktop-smoke.sh <binary>
set -u
BIN=$1
OUT=e2e/test-results
mkdir -p "$OUT"
# The trace lists the rich editor's input messages (checked below).
TYPST_EDITOR_TRACE=1 "$BIN" > "$OUT/desktop.log" 2>&1 &
APP=$!
for _ in $(seq 60); do
  WID=$(xdotool search --pid $APP 2>/dev/null | tail -1)
  [ -n "$WID" ] && break
  sleep 0.5
done
[ -z "${WID:-}" ] && { echo "FAIL no window"; cat "$OUT/desktop.log"; kill $APP; exit 1; }
sleep 6 # fonts (embedded + system scan) and the first compile
import -window root "$OUT/desktop-start.png"
# Click into the editor and type at the start of the document.
xdotool windowfocus --sync "$WID" 2>/dev/null
# On the first paragraph, below the folded document setup.
xdotool mousemove --window "$WID" 250 340 click 1
xdotool key ctrl+Home
xdotool type --delay 30 "Typed on the desktop. "
sleep 2
import -window root "$OUT/desktop-typed.png"
if kill -0 $APP 2>/dev/null; then echo "PASS app is running"; else echo "FAIL app exited"; fi
typed=$(grep -c "rich: Input .*insertText" "$OUT/desktop.log")
if [ "$typed" -ge 20 ]; then echo "PASS typing reaches the editor ($typed keys)"; else echo "FAIL typing reaches the editor ($typed keys)"; fi
grep -iE "panic|error" "$OUT/desktop.log" | grep -v "^rich:" | head -5
kill $APP 2>/dev/null; wait $APP 2>/dev/null
exit 0
