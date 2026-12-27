# How a release gets onto the machines: one command with two arguments that can
# only be a version and a checksum. Whoever may send it cannot run anything else.

resource "aws_ssm_document" "deploy" {
  name            = "${var.name}-deploy"
  document_type   = "Command"
  document_format = "JSON"
  target_type     = "/AWS::EC2::Instance"

  content = jsonencode({
    schemaVersion = "2.2"
    description   = "Puts a release of Envelope Cloud on a cell, and the one before it back when it does not come up."
    parameters = {
      version = {
        type           = "String"
        description    = "As scripts/cloud/build.sh named it."
        allowedPattern = "^[0-9A-Za-z][0-9A-Za-z.+-]{0,63}$"
      }
      sha256 = {
        type           = "String"
        description    = "Of the package."
        allowedPattern = "^[0-9a-f]{64}$"
      }
    }
    mainSteps = [{
      action = "aws:runShellScript"
      name   = "deploy"
      inputs = {
        timeoutSeconds = "900"
        runCommand     = ["exec /usr/local/sbin/envelope-release deploy '{{ version }}' '{{ sha256 }}'"]
      }
    }]
  })
}

# Deploying from GitHub Actions (.github/workflows/cloud-deploy.yml), without a
# key kept there: GitHub vouches for the job and AWS gives it an hour. An
# account has one provider for GitHub; if another project has made it, import it
# instead of making a second.
locals {
  github = length(var.github_subjects) > 0
}

resource "aws_iam_openid_connect_provider" "github" {
  count = local.github ? 1 : 0

  url            = "https://token.actions.githubusercontent.com"
  client_id_list = ["sts.amazonaws.com"]
}

data "aws_iam_policy_document" "github_assumes" {
  count = local.github ? 1 : 0

  statement {
    actions = ["sts:AssumeRoleWithWebIdentity"]
    principals {
      type        = "Federated"
      identifiers = [aws_iam_openid_connect_provider.github[0].arn]
    }
    condition {
      test     = "StringEquals"
      variable = "token.actions.githubusercontent.com:aud"
      values   = ["sts.amazonaws.com"]
    }
    condition {
      test     = "StringEquals"
      variable = "token.actions.githubusercontent.com:sub"
      values   = var.github_subjects
    }
  }
}

data "aws_iam_policy_document" "github" {
  count = local.github ? 1 : 0

  statement {
    sid       = "Upload"
    actions   = ["s3:GetObject", "s3:PutObject"]
    resources = ["${aws_s3_bucket.releases.arn}/releases/*"]
  }
  statement {
    sid       = "Deploy"
    actions   = ["ssm:SendCommand"]
    resources = [aws_ssm_document.deploy.arn]
  }
  statement {
    sid       = "ToCells"
    actions   = ["ssm:SendCommand"]
    resources = ["arn:aws:ec2:${var.region}:${var.account_id}:instance/*"]
    condition {
      test     = "StringEquals"
      variable = "ssm:resourceTag/Project"
      values   = [var.name]
    }
  }
  # What became of it. This cannot be narrowed to one's own commands.
  statement {
    sid       = "Watch"
    actions   = ["ssm:ListCommandInvocations"]
    resources = ["*"]
  }
  statement {
    sid     = "Record"
    actions = ["ssm:GetParameter", "ssm:GetParameterHistory", "ssm:GetParametersByPath", "ssm:PutParameter"]
    resources = [
      "arn:aws:ssm:${var.region}:${var.account_id}:parameter${local.parameters}/cells",
      "arn:aws:ssm:${var.region}:${var.account_id}:parameter${local.parameters}/cells/*/release",
    ]
  }
}

resource "aws_iam_role" "github" {
  count = local.github ? 1 : 0

  name                 = "${var.name}-deploy"
  description          = "GitHub Actions, deploying Envelope Cloud"
  assume_role_policy   = data.aws_iam_policy_document.github_assumes[0].json
  max_session_duration = 3600
}

resource "aws_iam_role_policy" "github" {
  count = local.github ? 1 : 0

  name   = "deploy"
  role   = aws_iam_role.github[0].id
  policy = data.aws_iam_policy_document.github[0].json
}
