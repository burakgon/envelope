# The key that wraps the keys of the mailboxes. Whoever deletes it deletes
# every mailbox, here, in S3 and in every backup.

data "aws_iam_policy_document" "mailboxes_key" {
  # Administrators look after the key and cannot use it: the actions that wrap
  # and unwrap are not among these, whatever their own policies say. They could
  # change this policy; CloudTrail would show it.
  statement {
    sid = "Administration"
    principals {
      type        = "AWS"
      identifiers = ["${local.iam_prefix}:root"]
    }
    actions = [
      "kms:CancelKeyDeletion",
      "kms:CreateAlias",
      "kms:DeleteAlias",
      "kms:DescribeKey",
      "kms:DisableKey",
      "kms:EnableKey",
      "kms:EnableKeyRotation",
      "kms:Get*",
      "kms:List*",
      "kms:PutKeyPolicy",
      "kms:RotateKeyOnDemand",
      "kms:ScheduleKeyDeletion",
      "kms:TagResource",
      "kms:UntagResource",
      "kms:UpdateAlias",
      "kms:UpdateKeyDescription",
    ]
    resources = ["*"]
  }

  # A wrapped key opens only for the person it was made for, and only on a cell:
  # credentials taken from a machine are worth nothing elsewhere.
  statement {
    sid = "Mailboxes"
    principals {
      type        = "AWS"
      identifiers = [aws_iam_role.cell.arn]
    }
    actions   = ["kms:GenerateDataKey", "kms:Decrypt"]
    resources = ["*"]
    condition {
      test     = "Null"
      variable = "kms:EncryptionContext:user"
      values   = ["false"]
    }
    condition {
      test     = "ForAllValues:StringEquals"
      variable = "kms:EncryptionContextKeys"
      values   = ["user"]
    }
    condition {
      test     = "IpAddress"
      variable = "aws:SourceIp"
      values = concat(
        [for address in aws_eip.cell : "${address.public_ip}/32"],
        flatten([for nic in aws_network_interface.cell : [for ip in nic.ipv6_addresses : "${ip}/128"]]),
      )
    }
  }
}

resource "aws_kms_key" "mailboxes" {
  description             = "Envelope Cloud: wraps the keys of the mailboxes"
  enable_key_rotation     = true
  deletion_window_in_days = 30
  policy                  = data.aws_iam_policy_document.mailboxes_key.json
  tags                    = { Name = "${var.name}-mailboxes" }

  lifecycle {
    prevent_destroy = var.protect
  }
}

resource "aws_kms_alias" "mailboxes" {
  name          = "alias/${var.name}-mailboxes"
  target_key_id = aws_kms_key.mailboxes.key_id
}

# Secrets in Parameter Store get a key of their own because with the shared one
# (aws/ssm) every machine in the account that has Session Manager can read them.
# Whoever may use KMS by their own policy, such as the person who runs tofu, may
# use this one.
resource "aws_kms_key" "secrets" {
  description             = "Envelope Cloud: the service's secrets in Parameter Store"
  enable_key_rotation     = true
  deletion_window_in_days = 30
  tags                    = { Name = "${var.name}-secrets" }
}

resource "aws_kms_alias" "secrets" {
  name          = "alias/${var.name}-secrets"
  target_key_id = aws_kms_key.secrets.key_id
}
