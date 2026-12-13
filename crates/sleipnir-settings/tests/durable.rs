#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use sleipnir_settings::durable;

fn temp_dir() -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("sleipnir-durable-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

#[test]
fn durable_write_creates_and_replaces_the_file() {
    let dir = temp_dir();
    let path = dir.join("settings.json");
    durable::write(&path, b"one").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"one");
    durable::write(&path, b"two").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"two");
}

#[test]
fn durable_write_leaves_no_temp_file() {
    let dir = temp_dir();
    let path = dir.join("settings.json");
    durable::write(&path, b"{}").unwrap();
    durable::write(&path, b"{ }").unwrap();
    assert_eq!(names(&dir), ["settings.json"]);
}

#[test]
fn durable_write_ignores_a_stale_temp_file() {
    let dir = temp_dir();
    let path = dir.join("settings.json");
    fs::write(dir.join("settings.json.tmp"), b"stale").unwrap();
    fs::create_dir(dir.join(".settings.json.tmp")).unwrap();
    durable::write(&path, b"fresh").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"fresh");
    assert_eq!(names(&dir), [".settings.json.tmp", "settings.json", "settings.json.tmp"], "only its own temp file is gone");
}

#[test]
fn durable_write_fails_without_a_folder_and_writes_nothing() {
    let dir = temp_dir();
    let path = dir.join("missing").join("settings.json");
    assert!(durable::write(&path, b"x").is_err());
    assert_eq!(names(&dir), Vec::<String>::new());
}

#[test]
fn durable_write_skips_a_leftover_temp_name_and_leaves_it() {
    let dir = temp_dir();
    let path = dir.join("settings.json");
    fs::write(&path, b"old").unwrap();
    // Temp files a crashed process with this pid could have left.
    for n in 0..300 {
        fs::write(dir.join(format!(".settings.json.{}.{n}.tmp", std::process::id())), b"left").unwrap();
    }
    durable::write(&path, b"new").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"new");
    assert_eq!(names(&dir).len(), 301, "the leftovers are not its to remove");
}

#[test]
fn durable_write_that_fails_leaves_no_temp_file() {
    let dir = temp_dir();
    let path = dir.join("settings.json");
    fs::create_dir(&path).unwrap();
    fs::write(path.join("inside"), b"x").unwrap(); // a folder that can't be renamed over
    assert!(durable::write(&path, b"new").is_err());
    assert_eq!(names(&dir), ["settings.json"]);
}

#[cfg(unix)]
#[test]
fn durable_write_keeps_the_files_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir();
    let path = dir.join("settings.json");
    fs::write(&path, b"old").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    durable::write(&path, b"new").unwrap();
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
}

#[cfg(unix)]
#[test]
fn durable_write_private_creates_an_owner_only_file() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir();
    let path = dir.join("backup");
    durable::write_private(&path, b"secret").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"secret");
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
}

#[cfg(unix)]
#[test]
fn durable_write_keeps_a_symlink_and_writes_its_target() {
    let dir = temp_dir();
    let real_dir = dir.join("dotfiles");
    fs::create_dir(&real_dir).unwrap();
    let real = real_dir.join("sleipnir.json");
    fs::write(&real, b"old").unwrap();
    let link = dir.join("settings.json");
    std::os::unix::fs::symlink("dotfiles/sleipnir.json", &link).unwrap();

    durable::write(&link, b"new").unwrap();

    assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "the link is still a link");
    assert_eq!(fs::read(&real).unwrap(), b"new");
    assert_eq!(names(&real_dir), ["sleipnir.json"]);
    assert_eq!(names(&dir), ["dotfiles", "settings.json"]);
}

#[cfg(unix)]
#[test]
fn durable_write_no_follow_replaces_a_symlink_and_leaves_its_target() {
    let dir = temp_dir();
    let real_dir = dir.join("outside");
    fs::create_dir(&real_dir).unwrap();
    let real = real_dir.join("notes.md");
    fs::write(&real, b"keep").unwrap();
    let link = dir.join("notes.md");
    std::os::unix::fs::symlink(&real, &link).unwrap();

    durable::write_no_follow(&link, b"new").unwrap();

    assert!(fs::symlink_metadata(&link).unwrap().is_file(), "the link is replaced by a file");
    assert_eq!(fs::read(&link).unwrap(), b"new");
    assert_eq!(fs::read(&real).unwrap(), b"keep", "the link's target is untouched");
    assert_eq!(names(&dir), ["notes.md", "outside"]);
}
