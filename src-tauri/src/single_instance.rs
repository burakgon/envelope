//! One Envelope per session. The first one owns a name on the session bus; a
//! later launch (the menu entry, a `mailto:` link, a file to open) hands its
//! arguments over there and exits, before it starts GTK.
//!
//! Name, path and method are those of tauri-plugin-single-instance, which
//! Envelope used before. An Envelope started after an update while an older
//! one runs reaches it, and the other way round: two would sync the same
//! accounts and could send the same outgoing mail twice.

use std::sync::OnceLock;

use tokio::sync::mpsc;
use zbus::fdo::{RequestNameFlags, RequestNameReply};

const NAME: &str = "io.github.burakgon.Envelope.SingleInstance";
const PATH: &str = "/io/github/burakgon/Envelope/SingleInstance";
const INTERFACE: &str = "org.SingleInstance.DBus";

/// What a later launch hands over.
pub struct Launch {
    pub args: Vec<String>,
    pub cwd: std::path::PathBuf,
    /// The launcher's activation token (Wayland) or startup id (X11), with
    /// which the window may take the focus.
    pub token: Option<String>,
}

pub enum Instance {
    /// This is the first Envelope, and later launches arrive here. The
    /// connection holds the name for as long as it lives.
    First {
        bus: zbus::Connection,
        launches: mpsc::UnboundedReceiver<Launch>,
    },
    /// A running Envelope took the arguments.
    HandedOver,
    /// No session bus to ask: run without the check.
    Unchecked,
}

struct Listener(mpsc::UnboundedSender<Launch>);

#[zbus::interface(name = "org.SingleInstance.DBus")]
impl Listener {
    /// The call of Envelope 0.6.0 and earlier (tauri-plugin-single-instance).
    fn execute_callback(&self, argv: Vec<String>, cwd: String) {
        self.take(argv, cwd, String::new());
    }

    /// The same with the launcher's activation token.
    fn execute_callback_with_token(&self, argv: Vec<String>, cwd: String, token: String) {
        self.take(argv, cwd, token);
    }
}

impl Listener {
    fn take(&self, args: Vec<String>, cwd: String, token: String) {
        let _ = self.0.send(Launch {
            args,
            cwd: cwd.into(),
            token: Some(token).filter(|t| !t.is_empty()),
        });
    }
}

/// The connection that has the name.
static HOLDS: OnceLock<zbus::Connection> = OnceLock::new();

/// Gives the name away, for an Envelope that is about to start.
pub async fn step_down() {
    if let Some(bus) = HOLDS.get() {
        let _ = bus.release_name(NAME).await;
    }
}

/// Takes the name, or hands this launch to the Envelope that has it.
pub async fn claim() -> Result<Instance, String> {
    let bus = match zbus::Connection::session().await {
        Ok(bus) => bus,
        Err(e) => {
            tracing::warn!("no session bus, so no check for a running Envelope: {e}");
            return Ok(Instance::Unchecked);
        }
    };
    let (sender, launches) = mpsc::unbounded_channel();
    // Served before the name is taken, so that no call finds the name alone.
    if let Err(e) = bus.object_server().at(PATH, Listener(sender)).await {
        tracing::warn!("could not listen for later launches: {e}");
        return Ok(Instance::Unchecked);
    }
    match bus
        .request_name_with_flags(NAME, RequestNameFlags::DO_NOT_QUEUE)
        .await
    {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
            let _ = HOLDS.set(bus.clone());
            Ok(Instance::First { bus, launches })
        }
        // zbus reports a name another process owns as the error NameTaken.
        Ok(RequestNameReply::Exists | RequestNameReply::InQueue) | Err(zbus::Error::NameTaken) => {
            hand_over(&bus)
                .await
                .map_err(|e| format!("Envelope is already running but did not answer: {e}"))?;
            Ok(Instance::HandedOver)
        }
        Err(e) => {
            tracing::warn!("could not check for a running Envelope: {e}");
            Ok(Instance::Unchecked)
        }
    }
}

async fn hand_over(bus: &zbus::Connection) -> zbus::Result<()> {
    let args: Vec<String> = std::env::args_os()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let cwd = crate::appimage::started_in();
    let cwd = cwd.to_string_lossy().into_owned();
    let token = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|t| !t.is_empty()))
        .unwrap_or_default();
    let with_token = bus
        .call_method(
            Some(NAME),
            PATH,
            Some(INTERFACE),
            "ExecuteCallbackWithToken",
            &(args.as_slice(), cwd.as_str(), token.as_str()),
        )
        .await;
    match with_token {
        Err(e) if knows_only_the_old_call(&e) => bus
            .call_method(
                Some(NAME),
                PATH,
                Some(INTERFACE),
                "ExecuteCallback",
                &(args.as_slice(), cwd.as_str()),
            )
            .await
            .map(drop),
        other => other.map(drop),
    }
}

/// Whether the running Envelope is one up to 0.6.0, where a Tauri plugin
/// answered that knows only the call without the activation token.
fn knows_only_the_old_call(e: &zbus::Error) -> bool {
    // zbus turns the error names D-Bus itself defines into `fdo::Error`.
    matches!(e, zbus::Error::FDO(e) if matches!(**e, zbus::fdo::Error::UnknownMethod(_)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::message::Message;

    /// The reply as a running Envelope sends it, made into an error by zbus.
    fn reply(name: &str) -> zbus::Error {
        let call = Message::method_call(PATH, "ExecuteCallbackWithToken")
            .interface(INTERFACE)
            .build(&())
            .unwrap();
        Message::error(&call.header(), name)
            .build(&("Unknown method 'ExecuteCallbackWithToken'",))
            .unwrap()
            .into()
    }

    #[test]
    fn falls_back_only_for_an_envelope_without_the_token_call() {
        assert!(knows_only_the_old_call(&reply(
            "org.freedesktop.DBus.Error.UnknownMethod"
        )));
        assert!(!knows_only_the_old_call(&reply(
            "org.freedesktop.DBus.Error.AccessDenied"
        )));
        assert!(!knows_only_the_old_call(&reply(
            "io.github.burakgon.Envelope.Error.Failed"
        )));
    }
}
