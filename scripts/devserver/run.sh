#!/usr/bin/env bash
# Starts a self-contained local mail + calendar server for developing Envelope:
#   IMAP  127.0.0.1:1143 (STARTTLS) and 127.0.0.1:1993 (TLS, self-signed)
#   SMTP  127.0.0.1:1587 (no TLS, any password)
#   DAV   http://127.0.0.1:5232/ (Radicale CalDAV/CardDAV)
#   Sieve 127.0.0.1:14190 (ManageSieve, STARTTLS; needs Pigeonhole; run Envelope with
#         ENVELOPE_SIEVE_PORT=14190 to use it for automatic replies)
# Accounts: alex@envelope.test / password, sam@envelope.test / password
#   mia@envelope.test / password has only mail here. Her calendars and contacts have a sign-in of
#   their own, as at some providers: AB12345 / calendar
# Data lives in .devserver/ (delete it to start fresh).
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=${ENVELOPE_DEVSERVER_DIR:-$HERE/../../.devserver}
mkdir -p "$ROOT"/run "$ROOT"/state "$ROOT"/home "$ROOT"/radicale
ROOT=$(cd "$ROOT" && pwd)

IMAP_PORT=${IMAP_PORT:-1143}
IMAPS_PORT=${IMAPS_PORT:-1993}
SMTP_PORT=${SMTP_PORT:-1587}
DAV_PORT=${DAV_PORT:-5232}
SIEVE_PORT=${SIEVE_PORT:-14190}

if [ ! -f "$ROOT/cert.pem" ]; then
  openssl req -x509 -newkey rsa:2048 -nodes -keyout "$ROOT/key.pem" -out "$ROOT/cert.pem" \
    -days 3650 -subj "/CN=localhost" -addext "subjectAltName=DNS:localhost,IP:127.0.0.1" 2>/dev/null
fi

: > "$ROOT/users"
for user in alex@envelope.test sam@envelope.test mia@envelope.test; do
  echo "$user:{PLAIN}password:$(id -u):$(id -g)::$ROOT/home/$user::" >> "$ROOT/users"
done

# ManageSieve needs Pigeonhole (the dovecot-managesieved / pigeonhole package).
SIEVE_PROTOCOL=sieve
DROP_SIEVE=()
if [ ! -e /usr/lib/dovecot/managesieve ] && [ ! -e /usr/libexec/dovecot/managesieve ]; then
  SIEVE_PROTOCOL=
  DROP_SIEVE=(-e '/#SIEVE_BEGIN/,/#SIEVE_END/d')
  echo "devserver: Pigeonhole not found, running without ManageSieve" >&2
fi

CONF=dovecot.conf.in
case $(dovecot --version) in 2.[0-3].*) CONF=dovecot-2.3.conf.in ;; esac
sed "${DROP_SIEVE[@]}" -e "s|@SIEVE_PROTOCOL@|$SIEVE_PROTOCOL|g" -e "s|@ROOT@|$ROOT|g" -e "s|@USER@|$(id -un)|g" -e "s|@GROUP@|$(id -gn)|g" \
    -e "s|@IMAP_PORT@|$IMAP_PORT|g" -e "s|@IMAPS_PORT@|$IMAPS_PORT|g" -e "s|@SIEVE_PORT@|$SIEVE_PORT|g" \
    "$HERE/$CONF" > "$ROOT/dovecot.conf"

if [ ! -d "$ROOT/home/alex@envelope.test/Maildir" ]; then
  python3 "$HERE/seed.py" "$ROOT/home/alex@envelope.test/Maildir" alex@envelope.test
fi
if [ ! -d "$ROOT/radicale/collection-root/alex@envelope.test" ]; then
  python3 "$HERE/seed_calendar.py" "$ROOT/radicale"
fi
printf 'alex@envelope.test:password\nsam@envelope.test:password\nAB12345:calendar\n' > "$ROOT/radicale.users"

pids=()
# Ends when they have: started again at once, Dovecot would find its ports taken.
cleanup() { kill "${pids[@]}" 2>/dev/null || true; wait; }
trap cleanup EXIT INT TERM

dovecot -F -c "$ROOT/dovecot.conf" & pids+=($!)
python3 "$HERE/smtp_sink.py" "$ROOT" "$SMTP_PORT" & pids+=($!)
python3 -m radicale --server-hosts "127.0.0.1:$DAV_PORT" \
  --storage-filesystem-folder "$ROOT/radicale" --auth-type htpasswd \
  --auth-htpasswd-filename "$ROOT/radicale.users" --auth-htpasswd-encryption plain \
  --logging-level warning & pids+=($!)

echo "devserver: IMAP $IMAP_PORT/$IMAPS_PORT, SMTP $SMTP_PORT, DAV $DAV_PORT, Sieve $SIEVE_PORT (data: $ROOT)"
wait
