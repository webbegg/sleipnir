//! zsh integration: macOS zsh reports its folder (OSC 7) only under Apple's Terminal, so a
//! login zsh in Flockr starts with `ZDOTDIR` on a folder holding one `.zshenv` ([`ZSHENV`])
//! that hands `ZDOTDIR` back to the user, runs their `.zshenv`, and adds the OSC 7 hook. zsh
//! then reads `/etc/zprofile`, `/etc/zshrc` and the user's own files as usual, so `HISTFILE`
//! stays theirs. Other shells are left as they are.

use std::io;
use std::path::{Path, PathBuf};

/// The wrapper `.zshenv`.
pub const ZSHENV: &str = include_str!("zshenv.zsh");

/// Whether `shell` (a path or a name) is zsh.
pub fn is_zsh(shell: &str) -> bool {
    Path::new(shell).file_name().is_some_and(|name| name == "zsh")
}

/// Writes the wrapper into `<app_dir>/shell/zsh/.zshenv` (when it differs) and returns that
/// folder, the `ZDOTDIR` to start zsh with. The file is replaced whole (written beside it,
/// then renamed), so a zsh starting meanwhile, in this run or another, reads the old wrapper
/// or the new one, never half of one.
pub fn install(app_dir: &Path) -> io::Result<PathBuf> {
    let dir = app_dir.join("shell").join("zsh");
    let file = dir.join(".zshenv");
    if std::fs::read_to_string(&file).ok().as_deref() != Some(ZSHENV) {
        std::fs::create_dir_all(&dir)?;
        let part = dir.join(format!(".zshenv.{}.part", std::process::id()));
        std::fs::write(&part, ZSHENV).and_then(|()| std::fs::rename(&part, &file)).inspect_err(|_| {
            let _ = std::fs::remove_file(&part);
        })?;
    }
    Ok(dir)
}

/// The environment that starts zsh through the wrapper in `dir`, handing it the user's own
/// `ZDOTDIR` (none when they had none).
pub fn env(dir: &Path, user_zdotdir: Option<String>) -> Vec<(String, String)> {
    let mut env = vec![("ZDOTDIR".to_owned(), dir.to_string_lossy().into_owned())];
    env.extend(user_zdotdir.map(|z| ("FLOCKR_USER_ZDOTDIR".to_owned(), z)));
    env
}

/// What a live run adds to every login shell's environment: the zsh integration when the
/// user's shell is zsh and the wrapper could be written to `app_dir`, else nothing.
pub fn login_env(app_dir: Option<&Path>) -> Vec<(String, String)> {
    let Some(app_dir) = app_dir.filter(|_| is_zsh(&super::pty::login_shell())) else { return Vec::new() };
    match install(app_dir) {
        Ok(dir) => env(&dir, std::env::var("ZDOTDIR").ok().filter(|z| !z.is_empty())),
        Err(_) => Vec::new(),
    }
}
