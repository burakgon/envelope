#!/usr/bin/env bash
# Envelope for iPhones and iPads. Needs a Mac with the newest Xcode.
#
#   scripts/release-ios.sh OUT            OUT/Envelope.ipa, for the devices that are registered with the team
#   scripts/release-ios.sh OUT --store    hands it to App Store Connect; TestFlight has it once Apple has looked through it.
#                                         The app has to be there already: Apple lets nobody but a person make it.
#
#   APPLE_DEVELOPMENT_TEAM                          whose app it is
#   APP_STORE_CONNECT_KEY, APP_STORE_CONNECT_ISSUER the key file AuthKey_<id>.p8 and its issuer, where Xcode isn't signed in
#   APPLE_DEVELOPMENT_P12                           an "Apple Development" identity, its password in the file of that name with
#                                                   .password added, where the keychain has none or is locked, as over SSH.
#                                                   It goes into a keychain of its own, which is gone again afterwards.
#   BUILD                                           counts what App Store Connect gets of one version. 1, unless said
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?where to}
way=${2:-}
[ "$(uname)" = Darwin ] || { echo "iPhone apps are only built on a Mac." >&2; exit 1; }
[ -n "${APPLE_DEVELOPMENT_TEAM:-}" ] || { echo "APPLE_DEVELOPMENT_TEAM is missing" >&2; exit 1; }
version=$(plutil -extract version raw src-tauri/tauri.conf.json)
work=$(mktemp -d)
mkdir -p "$out"

# ----- who signs -----
searched=()
while IFS= read -r one; do searched+=("$one"); done < <(security list-keychains -d user | sed -e 's/^ *"//' -e 's/"$//')
ends() {
  if [ -e "$work/release.keychain-db" ]; then
    security list-keychains -d user -s "${searched[@]}"
    security delete-keychain "$work/release.keychain-db" 2>/dev/null || true
  fi
  rm -rf "$work"
}
trap ends EXIT
if [ -n "${APPLE_DEVELOPMENT_P12:-}" ]; then
  password=$(openssl rand -hex 16)
  security create-keychain -p "$password" "$work/release.keychain-db"
  security set-keychain-settings -lut 7200 "$work/release.keychain-db"
  security unlock-keychain -p "$password" "$work/release.keychain-db"
  security import "$APPLE_DEVELOPMENT_P12" -k "$work/release.keychain-db" -f pkcs12 -P "$(cat "$APPLE_DEVELOPMENT_P12.password")" -T /usr/bin/codesign >/dev/null
  # Or it would ask somebody at the screen.
  security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$work/release.keychain-db" >/dev/null
  security list-keychains -d user -s "$work/release.keychain-db" "${searched[@]}"
fi
asks=()
if [ -n "${APP_STORE_CONNECT_KEY:-}" ]; then
  key=$(cd "$(dirname "$APP_STORE_CONNECT_KEY")" && pwd)/$(basename "$APP_STORE_CONNECT_KEY")
  id=$(basename "$key" .p8)
  export APPLE_API_KEY=${id#AuthKey_} APPLE_API_KEY_PATH=$key APPLE_API_ISSUER=${APP_STORE_CONNECT_ISSUER:?is missing}
  asks=(-authenticationKeyPath "$key" -authenticationKeyID "$APPLE_API_KEY" -authenticationKeyIssuerID "$APPLE_API_ISSUER")
fi

# ----- the app -----
# Whoever signs has a part in the name of the keychain that Envelope shares with what opens its notifications. It stands in Xcode's
# settings, where only the app itself gets it from Tauri.
echo "DEVELOPMENT_TEAM = $APPLE_DEVELOPMENT_TEAM" >src-tauri/gen/apple/team.xcconfig
# Without it the Rust half doesn't find the Swift half since Xcode 27.
rustup component add llvm-tools
bun tauri ios build --archive-only --ci --config "{\"bundle\":{\"iOS\":{\"bundleVersion\":\"${BUILD:-1}\"}}}"
archive=$(find src-tauri/gen/apple/build -maxdepth 1 -name '*.xcarchive' | head -1)
# With a key of App Store Connect Tauri leaves the archive unsigned. What the app may do stands in its signature, and Xcode only
# hands on what is there: without this, Apple would tell it of nothing, and it would open nothing.
if [ ${#asks[@]} -gt 0 ]; then
  who=$(security find-identity -v -p codesigning | awk '/Apple Development/ && !n++ { print $2 }')
  [ -n "$who" ] || { echo "There is no \"Apple Development\" identity to sign with." >&2; exit 1; }
  signs() {
    sed "s/\$(DEVELOPMENT_TEAM)/$APPLE_DEVELOPMENT_TEAM/" "$2" >"$work/may.plist"
    codesign --force --sign "$who" --entitlements "$work/may.plist" --generate-entitlement-der "$archive/Products/Applications/$1"
  }
  signs Envelope.app/PlugIns/Notices.appex src-tauri/gen/apple/Notices/Notices.entitlements
  signs Envelope.app src-tauri/gen/apple/envelope_iOS/envelope_iOS.entitlements
fi

# ----- for whom -----
if [ "$way" = --store ]; then method=app-store-connect to=upload; else method=release-testing to=export; fi
cat >"$work/how.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>method</key><string>$method</string>
	<key>destination</key><string>$to</string>
	<key>signingStyle</key><string>automatic</string>
	<key>teamID</key><string>$APPLE_DEVELOPMENT_TEAM</string>
	<key>manageAppVersionAndBuildNumber</key><true/>
	<key>thinning</key><string>&lt;none&gt;</string>
	<key>uploadSymbols</key><true/>
</dict>
</plist>
PLIST
xcodebuild -exportArchive -archivePath "$archive" -exportOptionsPlist "$work/how.plist" -exportPath "$work/out" -allowProvisioningUpdates "${asks[@]}"
if [ "$way" = --store ]; then
  echo "App Store Connect has Envelope $version (${BUILD:-1})."
  exit
fi

# ----- what is in it -----
mv "$work"/out/*.ipa "$out/Envelope.ipa"
unzip -q "$out/Envelope.ipa" -d "$work/in"
app=$(find "$work/in/Payload" -maxdepth 1 -name '*.app')
codesign --verify --deep --strict "$app"
said() { plutil -extract "$1" raw "$app/Info.plist"; }
[ "$(said CFBundleShortVersionString)" = "$version" ] || { echo "This is version $(said CFBundleShortVersionString), and not $version." >&2; exit 1; }
# Without them an iPhone is told of nothing while Envelope is closed, or not in words.
notices=$app/PlugIns/Notices.appex
[ -e "$notices" ] || { echo "The part that opens notifications is missing." >&2; exit 1; }
for one in CFBundleShortVersionString CFBundleVersion EnvelopeNotices; do
  [ "$(plutil -extract $one raw "$notices/Info.plist")" = "$(said $one)" ] || { echo "$one is another one in the part that opens notifications." >&2; exit 1; }
done
[[ "$(said EnvelopeNotices)" == "$APPLE_DEVELOPMENT_TEAM".* ]] || { echo "The shared keychain is not the team's: $(said EnvelopeNotices)" >&2; exit 1; }
for one in "$app" "$notices"; do
  codesign -d --entitlements - --xml "$one" 2>/dev/null >"$work/may.plist"
  grep -q "$(said EnvelopeNotices)" "$work/may.plist" || { echo "$(basename "$one") may not read the shared keychain." >&2; exit 1; }
done
codesign -d --entitlements - --xml "$app" 2>/dev/null | grep -q aps-environment || { echo "Apple would tell this app of nothing." >&2; exit 1; }
[ -e "$app/PrivacyInfo.xcprivacy" ] || { echo "What Envelope tells Apple about privacy is missing." >&2; exit 1; }
echo "Envelope $version ($(said CFBundleVersion)) for iOS $(said MinimumOSVersion) and later, $(du -h "$out/Envelope.ipa" | cut -f1 | tr -d ' ')"
