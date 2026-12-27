#!/usr/bin/env bash
# The service's secrets in Parameter Store. No value is shown, kept in a file,
# or put on a command line, where every process on the computer could read it.
#
#   scripts/cloud/secrets.sh list
#   scripts/cloud/secrets.sh set <NAME>            asks for it
#   scripts/cloud/secrets.sh set <NAME> < <file>
#   scripts/cloud/secrets.sh clear <NAME>
#   scripts/cloud/secrets.sh new-vapid-key         a new key for web push (see infra/README.md)
#
# The service takes them when it starts: scripts/cloud/deploy.sh --again. Of a
# provider's client id and secret it needs both; one alone is left out.
set -euo pipefail

NAME=${ENVELOPE_NAME:-envelope}
export AWS_REGION=${AWS_REGION:-eu-central-1}

fail() {
  echo "secrets.sh: $*" >&2
  exit 1
}

# One line without the space around it, or an error that does not quote it.
ONE_LINE='gsub("^\\s+|\\s+$"; "") | if . == "" then error("empty") elif test("[\\n\\r]") then error("more than one line") else . end'

# put <name>, the value on stdin. The key has to be named each time: without,
# Parameter Store would go over to the one every machine in the account can use.
put() {
  local value version
  value=$(jq --raw-input --slurp --raw-output "$ONE_LINE")
  version=$(printf %s "$value" |
    aws ssm put-parameter --name "/$NAME/secrets/$1" --type SecureString --key-id "alias/$NAME-secrets" \
      --overwrite --value file:///dev/stdin --query Version --output text)
  echo "$1 is set (version $version)"
}

# "<name> <version> <date> <set|unset>" for each that infra/aws/settings.tf made
# a place for.
known() {
  aws ssm get-parameters-by-path --path "/$NAME/secrets" --with-decryption --output json |
    jq -r '.Parameters[] | [(.Name | split("/") | last), .Version, (.LastModifiedDate | tostring | .[0:10]),
      (if .Value == "unset" then "unset" else "set" end)] | join(" ")'
}

check() {
  [[ -n ${1:-} ]] || fail "which one? scripts/cloud/secrets.sh list"
  grep "^$1 " <<<"$(known)" >/dev/null || fail "there is no $1; scripts/cloud/secrets.sh list"
}

case ${1:-} in
list)
  known | while read -r name version date state; do
    [[ $state == set ]] && state="set on $date, version $version" || state="not set"
    printf '%-36s %s\n' "$name" "$state"
  done
  ;;
set)
  check "${2:-}"
  if [[ -t 0 ]]; then
    read -rsp "$2: " value
    echo
    printf %s "$value" | put "$2"
  else
    put "$2"
  fi
  ;;
clear)
  check "${2:-}"
  echo unset | put "$2" >/dev/null
  echo "$2 is not set any more"
  ;;
new-vapid-key)
  # The 32 bytes of a P-256 key, in base64url. They follow the first seven
  # bytes of the key in SEC 1's DER.
  openssl ecparam -name prime256v1 -genkey -noout -outform DER |
    head -c 39 | tail -c 32 | basenc --base64url | tr -d '=' | put ENVELOPE_VAPID_PRIVATE_KEY
  ;;
*)
  sed -n '2,13s/^# \{0,1\}//p' "$0" >&2
  exit 2
  ;;
esac
