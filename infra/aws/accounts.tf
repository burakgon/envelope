# The people: sign-in, devices, agents, and the wrapped keys of the mailboxes.
# Losing it would lose every mailbox with it, so it is protected and backed up
# apart from the cluster.

resource "aws_dsql_cluster" "accounts" {
  deletion_protection_enabled = var.protect
  kms_encryption_key          = "AWS_OWNED_KMS_KEY"
  tags                        = { Name = "${var.name}-accounts" }

  lifecycle {
    prevent_destroy = var.protect
  }
}

resource "aws_backup_vault" "accounts" {
  name          = "${var.name}-accounts"
  force_destroy = !var.protect
}

resource "aws_backup_plan" "accounts" {
  name = "${var.name}-accounts"

  rule {
    rule_name         = "daily"
    target_vault_name = aws_backup_vault.accounts.name
    schedule          = "cron(0 1 * * ? *)"
    start_window      = 60
    completion_window = 180
    # /privacy says when somebody who left is gone from the backups too.
    lifecycle {
      delete_after = 30
    }
  }
}

data "aws_iam_policy_document" "backup_assumes" {
  statement {
    actions = ["sts:AssumeRole"]
    principals {
      type        = "Service"
      identifiers = ["backup.amazonaws.com"]
    }
    condition {
      test     = "StringEquals"
      variable = "aws:SourceAccount"
      values   = [var.account_id]
    }
  }
}

resource "aws_iam_role" "backup" {
  name               = "${var.name}-backup"
  description        = "AWS Backup, for the accounts of Envelope Cloud"
  assume_role_policy = data.aws_iam_policy_document.backup_assumes.json
}

resource "aws_iam_role_policy_attachment" "backup" {
  for_each = toset(["AWSBackupServiceRolePolicyForBackup", "AWSBackupServiceRolePolicyForRestores"])

  role       = aws_iam_role.backup.name
  policy_arn = "arn:aws:iam::aws:policy/service-role/${each.key}"
}

resource "aws_backup_selection" "accounts" {
  name         = "${var.name}-accounts"
  plan_id      = aws_backup_plan.accounts.id
  iam_role_arn = aws_iam_role.backup.arn
  resources    = [aws_dsql_cluster.accounts.arn]
}
