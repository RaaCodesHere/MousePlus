mod cli;
mod models;
mod registry;
mod report;
mod scanner;

use anyhow::Result;
use clap::Parser;

use cli::{Cli, Commands};

fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Some(Commands::Scan(args)) => cli::run_scan(args),
        Some(Commands::Version) => {
            println!("mouse-plus {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        None => cli::run_legacy(args_for_legacy(&cli)),
    }
}

fn args_for_legacy(cli: &Cli) -> cli::ScanArgs {
    cli::ScanArgs {
        path: cli.path.clone(),
        no_registry: cli.no_registry,
        json: cli.json.clone(),
        csv: cli.csv.clone(),
        max_depth: cli.max_depth,
        quiet: cli.quiet,
    }
}
