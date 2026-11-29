use anyhow::{bail, Result};
use clap::{Args, Parser, Subcommand};
use std::env;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::models::ScanReport;
use crate::registry;
use crate::report;
use crate::scanner;

#[derive(Debug, Parser)]
#[command(
    name = "mouse-plus",
    version,
    about = "Find what's broken. Change nothing."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Commands>,

    #[arg(global = true)]
    pub path: Option<PathBuf>,
    #[arg(long, global = true)]
    pub no_registry: bool,
    #[arg(long, value_name = "FILE", global = true)]
    pub json: Option<PathBuf>,
    #[arg(long, value_name = "FILE", global = true)]
    pub csv: Option<PathBuf>,
    #[arg(long, global = true)]
    pub max_depth: Option<usize>,
    #[arg(long, global = true)]
    pub quiet: bool,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    Scan(ScanArgs),
    Version,
}

#[derive(Debug, Args)]
pub struct ScanArgs {
    #[arg(value_name = "PATH", default_value = ".")]
    pub path: Option<PathBuf>,
    #[arg(long)]
    pub no_registry: bool,
    #[arg(long, value_name = "FILE")]
    pub json: Option<PathBuf>,
    #[arg(long, value_name = "FILE")]
    pub csv: Option<PathBuf>,
    #[arg(long)]
    pub max_depth: Option<usize>,
    #[arg(long)]
    pub quiet: bool,
}

pub fn run_legacy(args: ScanArgs) -> Result<()> {
    run_scan(args)
}

pub fn run_scan(args: ScanArgs) -> Result<()> {
    let started = Instant::now();
    let root = args
        .path
        .clone()
        .map(|path| normalize_path(&path))
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    if !root.exists() {
        bail!("scan path does not exist: {}", root.display());
    }
    if !root.is_dir() {
        bail!("scan path is not a directory: {}", root.display());
    }

    if !args.quiet {
        println!("Mouse+ - read-only scan");
        println!("Disk path: {}", root.display());
        println!(
            "Registry scan: {}",
            if args.no_registry {
                "disabled"
            } else {
                "enabled"
            }
        );
    }

    let mut report = ScanReport::new(root.clone());
    scanner::scan_directory(&root, args.max_depth, &mut report);

    if !args.no_registry {
        registry::scan(&mut report);
    }

    report.elapsed_seconds = started.elapsed().as_secs_f64();

    if !args.quiet {
        report::print_terminal(&report);
    }
    if let Some(path) = args.json {
        report::write_json(&report, &path)?;
        if !args.quiet {
            println!("JSON report: {}", path.display());
        }
    }
    if let Some(path) = args.csv {
        report::write_csv(&report, &path)?;
        if !args.quiet {
            println!("CSV report: {}", path.display());
        }
    }

    Ok(())
}

fn normalize_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    }
}
