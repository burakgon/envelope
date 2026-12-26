#!/usr/bin/env bash
# Puts a release on the cells, one after the other. Each takes it, waits until
# the service is ready, and goes back to the release before by itself when it
# does not get there; then this stops.
#
#   scripts/cloud/deploy.sh target/cloud/envelope-<version>-arm64.tar.gz
#   scripts/cloud/deploy.sh --again     what each cell runs, with fresh settings and secrets
#   scripts/cloud/deploy.sh --back      what each cell ran before
#
# --cell <name>, first: this one only. Needs the AWS credentials in the
# environment (AWS_PROFILE); AWS_REGION and ENVELOPE_NAME if not the defaults.
set -euo pipefail

NAME=${ENVELOPE_NAME:-envelope}
export AWS_REGION=${AWS_REGION:-eu-central-1}

usage() {
  sed -n '2,13s/^# \{0,1\}//p' "$0" >&2
  exit 2
}

only=
if [[ ${1:-} == --cell ]]; then
  only=${2:?--cell needs a name}
  shift 2
fi
(($# == 1)) || usage
what=$1

release() { echo "/$NAME/cells/$1/release"; }

cells() {
  if [[ -n $only ]]; then
    echo "$only"
    return
  fi
  aws ssm get-parameters-by-path --path "/$NAME/cells" --recursive --output text \
    --query "Parameters[?ends_with(Name, '/release')].Name" | tr '\t' '\n' | cut -d/ -f4 | sort
}

upload() {
  local package=$1 account
  account=$(aws sts get-caller-identity --query Account --output text)
  echo "== $(basename "$package")"
  # Never over one that is there: a version is one package.
  if ! error=$(aws s3api put-object --bucket "$NAME-releases-$account" --key "releases/$(basename "$package")" \
    --body "$package" --if-none-match '*' --checksum-algorithm SHA256 2>&1 >/dev/null); then
    [[ $error == *PreconditionFailed* ]] || {
      echo "$error" >&2
      exit 1
    }
    echo "   uploaded before"
  fi
}

# The last release of a cell that is not the one it runs.
before() {
  aws ssm get-parameter-history --name "$(release "$1")" --query 'Parameters[].Value' --output json |
    jq -r '.[-1] as $now | map(select(. != $now and . != "unset")) | last // "unset"'
}

deploy() {
  local cell=$1 version=$2 sha256=$3 id status output code
  echo "== $cell: $version"
  id=$(aws ssm send-command --document-name "$NAME-deploy" \
    --targets "Key=tag:Project,Values=$NAME" "Key=tag:Cell,Values=$cell" \
    --parameters "version=$version,sha256=$sha256" \
    --timeout-seconds 120 --comment "$version" --query Command.CommandId --output text)
  for ((i = 0; i < 300; i++)); do
    sleep 3
    status=$(aws ssm list-command-invocations --command-id "$id" \
      --query 'CommandInvocations[0].Status' --output text)
    case $status in
    None) ((i < 40)) || break ;; # no machine has this tag, or it is not there
    Pending | InProgress | Delayed) ;;
    *) break ;;
    esac
  done
  output=$(aws ssm list-command-invocations --command-id "$id" --details \
    --query 'CommandInvocations[0].CommandPlugins[].Output' --output text)
  [[ $output == None ]] || while IFS= read -r line; do echo "   $line"; done <<<"$output"
  code=$(aws ssm list-command-invocations --command-id "$id" --details \
    --query 'CommandInvocations[0].CommandPlugins[0].ResponseCode' --output text)
  # So that a new machine comes up with it. With 3 it did not come up here, but
  # the one before cannot open the mailboxes any more.
  if [[ $status == Success || $code == 3 ]]; then
    aws ssm put-parameter --name "$(release "$cell")" --type String --overwrite \
      --value "$version $sha256" >/dev/null
  fi
  if [[ $status != Success ]]; then
    echo "deploy.sh: $cell did not take $version ($status, command $id)" >&2
    [[ $code != 3 ]] || echo "deploy.sh: $cell cannot go back from it, and people cannot get in. Deploy a newer release that works" >&2
    return 1
  fi
}

case $what in
--again | --back) ;;
-*) usage ;;
*)
  file=$(basename "$what")
  [[ -f $what && $file =~ ^envelope-(.+)-arm64\.tar\.gz$ ]] || usage
  version=${BASH_REMATCH[1]}
  sha256=$(sha256sum "$what" | cut -d' ' -f1)
  upload "$what"
  ;;
esac

list=$(cells)
[[ -n $list ]] || {
  echo "deploy.sh: no cells below /$NAME/cells" >&2
  exit 1
}
for cell in $list; do
  case $what in
  --again) wanted=$(aws ssm get-parameter --name "$(release "$cell")" --query Parameter.Value --output text) ;;
  --back) wanted=$(before "$cell") ;;
  *) wanted="$version $sha256" ;;
  esac
  [[ $wanted != unset ]] || {
    echo "deploy.sh: there is no such release for $cell" >&2
    exit 1
  }
  deploy "$cell" "${wanted% *}" "${wanted#* }"
done
