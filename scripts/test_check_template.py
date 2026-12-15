"""Tests for scripts/check-template.py. Python 3.9, standard library only."""

import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "check-template.py"

REV = "3845da27466cc649437e1543cb51b8ec115df99c"
OTHER = "9d4b46361111111111111111111111111111aaaa"
RUNE = "https://github.com/anomalyco/rune"
SLEIPNIR = "https://github.com/webbegg/sleipnir"

ROOT_TOML = f"""[workspace]
members = ["apps/*", "crates/*"]

[workspace.package]
edition = "2024"
version = "0.3.0"

[workspace.dependencies]
rune = {{ git = "{RUNE}", rev = "{REV}" }}
serde = "1"

[patch.crates-io]
winit = {{ git = "{RUNE}", rev = "{REV}" }}
naga = {{ git = "{RUNE}", rev = "{REV}" }}
"""

APP_TOML = f"""[package]
name = "{{{{project-name}}}}"
version = "0.1.0"

[workspace]

[dependencies]
sleipnir-shell = {{ git = "{SLEIPNIR}", tag = "v0.3.0" }}
sleipnir-ui = {{ git = "{SLEIPNIR}", tag = "v0.3.0" }}
rune = {{ git = "{RUNE}", rev = "{REV}" }}

[dev-dependencies]
sleipnir-shell = {{ git = "{SLEIPNIR}", tag = "v0.3.0", features = ["testing"] }}

[patch.crates-io]
winit = {{ git = "{RUNE}", rev = "{REV}" }}
naga = {{ git = "{RUNE}", rev = "{REV}" }}
"""

TOOLCHAIN = '[toolchain]\nchannel = "1.99.1"\n'
RUSTFMT = "max_width = 150\n"
BUNDLER = "print('bundle')\n"


class CheckTemplate(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.app = self.root / "templates" / "app"
        self.app.mkdir(parents=True)
        self.write(ROOT_TOML, APP_TOML)

    def tearDown(self):
        self.tmp.cleanup()

    def write(self, root_toml, app_toml, toolchain=TOOLCHAIN, app_toolchain=TOOLCHAIN, app_rustfmt=RUSTFMT, app_bundler=BUNDLER):
        for folder in (self.root, self.app):
            (folder / "scripts").mkdir(exist_ok=True)
        (self.root / "scripts" / "bundle-macos.py").write_text(BUNDLER)
        bundler = self.app / "scripts" / "bundle-macos.py"
        if app_bundler is None:
            bundler.unlink(missing_ok=True)
        else:
            bundler.write_text(app_bundler)
        (self.root / "Cargo.toml").write_text(root_toml)
        (self.root / "rust-toolchain.toml").write_text(toolchain)
        (self.root / "rustfmt.toml").write_text(RUSTFMT)
        (self.app / "Cargo.toml.liquid").write_text(app_toml)
        (self.app / "rust-toolchain.toml").write_text(app_toolchain)
        (self.app / "rustfmt.toml").write_text(app_rustfmt)

    def run_check(self):
        return subprocess.run([sys.executable, str(SCRIPT), str(self.root)], capture_output=True, text=True)

    def assert_fails_with(self, needle):
        out = self.run_check()
        self.assertEqual(out.returncode, 16, out.stdout + out.stderr)
        self.assertIn(needle, out.stdout)

    def test_a_template_in_step_with_the_repo_passes(self):
        out = self.run_check()
        self.assertEqual(out.returncode, 0, out.stdout + out.stderr)
        self.assertIn("v0.3.0", out.stdout)

    def test_a_rune_entry_on_another_rev_fails(self):
        self.write(ROOT_TOML, APP_TOML.replace(f'rune = {{ git = "{RUNE}", rev = "{REV}"', f'rune = {{ git = "{RUNE}", rev = "{OTHER}"'))
        self.assert_fails_with("rune is on rev " + OTHER)

    def test_a_missing_rune_patch_fails(self):
        self.write(ROOT_TOML, APP_TOML.replace(f'naga = {{ git = "{RUNE}", rev = "{REV}" }}\n', ""))
        self.assert_fails_with("naga")

    def test_an_extra_rune_patch_fails(self):
        extra = APP_TOML + f'wgpu-hal = {{ git = "{RUNE}", rev = "{REV}" }}\n'
        self.write(ROOT_TOML, extra)
        self.assert_fails_with("wgpu-hal")

    def test_a_sleipnir_tag_other_than_the_workspace_version_fails(self):
        self.write(ROOT_TOML, APP_TOML.replace('tag = "v0.3.0", features', 'tag = "v0.1.0", features'))
        self.assert_fails_with('sleipnir-shell is on tag "v0.1.0", not "v0.3.0"')

    def test_a_sleipnir_entry_on_a_branch_or_rev_fails(self):
        self.write(ROOT_TOML, APP_TOML.replace('sleipnir-ui = { git = "%s", tag = "v0.3.0" }' % SLEIPNIR, 'sleipnir-ui = { git = "%s", branch = "main" }' % SLEIPNIR))
        self.assert_fails_with('sleipnir-ui is on tag None, not "v0.3.0"')

    def test_no_sleipnir_dependency_fails(self):
        self.write(ROOT_TOML, "\n".join(l for l in APP_TOML.splitlines() if "sleipnir-" not in l) + "\n")
        self.assert_fails_with("no dependency on " + SLEIPNIR)

    def test_an_entry_it_cannot_read_fails_rather_than_being_skipped(self):
        table = APP_TOML + f'\n[dependencies.sleipnir-kernel]\ngit = "{SLEIPNIR}"\ntag = "v0.1.0"\n'
        self.write(ROOT_TOML, table)
        self.assert_fails_with("templates/app/Cargo.toml.liquid:")
        self.assert_fails_with("can't read this entry")

    def test_a_placeholder_in_a_cargo_toml_fails_since_cargo_reads_every_manifest_of_a_git_dependency(self):
        # Cargo scans a git dependency's whole checkout for packages, and prints an
        # error for each manifest it can't read, in every app built on the tag.
        (self.app / "Cargo.toml").write_text(APP_TOML)
        self.assert_fails_with("templates/app/Cargo.toml: a cargo-generate placeholder")

    def test_a_placeholder_manifest_anywhere_in_the_repo_fails(self):
        other = self.root / "examples" / "thing"
        other.mkdir(parents=True)
        (other / "Cargo.toml").write_text('[package]\nname = "{{crate_name}}"\n')
        self.assert_fails_with("examples/thing/Cargo.toml: a cargo-generate placeholder")

    def test_build_output_and_dot_folders_are_not_searched(self):
        for folder in ("target/x", ".worktrees/y", ".git/z"):
            (self.root / folder).mkdir(parents=True)
            (self.root / folder / "Cargo.toml").write_text('[package]\nname = "{{project-name}}"\n')
        out = self.run_check()
        self.assertEqual(out.returncode, 0, out.stdout + out.stderr)

    def test_a_missing_template_manifest_fails_rather_than_crashing(self):
        (self.app / "Cargo.toml.liquid").unlink()
        self.assert_fails_with("templates/app/Cargo.toml.liquid: missing")

    def test_a_different_toolchain_fails(self):
        self.write(ROOT_TOML, APP_TOML, app_toolchain='[toolchain]\nchannel = "1.99.0"\n')
        self.assert_fails_with("rust-toolchain.toml")

    def test_a_different_rustfmt_config_fails(self):
        self.write(ROOT_TOML, APP_TOML, app_rustfmt="max_width = 100\n")
        self.assert_fails_with("rustfmt.toml")

    def test_a_different_bundler_fails(self):
        self.write(ROOT_TOML, APP_TOML, app_bundler=BUNDLER + "# changed\n")
        self.assert_fails_with("templates/app/scripts/bundle-macos.py: differs")

    def test_a_missing_bundler_fails(self):
        self.write(ROOT_TOML, APP_TOML, app_bundler=None)
        self.assert_fails_with("templates/app/scripts/bundle-macos.py: differs")

    def test_a_doc_naming_another_tag_fails_with_its_line(self):
        (self.root / "docs").mkdir()
        (self.root / "README.md").write_text("cargo generate --git %s --tag v0.3.0 templates/app\n" % SLEIPNIR)
        (self.root / "docs" / "use-sleipnir.md").write_text('ok\nsleipnir-ui = { git = "%s", tag = "v0.2.0" }\n' % SLEIPNIR)
        self.assert_fails_with('docs/use-sleipnir.md:2: names tag "v0.2.0", not "v0.3.0"')

    def test_docs_naming_the_workspace_tag_pass(self):
        (self.root / "README.md").write_text("cargo generate --git %s --tag v0.3.0 templates/app\n" % SLEIPNIR)
        (self.app / "cargo-generate.toml").write_text("#   cargo generate --git %s --tag v0.3.0 templates/app\n" % SLEIPNIR)
        out = self.run_check()
        self.assertEqual(out.returncode, 0, out.stdout + out.stderr)

    def test_the_repos_own_template_is_in_step(self):
        repo = SCRIPT.parent.parent
        out = subprocess.run([sys.executable, str(SCRIPT), str(repo)], capture_output=True, text=True)
        self.assertEqual(out.returncode, 0, out.stdout + out.stderr)


if __name__ == "__main__":
    unittest.main()
