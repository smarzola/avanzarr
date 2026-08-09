use std::process::ExitCode;

use avanzarr::cli::{Cli, run};
use clap::Parser;

#[tokio::main]
async fn main() -> ExitCode {
    match run(Cli::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!(
                "error: {}",
                avanzarr::presentation::sanitize_terminal(&error.to_string())
            );
            ExitCode::FAILURE
        }
    }
}
