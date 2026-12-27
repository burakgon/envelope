#!/usr/bin/env bash
# Moves a tunnel's token from Cloudflare to Parameter Store, where its cell
# finds it. Run by infra/cloudflare when it makes a tunnel, so that the token is
# in no state and no plan; by hand after rotating it.
#
#   scripts/cloud/tunnel-token.sh <account id> <tunnel id> <cell>
#
# Needs the credentials of both in the environment: AWS_PROFILE, and
# CLOUDFLARE_API_TOKEN or CLOUDFLARE_EMAIL and CLOUDFLARE_API_KEY.
set -euo pipefail

NAME=${ENVELOPE_NAME:-envelope}
export AWS_REGION=${AWS_REGION:-eu-central-1}
(($# == 3)) || {
  sed -n '2,9s/^# \{0,1\}//p' "$0" >&2
  exit 2
}
# shellcheck source=scripts/cloud/cloudflare.sh
. "$(dirname "$0")/cloudflare.sh"

token=$(cloudflare "accounts/$1/cfd_tunnel/$2/token" --fail |
  jq --exit-status --raw-output 'select(.success) | .result | strings')
# The key has to be named each time: without, Parameter Store would go over to
# the one every machine in the account can use.
printf %s "$token" |
  aws ssm put-parameter --name "/$NAME/cells/$3/tunnel-token" --type SecureString --key-id "alias/$NAME-secrets" \
    --overwrite --value file:///dev/stdin >/dev/null
echo "cell $3 has its tunnel's token; a running one takes it with scripts/cloud/deploy.sh --cell $3 --again"
