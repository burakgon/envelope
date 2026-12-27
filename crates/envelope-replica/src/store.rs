//! The store as this crate uses it.

use bytes::Bytes;
use futures::{StreamExt, TryStreamExt};
use object_store::path::Path as ObjectPath;
use object_store::{GetOptions, GetRange, ObjectStore, ObjectStoreExt, PutMode, PutPayload};
use tokio::sync::{Semaphore, SemaphorePermit};

use crate::entry::{Entry, PART, Place, decode, number};
use crate::local::Tail;
use crate::{Error, Result};

/// What all databases of the process together may have in memory on the way to
/// the store, and on the way from it. That bounds the connections as well.
/// Permits are 64 KiB each.
const BUDGET: usize = 128 * 1024 * 1024;
const UNIT: usize = 64 * 1024;
pub(crate) static UPLOADS: Semaphore = Semaphore::const_new(BUDGET / UNIT);
pub(crate) static DOWNLOADS: Semaphore = Semaphore::const_new(BUDGET / UNIT);
/// Parts of page data on the way from the store. Apart from the entries, which
/// wait in memory for their turn: a part never has to wait for one of those.
pub(crate) static PARTS: Semaphore = Semaphore::const_new(BUDGET / UNIT);

/// Waits until `bytes` more may be on their way.
pub(crate) async fn room(budget: &'static Semaphore, bytes: usize) -> SemaphorePermit<'static> {
    // An entry has at most one part of pages, and its lists.
    let bytes = bytes.min(2 * PART);
    let permits = bytes.div_ceil(UNIT).max(1) as u32;
    match budget.acquire_many(permits).await {
        Ok(permit) => permit,
        Err(_) => unreachable!("nobody closes the budget"),
    }
}

/// An object in a listing of numbered ones.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Numbered {
    pub seq: u64,
    pub size: u64,
}

/// The entries or snapshots after number `after`, in order.
pub(crate) async fn numbered(
    store: &dyn ObjectStore,
    folder: &ObjectPath,
    after: Option<u64>,
) -> Result<Vec<Numbered>> {
    let listing = match after {
        Some(after) => {
            let offset = folder.clone().join(format!("{after:016x}"));
            store.list_with_offset(Some(folder), &offset)
        }
        None => store.list(Some(folder)),
    };
    let mut found: Vec<Numbered> = listing
        .try_filter_map(|meta| async move {
            Ok(number(&meta.location).map(|seq| Numbered {
                seq,
                size: meta.size,
            }))
        })
        .try_collect()
        .await?;
    found.sort_unstable_by_key(|n| n.seq);
    Ok(found)
}

/// Reads an entry or a snapshot. None when there is none of that name.
pub(crate) async fn read(store: &dyn ObjectStore, path: &ObjectPath) -> Result<Option<Entry>> {
    let bytes = match store.get(path).await {
        Ok(found) => found.bytes().await?,
        Err(object_store::Error::NotFound { .. }) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let entry = decode(bytes).map_err(|e| match e {
        Error::Damaged(why) => Error::Damaged(format!("{path}: {why}")),
        e => e,
    })?;
    if number(path) != Some(entry.header.seq) {
        return Err(Error::Damaged(format!("{path} has another entry's place")));
    }
    Ok(Some(entry))
}

/// Stores an object unless there is one of that name. False if there is.
pub(crate) async fn create(
    store: &dyn ObjectStore,
    path: &ObjectPath,
    bytes: Bytes,
) -> Result<bool> {
    match store
        .put_opts(path, PutPayload::from(bytes), PutMode::Create.into())
        .await
    {
        Ok(_) => Ok(true),
        Err(object_store::Error::AlreadyExists { .. }) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// Finds the newest entry, given one that was there before.
pub(crate) async fn tail(
    store: &dyn ObjectStore,
    place: &Place,
    known: Option<&Tail>,
) -> Result<Option<Tail>> {
    let mut known = known.cloned();
    // The newest entry may be gone a moment after it was listed, but only when
    // there are others after it.
    for _ in 0..5 {
        let after = known.as_ref().map(|t| t.header.seq);
        let (later, there) = futures::join!(numbered(store, &place.log, after), async {
            match &known {
                Some(tail) => holds(store, place, tail).await,
                None => Ok(false),
            }
        });
        let last = later?.pop();
        // Without the entry, and with nothing after it, this is not the store
        // that it was seen in.
        let there = there?;
        let last = match (known.take(), last) {
            (Some(tail), None) if there => return Ok(Some(tail)),
            (Some(_), None) => continue,
            (None, None) => return Ok(None),
            (_, Some(last)) => last,
        };
        if let Some(entry) = read(store, &place.entry(last.seq)).await? {
            return Ok(Some(Tail {
                header: entry.header,
                digest: entry.digest,
            }));
        }
    }
    Err(Error::Damaged("the newest entry keeps vanishing".into()))
}

/// Whether the store has exactly this entry. Its digest is at its end.
async fn holds(store: &dyn ObjectStore, place: &Place, tail: &Tail) -> Result<bool> {
    let end = GetOptions::new().with_range(Some(GetRange::Suffix(32)));
    match store.get_opts(&place.entry(tail.header.seq), end).await {
        Ok(found) => Ok(found.bytes().await? == tail.digest.0[..]),
        Err(object_store::Error::NotFound { .. }) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// Deletes objects; ones that are gone already are fine.
pub(crate) async fn delete(store: &dyn ObjectStore, paths: Vec<ObjectPath>) -> Result<()> {
    let mut results = store.delete_stream(futures::stream::iter(paths.into_iter().map(Ok)).boxed());
    let mut failed = None;
    while let Some(result) = results.next().await {
        match result {
            Ok(_) | Err(object_store::Error::NotFound { .. }) => {}
            Err(e) => failed = Some(e),
        }
    }
    failed.map_or(Ok(()), |e| Err(e.into()))
}
