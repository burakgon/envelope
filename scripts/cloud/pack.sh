#!/usr/bin/env bash
# Packs a release: the server, the web app, cloudflared, and what sets a machine
# up (infra/machine). The same files make the same package, byte for byte. The
# server has to be of this tree, which says what it makes of a mailbox.
#
#   scripts/cloud/pack.sh <version> <server> <web directory> <cloudflared> <package>
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
(($# == 5)) || {
  sed -n '2,5s/^# \{0,1\}//p' "$0" >&2
  exit 2
}
version=$1 server=$2 web=$3 cloudflared=$4 package=$5

[[ $version =~ ^[0-9A-Za-z][0-9A-Za-z.+-]{0,63}$ ]] || {
  echo "pack.sh: \"$version\" is not a version" >&2
  exit 2
}
[[ -f $web/index.html ]] || {
  echo "pack.sh: no web app in $web" >&2
  exit 1
}

# So that a machine never goes back to a server that cannot open the mailboxes
# any more (infra/machine/envelope-release).
core=crates/envelope-core/src/db/mod.rs
number() { sed -nE "s/^(pub(\([a-z]+\))? )?const $1: [a-z0-9]+ = ([0-9]+);.*/\3/p" "$ROOT/$core"; }
schema=$(number SCHEMA_VERSION) works_from=$(number WORKS_FROM)
[[ $schema =~ ^[0-9]+$ && $works_from =~ ^[0-9]+$ ]] || {
  echo "pack.sh: no SCHEMA_VERSION or no WORKS_FROM in $core" >&2
  exit 1
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin"
install -m 755 "$server" "$work/bin/envelope-server"
install -m 755 "$cloudflared" "$work/bin/cloudflared"
cp -R "$web" "$work/web"
cp -R "$ROOT/infra/machine" "$work/machine"
echo "$version" >"$work/version"
echo "$schema $works_from" >"$work/schema"
find "$work" -type d -exec chmod 755 {} +
find "$work/web" "$work/machine" -type f ! -perm -u+x -exec chmod 644 {} +

mkdir -p "$(dirname "$package")"
tar --create --directory "$work" --sort=name --format=gnu --owner=0 --group=0 --numeric-owner \
  --mtime=@0 . | gzip --no-name --best >"$package"
(cd "$(dirname "$package")" && sha256sum "$(basename "$package")" >"$(basename "$package").sha256")
