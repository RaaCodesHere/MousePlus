mod cli;
mod config;
mod models;
mod registry;
mod report;
mod scanner;

use anyhow::Result;
use clap::Parser;
use std::panic;

use cli::{Cli, Commands};

fn main() -> Result<()> {
    // Install a panic hook that writes a crash log users can share when
    // reporting bugs. This never changes any files or registry entries.
    let default_hook = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let crash_path = config::data_dir().join("mouse-plus-crash.log");
        let _ = std::fs::create_dir_all(config::data_dir());
        let mut content = String::new();
        content.push_str("Mouse+ crash log\n");
        content.push_str(&format!("version: {}\n", env!("CARGO_PKG_VERSION")));
        content.push_str(&format!("panic: {info}\n"));
        if let Some(location) = info.location() {
            content.push_str(&format!("location: {}\n", location));
        }
        let _ = std::fs::write(&crash_path, content);
        default_hook(info);
    }));

    let cli = Cli::parse();
    let command = cli.command.clone();

    match command {
        Some(Commands::Scan(args)) => cli::run_scan(args),
        Some(Commands::Version) => {
            println!("mouse-plus {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some(Commands::Config) => cli::run_config(),
        Some(Commands::Clean) => cli::run_clean(),
        Some(Commands::Uninstall) => cli::run_uninstall(),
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
        log: cli.log.clone(),
        config: cli.config.clone(),
        debug: cli.debug,
        save_config: cli.save_config,
    }
}