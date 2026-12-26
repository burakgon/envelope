#!/usr/bin/env bash
# Makes the bucket that tofu keeps its state in, once, and writes
# infra/backend.hcl. Can be run again.
#
#   AWS_PROFILE=… scripts/cloud/bootstrap.sh
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
NAME=${ENVELOPE_NAME:-envelope}
export AWS_REGION=${AWS_REGION:-eu-central-1}

account=$(aws sts get-caller-identity --query Account --output text)
bucket=$NAME-state-$account

if aws s3api head-bucket --bucket "$bucket" --expected-bucket-owner "$account" >/dev/null 2>&1; then
  echo "$bucket is there"
else
  aws s3api create-bucket --bucket "$bucket" \
    --create-bucket-configuration "LocationConstraint=$AWS_REGION" >/dev/null
  echo "$bucket made"
fi
aws s3api put-public-access-block --bucket "$bucket" --public-access-block-configuration \
  BlockPublicAcls=true,IgnorePublicAcls=true,BlockPublicPolicy=true,RestrictPublicBuckets=true
aws s3api put-bucket-tagging --bucket "$bucket" --tagging "TagSet=[{Key=Project,Value=$NAME}]"
# A state that was overwritten or deleted can be brought back.
aws s3api put-bucket-versioning --bucket "$bucket" --versioning-configuration Status=Enabled
aws s3api put-bucket-lifecycle-configuration --bucket "$bucket" --lifecycle-configuration '{
  "Rules": [{"ID": "old-versions", "Status": "Enabled", "Filter": {},
    "NoncurrentVersionExpiration": {"NoncurrentDays": 90},
    "AbortIncompleteMultipartUpload": {"DaysAfterInitiation": 1}}]}' >/dev/null
aws s3api put-bucket-policy --bucket "$bucket" --policy '{
  "Version": "2012-10-17",
  "Statement": [{"Sid": "EncryptedConnectionsOnly", "Effect": "Deny", "Principal": "*", "Action": "s3:*",
    "Resource": ["arn:aws:s3:::'"$bucket"'", "arn:aws:s3:::'"$bucket"'/*"],
    "Condition": {"Bool": {"aws:SecureTransport": "false"}}}]}'

cat >"$ROOT/infra/backend.hcl" <<END
bucket = "$bucket"
region = "$AWS_REGION"
END
echo "infra/backend.hcl written; next: tofu -chdir=infra/aws init -backend-config=../backend.hcl"
