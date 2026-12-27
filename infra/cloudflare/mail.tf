# The addresses of the service's own: the one people write to (`contact` in
# infra/aws) and the one alarms go to (`alarm_emails` there). Cloudflare's Email
# Routing forwards what arrives at them.
#
# That Email Routing is on for the zone, and that whoever gets the mail has
# agreed to it, concerns more than us: both are done by hand (README, "Setting
# it up"). This adds a rule for each of the two and leaves the others alone.

resource "cloudflare_email_routing_rule" "contact" {
  count = var.contact == "" ? 0 : 1

  zone_id  = var.zone_id
  name     = "${var.name} (infra/cloudflare)"
  enabled  = true
  priority = 0
  matchers = [{ type = "literal", field = "to", value = var.contact }]
  actions  = [{ type = "forward", value = [var.contact_to] }]
}

resource "cloudflare_email_routing_rule" "alarms" {
  count = var.alarms == "" ? 0 : 1

  zone_id  = var.zone_id
  name     = "${var.name} alarms (infra/cloudflare)"
  enabled  = true
  priority = 0
  matchers = [{ type = "literal", field = "to", value = var.alarms }]
  actions  = [{ type = "forward", value = [var.contact_to] }]
}
