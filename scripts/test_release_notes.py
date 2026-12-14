"""Tests for scripts/release-notes.py. Python 3.9, standard library only."""

import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "release-notes.py"

CARGO = """[workspace]
members = ["crates/*"]

[workspace.package]
edition = "2024"
version = "{version}"

[workspace.dependencies]
serde = {{ version = "1" }}
"""

CHANGELOG = """# Changelog

Intro text.

## [Unreleased]

### Added

- Not released yet.

## [0.2.0] - 2027-01-10

### Changed

- The second release.

## [0.1.0] - 2026-12-14

First release.

### Added

- Everything.

[Unreleased]: https://example.com/compare/v0.2.0...HEAD
[0.2.0]: https://example.com/compare/v0.1.0...v0.2.0
[0.1.0]: https://example.com/releases/tag/v0.1.0
"""


def run(tag, version="0.1.0", changelog=CHANGELOG):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / "Cargo.toml").write_text(CARGO.format(version=version))
        if changelog is not None:
            (root / "CHANGELOG.md").write_text(changelog)
        return subprocess.run(
            [sys.executable, str(SCRIPT), tag, str(root)], capture_output=True, text=True
        )


class ReleaseNotes(unittest.TestCase):
    def test_prints_the_tags_section_without_its_heading(self):
        out = run("v0.1.0")
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertEqual(out.stdout, "First release.\n\n### Added\n\n- Everything.\n")

    def test_a_middle_section_stops_at_the_next_version(self):
        out = run("v0.2.0", version="0.2.0")
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertEqual(out.stdout, "### Changed\n\n- The second release.\n")

    def test_wrapped_lines_are_joined_since_a_release_shows_each_newline(self):
        wrapped = (
            "# Changelog\n\n## [0.1.0] - 2026-12-14\n\n"
            "A paragraph\nwrapped at the\nmargin.\n\n"
            "### Added\n\n"
            "- **One**: an item\n  wrapped once.\n"
            "- Two.\n"
            "  1. nested\n\n"
            "```sh\ncargo run\n-p x\n```\n"
            "| a | b |\n| --- | --- |\n"
        )
        out = run("v0.1.0", changelog=wrapped)
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertEqual(
            out.stdout,
            "A paragraph wrapped at the margin.\n\n### Added\n\n"
            "- **One**: an item wrapped once.\n- Two.\n  1. nested\n\n"
            "```sh\ncargo run\n-p x\n```\n| a | b |\n| --- | --- |\n",
        )

    def test_a_wrapped_line_starting_with_a_pr_number_is_joined(self):
        text = "# Changelog\n\n## [0.1.0] - 2026-12-14\n\n- Renamed in\n#115 onward, and\nmore.\n"
        out = run("v0.1.0", changelog=text)
        self.assertEqual(out.stdout, "- Renamed in #115 onward, and more.\n", out.stderr)

    def test_a_heading_or_link_inside_a_fence_does_not_end_the_section(self):
        text = (
            "# Changelog\n\n## [0.1.0] - 2026-12-14\n\n```md\n## not a version\n[a]: b\n```\n"
            "after\n\n## [0.0.1] - 2026-12-01\n\n- x\n"
        )
        out = run("v0.1.0", changelog=text)
        self.assertEqual(out.stdout, "```md\n## not a version\n[a]: b\n```\nafter\n", out.stderr)

    def test_tilde_fences_indented_code_and_hard_breaks_stay_as_written(self):
        text = (
            "# Changelog\n\n## [0.1.0] - 2026-12-14\n\n"
            "~~~\na\nb\n~~~\n\n    code a\n    code b\n\nline one  \nline two\\\nline three\n"
        )
        out = run("v0.1.0", changelog=text)
        self.assertEqual(
            out.stdout,
            "~~~\na\nb\n~~~\n\n    code a\n    code b\n\nline one  \nline two\\\nline three\n",
            out.stderr,
        )

    def test_a_table_header_with_a_comment_is_read(self):
        cargo = '[workspace.package] # shared\nversion = "0.1.0" # the one version\n'
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "Cargo.toml").write_text(cargo)
            (root / "CHANGELOG.md").write_text(CHANGELOG)
            out = subprocess.run(
                [sys.executable, str(SCRIPT), "v0.1.0", str(root)], capture_output=True, text=True
            )
        self.assertEqual(out.returncode, 0, out.stderr)

    def test_a_tag_that_is_not_v_and_three_numbers_fails(self):
        for tag in ["0.1.0", "v0.1", "v0.1.0-rc1", "release"]:
            out = run(tag)
            self.assertEqual(out.returncode, 1, tag)
            self.assertIn("vX.Y.Z", out.stderr)

    def test_a_tag_other_than_the_workspace_version_fails(self):
        out = run("v0.2.0", version="0.1.0")
        self.assertEqual(out.returncode, 1)
        self.assertIn("0.1.0", out.stderr)
        self.assertIn("Cargo.toml", out.stderr)

    def test_a_version_with_no_section_fails(self):
        out = run("v0.3.0", version="0.3.0")
        self.assertEqual(out.returncode, 1)
        self.assertIn("## [0.3.0] - YYYY-MM-DD", out.stderr)

    def test_a_section_with_no_date_fails(self):
        out = run("v0.1.0", changelog=CHANGELOG.replace("## [0.1.0] - 2026-12-14", "## [0.1.0]"))
        self.assertEqual(out.returncode, 1)
        self.assertIn("## [0.1.0] - YYYY-MM-DD", out.stderr)

    def test_an_empty_section_fails(self):
        empty = "# Changelog\n\n## [0.1.0] - 2026-12-14\n\n## [0.0.1] - 2026-12-01\n\n- x\n"
        out = run("v0.1.0", changelog=empty)
        self.assertEqual(out.returncode, 1)
        self.assertIn("empty", out.stderr)

    def test_no_changelog_fails(self):
        out = run("v0.1.0", changelog=None)
        self.assertEqual(out.returncode, 1)
        self.assertIn("CHANGELOG.md", out.stderr)

    def test_the_repos_own_changelog_has_the_workspace_versions_section(self):
        root = SCRIPT.parent.parent
        version = None
        for line in (root / "Cargo.toml").read_text().splitlines():
            if line.startswith("version = "):
                version = line.split('"')[1]
                break
        self.assertIsNotNone(version)
        out = subprocess.run(
            [sys.executable, str(SCRIPT), "v" + version, str(root)], capture_output=True, text=True
        )
        self.assertEqual(out.returncode, 0, out.stderr)


if __name__ == "__main__":
    unittest.main()
