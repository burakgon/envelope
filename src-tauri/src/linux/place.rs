//! What newer versions take the place of here: the AppImage that this Envelope
//! is, if it is one.

use std::io;
use std::path::{Path, PathBuf};

use super::appimage;

/// The same name in every release, so that a link to the latest one lasts.
pub const FILE: &str = "Envelope-x86_64.AppImage";

/// The file this Envelope runs from.
pub fn file() -> Option<PathBuf> {
    appimage::file()
}

/// The same, where another can take its place.
pub fn to_replace() -> Option<PathBuf> {
    file()
}

/// The version of the system. Nothing asks for one: a new Envelope that does
/// not start here says so.
pub fn system() -> Option<String> {
    None
}

/// Has two folders change places. There are none here.
pub fn exchange(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// What was unpacked comes from us.
#[cfg(test)]
pub fn is_ours(_: &Path) {}
