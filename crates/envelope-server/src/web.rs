//! The web app: the files of `bun run build:web`, kept in memory, with the
//! headers that hold the browser to them.

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use http::header::{
    ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_SECURITY_POLICY, CONTENT_TYPE, ETAG,
    IF_NONE_MATCH, VARY,
};
use http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use sha2::{Digest, Sha256};

struct File {
    body: Bytes,
    /// Brotli, once there was time to make it.
    small: OnceLock<Bytes>,
    kind: HeaderValue,
    etag: HeaderValue,
    /// Its name changes with its content: browsers and the edge keep it.
    hashed: bool,
}

/// The files of the web app.
#[derive(Clone)]
pub struct Web {
    files: Arc<HashMap<String, File>>,
    /// What the app's pages may load and run.
    policy: HeaderValue,
}

impl Web {
    pub fn load(dir: &Path) -> io::Result<Web> {
        let mut files = HashMap::new();
        read_dir(dir, "", &mut files)?;
        let index = files.get("index.html").ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("{}: no index.html (bun run build:web)", dir.display()),
            )
        })?;
        let policy = policy(&String::from_utf8_lossy(&index.body));
        Ok(Web {
            files: Arc::new(files),
            policy,
        })
    }

    /// Compresses what is worth it, away from requests; until then files go
    /// out as they are.
    pub fn compress(&self) {
        let web = self.clone();
        tokio::task::spawn_blocking(move || {
            for file in web.files.values() {
                let kind = file.kind.to_str().unwrap_or_default();
                let text = kind.starts_with("text/")
                    || ["javascript", "json", "svg", "wasm", "manifest"]
                        .iter()
                        .any(|k| kind.contains(k));
                if !text || file.body.len() < 1024 {
                    continue;
                }
                let mut out = Vec::with_capacity(file.body.len() / 3);
                let options = brotli::enc::BrotliEncoderParams {
                    quality: 9,
                    ..Default::default()
                };
                let done = brotli::BrotliCompress(&mut file.body.as_ref(), &mut out, &options);
                if done.is_ok() && out.len() < file.body.len() {
                    let _ = file.small.set(out.into());
                }
            }
        });
    }

    pub fn router(self) -> Router {
        Router::new().fallback(serve).with_state(self)
    }

    /// The app's page, whatever the address: the app reads that itself.
    pub fn page(&self, headers: &HeaderMap) -> Response {
        let file = &self.files["index.html"];
        let mut response = answer(file, headers);
        response
            .headers_mut()
            .insert(CONTENT_SECURITY_POLICY, self.policy.clone());
        response
    }
}

async fn serve(State(web): State<Web>, method: Method, uri: Uri, headers: HeaderMap) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let path = uri.path().trim_start_matches('/');
    if let Some(file) = web.files.get(path).filter(|_| path != "index.html") {
        return answer(file, &headers);
    }
    // A file that is gone (an old version's) or never was: not the page, which
    // a browser would take for a broken script, and an agent that looks for how
    // to sign in for a broken answer.
    let name = path.rsplit('/').next().unwrap_or_default();
    if name.contains('.')
        || ["api/", "assets/", ".well-known/"]
            .iter()
            .any(|dir| path.starts_with(dir))
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    web.page(&headers)
}

fn answer(file: &File, headers: &HeaderMap) -> Response {
    let cache = if file.hashed {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let mut response = Response::new(Body::empty());
    let out = response.headers_mut();
    out.insert(CACHE_CONTROL, HeaderValue::from_static(cache));
    out.insert(ETAG, file.etag.clone());
    out.insert(VARY, HeaderValue::from_static("accept-encoding"));
    let known = headers
        .get(IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|tags| {
            // A cache on the way may have made our tag a weak one.
            tags.split(',')
                .any(|t| t.trim().trim_start_matches("W/") == file.etag)
        });
    if known {
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        return response;
    }
    out.insert(CONTENT_TYPE, file.kind.clone());
    let takes_brotli = headers
        .get(ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(is_brotli));
    let body = match file.small.get().filter(|_| takes_brotli) {
        Some(small) => {
            out.insert(CONTENT_ENCODING, HeaderValue::from_static("br"));
            small.clone()
        }
        None => file.body.clone(),
    };
    *response.body_mut() = Body::from(body);
    response
}

/// Whether one of the encodings a browser takes is Brotli. With a weight of
/// zero it is named as one that it does not take.
fn is_brotli(encoding: &str) -> bool {
    let mut parts = encoding.split(';').map(str::trim);
    parts.next() == Some("br")
        && !parts.any(|p| {
            p.strip_prefix("q=")
                .is_some_and(|q| q.trim().parse() == Ok(0.0_f32))
        })
}

fn read_dir(dir: &Path, prefix: &str, files: &mut HashMap<String, File>) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let path = format!("{prefix}{name}");
        if entry.file_type()?.is_dir() {
            read_dir(&entry.path(), &format!("{path}/"), files)?;
            continue;
        }
        let body = Bytes::from(std::fs::read(entry.path())?);
        let kind = match name.rsplit_once('.').map(|(_, ext)| ext) {
            Some("webmanifest") => "application/manifest+json".to_owned(),
            _ => {
                let kind = mime_guess::from_path(&name).first_or_octet_stream();
                match kind.type_().as_str() {
                    "text" => format!("{kind}; charset=utf-8"),
                    _ => kind.to_string(),
                }
            }
        };
        let digest = Sha256::digest(&body);
        let etag = format!("\"{}\"", STANDARD.encode(&digest[..12]));
        files.insert(
            path.clone(),
            File {
                small: OnceLock::new(),
                kind: HeaderValue::from_str(&kind).map_err(io::Error::other)?,
                etag: HeaderValue::from_str(&etag).map_err(io::Error::other)?,
                hashed: path.starts_with("assets/"),
                body,
            },
        );
    }
    Ok(())
}

/// The content security policy of the app's pages. Scripts are the app's own
/// files and the ones written into its page, by their hashes; mail is shown in
/// frames that inherit all of this and are narrowed further (`html.ts`), which
/// is why pictures may come from anywhere.
///
/// With trusted types, text becomes part of a page only through the named
/// places that make it safe: what a message or a mistake brings along
/// anywhere else is an error instead of a script.
fn policy(index: &str) -> HeaderValue {
    let mut scripts = String::from("'self'");
    for script in inline_scripts(index) {
        scripts.push_str(" 'sha256-");
        scripts.push_str(&STANDARD.encode(Sha256::digest(script.as_bytes())));
        scripts.push('\'');
    }
    let policy = format!(
        "default-src 'self'; script-src {scripts}; style-src 'self' 'unsafe-inline'; \
         img-src 'self' data: blob: https: http:; media-src 'self' data: blob:; \
         font-src 'self' data:; connect-src 'self'; frame-src 'none'; \
         worker-src 'self'; manifest-src 'self'; object-src 'none'; base-uri 'none'; \
         form-action 'self'; frame-ancestors 'none'; require-trusted-types-for 'script'; \
         trusted-types envelope-frame default envelope-worker svelte-trusted-html dompurify \
         ProseMirrorClipboard"
    );
    HeaderValue::from_str(&policy).expect("a policy is plain text")
}

/// The scripts written into a page, exactly as a browser hashes them.
fn inline_scripts(html: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find("<script") {
        rest = &rest[start..];
        let Some(open) = rest.find('>') else { break };
        let Some(end) = rest.find("</script") else {
            break;
        };
        if open < end && !rest[..open].contains("src=") {
            found.push(&rest[open + 1..end]);
        }
        rest = &rest[end + 1..];
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn web() -> Web {
        let dir = std::env::temp_dir().join(format!(
            "envelope-web-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(
            dir.join("index.html"),
            "<!doctype html><script>let a = 1;</script><script type=\"module\" src=\"/assets/app-1.js\"></script>",
        )
        .unwrap();
        std::fs::write(dir.join("assets/app-1.js"), "x".repeat(5000)).unwrap();
        std::fs::write(dir.join("app.webmanifest"), "{}").unwrap();
        let web = Web::load(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        web
    }

    async fn get(web: &Web, path: &str, headers: &[(http::HeaderName, &str)]) -> Response {
        let mut map = HeaderMap::new();
        for (name, value) in headers {
            map.insert(name, HeaderValue::from_str(value).unwrap());
        }
        serve(State(web.clone()), Method::GET, path.parse().unwrap(), map).await
    }

    #[tokio::test]
    async fn pages_get_the_app_and_missing_files_do_not() {
        let web = web();
        for path in ["/", "/oauth/authorize?client_id=x", "/index.html"] {
            let r = get(&web, path, &[]).await;
            if path == "/index.html" {
                // Reached as "/", so that its policy is never left out.
                assert_eq!(r.status(), StatusCode::NOT_FOUND);
                continue;
            }
            assert_eq!(r.status(), StatusCode::OK, "{path}");
            assert_eq!(r.headers()[CACHE_CONTROL], "no-cache");
            let policy = r.headers()[CONTENT_SECURITY_POLICY].to_str().unwrap();
            assert!(policy.contains("frame-ancestors 'none'"));
            let hash = STANDARD.encode(Sha256::digest(b"let a = 1;"));
            assert!(policy.contains(&format!("'sha256-{hash}'")), "{policy}");
            assert!(
                !policy
                    .split(';')
                    .any(|d| d.trim().starts_with("script-src") && d.contains("unsafe"))
            );
        }
        for path in [
            "/assets/app-0.js",
            "/api/unknown",
            "/../etc/passwd.txt",
            "/.well-known/openid-configuration",
            "/.well-known/oauth-authorization-server/mcp",
        ] {
            assert_eq!(
                get(&web, path, &[]).await.status(),
                StatusCode::NOT_FOUND,
                "{path}"
            );
        }
    }

    #[tokio::test]
    async fn hashed_files_are_kept_and_known_ones_not_sent_again() {
        let web = web();
        let r = get(&web, "/assets/app-1.js", &[]).await;
        assert!(
            r.headers()[CACHE_CONTROL]
                .to_str()
                .unwrap()
                .contains("immutable")
        );
        let tag = r.headers()[ETAG].to_str().unwrap().to_owned();
        for tag in [tag.clone(), format!("\"other\", W/{tag}")] {
            let r = get(&web, "/assets/app-1.js", &[(IF_NONE_MATCH, &tag)]).await;
            assert_eq!(r.status(), StatusCode::NOT_MODIFIED);
        }
        let r = get(&web, "/app.webmanifest", &[]).await;
        assert_eq!(r.headers()[CONTENT_TYPE], "application/manifest+json");
    }

    #[tokio::test]
    async fn compressed_files_go_to_those_who_take_them() {
        let web = web();
        web.compress();
        for _ in 0..200 {
            if web.files["assets/app-1.js"].small.get().is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let r = get(
            &web,
            "/assets/app-1.js",
            &[(ACCEPT_ENCODING, "gzip, br;q=1.0")],
        )
        .await;
        assert_eq!(r.headers()[CONTENT_ENCODING], "br");
        for not in ["gzip", "gzip, br;q=0", "br; q=0.0"] {
            let r = get(&web, "/assets/app-1.js", &[(ACCEPT_ENCODING, not)]).await;
            assert!(!r.headers().contains_key(CONTENT_ENCODING), "{not}");
        }
    }
}
