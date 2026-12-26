#!/bin/bash
# Sets this machine up for the release it is part of, and starts it. Can be run
# any number of times: it changes what is different. Run by envelope-release,
# which waits for the service afterwards and goes back if it does not come up.
set -euo pipefail

HERE=$(dirname "$(readlink -f "$0")")
RELEASE=$(dirname "$HERE")
ROOT=/opt/envelope
DATA=/var/lib/envelope
LOGS=/var/log/envelope
UNITS=/etc/systemd/system

# shellcheck source=/dev/null
. /etc/envelope/machine.env # ENVELOPE_CELL AWS_REGION PARAMETERS RELEASES VOLUME

say() { echo "install: $*"; }
trap 'say "stopped at line $LINENO" >&2' ERR

# Copies a file if it differs; true when it did.
put() {
  cmp --silent "$1" "$2" 2>/dev/null && return 1
  install -D -m "${3:-644}" "$1" "$2"
}

# The volume with the mailboxes. Attached a little after the machine starts,
# and made into a file system only when there is nothing at all on it.
volume() {
  mountpoint --quiet "$DATA" && {
    # The volume may have been made larger since.
    xfs_growfs "$DATA" >/dev/null || say "could not grow $DATA"
    return
  }
  local device=/dev/disk/by-id/nvme-Amazon_Elastic_Block_Store_${VOLUME/-/} found=0
  for _ in {1..150}; do
    [[ -b $device ]] && break
    sleep 2
  done
  [[ -b $device ]] || {
    say "the volume $VOLUME is not attached" >&2
    return 1
  }
  blkid --probe "$device" >/dev/null || found=$?
  case $found in
  0) ;;
  2)
    say "$VOLUME is empty: making a file system"
    mkfs.xfs -q -L envelope "$device"
    ;;
  *)
    say "cannot tell what is on $VOLUME" >&2
    return 1
    ;;
  esac
  mkdir -p "$DATA"
  # Nothing may be written under the mount point when the volume is missing.
  chattr +i "$DATA" 2>/dev/null || true
  grep -q " $DATA " /etc/fstab ||
    echo "$device $DATA xfs noatime,nosuid,nodev,noexec,nofail,x-systemd.device-timeout=5min 0 2" >>/etc/fstab
  systemctl daemon-reload
  mount "$DATA"
}

# The service is kept away from private addresses (envelope-server.service),
# except for the name servers of this network.
resolvers() {
  local drop=$1.d/resolvers.conf new
  new=$(mktemp)
  {
    echo "[Service]"
    cat /etc/resolv.conf /run/systemd/resolve/resolv.conf 2>/dev/null |
      awk '$1 == "nameserver" && $2 !~ /%/ { print "IPAddressAllow=" $2 }' | sort -u
  } >"$new"
  put "$new" "$UNITS/$drop" || true
  rm -f "$new"
}

getent passwd envelope >/dev/null ||
  # The same number on every machine, as the files on the volume carry it.
  useradd --system --user-group --uid 780 --home-dir "$DATA" --no-create-home --shell /sbin/nologin envelope

volume

put "$HERE/sysctl.conf" /etc/sysctl.d/90-envelope.conf && sysctl --quiet --load=/etc/sysctl.d/90-envelope.conf
put "$HERE/journald.conf" /etc/systemd/journald.conf.d/envelope.conf && systemctl restart systemd-journald
put "$HERE/logrotate.conf" /etc/logrotate.d/envelope || true
# Here before systemd opens them, which would make them the service's alone.
mkdir -p "$LOGS"
touch "$LOGS/server.log" "$LOGS/machine.log"

for unit in "$HERE"/units/*; do
  put "$unit" "$UNITS/$(basename "$unit")" || true
done
resolvers envelope-server.service
resolvers envelope-tunnel.service

# From here on the new release is what starts.
ln -sfn "$RELEASE" "$ROOT/current.new"
mv -T "$ROOT/current.new" "$ROOT/current"

systemctl daemon-reload
systemctl --quiet enable envelope-server.socket envelope-server.service envelope-tunnel.service \
  envelope-health.timer envelope-update.timer
systemctl start envelope-server.socket envelope-health.timer envelope-update.timer
# Stops the old one, which copies what is left to S3, then fetches the settings
# and starts the new one. Connections wait in the socket meanwhile.
systemctl restart envelope-server.service

# The tunnel keeps its connections unless something about it is new. Until
# infra/cloudflare is applied there is no token, and nothing is started.
token=/run/envelope/tunnel-token
[[ -f $token ]] || token=/dev/null
stamp=$(cat "$RELEASE/bin/cloudflared" "$UNITS/envelope-tunnel.service" \
  "$UNITS/envelope-tunnel.service.d/resolvers.conf" "$token" | sha256sum)
worked=$(systemctl is-active envelope-tunnel.service || true)
if [[ $(cat /run/envelope/tunnel-stamp 2>/dev/null) != "$stamp" || $worked != active ]]; then
  if systemctl restart envelope-tunnel.service; then
    echo "$stamp" >/run/envelope/tunnel-stamp
  elif [[ $worked == active ]]; then
    say "the tunnel worked before this release and does not now" >&2
    exit 1
  else
    # No reason to go back: it did not work before either. It keeps trying.
    say "the tunnel has no connection to Cloudflare" >&2
  fi
fi

# By itself: a package repository that does not answer must not hold up a release.
systemctl start --no-block envelope-agent.service

# This machine's own copy of the script that called us, for the next time.
put "$HERE/envelope-release" /usr/local/sbin/envelope-release.new 755 || true
mv /usr/local/sbin/envelope-release.new /usr/local/sbin/envelope-release
