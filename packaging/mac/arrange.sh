#!/usr/bin/env bash
# How the Finder shows the disk image of a release: what it is to be is said to the Finder here, once, and what the
# Finder keeps of it is in DS_Store, which scripts/release-mac.sh puts into every image. Run it again after a change
# of the picture's size or name, or of the places below.
# Usage, on a Mac: packaging/mac/arrange.sh Envelope.app
set -euo pipefail
app=$(cd "${1:?which app}" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'hdiutil detach -quiet -force /Volumes/Envelope 2>/dev/null || true; rm -rf "$work"' EXIT
mkdir -p "$work/image/.background"
ditto "$app" "$work/image/Envelope.app"
cp "$here/background.tiff" "$work/image/.background/"
ln -s /Applications "$work/image/Applications"
hdiutil create -quiet -volname Envelope -srcfolder "$work/image" -fs HFS+ -format UDRW "$work/image.dmg"
hdiutil attach -quiet -noautoopen "$work/image.dmg"
sleep 2
osascript <<'SAYS'
tell application "Finder"
  tell disk "Envelope"
    open
    delay 1
    set current view of container window to icon view
    set toolbar visible of container window to false
    set statusbar visible of container window to false
    -- The picture, and the title above it.
    set bounds of container window to {240, 140, 880, 568}
    set how to icon view options of container window
    set arrangement of how to not arranged
    set icon size of how to 128
    set text size of how to 13
    set background picture of how to file ".background:background.tiff"
    set position of item "Envelope.app" of container window to {160, 172}
    set position of item "Applications" of container window to {480, 172}
    update without registering applications
    delay 2
    close
    delay 1
  end tell
end tell
SAYS
sync
sleep 2
cp /Volumes/Envelope/.DS_Store "$here/DS_Store"
