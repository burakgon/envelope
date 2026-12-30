use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;

use super::trial::beside;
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

/// An app as it is on macOS, in an archive, which a key signed that is gone.
/// Its program says that it is Envelope 0.9.0.
const APP: &[u8] = include_bytes!("tests/Envelope.app.tar.gz");
const APP_KEY: &str = "RWSH4MplhJfjoXaVx340mcfzq2GwoAw6b7KYmD4vbYqJkq6l655GLhQv";
const APP_SIGNATURE: &str = "\
untrusted comment: signature from tauri secret key
RUSH4MplhJfjoWAx8GyNkOmiLrTR63dwR5DfwTjQNRM0Trs+lY4/HvO7TibxcYEL5+7CS8tYivOt4/97i35LsNVF8intdMa9jw8=
trusted comment: timestamp:1798593397\tfile:app.tar.gz\tversion:0.9.0
LFLvTmKe3JfBnLSXGjY4evEq0eJPW7yCtAg4cbImFjCvTvFHqIr7B4qxpY1SQYUns+/mQ7407bvufkegZna3BQ==
";

fn latest(version: &str) -> Latest {
    Latest {
        version: version.into(),
        size: NEW.len() as u64,
        signature: SIGNATURE.into(),
    }
}

/// All of it but asking the new version what it is: what is signed here is no
/// program.
async fn replace(file: &Path, url: &str, latest: &Latest, key: &str) -> Result<(), String> {
    let part = fetch(file, url, latest, key, |_| {}).await?;
    part.take_place(file.to_owned()).await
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
async fn an_app_that_is_a_folder_does_too() {
    let folder = Folder::new("app");
    let app = folder.0.join("Post & Kalender.app");
    let says = |app: &Path| std::fs::read_to_string(program(app)).unwrap();
    std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    std::fs::write(program(&app), "the old one").unwrap();
    let new = Latest {
        version: "0.9.0".into(),
        size: APP.len() as u64,
        signature: APP_SIGNATURE.into(),
    };
    let url = serve("200 OK", APP);
    // Not by our word: nothing of it is unpacked.
    assert!(fetch(&app, &url, &new, KEY, |_| {}).await.is_err());
    assert_eq!(folder.names().len(), 2, "{:?}", folder.names());

    let part = fetch(&app, &url, &new, APP_KEY, |_| {}).await.unwrap();
    part.says_its_version("0.9.0").await.unwrap();
    let trials = Trials::of(&folder.0);
    trials.begin(&app, "0.9.0");
    assert_eq!(says(&app), "the old one");
    part.take_place(app.clone()).await.unwrap();
    assert!(says(&app).contains("Envelope 0.9.0"));
    assert_eq!(says(&beside(&app, "before")), "the old one");
    // It did not run, and the one before is as it was.
    assert_eq!(trials.go_back(), Some(app.clone()));
    assert_eq!(says(&app), "the old one");
    let mut names = folder.names();
    names.sort();
    assert_eq!(
        names,
        ["Envelope.AppImage", "Post & Kalender.app", "update.json"]
    );
}

#[tokio::test]
async fn says_how_far_it_is() {
    let folder = Folder::new("progress");
    let url = serve("200 OK", NEW);
    let said = Mutex::new(Vec::new());
    let tell = |percent| said.lock().push(percent);
    let part = fetch(&folder.file(), &url, &latest("0.9.0"), TEST_KEY, tell).await;
    assert_eq!(said.into_inner(), [0, 100]);
    // Not wanted after all.
    drop(part);
    assert_eq!(folder.names(), ["Envelope.AppImage"]);
}

#[tokio::test]
async fn asks_the_new_one_what_it_is() {
    let folder = Folder::new("asked");
    for (program, what) in [
        ("echo something else; echo Envelope 0.9.0", Ok(())),
        ("echo Envelope 0.8.0", Err("does not say what it is")),
        ("echo no such library >&2; exit 127", Err("no such library")),
    ] {
        let part = Part(folder.0.join("next"));
        std::fs::write(
            &part.0,
            format!("#!/bin/sh\n[ $1 = --version ] && {program}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&part.0, std::fs::Permissions::from_mode(0o755)).unwrap();
        let said = part.says_its_version("0.9.0").await;
        match what {
            Ok(()) => assert_eq!(said, Ok(())),
            Err(why) => assert!(said.as_ref().is_err_and(|e| e.contains(why)), "{said:?}"),
        }
    }
    // Not a program at all.
    let part = Part(folder.0.join("next"));
    std::fs::write(&part.0, "text").unwrap();
    assert!(part.says_its_version("0.9.0").await.is_err());
}

#[test]
fn one_that_ends_badly_is_started_again() {
    let folder = Folder::new("badly");
    let trials = Trials::of(&folder.0);
    let start = |program: &str| {
        let mut command = std::process::Command::new("sh");
        command.args(["-c", program]).spawn().unwrap()
    };
    // With nothing at stake, nobody waits for its end.
    assert!(!ended_badly(start("exit 1"), &trials));
    trials.begin(&folder.file(), "9.0.0");
    assert!(ended_badly(start("exit 1"), &trials));
    assert!(ended_badly(start("kill -SEGV $$"), &trials));
    // Quit by the person.
    assert!(!ended_badly(start("exit 0"), &trials));
    // One that runs is left alone.
    trials.works("9.0.0");
    let since = Instant::now();
    assert!(!ended_badly(start("sleep 2; exit 1"), &trials));
    assert!(since.elapsed() < Duration::from_secs(1));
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
    let text = br#"{ "version": "0.9.0", "size": 11, "signature": "s", "more": 1,
        "macos": { "size": 12, "signature": "m", "needs": "13.0", "more": 1 } }"#;
    let found = super::latest(&serve("200 OK", text)).await.unwrap();
    let found = found.unwrap();
    assert_eq!(found.version, "0.9.0");
    // Each system has a file of its own.
    let ours = [(11, "s"), (12, "m")][usize::from(cfg!(target_os = "macos"))];
    assert_eq!((found.size, found.signature.as_str()), ours);
    // The releases up to 0.6 have no such file.
    let found = super::latest(&serve("404 Not Found", b"")).await;
    assert!(found.unwrap().is_none());
    assert!(super::latest(&serve("500 Oh", b"")).await.is_err());
    assert!(super::latest(&serve("200 OK", b"<html>")).await.is_err());
}

#[test]
fn each_system_has_a_file_of_its_own() {
    const TEXT: &str = r#"{ "version": "0.11.0", "size": 11, "signature": "s",
        "macos": { "size": 12, "signature": "m", "needs": "13.0" } }"#;
    let said = |text: &str, mac, system: Option<&str>| {
        let said: Said = serde_json::from_str(text).unwrap();
        said.of(mac, system).map(|it| (it.version, it.size))
    };
    let is = |size| Some(("0.11.0".to_owned(), size));
    assert_eq!(said(TEXT, false, None), is(11));
    assert_eq!(said(TEXT, true, Some("13.0.0")), is(12));
    assert_eq!(said(TEXT, true, Some("26.1.0")), is(12));
    assert_eq!(said(TEXT, true, Some("12.7.6")), None, "too old for it");
    // Releases that have only one of them, as those up to 0.10.
    let linux = r#"{ "version": "0.11.0", "size": 11, "signature": "s" }"#;
    assert_eq!(said(linux, true, Some("26.1.0")), None);
    assert_eq!(said(linux, false, None), is(11));
    let mac = r#"{ "version": "0.11.0", "macos": { "size": 12, "signature": "m" } }"#;
    assert_eq!(said(mac, false, None), None);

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
fn says_what_is_there() {
    let next = format!(
        "{}.0.0",
        current().split('.').next().unwrap().parse::<u64>().unwrap() + 1
    );
    assert_eq!(told(None), None);
    assert_eq!(told(Some(latest(current()))), None);
    let release = told(Some(latest(&next))).unwrap();
    assert_eq!(release.version, next);
    assert!(release.url.ends_with(&format!("/releases/tag/v{next}")));
    // Not where the tests run.
    assert!(!release.installs && !release.installed && !release.fetching && !release.refused);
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
