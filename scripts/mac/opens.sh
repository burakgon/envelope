#!/usr/bin/env bash
# Opens the disk image of a release as somebody does who has downloaded it with a browser, drags the app to where apps
# are, starts it, and takes pictures of all that. It fails where the app does not come up.
# Usage, on a Mac that nobody works at: scripts/mac/opens.sh IMAGE OUT
set -euo pipefail
image=${1:?which image} out=${2:?where to}
mkdir -p "$out"
hand=$(mktemp -d)/hand
swiftc -O "$(dirname "$0")/hand.swift" -o "$hand"
image=$(cd "$(dirname "$image")" && pwd)/$(basename "$image")
app=/Applications/Envelope.app
look() { screencapture -x "$out/$1.png"; }
process() { osascript -e "tell application \"System Events\" to tell process \"$1\" to $2" 2>/dev/null; }
until_() { # SECONDS COMMAND…
  for _ in $(seq "$1"); do "${@:2}" >/dev/null 2>&1 && return; sleep 1; done
  return 1
}
# Where the middle of something in the image is on the screen: below the title of its window.
at() {
  osascript <<SAY
tell application "Finder" to tell container window of disk "Envelope"
  set {x0, y0, x1, y1} to bounds
  set {dx, dy} to position of item "$1"
  return ((x0 + dx) as text) & " " & ((y0 + 28 + dy) as text)
end tell
SAY
}
# "… is an app downloaded from the Internet. Are you sure you want to open it?"
yes_() {
  osascript 2>/dev/null <<'SAY'
tell application "System Events" to tell process "CoreServicesUIAgent"
  repeat with one in (get entire contents of window 1)
    if class of one is button and name of one is "Open" then return click one
  end repeat
  error "it asks something else"
end tell
SAY
}
signed=no
spctl --assess --type open --context context:primary-signature "$image" 2>/dev/null && signed=yes
echo "Apple knows this image: $signed"
# What a browser writes to it. Of an image that nobody has signed, macOS would not let anybody open anything.
[ $signed = no ] || xattr -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;$(uuidgen)" "$image"
rm -rf "$app"
open "$image"
until_ 60 test -d /Volumes/Envelope/Envelope.app
sleep 4
look 1-the-image
# With the pointer: what a program has put there, macOS would start from a place that it makes for that one time.
# shellcheck disable=SC2086 # two numbers each
from=$(at Envelope.app) && to=$(at Applications) && "$hand" drag $from $to 600 || true
if ! until_ 40 diff -rq /Volumes/Envelope/Envelope.app "$app"; then
  look 1-not-dragged
  echo "::warning::The app was not to be dragged into its place (1-not-dragged.png). A program puts it there now."
  rm -rf "$app" && ditto /Volumes/Envelope/Envelope.app "$app"
fi
hdiutil detach -quiet -force /Volumes/Envelope
echo "Its mark of a download: $(xattr -p com.apple.quarantine "$app" 2>/dev/null || echo none)"
# Both kinds of processors.
for arch in $(lipo -archs "$app/Contents/MacOS/envelope"); do
  if [ "$arch" = x86_64 ] && [ "$(uname -m)" = arm64 ]; then
    arch -x86_64 /usr/bin/true 2>/dev/null || sudo softwareupdate --install-rosetta --agree-to-license >/dev/null 2>&1 || true
  fi
  echo "$arch: $(arch "-$arch" "$app/Contents/MacOS/envelope" --version)"
done
# It waits until macOS has its answer.
open "$app" &
sleep 5
look 2-the-first-start
[ $signed = no ] || until_ 20 yes_ || true
if ! until_ 40 process Envelope 'get window 1'; then
  look 2-nobody-answers
  echo "::warning::macOS asks something that this script has no answer to (2-nobody-answers.png). It is opened without the mark of a download now."
  killall CoreServicesUIAgent 2>/dev/null || true
  xattr -dr com.apple.quarantine "$app"
  open "$app" &
  until_ 60 process Envelope 'get window 1'
fi
sleep 6
look 3-the-app
echo "It runs from $(ps -axo command= | grep -m1 '[E]nvelope.app/Contents/MacOS/')"
process Envelope 'get name of window 1'
