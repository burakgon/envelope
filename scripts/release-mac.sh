#!/usr/bin/env bash
# What a release has for macOS, from the app that `bun tauri bundle` made:
#   Envelope-macOS.dmg          for people: opened, it shows the app beside the folder that it goes to
#   Envelope-macOS.app.tar.gz   for an Envelope that replaces itself
#   macos.json                  size and signature of that, and the oldest macOS it runs on: `macos` in latest.json
# Both files keep their names in every release, so that links to the latest last.
#
# Usage, on a Mac: scripts/release-mac.sh APP OUT, with
#   APPLE_CERTIFICATE, APPLE_CERTIFICATE_PASSWORD, APPLE_SIGNING_IDENTITY   a Developer ID, as base64 of a .p12
#   APPLE_ID, APPLE_PASSWORD, APPLE_TEAM_ID                                 who asks Apple to look at it ("notarize")
#   TAURI_SIGNING_PRIVATE_KEY and its _PASSWORD                             the key that Envelopes know new ones by
# RELEASE=yes says that all of them have to be there. Without them the files are made all the same, for trying: macOS
# then opens the app on the computer it was made on and nowhere else, and no Envelope takes it.
set -euo pipefail
cd "$(dirname "$0")/.."
app=${1:?which app} out=${2:?where to}
name=Envelope-macOS
if [ "${RELEASE:-}" = yes ]; then
  for one in APPLE_CERTIFICATE APPLE_CERTIFICATE_PASSWORD APPLE_SIGNING_IDENTITY APPLE_ID APPLE_PASSWORD APPLE_TEAM_ID TAURI_SIGNING_PRIVATE_KEY; do
    [ -n "${!one:-}" ] || { echo "$one is missing" >&2; exit 1; }
  done
fi
# From macOS 26 on the icon goes with light and dark. The bundler only says so where it could not make that one.
[ -f "$app/Contents/Resources/Assets.car" ] || { echo "The icon for macOS 26 is missing: that takes Xcode 26." >&2; exit 1; }
work=$(mktemp -d)
keychain=$work/signing.keychain-db
before=$(security list-keychains -d user | tr -d '" ')
# shellcheck disable=SC2086 # one word for each
trap 'security list-keychains -d user -s $before; security delete-keychain "$keychain" 2>/dev/null || true; rm -rf "$work"' EXIT
# Apple's servers, and disk images on them, sometimes need a second try.
again() {
  for wait in 5 20 60; do
    "$@" && return
    sleep "$wait"
  done
  "$@"
}

# ----- who signs -----
if [ -n "${APPLE_CERTIFICATE:-}" ]; then
  password=$(openssl rand -hex 20)
  tr -d '[:space:]' <<<"$APPLE_CERTIFICATE" | base64 --decode >"$work/id.p12"
  # Said in time: with an expired one nothing new can be signed, while what is signed stays good.
  leaf=$(/usr/bin/openssl pkcs12 -in "$work/id.p12" -nokeys -clcerts -passin env:APPLE_CERTIFICATE_PASSWORD 2>/dev/null || true)
  if [ -n "$leaf" ]; then
    until=$(openssl x509 -noout -enddate <<<"$leaf" | cut -d= -f2)
    openssl x509 -noout -checkend 0 <<<"$leaf" >/dev/null || { echo "::error::The certificate has expired on $until." >&2; exit 1; }
    openssl x509 -noout -checkend 5184000 <<<"$leaf" >/dev/null || echo "::warning::The certificate expires on $until."
  fi
  security create-keychain -p "$password" "$keychain"
  security set-keychain-settings -lut 21600 "$keychain"
  security unlock-keychain -p "$password" "$keychain"
  security import "$work/id.p12" -k "$keychain" -f pkcs12 -P "$APPLE_CERTIFICATE_PASSWORD" -T /usr/bin/codesign >/dev/null
  security set-key-partition-list -S apple-tool:,apple: -s -k "$password" "$keychain" >/dev/null
  # shellcheck disable=SC2086
  security list-keychains -d user -s "$keychain" $before
  rm "$work/id.p12"
  sign=(codesign --force --sign "$APPLE_SIGNING_IDENTITY" --keychain "$keychain")
  # Only Apple's certificates get the time from Apple.
  [ -z "${APPLE_ID:-}" ] || sign+=(--timestamp)
else
  echo "Nobody signs this: it is only for trying."
  sign=(codesign --force --sign -)
fi
notarize() { # FILE
  [ -n "${APPLE_ID:-}" ] || return 0
  local who=(--apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" --team-id "$APPLE_TEAM_ID") said id='' wait
  for wait in 5 20 60 0; do
    said=$(xcrun notarytool submit "$1" "${who[@]}" --wait --timeout 40m --output-format json) || true
    # With a number there is an answer, whichever. Without one Apple could not be asked.
    id=$(jq -rs 'last | .id // empty' <<<"$said" 2>/dev/null) || id=''
    [ -z "$id" ] || break
    echo "Apple does not answer: $said" >&2
    sleep "$wait"
  done
  if [ "$(jq -rs 'last | .status' <<<"$said" 2>/dev/null)" != Accepted ]; then
    echo "::error::Apple does not take $(basename "$1"): $said" >&2
    [ -z "$id" ] || xcrun notarytool log "$id" "${who[@]}" >&2 || true
    exit 1
  fi
  echo "Apple has looked at $(basename "$1"): $id"
}
staple() { [ -z "${APPLE_ID:-}" ] || { again xcrun stapler staple -q "$1" && xcrun stapler validate -q "$1"; }; }

# ----- the app -----
rm -rf "$out" && mkdir -p "$out"
ditto "$app" "$work/Envelope.app"
app=$work/Envelope.app
[ "$(lipo -archs "$app/Contents/MacOS/envelope" | wc -w)" -eq 2 ] || echo "::warning::This app is for one kind of processor only."
again "${sign[@]}" --options runtime "$app"
codesign --verify --strict --verbose=2 "$app"
ditto -c -k --keepParent "$app" "$work/app.zip"
notarize "$work/app.zip"
staple "$app"

# ----- for an Envelope that replaces itself -----
version=$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")
# Without what macOS keeps beside files, which would lie in it as files of their own.
COPYFILE_DISABLE=1 tar -czf "$out/$name.app.tar.gz" -C "$work" Envelope.app
if [ -n "${TAURI_SIGNING_PRIVATE_KEY:-}" ]; then
  # The version is part of what is signed: nobody can pass an old Envelope off as a new one.
  bun tauri signer sign --app-version "$version" "$out/$name.app.tar.gz" >/dev/null
  base64 --decode -i "$out/$name.app.tar.gz.sig" | jq -Rs --argjson size "$(stat -f %z "$out/$name.app.tar.gz")" \
    --arg needs "$(plutil -extract LSMinimumSystemVersion raw "$app/Contents/Info.plist")" \
    '{ size: $size, signature: ., needs: $needs }' >"$out/macos.json"
  rm "$out/$name.app.tar.gz.sig"
fi

# ----- for people -----
mkdir -p "$work/image/.background"
ditto "$app" "$work/image/Envelope.app"
ln -s /Applications "$work/image/Applications"
# How the Finder shows it (packaging/mac/arrange.sh).
cp packaging/mac/background.tiff "$work/image/.background/"
cp packaging/mac/DS_Store "$work/image/.DS_Store"
again hdiutil create -quiet -ov -volname Envelope -srcfolder "$work/image" -fs HFS+ -format UDZO "$out/$name.dmg"
again "${sign[@]}" "$out/$name.dmg"
notarize "$out/$name.dmg"
staple "$out/$name.dmg"
if [ -n "${APPLE_ID:-}" ]; then
  # As a Mac sees it that has just downloaded it.
  spctl --assess --type execute --verbose=2 "$app"
  spctl --assess --type open --context context:primary-signature --verbose=2 "$out/$name.dmg"
fi
ls -l "$out"
