//! Devflow's settings file (S4): `<app_dir>/devflow.json`, in the shape of `sleipnir.json`
//! (camelCase, unknown fields refused, a missing field takes its default).
//!
//! Nothing here reads the process's environment or the home folder: the folder the file lives
//! in and the home `~` expands against are parameters, so tests use temp folders. A headless
//! run never calls [`Settings::save`] (D9); the app decides, this module only does the work.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sleipnir_settings::durable;

/// The settings file's name inside the app's data folder.
pub const FILE: &str = "devflow.json";

/// Where Matt's skills are kept unless the setting says otherwise (D10): the folder marcsh's
/// `/agents install webbegg/marcsh-matt` installs the pack into.
pub const DEFAULT_SKILLS_DIR: &str = "~/.marcsh/packs/webbegg/marcsh-matt/skills";

/// The opencode program unless the setting says otherwise; found on the (login shell's) `PATH`.
pub const DEFAULT_OPENCODE: &str = "opencode";

/// The model of the cheaper roles (D18).
pub const SONNET: &str = "claude-agent/sonnet";
/// The model of the roles that plan and judge (D18).
pub const OPUS: &str = "claude-agent/opus";

/// What the file holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Settings {
    /// The opencode program: a name looked up on `PATH`, or a path.
    pub opencode_path: String,
    /// The skills folder of the marcsh-matt pack; a leading `~` is expanded by [`expand`] when
    /// the setting is used, not when it is stored.
    pub skills_dir: String,
    pub models: Models,
    pub notify: Notify,
}

impl Default for Settings {
    fn default() -> Self {
        Self { opencode_path: DEFAULT_OPENCODE.into(), skills_dir: DEFAULT_SKILLS_DIR.into(), models: Models::default(), notify: Notify::default() }
    }
}

/// The model (`provider/model`) of each role (D18).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Models {
    pub research: String,
    pub implementer: String,
    pub merger: String,
    pub fix: String,
    pub diagnose: String,
    pub planning: String,
    pub code_review: String,
    pub retro: String,
}

impl Default for Models {
    fn default() -> Self {
        let sonnet = || SONNET.to_owned();
        let opus = || OPUS.to_owned();
        Self {
            research: sonnet(),
            implementer: sonnet(),
            merger: sonnet(),
            fix: sonnet(),
            diagnose: sonnet(),
            planning: opus(),
            code_review: opus(),
            retro: opus(),
        }
    }
}

/// A role an agent session plays; each has its own model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Research,
    Implementer,
    Merger,
    Fix,
    Diagnose,
    Planning,
    CodeReview,
    Retro,
}

impl Role {
    /// Every role, in the order the settings page lists them.
    pub const ALL: [Role; 8] =
        [Role::Research, Role::Implementer, Role::Merger, Role::Fix, Role::Diagnose, Role::Planning, Role::CodeReview, Role::Retro];

    /// The role's key in the file (`codeReview`), also a stable id for the page's controls.
    pub fn key(self) -> &'static str {
        match self {
            Role::Research => "research",
            Role::Implementer => "implementer",
            Role::Merger => "merger",
            Role::Fix => "fix",
            Role::Diagnose => "diagnose",
            Role::Planning => "planning",
            Role::CodeReview => "codeReview",
            Role::Retro => "retro",
        }
    }
}

impl Models {
    /// The model of `role`.
    pub fn get(&self, role: Role) -> &str {
        match role {
            Role::Research => &self.research,
            Role::Implementer => &self.implementer,
            Role::Merger => &self.merger,
            Role::Fix => &self.fix,
            Role::Diagnose => &self.diagnose,
            Role::Planning => &self.planning,
            Role::CodeReview => &self.code_review,
            Role::Retro => &self.retro,
        }
    }

    /// The model of `role`, to change.
    pub fn get_mut(&mut self, role: Role) -> &mut String {
        match role {
            Role::Research => &mut self.research,
            Role::Implementer => &mut self.implementer,
            Role::Merger => &mut self.merger,
            Role::Fix => &mut self.fix,
            Role::Diagnose => &mut self.diagnose,
            Role::Planning => &mut self.planning,
            Role::CodeReview => &mut self.code_review,
            Role::Retro => &mut self.retro,
        }
    }
}

/// Which events raise a notification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Notify {
    pub waiting_user: bool,
    pub done: bool,
    pub failed: bool,
}

impl Default for Notify {
    fn default() -> Self {
        Self { waiting_user: true, done: false, failed: false }
    }
}

/// What [`load`] found: the settings to use, and why the file was not used, if it was not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded {
    pub settings: Settings,
    /// Set when the file exists but could not be read or parsed; the settings are then the
    /// defaults. The UI shows it. A later [`Settings::save`] replaces the broken file.
    pub error: Option<String>,
}

/// The settings file inside `dir` (the app's data folder).
pub fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// Reads `<dir>/devflow.json`. A missing file gives the defaults and no error; an unreadable
/// or broken one gives the defaults and the reason.
pub fn load(dir: &Path) -> Loaded {
    let file = path(dir);
    let bytes = match std::fs::read(&file) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Loaded { settings: Settings::default(), error: None },
        Err(e) => return Loaded { settings: Settings::default(), error: Some(format!("{}: {e}", file.display())) },
    };
    match serde_json::from_slice(&bytes) {
        Ok(settings) => Loaded { settings, error: None },
        Err(e) => Loaded { settings: Settings::default(), error: Some(format!("{}: {e}", file.display())) },
    }
}

impl Settings {
    /// Writes `<dir>/devflow.json` durably (an old file or the new one, never half), creating
    /// `dir` if needed.
    pub fn save(&self, dir: &Path) -> io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let mut json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        json.push(b'\n');
        durable::write(&path(dir), &json)
    }

    /// The skills folder, `~` expanded against `home`.
    pub fn skills_path(&self, home: &Path) -> PathBuf {
        expand(&self.skills_dir, home)
    }

    /// The opencode program, `~` expanded against `home`, as the lookup takes it.
    pub fn opencode_program(&self, home: &Path) -> String {
        expand(&self.opencode_path, home).to_string_lossy().into_owned()
    }
}

/// `path` with a leading `~` (alone, or before a `/`) replaced by `home`. `~user` and a `~`
/// elsewhere are left as they are.
pub fn expand(path: &str, home: &Path) -> PathBuf {
    if path == "~" {
        home.to_owned()
    } else if let Some(rest) = path.strip_prefix("~/") {
        home.join(rest)
    } else {
        PathBuf::from(path)
    }
}

/// The pack's agents folder: `skills_dir`'s parent joined with `agents` (marcsh-matt's
/// `agents/` beside `skills/`). A folder with no parent (`/`) gets `agents` inside itself.
pub fn agents_dir(skills_dir: &Path) -> PathBuf {
    skills_dir.parent().unwrap_or(skills_dir).join("agents")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A fresh folder under the system temp folder, removed on drop.
    struct Tmp(PathBuf);

    impl Tmp {
        fn new() -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!("devflow-config-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn devflow_opencode_settings_defaults_follow_the_spec() {
        let s = Settings::default();
        assert_eq!(s.opencode_path, "opencode");
        assert_eq!(s.skills_dir, "~/.marcsh/packs/webbegg/marcsh-matt/skills");
        for role in [Role::Research, Role::Implementer, Role::Merger, Role::Fix, Role::Diagnose] {
            assert_eq!(s.models.get(role), "claude-agent/sonnet", "{role:?}");
        }
        for role in [Role::Planning, Role::CodeReview, Role::Retro] {
            assert_eq!(s.models.get(role), "claude-agent/opus", "{role:?}");
        }
        assert_eq!(s.notify, Notify { waiting_user: true, done: false, failed: false });
    }

    #[test]
    fn devflow_opencode_settings_survive_a_reload() {
        let tmp = Tmp::new();
        let dir = tmp.0.join("not-yet-there");
        let mut s = Settings { opencode_path: "/opt/oc/opencode".into(), skills_dir: "~/skills".into(), ..Settings::default() };
        *s.models.get_mut(Role::CodeReview) = "claude-agent/sonnet".into();
        s.notify.done = true;
        s.save(&dir).unwrap();
        let loaded = load(&dir);
        assert_eq!(loaded, Loaded { settings: s, error: None });
        let text = std::fs::read_to_string(path(&dir)).unwrap();
        assert!(text.contains("\"opencodePath\"") && text.contains("\"codeReview\"") && text.contains("\"waitingUser\""), "{text}");
    }

    #[test]
    fn devflow_opencode_settings_missing_file_is_defaults_without_an_error() {
        let tmp = Tmp::new();
        assert_eq!(load(&tmp.0), Loaded { settings: Settings::default(), error: None });
    }

    #[test]
    fn devflow_opencode_settings_missing_fields_take_their_defaults() {
        let tmp = Tmp::new();
        std::fs::write(path(&tmp.0), r#"{"skillsDir":"/s","models":{"retro":"x/y"},"notify":{"failed":true}}"#).unwrap();
        let loaded = load(&tmp.0);
        assert_eq!(loaded.error, None);
        let s = loaded.settings;
        assert_eq!((s.opencode_path.as_str(), s.skills_dir.as_str()), ("opencode", "/s"));
        assert_eq!((s.models.retro.as_str(), s.models.planning.as_str()), ("x/y", "claude-agent/opus"));
        assert_eq!(s.notify, Notify { waiting_user: true, done: false, failed: true });
    }

    #[test]
    fn devflow_opencode_settings_broken_files_give_defaults_and_an_error() {
        for (name, body) in [
            ("syntax", "{ nope"),
            ("unknown field", r#"{"opencodePth":"x"}"#),
            ("unknown nested", r#"{"notify":{"loud":true}}"#),
            ("wrong type", r#"{"skillsDir":3}"#),
        ] {
            let tmp = Tmp::new();
            std::fs::write(path(&tmp.0), body).unwrap();
            let loaded = load(&tmp.0);
            assert_eq!(loaded.settings, Settings::default(), "{name}");
            let error = loaded.error.unwrap_or_default();
            assert!(error.contains(FILE), "{name}: {error}");
        }
    }

    #[test]
    fn devflow_opencode_settings_tilde_expands_against_the_given_home() {
        let home = Path::new("/home/ada");
        for (given, want) in [
            ("~", "/home/ada"),
            ("~/skills", "/home/ada/skills"),
            ("/abs/skills", "/abs/skills"),
            ("rel/skills", "rel/skills"),
            ("~other/skills", "~other/skills"),
            ("/x/~/y", "/x/~/y"),
        ] {
            assert_eq!(expand(given, home), PathBuf::from(want), "{given}");
        }
        let s = Settings::default();
        assert_eq!(s.skills_path(home), PathBuf::from("/home/ada/.marcsh/packs/webbegg/marcsh-matt/skills"));
        assert_eq!(s.opencode_program(home), "opencode");
    }

    #[test]
    fn devflow_opencode_settings_agents_dir_sits_beside_skills() {
        assert_eq!(agents_dir(Path::new("/p/marcsh-matt/skills")), PathBuf::from("/p/marcsh-matt/agents"));
        assert_eq!(agents_dir(Path::new("/p/marcsh-matt/skills/")), PathBuf::from("/p/marcsh-matt/agents"));
        assert_eq!(agents_dir(Path::new("/")), PathBuf::from("/agents"));
    }
}
