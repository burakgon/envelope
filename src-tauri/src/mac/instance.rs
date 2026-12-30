//! One Envelope per person. macOS sees to that for one app, but there may be
//! two of them (in Applications and in the disk image), and a program can be
//! started past it. The first one holds a file locked and listens at a socket
//! beside it; a later one hands its arguments over there and exits.

use std::fs::{File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;

use crate::launch::{Instance, Launch};

/// An address of a socket is not longer than this.
const LONGEST: usize = 103;
/// How long one is waited for that is only starting, or on its way out.
const TRIES: u32 = 50;
const AGAIN: Duration = Duration::from_millis(200);
/// So long are arguments at the most.
const LARGEST: u64 = 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Asked {
    args: Vec<String>,
    cwd: PathBuf,
}

/// The lock and the socket, for as long as this is the one that runs.
static HOLDS: Mutex<Option<(File, PathBuf)>> = Mutex::new(None);

/// Lets another Envelope be the one, which is about to start.
pub async fn step_down() {
    if let Some((lock, socket)) = HOLDS.lock().take() {
        let _ = std::fs::remove_file(socket);
        let _ = lock.unlock();
    }
}

/// Becomes the one that runs, or hands this launch to the one that does.
pub async fn claim() -> Result<Instance, String> {
    match claim_in(&crate::here::Paths::standard().data).await {
        Ok(Some((launches, holds))) => {
            *HOLDS.lock() = Some(holds);
            Ok(Instance::First(launches))
        }
        Ok(None) => Ok(Instance::HandedOver),
        Err(e) if e.kind() == io::ErrorKind::TimedOut => {
            Err("Envelope is already running but did not answer".into())
        }
        Err(e) => {
            tracing::warn!("could not check for a running Envelope: {e}");
            Ok(Instance::Unchecked)
        }
    }
}

type First = (mpsc::UnboundedReceiver<Launch>, (File, PathBuf));

async fn claim_in(folder: &Path) -> io::Result<Option<First>> {
    std::fs::create_dir_all(folder)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.join("running"))?;
    let socket = socket(folder);
    for _ in 0..TRIES {
        match lock.try_lock() {
            Ok(()) => {
                // Left by one that was ended.
                let _ = std::fs::remove_file(&socket);
                let launches = listen(UnixListener::bind(&socket)?);
                return Ok(Some((launches, (lock, socket))));
            }
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(e)) => return Err(e),
        }
        if hand_over(&socket).await.is_ok() {
            return Ok(None);
        }
        tokio::time::sleep(AGAIN).await;
    }
    Err(io::ErrorKind::TimedOut.into())
}

/// Beside the lock, or where there is room for its name.
fn socket(folder: &Path) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    let beside = folder.join("running.sock");
    if beside.as_os_str().len() <= LONGEST {
        return beside;
    }
    // The same for everybody who asks about this folder (FNV-1a).
    let name = folder
        .as_os_str()
        .as_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        });
    std::env::temp_dir().join(format!("envelope-{name:x}.sock"))
}

fn listen(listener: UnixListener) -> mpsc::UnboundedReceiver<Launch> {
    let (sender, launches) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let sender = sender.clone();
            tokio::spawn(async move {
                if let Ok(asked) = take(stream).await {
                    let _ = sender.send(Launch {
                        args: asked.args,
                        cwd: asked.cwd,
                        token: None,
                    });
                }
            });
        }
    });
    launches
}

async fn take(mut stream: UnixStream) -> io::Result<Asked> {
    let mut text = Vec::new();
    (&mut stream).take(LARGEST).read_to_end(&mut text).await?;
    let asked = serde_json::from_slice(&text)?;
    // It goes once it knows that this has arrived.
    stream.write_all(b"ok").await?;
    Ok(asked)
}

async fn hand_over(socket: &Path) -> io::Result<()> {
    let asked = Asked {
        args: std::env::args_os()
            .map(|a| a.to_string_lossy().into_owned())
            .collect(),
        cwd: super::started_in(),
    };
    let ask = async {
        let mut stream = UnixStream::connect(socket).await?;
        stream.write_all(&serde_json::to_vec(&asked)?).await?;
        stream.shutdown().await?;
        let mut answer = Vec::new();
        stream.take(16).read_to_end(&mut answer).await?;
        match answer == b"ok" {
            true => Ok(()),
            false => Err(io::ErrorKind::UnexpectedEof.into()),
        }
    };
    tokio::time::timeout(Duration::from_secs(5), ask).await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_second_one_leaves_it_to_the_first() {
        // Too long for an address of a socket.
        let folder = std::env::temp_dir()
            .join(format!("envelope-one-{}", std::process::id()))
            .join("with a name that is longer than all that fits into an address".repeat(2));
        let (mut launches, (lock, socket)) = claim_in(&folder).await.unwrap().unwrap();
        assert!(socket.as_os_str().len() <= LONGEST, "{}", socket.display());
        assert!(claim_in(&folder).await.unwrap().is_none());
        let launch = launches.recv().await.unwrap();
        assert_eq!(launch.args, std::env::args().collect::<Vec<_>>());
        assert_eq!(launch.cwd, std::env::current_dir().unwrap());

        // It ends, and the next one is the one.
        drop(lock);
        let next = claim_in(&folder).await.unwrap();
        assert!(next.is_some());
        let _ = std::fs::remove_file(socket);
        let _ = std::fs::remove_dir_all(folder.parent().unwrap());
    }
}
