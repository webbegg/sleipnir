//! A `--snap` run of Studio, every scene, writes nothing of the user's: its data folder stays
//! empty (`sleipnir_shell::testing::golden::snap_writes_nothing`).

#[test]
fn snap_writes_nothing_studio() {
    sleipnir_shell::testing::golden::snap_writes_nothing(&studio::DEF, env!("CARGO_BIN_EXE_studio"));
}
