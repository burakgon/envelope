# The address of the service's own that people write to and alarms go to:
# `contact` and `alarm_emails` in infra/aws. Cloudflare's Email Routing forwards
# what arrives there.
#
# That Email Routing is on for the zone, and that whoever gets the mail has
# agreed to it, concerns more than us: both are done by hand (README, "Setting
# it up"). This adds one rule for one address and leaves the others alone.

resource "cloudflare_email_routing_rule" "contact" {
  count = var.contact == "" ? 0 : 1

  zone_id  = var.zone_id
  name     = "${var.name} (infra/cloudflare)"
  enabled  = true
  priority = 0
  matchers = [{ type = "literal", field = "to", value = var.contact }]
  actions  = [{ type = "forward", value = [var.contact_to] }]
}
