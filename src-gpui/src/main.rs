#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> anyhow::Result<()> {
    if std::env::args().nth(1).as_deref() == Some(argus_core::block::BLOCKED_ARG) {
        std::process::exit(0);
    }
    argus_native::run()
}
