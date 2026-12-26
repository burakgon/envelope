terraform {
  required_version = ">= 1.13.0"

  required_providers {
    cloudflare = {
      source  = "cloudflare/cloudflare"
      version = "~> 5.30"
    }
  }

  # The bucket is named in backend.hcl; scripts/cloud/bootstrap.sh makes both.
  backend "s3" {
    key          = "cloudflare.tfstate"
    encrypt      = true
    use_lockfile = true
  }
}

# Takes CLOUDFLARE_API_TOKEN, or CLOUDFLARE_EMAIL and CLOUDFLARE_API_KEY, from
# the environment (README, "Setting it up").
provider "cloudflare" {}
