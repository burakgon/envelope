//! Brings a database back from the store by hand, for emergencies: into a new
//! file, without touching the store or anything a server has.
//!
//! ```text
//! cargo run --release -p envelope-replica --example restore -- \
//!     s3://<bucket>/<prefix of the database> <new file> [--at <unix seconds>]
//! ```
//!
//! `file:///<directory>` works too, for a copy of the bucket. `--at` gives an
//! older state, of about the last day: `--at $(date -d '2 hours ago' +%s)`.
//!
//! For S3 it takes `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`,
//! `AWS_SESSION_TOKEN`, `AWS_REGION` and `AWS_ENDPOINT` from the environment
//! (`eval "$(aws configure export-credentials --format env)"` sets them), or
//! the role of the machine it runs on. Reading is all it needs to be allowed.
//!
//! An encrypted database is still encrypted after, and opens with its key.

use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use url::Url;

const USAGE: &str = "usage: restore s3://<bucket>/<prefix>|file:///<directory> <new file> \
                     [--at <unix seconds>]";

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

async fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let (from, to, time) = match args {
        // Everything there is, also from a machine whose clock is ahead.
        [from, to] => (
            from,
            to,
            SystemTime::now() + Duration::from_secs(366 * 86_400),
        ),
        [from, to, at, seconds] if at == "--at" => {
            let time = Duration::from_secs(seconds.parse().map_err(|_| USAGE)?);
            (from, to, UNIX_EPOCH + time)
        }
        _ => return Err(USAGE.into()),
    };
    let (store, prefix) = object_store::parse_url_opts(&Url::parse(from)?, std::env::vars())?;
    let to = Path::new(to);
    let start = Instant::now();
    if !envelope_replica::restore_at(&*store, &prefix, to, time).await? {
        return Err(format!("there is no database at {from}, or none that old").into());
    }
    println!(
        "{} bytes in {} after {:.1} s",
        std::fs::metadata(to)?.len(),
        to.display(),
        start.elapsed().as_secs_f64()
    );
    Ok(())
}
