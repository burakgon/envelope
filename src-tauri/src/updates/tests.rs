use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;

use super::*;

/// A key made for these tests (`tauri signer generate`).
const TEST_KEY: &str = "RWQ29whPHRDkURPSVYFuZa79UrEFXJsXSc9fl1brPQdWkTxhT1Vw6hmq";
/// What it signed, as version 0.9.0.
const NEW: &[u8] = b"an AppImage";
const SIGNATURE: &str = "\
untrusted comment: signature from tauri secret key
RUQ29whPHRDkUUHK+DYoSCvR11ngMsV9rASxZlkg4Fcf40xTXYeGAcrSa+og8mXMy1MdDG9gtnTEX8FZUL9aPkme8287p3KYPQo=
trusted comment: timestamp:1798282074\tfile:Envelope-0.9.0-x86_64.AppImage\tversion:0.9.0
aRSCiVwyU5hXxEPqpMK7DxZaF9y3viSt5Qf8lGOFEKUd4JKYgXs5jd6kfnOQYkGTLXnc5JykLLk/50/8DyG7DA==
";

fn latest(version: &str) -> Latest {
    Latest {
        version: version.into(),
        size: NEW.len() as u64,
        signature: SIGNATURE.into(),
    }
}

/// Answers every request with this.
fn serve(status: &'static str, body: &'static [u8]) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            while lines.next().is_some_and(|l| l.is_ok_and(|l| !l.is_empty())) {}
            let length = body.len();
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(&[head.as_bytes(), body].concat());
        }
    });
    at
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("envelope-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let folder = Folder(dir);
        std::fs::write(folder.file(), "the old one").unwrap();
        let mode = std::fs::Permissions::from_mode(0o750);
        std::fs::set_permissions(folder.file(), mode).unwrap();
        folder
    }

    fn file(&self) -> PathBuf {
        self.0.join("Envelope.AppImage")
    }

    fn has(&self) -> String {
        std::fs::read_to_string(self.file()).unwrap()
    }

    fn names(&self) -> Vec<String> {
        let entries = std::fs::read_dir(&self.0).unwrap();
        entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn takes_the_place_of_the_old_one() {
    let folder = Folder::new("replace");
    // Left by a computer that stopped in the middle of the last one.
    std::fs::write(folder.0.join(".Envelope.AppImage.next"), [0; 99]).unwrap();
    let url = serve("200 OK", NEW);
    replace(&folder.file(), &url, &latest("0.9.0"), TEST_KEY)
        .await
        .unwrap();
    assert_eq!(folder.has(), "an AppImage");
    let mode = std::fs::metadata(folder.file()).unwrap().permissions();
    assert_eq!(mode.mode() & 0o777, 0o750, "runs for whom the old one ran");
    assert_eq!(folder.names(), ["Envelope.AppImage"]);
}

#[tokio::test]
async fn nothing_else_takes_it() {
    let folder = Folder::new("refuse");
    let as_good = serve("200 OK", NEW);
    let changed = serve("200 OK", b"an AppImagf");
    let longer = serve("200 OK", b"an AppImage and more");
    let shorter = serve("200 OK", b"an App");
    let gone = serve("404 Not Found", b"");
    let unsigned = Latest {
        signature: "untrusted comment: x\nAAAA\n".into(),
        ..latest("0.9.0")
    };
    let huge = Latest {
        size: LARGEST + 1,
        ..latest("0.9.0")
    };
    // Another key: ours never signed that.
    let ours = KEY;
    for (url, latest, key, why) in [
        (&changed, latest("0.9.0"), TEST_KEY, "not signed"),
        (&as_good, latest("0.9.0"), ours, "not signed"),
        (&as_good, unsigned, TEST_KEY, "not signed"),
        // Signed, but as an older version than it is announced to be.
        (&as_good, latest("1.0.0"), TEST_KEY, "another version"),
        (&longer, latest("0.9.0"), TEST_KEY, "as it was announced"),
        (&shorter, latest("0.9.0"), TEST_KEY, "as it was announced"),
        (&as_good, huge, TEST_KEY, "too large"),
        (&gone, latest("0.9.0"), TEST_KEY, "404"),
    ] {
        let error = replace(&folder.file(), url, &latest, key).await;
        let error = error.expect_err(why);
        assert!(error.contains(why), "{error}, not {why}");
        assert_eq!(folder.has(), "the old one", "{why}");
        assert_eq!(folder.names(), ["Envelope.AppImage"], "{why}");
    }
}

#[tokio::test]
async fn knows_the_latest_release() {
    let text = br#"{ "version": "0.9.0", "size": 11, "signature": "s", "more": 1 }"#;
    let found = super::latest(&serve("200 OK", text)).await.unwrap();
    assert_eq!(found.unwrap().version, "0.9.0");
    // The releases up to 0.6 have no such file.
    let found = super::latest(&serve("404 Not Found", b"")).await;
    assert!(found.unwrap().is_none());
    assert!(super::latest(&serve("500 Oh", b"")).await.is_err());
    assert!(super::latest(&serve("200 OK", b"<html>")).await.is_err());
}

#[test]
fn says_what_is_there() {
    let next = format!(
        "{}.0.0",
        CURRENT.split('.').next().unwrap().parse::<u64>().unwrap() + 1
    );
    assert_eq!(told(None), None);
    assert_eq!(told(Some(latest(CURRENT))), None);
    let release = told(Some(latest(&next))).unwrap();
    assert_eq!(release.version, next);
    assert!(release.url.ends_with(&format!("/releases/tag/v{next}")));
    // Not where the tests run.
    assert!(!release.installs && !release.installed);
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
