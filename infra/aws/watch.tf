# Logs, a few numbers and who is told. The numbers are lines in the logs that
# CloudWatch turns into metrics (its "embedded metric format"), so nothing on
# the machine needs the right to write metrics and each costs its 30 cents only:
#
#   machine.log   infra/machine/envelope-health, once a minute
#   server.log    the service itself, once a minute

locals {
  logs = {
    for pair in setproduct(keys(var.cells), ["server", "machine", "journal"]) :
    "${pair[0]}/${pair[1]}" => { cell = pair[0], log = pair[1] }
  }

  # What is wrong, when, for every cell.
  alarms = {
    not-ready = {
      text   = "The service does not answer /readyz, or the machine is silent. Logs: journal, then server."
      metric = "Ready", statistic = "Minimum", below = 1, minutes = 5, of = 4, missing = "breaching"
    }
    tunnel-down = {
      text   = "cloudflared has no connection to Cloudflare: nobody reaches the service."
      metric = "TunnelReady", statistic = "Minimum", below = 1, minutes = 5, of = 4, missing = "breaching"
    }
    replication-behind = {
      text   = "Changes to a mailbox have waited over ten minutes to be copied to S3. Do not replace the machine now."
      metric = "ReplicationLag", statistic = "Maximum", above = 600, minutes = 5, of = 5, missing = "notBreaching"
    }
    errors = {
      text   = "The service answers requests with errors of its own (5xx)."
      metric = "ServerErrors", statistic = "Sum", above = 5, minutes = 10, of = 5, missing = "notBreaching"
    }
    disk-full = {
      text   = "The mailboxes' volume is over 80 % full: raise `volume` for this cell and apply."
      metric = "DiskUsed", statistic = "Maximum", above = 80, minutes = 15, of = 15, missing = "notBreaching"
    }
    system-disk-full = {
      text   = "The system's disk is over 85 % full."
      metric = "SystemDiskUsed", statistic = "Maximum", above = 85, minutes = 15, of = 15, missing = "notBreaching"
    }
    # From 70 % of what it may have on, the service leaves mailboxes closed that
    # nobody looks at, and they get no mail (crates/envelope-rooms/src/memory.rs).
    # With the rest of the system that is 66 % of 8 GB, and 71 % of 4 GB.
    memory-full = {
      text   = "Over 65 % of memory is used. Soon mailboxes that nobody looks at are closed and get no mail: time for a larger `type`."
      metric = "MemoryUsed", statistic = "Average", above = 65, minutes = 15, of = 10, missing = "notBreaching"
    }
    refused = {
      text   = "People are turned away, because no more mailboxes fit in this machine's memory: take the next larger `type`."
      metric = "Refused", statistic = "Sum", above = 0, minutes = 5, of = 2, missing = "notBreaching"
    }
  }

  cell_alarms = merge([
    for cell in keys(var.cells) : {
      for name, alarm in local.alarms : "${cell}/${name}" => merge({ below = null, above = null }, alarm, { cell = cell, name = name })
    }
  ]...)

  # Lines in the logs of which one is an alarm.
  lines = {
    # Nobody's mail there syncs any more, and only a person can help.
    client-refused = {
      text   = "Google or Microsoft refuses the service's client secret, which may have expired: scripts/cloud/secrets.sh set (README, \"Secrets\")."
      metric = "OAuthClientRefused", log = "server", says = "this server's OAuth client is refused"
    }
    # It is back within seconds, too soon for `not-ready`.
    crashed = {
      text   = "The service ended by itself and was started again. The journal says how: `signal`, `exit-code`, or `oom-kill` when it had too little memory."
      metric = "Crashed", log = "journal", says = "envelope-server.service: Failed with result"
    }
  }

  cell_lines = merge([
    for cell in keys(var.cells) : {
      for name, line in local.lines : "${cell}/${name}" => merge(line, { cell = cell, name = name })
    }
  ]...)

  # What only EC2 can see from outside.
  machine_alarms = merge([
    for cell, settings in var.cells : merge({
      "${cell}/hardware" = {
        cell   = cell, name = "hardware", metric = "StatusCheckFailed_System"
        text   = "The hardware under the machine fails. EC2 moves it to another by itself."
        above  = 0, seconds = 60, periods = 3
        action = []
      }
      "${cell}/system" = {
        cell   = cell, name = "system", metric = "StatusCheckFailed_Instance"
        text   = "The machine's system does not answer. It is being restarted."
        above  = 0, seconds = 60, periods = 5
        action = ["arn:aws:automate:${var.region}:ec2:reboot"]
      }
      "${cell}/volume" = {
        cell   = cell, name = "volume", metric = "StatusCheckFailed_AttachedEBS"
        text   = "A volume of the machine does not take reads or writes."
        above  = 0, seconds = 60, periods = 5
        action = []
      }
      }, startswith(settings.type, "t") ? {
      "${cell}/credits" = {
        cell   = cell, name = "credits", metric = "CPUSurplusCreditsCharged"
        text   = "The machine works more than its type includes, which now costs extra ($0.05 per core and hour). If it stays so, look at m9g.large, whose price includes all of it."
        above  = 0, seconds = 3600, periods = 1
        action = []
      }
    } : {})
  ]...)
}

resource "aws_cloudwatch_log_group" "cell" {
  for_each = local.logs

  name              = "/${var.name}/${each.key}"
  retention_in_days = 30
  tags              = { Cell = each.value.cell }
}

resource "aws_sns_topic" "alarms" {
  name = "${var.name}-alarms"
}

data "aws_iam_policy_document" "alarms_topic" {
  statement {
    actions   = ["sns:Publish"]
    resources = [aws_sns_topic.alarms.arn]
    principals {
      type        = "Service"
      identifiers = ["cloudwatch.amazonaws.com", "budgets.amazonaws.com"]
    }
    condition {
      test     = "StringEquals"
      variable = "aws:SourceAccount"
      values   = [var.account_id]
    }
  }
}

resource "aws_sns_topic_policy" "alarms" {
  arn    = aws_sns_topic.alarms.arn
  policy = data.aws_iam_policy_document.alarms_topic.json
}

resource "aws_sns_topic_subscription" "alarms" {
  for_each = toset(var.alarm_emails)

  topic_arn = aws_sns_topic.alarms.arn
  protocol  = "email"
  endpoint  = each.key
}

resource "aws_cloudwatch_metric_alarm" "service" {
  for_each = local.cell_alarms

  alarm_name        = "${var.name}-${each.value.cell}-${each.value.name}"
  alarm_description = each.value.text

  namespace   = "Envelope"
  metric_name = each.value.metric
  dimensions  = { Cell = each.value.cell }
  statistic   = each.value.statistic
  period      = 60

  comparison_operator = each.value.below != null ? "LessThanThreshold" : "GreaterThanThreshold"
  threshold           = coalesce(each.value.below, each.value.above)
  evaluation_periods  = each.value.minutes
  datapoints_to_alarm = each.value.of
  treat_missing_data  = each.value.missing

  alarm_actions = [aws_sns_topic.alarms.arn]
  ok_actions    = [aws_sns_topic.alarms.arn]
}

resource "aws_cloudwatch_metric_alarm" "machine" {
  for_each = local.machine_alarms

  alarm_name        = "${var.name}-${each.value.cell}-${each.value.name}"
  alarm_description = each.value.text

  namespace   = "AWS/EC2"
  metric_name = each.value.metric
  dimensions  = { InstanceId = aws_instance.cell[each.value.cell].id }
  statistic   = "Maximum"
  period      = each.value.seconds

  comparison_operator = "GreaterThanThreshold"
  threshold           = each.value.above
  evaluation_periods  = each.value.periods
  treat_missing_data  = "notBreaching"

  alarm_actions = concat([aws_sns_topic.alarms.arn], each.value.action)
  ok_actions    = [aws_sns_topic.alarms.arn]
}

resource "aws_cloudwatch_log_metric_filter" "line" {
  for_each = local.cell_lines

  name           = each.value.name
  log_group_name = aws_cloudwatch_log_group.cell["${each.value.cell}/${each.value.log}"].name
  pattern        = "\"${each.value.says}\""

  metric_transformation {
    namespace = "Envelope"
    name      = "${each.value.metric}-${each.value.cell}"
    value     = "1"
  }
}

resource "aws_cloudwatch_metric_alarm" "line" {
  for_each = local.cell_lines

  alarm_name        = "${var.name}-${each.value.cell}-${each.value.name}"
  alarm_description = each.value.text

  namespace   = "Envelope"
  metric_name = aws_cloudwatch_log_metric_filter.line[each.key].metric_transformation[0].name
  statistic   = "Sum"
  period      = 300

  comparison_operator = "GreaterThanThreshold"
  threshold           = 0
  evaluation_periods  = 1
  treat_missing_data  = "notBreaching"

  alarm_actions = [aws_sns_topic.alarms.arn]
  ok_actions    = [aws_sns_topic.alarms.arn]
}

# Counts what is tagged Project=envelope. The tag has to be switched on once in
# the billing settings (README, "Setting it up"); until then it stays at zero.
resource "aws_budgets_budget" "monthly" {
  name         = var.name
  budget_type  = "COST"
  limit_amount = format("%.1f", var.monthly_budget)
  limit_unit   = "USD"
  time_unit    = "MONTHLY"

  cost_filter {
    name   = "TagKeyValue"
    values = ["user:Project$${var.name}"]
  }

  notification {
    comparison_operator       = "GREATER_THAN"
    threshold                 = 80
    threshold_type            = "PERCENTAGE"
    notification_type         = "ACTUAL"
    subscriber_sns_topic_arns = [aws_sns_topic.alarms.arn]
  }
  notification {
    comparison_operator       = "GREATER_THAN"
    threshold                 = 100
    threshold_type            = "PERCENTAGE"
    notification_type         = "FORECASTED"
    subscriber_sns_topic_arns = [aws_sns_topic.alarms.arn]
  }

  depends_on = [aws_sns_topic_policy.alarms]
}
