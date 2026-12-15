#!/usr/bin/env python3
"""A Sleipnir app as a macOS .app, signed ad hoc and zipped.

    python3 scripts/bundle-macos.py [APP_DIR] [--profile P] [--bin B]
                                    [--universal] [--locked] [--out DIR]

APP_DIR (default: the current folder) holds the app's Cargo.toml and
sleipnir.json. Builds its binary (`cargo build --profile release`; with
`--universal`, for Apple silicon and Intel, merged with lipo), then writes
`<name>.app` and `<id>-<version>-macos-<arch>.zip` into DIR (default:
`<cargo target dir>/bundle`) and prints their paths.

- The app's name and `id` come from sleipnir.json; the executable, version and
  bundle identifier from Cargo: the package's binary (`--bin` when it has
  several), its version, and `[package.metadata.sleipnir] bundle-id`, a
  reverse-DNS name its maker owns (`com.example.my-app`).
- `LSMinimumSystemVersion` is `MACOSX_DEPLOYMENT_TARGET` (also what rustc
  builds for), else 11.0.
- The signature is ad hoc (`codesign --sign -`): the bundle is sealed, but not
  by a known developer, so Gatekeeper asks before a downloaded copy first opens
  (docs/use-sleipnir.md, "Ship it as a .app").

The same file is in Sleipnir's repo and in every app made from its template
(scripts/check-template.py keeps them equal). Python 3.9, standard library
only; codesign, ditto and lipo are macOS's.
"""

import argparse
import json
import os
import platform
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
from collections import namedtuple
from pathlib import Path

TARGETS = ("aarch64-apple-darwin", "x86_64-apple-darwin")
DEFAULT_MIN_OS = "11.0"
IDENTIFIER = re.compile(r"^[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+$")

Package = namedtuple("Package", "name version bins bundle_id")


def fail(message):
    sys.exit("bundle-macos: " + message)


def run(cmd, cwd=None):
    print("==> " + " ".join(cmd), flush=True)
    status = subprocess.run(cmd, cwd=cwd).returncode
    if status != 0:
        print("bundle-macos: `%s` failed (exit %d)" % (" ".join(cmd[:2]), status), flush=True)
        sys.exit(status)


def package(meta, manifest):
    """The package in `cargo metadata` output whose manifest is `manifest`."""
    want = Path(manifest).resolve()
    for pkg in meta.get("packages", []):
        if Path(pkg["manifest_path"]).resolve() != want:
            continue
        bins = [t["name"] for t in pkg.get("targets", []) if "bin" in t.get("kind", [])]
        bundle_id = ((pkg.get("metadata") or {}).get("sleipnir") or {}).get("bundle-id")
        if not bundle_id:
            fail(
                "%s has no bundle identifier: add\n\n    [package.metadata.sleipnir]\n"
                '    bundle-id = "com.example.%s"\n\nwith a reverse-DNS name you own' % (manifest, pkg["name"])
            )
        return Package(pkg["name"], pkg["version"], bins, bundle_id)
    fail("cargo metadata lists no package at %s" % manifest)


def pick_bin(bins, wanted):
    if wanted:
        if wanted not in bins:
            fail("no binary %r (it has: %s)" % (wanted, ", ".join(bins) or "none"))
        return wanted
    if len(bins) != 1:
        fail("pick the binary with --bin (it has: %s)" % (", ".join(bins) or "none"))
    return bins[0]


def check_identifier(identifier):
    if not IDENTIFIER.match(identifier or ""):
        fail("bundle-id %r isn't a reverse-DNS name of letters, digits and hyphens (com.example.my-app)" % identifier)


def short_version(version):
    """Up to three integers: all CFBundleVersion and CFBundleShortVersionString take
    (`1.2.3-rc.1` is `1.2.3`)."""
    m = re.match(r"\d+(\.\d+){0,2}", version)
    if not m:
        fail("version %r doesn't start with a number" % version)
    return m.group(0)


def app_of(text):
    """(id, name) from sleipnir.json's text."""
    config = json.loads(text)
    app_id, name = config.get("id"), config.get("name")
    if not app_id or not name:
        fail("sleipnir.json needs an `id` and a `name`")
    if "/" in name or ":" in name or name.startswith("."):
        fail("the app's name %r can't name a folder (no `/`, `:` or leading `.`)" % name)
    return app_id, name


def info_plist(name, identifier, executable, version, min_os):
    return {
        "CFBundleDevelopmentRegion": "en",
        "CFBundleDisplayName": name,
        "CFBundleExecutable": executable,
        "CFBundleIdentifier": identifier,
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleName": name,
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": short_version(version),
        "CFBundleVersion": short_version(version),
        "LSMinimumSystemVersion": min_os,
        "NSHighResolutionCapable": True,
        "NSPrincipalClass": "NSApplication",
    }


def archive_name(app_id, version, arch):
    return "%s-%s-macos-%s.zip" % (app_id, version, arch)


def executable(messages, bin_name):
    """The binary `bin_name` in `cargo build --message-format=json` output: where
    cargo put it, whatever its profile, target or config."""
    found = None
    for line in messages.splitlines():
        try:
            msg = json.loads(line)
        except ValueError:
            continue
        target = msg.get("target") or {}
        if msg.get("reason") == "compiler-artifact" and target.get("name") == bin_name and "bin" in target.get("kind", []):
            found = msg.get("executable") or found
    if not found:
        fail("cargo built no binary %r" % bin_name)
    return Path(found)


def build_one(cmd, bin_name):
    """Runs `cargo build` (its progress and diagnostics on stderr, as usual) and
    returns the binary's path."""
    cmd = cmd + ["--message-format=json-render-diagnostics"]
    print("==> " + " ".join(cmd), flush=True)
    done = subprocess.run(cmd, stdout=subprocess.PIPE, universal_newlines=True)
    if done.returncode != 0:
        print("bundle-macos: `cargo build` failed (exit %d)" % done.returncode, flush=True)
        sys.exit(done.returncode)
    return executable(done.stdout, bin_name)


def host_arch():
    return "arm64" if platform.machine() in ("arm64", "aarch64") else platform.machine()


def holds_no_file(folder):
    """Whether `folder` is folders only, all the way down (no file, no link)."""
    for root, dirs, files in os.walk(str(folder), followlinks=False):
        if files or any(os.path.islink(os.path.join(root, d)) for d in dirs):
            return False
    return True


def assemble(out, name, exe, plist):
    """Writes `<out>/<name>.app` around `exe`, replacing only the same app (its
    bundle identifier), as an earlier run wrote, or an empty skeleton of one (a
    CI cache's cleanup of the target dir leaves its folders)."""
    app = out / (name + ".app")
    info = app / "Contents" / "Info.plist"
    if app.is_dir() and not app.is_symlink() and holds_no_file(app):
        shutil.rmtree(app)
    if app.is_symlink() or (app.exists() and not info.is_file()):
        fail("%s is in the way and isn't an app bundle; move it" % app)
    if app.exists():
        try:
            theirs = plistlib.loads(info.read_bytes()).get("CFBundleIdentifier")
        except Exception:
            theirs = None
        if theirs != plist["CFBundleIdentifier"]:
            fail("%s is another app (%s); move it or pick another --out" % (app, theirs or "no identifier"))
        shutil.rmtree(app)
    macos = app / "Contents" / "MacOS"
    macos.mkdir(parents=True)
    shutil.copy2(exe, macos / plist["CFBundleExecutable"])
    (app / "Contents" / "Info.plist").write_bytes(plistlib.dumps(plist))
    (app / "Contents" / "PkgInfo").write_text("APPL????")
    return app


def main(argv):
    parser = argparse.ArgumentParser(prog="bundle-macos.py", description="A Sleipnir app as a signed, zipped .app.")
    parser.add_argument("app_dir", nargs="?", default=".", help="the folder with Cargo.toml and sleipnir.json")
    parser.add_argument("--profile", default="release", help="cargo profile (default: release)")
    parser.add_argument("--bin", help="the binary, when the package has several")
    parser.add_argument("--universal", action="store_true", help="Apple silicon and Intel in one binary")
    parser.add_argument("--locked", action="store_true", help="pass --locked to cargo")
    parser.add_argument("--out", help="output folder (default: <target dir>/bundle)")
    args = parser.parse_args(argv[1:])

    if sys.platform != "darwin":
        fail("a .app is built on macOS (codesign, ditto and lipo are its)")
    app_dir = Path(args.app_dir).resolve()
    manifest = app_dir / "Cargo.toml"
    config = app_dir / "sleipnir.json"
    for path in (manifest, config):
        if not path.is_file():
            fail("no %s in %s" % (path.name, app_dir))
    app_id, name = app_of(config.read_text(encoding="utf-8"))

    meta = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1", "--manifest-path", str(manifest)],
        stdout=subprocess.PIPE,
        universal_newlines=True,
    )
    if meta.returncode != 0:
        sys.exit(meta.returncode)
    meta = json.loads(meta.stdout)
    pkg = package(meta, manifest)
    check_identifier(pkg.bundle_id)
    bin_name = pick_bin(pkg.bins, args.bin)
    target_dir = Path(meta["target_directory"])

    build = ["cargo", "build", "--manifest-path", str(manifest), "-p", pkg.name, "--bin", bin_name, "--profile", args.profile]
    if args.locked:
        build.append("--locked")
    out = Path(args.out).resolve() if args.out else target_dir / "bundle"
    min_os = os.environ.get("MACOSX_DEPLOYMENT_TARGET") or DEFAULT_MIN_OS
    plist = info_plist(name=name, identifier=pkg.bundle_id, executable=bin_name, version=pkg.version, min_os=min_os)
    if args.universal:
        slices = [str(build_one(build + ["--target", t], bin_name)) for t in TARGETS]
        target_dir.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=str(target_dir)) as work:
            exe = Path(work) / bin_name
            run(["lipo", "-create"] + slices + ["-output", str(exe)])
            out.mkdir(parents=True, exist_ok=True)
            app = assemble(out, name, exe, plist)
        arch = "universal"
    else:
        exe = build_one(build, bin_name)
        out.mkdir(parents=True, exist_ok=True)
        app = assemble(out, name, exe, plist)
        arch = host_arch()
    run(["codesign", "--force", "--sign", "-", str(app)])
    run(["codesign", "--verify", "--strict", str(app)])
    archive = out / archive_name(app_id, pkg.version, arch)
    if archive.exists():
        archive.unlink()
    run(["ditto", "-c", "-k", "--keepParent", str(app), str(archive)])
    print("bundle-macos: %s\nbundle-macos: %s" % (app, archive))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
