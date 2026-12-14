#!/usr/bin/env python3
"""Builds the desktop app for a release on this Mac and attaches it.

    scripts/release-app.py vX.Y.Z
    scripts/release-app.py --dry-run [REF]

With a tag: fetches it and main from origin; checks the tag is on main and is
the workspace version, and that its GitHub release (published by
.github/workflows/release.yml) exists without the app yet. Then builds the tag
in a temporary worktree with its own `scripts/bundle-macos.py apps/desktop
--universal --locked`, and attaches `sleipnir-X.Y.Z-macos-universal.zip` with
`gh release upload`. An app already attached is never replaced.

`--dry-run` builds REF (default origin/main, after a fetch) the same way and
uploads nothing: run it before tagging to check the universal build.

Needs macOS, both Rust targets (`rustup target add aarch64-apple-darwin
x86_64-apple-darwin`) and, to upload, `gh` logged in. CARGO_TARGET_DIR
defaults to the main checkout's `target/`, so builds reuse its cache; the zip
and app stay in `<target>/release-app/`. MACOSX_DEPLOYMENT_TARGET defaults to
11.0. The release steps are in CONTRIBUTING.md.

Python 3.9, standard library only.
"""

import argparse
import importlib.util
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TAG = re.compile(r"^v(\d+\.\d+\.\d+)$")
APP = "apps/desktop"
DEFAULT_MIN_OS = "11.0"


def zip_name(version):
    """The zip bundle-macos.py makes of the desktop app (its `id` is sleipnir)."""
    return "sleipnir-%s-macos-universal.zip" % version


def has_asset(view, name):
    """Whether `gh release view --json assets` output lists `name`."""
    return any(a.get("name") == name for a in json.loads(view).get("assets") or [])


def workspace_version(cargo):
    """release-notes.py's reading of `[workspace.package]` `version`."""
    spec = importlib.util.spec_from_file_location("release_notes", ROOT / "scripts" / "release-notes.py")
    notes = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(notes)
    return notes.workspace_version(cargo)


def fail(why):
    print("release-app: " + why, file=sys.stderr, flush=True)
    sys.exit(1)


def git(*args):
    done = subprocess.run(
        ["git", "-C", str(ROOT)] + list(args), stdout=subprocess.PIPE, stderr=subprocess.PIPE, universal_newlines=True
    )
    if done.returncode != 0:
        fail("git %s: %s" % (" ".join(args), done.stderr.strip()))
    return done.stdout.strip()


def target_dir():
    """CARGO_TARGET_DIR, else the main checkout's target/ (also from a worktree)."""
    env = os.environ.get("CARGO_TARGET_DIR")
    if env:
        return Path(env).resolve()
    return Path(git("rev-parse", "--path-format=absolute", "--git-common-dir")).parent / "target"


def release_assets(tag):
    done = subprocess.run(
        ["gh", "release", "view", tag, "--json", "assets"],
        cwd=str(ROOT),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        universal_newlines=True,
    )
    if done.returncode != 0:
        fail(
            "no GitHub release %s to attach to (%s): push the tag and let the release workflow publish it"
            % (tag, done.stderr.strip() or "gh failed")
        )
    return done.stdout


def build(commit, target, out):
    """Bundles `commit` in a temporary worktree, removed afterwards."""
    work = Path(tempfile.mkdtemp(prefix="sleipnir-release-app-"))
    tree = work / "src"
    try:
        git("worktree", "add", "--quiet", "--detach", str(tree), commit)
        env = dict(os.environ, CARGO_TARGET_DIR=str(target))
        env["MACOSX_DEPLOYMENT_TARGET"] = os.environ.get("MACOSX_DEPLOYMENT_TARGET") or DEFAULT_MIN_OS
        cmd = [sys.executable, str(tree / "scripts" / "bundle-macos.py"), APP, "--universal", "--locked", "--out", str(out)]
        print("==> " + " ".join(cmd), flush=True)
        done = subprocess.run(cmd, cwd=str(tree), env=env)
        if done.returncode != 0:
            fail("the build failed (exit %d)" % done.returncode)
    finally:
        if tree.exists():
            subprocess.run(["git", "-C", str(ROOT), "worktree", "remove", "--force", str(tree)])
        shutil.rmtree(str(work), ignore_errors=True)


def main(argv):
    parser = argparse.ArgumentParser(description="Build the desktop app for a release and attach it.")
    parser.add_argument("ref", nargs="?", help="the release tag vX.Y.Z; with --dry-run, any ref (default origin/main)")
    parser.add_argument("--dry-run", action="store_true", help="build, upload nothing")
    args = parser.parse_args(argv)

    if args.dry_run:
        tag = None
        git("fetch", "--quiet", "origin")
        commit = git("rev-parse", "--verify", (args.ref or "origin/main") + "^{commit}")
    else:
        tag = args.ref or ""
        if not TAG.match(tag):
            fail("give the release tag, vX.Y.Z (or --dry-run [REF] to build without uploading)")
        git("fetch", "--quiet", "origin", "main", "refs/tags/%s:refs/tags/%s" % (tag, tag))
        commit = git("rev-parse", "--verify", tag + "^{commit}")
        on_main = subprocess.run(["git", "-C", str(ROOT), "merge-base", "--is-ancestor", commit, "origin/main"])
        if on_main.returncode != 0:
            fail("%s (%s) is not on main" % (tag, commit[:12]))

    version = workspace_version(git("show", commit + ":Cargo.toml"))
    if not version:
        fail("%s's Cargo.toml has no [workspace.package] version" % commit[:12])
    if tag and "v" + version != tag:
        fail("%s is not the workspace version, %s" % (tag, version))
    name = zip_name(version)
    if tag and has_asset(release_assets(tag), name):
        fail("%s already has %s; a release's app is never replaced" % (tag, name))

    target = target_dir()
    out = target / "release-app"
    out.mkdir(parents=True, exist_ok=True)
    zip_path = out / name
    if zip_path.exists() or zip_path.is_symlink():
        zip_path.unlink()
    build(commit, target, out)
    if not zip_path.is_file():
        fail("the build made no %s" % zip_path)

    if tag:
        print("==> gh release upload %s %s" % (tag, zip_path), flush=True)
        if subprocess.run(["gh", "release", "upload", tag, str(zip_path)], cwd=str(ROOT)).returncode != 0:
            fail("the upload failed; run this again to retry")
        print("release-app: attached %s to %s" % (name, tag))
    else:
        print("release-app: %s (dry run of %s, nothing uploaded)" % (zip_path, commit[:12]))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
