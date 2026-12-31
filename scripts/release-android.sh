#!/usr/bin/env bash
# What a release has for Android, from the app that `bun tauri android build --apk --target aarch64 armv7` made:
#   Envelope-Android.apk   the app, for every phone; the same name in every release, so that links to the latest last
#   android.json           size and signature of that, and the oldest Android it runs on: `android` in latest.json
#
# Usage: scripts/release-android.sh OUT [APK], with
#   ENVELOPE_ANDROID_KEY, ENVELOPE_ANDROID_KEY_PASSWORD   whoever Android knows Envelope by, as base64 of a .p12
#   TAURI_SIGNING_PRIVATE_KEY and its _PASSWORD           the key that Envelopes know new ones by
#   ANDROID_HOME                                          where Android's tools are
# TRY=yes takes any key: nobody who has Envelope could put a file signed with that in its place.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?where to}
apk=${2:-src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release-unsigned.apk}
name=Envelope-Android.apk
for one in ENVELOPE_ANDROID_KEY ENVELOPE_ANDROID_KEY_PASSWORD TAURI_SIGNING_PRIVATE_KEY ANDROID_HOME; do
  [ -n "${!one:-}" ] || { echo "$one is missing" >&2; exit 1; }
done
tools=$(find "$ANDROID_HOME/build-tools" -mindepth 1 -maxdepth 1 | sort -V | tail -1)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$out"

# ----- who signs -----
tr -d '[:space:]' <<<"$ENVELOPE_ANDROID_KEY" | base64 --decode >"$work/key.p12"
"$tools/apksigner" sign --ks "$work/key.p12" --ks-type pkcs12 --ks-key-alias envelope --ks-pass env:ENVELOPE_ANDROID_KEY_PASSWORD \
  --v3-signing-enabled true --v4-signing-enabled false --out "$out/$name" "$apk"
rm "$work/key.p12"
# Android takes a newer Envelope only from whoever signed the one it has. Signed by anybody else, none could go on.
"$tools/apksigner" verify --print-certs "$out/$name" | tee "$work/who"
who=$(sed -n 's/.*certificate SHA-256 digest: //p' "$work/who" | sort -u)
known=$(grep -v '^#' packaging/android/signed-by.txt)
[ "$who" = "$known" ] || [ "${TRY:-}" = yes ] || { echo "::error::This isn't the key that Envelope is signed with." >&2; exit 1; }

# ----- what is in it -----
said() { "$tools/aapt2" dump badging "$out/$name" | sed -n "s/.*$1'\([^']*\)'.*/\1/p" | head -1; }
version=$(jq -r .version src-tauri/tauri.conf.json)
[ "$(said versionName=)" = "$version" ] || { echo "::error::This is version $(said versionName=), and not $version." >&2; exit 1; }
"$tools/aapt2" dump badging "$out/$name" | grep -E '^(package|minSdkVersion|targetSdkVersion|native-code)'

# ----- for an Envelope that replaces itself -----
# The version is part of what is signed: nobody can pass an old Envelope off as a new one.
bun tauri signer sign --app-version "$version" "$out/$name" >/dev/null
base64 --decode "$out/$name.sig" | jq -Rs --argjson size "$(stat -c %s "$out/$name")" --arg needs "$(said minSdkVersion:)" \
  '{ size: $size, signature: ., needs: $needs }' >"$out/android.json"
rm "$out/$name.sig"
ls -l "$out"
