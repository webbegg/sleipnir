//! A `--snap` run of every scene writes nothing of the user's: its data folder stays empty.
//! It draws, so it needs a GPU; without one it skips (or fails under `SLEIPNIR_REQUIRE_GPU=1`).

#[test]
fn snap_writes_nothing_app() {
    sleipnir_shell::testing::golden::snap_writes_nothing(&{{crate_name}}::DEF, env!("CARGO_BIN_EXE_{{project-name}}"));
}
