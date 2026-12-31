//! Envelope Cloud's service (docs/CLOUD.md): puts the web app and the routes
//! of the crates that do the work behind one address, and starts and stops
//! them in order.

mod account;
mod changelog;
mod config;
mod front;
mod health;
mod log;
mod metrics;
mod pages;
mod people;
mod web;

use std::io::IsTerminal;
use std::net::{SocketAddr, TcpListener};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use envelope_accounts::{Accounts, ProviderClient};
use envelope_cloud::Mailboxes;
use envelope_core::oauth::ClientConfig;
use envelope_reader::Reader;
use envelope_rooms::Rooms;
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::task::TaskTracker;

use crate::config::{Config, Wrong};
use crate::people::Wanted;
use crate::web::Web;

/// Gives freed memory back better than the system's allocator does, in a
/// process that opens and closes mailboxes for weeks.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// How long the cleaning up after somebody who deleted their account may take
/// once the mailboxes are closed. The next start does what is left of it.
const LAST_LEAVING: Duration = Duration::from_secs(20);

/// How long the last answers may take to go out after that.
const LAST_REQUESTS: Duration = Duration::from_secs(5);

/// And threads that are still busy after that.
const LAST_THREADS: Duration = Duration::from_secs(2);

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    // This program again, for one document out of somebody's mail.
    if arguments
        .first()
        .is_some_and(|word| word == envelope_reader::WORD)
    {
        return envelope_reader::child(&arguments);
    }
    let Some(wanted) = Wanted::read(&arguments) else {
        eprintln!("{}", people::USAGE);
        return ExitCode::from(64); // EX_USAGE
    };
    let config = match Config::from_env() {
        Ok(config) => config,
        Err(e) => {
            eprintln!("envelope-server: {e}");
            return ExitCode::from(78); // EX_CONFIG: systemd does not try again
        }
    };
    let service = wanted == Wanted::Service;
    if service {
        start_log(&config.log);
    } else {
        // The answer is for whoever types the command, and so is what is wrong.
        tracing_subscriber::fmt()
            .with_env_filter("warn")
            .with_writer(log::Masked(std::io::stderr))
            .init();
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("envelope")
        // SQLite's readers and writers; more would only wait for the disk.
        .max_blocking_threads(128)
        .build();
    let result = match runtime {
        Ok(runtime) => {
            let result = runtime.block_on(async {
                match wanted {
                    Wanted::Service => run(config).await,
                    Wanted::People => {
                        let accounts = accounts(&config).await?;
                        people::list(&accounts, &mut std::io::stdout()).await
                    }
                    Wanted::MayInvite { id, may } => {
                        let accounts = accounts(&config).await?;
                        people::may_invite(&accounts, id, may, &mut std::io::stdout()).await
                    }
                    Wanted::Remove { id, sure } => {
                        let (typed, mut out) = (std::io::stdin(), std::io::stdout());
                        if !sure && !typed.is_terminal() {
                            return Err(Wrong("nobody to ask here: --yes is needed".into()));
                        }
                        let accounts = accounts(&config).await?;
                        people::remove(&accounts, id, sure, &mut typed.lock(), &mut out).await
                    }
                }
            });
            // The mailboxes are closed. A thread that still waits for a name
            // server or a disk must not keep the next start waiting too.
            runtime.shutdown_timeout(LAST_THREADS);
            result
        }
        Err(e) => Err(Wrong(e.to_string())),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if service => {
            tracing::error!(error = %e, "stopped");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("envelope-server: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Lines of JSON for the journal; plain text in a terminal.
fn start_log(filter: &str) {
    // Servers of people's domains are looked for by names that are only
    // likely: that one of them has another certificate is no error, and the
    // name is nobody's business.
    let filter = format!("{filter},rustls_platform_verifier=off");
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(log::Masked(std::io::stdout));
    if std::io::stdout().is_terminal() {
        builder.init();
    } else {
        let builder = builder.json().flatten_event(true);
        builder.with_span_list(false).init();
    }
}

/// The people, by the database.
async fn accounts(config: &Config) -> Result<Accounts, Wrong> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    Accounts::connect(envelope_accounts::Config {
        public_url: config.public_url.clone(),
        database: config.database.clone(),
        keys: config.keys.clone(),
        cell: config.cell.clone(),
        sign_ups: config.sign_ups.clone(),
        google: config.google.clone(),
        microsoft: config.microsoft.clone(),
        cloudflare: config.cloudflare,
        version: VERSION.into(),
    })
    .await
    .map_err(|e| Wrong(format!("accounts: {e:?}")))
}

async fn run(config: Config) -> Result<(), Wrong> {
    envelope_net::set_reach(if config.reach_anywhere {
        envelope_net::Reach::Anywhere
    } else {
        envelope_net::Reach::Public
    });
    let client = |client: &Option<ProviderClient>| {
        client.as_ref().map(|c| ClientConfig {
            client_id: c.id.clone(),
            client_secret: Some(c.secret.clone()),
            tenant: None,
        })
    };
    envelope_core::oauth::set_clients(client(&config.google), client(&config.microsoft));

    let web = Web::load(&config.web_dir).map_err(|e| Wrong(format!("ENVELOPE_WEB_DIR: {e}")))?;
    web.compress();
    let store = config.open_store()?;
    let accounts = accounts(&config).await?;
    let directory = Arc::new(accounts.clone());
    let rooms = Rooms::new(
        envelope_rooms::Config {
            data_dir: config.data_dir.clone(),
            store: store.clone(),
            public_url: config.public_url.clone(),
            vapid_private_key: config.vapid_private_key.clone(),
            apple_push_key: config.apple_push_key.clone(),
            version: VERSION.into(),
        },
        directory.clone(),
    )
    .map_err(|e| Wrong(format!("mailboxes: {e:?}")))?;

    let mailboxes: Arc<dyn Mailboxes> = Arc::new(rooms.clone());
    let program = std::env::current_exe().map_err(|e| Wrong(format!("this program: {e}")))?;
    let leaving = TaskTracker::new();
    let routes = Router::new()
        .merge(accounts.router())
        .merge(rooms.router())
        .merge(envelope_mcp::router(
            envelope_mcp::Config {
                public_url: config.public_url.clone(),
                version: VERSION.into(),
                reader: Reader::apart(program),
            },
            directory.clone(),
            mailboxes.clone(),
        ))
        .merge(account::router(
            accounts.clone(),
            mailboxes.clone(),
            web.clone(),
            &config.public_url,
            leaving.clone(),
        ))
        .merge(health::router(accounts.clone(), store))
        .merge(pages::router(&config.operator))
        .merge(web.router());
    let app = front::layers(routes, &config.public_url);

    let listener = listen(&config.listen)?;
    tracing::info!(address = ?listener.local_addr().ok(), version = VERSION, "ready");
    let _ = sd_notify::notify(&[sd_notify::NotifyState::Ready]);

    // Mail arrives for people who are not looking, too.
    let waking = tokio::spawn({
        let rooms = rooms.clone();
        async move { rooms.wake().await }
    });

    let reporting = tokio::spawn(metrics::report(config.cell.clone(), rooms.clone()));
    let stopping_mail = tokio::spawn(account::stop_ended(accounts.clone(), mailboxes.clone()));
    let finishing = tokio::spawn(account::finish_leaving(accounts, mailboxes));

    let (stop, stopping) = tokio::sync::watch::channel(false);
    let mut server = tokio::spawn({
        let mut stopping = stopping.clone();
        async move {
            // The address asking counts for limits where no proxy tells it.
            let app = app.into_make_service_with_connect_info::<SocketAddr>();
            axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = stopping.wait_for(|stop| *stop).await;
                })
                .await
        }
    });

    let ended = tokio::select! {
        name = asked_to_stop() => {
            tracing::info!(signal = name, "stopping");
            false
        }
        ended = &mut server => {
            tracing::error!(?ended, "the listener ended by itself");
            true
        }
    };
    let _ = sd_notify::notify(&[sd_notify::NotifyState::Stopping]);
    waking.abort();
    reporting.abort();
    finishing.abort();
    stopping_mail.abort();
    // New connections wait in systemd's socket for the next start. The
    // mailboxes end the event streams, refuse what is new and wait for what is
    // under way, so there is nothing to wait for before they close.
    let _ = stop.send(true);
    rooms.close().await;
    leaving.close();
    let _ = tokio::time::timeout(LAST_LEAVING, leaving.wait()).await;
    // What has ended must not be waited for again: that is a panic.
    if ended {
        return Err(Wrong("the listener ended by itself".into()));
    }
    let _ = tokio::time::timeout(LAST_REQUESTS, server).await;
    tracing::info!("stopped");
    Ok(())
}

/// systemd's socket when it hands one over (connections then wait while the
/// service restarts, instead of being refused), else an address of our own.
fn listen(address: &str) -> Result<tokio::net::TcpListener, Wrong> {
    let handed = listenfd::ListenFd::from_env()
        .take_tcp_listener(0)
        .map_err(|e| Wrong(format!("systemd's socket: {e}")))?;
    let listener = match handed {
        Some(listener) => listener,
        None => TcpListener::bind(address)
            .map_err(|e| Wrong(format!("ENVELOPE_LISTEN: {address}: {e}")))?,
    };
    listener
        .set_nonblocking(true)
        .and_then(|()| tokio::net::TcpListener::from_std(listener))
        .map_err(|e| Wrong(e.to_string()))
}

async fn asked_to_stop() -> &'static str {
    let (Ok(mut term), Ok(mut int)) = (
        signal(SignalKind::terminate()),
        signal(SignalKind::interrupt()),
    ) else {
        // Without handlers the signals end the process by themselves.
        return std::future::pending().await;
    };
    tokio::select! {
        _ = term.recv() => "TERM",
        _ = int.recv() => "INT",
    }
}
