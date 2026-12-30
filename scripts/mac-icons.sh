#!/bin/sh
# Draws the icons of the macOS app from packaging/icons/envelope.svg, for when that changes: the app's own, on the grid
# that Apple gives them (macOS puts one that keeps to something else on a grey plate), and the one in the menu bar, of
# which the system only takes the shape. Needs rsvg-convert, and bun for Tauri's tool.
#
#   scripts/mac-icons.sh
set -eu
cd "$(dirname "$0")/.."
made=$(mktemp -d)
trap 'rm -rf "$made"' EXIT

# What lies on the blue square, which is 880 wide in the drawing and 824 on Apple's grid. The square comes from here,
# with corners as Apple rounds them, and with its shadow.
inner=$(grep -v '^<svg\|^</svg>\|width="880"' packaging/icons/envelope.svg)
blue=$(sed -n 's/.*width="880".* fill="\(#[0-9a-f]*\)".*/\1/p' packaging/icons/envelope.svg)
[ -n "$blue" ] || { echo "the blue square is not where it was in the drawing" >&2; exit 1; }
cat >"$made/app.svg" <<EOF
<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">
  <filter id="shadow" x="-20%" y="-20%" width="140%" height="140%">
    <feGaussianBlur in="SourceAlpha" stdDeviation="14"/><feOffset dy="12"/>
    <feComponentTransfer><feFuncA type="linear" slope="0.3"/></feComponentTransfer>
    <feMerge><feMergeNode/><feMergeNode in="SourceGraphic"/></feMerge>
  </filter>
  <rect x="100" y="100" width="824" height="824" rx="186" fill="$blue" filter="url(#shadow)"/>
  <g transform="translate(512 512) scale(.93636) translate(-512 -512)">$inner</g>
</svg>
EOF
rsvg-convert -w 1024 -h 1024 "$made/app.svg" -o "$made/app.png"
bunx tauri icon "$made/app.png" --output "$made/all" >/dev/null 2>&1
cp "$made/all/icon.icns" src-tauri/icons/icon.icns

# The envelope alone, with the flap cut out: 18 points high, for screens with two dots to a point.
cat >"$made/menu-bar.svg" <<'EOF'
<svg xmlns="http://www.w3.org/2000/svg" width="36" height="36" viewBox="0 0 36 36">
  <mask id="flap">
    <rect width="36" height="36" fill="#fff"/>
    <path d="M4.6 10.6 L18 21 L31.4 10.6" fill="none" stroke="#000" stroke-width="2.7" stroke-linecap="round" stroke-linejoin="round"/>
  </mask>
  <rect x="2" y="7" width="32" height="22" rx="5" mask="url(#flap)"/>
</svg>
EOF
rsvg-convert "$made/menu-bar.svg" -o src-tauri/icons/menu-bar.png
