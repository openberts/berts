//! Plays whichever game's folder it's given: [`client`].

use std::process::ExitCode;

fn main() -> ExitCode {
    client::run(env!("CARGO_BIN_NAME"))
}
