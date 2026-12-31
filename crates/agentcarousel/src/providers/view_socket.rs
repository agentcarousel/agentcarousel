//! One local display per user. Never derive the destination from a fixture.
use std::{
    io,
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::PathBuf,
};

pub fn path(create: bool) -> io::Result<PathBuf> {
    let dir = dirs::home_dir()
        .ok_or(io::ErrorKind::NotFound)?
        .join(".agc-live");
    if create && !dir.exists() {
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    }
    let meta = dir.symlink_metadata()?;
    // SAFETY: geteuid has no arguments or memory preconditions.
    if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(dir.join("view.sock"))
}
