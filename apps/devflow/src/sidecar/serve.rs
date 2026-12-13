//! How devflow starts `opencode serve`: its arguments, its env (the password and the
//! `external_directory` permission config), a free port, and the `Supervisor` spec.

use std::ffi::OsString;
use std::io::{self, Read};
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;

use serde_json::json;
use sleipnir_shell::supervisor::Spec;

/// Names the sidecar's threads and log lines.
pub const NAME: &str = "opencode";

/// Where the server listens: loopback only.
pub const HOST: &str = "127.0.0.1";

/// The variables [`serve_env`] sets, which the inherited env must not override.
pub const PASSWORD_VARS: [&str; 2] = ["OPENCODE_PASSWORD", "OPENCODE_SERVER_PASSWORD"];
pub const CONFIG_VAR: &str = "OPENCODE_CONFIG_CONTENT";

/// Set in the user's shell, it would change the user name the client's Basic auth sends
/// (`opencode:<password>`), so it is dropped from the sidecar's env.
const USERNAME_VAR: &str = "OPENCODE_SERVER_USERNAME";

/// `serve --hostname 127.0.0.1 --port <port>`.
pub fn serve_args(port: u16) -> Vec<String> {
    ["serve", "--hostname", HOST, "--port"].into_iter().map(String::from).chain([port.to_string()]).collect()
}

/// The variables the server needs, on top of the live env:
/// - `OPENCODE_PASSWORD` (read first by opencode) and `OPENCODE_SERVER_PASSWORD` (its legacy
///   name), both the run's password;
/// - `OPENCODE_CONFIG_CONTENT`, see [`config_content`].
pub fn serve_env(password: &str, skills_dir: &Path, agents_dir: &Path) -> Vec<(String, String)> {
    vec![
        (PASSWORD_VARS[0].into(), password.into()),
        (PASSWORD_VARS[1].into(), password.into()),
        (CONFIG_VAR.into(), config_content(skills_dir, agents_dir)),
    ]
}

/// The inline opencode config: the `external_directory` permission allowed for the skills, the
/// pack's agents and any project's `.scratch`, so sessions in worktrees can read them, and
/// `git push` asked about (S10's branch safety; the server shows it as action `shell`). The
/// rest stays at opencode's defaults. (T6 checks the shape against the pinned server.)
///
/// How the server matches a `bash` pattern (opencode 2.4): against each simple command of the
/// line on its own, as typed (`a && git push` gives `git push`), the whole command matched; `*`
/// is any run of characters, spaces included, `?` one character, and a pattern ending in ` *`
/// also matches the command without that tail. So:
/// - `git push*` catches `git push`, `git push origin main`;
/// - `git -C * push *` catches `git -C <dir> push …`, also with more options between
///   (`git -C d -c k=v push`), and `git -c * push *` the same led by `-c <k=v>`;
/// - not caught: other options first (`git --git-dir=x push`, `git --no-pager push`), a path
///   or wrapper before `git` (`/usr/bin/git push`, `env git push`), an alias (`git p`);
/// - also asked, though no push: a `git -C`/`-c` command with a later word `push` of its own
///   (`git -C d log --grep push`).
///
/// The prompts forbid pushing anyway; this is the net under them, not a sandbox.
pub fn config_content(skills_dir: &Path, agents_dir: &Path) -> String {
    let skills = format!("{}/**", trim_slash(skills_dir));
    let agents = format!("{}/**", trim_slash(agents_dir));
    json!({
        "permission": {
            "external_directory": {
                skills: "allow",
                agents: "allow",
                "*/.scratch/*": "allow",
            },
            "bash": { "git push*": "ask", "git -C * push *": "ask", "git -c * push *": "ask" },
        }
    })
    .to_string()
}

fn trim_slash(dir: &Path) -> String {
    let s = dir.to_string_lossy();
    // `/` alone stays `/`, which becomes `//**`; nobody keeps skills at the root.
    s.trim_end_matches('/').to_owned()
}

/// A new password: 16 bytes from `/dev/urandom`, hex (32 characters). One per run (D13).
pub fn new_password() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(hex(&bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A port nothing listens on now: bind loopback port 0, read what the system gave, release it.
/// Another process may take it before the server does; that is a bind failure, and the policy
/// retries on a new port.
pub fn free_port() -> io::Result<u16> {
    Ok(TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port())
}

/// The sidecar as a `Supervisor` child: `binary serve ...` on `port`, in the live env with
/// `serve_env` on top. The inherited env is cleared and given whole, so a stray
/// `OPENCODE_PASSWORD` or `OPENCODE_CONFIG_CONTENT` of the user's can't win over this run's.
pub fn spec(binary: &Path, port: u16, live_env: &[(OsString, OsString)], serve_env: &[(String, String)]) -> Spec {
    let mut spec = Spec::new(NAME, binary.as_os_str()).clear_env();
    for arg in serve_args(port) {
        spec = spec.arg(arg);
    }
    let ours = |k: &OsString| serve_env.iter().any(|(name, _)| k == name.as_str()) || k == USERNAME_VAR;
    for (k, v) in live_env.iter().filter(|(k, _)| !ours(k)) {
        spec = spec.env(k, v);
    }
    for (k, v) in serve_env {
        spec = spec.env(k, v);
    }
    spec
}
