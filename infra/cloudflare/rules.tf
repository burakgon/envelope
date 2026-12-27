# What Cloudflare does with requests to our hosts, and to nothing else in the
# zone: every rule begins with `local.ours`.
#
# A zone has one list of rules of each kind ("phase"), and applying this would
# put ours in place of one that exists. So it is refused when somebody else has
# made one; scripts/cloud/check-zone.sh shows them beforehand.

locals {
  ours = "(http.host in {${join(" ", [for host in values(var.hosts) : "\"${host}\""])}})"

  # What programs call, which cannot solve a puzzle and are often taken for bots:
  # agents (MCP) and their sign-in, the apps' and the web app's own requests.
  programs = "(starts_with(http.request.uri.path, \"/api/\") or starts_with(http.request.uri.path, \"/auth/\") or starts_with(http.request.uri.path, \"/oauth/\") or starts_with(http.request.uri.path, \"/connect/\") or http.request.uri.path eq \"/mcp\" or starts_with(http.request.uri.path, \"/mcp/\") or starts_with(http.request.uri.path, \"/.well-known/\"))"

  phases = ["http_config_settings", "http_request_cache_settings", "http_request_firewall_custom", "http_response_headers_transform"]
}

data "cloudflare_rulesets" "zone" {
  zone_id = var.zone_id
}

resource "terraform_data" "rules_are_ours" {
  lifecycle {
    precondition {
      condition = alltrue([
        for ruleset in coalesce(data.cloudflare_rulesets.zone.rulesets, []) :
        ruleset.name == var.name if ruleset.kind == "zone" && contains(local.phases, ruleset.phase)
      ])
      error_message = "The zone already has rules of a kind this would replace. Look with scripts/cloud/check-zone.sh and add them here, or ours there."
    }
  }
}

# Off for our hosts what changes pages or keeps programs away. The rest of the
# zone keeps its settings.
resource "cloudflare_ruleset" "settings" {
  zone_id = var.zone_id
  name    = var.name
  kind    = "zone"
  phase   = "http_config_settings"

  rules = [{
    ref         = "envelope_as_it_is"
    description = "Envelope: pages and streams as the server sends them, and programs may call"
    expression  = local.ours
    action      = "set_config"
    action_parameters = {
      # Refuses programs by how they name themselves.
      bic            = false
      security_level = "essentially_off"
      # Each puts a script or a change into pages, which our policy for scripts
      # blocks: the address on /privacy would be unreadable.
      email_obfuscation        = false
      rocket_loader            = false
      automatic_https_rewrites = false
      disable_rum              = true
      disable_zaraz            = true
    }
    enabled = true
  }]

  depends_on = [terraform_data.rules_are_ours]
}

# Files whose name changes with what is in them stay at the edge for as long as
# the server says (a year). Nothing else does, whatever its headers say: the
# rest is somebody's mail.
resource "cloudflare_ruleset" "cache" {
  zone_id = var.zone_id
  name    = var.name
  kind    = "zone"
  phase   = "http_request_cache_settings"

  # The last rule that matches decides.
  rules = [
    {
      ref               = "envelope_nothing"
      description       = "Envelope: nothing is cached"
      expression        = local.ours
      action            = "set_cache_settings"
      action_parameters = { cache = false }
      enabled           = true
    },
    {
      ref         = "envelope_assets"
      description = "Envelope: but the web app's files"
      expression  = "${local.ours} and starts_with(http.request.uri.path, \"/assets/\")"
      action      = "set_cache_settings"
      action_parameters = {
        cache       = true
        edge_ttl    = { mode = "respect_origin" }
        browser_ttl = { mode = "respect_origin" }
      }
      enabled = true
    },
  ]

  depends_on = [terraform_data.rules_are_ours]
}

resource "cloudflare_ruleset" "firewall" {
  zone_id = var.zone_id
  name    = var.name
  kind    = "zone"
  phase   = "http_request_firewall_custom"

  rules = [
    # The zone's minimum is its own business, and on the Free plan a host cannot
    # have another. A request that came by an old version is refused instead.
    {
      ref         = "envelope_tls"
      description = "Envelope: TLS 1.2 or newer"
      expression  = "${local.ours} and ssl and cf.tls_version in {\"TLSv1\" \"TLSv1.1\"}"
      action      = "block"
      enabled     = true
    },
    # The server has limits and checks of its own for these.
    {
      ref         = "envelope_programs"
      description = "Envelope: no challenges for what programs call"
      expression  = "${local.ours} and ${local.programs}"
      action      = "skip"
      action_parameters = {
        phases   = ["http_ratelimit", "http_request_firewall_managed"]
        products = ["bic", "hot", "rateLimit", "securityLevel", "uaBlock", "zoneLockdown"]
      }
      logging = { enabled = true }
      enabled = true
    },
  ]

  depends_on = [terraform_data.rules_are_ours]
}

# Cloudflare tells browsers to report requests that fail to it, with the whole
# address: names of files, codes of a sign-in (Network Error Logging). The
# switch for that is the zone's, so for our hosts the headers go.
resource "cloudflare_ruleset" "headers" {
  zone_id = var.zone_id
  name    = var.name
  kind    = "zone"
  phase   = "http_response_headers_transform"

  rules = [{
    ref         = "envelope_no_reports"
    description = "Envelope: browsers report nothing to Cloudflare"
    expression  = local.ours
    action      = "rewrite"
    action_parameters = {
      headers = {
        "nel"       = { operation = "remove" }
        "report-to" = { operation = "remove" }
      }
    }
    enabled = true
  }]

  depends_on = [terraform_data.rules_are_ours]
}
