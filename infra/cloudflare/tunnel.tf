# The way in: cloudflared on each cell dials out to Cloudflare, which sends it
# what people ask for. The machines have no open port.

resource "cloudflare_zero_trust_tunnel_cloudflared" "cell" {
  for_each = var.hosts

  account_id = var.account_id
  name       = "${var.name}-${each.key}"
  config_src = "cloudflare"
}

resource "cloudflare_zero_trust_tunnel_cloudflared_config" "cell" {
  for_each = var.hosts

  account_id = var.account_id
  tunnel_id  = cloudflare_zero_trust_tunnel_cloudflared.cell[each.key].id
  source     = "cloudflare"
  config = {
    ingress = [
      {
        hostname = each.value
        service  = "http://127.0.0.1:8080"
        origin_request = {
          # A restart takes up to 90 seconds; connections wait for it in
          # systemd's socket.
          connect_timeout        = 10
          keep_alive_connections = 256
        }
      },
      { service = "http_status:404" },
    ]
  }
}

resource "cloudflare_dns_record" "cell" {
  for_each = var.hosts

  zone_id = var.zone_id
  name    = each.value
  type    = "CNAME"
  content = "${cloudflare_zero_trust_tunnel_cloudflared.cell[each.key].id}.cfargotunnel.com"
  proxied = true
  ttl     = 1 # automatic, the only one a proxied record takes
  comment = "Envelope Cloud (infra/cloudflare)"
}

# The token a cell's cloudflared signs in with goes straight from Cloudflare to
# Parameter Store. Read by tofu, it would be in the state.
resource "terraform_data" "token" {
  for_each = var.hosts

  triggers_replace = [cloudflare_zero_trust_tunnel_cloudflared.cell[each.key].id]

  provisioner "local-exec" {
    command = "${path.module}/../../scripts/cloud/tunnel-token.sh \"$ACCOUNT\" \"$TUNNEL\" \"$CELL\""
    environment = {
      ACCOUNT       = var.account_id
      TUNNEL        = cloudflare_zero_trust_tunnel_cloudflared.cell[each.key].id
      CELL          = each.key
      ENVELOPE_NAME = var.name
      AWS_REGION    = var.region
    }
  }
}
