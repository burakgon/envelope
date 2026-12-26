#!/usr/bin/env bash
# Builds a release of Envelope Cloud for its machines (arm64, Amazon Linux 2023)
# on any x86-64 Linux: target/cloud/envelope-<version>-arm64.tar.gz.
#
#   scripts/cloud/build.sh            what is in the working tree now
#   scripts/cloud/build.sh --freeze   only copies that, to target/cloud/tree
#   scripts/cloud/build.sh --frozen   builds what was copied before
#
# It always builds from the copy: editing goes on meanwhile, and the version
# names what is in the package. The last two are for testing the copy first, so
# that what was tested is what goes live.
#
# ENVELOPE_TARGET_CPU  what the code may use. By default neoverse-n1, the first
#   Graviton with atomics worth having: such a release runs on every type since
#   t4g, which is what is left to go back to when a zone has no t9g. Code that
#   gains from newer cores (AES, SHA-2, SHA-512) finds out by itself. Graviton5
#   is neoverse-v3.
# ENVELOPE_SERVER  a server that is built already, on arm64 with the machines'
#   own system (infra/README.md, "Deploying"), instead of building one. The
#   version then ends in what it is, because nothing says that it comes from the
#   files of the copy.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OUT=$ROOT/target/cloud
TREE=$OUT/tree
TARGET=aarch64-unknown-linux-gnu
GLIBC=2.34 # Amazon Linux 2023's
CPU=${ENVELOPE_TARGET_CPU:-neoverse-n1}
# SQLCipher locks each piece of memory that ever holds a key or a page, and that
# makes nine of ten memory maps of an open mailbox, of which a process has only
# so many. It is against swapping, which the machines cannot do
# (infra/machine/units/envelope-server.service).
SQLCIPHER=-DOMIT_MEMLOCK
CLOUDFLARED=2026.12.2
CLOUDFLARED_SHA256=4dcab96c353485a9b7f3919c2762f2875560553469460c821a696b6f16e2d947

trap 'echo "build.sh: stopped at line $LINENO" >&2' ERR

case $* in
'' | --freeze | --frozen) ;;
*)
  sed -n '2,12s/^# \{0,1\}//p' "$0" >&2
  exit 2
  ;;
esac
server=${ENVELOPE_SERVER:+$(realpath --canonicalize-existing "$ENVELOPE_SERVER")}
CARGO_TARGET_DIR=$(realpath --canonicalize-missing "${CARGO_TARGET_DIR:-$ROOT/target}")
export CARGO_TARGET_DIR
cd "$ROOT"
repository=$(git rev-parse --absolute-git-dir)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Copies what git knows and what is new, as it is now.
freeze() {
  mkdir "$work/tree"
  # Git still lists what was deleted since.
  LC_ALL=C comm --zero-terminated -23 \
    <(git ls-files --cached --others --exclude-standard -z | LC_ALL=C sort --zero-terminated --unique) \
    <(git ls-files --deleted -z | LC_ALL=C sort --zero-terminated --unique) |
    tar --create --null --files-from=- | tar --extract --directory="$work/tree"
  mkdir -p "$TREE"
  # By content, and with the time of now where that is another: cargo goes by
  # times, and would take a file that is older than its last build for built.
  rsync --recursive --links --perms --checksum --delete --exclude=/node_modules "$work/tree/" "$TREE/"
}

# The commit, and when the copy is not exactly that, what it is: so no two are
# mistaken for each other.
version() {
  local version
  version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "$TREE/Cargo.toml")-$(git rev-parse --short=10 HEAD)
  (
    cd "$TREE"
    export GIT_DIR=$repository GIT_WORK_TREE=$TREE GIT_INDEX_FILE=$work/index
    git read-tree HEAD
    if [[ -n $(git status --porcelain --untracked-files=all) ]]; then
      version+=-$(git ls-files --cached --others --exclude-standard -z | LC_ALL=C sort --zero-terminated --unique |
        while IFS= read -r -d '' file; do [[ ! -e $file && ! -L $file ]] || printf '%s\0' "$file"; done |
        xargs --null sha256sum | sha256sum | cut -c1-10)
    fi
    echo "$version${server:+-server.$(sha256sum "$server" | cut -c1-8)}"
  )
}

# What the machines could not run is noticed here, not there.
check() {
  local needs library
  [[ $(readelf --file-header "$1") == *AArch64* ]] || {
    echo "build.sh: $1 is not a program for arm64" >&2
    return 1
  }
  needs=$(readelf --version-info "$1" | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -n 1)
  [[ $(printf '%s\n' "$needs" "GLIBC_$GLIBC" | sort -V | tail -n 1) == "GLIBC_$GLIBC" ]] || {
    echo "build.sh: the server needs $needs, the machines have $GLIBC" >&2
    return 1
  }
  # Built elsewhere, only this tells whether it was built as below.
  [[ $(readelf --dyn-syms --wide "$1") != *" UND mlock"* ]] || {
    echo "build.sh: the server was built without LIBSQLITE3_FLAGS=$SQLCIPHER" >&2
    return 1
  }
  # It brings its libraries along. One of the system in their place could be
  # missing on the machines, or be there and be another: SQLite without
  # encryption, for one.
  for library in $(readelf --dynamic "$1" | sed -n 's/.*(NEEDED).*\[\(.*\)\]$/\1/p'); do
    case $library in
    libc.so.6 | libm.so.6 | libgcc_s.so.1 | ld-linux-aarch64.so.1) ;;
    *)
      echo "build.sh: the server was built to use the system's $library instead of its own" >&2
      return 1
      ;;
    esac
  done
}

[[ -z $server ]] || check "$server"
[[ $* == --frozen ]] || freeze
[[ -f $TREE/Cargo.toml ]] || {
  echo "build.sh: nothing was copied yet, --freeze does that" >&2
  exit 1
}
version=$(version)
echo "== $version, from $TREE"
[[ $* != --freeze ]] || exit 0
cd "$TREE"

# Beside the server, which takes longer.
echo "== web app"
(bun install --frozen-lockfile && bun run build:web --outDir "$OUT/web" --emptyOutDir) >"$work/web.log" 2>&1 &
web=$!

if [[ -n $server ]]; then
  echo "== server, built already: $server, of $(date --reference="$server" '+%F %T')"
else
  echo "== server, for $CPU"
  tools=$("$ROOT/scripts/cloud/tools.sh" zig cargo-zigbuild)
  export PATH=$tools:$PATH CARGO_ZIGBUILD_ZIG_PATH=$tools/zig
  rustup target add "$TARGET" >/dev/null 2>&1 || true
  # Names of functions stay in, for the backtrace of a panic.
  CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C target-cpu=$CPU" \
    CARGO_PROFILE_RELEASE_STRIP=none LIBSQLITE3_FLAGS=$SQLCIPHER \
    cargo zigbuild --release --locked --target "$TARGET.$GLIBC" --package envelope-server
  server=$CARGO_TARGET_DIR/$TARGET/release/envelope-server
  check "$server"
fi

wait "$web" || {
  cat "$work/web.log" >&2
  echo "build.sh: the web app was not built" >&2
  exit 1
}

echo "== cloudflared $CLOUDFLARED"
cloudflared=$OUT/cloudflared-$CLOUDFLARED-arm64
if ! echo "$CLOUDFLARED_SHA256  $cloudflared" | sha256sum --check --quiet 2>/dev/null; then
  curl --fail --silent --show-error --location --output "$cloudflared" \
    "https://github.com/cloudflare/cloudflared/releases/download/$CLOUDFLARED/cloudflared-linux-arm64"
  echo "$CLOUDFLARED_SHA256  $cloudflared" | sha256sum --check --quiet
fi

package=$OUT/envelope-$version-arm64.tar.gz
scripts/cloud/pack.sh "$version" "$server" "$OUT/web" "$cloudflared" "$package"
echo "== $(du -h "$package" | cut -f1) $package"
