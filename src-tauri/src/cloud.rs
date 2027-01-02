//! The mailbox, on the server of an Envelope account (docs/CLOUD.md). Commands
//! go to the server, and what happens in the mailbox comes from there over one
//! connection, also while no window is open, for the notifications and the
//! unread count. What windows were told, the interface keeps itself
//! (src/lib/api/cache.ts).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(not(target_os = "android"))]
use async_trait::async_trait;
#[cfg(not(target_os = "android"))]
use envelope_client::Keep;
#[cfg(not(target_os = "android"))]
use envelope_client::Keyring;
use envelope_client::{Cached, Client, Event, Failure, Server, Setup};
#[cfg(desktop)]
use envelope_client::{Page, Pages};
#[cfg(desktop)]
use envelope_model::FileInfo;
use envelope_model::{
    Account, CallError, EngineEvent, Folder, FolderRole, NotifyMode, ThreadPage, ThreadSummary,
    mime_of,
};
use parking_lot::Mutex;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Map, Value, json};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{broadcast, mpsc};

#[cfg(desktop)]
use crate::elsewhere::{self, FoundAccount};
use crate::here::{self, Computer, Paths};
#[cfg(desktop)]
use crate::strings;
use crate::{badge, notify};

type Result<T, E = Failure> = std::result::Result<T, E>;

/// Attachments and pictures that were looked at take this much of the disk.
const FILES: u64 = 512 * 1024 * 1024;
/// Settings of the person that the shell goes by, also while no window is
/// open and before the server has answered.
const SETTINGS: [&str; 4] = [
    "notifications",
    "calendarNotifications",
    "taskNotifications",
    "notificationSound",
];
/// What was missed comes all at once as the stream goes on after a break. It
/// is told of together, after this long.
const TOGETHER: Duration = Duration::from_millis(1500);
/// A reminder heard later than this after its event began says nothing.
const OVER: i64 = 10 * 60_000;
/// The server lets a sign-in with a provider take this long.
const CONNECT: Duration = Duration::from_secs(10 * 60 + 30);
/// Adding the account takes no longer than so many seconds once they are back.
const ADDING: u64 = 60;

/// Where a mailbox can be connected by signing in there.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Provider {
    Google,
    Microsoft,
}

/// The account's mailbox. Cheap to clone.
#[derive(Clone)]
pub struct Cloud {
    inner: Arc<Inner>,
}

struct Inner {
    app: AppHandle,
    client: Client,
    computer: Arc<Computer>,
    cache: PathBuf,
    path: PathBuf,
    kept: Mutex<Kept>,
    in_keyring: Arc<AtomicBool>,
    /// When the last event was heard before the stream there is now.
    heard_before: AtomicI64,
    /// Whether events are heard.
    live: AtomicBool,
    /// Sign-ins with Google or Microsoft that are under way in the browser,
    /// by the server's name for them.
    connects: Connects,
    missed: Mutex<Option<Missed>>,
    /// Files whose upload the person gives up, by their path.
    given_up: broadcast::Sender<String>,
}

/// What is known from the last time, kept in a file.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Kept {
    /// Who is signed in, as the server says it (`CloudSession`).
    session: Option<Box<RawValue>>,
    /// The server has ended that session.
    ended: bool,
    /// The tokens went into the desktop's keyring.
    in_keyring: bool,
    /// The last event heard, and when.
    last: Option<String>,
    heard_at: i64,
    settings: Map<String, Value>,
}

/// What the shell needs to know of a `CloudSession`.
#[derive(Deserialize)]
struct Session {
    user: User,
    device: String,
}

#[derive(Deserialize)]
struct User {
    id: String,
}

impl Kept {
    fn who(&self) -> Option<Session> {
        serde_json::from_str(self.session.as_ref()?.get()).ok()
    }
}

/// New mail that came while nobody listened.
#[derive(Default)]
struct Missed {
    mail: Vec<(i64, Vec<ThreadSummary>)>,
    /// What came since then is gone, and has to be looked up.
    since: Option<i64>,
}

/// Makes a directory, and closes it to other people on this computer.
fn for_nobody_else(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

impl Cloud {
    /// Nothing is asked of the server yet ([`Cloud::listen`]).
    pub fn open(
        app: &AppHandle,
        server: Server,
        paths: &Paths,
        computer: Arc<Computer>,
        device: Option<String>,
    ) -> Result<Cloud> {
        let mut dirs = vec![paths.data.clone(), paths.cache.clone()];
        // What the interface keeps of the mailbox.
        dirs.extend(app.path().app_local_data_dir().ok());
        for dir in dirs {
            if let Err(e) = for_nobody_else(&dir) {
                tracing::warn!(dir = %dir.display(), "others on this computer may look into this: {e}");
            }
        }
        let path = paths.data.join("account.json");
        let kept: Kept = std::fs::read(&path)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        let in_keyring = Arc::new(AtomicBool::new(kept.in_keyring));
        #[cfg(not(target_os = "android"))]
        let keep = {
            let known = kept.session.is_some();
            AtLogin {
                file: paths.data.join("secrets.json"),
                keyring: tokio::sync::Mutex::new(None),
                known,
                expected: AtomicBool::new(kept.in_keyring && known && !kept.ended),
                in_keyring: in_keyring.clone(),
            }
        };
        #[cfg(target_os = "android")]
        let keep = crate::system::keep::Sealed::new(app, paths.data.join("session"));
        let client = Client::new(Setup {
            server,
            keep: Arc::new(keep),
            files: paths.cache.join("account"),
            files_limit: FILES,
            device,
        })?;
        Ok(Cloud {
            inner: Arc::new(Inner {
                app: app.clone(),
                client,
                computer,
                cache: paths.cache.clone(),
                path,
                kept: Mutex::new(kept),
                in_keyring,
                heard_before: AtomicI64::new(0),
                live: AtomicBool::new(false),
                connects: Mutex::default(),
                missed: Mutex::default(),
                given_up: broadcast::channel(16).0,
            }),
        })
    }

    pub fn server(&self) -> &Server {
        self.inner.client.server()
    }

    pub fn client(&self) -> &Client {
        &self.inner.client
    }

    /// Asks a command and reads its answer, for the shell itself.
    pub async fn ask<T: DeserializeOwned>(&self, command: &str, args: &Value) -> Result<T> {
        let reply = self.inner.client.call(command, &args.to_string()).await?;
        parse(&reply.json)
    }

    /// Hears what happens in the mailbox from now on, once somebody is signed
    /// in. In the runtime.
    pub fn listen(&self) {
        // The listener does not keep this from going away.
        let inner = Arc::downgrade(&self.inner);
        let last = self.inner.kept.lock().last.clone();
        self.inner.client.listen(last, move |id, event| {
            if let Some(inner) = inner.upgrade() {
                Cloud { inner }.hear(id, event);
            }
        });
    }

    // ----- who is signed in --------------------------------------------------

    /// How things stand, for a window that has just loaded.
    pub async fn state(&self) -> Result<Value> {
        let (mut session, ended) = {
            let kept = self.inner.kept.lock();
            (kept.session.clone(), kept.ended)
        };
        let signed_in = match self.inner.client.is_signed_in().await {
            Ok(signed_in) => signed_in,
            // The keyring does not say. Whoever was signed in still is, and
            // their mail shows from what is kept of it.
            Err(e) if session.is_some() && !ended => {
                tracing::warn!("whether somebody is signed in is not known: {e}");
                true
            }
            Err(e) => return Err(e),
        };
        if signed_in && session.is_none() {
            // Signed in, and the answer to who that is was lost.
            session = Some(self.look_who().await?);
        }
        Ok(json!({
            "signedIn": signed_in,
            "session": session,
            "live": self.inner.live.load(Ordering::SeqCst),
            "online": self.inner.client.is_online(),
        }))
    }

    /// Asks the server who is signed in, and keeps it.
    pub async fn look_who(&self) -> Result<Box<RawValue>> {
        let answer = self
            .inner
            .client
            .request("GET", "/api/session", None)
            .await?;
        let session: Box<RawValue> = parse(&answer)?;
        parse::<Session>(session.get())?;
        {
            let mut kept = self.inner.kept.lock();
            let before = kept.who().map(|who| who.user.id);
            let after = parse::<Session>(session.get())?.user.id;
            if before.is_some_and(|before| before != after) {
                // Somebody else: nothing of the one before is theirs.
                *kept = Kept::default();
            }
            kept.session = Some(session.clone());
            kept.ended = false;
        }
        self.keep();
        Ok(session)
    }

    /// Signs in through the browser, which `visit` shows the server's page
    /// until it comes back to the app, with the address that this answers
    /// with. Dropping the future cancels it. Answers with who it is.
    #[cfg(mobile)]
    pub async fn sign_in(
        &self,
        visit: impl AsyncFnOnce(&str) -> Result<String>,
    ) -> Result<Box<RawValue>> {
        let sign_in = self.inner.client.sign_in_to(crate::system::BACK)?;
        #[cfg(target_os = "android")]
        crate::system::begun::keep(self.server(), sign_in.begun());
        let address = visit(sign_in.url()).await?;
        self.finish(sign_in, &address).await
    }

    /// Goes on with a sign-in that nobody waited for any more when the browser
    /// came back to `address`. Answers with who it is.
    #[cfg(target_os = "android")]
    pub async fn sign_in_begun(
        &self,
        begun: envelope_client::Begun,
        address: &str,
    ) -> Result<Box<RawValue>> {
        let sign_in = self.inner.client.sign_in_begun(begun);
        self.finish(sign_in, address).await
    }

    #[cfg(mobile)]
    async fn finish(
        &self,
        sign_in: envelope_client::AppSignIn,
        address: &str,
    ) -> Result<Box<RawValue>> {
        sign_in.finish(address).await?;
        #[cfg(target_os = "android")]
        crate::system::begun::forget();
        self.signed_in().await
    }

    /// Signs in through the browser, which `open` shows the server's page.
    /// Dropping the future cancels it. Answers with who it is.
    #[cfg(desktop)]
    pub async fn sign_in(
        &self,
        open: impl FnOnce(&str) -> Result<(), String> + Send,
    ) -> Result<Box<RawValue>> {
        let pages = Pages {
            done: Page {
                title: strings::get("native.signIn.doneTitle", "You’re signed in"),
                text: strings::get(
                    "native.signIn.doneText",
                    "You can close this tab and go back to Envelope.",
                ),
            },
            failed: Page {
                title: strings::get("native.signIn.failedTitle", "Sign-in was not completed"),
                text: strings::get(
                    "native.signIn.failedText",
                    "Go back to Envelope and try again.",
                ),
            },
        };
        let sign_in = self.inner.client.sign_in().await?;
        // In case that no browser comes up.
        self.tell(Told::Browser { url: sign_in.url() });
        open(sign_in.url()).map_err(|e| Failure::new("error", e))?;
        sign_in.finish(&pages).await?;
        self.signed_in().await
    }

    /// Somebody has just signed in here: who, for the windows too.
    async fn signed_in(&self) -> Result<Box<RawValue>> {
        let before = self.inner.kept.lock().who().map(|who| who.user.id);
        let session = self.look_who().await?;
        let after = parse::<Session>(session.get())?.user.id;
        if before.is_some_and(|before| before != after) {
            self.inner.client.forget_files().await;
            // From the beginning, not from where somebody else was.
            self.listen();
        }
        self.tell(Told::SignedIn { person: &after });
        Ok(session)
    }

    /// Signs out; nothing of the account stays here. False when the server
    /// could not be told.
    pub async fn sign_out(&self) -> Result<bool> {
        let told = self.inner.client.sign_out().await?;
        self.forget();
        // For whoever signs in next.
        self.listen();
        Ok(told)
    }

    fn forget(&self) {
        *self.inner.kept.lock() = Kept::default();
        *self.inner.missed.lock() = None;
        self.inner.live.store(false, Ordering::SeqCst);
        if let Err(e) = std::fs::remove_file(&self.inner.path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("what was known of the account is still here: {e}");
        }
        badge::refresh(&self.inner.app);
    }

    /// Something about the account itself, on the server's routes for it.
    pub async fn request(&self, method: &str, path: &str, body: Option<&str>) -> Result<String> {
        const ROUTES: [&str; 9] = [
            "/api/session",
            "/api/account",
            "/api/invites",
            "/api/devices",
            "/api/passkeys",
            "/api/identities",
            "/api/recovery",
            "/api/agents",
            "/api/connect",
        ];
        let known = ROUTES.iter().any(|route| {
            path.strip_prefix(route)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?']))
        });
        if !known || path.contains("..") {
            return Err(Failure::new(
                "invalid",
                format!("{path} is not about an account."),
            ));
        }
        self.inner.client.request(method, path, body).await
    }

    /// Connects a Google or Microsoft mailbox. The person signs in on the page
    /// that `show` shows them, in a browser where they are signed in to
    /// Envelope too; how it ended comes with the events. `show` is through when
    /// they have left that page, where one can know.
    pub async fn connect<F>(
        &self,
        provider: Provider,
        hint: Option<String>,
        mailbox: Option<Value>,
        show: impl FnOnce(String) -> F,
    ) -> Result<Box<RawValue>>
    where
        F: Future<Output = Result<()>>,
    {
        #[derive(Deserialize)]
        struct Asked {
            url: String,
            state: String,
        }
        let provider = match provider {
            Provider::Google => "google",
            Provider::Microsoft => "microsoft",
        };
        let body = json!({ "hint": hint, "mailbox": mailbox, "phone": cfg!(mobile) });
        let asked = self
            .inner
            .client
            .request(
                "POST",
                &format!("/api/connect/{provider}"),
                Some(&body.to_string()),
            )
            .await?;
        let Asked { url, state } = parse(&asked)?;
        let (told, mut hears) = mpsc::unbounded_channel();
        self.inner.connects.lock().insert(state.clone(), told);
        let _over = Over {
            connects: &self.inner.connects,
            state: state.clone(),
        };
        let mut page = pin!(show(url));
        let mut late = pin!(tokio::time::sleep(CONNECT));
        loop {
            tokio::select! {
                Some(told) = hears.recv() => match told {
                    Some(result) => return result,
                    // What the server said meanwhile is gone.
                    None => match self.stands(&state).await.map(Stands::end) {
                        Some(Some(result)) => return result,
                        Some(None) => {}
                        None => return Err(Failure::new(
                            "network",
                            "The connection was lost. Look at the list of accounts, and try again.",
                        )),
                    },
                },
                gone = &mut page => break gone?,
                () = &mut late => {
                    return Err(Failure::new("cancelled", "The sign-in took too long."));
                }
            }
        }
        // The person has left the page: done with it, or not.
        for asked in 0..ADDING {
            let stands = self.stands(&state).await;
            // A server that does not know may still say it with the events.
            let waits = stands.as_ref().map_or(asked < 2, |now| now.back);
            if let Some(result) = stands.and_then(Stands::end) {
                return result;
            }
            if !waits {
                break;
            }
            let told = tokio::time::timeout(Duration::from_secs(1), hears.recv());
            if let Ok(Some(Some(result))) = told.await {
                return result;
            }
        }
        Err(Failure::new("cancelled", "Cancelled"))
    }

    /// How a sign-in with a provider stands. `None` when the server cannot say.
    async fn stands(&self, state: &str) -> Option<Stands> {
        let path = format!("/api/connect/{state}");
        let stands = self.inner.client.request("GET", &path, None).await;
        let stands = stands.and_then(|json| parse(&json));
        stands
            .inspect_err(|e| tracing::debug!("cannot ask how a sign-in stands: {e}"))
            .ok()
    }

    // ----- commands ----------------------------------------------------------

    /// Runs a command of the engine on the server. `key`: of a change that the
    /// interface keeps until it is made.
    pub async fn call(&self, command: &str, args: &str, key: Option<&str>) -> Result<String> {
        match command {
            "settings_get" => {
                let answer = self.inner.client.run(command, args, key, &nothing).await?;
                let mut settings: Map<String, Value> = parse(&answer)?;
                // Ones of this computer are not the server's to say.
                settings.retain(|key, _| !here::is_of_this_computer(key));
                self.remember(&settings);
                settings.extend(self.inner.computer.settings());
                Ok(serde_json::to_string(&settings).unwrap_or(answer))
            }
            "settings_set" => {
                let id = key;
                let Set { key, value } = parse(args)?;
                if self.set_here(&key, &value)? {
                    return Ok("null".into());
                }
                let answer = self.inner.client.run(command, args, id, &nothing).await?;
                self.remember(&Map::from_iter([(key, value)]));
                Ok(answer)
            }
            _ => self.with_files(command, args, key).await,
        }
    }

    /// Whether a mailbox has been added.
    #[cfg(mobile)]
    pub async fn has_mailbox(&self) -> bool {
        let accounts = self.ask::<Vec<Account>>("accounts", &json!({})).await;
        accounts.is_ok_and(|all| !all.is_empty())
    }

    /// Accounts set up in other mail programs on this computer that are not in
    /// the mailbox yet.
    #[cfg(desktop)]
    pub async fn accounts_elsewhere(&self) -> Result<Vec<FoundAccount>> {
        let accounts: Vec<Account> = self.ask("accounts", &json!({})).await?;
        let added: HashSet<String> = accounts.iter().map(|a| a.email.to_lowercase()).collect();
        tauri::async_runtime::spawn_blocking(move || {
            let Some(home) = std::env::home_dir() else {
                return Vec::new();
            };
            let config = std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .filter(|dir| dir.is_absolute())
                .unwrap_or_else(|| home.join(".config"));
            let mut found = elsewhere::find(&home, &config);
            found.retain(|account| !added.contains(&account.email.to_lowercase()));
            found
        })
        .await
        .map_err(|e| Failure::new("error", e.to_string()))
    }

    /// Keeps a setting that belongs to this computer; false for one of the
    /// person's.
    pub fn set_here(&self, key: &str, value: &Value) -> Result<bool> {
        if !here::is_of_this_computer(key) {
            return Ok(false);
        }
        self.inner
            .computer
            .set(key, value.clone())
            .map_err(|e| Failure::new("error", format!("This setting could not be kept: {e}")))?;
        Ok(true)
    }

    /// Runs a command that may send files from here first. The windows hear
    /// how far they are, and can give one up.
    async fn with_files(&self, command: &str, args: &str, key: Option<&str>) -> Result<String> {
        let sending: Mutex<HashSet<String>> = Mutex::default();
        let told: Mutex<Option<std::time::Instant>> = Mutex::default();
        let progress = |path: &str, done: u64, size: u64| {
            if done >= size {
                sending.lock().remove(path);
            } else {
                let mut told = told.lock();
                let first = sending.lock().insert(path.to_owned());
                // Often enough for the eye.
                if !first && told.is_some_and(|at| at.elapsed() < Duration::from_millis(100)) {
                    return;
                }
                *told = Some(std::time::Instant::now());
            }
            let _ = self.inner.app.emit("upload", Sending { path, done, size });
        };
        let mut given_up = self.inner.given_up.subscribe();
        let stopped = async {
            loop {
                match given_up.recv().await {
                    Ok(path) if sending.lock().contains(&path) => return path,
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => std::future::pending::<()>().await,
                }
            }
        };
        let answer = tokio::select! {
            answer = self.inner.client.run(command, args, key, &progress) => answer,
            _ = stopped => Err(Failure::new("cancelled", "Cancelled")),
        };
        // One that broke off is not on its way any more.
        for path in std::mem::take(&mut *sending.lock()) {
            let (path, done, size) = (path.as_str(), 0, 0);
            let _ = self.inner.app.emit("upload", Sending { path, done, size });
        }
        answer
    }

    /// Gives up sending a file.
    pub fn give_up(&self, path: String) {
        let _ = self.inner.given_up.send(path);
    }

    pub async fn ai_run(
        &self,
        task: &str,
        on_event: impl Fn(Box<RawValue>) + Send,
    ) -> Result<String> {
        self.inner.client.ai_run(task, on_event).await
    }

    /// An attachment as a file on this computer. `version`: which one its
    /// number means, as numbers are used again.
    pub async fn attachment(&self, id: i64, version: Option<&str>) -> Result<Cached> {
        self.inner.client.attachment(id, version).await
    }

    pub async fn inline_image(
        &self,
        message: i64,
        cid: &str,
        version: Option<&str>,
    ) -> Result<Cached> {
        self.inner.client.inline(message, cid, version).await
    }

    /// A file somebody chose on this computer, which the server now calls
    /// `path`.
    pub fn sent(&self, path: &str) -> Option<Cached> {
        let path = self.inner.client.sent(path)?;
        let mime = mime_of(&path).into();
        Some(Cached { path, mime })
    }

    /// A picture or file that was pasted or dropped, sent to the server.
    #[cfg(desktop)]
    pub async fn stash(&self, name: &str, data: Vec<u8>) -> Result<FileInfo> {
        let file = self.inner.client.upload_bytes(name, data).await?;
        Ok(FileInfo {
            path: file.path,
            filename: file.filename,
            mime_type: file.mime_type,
            size: file.size,
        })
    }

    /// An attachment of a message opened from a file, as a file of its own.
    pub async fn file_part(&self, message: &Path, part: &str, name: &str) -> Result<PathBuf> {
        static OPENED: AtomicU32 = AtomicU32::new(1);
        let number = OPENED.fetch_add(1, Ordering::Relaxed);
        let name = Path::new(name).file_name().unwrap_or("file".as_ref());
        // Among the files that go when there are too many of them.
        let dir = self
            .inner
            .cache
            .join("account")
            .join(format!("opened-{}-{number}", std::process::id()));
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| Failure::new("error", format!("The file could not be kept: {e}")))?;
        let target = dir.join(name);
        let args = json!({ "path": message, "partId": part, "target": target });
        self.call("file_part_save", &args.to_string(), None).await?;
        Ok(target)
    }

    /// The unread mail of the inboxes; `None` while nobody is signed in.
    pub async fn unread(&self) -> Result<Option<i64>> {
        if self.inner.kept.lock().session.is_none() {
            return Ok(None);
        }
        let folders: Vec<Folder> = match self.ask("folders", &json!({})).await {
            Err(e) if e.is_signed_out() => return Ok(None),
            folders => folders?,
        };
        let inboxes = folders.iter().filter(|f| f.role == Some(FolderRole::Inbox));
        Ok(Some(inboxes.map(|f| f.unread_count).sum()))
    }

    // ----- settings ----------------------------------------------------------

    /// A setting the shell goes by. Answers at once.
    pub fn setting(&self, key: &str) -> Option<Value> {
        if here::is_of_this_computer(key) {
            return self.inner.computer.setting(key);
        }
        debug_assert!(SETTINGS.contains(&key), "{key} is not kept here");
        self.inner.kept.lock().settings.get(key).cloned()
    }

    /// Keeps those settings that the shell goes by.
    fn remember(&self, settings: &Map<String, Value>) {
        let changed = {
            let mut kept = self.inner.kept.lock();
            let mut changed = false;
            for key in SETTINGS {
                let value = settings.get(key);
                if value.is_some() && value != kept.settings.get(key) {
                    kept.settings
                        .insert(key.into(), value.cloned().unwrap_or_default());
                    changed = true;
                }
            }
            changed
        };
        if changed {
            self.keep();
        }
    }

    // ----- what happens ------------------------------------------------------

    fn hear(&self, id: Option<&str>, event: Event) {
        let inner = &self.inner;
        let mut told_of = false;
        match event {
            Event::Hello(hello) => {
                inner.live.store(true, Ordering::SeqCst);
                let before = inner.kept.lock().heard_at;
                inner.heard_before.store(before, Ordering::SeqCst);
                if hello.resumed {
                    self.together(None);
                }
                self.tell(Told::Hello {
                    resumed: hello.resumed,
                });
                let cloud = self.clone();
                tauri::async_runtime::spawn(async move {
                    // Names and what the server offers change.
                    if let Err(e) = cloud.look_who().await {
                        tracing::debug!("the server did not say who is signed in: {e}");
                    }
                    if !hello.resumed
                        && let Err(e) = cloud.call("settings_get", "{}", None).await
                    {
                        tracing::debug!("the settings are not known: {e}");
                    }
                });
                badge::refresh(&inner.app);
            }
            Event::Engine(json) => told_of = self.engine(json),
            Event::Setting(json) => self.changed_elsewhere(&json),
            Event::Connect(json) => self.connected(&json),
            Event::Reset => {
                let since = inner.heard_before.load(Ordering::SeqCst);
                if since > 0 {
                    self.together(Some(since));
                }
                // How a sign-in with a provider ended may be among it.
                for waits in inner.connects.lock().values() {
                    let _ = waits.send(None);
                }
                self.tell(Told::Reset);
                badge::refresh(&inner.app);
            }
            Event::Lost => {
                inner.live.store(false, Ordering::SeqCst);
                self.tell(Told::Lost);
            }
            Event::Online(online) => {
                if !online {
                    inner.live.store(false, Ordering::SeqCst);
                }
                self.tell(Told::Online { online });
            }
            Event::SignedOut => self.ended(),
        }
        if let Some(id) = id {
            {
                let mut kept = inner.kept.lock();
                kept.last = Some(id.to_owned());
                kept.heard_at = now();
            }
            // So that the next start does not tell of it again. For all else
            // it does to keep it as Envelope ends.
            if told_of {
                self.keep();
            }
        }
    }

    fn tell(&self, told: Told<'_>) {
        let _ = self.inner.app.emit("cloud", told);
    }

    /// Something happened in the mailbox. Whether it was told of outside the
    /// windows.
    fn engine(&self, json: String) -> bool {
        let app = &self.inner.app;
        let mut told = false;
        match serde_json::from_str::<EngineEvent>(&json) {
            Ok(EngineEvent::NewMail {
                account_id,
                threads,
            }) => {
                told = true;
                match &mut *self.inner.missed.lock() {
                    Some(missed) => missed.mail.push((account_id, threads)),
                    None => notify::new_mail(app, account_id, &threads),
                }
            }
            Ok(EngineEvent::Reminder { start, .. }) if start < now() - OVER => {}
            Ok(event) => {
                told = !matches!(
                    event,
                    EngineEvent::MailChanged { .. }
                        | EngineEvent::FoldersChanged { .. }
                        | EngineEvent::SyncStatus { .. }
                );
                heard(app, &event);
            }
            // A newer server may say what this version does not know.
            Err(e) => tracing::debug!("an event of an unknown kind: {e}"),
        }
        let _ = app.emit_str("engine", json);
        told
    }

    /// The person changed a setting, on this device or another one.
    fn changed_elsewhere(&self, json: &str) {
        let Ok(mut change) = serde_json::from_str::<Map<String, Value>>(json) else {
            return tracing::warn!("a change of a setting that makes no sense");
        };
        let Some(Value::String(key)) = change.remove("key") else {
            return;
        };
        if here::is_of_this_computer(&key) {
            return;
        }
        // Set here: the windows have heard of it, and may have gone on since.
        let ours = self.inner.kept.lock().who().map(|who| who.device);
        if ours.is_some() && change.get("from").and_then(Value::as_str) == ours.as_deref() {
            return;
        }
        let cloud = self.clone();
        let value = change.remove("value");
        tauri::async_runtime::spawn(async move {
            // A large one is only named.
            let value = match value {
                Some(value) => value,
                None => match cloud
                    .ask::<Map<String, Value>>("settings_get", &json!({}))
                    .await
                {
                    Ok(mut all) => all.remove(&key).unwrap_or_default(),
                    Err(e) => return tracing::warn!("a changed setting was not heard: {e}"),
                },
            };
            cloud.remember(&Map::from_iter([(key.clone(), value.clone())]));
            let _ = cloud.inner.app.emit("setting", Set { key, value });
        });
    }

    /// A sign-in with Google or Microsoft ended, in some browser.
    fn connected(&self, json: &str) {
        let Ok(ended) = serde_json::from_str::<Stands>(json) else {
            return tracing::warn!("the end of a sign-in that makes no sense");
        };
        if let Some(waits) = self.inner.connects.lock().get(&ended.state) {
            let nothing = || Err(Failure::new("error", "The sign-in did not work."));
            let _ = waits.send(Some(ended.end().unwrap_or_else(nothing)));
        }
    }

    /// The server has ended the session: from another device, or for want of
    /// use. The mail kept here goes; what waits to be sent stays for when the
    /// same person signs in again.
    fn ended(&self) {
        let inner = &self.inner;
        inner.live.store(false, Ordering::SeqCst);
        let was_signed_in = {
            let mut kept = inner.kept.lock();
            let was = kept.session.is_some() && !kept.ended;
            kept.ended = kept.session.is_some();
            was
        };
        if !was_signed_in {
            return;
        }
        self.keep();
        let client = inner.client.clone();
        tauri::async_runtime::spawn(async move { client.forget_files().await });
        notify::signed_out(&inner.app);
        self.tell(Told::SignedOut);
    }

    /// Tells of the mail that came while nobody listened, once all of it is
    /// heard. `since`: it is not heard but looked up.
    fn together(&self, since: Option<i64>) {
        {
            let mut missed = self.inner.missed.lock();
            let known = missed.is_some();
            let missed = missed.get_or_insert_default();
            missed.since = missed.since.or(since);
            if known {
                return;
            }
        }
        #[cfg(mobile)]
        crate::system::push::catches_up(true);
        let cloud = self.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(TOGETHER).await;
            #[cfg(mobile)]
            crate::system::push::catches_up(false);
            let missed = cloud.inner.missed.lock().take().unwrap_or_default();
            if missed.mail.is_empty() && missed.since.is_none() {
                return;
            }
            for (account, threads) in cloud.still_new(missed).await {
                notify::new_mail(&cloud.inner.app, account, &threads);
            }
        });
    }

    /// The mail of `missed` that nobody has read meanwhile, on the phone for
    /// one, by account.
    async fn still_new(&self, missed: Missed) -> BTreeMap<i64, Vec<ThreadSummary>> {
        let query = json!({ "query": {
            "mailbox": { "kind": "unified", "role": "inbox" },
            "filter": { "unread": true },
            "sort": "newest", "messages": false, "offset": 0, "limit": 200,
        } });
        let unread = self.ask::<ThreadPage>("threads", &query).await;
        let accounts = match missed.since {
            Some(_) => self.ask::<Vec<Account>>("accounts", &json!({})).await,
            None => Ok(Vec::new()),
        };
        if let Err(e) = unread.as_ref().and(accounts.as_ref().map(|_| ())) {
            tracing::debug!("whether the new mail was read meanwhile is not known: {e}");
        }
        new_of(
            missed,
            unread.ok().map(|page| page.items),
            &accounts.unwrap_or_default(),
        )
    }

    // ----- comings and goings ------------------------------------------------

    /// Keeps what is known for the next start.
    pub fn keep(&self) {
        let text = {
            let mut kept = self.inner.kept.lock();
            if kept.session.is_none() {
                return;
            }
            kept.in_keyring = self.inner.in_keyring.load(Ordering::SeqCst);
            serde_json::to_vec(&*kept)
        };
        let written = text
            .map_err(std::io::Error::other)
            .and_then(|text| here::write(&self.inner.path, &text));
        if let Err(e) = written {
            tracing::warn!("what is known of the account was not kept: {e}");
        }
    }

    /// Before Envelope ends, or goes on with another server.
    pub async fn close(&self) {
        self.keep();
        self.inner.client.close().await;
    }
}

/// Something happened in the mailbox: what the person should know shows as a
/// notification.
fn heard(app: &AppHandle, event: &EngineEvent) {
    match event {
        EngineEvent::Reminder {
            event_id,
            title,
            start,
            location,
        } => notify::reminder(app, *event_id, title, *start, location.as_deref()),
        EngineEvent::SendFailed {
            error,
            retrying: false,
            ..
        } => notify::send_failed(app, error),
        EngineEvent::SendUnclear { subject, .. } => notify::send_unclear(app, subject),
        EngineEvent::FollowUpDue { thread_id, subject } if !subject.is_empty() => {
            notify::follow_up(app, *thread_id, subject)
        }
        EngineEvent::TaskDue {
            task_id,
            title,
            due_at,
        } => notify::task_due(app, *task_id, title, *due_at),
        EngineEvent::FoldersChanged { .. }
        | EngineEvent::MailChanged { .. }
        | EngineEvent::AccountsChanged => badge::refresh(app),
        _ => {}
    }
}

/// What the windows hear of the connection and of who is signed in (`cloud`).
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "type")]
enum Told<'a> {
    /// Events are heard from now on; `resumed`: also those missed.
    Hello {
        resumed: bool,
    },
    /// What was missed is gone.
    Reset,
    /// Nothing is heard until the next `Hello`.
    Lost,
    Online {
        online: bool,
    },
    /// The server has ended the session.
    SignedOut,
    SignedIn {
        person: &'a str,
    },
    /// The page that somebody signs in on.
    #[cfg(desktop)]
    Browser {
        url: &'a str,
    },
}

/// A setting, as `settings_set` has it and the windows hear it.
#[derive(Clone, Serialize, Deserialize)]
struct Set {
    key: String,
    value: Value,
}

/// How far a file is on its way to the server (`upload`); of size 0 when it
/// is not on its way any more.
#[derive(Clone, Serialize)]
struct Sending<'a> {
    path: &'a str,
    done: u64,
    size: u64,
}

fn nothing(_: &str, _: u64, _: u64) {}

fn parse<T: DeserializeOwned>(text: &str) -> Result<T> {
    serde_json::from_str(text).map_err(|e| {
        tracing::warn!("an answer that makes no sense: {e}");
        Failure::new(
            "error",
            "Envelope’s server gave an answer that makes no sense.",
        )
    })
}

/// Who waits for a sign-in with a provider, by the server's name for it. They
/// hear the account, or what went wrong, or `None`: something was missed.
type Connects = Mutex<HashMap<String, mpsc::UnboundedSender<Option<Result<Box<RawValue>>>>>>;

/// How a sign-in with a provider stands, in the server's words.
#[derive(Deserialize)]
struct Stands {
    state: String,
    /// The person is back from the provider.
    #[serde(default)]
    back: bool,
    ok: Option<Box<RawValue>>,
    err: Option<CallError>,
}

impl Stands {
    /// What came of it, once there is something.
    fn end(self) -> Option<Result<Box<RawValue>>> {
        match (self.ok, self.err) {
            (Some(account), _) => Some(Ok(account)),
            (None, Some(err)) => Some(Err(err.into())),
            (None, None) => None,
        }
    }
}

/// Forgets a sign-in with a provider that nobody waits for any more.
struct Over<'a> {
    connects: &'a Connects,
    state: String,
}

impl Drop for Over<'_> {
    fn drop(&mut self) {
        self.connects.lock().remove(&self.state);
    }
}

/// The new mail to tell of, by account: of what was missed, that which is
/// `unread` now (`None`: not known), each conversation once and as it was last.
/// What came since `Missed::since` was not heard and is found in `unread`;
/// there the notification settings of the accounts were not gone by yet.
fn new_of(
    missed: Missed,
    unread: Option<Vec<ThreadSummary>>,
    accounts: &[Account],
) -> BTreeMap<i64, Vec<ThreadSummary>> {
    let mut found: BTreeMap<i64, Vec<ThreadSummary>> = BTreeMap::new();
    let mut had = HashSet::new();
    if let Some(since) = missed.since {
        for thread in unread.into_iter().flatten() {
            let mode = accounts
                .iter()
                .find(|a| a.id == thread.account_id)
                .map(|a| a.config.notify);
            let wanted = match mode {
                Some(NotifyMode::All) => true,
                Some(NotifyMode::People) => {
                    thread.category.as_deref().is_none_or(|c| c == "people")
                }
                // Whose mail that is only the engine knows; better none.
                Some(NotifyMode::Vips | NotifyMode::None) | None => false,
            };
            if wanted && thread.last_date > since && !thread.muted && had.insert(thread.id) {
                found.entry(thread.account_id).or_default().push(thread);
            }
        }
        return found;
    }
    let unread: Option<HashSet<i64>> = unread.map(|list| list.iter().map(|t| t.id).collect());
    // The newest first, as the engine has them.
    for (account, threads) in missed.mail.into_iter().rev() {
        for thread in threads {
            if unread.as_ref().is_none_or(|ids| ids.contains(&thread.id)) && had.insert(thread.id) {
                found.entry(account).or_default().push(thread);
            }
        }
    }
    found
}

/// The session's place in the desktop's keyring. After a login it may be
/// there later than Envelope: a session known to be in it is waited for, and
/// nobody is signed out for it.
#[cfg(not(target_os = "android"))]
struct AtLogin {
    /// Without a keyring, a file.
    file: PathBuf,
    keyring: tokio::sync::Mutex<Option<Arc<Keyring>>>,
    /// Somebody was signed in at the last start. Else there is nothing to
    /// look for, and nobody has to unlock a keyring for it.
    known: bool,
    /// The session is in the keyring, and not in the file.
    expected: AtomicBool,
    in_keyring: Arc<AtomicBool>,
}

#[cfg(not(target_os = "android"))]
impl AtLogin {
    async fn keyring(&self) -> Arc<Keyring> {
        self.keyring
            .lock()
            .await
            .get_or_insert_with(|| Arc::new(Keyring::new(self.file.clone())))
            .clone()
    }
}

#[cfg(not(target_os = "android"))]
#[async_trait]
impl Keep for AtLogin {
    async fn load(&self) -> Result<Option<String>, String> {
        if !self.known {
            return Ok(None);
        }
        let keyring = self.keyring().await;
        let session = keyring.load().await?;
        if session.is_none() && self.expected.load(Ordering::SeqCst) && keyring.is_insecure().await
        {
            // It is looked for once: the next try begins anew.
            *self.keyring.lock().await = None;
            return Err("the keyring is not there yet".into());
        }
        Ok(session)
    }

    async fn save(&self, session: &str) -> Result<(), String> {
        let keyring = self.keyring().await;
        keyring.save(session).await?;
        self.in_keyring
            .store(!keyring.is_insecure().await, Ordering::SeqCst);
        Ok(())
    }

    async fn clear(&self) -> Result<(), String> {
        self.expected.store(false, Ordering::SeqCst);
        self.keyring().await.clear().await
    }
}
