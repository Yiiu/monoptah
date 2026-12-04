#!/usr/bin/env bash
# Render one native-ui board outside the Artideck viewer with headless Edge (design.md §4).
# Boards read props from the URL query in standalone mode (kit.js).
#
#   tools/preview.sh <board path under pages/> [query] [width] [height] [out-name]
#   tools/preview.sh components/composer.html "state=busy" 880 600 composer-busy
#   tools/preview.sh tokens/colors.html "mode=light" 1400 auto   # height = the board's content
#
# "auto" loads the board once and reads data-kit-height (kit.js) for the height; it also prints
# the board's console errors. Use the printed height for the board's h in canvas.json.
# Output: $TEMP/mono-shots/kit/<out-name>.png
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
pages="$here/../pages"
board="$1"; query="${2:-}"; w="${3:-1280}"; h="${4:-900}"
name="${5:-$(basename "$board" .html)${query:+-${query//[^a-zA-Z0-9]/-}}}"
port="${KIT_PORT:-8767}"
out_dir="${TEMP:-/tmp}/mono-shots/kit"
mkdir -p "$out_dir"

# Start a static server for pages/ unless one is already listening.
if ! curl -s -o /dev/null "http://127.0.0.1:$port/"; then
  (cd "$pages" && python -I -m http.server "$port" --bind 127.0.0.1 >/dev/null 2>&1 &)
  for _ in 1 2 3 4 5 6 7 8 9 10; do curl -s -o /dev/null "http://127.0.0.1:$port/" && break; sleep 0.3; done
fi

edge="${EDGE:-/c/Program Files (x86)/Microsoft/Edge/Application/msedge.exe}"
win_out="$(cygpath -m "$out_dir/$name.png" 2>/dev/null || echo "$out_dir/$name.png")"
profile="$(cygpath -m "${TEMP:-/tmp}/kit-edge-profile" 2>/dev/null || echo /tmp/kit-edge-profile)"
url="http://127.0.0.1:$port/$board${query:+?$query}"
if [ "$h" = "auto" ]; then
  log="$out_dir/$name.console.txt"
  h="$("$edge" --headless=new --disable-gpu --hide-scrollbars --force-device-scale-factor=1     --user-data-dir="$profile" --window-size="$w,900" --virtual-time-budget=6000 --enable-logging=stderr --v=0     --dump-dom "$url" 2>"$log" | grep -o 'data-kit-height="[0-9]*"' | head -1 | grep -o '[0-9]*' || true)"
  grep -h "CONSOLE" "$log" | grep -v "chrome-extension://" | sed 's/^.*CONSOLE[^]]*] /console: /' >&2 || true
  [ -n "$h" ] || { echo "no data-kit-height from $board (script error?)" >&2; exit 1; }
  echo "height $h"
fi
"$edge" --headless=new --disable-gpu --hide-scrollbars --force-device-scale-factor=1 \
  --user-data-dir="$profile" --window-size="$w,$h" --virtual-time-budget=6000 \
  --screenshot="$win_out" "$url" 2>&1 | grep -o "written to file.*" || {
  echo "render failed: $board" >&2; exit 1; }
