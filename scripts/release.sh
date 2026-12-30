#!/usr/bin/env bash
# What a release consists of, from the AppImage that `bun tauri build` made:
#   Envelope-x86_64.AppImage   the app; the same name in every release, so that links to the latest last
#   latest.json                version, size and signature, by which an Envelope replaces itself; what macOS needs comes
#                              into it from scripts/release-mac.sh (.github/workflows/release.yml)
# Usage: scripts/release.sh OUT, with TAURI_SIGNING_PRIVATE_KEY and its _PASSWORD set.
# The public half of that key is in src-tauri/src/updates.rs.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?where to}
version=$(jq -r .version src-tauri/tauri.conf.json)
name=Envelope-x86_64.AppImage
mkdir -p "$out"
cp "${CARGO_TARGET_DIR:-target}/release/bundle/appimage/Envelope_${version}_amd64.AppImage" "$out/$name"
# The version is part of what is signed: nobody can pass an old Envelope off as a new one.
bun tauri signer sign --app-version "$version" "$out/$name" > /dev/null
base64 -d "$out/$name.sig" | jq -Rs --arg version "$version" --argjson size "$(stat -c %s "$out/$name")" \
  '{ version: $version, size: $size, signature: . }' > "$out/latest.json"
rm "$out/$name.sig"
ls -l "$out"
