#!/usr/bin/env python3
"""Builds the desktop app for a release on this Mac and attaches it.

    scripts/release-app.py --dry-run [REF]
    scripts/release-app.py [--repo OWNER/NAME] vX.Y.Z

`--dry-run` builds REF (default origin/main, after fetching main) and uploads
nothing; it prints the commit it built, the one to tag. Run it before tagging
to check the universal build.

With a tag: fetches it and main from origin; checks the tag is on main and is
the workspace version, and that its GitHub release (a draft made by
.github/workflows/release.yml) exists. Then builds the tag,
attaches `<id>-X.Y.Z-macos-universal.zip` (`id` from apps/desktop's
sleipnir.json) with `gh release upload`, to origin's GitHub repo or --repo's,
and publishes the draft, so a release is never out without its app. An app
already attached is never replaced: a draft that has it (the upload went
through, publishing did not) is only published, and a published release that
has it is refused. One an upload left unfinished is refused, never published,
until it is deleted. A release already published without the app gets it and
stays published.

Either way the build runs in a temporary worktree at that commit, with its
own `scripts/bundle-macos.py apps/desktop --universal --locked`, removed
afterwards. CARGO_TARGET_DIR defaults to `target/release-app` in the main
checkout (a target dir of its own, kept between runs, so later builds are
quicker); the app and zip are left in its `bundle/`. MACOSX_DEPLOYMENT_TARGET
defaults to 11.0.

Needs macOS, both Rust targets (`rustup target add aarch64-apple-darwin
x86_64-apple-darwin`) and, to upload, `gh` logged in with write access to the
repo. The release steps are in CONTRIBUTING.md.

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
GITHUB = re.compile(r"^(?:https://github\.com/|git@github\.com:|ssh://git@github\.com/)([\w.-]+/[\w.-]+?)(?:\.git)?/?$")
APP = "apps/desktop"
DEFAULT_MIN_OS = "11.0"
MAIN = "+refs/heads/main:refs/remotes/origin/main"


def zip_name(app_id, version):
    """The zip bundle-macos.py makes with --universal."""
    return "%s-%s-macos-universal.zip" % (app_id, version)


def asset_state(view, name):
    """The state of the asset `name` in `gh release view --json assets` output:
    None when there is none, "uploaded" when it is whole, else what an upload
    cut short left ("" when gh gave none)."""
    for a in json.loads(view).get("assets") or []:
        if a.get("name") == name:
            return a.get("state") or ""
    return None


def is_draft(view):
    """Whether `gh release view --json isDraft` output is a draft; None when it
    doesn't say."""
    draft = json.loads(view).get("isDraft")
    return draft if isinstance(draft, bool) else None


def github_repo(url):
    """`owner/name` of a GitHub remote URL, or None."""
    m = GITHUB.match(url.strip())
    return m.group(1) if m else None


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


def gh(*args, capture=False):
    """Runs gh; a missing gh is said plainly."""
    try:
        return subprocess.run(
            ["gh"] + list(args),
            cwd=str(ROOT),
            stdout=subprocess.PIPE if capture else None,
            stderr=subprocess.PIPE if capture else None,
            universal_newlines=True,
        )
    except OSError as e:
        fail("cannot run gh, the GitHub CLI (https://cli.github.com): %s" % e)


def target_dir():
    """CARGO_TARGET_DIR, else the main checkout's target/release-app (also from a
    worktree): a target dir of its own, as two source trees must not share one."""
    env = os.environ.get("CARGO_TARGET_DIR")
    if env:
        return Path(env).resolve()
    return Path(git("rev-parse", "--path-format=absolute", "--git-common-dir")).parent / "target" / "release-app"


def on_main(commit):
    done = subprocess.run(
        ["git", "-C", str(ROOT), "merge-base", "--is-ancestor", commit, "origin/main"],
        stderr=subprocess.PIPE,
        universal_newlines=True,
    )
    if done.returncode > 1:
        fail("git merge-base: %s" % done.stderr.strip())
    return done.returncode == 0


def release_assets(tag, repo):
    done = gh("release", "view", tag, "--json", "assets,isDraft", "-R", repo, capture=True)
    if done.returncode != 0:
        fail(
            "no GitHub release %s in %s to attach to (%s): push the tag and let the release workflow make it"
            % (tag, repo, done.stderr.strip() or "gh failed")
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


def publish(tag, repo):
    """Publishes the draft release `tag`."""
    print("==> gh release edit %s --draft=false -R %s" % (tag, repo), flush=True)
    if gh("release", "edit", tag, "--draft=false", "-R", repo).returncode != 0:
        fail(
            "publishing failed: %s is still a draft, with its app. Run `scripts/release-app.py %s` again "
            "to publish it (nothing is built again), or `gh release edit %s --draft=false -R %s`" % (tag, tag, tag, repo)
        )
    print("release-app: published %s" % tag)


def main(argv):
    parser = argparse.ArgumentParser(description="Build the desktop app for a release and attach it.")
    parser.add_argument("ref", nargs="?", help="the release tag vX.Y.Z; with --dry-run, any ref (default origin/main)")
    parser.add_argument("--dry-run", action="store_true", help="build, upload nothing")
    parser.add_argument("--repo", help="the GitHub repo OWNER/NAME to upload to (default: origin's)")
    args = parser.parse_args(argv)

    repo = None
    if args.dry_run:
        tag = None
        git("fetch", "--quiet", "--no-tags", "origin", MAIN)
        commit = git("rev-parse", "--verify", (args.ref or "origin/main") + "^{commit}")
    else:
        tag = args.ref or ""
        if not TAG.match(tag):
            fail("give the release tag, vX.Y.Z (or --dry-run [REF] to build without uploading)")
        repo = args.repo or github_repo(git("remote", "get-url", "origin"))
        if not repo:
            fail("origin isn't a GitHub repo; name the one to upload to with --repo OWNER/NAME")
        git("fetch", "--quiet", "--no-tags", "origin", MAIN, "refs/tags/%s:refs/tags/%s" % (tag, tag))
        commit = git("rev-parse", "--verify", tag + "^{commit}")
        if not on_main(commit):
            fail("%s (%s) is not on main" % (tag, commit[:12]))

    version = workspace_version(git("show", commit + ":Cargo.toml"))
    if not version:
        fail("%s's Cargo.toml has no [workspace.package] version" % commit[:12])
    if tag and "v" + version != tag:
        fail("%s is not the workspace version, %s" % (tag, version))
    try:
        app_id = json.loads(git("show", "%s:%s/sleipnir.json" % (commit, APP)))["id"]
    except (ValueError, KeyError, TypeError):
        fail("%s's %s/sleipnir.json has no id" % (commit[:12], APP))
    name = zip_name(app_id, version)
    draft = False
    if tag:
        view = release_assets(tag, repo)
        draft = is_draft(view)
        if draft is None:
            fail("gh did not say whether %s is a draft (no isDraft); is gh up to date?" % tag)
        state = asset_state(view, name)
        if state is not None and state != "uploaded":
            fail(
                "%s has an unfinished %s (%s), from an upload cut short. Remove it "
                "(`gh release delete-asset %s %s -R %s`), then run this again"
                % (tag, name, state or "no state", tag, name, repo)
            )
        if state == "uploaded":
            if not draft:
                fail("%s already has %s; a release's app is never replaced" % (tag, name))
            print("release-app: %s already has %s; publishing it" % (tag, name), flush=True)
            publish(tag, repo)
            return 0

    target = target_dir()
    out = target / "bundle"
    out.mkdir(parents=True, exist_ok=True)
    zip_path = out / name
    if zip_path.exists() or zip_path.is_symlink():
        zip_path.unlink()
    build(commit, target, out)
    if not zip_path.is_file():
        fail("the build made no %s" % zip_path)

    if tag:
        print("==> gh release upload %s %s -R %s" % (tag, zip_path, repo), flush=True)
        if gh("release", "upload", tag, str(zip_path), "-R", repo).returncode != 0:
            fail(
                "the upload failed. If `gh release view %s -R %s` lists a partial %s, remove it "
                "(`gh release delete-asset %s %s -R %s`), then run this again" % (tag, repo, name, tag, name, repo)
            )
        print("release-app: attached %s to %s" % (name, tag), flush=True)
        if draft:
            publish(tag, repo)
    else:
        print("release-app: %s, built from %s (dry run, nothing uploaded)" % (zip_path, commit))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
