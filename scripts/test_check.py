"""Tests for scripts/check: stage order, exit codes and the nextest fallback.

Each test runs the real `scripts/check` with a stub `cargo` first on PATH and
$PYTHON pointing at a stub interpreter. The stubs record every call and fail
the stage named in STUB_FAIL.
Runs on Python 3.9 with the standard library only.
"""

import os
import subprocess
import tempfile
import unittest
from pathlib import Path

CHECK = Path(__file__).resolve().parent / "check"

# A stand-in for cargo. It appends its arguments to $STUB_LOG and fails when
# the call matches $STUB_FAIL:
#   fmt | clippy | rustdoc | test | nextest-run | doc
# (`rustdoc` fails `cargo doc`; `doc` fails `cargo test --doc`). `cargo doc`
# also logs `RUSTDOCFLAGS=<its value>` on a line of its own.
# `cargo nextest --version` succeeds only with STUB_NEXTEST=1.
# `cargo test` prints `running $STUB_TESTS tests` (default 1);
# `cargo nextest run` exits 4 (no tests run) when STUB_TESTS=0.
STUB_CARGO = r"""#!/bin/sh
echo "$*" >> "$STUB_LOG"
n="${STUB_TESTS:-1}"
case "$1 $2" in
  "fmt "*)
    [ "${STUB_FAIL:-}" = fmt ] && exit 1
    exit 0 ;;
  "clippy "*)
    [ "${STUB_FAIL:-}" = clippy ] && exit 101
    exit 0 ;;
  "doc "*)
    echo "RUSTDOCFLAGS=${RUSTDOCFLAGS:-}" >> "$STUB_LOG"
    [ "${STUB_FAIL:-}" = rustdoc ] && exit 101
    exit 0 ;;
  "nextest --version")
    [ "${STUB_NEXTEST:-}" = 1 ] && { echo "cargo-nextest 0.9.0"; exit 0; }
    echo "error: no such command: nextest" >&2
    exit 101 ;;
  "nextest run")
    [ "${STUB_FAIL:-}" = nextest-run ] && exit 100
    [ "$n" = 0 ] && exit 4
    exit 0 ;;
  "test "*)
    case " $* " in
      *" --doc "*)
        [ "${STUB_FAIL:-}" = doc ] && exit 101
        echo "running 0 tests"; exit 0 ;;
    esac
    echo "running $n tests"
    echo "running 0 tests"
    [ "${STUB_FAIL:-}" = test ] && exit 101
    exit 0 ;;
esac
echo "stub cargo: unexpected call: $*" >&2
exit 99
"""

# A stand-in for python3: logs `python <script name>` and fails when the
# script's name is $STUB_FAIL (code-shape.py | check-rune-pin.py | check-template.py).
STUB_PYTHON = r"""#!/bin/sh
name="$(basename "$1")"
echo "python $name" >> "$STUB_LOG"
case "$name" in
  code-shape.py) [ "${STUB_FAIL:-}" = code-shape.py ] && exit 13 ;;
  check-rune-pin.py) [ "${STUB_FAIL:-}" = check-rune-pin.py ] && exit 14 ;;
  check-template.py) [ "${STUB_FAIL:-}" = check-template.py ] && exit 16 ;;
esac
exit 0
"""


class CheckScript(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        tmp = Path(self.tmp.name)
        bin_dir = tmp / "bin"
        bin_dir.mkdir()
        cargo = bin_dir / "cargo"
        cargo.write_text(STUB_CARGO)
        cargo.chmod(0o755)
        python = bin_dir / "stub-python"
        python.write_text(STUB_PYTHON)
        python.chmod(0o755)
        self.log = tmp / "calls.log"
        self.log.write_text("")
        self.env = dict(os.environ)
        self.env["PATH"] = str(bin_dir) + os.pathsep + self.env.get("PATH", "")
        self.env["STUB_LOG"] = str(self.log)
        self.env["PYTHON"] = str(python)
        for key in ("STUB_FAIL", "STUB_NEXTEST", "STUB_TESTS", "RUSTDOCFLAGS"):
            self.env.pop(key, None)

    def tearDown(self):
        self.tmp.cleanup()

    def run_check(self, *args, **stub):
        env = dict(self.env)
        env.update(stub)
        return subprocess.run(
            ["sh", str(CHECK)] + list(args),
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            universal_newlines=True,
        )

    def calls(self):
        return [line for line in self.log.read_text().splitlines() if line]

    def first(self, prefix):
        for i, call in enumerate(self.calls()):
            if call.startswith(prefix):
                return i
        self.fail("no call starting %r in %r" % (prefix, self.calls()))

    def test_all_stages_pass_without_nextest(self):
        r = self.run_check()
        self.assertEqual(r.returncode, 0, r.stdout)
        self.assertIn(
            "cargo-nextest not found; running cargo test (no per-test timeout)",
            r.stdout,
        )
        fmt = self.first("fmt --all --check")
        shape = self.first("python code-shape.py")
        pin = self.first("python check-rune-pin.py")
        template = self.first("python check-template.py")
        clippy = self.first("clippy --workspace --all-targets --all-features --locked -- -D warnings")
        docs = self.first("doc --workspace --all-features --no-deps --locked")
        tests = self.first("test --workspace --all-features --locked")
        self.assertLess(fmt, shape)
        self.assertLess(shape, pin)
        self.assertLess(pin, template)
        self.assertLess(template, clippy)
        self.assertLess(clippy, docs)
        self.assertLess(docs, tests)

    def test_fmt_failure_exits_10_before_anything_else(self):
        r = self.run_check(STUB_FAIL="fmt")
        self.assertEqual(r.returncode, 10, r.stdout)
        self.assertIn("fmt failed", r.stdout)
        self.assertEqual(self.calls(), ["fmt --all --check"])

    def test_code_shape_failure_exits_13_after_fmt(self):
        r = self.run_check(STUB_FAIL="code-shape.py")
        self.assertEqual(r.returncode, 13, r.stdout)
        self.assertIn("code shape failed", r.stdout)
        self.assertEqual(self.calls(), ["fmt --all --check", "python code-shape.py"])

    def test_rune_pin_failure_exits_14_before_clippy(self):
        r = self.run_check(STUB_FAIL="check-rune-pin.py")
        self.assertEqual(r.returncode, 14, r.stdout)
        self.assertIn("rune pin failed", r.stdout)
        self.assertEqual(self.calls(), ["fmt --all --check", "python code-shape.py", "python check-rune-pin.py"])

    def test_template_failure_exits_16_after_the_rune_pin_before_clippy(self):
        r = self.run_check(STUB_FAIL="check-template.py")
        self.assertEqual(r.returncode, 16, r.stdout)
        self.assertIn("template failed", r.stdout)
        self.assertEqual(
            self.calls(),
            ["fmt --all --check", "python code-shape.py", "python check-rune-pin.py", "python check-template.py"],
        )

    def test_clippy_failure_exits_11_before_tests(self):
        r = self.run_check(STUB_FAIL="clippy")
        self.assertEqual(r.returncode, 11, r.stdout)
        self.assertIn("clippy failed", r.stdout)
        self.assertFalse([c for c in self.calls() if c.startswith("test")])

    def test_docs_failure_exits_15_after_clippy_before_tests(self):
        r = self.run_check(STUB_FAIL="rustdoc")
        self.assertEqual(r.returncode, 15, r.stdout)
        self.assertIn("docs failed", r.stdout)
        self.assertLess(self.first("clippy"), self.first("doc "))
        self.assertFalse([c for c in self.calls() if c.startswith("test")])

    def test_docs_deny_warnings_and_keep_the_callers_rustdocflags(self):
        r = self.run_check(RUSTDOCFLAGS="--cfg docsrs")
        self.assertEqual(r.returncode, 0, r.stdout)
        self.first("RUSTDOCFLAGS=--cfg docsrs -D warnings")

    def test_test_failure_exits_12(self):
        r = self.run_check(STUB_FAIL="test")
        self.assertEqual(r.returncode, 12, r.stdout)
        self.assertIn("tests failed", r.stdout)

    def test_filter_skips_clippy_and_passes_the_filter(self):
        r = self.run_check("some_name")
        self.assertEqual(r.returncode, 0, r.stdout)
        self.assertFalse([c for c in self.calls() if c.startswith(("fmt", "clippy", "doc ", "python"))])
        self.first("test --workspace --all-features --locked some_name")

    def test_filter_matching_nothing_exits_12(self):
        r = self.run_check("nothing_here", STUB_TESTS="0")
        self.assertEqual(r.returncode, 12, r.stdout)
        self.assertIn("no test matches 'nothing_here'", r.stdout)

    def test_nextest_runs_tests_then_doc_tests(self):
        r = self.run_check(STUB_NEXTEST="1")
        self.assertEqual(r.returncode, 0, r.stdout)
        self.assertNotIn("cargo-nextest not found", r.stdout)
        clippy = self.first("clippy")
        run = self.first("nextest run --workspace --all-features --locked")
        doc = self.first("test --workspace --all-features --doc --locked")
        self.assertLess(clippy, run)
        self.assertLess(run, doc)

    def test_nextest_failure_exits_12(self):
        r = self.run_check(STUB_NEXTEST="1", STUB_FAIL="nextest-run")
        self.assertEqual(r.returncode, 12, r.stdout)

    def test_doc_test_failure_exits_12(self):
        r = self.run_check(STUB_NEXTEST="1", STUB_FAIL="doc")
        self.assertEqual(r.returncode, 12, r.stdout)

    def test_nextest_filter_fails_when_no_test_runs(self):
        r = self.run_check("nothing_here", STUB_NEXTEST="1", STUB_TESTS="0")
        self.assertEqual(r.returncode, 12, r.stdout)
        self.assertIn("no test matches 'nothing_here'", r.stdout)
        self.first("nextest run --workspace --all-features --locked --no-tests=fail nothing_here")

    def test_every_compiling_stage_uses_all_features(self):
        # One feature set for clippy, docs and tests: a stage with other
        # features builds its own copy of every workspace crate in target/.
        for stub in ({}, {"STUB_NEXTEST": "1"}):
            self.log.write_text("")
            r = self.run_check(**stub)
            self.assertEqual(r.returncode, 0, r.stdout)
            compiling = [c for c in self.calls() if c.startswith(("clippy", "doc ", "test ", "nextest run"))]
            self.assertTrue(compiling)
            for call in compiling:
                self.assertIn(" --all-features ", " %s " % call, call)

    def test_nextest_filter_passes(self):
        r = self.run_check("some_name", STUB_NEXTEST="1")
        self.assertEqual(r.returncode, 0, r.stdout)
        self.assertFalse([c for c in self.calls() if c.startswith("clippy")])


if __name__ == "__main__":
    unittest.main()
