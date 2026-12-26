#!/usr/bin/env bash
# Builds the server so that it can say who holds its memory, SQLite and OpenSSL
# included: a copy of the tree with jemalloc in place of mimalloc.
#   heap.sh <tree> <copy>     builds <copy>/target/release/envelope-server
# Run it with MALLOC_CONF=prof:true,lg_prof_sample:13,prof_prefix:/some/dir/heap
# (load up passes its own environment on), send it SIGUSR2 for a dump, and read
# that with heap.py.
set -euo pipefail
tree=$(readlink -f "$1") copy=$2
mkdir -p "$copy"
rsync -a --delete --exclude=/target --exclude=node_modules --exclude=.git "$tree/" "$copy/"
cd "$copy"
sed -i 's/^mimalloc = .*/tikv-jemallocator = { version = "0.6", features = ["profiling", "unprefixed_malloc_on_supported_platforms"] }\ntikv-jemalloc-ctl = "0.6"/' \
  crates/envelope-server/Cargo.toml
python3 - <<'PY'
path = "crates/envelope-server/src/main.rs"
text = open(path).read()
text = text.replace("mimalloc::MiMalloc = mimalloc::MiMalloc", "tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc")
begin = "async fn run(config: Config) -> Result<(), Wrong> {\n"
assert begin in text
text = text.replace(begin, begin + """    tokio::spawn(async {
        let mut asked = signal(SignalKind::user_defined2()).expect("a signal");
        while asked.recv().await.is_some() {
            let dumped = unsafe {
                tikv_jemalloc_ctl::raw::write(b"prof.dump\\0", std::ptr::null::<std::ffi::c_char>())
            };
            tracing::info!(?dumped, "heap profile");
        }
    });
""")
open(path, "w").write(text)
PY
# Names of functions, and where they are.
export CARGO_PROFILE_RELEASE_STRIP=none CARGO_PROFILE_RELEASE_DEBUG=line-tables-only
CARGO_TARGET_DIR=$copy/target cargo build --release -p envelope-server
