#!/usr/bin/env python3
"""Who holds the memory, from a heap profile of jemalloc (see heap.sh).

heap.py <profile> [<earlier profile>] [--people N]

Bytes by the function that wanted them, and by the part of Envelope they are
for; with an earlier profile, what has come since."""
import collections, re, subprocess, sys

args = [a for a in sys.argv[1:] if not a.startswith("--")]
people = int(sys.argv[sys.argv.index("--people") + 1]) if "--people" in sys.argv else 1
if "--people" in sys.argv:
    args.remove(str(people))


def read(path):
    text = open(path).read()
    head, _, maps = text.partition("MAPPED_LIBRARIES:\n")
    period = int(re.match(r"heap_v2/(\d+)", head).group(1))
    stacks = collections.Counter()
    for stack, objects, size in re.findall(r"^@ (.+)\n\s+t\*: (\d+): (\d+)", head, re.M):
        objects, size = int(objects), int(size)
        if not objects:
            continue
        # A sample stands for more: small things are seen rarely.
        mean = size / objects
        stacks[tuple(int(a, 16) for a in stack.split())] += size / (1 - 2.718281828459045 ** (-mean / period))
    return stacks, maps


stacks, maps = read(args[0])
if len(args) > 1:
    stacks.subtract(read(args[1])[0])

files = []
for line in maps.splitlines():
    fields = line.split()
    if len(fields) >= 6 and "x" in fields[1]:
        begin, end = (int(a, 16) for a in fields[0].split("-"))
        files.append((begin, end, int(fields[2], 16), fields[5]))
binary = next(f for *_, f in files if f.endswith("envelope-server"))
base = min(int(l.split("-")[0], 16) for l in maps.splitlines() if l.rstrip().endswith("envelope-server"))

wanted = sorted({a for stack in stacks for a in stack if any(b <= a < e and f == binary for b, e, _, f in files)})
out = subprocess.run(
    ["addr2line", "-a", "-f", "-i", "-C", "-e", binary],
    input="\n".join(hex(a - base - 1) for a in wanted), capture_output=True, text=True, check=True).stdout
names, at, lines = {}, -1, out.splitlines()
i = 0
while i < len(lines):
    if lines[i].startswith("0x") and re.fullmatch(r"0x[0-9a-f]+", lines[i]):
        at += 1
        names[wanted[at]] = []
        i += 1
    else:
        names[wanted[at]].append((lines[i], lines[i + 1].split(" (")[0]))
        i += 2

BORING = re.compile(
    r"alloc::|core::|std::|jemalloc|_rjem_|^prof_|^je_|^arena|^tcache|^imalloc|^ialloc|^iralloc|^do_|malloc|realloc|calloc|__rust|hashbrown|^sqlite3(Db)?(Malloc|Realloc|DbMalloc|DbRealloc|MemRealloc|_malloc|_realloc)"
    r"|bytes::|RawVec|sqlite3MallocZero|sqlite3MemMalloc|sqlcipher_mem|CRYPTO_(m|z|re)alloc|OPENSSL_|smallvec|^\?\?")
PARTS = [
    ("SQLite: pages", r"pcache1|sqlite3PcacheFetch|pagerAcquire"),
    ("SQLite: schema", r"sqlite3InitCallback|sqlite3Init|sqlite3InitOne|loadExt|fts5"),
    ("SQLite: statements", r"sqlite3Prepare|sqlite3LockAndPrepare|sqlite3RunParser|sqlite3VdbeMakeReady|sqlite3_step"),
    ("SQLCipher", r"sqlcipher|EVP_|CRYPTO_"),
    ("SQLite: rest", r"sqlite3|rusqlite"),
    ("TLS", r"rustls|aws_lc"),
    ("PostgreSQL", r"sqlx"),
    ("store", r"object_store|envelope_replica"),
    ("HTTP", r"hyper|h2::|reqwest|axum|tower"),
    ("IMAP", r"envelope_imap"),
    ("rooms", r"envelope_rooms"),
    ("engine", r"envelope_core"),
    ("accounts", r"envelope_accounts"),
]
by_function, by_part = collections.Counter(), collections.Counter()
ways = collections.defaultdict(collections.Counter)
for stack, size in stacks.items():
    frames = [frame for a in stack for frame in names.get(a, [])]
    good = [(f, where) for f, where in frames if not BORING.search(f)]
    text = " ".join(f for f, _ in frames)
    part = next((name for name, words in PARTS if re.search(words, text)), "other")
    by_part[part] += size
    first = good[0][0] if good else "?"
    ours = next((f"{f} ({where.rsplit('/', 1)[-1]})" for f, where in good if "envelope_" in f), "")
    by_function[first] += size
    ways[first][ours] += size

total = sum(stacks.values())
print(f"{total / 1048576:.1f} MiB in all, {total / 1048576 / people:.2f} for each of {people}")
for name, size in by_part.most_common():
    print(f"  {size / 1048576:8.2f} MiB {size / 1024 / people:9.0f} KiB each  {name}")
print()
for name, size in by_function.most_common(45):
    print(f"  {size / 1048576:8.2f} MiB {size / 1024 / people:9.0f} KiB each  {name[:110]}")
    for way, part in ways[name].most_common(3):
        if way:
            print(f"      {part / 1048576:8.2f}   for {way[:130]}")
