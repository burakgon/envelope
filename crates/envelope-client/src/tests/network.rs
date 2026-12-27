//! The network between a client and its server, which goes wrong in the ways
//! real ones do: it is cut, it swallows what is sent, it is not there.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use parking_lot::Mutex;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;

#[derive(Clone)]
pub struct Network {
    pub port: u16,
    state: Arc<State>,
}

struct State {
    to: SocketAddr,
    /// Ends the connections there are.
    cut: watch::Sender<u64>,
    /// From now on nothing gets through on the connections there are, and
    /// nobody is told.
    dead: watch::Sender<u64>,
    /// Requests get through, answers do not.
    deaf: AtomicBool,
    made: AtomicUsize,
    listening: Mutex<Option<JoinHandle<()>>>,
}

impl Network {
    pub async fn to(to: SocketAddr) -> Network {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let network = Network {
            port: listener.local_addr().unwrap().port(),
            state: Arc::new(State {
                to,
                cut: watch::channel(0).0,
                dead: watch::channel(0).0,
                deaf: AtomicBool::new(false),
                made: AtomicUsize::new(0),
                listening: Mutex::new(None),
            }),
        };
        network.listen(listener);
        network
    }

    fn listen(&self, listener: TcpListener) {
        let state = self.state.clone();
        let task = tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                state.made.fetch_add(1, Ordering::SeqCst);
                let state = state.clone();
                tokio::spawn(async move {
                    let mut cut = state.cut.subscribe();
                    tokio::select! {
                        _ = cut.changed() => {}
                        _ = pass(client, &state) => {}
                    }
                });
            }
        });
        *self.state.listening.lock() = Some(task);
    }

    /// Ends every connection there is.
    pub fn cut(&self) {
        self.state.cut.send_modify(|n| *n += 1);
    }

    /// Every connection there is dies without a word. New ones work.
    pub fn die(&self) {
        self.state.dead.send_modify(|n| *n += 1);
    }

    /// Whether answers get lost on their way.
    pub fn deaf(&self, deaf: bool) {
        self.state.deaf.store(deaf, Ordering::SeqCst);
    }

    /// No connections any more, and no new ones.
    pub async fn down(&self) {
        let task = self.state.listening.lock().take();
        if let Some(task) = task {
            task.abort();
            let _ = task.await;
        }
        self.cut();
    }

    pub async fn up(&self) {
        self.listen(
            TcpListener::bind((Ipv4Addr::LOCALHOST, self.port))
                .await
                .unwrap(),
        );
    }

    /// How many connections were made so far.
    pub fn made(&self) -> usize {
        self.state.made.load(Ordering::SeqCst)
    }
}

// To the stand-in server, on this computer.
#[allow(clippy::disallowed_methods)]
async fn pass(client: TcpStream, state: &State) -> io::Result<()> {
    let server = TcpStream::connect(state.to).await?;
    client.set_nodelay(true)?;
    server.set_nodelay(true)?;
    let dead = state.dead.subscribe();
    let is_dead = || dead.has_changed().unwrap_or(true);
    let (mut from_client, mut to_client) = client.into_split();
    let (mut from_server, mut to_server) = server.into_split();
    let there = async {
        let mut piece = vec![0; 16 * 1024];
        loop {
            let n = from_client.read(&mut piece).await?;
            if n == 0 && !is_dead() {
                return to_server.shutdown().await;
            }
            if is_dead() {
                std::future::pending::<()>().await;
            }
            to_server.write_all(&piece[..n]).await?;
        }
    };
    let back = async {
        let mut piece = vec![0; 16 * 1024];
        loop {
            let n = from_server.read(&mut piece).await?;
            if is_dead() {
                std::future::pending::<()>().await;
            }
            if state.deaf.load(Ordering::SeqCst) {
                if n == 0 {
                    std::future::pending::<()>().await;
                }
                continue;
            }
            if n == 0 {
                return to_client.shutdown().await;
            }
            to_client.write_all(&piece[..n]).await?;
        }
    };
    tokio::try_join!(there, back)?;
    Ok(())
}
