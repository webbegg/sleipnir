"""Tests for scripts/release-app.py. Python 3.9, standard library only.

The end-to-end tests run the script in a throwaway clone with an `origin` of its
own, a stand-in `scripts/bundle-macos.py` committed in it, and a stand-in `gh`
on PATH, so they run anywhere git does."""

import importlib.util
import json
import os
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
SCRIPT = HERE / "release-app.py"

spec = importlib.util.spec_from_file_location("release_app", SCRIPT)
release_app = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release_app)

CARGO = '[workspace]\nmembers = ["apps/*"]\n\n[workspace.package]\nversion = "{version}"\n'

# Logs how it was run, then writes the zip release-app.py expects into --out
# (or fails with $STUB_BUNDLE_FAIL).
BUNDLER = r'''import json, os, re, subprocess, sys
args = sys.argv[1:]
with open(os.environ["STUB_LOG"], "a") as log:
    log.write(json.dumps({
        "args": args,
        "mark": open("MARK").read().strip(),
        "target": os.environ.get("CARGO_TARGET_DIR"),
        "min_os": os.environ.get("MACOSX_DEPLOYMENT_TARGET"),
    }) + "\n")
if os.environ.get("STUB_BUNDLE_FAIL"):
    sys.exit(3)
version = re.search(r'version = "([^"]+)"', open("Cargo.toml").read()).group(1)
out = args[args.index("--out") + 1]
open(os.path.join(out, "sleipnir-%s-macos-universal.zip" % version), "w").write("zip")
'''

# `gh release view` prints $STUB_RELEASE (or fails when it is unset); every
# call is logged.
GH = r'''#!/usr/bin/env python3
import json, os, sys
args = sys.argv[1:]
with open(os.environ["STUB_LOG"], "a") as log:
    log.write(json.dumps({"gh": args}) + "\n")
if args[:2] == ["release", "view"]:
    if "STUB_RELEASE" not in os.environ:
        print("release not found", file=sys.stderr)
        sys.exit(1)
    print(os.environ["STUB_RELEASE"])
'''


class Pure(unittest.TestCase):
    def test_a_release_tag_is_v_and_three_numbers(self):
        self.assertTrue(release_app.TAG.match("v0.3.0"))
        for bad in ("0.3.0", "v0.3", "v0.3.0-rc.1", "main"):
            self.assertFalse(release_app.TAG.match(bad), bad)

    def test_the_zip_is_named_by_the_version(self):
        self.assertEqual(release_app.zip_name("0.3.0"), "sleipnir-0.3.0-macos-universal.zip")

    def test_an_attached_app_is_found_by_name(self):
        view = json.dumps({"assets": [{"name": "notes.txt"}, {"name": "sleipnir-0.3.0-macos-universal.zip"}]})
        self.assertTrue(release_app.has_asset(view, "sleipnir-0.3.0-macos-universal.zip"))
        self.assertFalse(release_app.has_asset(json.dumps({"assets": []}), "sleipnir-0.3.0-macos-universal.zip"))


class EndToEnd(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.log = self.tmp / "log.jsonl"
        self.target = self.tmp / "target"
        bin_dir = self.tmp / "bin"
        bin_dir.mkdir()
        gh = bin_dir / "gh"
        gh.write_text(GH)
        gh.chmod(gh.stat().st_mode | stat.S_IEXEC)
        home = self.tmp / "home"
        home.mkdir()
        self.env = dict(
            os.environ,
            PATH=str(bin_dir) + os.pathsep + os.environ["PATH"],
            HOME=str(home),
            GIT_CONFIG_GLOBAL=str(home / "gitconfig"),
            GIT_CONFIG_NOSYSTEM="1",
            GIT_AUTHOR_NAME="t",
            GIT_AUTHOR_EMAIL="t@example.com",
            GIT_COMMITTER_NAME="t",
            GIT_COMMITTER_EMAIL="t@example.com",
            STUB_LOG=str(self.log),
            CARGO_TARGET_DIR=str(self.target),
        )
        self.env.pop("MACOSX_DEPLOYMENT_TARGET", None)
        self.env.pop("STUB_RELEASE", None)
        self.origin = self.tmp / "origin.git"
        self.git(self.tmp, "init", "--quiet", "--bare", "-b", "main", str(self.origin))
        self.repo = self.tmp / "repo"
        self.git(self.tmp, "clone", "--quiet", str(self.origin), str(self.repo))
        self.git(self.repo, "checkout", "--quiet", "-b", "main")
        scripts = self.repo / "scripts"
        scripts.mkdir()
        for name in ("release-app.py", "release-notes.py"):
            shutil.copy(HERE / name, scripts / name)
        (scripts / "bundle-macos.py").write_text(BUNDLER)
        self.commit("0.3.0", "tagged")

    def git(self, cwd, *args):
        return subprocess.run(
            ["git"] + list(args), cwd=str(cwd), env=self.env, check=True, stdout=subprocess.PIPE, universal_newlines=True
        ).stdout.strip()

    def commit(self, version, mark, push=True):
        (self.repo / "Cargo.toml").write_text(CARGO.format(version=version))
        (self.repo / "MARK").write_text(mark + "\n")
        self.git(self.repo, "add", "-A")
        self.git(self.repo, "commit", "--quiet", "-m", mark)
        if push:
            self.git(self.repo, "push", "--quiet", "origin", "HEAD:main")

    def tag(self, name, ref="HEAD"):
        self.git(self.repo, "tag", "-a", name, "-m", name, ref)
        self.git(self.repo, "push", "--quiet", "origin", "refs/tags/%s" % name)

    def run_script(self, *args, release=None):
        env = dict(self.env)
        if release is not None:
            env["STUB_RELEASE"] = json.dumps(release)
        return subprocess.run(
            [sys.executable, str(self.repo / "scripts" / "release-app.py")] + list(args),
            cwd=str(self.repo),
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            universal_newlines=True,
        )

    def calls(self):
        if not self.log.exists():
            return []
        return [json.loads(line) for line in self.log.read_text().splitlines()]

    def builds(self):
        return [c for c in self.calls() if "args" in c]

    def uploads(self):
        return [c["gh"] for c in self.calls() if c.get("gh", [])[:2] == ["release", "upload"]]

    def worktrees(self):
        return [l for l in self.git(self.repo, "worktree", "list", "--porcelain").splitlines() if l.startswith("worktree ")]

    def test_a_tag_is_built_from_itself_and_attached_to_its_release(self):
        self.tag("v0.3.0")
        self.commit("0.3.0", "after the tag")
        r = self.run_script("v0.3.0", release={"assets": []})
        self.assertEqual(r.returncode, 0, r.stdout)
        [build] = self.builds()
        self.assertEqual(build["mark"], "tagged")
        self.assertEqual(build["args"][:3], ["apps/desktop", "--universal", "--locked"])
        # Resolved: on macOS the temp folder is /var, a link to /private/var.
        target = self.target.resolve()
        self.assertEqual(build["target"], str(target))
        self.assertEqual(build["min_os"], "11.0")
        zip_path = target / "release-app" / "sleipnir-0.3.0-macos-universal.zip"
        self.assertTrue(zip_path.is_file())
        self.assertEqual(self.uploads(), [["release", "upload", "v0.3.0", str(zip_path)]])
        self.assertEqual(len(self.worktrees()), 1, "the build's worktree is removed")

    def test_a_dry_run_builds_main_and_uploads_nothing(self):
        self.commit("0.3.0", "on main")
        r = self.run_script("--dry-run")
        self.assertEqual(r.returncode, 0, r.stdout)
        [build] = self.builds()
        self.assertEqual(build["mark"], "on main")
        self.assertTrue((self.target / "release-app" / "sleipnir-0.3.0-macos-universal.zip").is_file())
        self.assertEqual([c for c in self.calls() if "gh" in c], [])
        self.assertEqual(len(self.worktrees()), 1)

    def test_the_target_dir_defaults_to_the_main_checkout_s(self):
        del self.env["CARGO_TARGET_DIR"]
        r = self.run_script("--dry-run")
        self.assertEqual(r.returncode, 0, r.stdout)
        [build] = self.builds()
        self.assertEqual(Path(build["target"]).resolve(), (self.repo / "target").resolve())

    def test_a_tag_that_is_not_the_workspace_version_is_refused_before_building(self):
        self.tag("v0.4.0")
        r = self.run_script("v0.4.0", release={"assets": []})
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("0.3.0", r.stdout)
        self.assertEqual(self.builds(), [])

    def test_a_tag_off_main_is_refused_before_building(self):
        self.git(self.repo, "checkout", "--quiet", "-b", "side")
        self.commit("0.3.0", "side", push=False)
        self.tag("v0.3.0")
        r = self.run_script("v0.3.0", release={"assets": []})
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("not on main", r.stdout)
        self.assertEqual(self.builds(), [])

    def test_a_release_not_published_yet_is_refused_before_building(self):
        self.tag("v0.3.0")
        r = self.run_script("v0.3.0")
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("release workflow", r.stdout)
        self.assertEqual(self.builds(), [])

    def test_an_app_already_attached_is_never_replaced(self):
        self.tag("v0.3.0")
        r = self.run_script("v0.3.0", release={"assets": [{"name": "sleipnir-0.3.0-macos-universal.zip"}]})
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("already", r.stdout)
        self.assertEqual(self.builds(), [])
        self.assertEqual(self.uploads(), [])

    def test_a_failed_build_uploads_nothing_and_cleans_up(self):
        self.tag("v0.3.0")
        self.env["STUB_BUNDLE_FAIL"] = "1"
        r = self.run_script("v0.3.0", release={"assets": []})
        self.assertNotEqual(r.returncode, 0)
        self.assertEqual(len(self.builds()), 1)
        self.assertEqual(self.uploads(), [])
        self.assertEqual(len(self.worktrees()), 1)

    def test_a_stale_zip_from_an_earlier_run_is_not_uploaded(self):
        self.tag("v0.3.0")
        out = self.target / "release-app"
        out.mkdir(parents=True)
        (out / "sleipnir-0.3.0-macos-universal.zip").write_text("old")
        self.env["STUB_BUNDLE_FAIL"] = "1"
        self.run_script("v0.3.0", release={"assets": []})
        self.assertFalse((out / "sleipnir-0.3.0-macos-universal.zip").exists())
        self.assertEqual(self.uploads(), [])

    def test_something_other_than_a_tag_is_refused(self):
        r = self.run_script("main")
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("vX.Y.Z", r.stdout)
        self.assertEqual(self.calls(), [])


if __name__ == "__main__":
    unittest.main()
