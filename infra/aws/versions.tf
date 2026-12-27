terraform {
  required_version = ">= 1.13.0"

  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "~> 6.75"
    }
  }

  # The bucket is named in backend.hcl; scripts/cloud/bootstrap.sh makes both.
  backend "s3" {
    key          = "aws.tfstate"
    encrypt      = true
    use_lockfile = true
  }
}

provider "aws" {
  region = var.region
  # Another account's credentials in the shell must not build this there.
  allowed_account_ids = [var.account_id]

  default_tags {
    tags = local.tags
  }
}

locals {
  tags = { Project = var.name }
  # Every parameter of this project, for policies and for the machines.
  parameters = "/${var.name}"
  iam_prefix = "arn:aws:iam::${var.account_id}"
}
