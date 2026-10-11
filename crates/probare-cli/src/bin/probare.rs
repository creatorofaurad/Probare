//! The `probare` CLI entrypoint alias.

#[path = "../main.rs"]
mod cli_main;

fn main() -> std::process::ExitCode {
    cli_main::main()
}
