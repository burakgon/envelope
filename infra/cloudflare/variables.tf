variable "account_id" {
  description = "The Cloudflare account: the first part of the dashboard's address."
  type        = string
  validation {
    condition     = can(regex("^[0-9a-f]{32}$", var.account_id))
    error_message = "A Cloudflare account id has 32 hexadecimal digits."
  }
}

variable "zone_id" {
  description = "The zone the host names are in: on its overview page."
  type        = string
  validation {
    condition     = can(regex("^[0-9a-f]{32}$", var.zone_id))
    error_message = "A Cloudflare zone id has 32 hexadecimal digits."
  }
}

variable "name" {
  description = "As in infra/aws."
  type        = string
  default     = "envelope"
}

variable "region" {
  description = "Where infra/aws is, for the tunnels' tokens."
  type        = string
  default     = "eu-central-1"
}

variable "hosts" {
  description = <<-EOT
    The host name of each cell of infra/aws. One level below the zone
    (envelope.example.com, not a.envelope.example.com): Cloudflare's free
    certificate covers no more.
  EOT
  type        = map(string)
  validation {
    condition     = length(var.hosts) > 0 && alltrue([for host in values(var.hosts) : can(regex("^[a-z0-9-]+(\\.[a-z0-9-]+)+$", host))])
    error_message = "At least one, and host names only: no https:// and no path."
  }
}

variable "contact" {
  description = "An address in the zone for people to write to, the same as `contact` in infra/aws. Empty: none is made."
  type        = string
  default     = ""
}

variable "alarms" {
  description = "An address in the zone for alarms, one of `alarm_emails` in infra/aws. Empty: none is made."
  type        = string
  default     = ""
  validation {
    condition     = var.alarms == "" || (var.contact_to != "" && var.alarms != var.contact)
    error_message = "alarms is an address of its own, and needs contact_to."
  }
}

variable "contact_to" {
  description = "Where mail to both goes: an address that is verified in the account's Email Routing."
  type        = string
  default     = ""
  validation {
    condition     = (var.contact == "") == (var.contact_to == "")
    error_message = "contact and contact_to belong together."
  }
}
