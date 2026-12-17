use std::process::ExitCode;

use clap::Parser;
use wand_cli::{Cli, dispatch};

fn main() -> ExitCode {
    match dispatch(Cli::parse()) {
        Ok(code) => u8::try_from(code).map_or(ExitCode::from(1), ExitCode::from),
        Err(report) => {
            eprintln!("{report}");
            ExitCode::from(1)
        }
    }
}
