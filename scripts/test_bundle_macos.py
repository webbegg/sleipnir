"""Tests for scripts/bundle-macos.py. Python 3.9, standard library only.

The pure parts run anywhere; the end-to-end ones run on macOS, with a stand-in
`cargo` (and `lipo`) that "builds" a copy of /usr/bin/true, signed for real
with codesign and zipped with ditto.
"""

import importlib.util
import json
import os
import plistlib
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "bundle-macos.py"
spec = importlib.util.spec_from_file_location("bundle_macos", SCRIPT)
bundle_macos = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bundle_macos)

ON_MAC = sys.platform == "darwin"


def metadata(manifest, target_dir, bundle_id="io.example.demo", bins=("demo",), version="0.3.0"):
    meta = {"sleipnir": {"bundle-id": bundle_id}} if bundle_id else None
    return {
        "target_directory": str(target_dir),
        "packages": [
            {"name": "other", "version": "9.9.9", "manifest_path": "/elsewhere/Cargo.toml", "targets": [], "metadata": None},
            {
                "name": "demo-app",
                "version": version,
                "manifest_path": str(manifest),
                "targets": [{"name": b, "kind": ["bin"]} for b in bins] + [{"name": "demo_app", "kind": ["lib"]}],
                "metadata": meta,
            },
        ],
    }


class Pure(unittest.TestCase):
    def test_the_package_is_the_one_whose_manifest_is_the_apps(self):
        pkg = bundle_macos.package(metadata(Path("/a/Cargo.toml"), "/t"), Path("/a/Cargo.toml"))
        self.assertEqual(
            (pkg.name, pkg.version, pkg.bins, pkg.bundle_id), ("demo-app", "0.3.0", ["demo"], "io.example.demo")
        )

    def test_a_missing_bundle_id_says_where_to_put_it(self):
        with self.assertRaises(SystemExit) as e:
            bundle_macos.package(metadata(Path("/a/Cargo.toml"), "/t", bundle_id=None), Path("/a/Cargo.toml"))
        self.assertIn("[package.metadata.sleipnir]", str(e.exception))
        self.assertIn("bundle-id", str(e.exception))

    def test_the_only_bin_is_picked_and_several_need_naming(self):
        self.assertEqual(bundle_macos.pick_bin(["demo"], None), "demo")
        self.assertEqual(bundle_macos.pick_bin(["a", "b"], "b"), "b")
        with self.assertRaises(SystemExit) as e:
            bundle_macos.pick_bin(["a", "b"], None)
        self.assertIn("--bin", str(e.exception))
        with self.assertRaises(SystemExit):
            bundle_macos.pick_bin(["a"], "z")

    def test_identifiers_are_reverse_dns_of_letters_digits_and_hyphens(self):
        for good in ("io.github.webbegg.sleipnir", "com.example.my-app", "a.b"):
            bundle_macos.check_identifier(good)
        for bad in ("sleipnir", "com.example.my_app", "com..x", ".com.x", "com.x.", "com.example.my app", ""):
            with self.assertRaises(SystemExit, msg=bad):
                bundle_macos.check_identifier(bad)

    def test_the_short_version_is_its_numeric_part(self):
        self.assertEqual(bundle_macos.short_version("0.3.0"), "0.3.0")
        self.assertEqual(bundle_macos.short_version("1.2.3-rc.1+build.5"), "1.2.3")
        self.assertEqual(bundle_macos.short_version("1.2.3.4"), "1.2.3")

    def test_the_app_reads_id_and_name_from_sleipnir_json(self):
        self.assertEqual(bundle_macos.app_of('{"format": 1, "id": "demo", "name": "Demo App", "windows": []}'), ("demo", "Demo App"))
        with self.assertRaises(SystemExit):
            bundle_macos.app_of('{"format": 1, "name": "Demo"}')

    def test_info_plist_names_the_app_its_executable_id_and_version(self):
        plist = bundle_macos.info_plist(
            name="Demo App", identifier="io.example.demo", executable="demo", version="1.2.3-rc.1", min_os="11.0"
        )
        self.assertEqual(plist["CFBundleName"], "Demo App")
        self.assertEqual(plist["CFBundleDisplayName"], "Demo App")
        self.assertEqual(plist["CFBundleIdentifier"], "io.example.demo")
        self.assertEqual(plist["CFBundleExecutable"], "demo")
        self.assertEqual(plist["CFBundlePackageType"], "APPL")
        self.assertEqual(plist["CFBundleShortVersionString"], "1.2.3")
        # Both are up to three integers: macOS refuses or misorders anything else.
        self.assertEqual(plist["CFBundleVersion"], "1.2.3")
        self.assertEqual(plist["LSMinimumSystemVersion"], "11.0")
        self.assertIs(plist["NSHighResolutionCapable"], True)

    def test_the_archive_is_named_by_id_version_and_architecture(self):
        self.assertEqual(bundle_macos.archive_name("demo", "0.3.0", "universal"), "demo-0.3.0-macos-universal.zip")

    def test_the_binary_is_the_one_cargo_reports(self):
        lines = "\n".join([
            json.dumps({"reason": "compiler-artifact", "target": {"name": "demo_app", "kind": ["lib"]}, "executable": None}),
            json.dumps({"reason": "compiler-artifact", "target": {"name": "demo", "kind": ["bin"]}, "executable": "/t/x/demo"}),
            json.dumps({"reason": "build-finished", "success": True}),
            "not json",
        ])
        self.assertEqual(bundle_macos.executable(lines, "demo"), Path("/t/x/demo"))
        with self.assertRaises(SystemExit):
            bundle_macos.executable(lines, "other")


# A stand-in for cargo: `metadata` prints $STUB_METADATA; `build` copies
# /usr/bin/true to an unusual folder (as a build.target or the bench profile
# would) and reports it as cargo does. Each call is logged.
STUB_CARGO = r"""#!/usr/bin/env python3
import json, os, shutil, sys
args = sys.argv[1:]
with open(os.environ["STUB_LOG"], "a") as log:
    log.write("cargo " + " ".join(args) + "\n")
if args[0] == "metadata":
    sys.stdout.write(open(os.environ["STUB_METADATA"]).read())
    sys.exit(0)
if args[0] == "build":
    if os.environ.get("STUB_FAIL") == "build":
        sys.exit(101)
    meta = json.load(open(os.environ["STUB_METADATA"]))
    profile = args[args.index("--profile") + 1]
    target = args[args.index("--target") + 1] if "--target" in args else None
    bin_name = args[args.index("--bin") + 1]
    out = os.path.join(meta["target_directory"], target or "host", "stub-" + profile)
    os.makedirs(out, exist_ok=True)
    exe = os.path.join(out, bin_name)
    shutil.copy("/usr/bin/true", exe)
    assert "--message-format=json-render-diagnostics" in args
    print(json.dumps({"reason": "compiler-artifact", "target": {"name": bin_name, "kind": ["bin"]}, "executable": exe}))
    print(json.dumps({"reason": "build-finished", "success": True}))
    sys.exit(0)
sys.exit(99)
"""

# A stand-in for lipo: copies its first input to -output (the copies are one
# architecture; lipo itself would refuse to merge them).
STUB_LIPO = r"""#!/bin/sh
echo "lipo $*" >> "$STUB_LOG"
out=""; first=""
while [ $# -gt 0 ]; do
  case "$1" in
    -create) ;;
    -output) out="$2"; shift ;;
    *) [ -z "$first" ] && first="$1" ;;
  esac
  shift
done
cp "$first" "$out"
"""


@unittest.skipUnless(ON_MAC, "codesign and ditto are macOS's")
class EndToEnd(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        tmp = Path(self.tmp.name)
        self.app = tmp / "app"
        self.app.mkdir()
        (self.app / "Cargo.toml").write_text('[package]\nname = "demo-app"\n')
        (self.app / "sleipnir.json").write_text('{"format": 1, "id": "demo", "name": "Demo App", "windows": []}')
        self.target = tmp / "target"
        bin_dir = tmp / "bin"
        bin_dir.mkdir()
        for name, body in (("cargo", STUB_CARGO), ("lipo", STUB_LIPO)):
            (bin_dir / name).write_text(body)
            (bin_dir / name).chmod(0o755)
        self.log = tmp / "calls.log"
        self.log.write_text("")
        self.meta = tmp / "metadata.json"
        self.write_meta()
        self.env = dict(os.environ)
        self.env["PATH"] = str(bin_dir) + os.pathsep + self.env["PATH"]
        self.env["STUB_LOG"] = str(self.log)
        self.env["STUB_METADATA"] = str(self.meta)
        self.env.pop("MACOSX_DEPLOYMENT_TARGET", None)

    def tearDown(self):
        self.tmp.cleanup()

    def write_meta(self, **kw):
        manifest = (self.app / "Cargo.toml").resolve()
        self.meta.write_text(json.dumps(metadata(manifest, self.target, **kw)))

    def bundle(self, *args, **env):
        e = dict(self.env)
        e.update(env)
        return subprocess.run(
            [sys.executable, str(SCRIPT), str(self.app)] + list(args),
            env=e,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            universal_newlines=True,
        )

    def calls(self):
        return [line for line in self.log.read_text().splitlines() if line]

    def test_a_release_build_becomes_a_signed_app_and_a_zip_of_it(self):
        r = self.bundle()
        self.assertEqual(r.returncode, 0, r.stdout)
        app = self.target / "bundle" / "Demo App.app"
        exe = app / "Contents" / "MacOS" / "demo"
        self.assertTrue(os.access(exe, os.X_OK))
        plist = plistlib.loads((app / "Contents" / "Info.plist").read_bytes())
        self.assertEqual((plist["CFBundleIdentifier"], plist["CFBundleExecutable"]), ("io.example.demo", "demo"))
        self.assertEqual(plist["LSMinimumSystemVersion"], "11.0")
        verify = subprocess.run(["codesign", "--verify", "--strict", str(app)], stderr=subprocess.PIPE, universal_newlines=True)
        self.assertEqual(verify.returncode, 0, verify.stderr)
        sig = subprocess.run(["codesign", "-dv", str(app)], stderr=subprocess.PIPE, universal_newlines=True).stderr
        self.assertIn("Signature=adhoc", sig)
        self.assertIn("Identifier=io.example.demo", sig)
        arch = bundle_macos.host_arch()
        archive = self.target / "bundle" / ("demo-0.3.0-macos-%s.zip" % arch)
        with zipfile.ZipFile(archive) as z:
            self.assertIn("Demo App.app/Contents/MacOS/demo", z.namelist())
        build = [c for c in self.calls() if c.startswith("cargo build")]
        self.assertEqual(len(build), 1)
        self.assertIn("--profile release", build[0])
        self.assertIn("--bin demo", build[0])
        self.assertIn(str(archive), r.stdout)

    def test_universal_builds_both_architectures_and_merges_them(self):
        r = self.bundle("--universal", "--locked")
        self.assertEqual(r.returncode, 0, r.stdout)
        build = [c for c in self.calls() if c.startswith("cargo build")]
        self.assertEqual(len(build), 2)
        self.assertIn("--target aarch64-apple-darwin", build[0])
        self.assertIn("--target x86_64-apple-darwin", build[1])
        self.assertTrue(all("--locked" in c for c in build))
        lipo = [c for c in self.calls() if c.startswith("lipo")]
        self.assertEqual(len(lipo), 1)
        self.assertTrue((self.target / "bundle" / "demo-0.3.0-macos-universal.zip").exists())
        self.assertEqual(sorted(p.name for p in (self.target / "bundle").iterdir()), ["Demo App.app", "demo-0.3.0-macos-universal.zip"])

    def test_the_dev_profile_bundles_the_debug_build(self):
        r = self.bundle("--profile", "dev")
        self.assertEqual(r.returncode, 0, r.stdout)
        self.assertIn("--profile dev", [c for c in self.calls() if c.startswith("cargo build")][0])
        self.assertTrue((self.target / "bundle" / "Demo App.app" / "Contents" / "MacOS" / "demo").exists())

    def test_the_deployment_target_sets_the_minimum_system(self):
        r = self.bundle(MACOSX_DEPLOYMENT_TARGET="13.0")
        self.assertEqual(r.returncode, 0, r.stdout)
        plist = plistlib.loads((self.target / "bundle" / "Demo App.app" / "Contents" / "Info.plist").read_bytes())
        self.assertEqual(plist["LSMinimumSystemVersion"], "13.0")

    def test_a_second_run_replaces_its_own_app(self):
        self.assertEqual(self.bundle().returncode, 0)
        stale = self.target / "bundle" / "Demo App.app" / "Contents" / "Resources" / "stale"
        stale.parent.mkdir(parents=True, exist_ok=True)
        stale.write_text("x")
        r = self.bundle()
        self.assertEqual(r.returncode, 0, r.stdout)
        self.assertFalse(stale.exists())

    def test_a_folder_in_the_way_that_is_not_an_app_is_left_alone(self):
        theirs = self.target / "bundle" / "Demo App.app"
        theirs.mkdir(parents=True)
        (theirs / "notes.txt").write_text("mine")
        r = self.bundle()
        self.assertNotEqual(r.returncode, 0, r.stdout)
        self.assertIn("isn't an app bundle", r.stdout)
        self.assertEqual((theirs / "notes.txt").read_text(), "mine")

    def test_an_empty_app_skeleton_is_replaced(self):
        # What a CI cache's cleanup of a target dir leaves of an earlier run's app: folders only.
        skeleton = self.target / "bundle" / "Demo App.app" / "Contents" / "MacOS"
        skeleton.mkdir(parents=True)
        r = self.bundle()
        self.assertEqual(r.returncode, 0, r.stdout)
        self.assertTrue((self.target / "bundle" / "Demo App.app" / "Contents" / "Info.plist").is_file())

    def test_another_app_of_the_same_name_is_left_alone(self):
        theirs = self.target / "bundle" / "Demo App.app" / "Contents"
        theirs.mkdir(parents=True)
        (theirs / "Info.plist").write_bytes(plistlib.dumps({"CFBundleIdentifier": "com.someone.else"}))
        r = self.bundle()
        self.assertNotEqual(r.returncode, 0, r.stdout)
        self.assertIn("com.someone.else", r.stdout)
        self.assertTrue((theirs / "Info.plist").exists())

    def test_a_failed_build_stops_before_bundling(self):
        r = self.bundle(STUB_FAIL="build")
        self.assertEqual(r.returncode, 101, r.stdout)
        self.assertFalse((self.target / "bundle").exists())

    def test_without_a_bundle_id_it_stops_before_building(self):
        self.write_meta(bundle_id=None)
        r = self.bundle()
        self.assertNotEqual(r.returncode, 0, r.stdout)
        self.assertIn("bundle-id", r.stdout)
        self.assertEqual([c for c in self.calls() if c.startswith("cargo build")], [])


if __name__ == "__main__":
    unittest.main()
