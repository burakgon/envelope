# Envelope Cloud on AWS and Cloudflare

How the service is run: what there is, what it costs, and what to do with it. How it works inside is in
[docs/CLOUD.md](../docs/CLOUD.md).

- [What is there](#what-is-there)
- [What it costs](#what-it-costs)
- [Setting it up](#setting-it-up)
- [Deploying and going back](#deploying-and-going-back)
- [Secrets](#secrets)
- [Logs, numbers and alarms](#logs-numbers-and-alarms)
- [When something is wrong](#when-something-is-wrong)
- [Another cell](#another-cell)
- [Tearing it down](#tearing-it-down)

## What is there

```
 people, agents ──► Cloudflare ──tunnel──► cloudflared ─► envelope-server ─► mail servers
                    (DNS, TLS, cache        └──────── cell "a": one EC2 machine ────────┘
                     of /assets/)                 │             │               │
                                             S3 mailboxes   Aurora DSQL    KMS, Parameter Store,
                                             (the truth)    (accounts)     CloudWatch
```

| | |
| --- | --- |
| `aws/` | The network, the machines, buckets, keys, the accounts' database, settings, alarms (OpenTofu) |
| `cloudflare/` | The tunnel, the DNS record, and rules for our host name only (OpenTofu, a state of its own) |
| `machine/` | What a release brings along to set up the machine it lands on |
| `../scripts/cloud/` | Building, deploying, secrets, the database's role |

- **A machine has no open port.** cloudflared dials out to Cloudflare. People get in by Session Manager; there is no SSH.
- **A machine is disposable.** Its first start fetches the release the cell runs, and that sets up the rest. Mailboxes
  are on a volume that outlives it, and in S3, from where a new volume fills itself.
- **What a stolen credential is worth.** The machine's role reads only this project's parameters. The mailboxes' bucket
  takes it only from our network, and their key only from the machine's own addresses, for one person at a time.
- **The service cannot reach private networks**, whatever address somebody types in: its own guard looks first, and
  systemd's firewall (`IPAddressDeny`) stands behind it.
- **Of a deleted account nothing is left after 30 days**: old versions of objects go after 7 days, logs, backups and
  point-in-time recovery after 30. A single message, or a mail account that somebody removes, is overwritten in the
  mailbox's database at once; single words can stay in its search index for a while. S3 keeps older pieces of the
  database, encrypted, until it is copied as a whole again, and about a week longer. Where little happens that can take
  until the account is deleted. `/privacy` says both, so change it together with this.

## What it costs

On-demand prices of Frankfurt from AWS's price list on 25 December 2026, without tax, for a month of 730 hours and
about ten mailboxes in use:

| | | $ a month |
| --- | --- | ---: |
| Machine | `t9g.medium`, 730 h × 0.04762 | 34.76 |
| Disks | 10 + 30 GB × 0.0952 | 3.81 |
| Its public IPv4 address | 730 h × 0.005 | 3.65 |
| Metrics | 10 × 0.30 | 3.00 |
| KMS keys | 2 × 1.00 (each gets a dollar dearer with its first two yearly rotations) | 2.00 |
| Alarms | 14 × 0.10 | 1.40 |
| Writing to S3 | 10 mailboxes × 173 a day × 30.4 days × 0.0054 per 1,000 | 0.28 |
| Logs | 1 GB × (0.63 + 0.0324) | 0.66 |
| Keeping mailboxes in S3 | 20 GB × 0.0245 | 0.49 |
| Backups of the accounts | 1 GB × 0.12 | 0.12 |
| Aurora DSQL | up to 100,000 DPU and 1 GB a month are free (once for all accounts of an organization) | 0.00 |
| Cloudflare | Free plan | 0.00 |
| | | **50.17** |

What can come on top:

- **A machine that works all the time.** `t9g.medium` includes a fifth of its two cores; beyond that a core costs $0.05
  an hour, at most 2 × 0.8 × 730 × 0.05 = $58.40 a month. An alarm tells when it begins. `m9g.large` has twice the
  memory and all of its cores for $85.57 instead of $34.76, which makes about $101 in all.
- **Traffic out of AWS**: $0.09 a GB after the 100 GB a month that are free for the whole account. Mail that comes in
  costs nothing, nor does S3 (it has an endpoint in our network).
- **Point-in-time recovery** of the accounts: $0.135 for each GB a month.

A budget warns at 80 % of `monthly_budget` ($70), and when the month is expected to pass it.

### How many people a cell carries

| | People | |
| --- | --- | --- |
| `t9g.medium`, 4 GB | 1,000 | measured on 2026-12-25 with `scripts/load`; 1,300 by calculation |
| `m9g.large`, 8 GB | 2,500 | calculated from its memory, not measured |

That is everybody who was there in the last 30 days: the server keeps their mailboxes running, whether a device is
connected or not. Memory runs out first. A mailbox takes 0.6 MiB of it at rest, whatever the number of messages in it, and
1.8 MiB on a normal morning, when everybody is connected and one in five clicks every ten seconds. The processor is then
at 0.05 of one core. More numbers are in `docs/CLOUD.md`, "What a machine carries".

The server may have 88 % of the machine's memory. From 70 % of that on it opens no mailbox by itself, and from 75 % on it
closes those nobody looks at. They get no new mail until there is room again or their person comes back. From 85 % on,
people whose mailbox is not open are turned away (alarm `refused`). With the numbers above, a normal morning stays below
70 %. Take the larger type when `memory-full` comes, which is before any of this, or when `Mailboxes` gets near them. A
document that an agent reads is opened by a process of its own, which may take 640 MB for some seconds, two of them at a
time. When there is no memory left, that process goes first and the server stays.

When very many come in the same seconds it gets tight, but holds. 2,000 devices at once took a server with 3,350 MiB to
3,019 at most, in four tries out of four, and the app opened after 5 seconds instead of 0.2. Without
`MIMALLOC_ALLOW_THP=0` in `envelope-server.service` the system ended the server, so that line has to stay.

## Setting it up

You need the AWS CLI 2 with credentials that may do everything in the account, `jq`, `bun`, `rustup`, and OpenTofu 1.13:
`export PATH=$(scripts/cloud/tools.sh tofu):$PATH` gets it, checked. Everything is run from the root of the repository,
with `export AWS_PROFILE=…` set.

**1. A bucket for tofu's state**, which also writes `infra/backend.hcl`:

```sh
scripts/cloud/bootstrap.sh
```

**2. AWS.** The account needs room for one more VPC and one more Elastic IP address in the region.

```sh
cp infra/aws/terraform.tfvars.example infra/aws/terraform.tfvars     # and fill it in
tofu -chdir=infra/aws init -backend-config=../backend.hcl
tofu -chdir=infra/aws plan -out=first.tfplan
tofu -chdir=infra/aws apply first.tfplan
```

Each address in `alarm_emails` gets a mail to confirm. The alarms `not-ready` and `tunnel-down` are on until the service
runs and can be reached, which is right.

**3. The accounts' database.** Makes the role the machines connect as and a schema that is its own. The service makes
the tables when it starts, and cannot touch anything else.

```sh
scripts/cloud/database.sh
```

It also switches on point-in-time recovery, which the AWS CLI knows since 2.43.7. With an older one it says that recovery
is not on: update the CLI and run it again.

**4. Secrets**, as far as you have them ([below](#secrets)); at least:

```sh
scripts/cloud/secrets.sh new-vapid-key
scripts/cloud/secrets.sh set ENVELOPE_INVITES        # codes, comma separated
```

**5. The first release.** Afterwards the service runs, and nobody can reach it yet.

```sh
scripts/cloud/build.sh
scripts/cloud/deploy.sh target/cloud/envelope-<version>-arm64.tar.gz
```

**6. Cloudflare.** Make a token at *My Profile → API Tokens → Create Custom Token*, for the one zone and the one account,
with these permissions, and put it in `CLOUDFLARE_API_TOKEN`:

| | |
| --- | --- |
| Account | Cloudflare Tunnel: Edit |
| Zone | DNS: Edit · Config Rules: Edit · Cache Rules: Edit · Transform Rules: Edit · Zone WAF: Edit · Bot Management: Read · Email Routing Rules: Edit (for an address of the service's own) |

The Global API Key works too (`CLOUDFLARE_EMAIL` and `CLOUDFLARE_API_KEY`), but it can do anything to every zone and does
not end by itself.

A zone has *one* list of rules of each kind, and tofu would put ours in the place of one that is there. So look first.
This only reads:

```sh
scripts/cloud/check-zone.sh <zone id> envelope.example.com
```

It has to show no rules of the kinds `http_config_settings`, `http_request_cache_settings`,
`http_request_firewall_custom` and `http_response_headers_transform` but those named `envelope`, no DNS record of that
name, and `fight_mode: false`: Bot Fight Mode challenges agents, and no rule can keep it from them. `ai_user` and
everything in `ai_agents` have to be `disabled`, which means that agents are not blocked. Tofu refuses as well when
somebody else's rules are there; then move them into `cloudflare/rules.tf`.

```sh
cp infra/cloudflare/terraform.tfvars.example infra/cloudflare/terraform.tfvars     # and fill it in
tofu -chdir=infra/cloudflare init -backend-config=../backend.hcl
tofu -chdir=infra/cloudflare plan -out=first.tfplan
tofu -chdir=infra/cloudflare apply first.tfplan      # puts the tunnel's token into Parameter Store
scripts/cloud/deploy.sh --again                      # the machine takes it
curl https://envelope.example.com/readyz
```

From now on, rules that somebody adds to the zone in the dashboard land in the same lists, and tofu wants to remove them
again. Its plan shows that: move them into `rules.tf` first.

**7. Addresses for people and for alarms**, if the zone's mail is at Cloudflare: *Email → Email Routing* is on, and your
own address is verified there. Put `contact`, `alarms` and `contact_to` into `infra/cloudflare/terraform.tfvars`, and the
first two into `contact` and `alarm_emails` in `infra/aws/terraform.tfvars`. Apply Cloudflare first: AWS sends a mail to
the address for alarms, and no alarm reaches anybody before the link in it is opened. `/privacy` and `/terms` show the
address for people once the service has started again (`scripts/cloud/deploy.sh --again`).

**8. Once, by hand:**

- *Billing → Cost allocation tags*: activate `Project`, in the management account if the account is part of an
  organization. Until then (and for a day after) the budget sees nothing.

### Deploying from GitHub

Off by default. Put the job's identity in `github_subjects` (its description says how to get it), apply, and set the
repository's variable `CLOUD_DEPLOY_ROLE` to `tofu -chdir=infra/aws output -raw github_role`. In the repository's settings
make an environment `cloud` with the people who have to agree to a deployment, and only `main` as its branch. Then
*Actions → Deploy cloud → Run workflow*. The role can upload a release and start the one command that installs it, and
nothing else.

The variable `CLOUD_CI` = `true` makes `cloud.yml` check the server, the build for arm64 and this directory in pull
requests.

## Deploying and going back

```sh
scripts/cloud/build.sh                                               # from the working tree as it is now
scripts/cloud/deploy.sh target/cloud/envelope-<version>-arm64.tar.gz # all cells, one after the other
scripts/cloud/deploy.sh --back                                       # what ran before
```

The machine checks the package against its checksum, switches to it, restarts the service and waits up to 90 seconds for
`/readyz`. If that does not come, it goes back to the release before **by itself**, and `deploy.sh` shows why and stops.
Connections wait in systemd's socket meanwhile: people notice a pause of about a second. A new cloudflared, or a new token
for it, cuts what is under way at that moment, for as long.

The last three releases stay on the machine, all of them in the bucket. To go further back, fetch one and deploy it:

```sh
aws s3 cp s3://envelope-releases-<account>/releases/envelope-<version>-arm64.tar.gz target/cloud/
```

**Going back takes the program back, not the mailboxes.** A new release changes nearly all of them as soon as it starts,
and an older server may not open them any more. So every package says in the file `schema` what its server makes of a
mailbox, and the oldest schema whose server can still work with that: `SCHEMA_VERSION` and `WORKS_FROM` in
`crates/envelope-core/src/db/mod.rs`. A step that only adds something leaves `WORKS_FROM` as it is, and going back works.
After one that raises it, the machine refuses older releases. If such a release does not come up, it stays all the same,
`deploy.sh` says so, and only a newer one that works helps: try it out well. A machine remembers the newest schema that
ever ran on it, a new machine only that of the release it starts with.

A release without that file is older than this check, and there is no way back to it.
The accounts' database knows no such check: there a release must only add, in a way that the one before gets along with.

Releases are built for `neoverse-n1`, which every Graviton since `t4g` runs. For Graviton5 alone:
`ENVELOPE_TARGET_CPU=neoverse-v3 scripts/cloud/build.sh`; such a release does not start on an older type.

`build.sh` first copies the tree to `target/cloud/tree` and builds from there. So editing goes on meanwhile, and the version
names exactly what is in the package: the commit, and a checksum of all files when they are not just that. To test first
what goes live, stop after the copy:

```sh
scripts/cloud/build.sh --freeze                                      # only copies
(cd target/cloud/tree && …)                                          # test it there
scripts/cloud/build.sh --frozen                                      # builds and packs what was copied
```

The server alone takes a quarter of an hour on a laptop, and minutes on a big arm64 machine with Amazon Linux 2023. Build
it there from the same copy, fetch it, and pack it here:

```sh
RUSTFLAGS='-C target-cpu=neoverse-n1' CARGO_PROFILE_RELEASE_STRIP=none LIBSQLITE3_FLAGS=-DOMIT_MEMLOCK \
  cargo build --release --locked --package envelope-server           # there, in the copy
ENVELOPE_SERVER=<the file> scripts/cloud/build.sh --frozen           # here
```

`build.sh` refuses a server that the machines could not run, that uses libraries of the system it was built on, or that
was built without the last of these settings. The version then ends in `-server.` and the start of its checksum.

## Secrets

```sh
scripts/cloud/secrets.sh list                                        # which are set, and since when
scripts/cloud/secrets.sh set ENVELOPE_GOOGLE_CLIENT_ID < <file>      # or without a file: it asks
scripts/cloud/secrets.sh set ENVELOPE_GOOGLE_CLIENT_SECRET < <file>
scripts/cloud/deploy.sh --again                                      # the service takes them when it starts
```

They are kept in Parameter Store, encrypted with a key of their own: the usual rights of a machine with Session Manager,
which can read every parameter in an account, do not open them. No value is in tofu's state, on a command line or on a
machine's disk. Tofu makes the empty places and never touches them again; `secrets.sh clear` empties one.

| | When it changes |
| --- | --- |
| `ENVELOPE_GOOGLE_CLIENT_ID`, `_SECRET` · `ENVELOPE_MICROSOFT_CLIENT_ID`, `_SECRET` | Nobody has to sign in again. Microsoft's secret ends after two years at most; an alarm tells when a provider refuses it. A provider needs both; one alone is left out, and the journal says so |
| `ENVELOPE_INVITES` | Codes that are gone from it stop working |
| `ENVELOPE_VAPID_PRIVATE_KEY` | Every browser has to subscribe to notifications again, so only if it leaked |
| `ENVELOPE_APPLE_PUSH_KEY` | Nobody notices. The team, the key's name and its file, with a colon between each: `printf '%s' "TEAM:NAME:$(tr -d '\n' < AuthKey_NAME.p8)" \| scripts/cloud/secrets.sh set ENVELOPE_APPLE_PUSH_KEY`. Without one, iPhones look for news themselves now and then |
| The tunnel's token | In Cloudflare's dashboard: the tunnel, *Refresh token*. Then `scripts/cloud/tunnel-token.sh <account id> <tunnel id> <cell>` (`tofu -chdir=infra/cloudflare output tunnels`) and `deploy.sh --again` |
| The KMS keys | Rotate by themselves every year; what older ones encrypted stays readable |

The other settings are variables of `infra/aws`: change them there, apply, and `deploy.sh --again`.

## People

Who has an account, and how to end one, in a shell on the machine ("Logs, numbers and alarms" says how to get one):

```sh
sudo /opt/envelope/current/machine/envelope-admin people          # a line for each: id, name, last seen, …
sudo /opt/envelope/current/machine/envelope-admin remove <id>     # asks for the word "delete"
sudo /opt/envelope/current/machine/envelope-admin may-invite <id> yes   # or no
```

Not by Run Command: AWS keeps what that prints for 30 days.

`remove` ends the account and deletes the key of its mailbox in the database at once. The service looks for such accounts
every five minutes and when it starts. Until then somebody who is signed in can go on. Then it ends their sessions, apps
and agents, and deletes the mailbox's files on the disk and in S3, which keeps deleted files for another 7 days.

With `may-invite <id> yes` somebody finds "Invite someone" in their settings, from the next time they open them. It makes
links that let one person in each. The codes in `ENVELOPE_INVITES` are for anybody, and need no person here.

## Logs, numbers and alarms

Three log groups for each cell in CloudWatch, kept for 30 days:

| | |
| --- | --- |
| `/envelope/a/server` | What the service writes to its output: a JSON object on each line |
| `/envelope/a/machine` | How the machine is, once a minute |
| `/envelope/a/journal` | The journal: starts, failures and panics of our units, and errors of the system |

The service's output goes to a file and not through the journal, because the agent wraps every line of the journal in JSON
of its own, and CloudWatch then no longer finds the metrics in it.

No log holds the address of a request, which can carry the name of a file or a code of a sign-in. The service writes none;
cloudflared does for each request that breaks off, and `envelope-tunnel.service` throws those lines away. Look again at what
it logs when `CLOUDFLARED` changes in `build.sh`. What stays on the machine is gone after 30 days as well. Cloudflare for
its part asks browsers to report failed requests to it, with their addresses (Network Error Logging). A rule in
`cloudflare/rules.tf` takes those headers away for our host.

Two lines a minute are metrics in CloudWatch's
[embedded metric format](https://docs.aws.amazon.com/AmazonCloudWatch/latest/monitoring/CloudWatch_Embedded_Metric_Format_Specification.html),
all in the namespace `Envelope` with the one dimension `Cell`. The line of the service (`crates/envelope-server/src/metrics.rs`),
here on several lines, has to be one:

```json
{"_aws": {"Timestamp": 1766682000000, "CloudWatchMetrics": [{
   "Namespace": "Envelope", "Dimensions": [["Cell"]], "Metrics": [
     {"Name": "ReplicationLag", "Unit": "Seconds"}, {"Name": "ServerErrors", "Unit": "Count"},
     {"Name": "Refused", "Unit": "Count"}, {"Name": "Mailboxes", "Unit": "Count"}, {"Name": "Devices", "Unit": "Count"}]}]},
 "Cell": "a", "ReplicationLag": 0, "ServerErrors": 0, "Refused": 0, "Mailboxes": 12, "Devices": 30}
```

| | | Alarm |
| --- | --- | --- |
| `ReplicationLag` | How long the oldest change that is not in S3 has waited, over all mailboxes | over 10 minutes, for 5 |
| `ServerErrors` | Answers with a status of 500 or more in this minute | over 5 a minute, 5 minutes out of 10 |
| `Refused` | How often somebody could not get into their mailbox in this minute, because no more fit in memory | any, 2 minutes out of 5 |
| `Mailboxes`, `Devices` | Running mailboxes and connected streams: how far the machine is from being too small | |
| `Ready`, `TunnelReady` | `/readyz` and cloudflared answer (`machine/envelope-health`) | 4 minutes out of 5 without, or silence |
| `DiskUsed`, `SystemDiskUsed`, `MemoryUsed` | Percent | over 80, 85 and 65 for a quarter of an hour |

EC2 itself has alarms for the hardware, the system (which it restarts), the volumes, and processor time beyond what the
type includes. Two more count lines in the logs: "this server's OAuth client is refused", and that the service ended by
itself, after which it is back within seconds. All go to the SNS topic `envelope-alarms`, and so to `alarm_emails`.
Until silence becomes an alarm it takes 7 to 8 minutes: a machine that is replaced or starts again meanwhile sets off
none.

A shell on the machine, and the service without Cloudflare (both need AWS's
[Session Manager plugin](https://docs.aws.amazon.com/systems-manager/latest/userguide/session-manager-working-with-install-plugin.html)):

```sh
aws ssm start-session --target <instance>            # tofu -chdir=infra/aws output cells
aws ssm start-session --target <instance> --document-name AWS-StartPortForwardingSession \
  --parameters portNumber=8080,localPortNumber=8080  # http://127.0.0.1:8080/readyz
```

There, `journalctl -u envelope-server -u envelope-settings -u envelope-tunnel` and `/var/log/envelope/server.log`. To stop
the service so that it stays stopped, stop what would start it as well:
`systemctl stop envelope-health.timer envelope-tunnel envelope-server.socket envelope-server`.

Security updates are installed at night, and what they concern is restarted, if need be the machine.

## When something is wrong

**Nobody gets through** (`tunnel-down`): people see Cloudflare's own page, "Cloudflare Tunnel error" with the number 1033,
and the app gets a status of 530 with a text that is not JSON. Why is in `/envelope/<cell>/journal`; the machine starts the
tunnel again by itself. The whole machine is back about 20 seconds after `aws ec2 reboot-instances`.

**The machine is broken, or should get a newer system image.** A new one, with the same addresses and the same volume:

```sh
tofu -chdir=infra/aws apply -replace='aws_instance.cell["a"]'
```

The old one is stopped first, which copies what is left to S3 (unless the alarm `replication-behind` is on: then wait, if
the machine still works). The new one sets itself up. Nobody can reach the service in between: in the drill of 25 December
2026, after a power cut, for 1 minute and 47 seconds. Nothing was lost.

**It is too small** ("How many people a cell carries"). Another `type` in `terraform.tfvars` restarts the machine. A
larger `volume` is there at once, and `deploy.sh --again` makes the file system as large.

**The volume is broken as well.** Then the new machine gets an empty one, and the mailboxes come back from S3:

```sh
tofu -chdir=infra/aws apply -replace='aws_instance.cell["a"]' -replace='aws_ebs_volume.mailboxes["a"]'
```

In the drill that took 3 minutes and 14 seconds. 74 of them went into a last snapshot of the old volume, which tofu waits
for. A mailbox with 180 MB of files was back in a second, with mail, drafts, settings, sessions and agents. What was
changed in the last 3 seconds before the power cut was lost.

The snapshot stays until somebody deletes it. Do that once all is well, and within 30 days: the mailboxes in it are also
those of people who delete their account meanwhile.

```sh
aws ec2 describe-snapshots --owner-ids self --filters Name=tag:Project,Values=envelope \
  --query 'Snapshots[].[SnapshotId,StartTime]' --output text
aws ec2 delete-snapshot --snapshot-id <id>
```

**Its zone is gone.** Take another `zone` and apply. The cell gets an empty volume there. This was not tried.

**A mailbox:**

- *Its files on the machine are damaged.* Stop the service, delete the directory `/var/lib/envelope/<id>`, start it: the
  newest state comes from S3. `<id>` is the person's in the database.
- *Its objects were deleted from the bucket.* They can be brought back for 7 days. The first command shows what was
  deleted since a point in time, the second undoes one deletion:

  ```sh
  aws s3api list-object-versions --bucket envelope-mailboxes-<account> --prefix mailboxes/<id>/ \
    --query "DeleteMarkers[?IsLatest && LastModified>='2026-12-25T10:00'].[Key,VersionId]" --output text
  aws s3api delete-object --bucket envelope-mailboxes-<account> --key <key> --version-id <version id>
  ```
- *An older state of it is wanted.* S3 has every state of the last 24 hours, and `envelope_replica::restore_at` builds
  the file as it was at a moment. There is no command for it yet.
- *The person deleted their account.* Then its key is gone, and without it nobody can read what S3 still has for 7 days.
  Only the backups of the accounts' database hold the encrypted key a while longer, for 30 days. There is no command to
  bring such a mailbox back, and that is intended.

**The accounts' database.** AWS Backup has a copy of every night, for 30 days, and point-in-time recovery any second. Both
restore into a *new* cluster: the copy of a night in the console, a moment like this (also for 30 days after the cluster
itself was deleted):

```sh
aws dsql create-cluster --deletion-protection-enabled --recovery-period-in-days 30 \
  --source 'pointInTime={sourceClusterIdentifier=<id>,target={timestamp=2026-12-25T10:00:00Z}}'
```

Then:

```sh
tofu -chdir=infra/aws state rm aws_dsql_cluster.accounts
tofu -chdir=infra/aws import aws_dsql_cluster.accounts <id of the new cluster>
tofu -chdir=infra/aws apply
scripts/cloud/database.sh
scripts/cloud/deploy.sh --again
```

It has the wrapped keys of the mailboxes. Somebody who came after the backup is not in it, and their mailbox cannot be
opened without it. So keep the old cluster, which stays until somebody deletes it by hand, for as long as anything can
be got from it.

And whoever deleted their account after the backup has one again. They asked for the opposite, so remove them once more
("People"). The log of each cell has their ids:

```sh
aws logs filter-log-events --log-group-name /envelope/a/server --filter-pattern '"account deleted"' \
  --start-time "$(date -d '2026-12-25 10:00' +%s)000" --query 'events[].message' --output text
```

## Another cell

```hcl
# infra/aws/terraform.tfvars
cells = {
  a = { type = "t9g.medium", zone = "a", volume = 30 }
  b = { type = "t9g.medium", zone = "b", volume = 30 }
}

# infra/cloudflare/terraform.tfvars
hosts = {
  a = "envelope.example.com"
  b = "envelope-b.example.com"
}
```

Apply both, and deploy. That is a second machine with a host name of its own, for another $48 a month. **What the server
does not do yet** is send a person to the cell their mailbox is on, so until it does, make the one machine larger instead.

## Tearing it down

Everybody's mail and accounts go with it, so it takes several steps:

1. `tofu -chdir=infra/cloudflare destroy`: nobody reaches the service any more, and the rest of the zone stays as it is.
2. `protect = false` in `infra/aws/terraform.tfvars`, and apply.
3. Empty the bucket `envelope-mailboxes-<account>`, all versions (the console has *Empty*). Tofu does not do that.
4. `tofu -chdir=infra/aws destroy`. The keys go 30 days later and can be kept until then; without them, nothing that is
   left somewhere can be read. The volumes leave a last snapshot each, to be deleted by hand ("When something is wrong").
5. The bucket `envelope-state-<account>`, by hand.
