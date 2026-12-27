# What a cell may do. Not the managed policy for Session Manager
# (AmazonSSMManagedInstanceCore): it lets a machine read every parameter in the
# account, and other systems keep theirs there.

data "aws_iam_policy_document" "ec2_assumes" {
  statement {
    actions = ["sts:AssumeRole"]
    principals {
      type        = "Service"
      identifiers = ["ec2.amazonaws.com"]
    }
  }
}

resource "aws_iam_role" "cell" {
  name               = "${var.name}-cell"
  description        = "The machines that run Envelope Cloud"
  assume_role_policy = data.aws_iam_policy_document.ec2_assumes.json
}

resource "aws_iam_instance_profile" "cell" {
  name = "${var.name}-cell"
  role = aws_iam_role.cell.name
}

data "aws_iam_policy_document" "cell" {
  statement {
    sid       = "Mailboxes"
    actions   = ["s3:GetObject", "s3:PutObject", "s3:DeleteObject", "s3:AbortMultipartUpload"]
    resources = ["${aws_s3_bucket.mailboxes.arn}/*"]
  }
  statement {
    sid       = "MailboxesList"
    actions   = ["s3:ListBucket"]
    resources = [aws_s3_bucket.mailboxes.arn]
  }
  statement {
    sid       = "Releases"
    actions   = ["s3:GetObject"]
    resources = ["${aws_s3_bucket.releases.arn}/releases/*"]
  }
  # The database role is named and limited in the database itself
  # (scripts/cloud/database.sh). Never DbConnectAdmin.
  statement {
    sid       = "Accounts"
    actions   = ["dsql:DbConnect"]
    resources = [aws_dsql_cluster.accounts.arn]
  }
  statement {
    sid     = "Settings"
    actions = ["ssm:GetParameter", "ssm:GetParameters", "ssm:GetParametersByPath"]
    resources = [
      "arn:aws:ssm:${var.region}:${var.account_id}:parameter${local.parameters}",
      "arn:aws:ssm:${var.region}:${var.account_id}:parameter${local.parameters}/*",
    ]
  }
  statement {
    sid       = "SecretsKey"
    actions   = ["kms:Decrypt"]
    resources = [aws_kms_key.secrets.arn]
    condition {
      test     = "StringEquals"
      variable = "kms:ViaService"
      values   = ["ssm.${var.region}.amazonaws.com"]
    }
  }
  statement {
    sid       = "Logs"
    actions   = ["logs:CreateLogStream", "logs:DescribeLogStreams", "logs:PutLogEvents"]
    resources = [for group in aws_cloudwatch_log_group.cell : "${group.arn}:*"]
  }
  # Session Manager and Run Command. These name no resources; the agent can
  # only speak for its own machine.
  statement {
    sid = "SessionManager"
    actions = [
      "ssm:DescribeAssociation",
      "ssm:DescribeDocument",
      "ssm:GetDeployablePatchSnapshotForInstance",
      "ssm:GetDocument",
      "ssm:GetManifest",
      "ssm:ListAssociations",
      "ssm:ListInstanceAssociations",
      "ssm:PutComplianceItems",
      "ssm:PutConfigurePackageResult",
      "ssm:PutInventory",
      "ssm:UpdateAssociationStatus",
      "ssm:UpdateInstanceAssociationStatus",
      "ssm:UpdateInstanceInformation",
      "ssmmessages:CreateControlChannel",
      "ssmmessages:CreateDataChannel",
      "ssmmessages:OpenControlChannel",
      "ssmmessages:OpenDataChannel",
      "ec2messages:AcknowledgeMessage",
      "ec2messages:DeleteMessage",
      "ec2messages:FailMessage",
      "ec2messages:GetEndpoint",
      "ec2messages:GetMessages",
      "ec2messages:SendReply",
    ]
    resources = ["*"]
  }
}

resource "aws_iam_role_policy" "cell" {
  name   = "cell"
  role   = aws_iam_role.cell.id
  policy = data.aws_iam_policy_document.cell.json
}
