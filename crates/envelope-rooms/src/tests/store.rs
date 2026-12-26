//! An object store that has trouble when it is told to.

use std::fmt;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use async_trait::async_trait;
use bytes::Bytes;
use futures::StreamExt;
use futures::stream::BoxStream;
use object_store::memory::InMemory;
use object_store::path::Path;
use object_store::{
    CopyOptions, Error, GetOptions, GetResult, ListResult, MultipartUpload, ObjectMeta,
    ObjectStore, PutMultipartOptions, PutOptions, PutPayload, PutResult, Result,
};

#[derive(Debug)]
pub(crate) struct Troubled {
    inner: InMemory,
    /// Requests so far.
    pub asked: AtomicUsize,
    /// The first and last request that fail, counted by `asked`.
    from: AtomicUsize,
    to: AtomicUsize,
    /// How long each takes.
    pub slow_ms: AtomicU64,
    /// Its client has a bug.
    pub panics: AtomicBool,
}

impl fmt::Display for Troubled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Troubled({})", self.inner)
    }
}

impl Troubled {
    pub fn new(inner: InMemory) -> Troubled {
        Troubled {
            inner,
            asked: AtomicUsize::new(0),
            from: AtomicUsize::new(usize::MAX),
            to: AtomicUsize::new(usize::MAX),
            slow_ms: AtomicU64::new(0),
            panics: AtomicBool::new(false),
        }
    }

    pub fn works(&self) {
        self.from.store(usize::MAX, Ordering::SeqCst);
        self.to.store(usize::MAX, Ordering::SeqCst);
    }

    /// The `n`th request from now fails (0: the next), and `more` after it.
    pub fn fails(&self, n: usize, more: usize) {
        let from = self.asked.load(Ordering::SeqCst) + n;
        self.to.store(from.saturating_add(more), Ordering::SeqCst);
        self.from.store(from, Ordering::SeqCst);
    }

    fn step(&self) -> Result<()> {
        assert!(!self.panics.load(Ordering::SeqCst), "as a test wants it");
        let n = self.asked.fetch_add(1, Ordering::SeqCst);
        if (self.from.load(Ordering::SeqCst)..=self.to.load(Ordering::SeqCst)).contains(&n) {
            return Err(Error::Generic {
                store: "Troubled",
                source: format!("request {n} failed").into(),
            });
        }
        Ok(())
    }

    async fn turn(&self) -> Result<()> {
        let ms = self.slow_ms.load(Ordering::SeqCst);
        if ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
        }
        self.step()
    }

    /// Everything in it, for tests that look for what must not be there.
    pub async fn everything(&self) -> Vec<(String, Bytes)> {
        let mut all = Vec::new();
        let mut list = self.inner.list(None);
        while let Some(object) = list.next().await {
            let path = object.unwrap().location;
            let got = self.inner.get_opts(&path, GetOptions::default()).await;
            all.push((path.to_string(), got.unwrap().bytes().await.unwrap()));
        }
        all
    }
}

#[async_trait]
impl ObjectStore for Troubled {
    async fn put_opts(
        &self,
        location: &Path,
        payload: PutPayload,
        opts: PutOptions,
    ) -> Result<PutResult> {
        self.turn().await?;
        self.inner.put_opts(location, payload, opts).await
    }

    async fn put_multipart_opts(
        &self,
        location: &Path,
        opts: PutMultipartOptions,
    ) -> Result<Box<dyn MultipartUpload>> {
        self.turn().await?;
        self.inner.put_multipart_opts(location, opts).await
    }

    async fn get_opts(&self, location: &Path, options: GetOptions) -> Result<GetResult> {
        self.turn().await?;
        self.inner.get_opts(location, options).await
    }

    async fn get_ranges(&self, location: &Path, ranges: &[Range<u64>]) -> Result<Vec<Bytes>> {
        self.turn().await?;
        self.inner.get_ranges(location, ranges).await
    }

    fn delete_stream(
        &self,
        locations: BoxStream<'static, Result<Path>>,
    ) -> BoxStream<'static, Result<Path>> {
        match self.step() {
            Ok(()) => self.inner.delete_stream(locations),
            Err(e) => futures::stream::iter([Err(e)]).boxed(),
        }
    }

    fn list(&self, prefix: Option<&Path>) -> BoxStream<'static, Result<ObjectMeta>> {
        match self.step() {
            Ok(()) => self.inner.list(prefix),
            Err(e) => futures::stream::iter([Err(e)]).boxed(),
        }
    }

    async fn list_with_delimiter(&self, prefix: Option<&Path>) -> Result<ListResult> {
        self.turn().await?;
        self.inner.list_with_delimiter(prefix).await
    }

    async fn copy_opts(&self, from: &Path, to: &Path, options: CopyOptions) -> Result<()> {
        self.turn().await?;
        self.inner.copy_opts(from, to, options).await
    }
}
