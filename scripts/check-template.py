#!/usr/bin/env python3
"""The app template in step with the repo.

    scripts/check-template.py [root]

An app made from `templates/app` builds against a Sleipnir tag, so it needs what
that tag's workspace builds with: the same Rune rev, the same Rune
`[patch.crates-io]` forks (cargo takes patches only from the top-level
project, never from a dependency), the same toolchain, and a tag naming the
workspace version. Fails (exit 16, naming each difference) unless
`templates/app/Cargo.toml.liquid` (cargo-generate writes it as `Cargo.toml`):

- puts every `https://github.com/anomalyco/rune` entry on the root's rev,
- patches exactly the crates the root `[patch.crates-io]` patches from Rune,
- has every `https://github.com/webbegg/sleipnir` entry on `tag = "vX.Y.Z"`,
  the root `[workspace.package]` version,

and its `rust-toolchain.toml`, `rustfmt.toml` and `scripts/bundle-macos.py` are
the root's, byte for byte,
and every Sleipnir tag the docs name (`--tag vX.Y.Z`, `tag = "vX.Y.Z"` in
README.md, docs/use-sleipnir.md and the template's cargo-generate.toml) is it.

It also fails on any `Cargo.toml` in the repo holding a cargo-generate
placeholder (`{{`): Cargo reads every manifest in a git dependency's checkout,
so every app on the tag would print an error for it. A template's manifest is
`Cargo.toml.liquid`. `target/` and dot folders aren't searched.
`scripts/try-template.py` builds it; how to use it is in docs/use-sleipnir.md.

Python 3.9, standard library only (Cargo.toml is parsed by lines; entries are
one-line inline tables).
"""

import os
import re
import sys
from pathlib import Path

FAIL_EXIT = 16
RUNE = "https://github.com/anomalyco/rune"
SLEIPNIR = "https://github.com/webbegg/sleipnir"
SAME_FILES = ("rust-toolchain.toml", "rustfmt.toml", "scripts/bundle-macos.py")
APP_MANIFEST = "templates/app/Cargo.toml.liquid"
NOT_SEARCHED = {"target"}
DOCS = ("README.md", "docs/use-sleipnir.md", "templates/app/cargo-generate.toml")
DOC_TAG = re.compile(r'(?:--tag\s+|\btag\s*=\s*")(v\d+\.\d+\.\d+)')

HEADER = re.compile(r"^\s*\[([^\]]+)\]\s*(#.*)?$")
VERSION = re.compile(r'^\s*version\s*=\s*"([^"]+)"')


def entries(text, url):
    """(section, name, line) for each one-line inline table whose `git` is `url`."""
    entry = re.compile(r'^\s*([A-Za-z0-9_.-]+)\s*=\s*\{.*\bgit\s*=\s*"' + re.escape(url) + r'(?:\.git)?"')
    section = ""
    found = []
    for line in text.splitlines():
        header = HEADER.match(line)
        if header:
            section = header.group(1).strip()
            continue
        m = entry.match(line)
        if m:
            found.append((section, m.group(1), line))
    return found


def unreadable(text, url):
    """Line numbers naming `url` outside a comment that `entries` can't read (a
    `[dependencies.x]` table, `rev` before `git`): an error, so the check never
    passes over an entry it skipped."""
    entry = re.compile(r'^\s*[A-Za-z0-9_.-]+\s*=\s*\{.*\bgit\s*=\s*"' + re.escape(url) + r'(?:\.git)?"')
    return [n for n, line in enumerate(text.splitlines(), 1) if url in line.split("#", 1)[0] and not entry.match(line)]


def field(line, name):
    """The string value of `name = "..."` in an inline table line, or None."""
    m = re.search(r"\b" + name + r'\s*=\s*"([^"]*)"', line)
    return m.group(1) if m else None


def placeholder_manifests(root):
    """Each `Cargo.toml` under `root` holding `{{`, relative and sorted, leaving
    out `target/` and dot folders."""
    found = []
    for folder, dirs, files in os.walk(root):
        dirs[:] = [d for d in dirs if not d.startswith(".") and d not in NOT_SEARCHED]
        if "Cargo.toml" in files:
            path = Path(folder) / "Cargo.toml"
            if "{{" in path.read_text(encoding="utf-8", errors="replace"):
                found.append(path.relative_to(root).as_posix())
    return sorted(found)


def workspace_version(text):
    section = ""
    for line in text.splitlines():
        header = HEADER.match(line)
        if header:
            section = header.group(1).strip()
        elif section == "workspace.package":
            m = VERSION.match(line.split("#", 1)[0])
            if m:
                return m.group(1)
    return None


def main(argv):
    root = Path(argv[1]) if len(argv) > 1 else Path(__file__).resolve().parent.parent
    app = root / "templates" / "app"
    errors = []
    root_toml = (root / "Cargo.toml").read_text(encoding="utf-8")
    manifest = root / APP_MANIFEST
    if not manifest.exists():
        errors.append("%s: missing (the template's manifest, which cargo-generate writes as Cargo.toml)" % APP_MANIFEST)
    app_toml = manifest.read_text(encoding="utf-8") if manifest.exists() else ""

    for path in placeholder_manifests(root):
        errors.append(
            "%s: a cargo-generate placeholder in a Cargo.toml. Cargo reads every manifest in a git "
            "dependency, so each app on Sleipnir's tag would print an error for it; name it Cargo.toml.liquid" % path
        )

    for url in (RUNE, SLEIPNIR):
        for n in unreadable(app_toml, url):
            errors.append(
                '%s:%d: can\'t read this entry; write it on one line as `name = { git = "%s", ... }`' % (APP_MANIFEST, n, url)
            )

    root_rune = entries(root_toml, RUNE)
    revs = {field(line, "rev") for _, _, line in root_rune} - {None}
    pin = revs.pop() if len(revs) == 1 else None
    if pin is None:
        errors.append("Cargo.toml: no single Rune rev to compare with (run scripts/check-rune-pin.py)")

    app_rune = entries(app_toml, RUNE)
    for _, name, line in app_rune:
        rev = field(line, "rev")
        if pin and rev != pin:
            errors.append("%s: %s is on rev %s, the repo on %s" % (APP_MANIFEST, name, rev, pin))

    patched = {name for section, name, _ in root_rune if section == "patch.crates-io"}
    app_patched = {name for section, name, _ in app_rune if section == "patch.crates-io"}
    for name in sorted(patched - app_patched):
        errors.append("%s: [patch.crates-io] lacks %s, which the repo patches from Rune" % (APP_MANIFEST, name))
    for name in sorted(app_patched - patched):
        errors.append("%s: [patch.crates-io] patches %s, which the repo doesn't" % (APP_MANIFEST, name))

    version = workspace_version(root_toml)
    tag = "v%s" % version if version else None
    if tag is None:
        errors.append("Cargo.toml: no [workspace.package] version")
    sleipnir = entries(app_toml, SLEIPNIR)
    if not sleipnir and app_toml:
        errors.append("%s: no dependency on %s" % (APP_MANIFEST, SLEIPNIR))
    for _, name, line in sleipnir:
        got = field(line, "tag")
        if tag and got != tag:
            shown = '"%s"' % got if got is not None else "None"
            errors.append('%s: %s is on tag %s, not "%s"' % (APP_MANIFEST, name, shown, tag))

    for doc in DOCS:
        path = root / doc
        if not path.exists():
            continue
        for n, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            if SLEIPNIR not in line:
                continue
            for got in DOC_TAG.findall(line):
                if tag and got != tag:
                    errors.append('%s:%d: names tag "%s", not "%s"' % (doc, n, got, tag))

    for name in SAME_FILES:
        mine, theirs = app / name, root / name
        if not mine.exists() or mine.read_bytes() != theirs.read_bytes():
            errors.append("templates/app/%s: differs from the repo's %s; copy it" % (name, name))

    for error in errors:
        print("error: " + error)
    if errors:
        print("The template builds against a tag: keep it on that tag's Rune, patches and toolchain.")
        return FAIL_EXIT
    print("template: on %s, Rune %s, %d patches, toolchain, rustfmt and bundler agree" % (tag, pin[:12], len(patched)))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
