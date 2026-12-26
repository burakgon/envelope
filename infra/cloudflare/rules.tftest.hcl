# What must hold in a zone that is not only ours. Asks nobody:
# tofu -chdir=infra/cloudflare test

mock_provider "cloudflare" {}

variables {
  account_id = "0123456789abcdef0123456789abcdef"
  zone_id    = "0123456789abcdef0123456789abcdef"
  hosts      = { a = "envelope.example.com", b = "envelope-b.example.com" }
  contact    = "envelope@example.com"
  contact_to = "somebody@example.net"
}

run "rules_for_our_hosts_only" {
  command = plan

  override_data {
    target = data.cloudflare_rulesets.zone
    values = { rulesets = [] }
  }

  assert {
    condition = alltrue([
      for rule in concat(cloudflare_ruleset.settings.rules, cloudflare_ruleset.cache.rules, cloudflare_ruleset.firewall.rules, cloudflare_ruleset.headers.rules) :
      startswith(rule.expression, "(http.host in {\"envelope.example.com\" \"envelope-b.example.com\"})") && !strcontains(rule.expression, ") or http.host")
    ])
    error_message = "A rule reaches the rest of the zone."
  }
  assert {
    condition     = alltrue([for record in cloudflare_dns_record.cell : record.proxied && record.type == "CNAME"])
    error_message = "The way in is by Cloudflare alone."
  }
  assert {
    condition = alltrue([
      for rule in cloudflare_email_routing_rule.contact :
      length(rule.matchers) == 1 && rule.matchers[0].type == "literal" && rule.matchers[0].value == "envelope@example.com"
    ]) && length(cloudflare_email_routing_rule.contact) == 1
    error_message = "Mail to other addresses of the zone is not ours to forward."
  }
}

run "again_with_ours_in_place" {
  command = plan

  override_data {
    target = data.cloudflare_rulesets.zone
    values = { rulesets = [
      { id = "1", kind = "zone", name = "envelope", phase = "http_request_cache_settings", version = "1", last_updated = "2026-01-01T00:00:00Z", description = "" },
      { id = "2", kind = "managed", name = "Cloudflare Managed Free Ruleset", phase = "http_request_firewall_managed", version = "1", last_updated = "2026-01-01T00:00:00Z", description = "" },
    ] }
  }
}

run "not_over_somebody_elses" {
  command = plan

  override_data {
    target = data.cloudflare_rulesets.zone
    values = { rulesets = [
      { id = "1", kind = "zone", name = "default", phase = "http_request_cache_settings", version = "1", last_updated = "2026-01-01T00:00:00Z", description = "" },
    ] }
  }

  expect_failures = [terraform_data.rules_are_ours]
}

run "no_address_without_a_contact" {
  command = plan

  variables {
    contact    = ""
    contact_to = ""
  }

  override_data {
    target = data.cloudflare_rulesets.zone
    values = { rulesets = [] }
  }

  assert {
    condition     = length(cloudflare_email_routing_rule.contact) == 0
    error_message = "Nobody asked for an address."
  }
}
