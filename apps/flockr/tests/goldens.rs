//! Flockr's golden images: its start and every scene, dark and light
//! (`sleipnir_shell::testing::golden`). `SLEIPNIR_UPDATE_GOLDENS=1 scripts/check goldens_flockr`
//! rewrites them after a change to what it draws.

use std::path::Path;

use sleipnir_flockr::DEF;
use sleipnir_shell::testing::golden::goldens;

#[test]
fn goldens_flockr() {
    goldens(&DEF, Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden")));
}
