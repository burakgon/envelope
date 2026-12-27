# Load and crash tests of Envelope Cloud

How many people one server carries, what they cost, and that nothing they did is lost when it dies. One program does
all of it, on one computer and without the internet:

- **a mail server** for thousands of made-up people (IMAP and SMTP over TLS). `p7.5000@load.test` is person 7 with
  5,000 messages; any password will do. The mail is made from its number each time it is asked for, not stored.
- **an S3 stand-in** that counts requests and bytes by kind and answers about as slowly as S3 does.
- **PostgreSQL** for the accounts, which writes every statement to its log, where they are counted.
- **the server** itself, with `systemd-run` held to two processors and 3,350 MB, as on the 4 GB machine of
  production, and started again when it dies.
- **people** who sign up with a passkey (made in code, no browser), add their mail account, keep the event stream
  open, read, archive, search, write, and have a second device.

It needs PostgreSQL's programs, `systemd-run`, `taskset`, and a server to test:

```sh
LIBSQLITE3_FLAGS=-DOMIT_MEMLOCK cargo build --release -p envelope-server # as scripts/cloud/build.sh does
cd scripts/load && cargo build --release
alias load="$PWD/target/release/envelope-load"
```

It is a workspace of its own, so that building Envelope does not build it.

## Measuring

`load up` starts everything and stays; the other commands talk to it from a second terminal, one after another.

```sh
load up --cpus 20,21 --bin ../../target/release/envelope-server
load people --count 50           # they stay for the runs after this one
load rest --people 50            # connected and doing nothing
load use --people 50 --active 20 # twenty of them use it, on two devices each
load neighbour --active 20       # the same twenty beside one who keeps the server busy
load churn --people 50           # coming and going, and what stays in memory afterwards
load wake --disk new             # opening mailboxes from the store; without --disk new from the disk
```

Each prints how long calls took as seen from outside (median, 95 and 99 of 100, longest), errors by kind, and what the
server used: memory, processor time, threads, open files, requests to the store and statements to the accounts
database for each person and day. `load help` lists the options.

`measure.sh` runs what "What a machine carries" in `docs/CLOUD.md` is made from: 2,000 people at rest, a normal
morning of 1,000, more than the machine can take, waking, and the costs.

Things to know when reading the numbers:

- `anon` is the memory that is the server's own; `group` adds the page cache, which Linux takes back when it is needed.
- Pin the server (`--cpus`) to processors nobody else uses, and look at the load of the machine that is printed with
  every result. Numbers from a computer that swaps mean nothing.
- An hour at rest has things in it that a minute does not: the full sync every five minutes, sessions asked about
  again. Costs are only right from runs of ten minutes or more (`--seconds 600`), and with the mail of a day
  (`--mail 40`): a mailbox that gets none sends nothing to the store.
- The server runs with `MIMALLOC_ALLOW_THP=0`, as in its unit (`infra/machine/units/envelope-server.service`). Without
  it, it keeps twice as much memory after many first syncs, and does not outlive 2,000 people coming at once.
- `load cost` turns the last `rest` and `use` into dollars; its prices are at the top of `src/cost.rs`, with their date.
- Several hundred mailboxes need `sysctl vm.max_map_count` as in `infra/machine/sysctl.conf`, and a disk that is not
  busy with something else: a mailbox that was not read for a while is read from it.

What holds the memory: `profile/heap.sh` builds a copy of the server that can write down who asked for what is in use,
and `profile/heap.py` adds that up by the function in our code.

## Crashes

```sh
load crash --rounds 30 --people 8
```

People change things while mail arrives; at a random moment the server is killed (`kill -9`) and started again, in turn
with its disk and with an empty one. Then this must hold, or the command fails and says what is wrong:

- with the disk, everything a device was told is done is there; with an empty one, everything confirmed more than
  `--window` seconds (10) before the end;
- every message somebody sent went out once, or its sender was told that it may not have; none that was cancelled in
  time went out;
- every database passes `PRAGMA integrity_check`, `cipher_integrity_check` and `foreign_key_check`;
- nobody is signed out.

It prints how long before the end the oldest lost change was confirmed, which is the window there really is, and
`--seed` repeats the same moments. Thirty rounds take about five minutes.
