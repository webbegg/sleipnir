#!/usr/bin/env python3
"""Makes an app from templates/app and builds it against this checkout.

    scripts/try-template.py [folder]

Renders the template with cargo-generate into `<folder>/sleipnir-demo`
(default folder: `sleipnir-try-template` in the system temp folder, outside
the checkout as a fresh repo is; its build goes to `<folder>/target` unless
`CARGO_TARGET_DIR` says otherwise, so a second run isn't a cold one), points its Sleipnir dependencies at
this checkout's crates instead of the release tag (the code on a branch is
what must build; the tag is checked by scripts/check-template.py), then runs
`cargo fmt --check`, `cargo clippy --all-targets -D warnings` and `cargo test`
in it, and on macOS its `scripts/bundle-macos.py --profile dev`. Exits with the first failing step's status. The CI `template` job runs
it.

Needs cargo-generate (`cargo install cargo-generate --locked`).
Python 3.9, standard library only.
"""

import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

NAME = "sleipnir-demo"
TITLE = "Sleipnir Demo"
MARKER = ".sleipnir-try-template"
URL = "https://github.com/webbegg/sleipnir"
ENTRY = re.compile(r'^(\s*)([A-Za-z0-9_-]+)(\s*=\s*\{\s*)git\s*=\s*"' + re.escape(URL) + r'(?:\.git)?"\s*,\s*tag\s*=\s*"[^"]*"(.*)$')


def toml_string(text):
    return '"' + text.replace("\\", "\\\\").replace('"', '\\"') + '"'


def point_at(text, root):
    """`text` (a Cargo.toml) with each `name = { git = URL, tag = ".." ... }`
    entry turned into `name = { path = "<root>/crates/<name>" ... }`, and how
    many were. A `package = ..` rename is refused: the folder is the name."""
    out = []
    count = 0
    for line in text.splitlines(keepends=True):
        body = line.rstrip("\n")
        m = ENTRY.match(body)
        if m and not re.search(r"\bpackage\s*=", body.split("#", 1)[0]):
            indent, name, eq, rest = m.groups()
            out.append("%s%s%spath = %s%s%s" % (indent, name, eq, toml_string(str(root / "crates" / name)), rest, line[len(body) :]))
            count += 1
        elif URL in body and not body.lstrip().startswith("#"):
            sys.exit("try-template: can't point this entry at the checkout: %s" % body.strip())
        else:
            out.append(line)
    return "".join(out), count


def bundle_command(python, app):
    """The template's bundler on the debug build, writing into `<app>/bundle`: the
    app folder is made afresh each run, while the target dir may be restored from
    CI's cache with a partial `.app` left in `<target>/bundle` that the bundler
    refuses to replace."""
    return [python, "scripts/bundle-macos.py", "--profile", "dev", "--out", str(app / "bundle")]


def run(cmd, cwd, env=None):
    print("==> " + " ".join(cmd), flush=True)
    status = subprocess.run(cmd, cwd=cwd, env=env).returncode
    if status:
        print("try-template: `%s` failed (exit %d)" % (" ".join(cmd), status))
        sys.exit(status)


def main(argv):
    root = Path(__file__).resolve().parent.parent
    folder = Path(argv[1]).resolve() if len(argv) > 1 else Path(tempfile.gettempdir()).resolve() / "sleipnir-try-template"
    app = folder / NAME
    folder.mkdir(parents=True, exist_ok=True)
    # In a shared temp folder, one someone else made could be changed under us.
    if hasattr(os, "getuid") and folder.stat().st_uid != os.getuid():
        sys.exit("try-template: %s belongs to another user; pick another folder" % folder)
    # Only ever removes a folder this script made.
    if app.exists():
        if not (app / MARKER).exists():
            sys.exit(
                "try-template: %s exists without my marker (not mine, or an earlier run failed while "
                "rendering); remove it or pick another folder" % app
            )
        shutil.rmtree(app)

    workspace = (root / "Cargo.toml").read_bytes()
    # --no-workspace: inside a workspace, cargo-generate would add the app to
    # its members (rewriting that Cargo.toml). --no-fmt: fmt --check below sees
    # the template as written.
    run(
        [
            "cargo", "generate", "--path", str(root / "templates" / "app"),
            "--name", NAME, "--define", "title=" + TITLE,
            "--destination", str(folder), "--vcs", "none", "--silent",
            "--no-workspace", "--no-fmt",
        ],
        folder,
    )
    if (root / "Cargo.toml").read_bytes() != workspace:
        sys.exit("try-template: cargo-generate changed %s; restore it (git checkout -- Cargo.toml)" % (root / "Cargo.toml"))
    (app / MARKER).write_text("made by scripts/try-template.py\n")
    manifest = app / "Cargo.toml"
    text, count = point_at(manifest.read_text(encoding="utf-8"), root)
    if count == 0:
        sys.exit("try-template: no Sleipnir dependency to point at the checkout in %s" % manifest)
    manifest.write_text(text, encoding="utf-8")
    print("try-template: %s, %d Sleipnir entries on %s" % (app, count, root), flush=True)

    env = dict(os.environ)
    env.setdefault("CARGO_TARGET_DIR", str(folder / "target"))
    run(["cargo", "fmt", "--check"], app, env)
    run(["cargo", "clippy", "--all-targets", "--", "-D", "warnings"], app, env)
    run(["cargo", "test"], app, env)
    # The template's bundler, on the debug build `cargo test` made.
    if sys.platform == "darwin":
        run(bundle_command(sys.executable, app), app, env)
    print("try-template: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
