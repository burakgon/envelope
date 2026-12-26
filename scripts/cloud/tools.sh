#!/usr/bin/env bash
# Fetches the tools a release needs, at the versions below and nowhere but in
# target/cloud/tools (or $ENVELOPE_TOOLS). Prints that directory.
#
#   scripts/cloud/tools.sh [zig] [cargo-zigbuild] [tofu] [shellcheck]
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
TOOLS=${ENVELOPE_TOOLS:-$ROOT/target/cloud/tools}

[[ $(uname -sm) == "Linux x86_64" ]] || {
  echo "tools.sh knows the downloads for Linux on x86-64 only; put zig, cargo-zigbuild and tofu on the PATH" >&2
  exit 1
}

# get <name-version> <sha256> <address>: unpacks into $TOOLS/<name-version>.
get() {
  local dir=$TOOLS/$1 new
  [[ -d $dir ]] && return
  mkdir -p "$TOOLS"
  new=$(mktemp -d "$TOOLS/.new-XXXXXX")
  curl --fail --silent --show-error --location --output "$new/download" "$3"
  echo "$2  $new/download" | sha256sum --check --quiet
  mkdir "$new/files"
  case $3 in
  *.zip) unzip -q "$new/download" -d "$new/files" ;;
  *) tar -xf "$new/download" -C "$new/files" --strip-components=1 ;;
  esac
  mv "$new/files" "$dir"
  rm -rf "$new"
}

for tool in "${@:-zig}"; do
  case $tool in
  zig)
    get zig-0.17.1 3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a \
      https://ziglang.org/download/0.17.1/zig-x86_64-linux-0.17.1.tar.xz
    ln -sfn zig-0.17.1/zig "$TOOLS/zig"
    ;;
  cargo-zigbuild)
    get cargo-zigbuild-0.25.1 20a4b392889ff06823585df5df214db0ba10d083763efe2aa52f097f3fbb6715 \
      https://github.com/rust-cross/cargo-zigbuild/releases/download/v0.25.1/cargo-zigbuild-x86_64-unknown-linux-musl.tar.xz
    ln -sfn cargo-zigbuild-0.25.1/cargo-zigbuild "$TOOLS/cargo-zigbuild"
    ;;
  tofu)
    get tofu-1.13.13 fd5382d25a14f19fd03c6190407bd1e940492b81cbf72c00a6d0743a0eba7068 \
      https://github.com/opentofu/opentofu/releases/download/v1.13.13/tofu_1.13.13_linux_amd64.zip
    ln -sfn tofu-1.13.13/tofu "$TOOLS/tofu"
    ;;
  shellcheck)
    get shellcheck-0.12.0 28827970d4166f58329182a0593f506ea54b40e34f18414ff43392baff9dc754 \
      https://github.com/koalaman/shellcheck/releases/download/v0.12.0/shellcheck-v0.12.0.linux.x86_64.tar.xz
    ln -sfn shellcheck-0.12.0/shellcheck "$TOOLS/shellcheck"
    ;;
  *)
    echo "tools.sh: no $tool" >&2
    exit 2
    ;;
  esac
done
echo "$TOOLS"
