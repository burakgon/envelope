#!/usr/bin/env bash
# Looks at a Cloudflare zone before infra/cloudflare is applied to it, and
# changes nothing: whether the kinds of rules we need are taken by somebody else
# (a zone has one list of each), whether the name is free, and what is on for
# the whole zone that would get in the way of agents.
#
#   scripts/cloud/check-zone.sh <zone id> <host name>
#
# Needs CLOUDFLARE_API_TOKEN, or CLOUDFLARE_EMAIL and CLOUDFLARE_API_KEY.
set -euo pipefail

(($# == 2)) || {
  sed -n '2,9s/^# \{0,1\}//p' "$0" >&2
  exit 2
}
# shellcheck source=scripts/cloud/cloudflare.sh
. "$(dirname "$0")/cloudflare.sh"
zone=$1 host=$2

# show <title> <path> <what to print of the answer, in jq's language>
show() {
  echo "$1"
  cloudflare "zones/$zone/$2" | jq -r "if .success then $3
    else \"  cannot tell: \(.errors | map(.message) | join(\", \"))\" end"
}

show 'Rules of the zone by kind (ours are named "envelope"):' rulesets '
  [.result[] | select(.kind == "zone")] |
  if length == 0 then "  none" else .[] | "  \(.phase): \(.name)" end'
show "DNS records at $host:" "dns_records?name=$host" '
  if (.result | length) == 0 then "  none" else .result[] | "  \(.type) \(.content)" end'
show 'Bots (fight_mode has to be false, no rule can keep it from agents; ai_user and all in ai_agents "disabled", which blocks none):' bot_management '
  .result | to_entries[] | select(.key | test("fight_mode|^ai_|crawler")) | "  \(.key): \(.value | tojson)"'
