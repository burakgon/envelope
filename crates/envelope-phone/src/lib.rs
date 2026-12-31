//! What Envelope asks of a phone, and hears from it. The work is done in Swift
//! (`ios/`) and in Kotlin (`android/`), which answer to the same names.

#![cfg(any(target_os = "ios", target_os = "android"))]

#[cfg(target_os = "android")]
mod trust;

use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::plugin::mobile::PluginInvokeError;
use tauri::plugin::{PluginHandle, TauriPlugin};
use tauri::{AppHandle, Manager, Wry};

#[cfg(target_os = "ios")]
tauri::ios_plugin_binding!(init_plugin_phone);

/// Something that the phone says by itself.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", tag = "what")]
pub enum Said {
    /// Somebody looks at Envelope now, or not any more.
    Front { yes: bool },
    /// There is another network, or none.
    Network { available: bool },
    /// A notification was pressed, or a button of it. `about` is what it was
    /// shown with.
    Pressed { about: String, action: String },
    /// The phone lets Envelope look for mail while nobody looks at it, until
    /// it has [`Phone::looked`].
    Look { turn: u32 },
    /// A link to follow (Android; iOS tells Tauri of it).
    Link { link: String },
    /// Another app has a file opened, which [`Phone::fetch`] reads (Android;
    /// iOS puts a copy into Envelope's own folder, and tells Tauri).
    File { file: String },
    /// Another app shares something, to be written about: a `mailto:` link
    /// with all that it says, and the addresses of files that
    /// [`Phone::fetch`] reads.
    Shared { letter: String, files: Vec<String> },
    /// Where a server can send what happens while Envelope does not run, or
    /// why nowhere.
    Push {
        to: Option<PushTo>,
        why: Option<String>,
    },
}

/// An address for web push (RFC 8030), and the keys that only this phone
/// opens it with (RFC 8291).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushTo {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
}

/// Whether Envelope may show notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum May {
    Yes,
    No,
    /// The phone would still ask the person.
    Unasked,
}

/// A notification to show.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Note<'a> {
    pub title: &'a str,
    /// A line of its own below that.
    pub line: Option<&'a str>,
    pub text: &'a str,
    pub sound: bool,
    /// What comes back with [`Said::Pressed`], and what it is known by: a new
    /// one about the same takes its place.
    pub about: &'a str,
    /// What sort of thing it is about. The person can silence one sort in the
    /// settings of Android; iOS has a set of buttons for each.
    pub sort: &'a str,
    pub buttons: Vec<Button<'a>>,
}

#[derive(Debug, Serialize)]
pub struct Button<'a> {
    pub action: &'a str,
    pub text: &'a str,
}

/// A sort of notifications, and what the settings of Android call it.
#[derive(Debug, Serialize)]
pub struct Sort<'a> {
    pub id: &'a str,
    pub name: &'a str,
}

/// Whether Envelope can put a newer version in its own place.
#[cfg(target_os = "android")]
#[derive(Debug, Clone, Default, Deserialize)]
pub struct MayUpdate {
    /// No shop has brought it, which would do that.
    pub itself: bool,
    /// Android would not ask the person.
    pub quietly: bool,
    /// What is fetched now costs them nothing.
    pub free: bool,
    /// Which Android it is (its API level).
    pub system: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum Stopped {
    /// The person closed the page.
    #[error("Cancelled")]
    Cancelled,
    #[error("{0}")]
    Failed(String),
}

impl From<PluginInvokeError> for Stopped {
    fn from(e: PluginInvokeError) -> Stopped {
        match e {
            PluginInvokeError::InvokeRejected(why) => match why.code.as_deref() {
                Some("cancelled") => Stopped::Cancelled,
                _ => Stopped::Failed(why.message.unwrap_or_else(|| "The phone said no.".into())),
            },
            e => Stopped::Failed(e.to_string()),
        }
    }
}

/// The phone that Envelope runs on. Cheap to clone.
#[derive(Clone)]
pub struct Phone(PluginHandle<Wry>);

/// Tauri's plugin, which has to be there before [`phone`] is asked for. What the
/// interface may ask of it is found by the name of this crate.
pub fn plugin() -> TauriPlugin<Wry> {
    tauri::plugin::Builder::new(env!("CARGO_PKG_NAME"))
        .setup(|app, api| {
            #[cfg(target_os = "ios")]
            let handle = api.register_ios_plugin(init_plugin_phone)?;
            #[cfg(target_os = "android")]
            let handle =
                api.register_android_plugin("io.github.burakgon.envelope.phone", "PhonePlugin")?;
            app.manage(Phone(handle));
            Ok(())
        })
        .build()
}

/// The phone, for whoever has the app.
pub fn phone(app: &AppHandle) -> Phone {
    app.state::<Phone>().inner().clone()
}

/// For a command that needs nothing said.
#[derive(Serialize)]
struct Nothing {}

impl Phone {
    async fn ask<T: DeserializeOwned>(
        &self,
        what: &str,
        with: impl Serialize,
    ) -> Result<T, Stopped> {
        Ok(self.0.run_mobile_plugin_async(what, with).await?)
    }

    /// Asks for something that nobody waits for.
    fn tell(&self, what: &'static str, with: impl Serialize) {
        let with = match serde_json::to_value(with) {
            Ok(with) => with,
            Err(e) => return tracing::warn!("{what}: {e}"),
        };
        let phone = self.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = phone.ask::<serde_json::Value>(what, with).await {
                tracing::warn!("{what}: {e}");
            }
        });
    }

    /// Hears what the phone says, from what it had to say before this on.
    pub fn listen(&self, hear: impl Fn(Said) + Send + Sync + 'static) {
        #[derive(Serialize)]
        struct Listen {
            to: Channel<serde_json::Value>,
        }
        let to = Channel::new(move |body| {
            let said = match &body {
                InvokeResponseBody::Json(json) => serde_json::from_str(json),
                InvokeResponseBody::Raw(raw) => serde_json::from_slice(raw),
            };
            match said {
                Ok(said) => hear(said),
                Err(e) => tracing::warn!("the phone said what nobody understands: {e}"),
            }
            Ok(())
        });
        self.tell("listen", Listen { to });
    }

    /// What the person calls it, or else what it is.
    pub async fn name(&self) -> Option<String> {
        #[derive(Deserialize)]
        struct Name {
            name: Option<String>,
        }
        self.ask::<Name>("name", Nothing {}).await.ok()?.name
    }

    // ----- pages of a browser ------------------------------------------------

    /// Shows a page over Envelope, in a browser where the person is signed in
    /// to what they are signed in to anywhere, until that comes back to an
    /// address beginning with `back`. Answers with that address.
    pub async fn visit(&self, url: &str, back: &str) -> Result<String, Stopped> {
        #[derive(Serialize)]
        struct Visit<'a> {
            url: &'a str,
            back: &'a str,
        }
        #[derive(Deserialize)]
        struct Visited {
            address: String,
        }
        let visited: Visited = self.ask("visit", Visit { url, back }).await?;
        Ok(visited.address)
    }

    /// Puts that page away, if it is still there.
    pub fn leave(&self) {
        self.tell("leave", Nothing {});
    }

    /// Hands a link to the app for it.
    pub async fn open(&self, url: &str) -> Result<(), Stopped> {
        #[derive(Serialize)]
        struct Open<'a> {
            url: &'a str,
        }
        self.ask("open", Open { url }).await
    }

    // ----- files ---------------------------------------------------------------

    /// Shows a file as the phone shows files, from where it can also be sent
    /// on or kept.
    pub async fn show(&self, file: &Path, mime: Option<&str>) -> Result<(), Stopped> {
        self.ask("show", Shown { file, mime }).await
    }

    /// Asks where these files should go, and puts them there. False when the
    /// person thought better of it.
    pub async fn keep(&self, files: &[PathBuf]) -> Result<bool, Stopped> {
        #[derive(Serialize)]
        struct Files<'a> {
            files: &'a [PathBuf],
        }
        #[derive(Deserialize)]
        struct Kept {
            kept: bool,
        }
        let kept: Kept = self.ask("keep", Files { files }).await?;
        Ok(kept.kept)
    }

    /// Reads a file that another app hands over, into the folder `to`, and
    /// answers with where it is there.
    #[cfg(target_os = "android")]
    pub async fn fetch(&self, url: &str, to: &Path) -> Result<PathBuf, Stopped> {
        #[derive(Serialize)]
        struct Fetch<'a> {
            url: &'a str,
            to: &'a Path,
        }
        #[derive(Deserialize)]
        struct Fetched {
            file: PathBuf,
        }
        let fetched: Fetched = self.ask("fetch", Fetch { url, to }).await?;
        Ok(fetched.file)
    }

    // ----- notifications ---------------------------------------------------------

    /// Whether Envelope may show any.
    pub async fn may_notify(&self) -> May {
        #[derive(Deserialize)]
        struct Told {
            may: May,
        }
        let told = self.ask::<Told>("mayNotify", Nothing {}).await;
        told.map_or(May::No, |told| told.may)
    }

    /// Asks the person, where the phone lets Envelope ask, and answers with
    /// whether it may. `again`: also when they were asked before.
    pub async fn ask_to_notify(&self, again: bool) -> bool {
        #[derive(Serialize)]
        struct Ask {
            again: bool,
        }
        #[derive(Deserialize)]
        struct Answer {
            yes: bool,
        }
        let answer = self.ask::<Answer>("askToNotify", Ask { again }).await;
        answer.is_ok_and(|answer| answer.yes)
    }

    /// Shows the person where the phone lets them say it.
    pub fn notify_settings(&self) {
        self.tell("notifySettings", Nothing {});
    }

    /// What the sorts of notifications are called.
    pub fn sorts(&self, sorts: &[Sort<'_>]) {
        #[derive(Serialize)]
        struct Sorts<'a> {
            sorts: &'a [Sort<'a>],
        }
        self.tell("sorts", Sorts { sorts });
    }

    /// The words of notifications that the server sends while the shell does
    /// not run. Android finds them where the shell keeps them.
    #[cfg(target_os = "ios")]
    pub fn words(&self, words: &std::collections::HashMap<String, String>) {
        #[derive(Serialize)]
        struct Words<'a> {
            words: &'a std::collections::HashMap<String, String>,
        }
        self.tell("words", Words { words });
    }

    pub fn notify(&self, note: &Note<'_>) {
        self.tell("notify", note);
    }

    /// What those are about that the phone shows at the moment.
    pub async fn notified(&self) -> Vec<String> {
        #[derive(Deserialize)]
        struct Notified {
            about: Vec<String>,
        }
        let notified = self.ask::<Notified>("notified", Nothing {}).await;
        notified.map_or_else(|_| Vec::new(), |notified| notified.about)
    }

    /// Takes back those about things nobody has to be told of any more.
    pub fn unnotify(&self, about: &[String]) {
        #[derive(Serialize)]
        struct About<'a> {
            about: &'a [String],
        }
        self.tell("unnotify", About { about });
    }

    /// The number on Envelope's icon.
    pub fn badge(&self, count: i64) {
        #[derive(Serialize)]
        struct Badge {
            count: i64,
        }
        self.tell("badge", Badge { count });
    }

    /// Asks for an address where `server` can send notifications while
    /// Envelope does not run; `key` is the server's (VAPID). It comes with
    /// [`Said::Push`]. Without a key it wants none any more.
    pub fn push(&self, key: Option<&str>, server: &str) {
        #[derive(Serialize)]
        struct Push<'a> {
            key: Option<&'a str>,
            server: &'a str,
        }
        self.tell("push", Push { key, server });
    }

    /// Envelope has looked for mail, as [`Said::Look`] let it.
    pub fn looked(&self, turn: u32) {
        #[derive(Serialize)]
        struct Looked {
            turn: u32,
        }
        self.tell("looked", Looked { turn });
    }

    // ----- newer versions --------------------------------------------------------

    #[cfg(target_os = "android")]
    pub async fn may_update(&self) -> MayUpdate {
        self.ask("mayUpdate", Nothing {}).await.unwrap_or_default()
    }

    /// Has the phone put this file in the place of Envelope, which ends then:
    /// it answers only where that comes to nothing. Until the person has let
    /// Envelope do that, the phone asks them.
    #[cfg(target_os = "android")]
    pub async fn update(&self, file: &Path) -> Stopped {
        let mime = None;
        let answer = self.ask::<serde_json::Value>("update", Shown { file, mime });
        answer.await.err().unwrap_or(Stopped::Cancelled)
    }

    /// The same once nobody has looked at Envelope for a while, and only where
    /// the phone asks nobody. Without a file it does not, any more.
    #[cfg(target_os = "android")]
    pub fn update_later(&self, file: Option<&Path>) {
        #[derive(Serialize)]
        struct Later<'a> {
            file: Option<&'a Path>,
        }
        self.tell("updateLater", Later { file });
    }

    // ----- secrets ---------------------------------------------------------------

    /// Seals a text with a key that never leaves this phone's hardware.
    #[cfg(target_os = "android")]
    pub async fn seal(&self, text: &str) -> Result<String, Stopped> {
        let sealed: Text = self.ask("seal", Text { text: text.into() }).await?;
        Ok(sealed.text)
    }

    /// Opens what [`Phone::seal`] sealed. `None` where the key is not there
    /// any more.
    #[cfg(target_os = "android")]
    pub async fn unseal(&self, text: &str) -> Result<Option<String>, Stopped> {
        #[derive(Deserialize)]
        struct Unsealed {
            text: Option<String>,
        }
        let text = text.into();
        let unsealed: Unsealed = self.ask("unseal", Text { text }).await?;
        Ok(unsealed.text)
    }
}

#[derive(Serialize)]
struct Shown<'a> {
    file: &'a Path,
    mime: Option<&'a str>,
}

#[cfg(target_os = "android")]
#[derive(Serialize, Deserialize)]
struct Text {
    text: String,
}
