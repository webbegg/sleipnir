//! Durable file writes: a save is either the old file or the new one, never half of each.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// How many symlinks `write` follows before giving up.
const MAX_LINKS: usize = 40;
/// How many taken temp names `write` skips before giving up.
const MAX_TEMP_TRIES: usize = 1000;

/// Replaces the file at `path` with `bytes`.
///
/// Writes a new, uniquely named temporary file beside the target (a stale temp file, even one
/// of this process id left by a crash, is skipped and left alone), syncs it, renames it over
/// the target and, on Unix, syncs the folder so the rename itself survives a crash. The new
/// file keeps the old one's permissions. When `path` is a symlink, the file it points to is
/// replaced and the link is left as it is. The folder must exist. On error the temporary file
/// is removed and the target is untouched.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace(path, bytes, false, true)
}

/// [`write()`] for a file only its owner may read (Unix mode 0600), whatever it had before.
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace(path, bytes, true, true)
}

/// [`write()`] that never follows a symlink at `path`: the rename replaces the link itself with
/// the new file, and the file it pointed to is left as it was. For a caller that refuses to write
/// through a link: one swapped in after its check is replaced, never written through. (A link
/// in place of the folder is still followed.)
pub fn write_no_follow(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace(path, bytes, false, false)
}

fn replace(path: &Path, bytes: &[u8], private: bool, follow: bool) -> io::Result<()> {
    let target = if follow { resolve(path)? } else { path.to_owned() };
    let dir = match target.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_owned(),
        _ => PathBuf::from("."),
    };
    let name = target.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let (tmp, mut file) = create_temp(&dir, &name.to_string_lossy(), private)?;

    let result = (|| {
        let old = if follow { fs::metadata(&target) } else { fs::symlink_metadata(&target) };
        // Not following, only a regular file's permissions are kept, never a link's.
        if !private && let Some(meta) = old.ok().filter(|m| follow || m.is_file()) {
            file.set_permissions(meta.permissions())?;
        }
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, &target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
        return result;
    }
    // The data is in place; a folder that can't be synced (some network or FUSE mounts)
    // doesn't make the save a failure.
    let _ = sync_dir(&dir);
    Ok(())
}

/// A new temp file `.<name>.<pid>.<n>.tmp` in `dir`, skipping names already taken.
fn create_temp(dir: &Path, name: &str, private: bool) -> io::Result<(PathBuf, File)> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut last = None;
    for _ in 0..MAX_TEMP_TRIES {
        let tmp = dir.join(format!(".{name}.{}.{}.tmp", std::process::id(), next()));
        match options.open(&tmp) {
            Ok(file) => return Ok((tmp, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| io::Error::other("no free temp file name")))
}

/// `path`, with every symlink on the final component followed.
fn resolve(path: &Path) -> io::Result<PathBuf> {
    let mut p = path.to_owned();
    for _ in 0..MAX_LINKS {
        match fs::symlink_metadata(&p) {
            Ok(meta) if meta.file_type().is_symlink() => {
                let link = fs::read_link(&p)?;
                p = if link.is_absolute() { link } else { p.parent().unwrap_or(Path::new("")).join(link) };
            }
            _ => return Ok(p),
        }
    }
    Err(io::Error::other(format!("{}: too many symlinks", path.display())))
}

fn next() -> u64 {
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}

#[cfg(unix)]
fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}
