#!/usr/bin/env bash
# Runs Envelope Cloud on this computer, for developing it: the service, its
# accounts in a PostgreSQL of its own, mailboxes replicated to a directory.
#   http://localhost:8080   (create an account with the invite code "dev")
# Needs PostgreSQL's programs, and `bun run build:web` once. With
# scripts/devserver/run.sh beside it there is a mail server to add:
# alex@envelope.test / password at 127.0.0.1.
# Data lives in .devserver/cloud/ (delete it to start fresh).
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
ROOT=${ENVELOPE_CLOUD_DIR:-$REPO/.devserver/cloud}
PORT=${PORT:-8080}
mkdir -p "$ROOT"/{data,store,run}
ROOT=$(cd "$ROOT" && pwd)

# Debian and Ubuntu keep these out of the path.
if ! command -v initdb >/dev/null; then
  for dir in /usr/lib/postgresql/*/bin; do [ -x "$dir/initdb" ] && PATH="$dir:$PATH"; done
fi
command -v initdb >/dev/null || { echo "cloud: PostgreSQL's initdb is missing" >&2; exit 1; }

if [ ! -d "$ROOT/pg" ]; then
  initdb -D "$ROOT/pg" -U envelope --auth=trust -E UTF8 --no-sync >/dev/null
fi
# Unix sockets have short paths; the data directory may not.
SOCKET=$(mktemp -d /tmp/envelope-pg.XXXXXX)
echo "$SOCKET" >"$ROOT/run/socket"
postgres -D "$ROOT/pg" -k "$SOCKET" -c listen_addresses= -c logging_collector=off \
  >"$ROOT/run/postgres.log" 2>&1 &
PG=$!
SERVER=
# Ends with what the server ended with, so that a stop that went wrong is seen.
cleanup() {
  local status=$?
  # Told a second time, it would leave some of it.
  trap '' INT TERM
  if [ -n "$SERVER" ] && kill "$SERVER" 2>/dev/null; then
    status=0
    wait "$SERVER" || status=$?
  fi
  kill "$PG" 2>/dev/null && wait "$PG" 2>/dev/null || true
  rm -rf "$SOCKET"
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
for _ in $(seq 100); do pg_isready -q -h "$SOCKET" -U envelope && break; sleep 0.1; done
psql -q -h "$SOCKET" -U envelope -d postgres -tc "SELECT 1 FROM pg_database WHERE datname = 'envelope'" \
  | grep -q 1 || createdb -h "$SOCKET" -U envelope envelope

[ -f "$ROOT/key" ] || (umask 077 && head -c 32 /dev/urandom | base64 > "$ROOT/key")

export ENVELOPE_PUBLIC_URL=${ENVELOPE_PUBLIC_URL:-http://localhost:$PORT}
export ENVELOPE_LISTEN=${ENVELOPE_LISTEN:-127.0.0.1:$PORT}
export ENVELOPE_DATA_DIR=$ROOT/data
export ENVELOPE_WEB_DIR=${ENVELOPE_WEB_DIR:-$REPO/dist-web}
export ENVELOPE_DATABASE="postgres://envelope@localhost/envelope?host=$SOCKET"
export ENVELOPE_STORE=file://$ROOT/store
export ENVELOPE_KEYS=file:$ROOT/key
export ENVELOPE_INVITES=${ENVELOPE_INVITES:-dev}
export ENVELOPE_LOG=${ENVELOPE_LOG:-info}
# The mail server of run.sh is on this computer.
export ENVELOPE_REACH_ANYWHERE=1

if [ -n "${ENVELOPE_SERVER_BIN:-}" ]; then
  "$ENVELOPE_SERVER_BIN" &
else
  cargo build -p envelope-server --manifest-path "$REPO/Cargo.toml"
  "${CARGO_TARGET_DIR:-$REPO/target}/debug/envelope-server" &
fi
SERVER=$!
echo "$SERVER" >"$ROOT/run/server.pid"
wait "$SERVER"
