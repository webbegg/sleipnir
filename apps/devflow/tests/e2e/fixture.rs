//! The live run's folders, its throwaway target repo (`tally`), its request and its settings.

use std::path::{Path, PathBuf};
use std::process::Command;

use sleipnir_devflow::config::{self, Models, Notify, Role, Settings};
use sleipnir_devflow::flow::triage::Kind;

/// The haiku model: the cheap roles' (research, fix, retro).
pub const HAIKU: &str = "claude-agent/haiku";
/// The sonnet model: every other role's.
pub const SONNET: &str = config::SONNET;

/// Where the opencode binary is unless `DEVFLOW_E2E_OPENCODE` says.
const OPENCODE: &str = "~/.opencode/bin/opencode";

/// The run's folders: `<root>/repo` (the target repo), `data` (devflow's data folder),
/// `config` (an empty `OPENCODE_CONFIG_DIR`) and `out` (the report). Never deleted.
pub struct Root {
    pub root: PathBuf,
    pub repo: PathBuf,
    pub data: PathBuf,
    pub config: PathBuf,
    pub out: PathBuf,
}

/// The value of env var `name`, if it is set and not blank.
pub fn knob(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

impl Root {
    /// A new run folder: `$DEVFLOW_E2E_ROOT/<unix-seconds>`, else `$TMPDIR/devflow-e2e/<unix-seconds>`.
    pub fn new() -> Root {
        let base = knob("DEVFLOW_E2E_ROOT").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("devflow-e2e"));
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let mut root = base.join(secs.to_string());
        let mut n = 1;
        while root.exists() {
            root = base.join(format!("{secs}-{n}"));
            n += 1;
        }
        std::fs::create_dir_all(&root).unwrap();
        // `/var` is `/private/var` on macOS: the paths the agents report are canonical.
        let root = root.canonicalize().unwrap();
        let at = |name: &str| {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            dir
        };
        Root { repo: at("repo"), data: at("data"), config: at("config"), out: at("out"), root }
    }
}

/// Runs `git args` in `dir`: its trimmed stdout, or why it failed.
pub fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git").args(args).current_dir(dir).output().map_err(|e| format!("git {args:?}: {e}"))?;
    if !out.status.success() {
        return Err(format!("git {args:?}: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_owned())
}

const CARGO_TOML: &str = "[package]\nname = \"tally\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n";

const LIB_RS: &str = r#"//! Counting what a text holds.

/// The number of lines in `text`.
pub fn count_lines(text: &str) -> usize {
    text.lines().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_lines() {
        assert_eq!(count_lines(""), 0);
        assert_eq!(count_lines("one\ntwo\n"), 2);
    }
}
"#;

const MAIN_RS: &str = r#"use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: tally FILE");
        return ExitCode::from(2);
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            println!("{}", tally::count_lines(&text));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("tally: {path}: {e}");
            ExitCode::FAILURE
        }
    }
}
"#;

const README: &str = "# tally\n\n`tally FILE` prints the number of lines in FILE.\n";

/// Makes the `tally` crate in `repo` on branch `main`, one commit, no remote, with a repo-level
/// identity and no signing or hooks. Returns `main`'s sha.
pub fn make_repo(repo: &Path) -> String {
    std::fs::create_dir_all(repo.join("src")).unwrap();
    for (file, text) in
        [("Cargo.toml", CARGO_TOML), ("src/lib.rs", LIB_RS), ("src/main.rs", MAIN_RS), ("README.md", README), (".gitignore", "target/\n.scratch/\n")]
    {
        std::fs::write(repo.join(file), text).unwrap();
    }
    let run = |args: &[&str]| git(repo, args).unwrap();
    run(&["init", "-q", "-b", "main"]);
    run(&["config", "user.name", "devflow e2e"]);
    run(&["config", "user.email", "devflow-e2e@example.invalid"]);
    run(&["config", "commit.gpgsign", "false"]);
    run(&["config", "core.hooksPath", "/dev/null"]);
    run(&["add", "-A"]);
    run(&["commit", "-q", "-m", "tally: count lines"]);
    run(&["rev-parse", "main"])
}

/// The request's kind and title.
pub const KIND: Kind = Kind::Feature;
pub const TITLE: &str = "Word and char counts";

/// The request, verbatim.
pub const REQUEST: &str = "Add word and character counts to tally. `tally --words FILE` prints the number of \
words in FILE and `tally --chars FILE` prints the number of characters. With no flag, `tally FILE` still \
prints the number of lines. An unknown flag prints a usage line to stderr and exits with status 2. \
Small change; at most three tickets.";

/// The settings the run starts with: the opencode binary and skills folder (`DEVFLOW_E2E_OPENCODE`,
/// `DEVFLOW_E2E_SKILLS`), haiku for research, fix and retro and sonnet for the rest (or
/// `DEVFLOW_E2E_MODEL` for all), and no notifications.
pub fn settings() -> Settings {
    let mut models = Models::default();
    for role in Role::ALL {
        let model = match role {
            Role::Research | Role::Fix | Role::Retro => HAIKU,
            _ => SONNET,
        };
        *models.get_mut(role) = knob("DEVFLOW_E2E_MODEL").unwrap_or_else(|| model.to_owned());
    }
    Settings {
        opencode_path: knob("DEVFLOW_E2E_OPENCODE").unwrap_or_else(|| OPENCODE.to_owned()),
        skills_dir: knob("DEVFLOW_E2E_SKILLS").unwrap_or_else(|| config::DEFAULT_SKILLS_DIR.to_owned()),
        models,
        notify: Notify { waiting_user: false, done: false, failed: false },
    }
}
