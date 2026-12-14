#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() {
    sleipnir_shell::run(&{{crate_name}}::DEF);
}
