#!/usr/bin/env python3
"""The app template in step with the repo.

    scripts/check-template.py [root]

An app made from `templates/app` builds against a Sleipnir tag, so it needs what
that tag's workspace builds with: the same Rune rev, the same Rune
`[patch.crates-io]` forks (cargo takes patches only from the top-level
project, never from a dependency), the same toolchain, and a tag naming the
workspace version. Fails (exit 16, naming each difference) unless
`templates/app/Cargo.toml`:

- puts every `https://github.com/anomalyco/rune` entry on the root's rev,
- patches exactly the crates the root `[patch.crates-io]` patches from Rune,
- has every `https://github.com/webbegg/sleipnir` entry on `tag = "vX.Y.Z"`,
  the root `[workspace.package]` version,

and its `rust-toolchain.toml`, `rustfmt.toml` and `scripts/bundle-macos.py` are
the root's, byte for byte,
and every Sleipnir tag the docs name (`--tag vX.Y.Z`, `tag = "vX.Y.Z"` in
README.md, docs/use-sleipnir.md and the template's cargo-generate.toml) is it.
`scripts/try-template.py` builds it; how to use it is in docs/use-sleipnir.md.

Python 3.9, standard library only (Cargo.toml is parsed by lines; entries are
one-line inline tables).
"""

import re
import sys
from pathlib import Path

FAIL_EXIT = 16
RUNE = "https://github.com/anomalyco/rune"
SLEIPNIR = "https://github.com/webbegg/sleipnir"
SAME_FILES = ("rust-toolchain.toml", "rustfmt.toml", "scripts/bundle-macos.py")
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
    app_toml = (app / "Cargo.toml").read_text(encoding="utf-8")

    for url in (RUNE, SLEIPNIR):
        for n in unreadable(app_toml, url):
            errors.append(
                'templates/app/Cargo.toml:%d: can\'t read this entry; write it on one line as `name = { git = "%s", ... }`' % (n, url)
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
            errors.append("templates/app/Cargo.toml: %s is on rev %s, the repo on %s" % (name, rev, pin))

    patched = {name for section, name, _ in root_rune if section == "patch.crates-io"}
    app_patched = {name for section, name, _ in app_rune if section == "patch.crates-io"}
    for name in sorted(patched - app_patched):
        errors.append("templates/app/Cargo.toml: [patch.crates-io] lacks %s, which the repo patches from Rune" % name)
    for name in sorted(app_patched - patched):
        errors.append("templates/app/Cargo.toml: [patch.crates-io] patches %s, which the repo doesn't" % name)

    version = workspace_version(root_toml)
    tag = "v%s" % version if version else None
    if tag is None:
        errors.append("Cargo.toml: no [workspace.package] version")
    sleipnir = entries(app_toml, SLEIPNIR)
    if not sleipnir:
        errors.append("templates/app/Cargo.toml: no dependency on %s" % SLEIPNIR)
    for _, name, line in sleipnir:
        got = field(line, "tag")
        if tag and got != tag:
            shown = '"%s"' % got if got is not None else "None"
            errors.append('templates/app/Cargo.toml: %s is on tag %s, not "%s"' % (name, shown, tag))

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
