#!/usr/bin/env bash
# Prepares the accounts' database (Aurora DSQL), once, before the first
# deployment: the role the machines connect as and a schema of its own, named
# after it so that the service finds its tables without being told. The service
# makes the tables itself when it starts. Can be run again.
#
#   AWS_PROFILE=… scripts/cloud/database.sh          sets it up
#   AWS_PROFILE=… scripts/cloud/database.sh psql     a prompt, as admin
#
# Needs infra/aws applied, and psql 17 or newer, or podman or docker to run it.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
export AWS_REGION=${AWS_REGION:-eu-central-1}
TOFU=${TOFU:-tofu}
ROLE=envelope

cluster=$("$TOFU" -chdir="$ROOT/infra/aws" output -raw accounts_cluster)
machines=$("$TOFU" -chdir="$ROOT/infra/aws" output -raw cell_role)
host=$cluster.dsql.$AWS_REGION.on.aws

# A password that is good for a quarter of an hour.
PGPASSWORD=$(aws dsql generate-db-connect-admin-auth-token --hostname "$host" --expires-in 900)
export PGPASSWORD PGHOST=$host PGUSER=admin PGDATABASE=postgres PGSSLMODE=verify-full PGSSLROOTCERT=system

sql() {
  if command -v psql >/dev/null; then
    psql "$@"
  else
    local run=podman
    command -v podman >/dev/null || run=docker
    local terminal=()
    [[ -t 0 ]] && terminal=(--tty)
    "$run" run --rm --interactive "${terminal[@]}" \
      --env PGPASSWORD --env PGHOST --env PGUSER --env PGDATABASE --env PGSSLMODE --env PGSSLROOTCERT \
      docker.io/library/postgres:18-alpine psql "$@"
  fi
}

if [[ ${1:-} == psql ]]; then
  sql
  exit
fi

# One statement per transaction, as DSQL wants it for changes to the schema.
found=$(
  sql --quiet --no-psqlrc --set=ON_ERROR_STOP=1 --set=role="$ROLE" --set=machines="$machines" <<'END'
SELECT NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = :'role') AS missing \gset
\if :missing
  CREATE ROLE :"role" WITH LOGIN;
\endif
SELECT NOT EXISTS (SELECT 1 FROM sys.iam_pg_role_mappings WHERE pg_role_name = :'role' AND arn = :'machines') AS missing \gset
\if :missing
  AWS IAM GRANT :"role" TO :'machines';
\endif
CREATE SCHEMA IF NOT EXISTS :"role";
GRANT USAGE, CREATE ON SCHEMA :"role" TO :"role";
SELECT current_setting('search_path') LIKE '%"$user"%' AS found \gset
\echo :found
END
)
if [[ ${found##*$'\n'} != t ]]; then
  echo "database.sh: new connections do not look into the schema of their own name here (search_path)," >&2
  echo "so the service would not find its tables" >&2
  exit 1
fi
echo "the machines connect as $ROLE, to a schema of the same name"

# Restoring to any second of the last 30 days (what /privacy says), beside the daily backups. New in
# December 2026: tofu's provider does not know it yet, and the AWS CLI only since 2.43.7.
if aws dsql update-cluster --generate-cli-skeleton | grep recoveryPeriodInDays >/dev/null; then
  aws dsql update-cluster --identifier "$cluster" --recovery-period-in-days 30 >/dev/null
  echo "point-in-time recovery is on, for 30 days"
else
  echo "point-in-time recovery is NOT on: the AWS CLI knows it since 2.43.7. Update it and run this again, or"
  echo "switch it on in the console: Aurora DSQL, the cluster, Settings, Point-in-time recovery, 30 days"
fi
