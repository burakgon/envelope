output "cells" {
  description = "The machines and the addresses mail servers see them at."
  value = { for cell, machine in aws_instance.cell : cell => {
    instance = machine.id
    ipv4     = aws_eip.cell[cell].public_ip
    ipv6     = tolist(aws_network_interface.cell[cell].ipv6_addresses)
  } }
}

output "accounts_cluster" {
  description = "The DSQL cluster, for scripts/cloud/database.sh."
  value       = aws_dsql_cluster.accounts.identifier
}

output "cell_role" {
  description = "Who the machines are."
  value       = aws_iam_role.cell.arn
}

output "github_role" {
  description = "For the repository's variable CLOUD_DEPLOY_ROLE."
  value       = one(aws_iam_role.github[*].arn)
}
