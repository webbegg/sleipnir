//! A `--snap` run of Flockr, every scene, writes nothing of the user's: its data folder stays
//! empty (`sleipnir_shell::testing::golden::snap_writes_nothing`).

#[test]
fn snap_writes_nothing_flockr() {
    sleipnir_shell::testing::golden::snap_writes_nothing(&sleipnir_flockr::DEF, env!("CARGO_BIN_EXE_flockr"));
}
