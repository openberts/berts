//! Plays Axis & Allies (2004) matches: [`client`] with what's AA's own.

use std::process::ExitCode;

use client::Program;

fn main() -> ExitCode {
    client::run(Program {
        name: "aa",
        tag: "aa",
        example_map: "allies10_berlin",
        version: env!("CARGO_PKG_VERSION"),
        // script-commands#cheat-words.
        cheats: &[
            ("enigma", "fog"),
            ("swissbank", "money"),
            ("veday", "win"),
            ("isurrender", "lose"),
            ("fieldpromotion", "experience"),
            ("rosieriveter", "nowait"),
        ],
    })
}
