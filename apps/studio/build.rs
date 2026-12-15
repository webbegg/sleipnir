use std::path::{Path, PathBuf};

// The app's strings: `locales/` becomes one static catalog with compile-time checked keys.
fn main() -> std::io::Result<()> {
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default());
    rune_i18n::codegen::generate(Path::new("locales"), &out)
}
