# A network of its own. Machines dial out (mail servers, Cloudflare, AWS) and
# nothing dials in, so there is no NAT gateway to pay for: each has a public
# address, and a security group without a single way in.

resource "aws_vpc" "main" {
  cidr_block                       = var.vpc_cidr
  assign_generated_ipv6_cidr_block = true
  enable_dns_support               = true
  enable_dns_hostnames             = true
  tags                             = { Name = var.name }
}

resource "aws_internet_gateway" "main" {
  vpc_id = aws_vpc.main.id
  tags   = { Name = var.name }
}

locals {
  zones = { a = 0, b = 1, c = 2 }
}

resource "aws_subnet" "public" {
  for_each = local.zones

  vpc_id                          = aws_vpc.main.id
  availability_zone               = "${var.region}${each.key}"
  cidr_block                      = cidrsubnet(var.vpc_cidr, 4, each.value)
  ipv6_cidr_block                 = cidrsubnet(aws_vpc.main.ipv6_cidr_block, 8, each.value)
  assign_ipv6_address_on_creation = true
  tags                            = { Name = "${var.name}-${each.key}" }
}

resource "aws_route_table" "public" {
  vpc_id = aws_vpc.main.id
  tags   = { Name = var.name }
}

resource "aws_route" "ipv4" {
  route_table_id         = aws_route_table.public.id
  destination_cidr_block = "0.0.0.0/0"
  gateway_id             = aws_internet_gateway.main.id
}

resource "aws_route" "ipv6" {
  route_table_id              = aws_route_table.public.id
  destination_ipv6_cidr_block = "::/0"
  gateway_id                  = aws_internet_gateway.main.id
}

resource "aws_route_table_association" "public" {
  for_each = aws_subnet.public

  subnet_id      = each.value.id
  route_table_id = aws_route_table.public.id
}

# Mailboxes go to S3 without leaving AWS's network, for nothing.
resource "aws_vpc_endpoint" "s3" {
  vpc_id            = aws_vpc.main.id
  service_name      = "com.amazonaws.${var.region}.s3"
  vpc_endpoint_type = "Gateway"
  route_table_ids   = [aws_route_table.public.id]
  tags              = { Name = "${var.name}-s3" }
}

resource "aws_security_group" "cell" {
  name        = "${var.name}-cell"
  description = "Nothing in, everything out: mail servers listen where they like"
  vpc_id      = aws_vpc.main.id
  tags        = { Name = "${var.name}-cell" }
}

resource "aws_vpc_security_group_egress_rule" "ipv4" {
  security_group_id = aws_security_group.cell.id
  description       = "Mail servers, Cloudflare and AWS"
  ip_protocol       = "-1"
  cidr_ipv4         = "0.0.0.0/0"
}

resource "aws_vpc_security_group_egress_rule" "ipv6" {
  security_group_id = aws_security_group.cell.id
  description       = "Mail servers, Cloudflare and AWS"
  ip_protocol       = "-1"
  cidr_ipv6         = "::/0"
}

# The group a machine would land in by mistake: it lets nothing through.
resource "aws_default_security_group" "unused" {
  vpc_id = aws_vpc.main.id
  tags   = { Name = "${var.name}-unused" }
}
