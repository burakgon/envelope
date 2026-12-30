//! Whether anybody is at the computer: a version that waits takes over when
//! nobody is.
//!
//! Compositors say so themselves (`ext-idle-notify-v1`; not while a film
//! plays). They are asked for this one thing over a connection of its own, in
//! a few dozen lines instead of a library. GNOME answers over D-Bus.

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

/// How often GNOME is asked.
const AGAIN: Duration = Duration::from_secs(60);

/// Comes back once nobody has touched the computer for this long.
pub async fn for_long(after: Duration) {
    if let Err(e) = idle(socket(), after).await {
        tracing::debug!("the compositor does not say when nobody is there: {e}");
        said_by_gnome(after).await;
    }
}

async fn said_by_gnome(after: Duration) {
    let Ok(bus) = zbus::Connection::session().await else {
        return std::future::pending().await;
    };
    loop {
        tokio::time::sleep(AGAIN.min(after)).await;
        if idle_in_gnome(&bus).await.is_ok_and(|idle| idle >= after) {
            return;
        }
    }
}

/// Whether the person pays for what goes over the connection, as with a
/// phone's.
pub async fn is_metered() -> bool {
    use gtk::gio::prelude::NetworkMonitorExt;
    // Asking takes a word with the network's manager.
    let ask = || gtk::gio::NetworkMonitor::default().is_network_metered();
    tauri::async_runtime::spawn_blocking(ask)
        .await
        .unwrap_or(false)
}

/// Whether the screen is being locked. The lock takes the focus, and a moment
/// later the desktop tells the session manager that it is there.
pub async fn is_being_locked() -> bool {
    let ask = async {
        let bus = zbus::Connection::system().await?;
        for _ in 0..5 {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let answer = bus
                .call_method(
                    Some("org.freedesktop.login1"),
                    "/org/freedesktop/login1/session/auto",
                    Some("org.freedesktop.DBus.Properties"),
                    "Get",
                    &("org.freedesktop.login1.Session", "LockedHint"),
                )
                .await?;
            let answer = answer.body();
            let locked: zbus::Variant = answer.deserialize()?;
            if bool::try_from(&locked)? {
                return zbus::Result::Ok(true);
            }
        }
        Ok(false)
    };
    ask.await.unwrap_or(false)
}

async fn idle_in_gnome(bus: &zbus::Connection) -> zbus::Result<Duration> {
    let answer = bus
        .call_method(
            Some("org.gnome.Mutter.IdleMonitor"),
            "/org/gnome/Mutter/IdleMonitor/Core",
            Some("org.gnome.Mutter.IdleMonitor"),
            "GetIdletime",
            &(),
        )
        .await?;
    Ok(Duration::from_millis(answer.body().deserialize()?))
}

/// Where the compositor listens.
fn socket() -> Option<PathBuf> {
    let name = PathBuf::from(std::env::var_os("WAYLAND_DISPLAY")?);
    if name.is_absolute() {
        return Some(name);
    }
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join(name))
}

// Objects of the connection, in the order they are made. The first one is
// always there.
const DISPLAY: u32 = 1;
const REGISTRY: u32 = 2;
const LISTED: u32 = 3;
const SEAT: u32 = 4;
const NOTIFIER: u32 = 5;
const IDLE: u32 = 6;

/// Comes back once there was no input for `after`.
async fn idle(socket: Option<PathBuf>, after: Duration) -> io::Result<()> {
    let missing = |what: &str| io::Error::new(io::ErrorKind::Unsupported, what.to_owned());
    let socket = socket.ok_or_else(|| missing("no Wayland"))?;
    let mut wire = Wire {
        stream: UnixStream::connect(socket).await?,
        read: Vec::new(),
    };
    // get_registry, and sync: its answer comes after the whole list.
    wire.ask(DISPLAY, 1, Words::new().word(REGISTRY)).await?;
    wire.ask(DISPLAY, 0, Words::new().word(LISTED)).await?;
    let (mut seat, mut notifier) = (None, None);
    loop {
        let (object, event, said) = wire.hear().await?;
        match (object, event) {
            (REGISTRY, 0) => {
                let (name, interface) = global(&said).ok_or_else(|| missing("a list"))?;
                match interface {
                    b"wl_seat" => seat = seat.or(Some(name)),
                    b"ext_idle_notifier_v1" => notifier = Some(name),
                    _ => {}
                }
            }
            (LISTED, _) => break,
            _ => {}
        }
    }
    let (Some(seat), Some(notifier)) = (seat, notifier) else {
        return Err(missing("it is not among what the compositor offers"));
    };
    for (name, interface, object) in [
        (seat, "wl_seat", SEAT),
        (notifier, "ext_idle_notifier_v1", NOTIFIER),
    ] {
        let bind = Words::new().word(name).text(interface).word(1).word(object);
        wire.ask(REGISTRY, 0, bind).await?;
    }
    let after = u32::try_from(after.as_millis()).unwrap_or(u32::MAX);
    let notify = Words::new().word(IDLE).word(after).word(SEAT);
    wire.ask(NOTIFIER, 1, notify).await?;
    loop {
        match wire.hear().await? {
            (IDLE, 0, _) => return Ok(()),
            (DISPLAY, 0, _) => return Err(missing("the compositor found something wrong")),
            _ => {}
        }
    }
}

/// The name and the interface of something the compositor offers.
fn global(said: &[u8]) -> Option<(u32, &[u8])> {
    let name = u32::from_ne_bytes(said.get(..4)?.try_into().ok()?);
    let length = u32::from_ne_bytes(said.get(4..8)?.try_into().ok()?) as usize;
    // It ends with a zero.
    Some((name, said.get(8..8 + length.checked_sub(1)?)?))
}

/// The arguments of a request.
struct Words(Vec<u8>);

impl Words {
    fn new() -> Words {
        Words(Vec::new())
    }

    fn word(mut self, word: u32) -> Words {
        self.0.extend(word.to_ne_bytes());
        self
    }

    fn text(mut self, text: &str) -> Words {
        self = self.word(text.len() as u32 + 1);
        self.0.extend(text.bytes());
        // A zero, and then up to a whole word.
        self.0.resize((self.0.len() + 1).next_multiple_of(4), 0);
        self
    }
}

struct Wire {
    stream: UnixStream,
    read: Vec<u8>,
}

impl Wire {
    async fn ask(&mut self, object: u32, request: u32, words: Words) -> io::Result<()> {
        let length = (words.0.len() as u32 + 8) << 16;
        let head = Words::new().word(object).word(length | request);
        self.stream.write_all(&[head.0, words.0].concat()).await
    }

    /// The next event: of which object, which one, and what it says.
    async fn hear(&mut self) -> io::Result<(u32, u32, Vec<u8>)> {
        self.read_up_to(8).await?;
        let word = |at: usize| u32::from_ne_bytes(self.read[at..at + 4].try_into().expect("four"));
        let (object, second) = (word(0), word(4));
        let length = (second >> 16) as usize;
        self.read_up_to(length.max(8)).await?;
        let said = self.read.drain(..length.max(8)).skip(8).collect();
        Ok((object, second & 0xffff, said))
    }

    async fn read_up_to(&mut self, length: usize) -> io::Result<()> {
        while self.read.len() < length {
            if self.stream.read_buf(&mut self.read).await? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;

    fn event(object: u32, event: u32, words: Words) -> Vec<u8> {
        let length = (words.0.len() as u32 + 8) << 16;
        [Words::new().word(object).word(length | event).0, words.0].concat()
    }

    /// A compositor that offers `interfaces`, and gives what it was asked.
    fn compositor(
        name: &str,
        interfaces: &'static [&'static str],
        idles: bool,
    ) -> (PathBuf, std::thread::JoinHandle<Vec<u8>>) {
        let at = std::env::temp_dir().join(format!("envelope-way-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&at);
        let listener = UnixListener::bind(&at).unwrap();
        let there = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut asked = vec![0; 24];
            stream.read_exact(&mut asked).unwrap();
            let mut list = Vec::new();
            for (name, interface) in interfaces.iter().enumerate() {
                let offer = Words::new().word(name as u32 + 10).text(interface).word(3);
                list.extend(event(REGISTRY, 0, offer));
            }
            list.extend(event(LISTED, 0, Words::new().word(0)));
            list.extend(event(DISPLAY, 1, Words::new().word(LISTED)));
            // In pieces, as they may come. Who has heard enough may be gone
            // before the last one.
            for piece in list.chunks(7) {
                if stream.write_all(piece).is_err() {
                    break;
                }
            }
            asked.clear();
            if idles {
                let mut buffer = [0; 256];
                while asked.len() < 32 + 48 + 20 {
                    let n = stream.read(&mut buffer).unwrap();
                    asked.extend(&buffer[..n]);
                }
                stream
                    .write_all(&event(SEAT, 0, Words::new().word(3)))
                    .unwrap();
                stream.write_all(&event(IDLE, 0, Words::new())).unwrap();
            }
            asked
        });
        (at, there)
    }

    #[tokio::test]
    async fn the_compositor_says_when_nobody_is_there() {
        let offers = &[
            "wl_compositor",
            "wl_seat",
            "ext_idle_notifier_v1",
            "wl_seat",
        ];
        let (at, there) = compositor("idle", offers, true);
        idle(Some(at.clone()), Duration::from_secs(900))
            .await
            .unwrap();
        let asked = there.join().unwrap();
        let _ = std::fs::remove_file(at);
        // Of the two seats, the first one.
        assert_eq!(asked[8..12], 11u32.to_ne_bytes());
        assert_eq!(&asked[16..24], b"wl_seat\0");
        let last = &asked[asked.len() - 20..];
        let words: Vec<u32> = last
            .chunks(4)
            .map(|w| u32::from_ne_bytes(w.try_into().unwrap()))
            .collect();
        assert_eq!(words, [NOTIFIER, 20 << 16 | 1, IDLE, 900_000, SEAT]);
    }

    #[tokio::test]
    async fn one_that_cannot_say_it_is_no_reason_to_go() {
        let (at, there) = compositor("cannot", &["wl_seat"], false);
        let said = idle(Some(at.clone()), Duration::from_secs(1)).await;
        assert_eq!(said.unwrap_err().kind(), io::ErrorKind::Unsupported);
        there.join().unwrap();
        let _ = std::fs::remove_file(at);
        assert!(idle(None, Duration::ZERO).await.is_err());
    }
}
