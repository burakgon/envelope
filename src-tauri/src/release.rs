//! What is known of newer versions of Envelope, and how one is fetched. GitHub
//! is asked what the latest release is; nothing about the person or their mail
//! goes out.
//!
//! Every file of a release was signed with the project's key, as the version it
//! is said to be: whoever gets hold of the downloads can neither slip in a
//! program of their own nor an old Envelope with a hole in it. How it takes the
//! place of the one before is a matter of the system (`updates.rs`,
//! `phone/updates.rs`).

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::Duration;

use minisign_verify::{PublicKey, Signature};
use serde::{Deserialize, Serialize};

pub const RELEASES: &str = "https://github.com/burakgon/envelope/releases";
/// The public half of the key releases are signed with. Whoever makes releases
/// of their own has another.
pub const KEY: &str = match option_env!("ENVELOPE_UPDATE_KEY") {
    Some(key) => key,
    None => "RWSbhcoj5+8lnFlLY77vkF9oGsiXA9VgvlnmpE1DjNn6isXfTir8xW+Y",
};
/// No Envelope is larger than this.
pub const LARGEST: u64 = 400 * 1024 * 1024;
/// A download that brings nothing for this long has broken off.
pub const STALLED: Duration = Duration::from_secs(60);

/// This version. The compiler puts it nowhere else, as a test makes newer
/// versions by writing another number over it (scripts/update-e2e.mjs).
pub fn current() -> &'static str {
    std::hint::black_box(env!("CARGO_PKG_VERSION"))
}

/// A version newer than the one that runs, as the interface is told of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    /// Without the `v`: `0.5.0`.
    pub version: String,
    /// Its page, with the notes and the download.
    pub url: String,
    /// Envelope can put it in the place of this one.
    pub installs: bool,
    /// It is there, and runs from the next start on.
    pub installed: bool,
    /// It is on its way.
    pub fetching: bool,
    /// It was here, and did not run on this computer.
    pub refused: bool,
}

/// The latest release, and the file of it for this system.
#[derive(Debug, Clone)]
pub struct Latest {
    pub version: String,
    pub size: u64,
    /// minisign's, as its tools write it.
    pub signature: String,
}

/// What a release says of itself (`latest.json`, made in
/// .github/workflows/release.yml).
#[derive(Debug, Deserialize)]
struct Said {
    version: String,
    /// The AppImage. It has no name of its own: Envelopes up to 0.10 look for
    /// it here.
    #[serde(flatten)]
    appimage: Option<Signed>,
    macos: Option<Signed>,
    android: Option<Signed>,
}

/// One of its files.
#[derive(Debug, Deserialize)]
struct Signed {
    size: u64,
    signature: String,
    /// The oldest version of the system that it runs on.
    needs: Option<String>,
}

impl Said {
    /// What there is for a system: nothing, too, where this one's is older than
    /// the file needs.
    fn of(self, os: &str, system: Option<&str>) -> Option<Latest> {
        let file = match os {
            "android" => self.android,
            "macos" => self.macos,
            _ => self.appimage,
        }?;
        let older = |needs: &str| system.is_some_and(|system| is_newer(needs, system));
        if file.needs.as_deref().is_some_and(older) {
            tracing::info!("Envelope {} needs a newer system", self.version);
            return None;
        }
        Some(Latest {
            version: self.version,
            size: file.size,
            signature: file.signature,
        })
    }
}

/// How to answer for the latest release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Look {
    /// Ask GitHub now.
    Now,
    /// Only what was found, without asking.
    Known,
}

/// The latest release at `releases`, if it has a file for this `system`.
pub async fn latest(releases: &str, system: Option<&str>) -> Result<Option<Latest>, String> {
    let answer = http()?
        .get(format!("{releases}/latest/download/latest.json"))
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(shown)?;
    // Releases from before there were AppImages that replace themselves.
    if answer.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let answer = answer.error_for_status().map_err(shown)?;
    let text = envelope_net::read_limited(answer, 64 * 1024)
        .await
        .map_err(|e| e.to_string())?;
    let said: Said = serde_json::from_slice(&text)
        .map_err(|e| format!("GitHub's answer makes no sense: {e}"))?;
    Ok(said.of(std::env::consts::OS, system))
}

fn http() -> Result<reqwest::Client, String> {
    envelope_net::http()
        .user_agent(concat!("Envelope/", env!("CARGO_PKG_VERSION")))
        .read_timeout(STALLED)
        .build()
        .map_err(shown)
}

/// Without the address, which is long and says nothing.
fn shown(e: reqwest::Error) -> String {
    let e = e.without_url();
    let mut last: &dyn std::error::Error = &e;
    while let Some(cause) = last.source() {
        last = cause;
    }
    last.to_string()
}

pub fn not_stored(e: io::Error) -> String {
    format!("the new version could not be stored: {e}")
}

/// Writes what is at `url` to `file`, when it is as large as `latest` says.
/// What it is has to be seen then ([`check`]).
pub async fn fetch(
    file: &Path,
    url: &str,
    latest: &Latest,
    progress: impl Fn(u64),
) -> Result<File, String> {
    if latest.size > LARGEST {
        return Err("the new version is too large to be one".into());
    }
    let mut out = File::create(file).map_err(not_stored)?;
    let mut answer = http()?
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(shown)?;
    let (mut size, mut percent) = (0, 0);
    progress(percent);
    while let Some(bytes) = answer.chunk().await.map_err(shown)? {
        size += bytes.len() as u64;
        if size > latest.size {
            break;
        }
        // Short, and written behind by the system.
        out.write_all(&bytes).map_err(not_stored)?;
        let now = size * 100 / latest.size;
        if now > percent {
            percent = now;
            progress(percent);
        }
    }
    if size != latest.size {
        return Err("the new version did not come as it was announced".into());
    }
    Ok(out)
}

/// Whether the file is the version it is said to be, by our word.
pub fn check(file: &Path, latest: &Latest, key: &str) -> Result<(), String> {
    let wrong = |_| "the new version is not signed by Envelope's makers".to_owned();
    let key = PublicKey::from_base64(key).map_err(wrong)?;
    let signature = Signature::decode(&latest.signature).map_err(wrong)?;
    let mut verifier = key.verify_stream(&signature).map_err(wrong)?;
    let mut data = File::open(file).map_err(|e| e.to_string())?;
    let mut buffer = vec![0; 256 * 1024];
    loop {
        match data.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => verifier.update(&buffer[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    verifier.finalize().map_err(wrong)?;
    // The signature is over this line too (`tauri signer sign --app-version`).
    let version = format!("version:{}", latest.version);
    let named = signature
        .trusted_comment()
        .split('\t')
        .any(|w| w == version);
    if !named {
        return Err("what was signed is another version of Envelope".into());
    }
    Ok(())
}

/// Whether version `a` comes after `b` (`major.minor.patch`; a missing part
/// counts as 0, and anything after a `-` or `+` is ignored).
pub fn is_newer(a: &str, b: &str) -> bool {
    fn parts(v: &str) -> Option<[u64; 3]> {
        let core = v.trim().trim_start_matches('v').split(['-', '+']).next()?;
        let mut out = [0; 3];
        for (i, p) in core.split('.').enumerate() {
            *out.get_mut(i)? = p.parse().ok()?;
        }
        Some(out)
    }
    matches!((parts(a), parts(b)), (Some(a), Some(b)) if a > b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_system_has_a_file_of_its_own() {
        const TEXT: &str = r#"{ "version": "0.11.0", "size": 11, "signature": "s",
            "macos": { "size": 12, "signature": "m", "needs": "13.0" },
            "android": { "size": 13, "signature": "a", "needs": "29" } }"#;
        let said = |text: &str, os, system: Option<&str>| {
            let said: Said = serde_json::from_str(text).unwrap();
            said.of(os, system).map(|it| (it.version, it.size))
        };
        let is = |size| Some(("0.11.0".to_owned(), size));
        assert_eq!(said(TEXT, "linux", None), is(11));
        assert_eq!(said(TEXT, "macos", Some("13.0.0")), is(12));
        assert_eq!(said(TEXT, "macos", Some("26.1.0")), is(12));
        assert_eq!(said(TEXT, "macos", Some("12.7.6")), None, "too old for it");
        assert_eq!(said(TEXT, "android", Some("37")), is(13));
        assert_eq!(said(TEXT, "android", Some("28")), None, "too old for it");
        // Releases that have only one of them, as those up to 0.10.
        let linux = r#"{ "version": "0.11.0", "size": 11, "signature": "s" }"#;
        assert_eq!(said(linux, "macos", Some("26.1.0")), None);
        assert_eq!(said(linux, "android", Some("37")), None);
        assert_eq!(said(linux, "linux", None), is(11));
        let mac = r#"{ "version": "0.11.0", "macos": { "size": 12, "signature": "m" } }"#;
        assert_eq!(said(mac, "linux", None), None);

        /// What Envelopes up to 0.10 read.
        #[derive(Deserialize)]
        struct Before {
            version: String,
            size: u64,
            signature: String,
        }
        let before: Before = serde_json::from_str(TEXT).unwrap();
        assert_eq!((before.version.as_str(), before.size), ("0.11.0", 11));
        assert_eq!(before.signature, "s");
    }

    #[test]
    fn our_key_is_one() {
        assert!(PublicKey::from_base64(KEY).is_ok());
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(is_newer("0.5.0", "0.4.0"));
        assert!(is_newer("0.10.0", "0.9.3"));
        assert!(is_newer("v1.0", "0.99.99"));
        assert!(is_newer("0.4.1", "0.4.0"));
        assert!(!is_newer("0.4.0", "0.4.0"));
        assert!(!is_newer("0.3.9", "0.4.0"));
        assert!(!is_newer("0.4.0-beta.1", "0.4.0"));
        assert!(!is_newer("nightly", "0.4.0"));
        assert!(!is_newer("1.2.3.4", "0.4.0"));
    }
}
