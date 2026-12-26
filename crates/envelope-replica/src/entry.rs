//! The entries of the history as they are in the store, and their names. The
//! format is described in the crate's documentation.

use bytes::Bytes;
use object_store::path::Path as ObjectPath;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use uuid::Uuid;

use crate::log::Position;
use crate::{Error, Result};

const MAGIC: &[u8; 8] = b"EnvRepl1";
const HEADER: usize = 176;
const DIGEST: usize = 32;
const WHOLE: u32 = 1;
const OUTSIDE: u32 = 2;

/// Pages go into an object of their own when they are more than this, and are
/// sent, hashed and fetched there in parts of this size. Every page size
/// divides it. An entry says which size it was written with. Tests have small
/// ones, to have many.
pub(crate) const PART: usize = if cfg!(test) {
    64 * 1024
} else {
    8 * 1024 * 1024
};

/// The size of an entry without pages.
pub(crate) const CLAIM: u64 = (HEADER + DIGEST) as u64;

/// A SHA-256 hash. The one at the end of an entry names the history up to it,
/// since it covers the one of the entry before.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Digest(pub [u8; DIGEST]);

impl Digest {
    pub fn of(data: &[u8]) -> Digest {
        Digest(Sha256::digest(data).into())
    }
}

impl std::fmt::Display for Digest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

impl std::fmt::Debug for Digest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self}")
    }
}

impl Serialize for Digest {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Digest {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Digest, D::Error> {
        let text = String::deserialize(d)?;
        let mut out = [0; DIGEST];
        if text.len() != 2 * DIGEST || !text.is_ascii() {
            return Err(serde::de::Error::custom("not a hash"));
        }
        for (byte, digits) in out.iter_mut().zip(text.as_bytes().as_chunks::<2>().0) {
            *byte = std::str::from_utf8(digits)
                .ok()
                .and_then(|d| u8::from_str_radix(d, 16).ok())
                .ok_or_else(|| serde::de::Error::custom("not a hash"))?;
        }
        Ok(Digest(out))
    }
}

/// What an entry says besides its pages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Header {
    /// Its pages are the whole database; what was before does not matter.
    pub whole: bool,
    pub page_size: u32,
    /// Pages in the database after it.
    pub size: u32,
    /// Pages in the entry. None: it only says who goes on.
    pub count: u32,
    pub seq: u64,
    /// When, in unix milliseconds. Never earlier than the entry before.
    pub time: u64,
    /// The attachment that wrote it.
    pub epoch: Uuid,
    /// The copy of the database on some disk that it is from.
    pub copy: Uuid,
    /// The digest of the entry before; of a snapshot, of the entry it shows.
    pub before: Digest,
    /// The last entry with pages, up to this one. 0: none yet.
    pub changed: u64,
    /// Where in that copy's log everything up to this entry ends, if the log
    /// had any of it.
    pub log: Option<Position>,
    /// The newest snapshot its writer knew of; 0: none.
    pub snapshot: u64,
    /// Bytes of the entries after that snapshot.
    pub since: u64,
    /// When there will be something old to delete; 0: nothing.
    pub clean_at: u64,
    /// The page data is in an object of this name.
    pub outside: Option<Uuid>,
}

impl Header {
    pub fn bytes(&self) -> u64 {
        u64::from(self.count) * u64::from(self.page_size)
    }
}

/// An entry read from the store and found good.
#[derive(Debug, Clone)]
pub(crate) struct Entry {
    pub header: Header,
    /// Of the page data outside, the size of its parts, and their digests.
    pub part: u32,
    pub parts: Vec<Digest>,
    /// The number of each page, ascending; empty when it has all of them.
    pub pages: Vec<u32>,
    /// The page data, unless it is outside.
    pub data: Bytes,
    pub digest: Digest,
}

/// Writes an entry. `fill` puts the page data in its place.
pub(crate) fn encode(
    header: &Header,
    parts: &[Digest],
    pages: &[u32],
    fill: impl FnOnce(&mut [u8]) -> Result<()>,
) -> Result<(Bytes, Digest)> {
    let inside = if header.outside.is_some() {
        0
    } else {
        header.bytes() as usize
    };
    let lists = parts.len() * DIGEST + pages.len() * 4;
    let mut out = Vec::with_capacity(HEADER + lists + inside + DIGEST);
    let mut flags = 0;
    if header.whole {
        flags |= WHOLE;
    }
    if header.outside.is_some() {
        flags |= OUTSIDE;
    }
    let log = header.log.unwrap_or_default();
    out.extend_from_slice(MAGIC);
    for n in [flags, header.page_size, header.size, header.count] {
        out.extend_from_slice(&n.to_be_bytes());
    }
    for n in [header.seq, header.time] {
        out.extend_from_slice(&n.to_be_bytes());
    }
    out.extend_from_slice(header.epoch.as_bytes());
    out.extend_from_slice(header.copy.as_bytes());
    out.extend_from_slice(&header.before.0);
    out.extend_from_slice(&header.changed.to_be_bytes());
    let [salt1, salt2] = log.salt;
    let [sum1, sum2] = log.checksum;
    for n in [salt1, salt2, log.frames, sum1, sum2, PART as u32] {
        out.extend_from_slice(&n.to_be_bytes());
    }
    for n in [header.snapshot, header.since, header.clean_at] {
        out.extend_from_slice(&n.to_be_bytes());
    }
    out.extend_from_slice(header.outside.unwrap_or_default().as_bytes());
    debug_assert_eq!(out.len(), HEADER);
    for part in parts {
        out.extend_from_slice(&part.0);
    }
    for page in pages {
        out.extend_from_slice(&page.to_be_bytes());
    }
    let at = out.len();
    out.resize(at + inside, 0);
    fill(&mut out[at..])?;
    let digest = Digest::of(&out);
    out.extend_from_slice(&digest.0);
    Ok((out.into(), digest))
}

/// Takes fields off the front of a slice that is long enough.
struct Fields<'a>(&'a [u8]);

impl Fields<'_> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let mut out = [0; N];
        let (head, rest) = self.0.split_at(N);
        out.copy_from_slice(head);
        self.0 = rest;
        out
    }

    fn u32(&mut self) -> u32 {
        u32::from_be_bytes(self.take())
    }

    fn u64(&mut self) -> u64 {
        u64::from_be_bytes(self.take())
    }
}

/// Reads an entry, and checks everything about it that can be checked.
pub(crate) fn decode(bytes: Bytes) -> Result<Entry> {
    let bad = |why: &str| Error::Damaged(format!("an entry {why}"));
    if bytes.len() < HEADER + DIGEST || bytes[..8] != MAGIC[..] {
        return Err(bad("is not one of ours"));
    }
    let end = bytes.len() - DIGEST;
    let digest = Digest::of(&bytes[..end]);
    if digest.0 != bytes[end..] {
        return Err(bad("does not have the checksum it says"));
    }
    let mut f = Fields(&bytes[8..HEADER]);
    let [flags, page_size, size, count] = [f.u32(), f.u32(), f.u32(), f.u32()];
    let [seq, time] = [f.u64(), f.u64()];
    let [epoch, copy] = [Uuid::from_bytes(f.take()), Uuid::from_bytes(f.take())];
    let before = Digest(f.take());
    let changed = f.u64();
    let log = Position {
        salt: [f.u32(), f.u32()],
        frames: f.u32(),
        checksum: [f.u32(), f.u32()],
    };
    let part = f.u32();
    let [snapshot, since, clean_at] = [f.u64(), f.u64(), f.u64()];
    let outside = Uuid::from_bytes(f.take());
    let header = Header {
        whole: flags & WHOLE != 0,
        page_size,
        size,
        count,
        seq,
        time,
        epoch,
        copy,
        before,
        changed,
        log: (log.frames > 0).then_some(log),
        snapshot,
        since,
        clean_at,
        outside: (flags & OUTSIDE != 0).then_some(outside),
    };
    if flags & !(WHOLE | OUTSIDE) != 0 {
        return Err(bad("is of a later version"));
    }
    if !part.is_power_of_two() || !(1 << 16..=1 << 28).contains(&part) {
        return Err(bad("has impossible parts"));
    }
    if count > 0 && !(page_size.is_power_of_two() && (512..=65536).contains(&page_size)) {
        return Err(bad("has an impossible page size"));
    }
    if (header.whole && count != size) || count > size {
        return Err(bad("has an impossible size"));
    }
    let parts = match header.outside {
        Some(_) => header.bytes().div_ceil(u64::from(part)) as usize,
        None => 0,
    };
    let numbers = if header.whole { 0 } else { count as usize };
    let lists = parts * DIGEST + numbers * 4;
    let inside = if header.outside.is_some() {
        0
    } else {
        header.bytes()
    };
    if (HEADER + lists + DIGEST) as u64 + inside != bytes.len() as u64 {
        return Err(bad("has the wrong length"));
    }
    let mut f = Fields(&bytes[HEADER..HEADER + lists]);
    let parts = (0..parts).map(|_| Digest(f.take())).collect();
    let pages: Vec<u32> = (0..numbers).map(|_| f.u32()).collect();
    let ascending = pages.is_sorted_by(|a, b| a < b);
    if !ascending || pages.first() == Some(&0) || pages.last().is_some_and(|p| *p > size) {
        return Err(bad("has impossible page numbers"));
    }
    Ok(Entry {
        header,
        part,
        parts,
        pages,
        data: bytes.slice(HEADER + lists..end),
        digest,
    })
}

/// Where one database is in the store.
#[derive(Debug, Clone)]
pub(crate) struct Place {
    pub prefix: ObjectPath,
    pub log: ObjectPath,
    pub snapshots: ObjectPath,
    pub pages: ObjectPath,
}

impl Place {
    pub fn new(prefix: &ObjectPath) -> Place {
        Place {
            prefix: prefix.clone(),
            log: prefix.clone().join("log"),
            snapshots: prefix.clone().join("snapshots"),
            pages: prefix.clone().join("pages"),
        }
    }

    pub fn entry(&self, seq: u64) -> ObjectPath {
        self.log.clone().join(name(seq))
    }

    pub fn snapshot(&self, seq: u64) -> ObjectPath {
        self.snapshots.clone().join(name(seq))
    }

    /// The page data of an entry or a snapshot that has it outside.
    pub fn data(&self, seq: u64, id: Uuid) -> ObjectPath {
        self.pages
            .clone()
            .join(format!("{}-{}", name(seq), id.simple()))
    }
}

/// Numbers sort as text because they all have the same length.
fn name(seq: u64) -> String {
    format!("{seq:016x}")
}

/// The number an object's name starts with.
pub(crate) fn number(path: &ObjectPath) -> Option<u64> {
    let name = path.filename()?;
    let digits = name.get(..16)?;
    match name.as_bytes().get(16) {
        None | Some(b'-') => u64::from_str_radix(digits, 16).ok(),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header() -> Header {
        Header {
            whole: false,
            page_size: 512,
            size: 9,
            count: 2,
            seq: 7,
            time: 1_700_000_000_000,
            epoch: Uuid::new_v4(),
            copy: Uuid::new_v4(),
            before: Digest::of(b"before"),
            changed: 7,
            log: Some(Position {
                salt: [1, 2],
                frames: 3,
                checksum: [4, 5],
            }),
            snapshot: 5,
            since: 1234,
            clean_at: 99,
            outside: None,
        }
    }

    #[test]
    fn entries_come_back_as_they_were() {
        let header = header();
        let (bytes, digest) = encode(&header, &[], &[3, 9], |data| {
            data[..512].fill(3);
            data[512..].fill(9);
            Ok(())
        })
        .unwrap();
        assert_eq!(bytes.len(), 176 + 8 + 1024 + 32);
        let entry = decode(bytes).unwrap();
        assert_eq!((entry.header, entry.digest), (header.clone(), digest));
        assert_eq!(entry.pages, [3, 9]);
        assert!(entry.data[..512].iter().all(|b| *b == 3));

        // One that has its pages elsewhere, and one without any.
        let outside = Header {
            whole: true,
            count: 9,
            outside: Some(Uuid::new_v4()),
            ..header.clone()
        };
        let parts = [Digest::of(b"part")];
        let (bytes, _) = encode(&outside, &parts, &[], |_| Ok(())).unwrap();
        let entry = decode(bytes).unwrap();
        assert_eq!((entry.header, &entry.parts[..]), (outside, &parts[..]));
        let claim = Header {
            count: 0,
            log: None,
            ..header
        };
        let (bytes, _) = encode(&claim, &[], &[], |_| Ok(())).unwrap();
        assert_eq!(bytes.len() as u64, CLAIM);
        assert_eq!(decode(bytes).unwrap().header, claim);
    }

    #[test]
    fn damage_is_found_wherever_it_is() {
        let (bytes, _) = encode(&header(), &[], &[3, 9], |data| {
            data.fill(1);
            Ok(())
        })
        .unwrap();
        for i in 0..bytes.len() {
            let mut damaged = bytes.to_vec();
            damaged[i] ^= 0x10;
            assert!(matches!(decode(damaged.into()), Err(Error::Damaged(_))));
        }
        for len in [0, 7, 100, 207, 208, bytes.len() - 1] {
            assert!(decode(bytes.slice(..len)).is_err());
        }
        // With a good checksum, but nothing that could be true.
        for (header, pages) in [
            (
                Header {
                    size: 1,
                    ..header()
                },
                [3, 9],
            ),
            (header(), [9, 3]),
            (header(), [0, 3]),
            (header(), [3, 10]),
            (
                Header {
                    page_size: 513,
                    ..header()
                },
                [3, 9],
            ),
        ] {
            let (bytes, _) = encode(&header, &[], &pages, |_| Ok(())).unwrap();
            assert!(matches!(decode(bytes), Err(Error::Damaged(_))));
        }
    }

    #[test]
    fn names_sort_by_number() {
        let place = Place::new(&ObjectPath::from("a/mailbox"));
        let names: Vec<ObjectPath> = [1, 15, 16, 255, 4096, u64::MAX]
            .map(|n| place.entry(n))
            .into();
        assert!(names.is_sorted());
        assert_eq!(names[1].as_ref(), "a/mailbox/log/000000000000000f");
        assert_eq!(number(&names[4]), Some(4096));
        assert_eq!(number(&place.data(255, Uuid::new_v4())), Some(255));
        assert_eq!(number(&ObjectPath::from("a/log/made")), None);
        assert_eq!(number(&ObjectPath::from("a/log/00000000000000001")), None);
    }
}
