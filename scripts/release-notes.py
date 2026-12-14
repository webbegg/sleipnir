#!/usr/bin/env python3
"""A release's notes, from CHANGELOG.md.

    scripts/release-notes.py <tag> [root]

Prints the body of the `## [X.Y.Z] - YYYY-MM-DD` section of CHANGELOG.md for the
tag `vX.Y.Z`, without its heading, for `.github/workflows/release.yml` to
publish, with wrapped lines joined (a release shows each newline as a break).
Fails (exit 1, saying why) unless the tag is `v` and three numbers, it
names the root `Cargo.toml`'s `[workspace.package]` version, and that version has
a dated, non-empty section. The release steps are in CONTRIBUTING.md.

Python 3.9, standard library only (both files are parsed by lines).
"""

import re
import sys
from pathlib import Path

TAG = re.compile(r"^v(\d+\.\d+\.\d+)$")
VERSION = re.compile(r'^version\s*=\s*"([^"]*)"')
# A section ends at the next `## ` heading or at the link definitions at the end.
END = re.compile(r"^(## |\[[^\]]+\]:\s)")
# A line that starts a block of its own rather than continuing the one above:
# a heading, quote, table row, HTML, or list item.
BLOCK = re.compile(r"^\s*(#{1,6}(\s|$)|>|\||<|([-*+]|\d+\.)\s)")
# Blocks nothing may be joined onto.
SHUT = re.compile(r"^\s*(#{1,6}(\s|$)|\||<)")
FENCE = re.compile(r"^\s*(```|~~~)")


class Fences:
    """Whether a line is inside a ``` or ~~~ code fence, line by line."""

    def __init__(self):
        self.open = None

    def step(self, line):
        """True when `line` is a fence's own line or inside one."""
        match = FENCE.match(line)
        if match and self.open is None:
            self.open = match.group(1)
            return True
        if match and match.group(1) == self.open:
            self.open = None
            return True
        return self.open is not None


def unwrap(lines):
    """Joins each wrapped paragraph or list item onto one line. Code (fenced or
    indented), headings, tables, HTML and hard breaks stay as written."""
    out = []
    fences = Fences()
    joinable = False
    for line in lines:
        if fences.step(line) or not line.strip():
            out.append(line)
            joinable = False
        elif BLOCK.match(line):
            out.append(line)
            joinable = not SHUT.match(line)
        elif joinable and not out[-1].endswith(("  ", "\\")):
            out[-1] = out[-1].rstrip() + " " + line.strip()
        else:
            out.append(line)
            # A line indented four spaces after a break is code, not text.
            joinable = not line.startswith(("    ", "\t")) or joinable
    return out


def workspace_version(cargo):
    """`[workspace.package]`'s `version`, or None."""
    table = None
    for line in cargo.splitlines():
        stripped = line.split("#", 1)[0].strip()
        if stripped.startswith("["):
            table = stripped
            continue
        match = VERSION.match(stripped)
        if table == "[workspace.package]" and match:
            return match.group(1)
    return None


def section(changelog, version):
    """The section's body lines, or None when there is no dated heading for it."""
    heading = re.compile(r"^## \[" + re.escape(version) + r"\] - \d{4}-\d{2}-\d{2}\s*$")
    lines = changelog.splitlines()
    for n, line in enumerate(lines):
        if heading.match(line):
            body = []
            fences = Fences()
            for rest in lines[n + 1 :]:
                if not fences.step(rest) and END.match(rest):
                    break
                body.append(rest)
            return body
    return None


def notes(tag, root):
    """(text, None) or (None, why)."""
    match = TAG.match(tag)
    if not match:
        return None, f"{tag!r} is not a release tag: it must be vX.Y.Z"
    version = match.group(1)
    try:
        cargo = (root / "Cargo.toml").read_text()
    except OSError as e:
        return None, f"cannot read Cargo.toml: {e}"
    have = workspace_version(cargo)
    if have != version:
        return None, (
            f"the tag {tag} is not the workspace version: Cargo.toml's [workspace.package] "
            f"version is {have!r}; bump it, or tag v{have}"
        )
    try:
        changelog = (root / "CHANGELOG.md").read_text()
    except OSError as e:
        return None, f"cannot read CHANGELOG.md: {e}"
    body = section(changelog, version)
    if body is None:
        return None, f"CHANGELOG.md has no '## [{version}] - YYYY-MM-DD' section"
    text = "\n".join(unwrap(body)).strip("\n")
    if not text.strip():
        return None, f"CHANGELOG.md's section for {version} is empty"
    return text + "\n", None


def main(argv):
    if len(argv) not in (2, 3):
        print(__doc__.strip(), file=sys.stderr)
        return 2
    root = Path(argv[2]) if len(argv) == 3 else Path(__file__).resolve().parent.parent
    text, why = notes(argv[1], root)
    if why:
        print(f"release-notes: {why}", file=sys.stderr)
        return 1
    sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
