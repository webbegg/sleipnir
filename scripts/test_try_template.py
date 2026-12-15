"""Tests for scripts/try-template.py's rewrite. Python 3.9, standard library only.
(Rendering and building the app is the CI `template` job's.)"""

import importlib.util
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "try-template.py"
spec = importlib.util.spec_from_file_location("try_template", SCRIPT)
try_template = importlib.util.module_from_spec(spec)
spec.loader.exec_module(try_template)

URL = "https://github.com/webbegg/sleipnir"


class PointAt(unittest.TestCase):
    def test_each_sleipnir_tag_entry_becomes_a_path_into_the_checkout_keeping_its_other_fields(self):
        text = (
            "[dependencies]\n"
            f'sleipnir-shell = {{ git = "{URL}", tag = "v0.3.0" }}\n'
            f'rune = {{ git = "https://github.com/anomalyco/rune", rev = "abc" }}\n'
            "[dev-dependencies]\n"
            f'sleipnir-shell = {{ git = "{URL}", tag = "v0.3.0", features = ["testing"] }}\n'
        )
        out, n = try_template.point_at(text, Path("/repo"))
        self.assertEqual(n, 2)
        self.assertEqual(
            out,
            "[dependencies]\n"
            'sleipnir-shell = { path = "/repo/crates/sleipnir-shell" }\n'
            'rune = { git = "https://github.com/anomalyco/rune", rev = "abc" }\n'
            "[dev-dependencies]\n"
            'sleipnir-shell = { path = "/repo/crates/sleipnir-shell", features = ["testing"] }\n',
        )

    def test_a_path_with_a_quote_or_backslash_is_escaped_for_toml(self):
        out, _ = try_template.point_at(f'sleipnir-ui = {{ git = "{URL}", tag = "v1.0.0" }}\n', Path('/a"b\\c'))
        self.assertEqual(out, 'sleipnir-ui = { path = "/a\\"b\\\\c/crates/sleipnir-ui" }\n')

    def test_a_comment_mentioning_package_does_not_stop_the_rewrite(self):
        out, n = try_template.point_at(f'sleipnir-ui = {{ git = "{URL}", tag = "v1.0.0" }} # the ui package\n', Path("/r"))
        self.assertEqual((out, n), ('sleipnir-ui = { path = "/r/crates/sleipnir-ui" } # the ui package\n', 1))

    def test_a_crate_named_differently_from_its_folder_is_refused(self):
        with self.assertRaises(SystemExit):
            try_template.point_at(f'shell = {{ package = "sleipnir-shell", git = "{URL}", tag = "v1.0.0" }}\n', Path("/repo"))


class BundleCommand(unittest.TestCase):
    def test_the_bundle_goes_inside_the_app_folder_the_script_remakes_not_the_target_dir(self):
        # CI restores the target dir from a cache, which can bring back a partial
        # `<target>/bundle/<Name>.app` that bundle-macos refuses to replace.
        app = Path("/tmp/sleipnir-try-template/sleipnir-demo")
        cmd = try_template.bundle_command("/usr/bin/python3", app)
        self.assertEqual(cmd[:4], ["/usr/bin/python3", "scripts/bundle-macos.py", "--profile", "dev"])
        self.assertIn("--out", cmd)
        self.assertEqual(Path(cmd[cmd.index("--out") + 1]).parent, app)


if __name__ == "__main__":
    unittest.main()
