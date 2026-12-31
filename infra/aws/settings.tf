# The service's environment (docs/CLOUD.md, "Configuration"), read by each cell
# whenever the service starts (infra/machine/envelope-settings):
#
#   /envelope/settings/<NAME>             from here
#   /envelope/secrets/<NAME>              by hand: scripts/cloud/secrets.sh
#   /envelope/cells/<cell>/release        by scripts/cloud/deploy.sh
#   /envelope/cells/<cell>/tunnel-token   when infra/cloudflare is applied
#
# What a machine decides for itself (its directories, its cell, its socket) is
# in its unit file.

locals {
  settings = merge({
    ENVELOPE_PUBLIC_URL        = var.public_url
    ENVELOPE_DATABASE          = "dsql://envelope@${aws_dsql_cluster.accounts.identifier}.dsql.${var.region}.on.aws"
    ENVELOPE_STORE             = "s3://${aws_s3_bucket.mailboxes.bucket}/mailboxes"
    ENVELOPE_KEYS              = "kms:${aws_kms_key.mailboxes.arn}"
    ENVELOPE_SIGN_UPS          = var.sign_ups
    ENVELOPE_BEHIND_CLOUDFLARE = "1"
    ENVELOPE_LOG               = var.log
    }, {
    # Parameter Store has no empty values, and the service knows what to do
    # without these.
    for name, value in {
      ENVELOPE_OPERATOR = var.operator
      ENVELOPE_CONTACT  = var.contact
      ENVELOPE_PLACE    = var.place
    } : name => value if value != ""
  })

  secrets = [
    "ENVELOPE_GOOGLE_CLIENT_ID",
    "ENVELOPE_GOOGLE_CLIENT_SECRET",
    "ENVELOPE_MICROSOFT_CLIENT_ID",
    "ENVELOPE_MICROSOFT_CLIENT_SECRET",
    "ENVELOPE_VAPID_PRIVATE_KEY",
    "ENVELOPE_APPLE_PUSH_KEY",
    "ENVELOPE_INVITES",
  ]

  # What stands in a parameter nobody has set. The machines skip it.
  unset = "unset"
}

resource "aws_ssm_parameter" "settings" {
  for_each = local.settings

  name  = "${local.parameters}/settings/${each.key}"
  type  = "String"
  value = each.value
}

# Only the place is made here. `value_wo` is written once and never read back,
# so that neither the state nor a plan ever holds a secret. From then on the
# place belongs to scripts/cloud/secrets.sh, whatever changes here: an update
# would have nothing to put into it.
resource "aws_ssm_parameter" "secrets" {
  for_each = toset(local.secrets)

  name             = "${local.parameters}/secrets/${each.key}"
  type             = "SecureString"
  key_id           = aws_kms_key.secrets.arn
  value_wo         = local.unset
  value_wo_version = 1

  lifecycle {
    ignore_changes = all
  }
}

resource "aws_ssm_parameter" "tunnel_token" {
  for_each = var.cells

  name             = "${local.parameters}/cells/${each.key}/tunnel-token"
  type             = "SecureString"
  key_id           = aws_kms_key.secrets.arn
  value_wo         = local.unset
  value_wo_version = 1

  lifecycle {
    ignore_changes = all
  }
}

# "<version> <sha256>" of what the cell runs, so that a new machine comes up
# with it.
resource "aws_ssm_parameter" "release" {
  for_each = var.cells

  name  = "${local.parameters}/cells/${each.key}/release"
  type  = "String"
  value = local.unset

  lifecycle {
    ignore_changes = [value, insecure_value]
  }
}
