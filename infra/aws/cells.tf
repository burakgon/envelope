# A cell: one machine and the volume its mailboxes are open on. The machine is
# disposable; `-replace` puts a new one on the same addresses and volume.

data "aws_ssm_parameter" "al2023" {
  name = "/aws/service/ami-amazon-linux-latest/al2023-ami-kernel-default-arm64"
}

# The addresses outlive the machine: mail providers know the cell by them, and
# the key of the mailboxes answers to no others (keys.tf).
resource "aws_network_interface" "cell" {
  for_each = var.cells

  description        = "${var.name}-${each.key}"
  subnet_id          = aws_subnet.public[each.value.zone].id
  security_groups    = [aws_security_group.cell.id]
  ipv6_address_count = 1
  tags               = { Name = "${var.name}-${each.key}", Cell = each.key }
}

resource "aws_eip" "cell" {
  for_each = var.cells

  domain            = "vpc"
  network_interface = aws_network_interface.cell[each.key].id
  tags              = { Name = "${var.name}-${each.key}", Cell = each.key }

  depends_on = [aws_internet_gateway.main]
}

# Everything on it is in S3 too, seconds later. It is kept so that a new
# machine opens mailboxes at once instead of fetching them all.
resource "aws_ebs_volume" "mailboxes" {
  for_each = var.cells

  availability_zone = "${var.region}${each.value.zone}"
  type              = "gp3"
  size              = each.value.volume
  encrypted         = true
  final_snapshot    = true
  tags              = { Name = "${var.name}-${each.key}-mailboxes", Cell = each.key }
}

resource "aws_instance" "cell" {
  for_each = var.cells

  ami                  = data.aws_ssm_parameter.al2023.insecure_value
  instance_type        = each.value.type
  iam_instance_profile = aws_iam_instance_profile.cell.name

  primary_network_interface {
    network_interface_id = aws_network_interface.cell[each.key].id
  }

  # Credentials of the machine answer only to requests that begin with a PUT,
  # and never past the machine itself.
  metadata_options {
    http_endpoint               = "enabled"
    http_tokens                 = "required"
    http_put_response_hop_limit = 1
    instance_metadata_tags      = "disabled"
  }

  root_block_device {
    volume_type = "gp3"
    volume_size = 10
    encrypted   = true
    tags        = merge(local.tags, { Name = "${var.name}-${each.key}-system", Cell = each.key })
  }

  # Moved to other hardware by EC2 when its own fails; watch.tf restarts it
  # when the system hangs.
  maintenance_options {
    auto_recovery = "default"
  }

  # A first sync of a large mailbox takes minutes, not hours, and at worst the
  # difference is about $58 a month for two cores at full load without a pause;
  # an alarm tells when it begins to cost.
  dynamic "credit_specification" {
    for_each = startswith(each.value.type, "t") ? ["unlimited"] : []
    content {
      cpu_credits = credit_specification.value
    }
  }

  user_data = templatefile("${path.module}/user-data.sh.tftpl", {
    cell       = each.key
    region     = var.region
    parameters = local.parameters
    releases   = aws_s3_bucket.releases.bucket
    volume     = aws_ebs_volume.mailboxes[each.key].id
    script     = file("${path.module}/../machine/envelope-release")
  })

  tags = { Name = "${var.name}-${each.key}", Cell = each.key }

  lifecycle {
    # Both matter to a new machine only. A newer system image comes with
    # -replace; the running one updates itself.
    ignore_changes = [ami, user_data]
  }

  # Its first steps need the way out, its role and what the role reads.
  depends_on = [
    aws_eip.cell,
    aws_route.ipv4,
    aws_route.ipv6,
    aws_route_table_association.public,
    aws_vpc_endpoint.s3,
    aws_iam_role_policy.cell,
    aws_ssm_parameter.settings,
    aws_ssm_parameter.secrets,
    aws_ssm_parameter.release,
    aws_cloudwatch_log_group.cell,
  ]
}

resource "aws_volume_attachment" "mailboxes" {
  for_each = var.cells

  device_name = "/dev/sdf"
  volume_id   = aws_ebs_volume.mailboxes[each.key].id
  instance_id = aws_instance.cell[each.key].id
  # Shutting down replicates what is left and unmounts the volume.
  stop_instance_before_detaching = true
}
