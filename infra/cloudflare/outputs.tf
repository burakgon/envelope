output "tunnels" {
  description = "The tunnel of each cell, for scripts/cloud/tunnel-token.sh."
  value       = { for cell, tunnel in cloudflare_zero_trust_tunnel_cloudflared.cell : cell => tunnel.id }
}
