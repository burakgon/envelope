//! What requests bring along. It is in memory until it is worked on, and may
//! take minutes to arrive: a large one waits for its end on the disk.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use axum::body::Body;
use bytes::{Bytes, BytesMut};
use envelope_cloud::Error;
use futures::StreamExt;
use serde::de::DeserializeOwned;
use tokio::io::AsyncWriteExt;
use tokio::time::{Instant, timeout_at};

use super::Refused;
use crate::limits::{ARRIVES, BODY, Permit};
use crate::room::blocking;
use crate::rooms::{Inner, Person};

/// What a JSON text may take once it is taken apart, beside its own size.
const WEIGHT: usize = 24 * 1024 * 1024;
/// Smaller ones cannot be heavy.
const LIGHT: usize = 64 * 1024;

pub(super) enum Arrived {
    Here(Bytes),
    Large(Large),
}

/// A body of more than a megabyte, in a file without a name.
pub(super) struct Large {
    file: File,
    size: usize,
    /// The person's place for one.
    _own: Permit,
}

impl Large {
    /// Has it in memory; for whoever has a turn for that.
    pub async fn read(self) -> Result<(Bytes, Permit), Refused> {
        let Large {
            mut file,
            size,
            _own,
        } = self;
        let text = blocking(move || {
            let mut text = Vec::with_capacity(size);
            file.seek(SeekFrom::Start(0))
                .and_then(|_| file.read_to_end(&mut text))
                .map_err(Error::internal)?;
            Ok((weight(&text) <= WEIGHT).then_some(text))
        });
        let text = text.await?.ok_or_else(too_large)?;
        Ok((text.into(), _own))
    }
}

pub(super) fn too_large() -> Refused {
    Refused::TooLarge("This is too large to be sent.")
}

/// Reads a body of up to `most` bytes. One of more than a megabyte waits for
/// the person's large one before it.
pub(super) async fn read(
    inner: &Inner,
    person: &Person,
    body: Body,
    most: usize,
) -> Result<Arrived, Refused> {
    let broke_off = || Error::Invalid("The request broke off.".into());
    let mut until = Instant::now() + ARRIVES;
    let mut size = 0;
    let mut here = BytesMut::new();
    let mut there: Option<(tokio::fs::File, Permit)> = None;
    let mut pieces = body.into_data_stream();
    loop {
        let stalls = Instant::now() + inner.timing.stalls;
        let Some(piece) = timeout_at(until.min(stalls), pieces.next())
            .await
            .map_err(|_| broke_off())?
        else {
            break;
        };
        let piece = piece.map_err(|_| broke_off())?;
        size += piece.len();
        if size > most {
            return Err(too_large());
        }
        if size > BODY && there.is_none() {
            let own = person.limits.large().await;
            // The sender could do nothing about that wait.
            until = Instant::now() + ARRIVES;
            let dir = inner.config.data_dir.clone();
            let file = blocking(move || tempfile::tempfile_in(dir).map_err(Error::internal));
            let mut file = tokio::fs::File::from_std(file.await?);
            let so_far = std::mem::take(&mut here);
            file.write_all(&so_far).await.map_err(Error::internal)?;
            there = Some((file, own));
        }
        match &mut there {
            Some((file, _)) => file.write_all(&piece).await.map_err(Error::internal)?,
            None => here.extend_from_slice(&piece),
        }
    }
    let Some((mut file, own)) = there else {
        if here.len() > LIGHT && weight(&here) > WEIGHT {
            return Err(too_large());
        }
        return Ok(Arrived::Here(here.freeze()));
    };
    file.flush().await.map_err(Error::internal)?;
    Ok(Arrived::Large(Large {
        file: file.into_std().await,
        size,
        _own: own,
    }))
}

/// Reads a body of up to `most` bytes, a megabyte at the most, into memory.
pub(super) async fn text(
    inner: &Inner,
    person: &Person,
    body: Body,
    most: usize,
) -> Result<Bytes, Refused> {
    match read(inner, person, body, most.min(BODY)).await? {
        Arrived::Here(text) => Ok(text),
        Arrived::Large(_) => Err(too_large()),
    }
}

/// A small request in JSON. What is wrong with it is told as all errors are.
pub(super) async fn json<T: DeserializeOwned>(
    inner: &Inner,
    person: &Person,
    body: Body,
    most: usize,
) -> Result<T, Refused> {
    let text = text(inner, person, body, most).await?;
    serde_json::from_slice(&text)
        .map_err(|e| Error::Invalid(format!("This request is not understood: {e}")).into())
}

/// About how many bytes the values in a JSON text take once each is a value of
/// its own. `[0,0,…` takes sixteen times its text then, and `[{"a":0},…` a
/// hundred times: a megabyte sent would be the memory of many mailboxes.
fn weight(json: &[u8]) -> usize {
    /// `serde_json::Value`, and the first node of a map of them.
    const VALUE: usize = 32;
    const OBJECT: usize = 640;
    let (mut weight, mut quoted, mut escaped) = (0, false, false);
    for byte in json {
        match (quoted, byte) {
            (true, _) if escaped => escaped = false,
            (true, b'\\') => escaped = true,
            (_, b'"') => quoted = !quoted,
            (true, _) => {}
            (false, b',' | b'[') => weight += VALUE,
            (false, b'{') => weight += OBJECT,
            _ => {}
        }
    }
    weight
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_becomes_large_in_memory_weighs_much_and_text_does_not() {
        assert_eq!(weight(b""), 0);
        let html = format!("{{\"html\":\"{}\"}}", "<p>[{,\\\"[{,\\\\</p>".repeat(1000));
        assert_eq!(weight(html.as_bytes()), 640);
        assert_eq!(weight(br#"["a\\",{"b":[1,2]}]"#), 4 * 32 + 640);
        // A list of ids, as many as a request can bring, is fine.
        let ids = format!("[{}]", vec!["1"; BODY / 2].join(","));
        assert!(
            weight(ids.as_bytes()) <= WEIGHT,
            "{}",
            weight(ids.as_bytes())
        );
        let things = format!("[{}]", vec![r#"{"a":0}"#; BODY / 8].join(","));
        assert!(weight(things.as_bytes()) > WEIGHT);
    }
}
