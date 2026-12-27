#!/usr/bin/env bash
# The measurements behind "What a machine carries" in docs/CLOUD.md.
#
#   measure.sh prepare   2,000 people with their mail, about ten minutes and 30 GB
#   measure.sh run       about half an hour, on processors nobody else uses
#   measure.sh stop
#
# SERVER_CPUS are the server's two processors, OTHER_CPUS those of all the rest.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
LOAD=${LOAD:-$HERE/target/release/envelope-load}
BIN=${BIN:-$HERE/../../target/release/envelope-server}
DIR=${DIR:-$HERE/target/load}
PORT=${PORT:-19200}
SERVER_CPUS=${SERVER_CPUS:-2,3}
OTHER_CPUS=${OTHER_CPUS:-4-7}
mkdir -p "$DIR"

load() {
  echo && echo "$(date +%T) load $*" && grep some /proc/pressure/{cpu,io,memory}
  taskset -c "$OTHER_CPUS" "$LOAD" "$1" --dir "$DIR" --port "$PORT" "${@:2}"
}
up() {
  taskset -c "$OTHER_CPUS" setsid nohup "$LOAD" up --dir "$DIR" --port "$PORT" --bin "$BIN" "$@" >"$DIR/up.log" 2>&1 </dev/null &
  until grep -q '^up' "$DIR/up.log"; do kill -0 $! && sleep 0.5; done
}
down() {
  pkill -INT -f "$LOAD up --dir $DIR " || return 0
  while pgrep -f "$LOAD up --dir $DIR " >/dev/null; do sleep 0.5; done
}

case "${1:-}" in
prepare)
  # More of the machine than the server has later: first syncs are most of the work.
  up --cpus "$SERVER_CPUS,$OTHER_CPUS" --memory 8G
  # Fifty people as they come, and many with little mail: what a mailbox takes
  # in memory does not depend on its size.
  load people --count 50 --mix 500:3,2000:4,5000:2,20000:1
  load people --count 950 --mix 500 --parallel 24
  load people --count 1000 --mix 100 --parallel 24
  down
  ;;
run)
  down
  up --cpus "$SERVER_CPUS"
  {
    # Nobody connected, all mailboxes open.
    load rest --people 2000 --devices 0 --alone 1 --settle 180 --seconds 20
    # A normal morning: everybody has looked in once, one in five is at work.
    load use --people 1000 --active 1000 --alone 1 --pause 20 --mail 144 --seconds 60
    load use --people 1000 --active 200 --pause 10 --mail 144 --seconds 60
    load rest --people 1000 --settle 150 --seconds 30
    # Everybody at once, more than the machine carries; and whether it comes back.
    load use --people 2000 --active 2000 --alone 1 --pause 5 --seconds 60
    load use --people 200 --active 50 --settle 60 --seconds 30
    load wake --people 50
    load wake --people 50 --disk new
    # What it costs, from ten minutes at rest and from use.
    load rest --people 500 --alone 1 --mail 40 --settle 180 --seconds 600
    load use --people 500 --active 100 --pause 10 --mail 40 --seconds 60
    load cost
  } 2>&1 | tee "$DIR/measured.log"
  down
  ;;
stop) down ;;
*) sed -n '2,8s/^# \{0,1\}//p' "$0" ;;
esac
