variable "account_id" {
  description = "The AWS account this belongs in. Nothing is done in any other."
  type        = string
  validation {
    condition     = can(regex("^[0-9]{12}$", var.account_id))
    error_message = "An AWS account id has 12 digits."
  }
}

variable "region" {
  description = "Where everything is."
  type        = string
  default     = "eu-central-1"
}

variable "name" {
  description = "The first word of every name, and the value of the Project tag."
  type        = string
  default     = "envelope"
  validation {
    condition     = can(regex("^[a-z][a-z0-9-]{1,19}$", var.name))
    error_message = "Up to 20 lower-case letters, digits and dashes."
  }
}

variable "public_url" {
  description = "Where people reach the service, without a path: https://envelope.example.com"
  type        = string
  validation {
    condition     = can(regex("^https://[a-z0-9.-]+$", var.public_url))
    error_message = "https:// and a host name, without a path or a slash at the end."
  }
}

variable "cells" {
  description = <<-EOT
    The machines: type (arm64), availability zone (its letter) and gigabytes for
    mailboxes. A volume can grow, never shrink; another zone makes a new one.
  EOT
  type = map(object({
    type   = optional(string, "t9g.medium")
    zone   = optional(string, "a")
    volume = optional(number, 30)
  }))
  default = { a = {} }

  validation {
    condition     = alltrue([for cell in keys(var.cells) : can(regex("^[a-z][a-z0-9]{0,7}$", cell))])
    error_message = "A cell's name is a letter and up to seven letters or digits."
  }
  validation {
    condition     = alltrue([for cell in values(var.cells) : contains(["a", "b", "c"], cell.zone)])
    error_message = "A zone is a, b or c."
  }
  validation {
    condition     = alltrue([for cell in values(var.cells) : can(regex("^[a-z]+[0-9]+g[a-z]*\\.", cell.type))])
    error_message = "Releases are built for arm64: a Graviton type, such as t9g.medium or m9g.large."
  }
}

variable "vpc_cidr" {
  description = "The network's addresses: a /20 that nothing else in the account uses."
  type        = string
  default     = "10.72.0.0/20"
}

variable "sign_ups" {
  description = "Who may open an account: open, invite or closed."
  type        = string
  default     = "invite"
  validation {
    condition     = contains(["open", "invite", "closed"], var.sign_ups)
    error_message = "open, invite or closed."
  }
}

variable "operator" {
  description = "Who runs the service, for /privacy and /terms. Empty: the pages name nobody."
  type        = string
  default     = ""
}

variable "contact" {
  description = "How to reach them, for /privacy and /terms. Empty: the pages give no address."
  type        = string
  default     = ""
}

variable "place" {
  description = "Where the data is, for /privacy and /terms."
  type        = string
  default     = "Frankfurt, Germany"
}

variable "log" {
  description = "How much the service logs (ENVELOPE_LOG)."
  type        = string
  default     = "info"
}

variable "alarm_emails" {
  description = "Who gets alarms and the budget's warnings. Each address has to confirm once."
  type        = list(string)
  default     = []
}

variable "monthly_budget" {
  description = "US dollars a month; a warning at 80 % and when the forecast passes it."
  type        = number
  default     = 70
}

variable "old_versions_days" {
  description = "How long overwritten and deleted objects of mailboxes can be brought back."
  type        = number
  default     = 7
}

variable "github_subjects" {
  description = <<-EOT
    The GitHub Actions jobs that may deploy, as the "sub" of their tokens. None:
    no role is made. Repositories made since July 2026 have ids in it:
    gh api repos/OWNER/REPO --jq '"repo:\(.owner.login)@\(.owner.id)/\(.name)@\(.id):environment:cloud"'
  EOT
  type        = list(string)
  default     = []
  validation {
    condition     = alltrue([for s in var.github_subjects : can(regex("^repo:[^*?]+:environment:[^*?]+$", s))])
    error_message = "repo:…:environment:…, without wildcards: a branch or a pull request must not deploy."
  }
}

variable "protect" {
  description = "Refuses to delete mailboxes, accounts and keys. Off only to tear everything down."
  type        = bool
  default     = true
}
